//! One LCD screen's worker thread: it owns the driver and does all of its I/O.
//!
//! After `start` (which may block for about 12 s on the Lian Li HID models) the
//! worker loops: it applies new settings, then, as each is due, draws the
//! dashboard (`Renderer::render_changed`, sending only pictures that changed),
//! fills the built-in hardware monitor's templates about once a second, sends
//! keepalives and publishes the screen's readings as signals. `Disconnected` ends
//! the worker; the screen is detected again by a later rescan.
//!
//! A screen whose driver leaves the live mode after a failed picture (the ASUS
//! motherboard panel does) refuses further frames: the worker stops drawing for
//! it, says so in the screen's status and enters the live mode again after a
//! pause ([`LIVE_PAUSES`]: 30 s, 2 min, then every 10 min), counting afresh once
//! pictures went well for [`LIVE_HEALTHY`]. A warning repeated with the same text
//! is logged once, then at most every [`LOG_REMINDER`].
//!
//! The ASUS panel has a rule of its own instead ([`super::panel`]): whatever mode
//! failed counts as one try, between two tries nothing at all is sent, and after the
//! tenth in a row nothing more.
//!
//! A picture that doesn't change isn't sent again, except to a screen whose driver
//! asks for it now and then ([`LcdDevice::live_refresh`]). What the user chose and
//! the screen can't do (the X870E panel's dashboard without the record of its
//! streaming firmware) stands in the status and is logged; how the worker ended is
//! logged too, and every [`BEAT`] a debug line says what the screen shows, so any
//! stretch of a debug log tells it.
//!
//! While nobody is there (the PC's screen off or locked, "LCD screens too";
//! [`super::LcdManager::set_away`]) the pictures are darkened, or the screen is
//! turned off: with the driver's own Off, else with a black picture, sent again
//! only as often as the driver wants a picture or a keepalive, so the screen
//! doesn't fall back to its own. A screen left alone stays alone.
//!
//! A panic (a bug in drawing or in the driver) is caught: the screen is stopped as
//! well as that still works and started again after a pause (1 s, doubling); after
//! [`MAX_PANICS`] in a row the worker gives up and the screen shows an error until
//! a rescan.

use super::panel::{PanelTries, Reason};
use super::{Effective, LcdEnv, LcdState, Shared, View, effective, slot_bindings};
use crate::config::{LcdModeName, LcdSettings};
use crate::state::lock;
use candela_core::{DeviceError, DeviceOption, DeviceResult};
use candela_lcd::device::truncate_utf8;
use candela_lcd::picture::ALBUM_ART;
use candela_lcd::render::{Layout, Renderer, format_template, template_uses_time};
use candela_lcd::{FlashWriteConsent, Frame, HwSlot, LcdCapabilities, LcdDevice, LcdInfo, LcdMode, LcdShape};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::Ordering;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

/// A request for a screen's worker.
pub enum Command {
    /// Sets a driver option; replies with the options as they are afterwards.
    SetOption {
        key: String,
        value: Value,
        /// The value is the option's default because the user reset it.
        reset: bool,
        reply: mpsc::Sender<Result<Vec<DeviceOption>, String>>,
    },
    /// **Writes flash**, with the consent the HTTP handler created for the user's
    /// confirmed request.
    FlashWrite {
        slot: u8,
        image: Frame,
        consent: FlashWriteConsent,
        reply: mpsc::Sender<DeviceResult<()>>,
    },
    /// **Writes flash** (erases a slot).
    FlashErase {
        slot: u8,
        consent: FlashWriteConsent,
        reply: mpsc::Sender<DeviceResult<()>>,
    },
}

/// Hardware-monitor values are sent this often.
const SLOT_INTERVAL: Duration = Duration::from_secs(1);
/// Readings are published this often.
const READINGS_INTERVAL: Duration = Duration::from_secs(1);
/// A dashboard that looks the same is still drawn this often, should something
/// change that its renderer's looks don't tell (`Renderer::looks_unchanged`: numbers
/// as printed, gauges to the pixel, graphs' samples, glides, the time); the picture
/// goes out only if it differs.
const FORCED_RENDER: Duration = Duration::from_secs(10);
/// How often a dashboard looks which of the programs its settings name run.
const PROGRAM_CHECK: Duration = Duration::from_secs(1);
/// How long the screen's own layout stays after a change to it, before the others'
/// turn comes: it is being worked on.
const TURN_HOLD: Duration = Duration::from_secs(60);
/// How often a graph that doesn't show now takes its value.
const SAMPLE_EVERY: Duration = Duration::from_millis(250);
/// After a failed mode switch, wait this long before trying again.
const MODE_RETRY: Duration = Duration::from_secs(3);
/// After a failed brightness change, wait this long before trying again.
const BRIGHTNESS_RETRY: Duration = Duration::from_secs(3);
/// After an I/O error, pause this long.
const ERROR_PAUSE: Duration = Duration::from_millis(250);
/// This many failures in a row end the worker.
const MAX_ERRORS: u32 = 20;
/// The worker looks at its mailbox at least this often.
const MAX_WAIT: Duration = Duration::from_millis(500);
/// A dashboard window nobody watches sleeps this long at most (a viewer wakes it).
const RESTING_WAIT: Duration = Duration::from_secs(60);
/// Pauses before the live mode is entered again after a picture failed and the
/// driver left the mode: the first, the second, then every further one.
pub(super) const LIVE_PAUSES: [Duration; 3] = [
    Duration::from_secs(30),
    Duration::from_secs(120),
    Duration::from_secs(600),
];
/// Live pictures that went well this long after the mode was entered again start
/// the pauses afresh, so one hiccup now and then never adds up.
pub(super) const LIVE_HEALTHY: Duration = Duration::from_secs(300);
/// The same warning again is logged only this long after the last time.
pub(super) const LOG_REMINDER: Duration = Duration::from_secs(600);
/// A debug line says what the screen shows this often.
pub(super) const BEAT: Duration = Duration::from_secs(600);
/// Panics in a row before the worker gives the screen up.
const MAX_PANICS: u32 = 3;
/// A screen that ran this long before it panicked starts the count afresh (and
/// the manager forgets its failed workers, see `LcdManager::reopen_due`).
pub(super) const HEALTHY_AFTER: Duration = Duration::from_secs(60);

/// Against burn-in (OLED panels, and dashboard windows where it is turned on): the
/// whole picture moves on by a pixel this often, along [`NUDGES`], a small square
/// loop 2 pixels around its place (4 from side to side), so no edge stands still.
/// The edge it leaves repeats the picture's own.
pub(super) const NUDGE_EVERY: Duration = Duration::from_secs(3 * 60);
pub(super) const NUDGES: [(i32, i32); 16] = [
    (0, -2), (1, -2), (2, -2), (2, -1), (2, 0), (2, 1), (2, 2), (1, 2),
    (0, 2), (-1, 2), (-2, 2), (-2, 1), (-2, 0), (-2, -1), (-2, -2), (-1, -2),
];
/// A layout unchanged this long, with nobody at the PC (its screen turned on or
/// the session unlocked count), is dimmed to [`CARE_DIM`] percent of what it shows,
/// under the brightness the user chose.
pub(super) const CARE_DIM_AFTER: Duration = Duration::from_secs(30 * 60);
pub(super) const CARE_DIM: u8 = 70;

/// What the care against burn-in does to a picture now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Care {
    pub nudge: (i32, i32),
    pub dim: bool,
}

impl Care {
    /// The care `running` after the worker began, with the layout unchanged and
    /// nobody seen for `unchanged`.
    pub(super) fn at(running: Duration, unchanged: Duration) -> Self {
        let step = (running.as_secs() / NUDGE_EVERY.as_secs()) as usize % NUDGES.len();
        Self { nudge: NUDGES[step], dim: unchanged >= CARE_DIM_AFTER }
    }

    /// `frame` as it goes out.
    fn apply(self, frame: &Frame) -> Frame {
        let moved = frame.moved(self.nudge.0, self.nudge.1);
        if self.dim { moved.dimmed(CARE_DIM) } else { moved }
    }
}

/// What the worker last told the device to show.
#[derive(Clone, Debug, PartialEq)]
enum Target {
    /// Live frames: a dashboard.
    Live,
    /// A firmware mode.
    Set(LcdMode),
    /// Nothing: Candela leaves the screen as it is.
    Idle,
}

/// A dashboard being drawn.
struct Dashboard {
    renderer: Renderer,
    /// The layout as chosen, and the zoom and text size it is drawn with.
    layout: Layout,
    scale: (f32, f32),
    shape: LcdShape,
    /// The picture's size (an option can turn the screen).
    size: (u32, u32),
    bindings: Vec<String>,
    /// The layout shows the time: its values carry it.
    time: bool,
    /// The screen shows the last picture drawn (`false`: draw again, whatever the
    /// values: new pictures came, the screen may have lost it).
    stable: bool,
    last_render: Option<Instant>,
    /// When a picture last went out.
    last_sent: Option<Instant>,
    /// The kept pictures the layout draws, by id, and whether each was there when
    /// last looked; the picture store's generation and the cover's number then.
    pictures: BTreeMap<String, bool>,
    pictures_gen: Option<u64>,
    art_seq: Option<u64>,
    /// The care against burn-in the picture on the screen had.
    care: Option<Care>,
}

impl Dashboard {
    fn new(info: &LcdInfo, layout: &Layout, scale: (f32, f32)) -> Result<Self, String> {
        let renderer = Renderer::new(info.width, info.height, info.shape, layout.scaled(scale.0, scale.1))?;
        let mut bindings = layout.bindings();
        // The cover comes with the song: reading a `media.*` name keeps the media
        // watcher running.
        if layout.image_names().contains(&ALBUM_ART) {
            bindings.push(ALBUM_ART.into());
        }
        Ok(Self {
            bindings,
            time: layout.uses_time(),
            renderer,
            layout: layout.clone(),
            scale,
            shape: info.shape,
            size: (info.width, info.height),
            stable: false,
            last_render: None,
            last_sent: None,
            pictures: BTreeMap::new(),
            pictures_gen: None,
            art_seq: None,
            care: None,
        })
    }

    /// Whether it is `layout` drawn at `scale` for a screen of `size`.
    fn is(&self, layout: &Layout, scale: (f32, f32), size: (u32, u32)) -> bool {
        self.layout == *layout && self.scale == scale && self.size == size
    }

    /// Another layout shows now: only the graphs' history stays, for when this one's
    /// turn comes again.
    fn rest(&mut self) {
        self.renderer.rest();
        self.stable = false;
        self.last_render = None;
        self.last_sent = None;
        self.pictures.clear();
        self.pictures_gen = None;
        self.art_seq = None;
    }

    /// Gives the renderer the pictures its layout draws: kept pictures (by id) when
    /// the layout is new or pictures came or went, and the song's cover when it
    /// changes. `true` when any changed.
    fn supply_pictures(&mut self, env: &LcdEnv) -> bool {
        let mut changed = false;
        let generation = env.pictures.generation();
        if self.pictures_gen != Some(generation) {
            self.pictures_gen = Some(generation);
            let names: Vec<String> = self
                .renderer
                .layout()
                .image_names()
                .into_iter()
                .filter(|n| *n != ALBUM_ART)
                .map(String::from)
                .collect();
            for name in names {
                // An id always shows the same picture: only one that came or went
                // needs loading.
                let kept = env.pictures.contains(&name);
                if self.pictures.get(&name) == Some(&kept) {
                    continue;
                }
                match kept.then(|| env.pictures.load(&name)).flatten() {
                    Some(p) => self.renderer.insert_picture(name.clone(), p),
                    None => self.renderer.remove_image(&name),
                }
                self.pictures.insert(name, kept);
                changed = true;
            }
        }
        if self.bindings.iter().any(|b| b == ALBUM_ART) {
            let (seq, art) = env.texts.art();
            if self.art_seq != Some(seq) {
                self.art_seq = Some(seq);
                match art {
                    Some(p) => self.renderer.insert_picture(ALBUM_ART, p),
                    None => self.renderer.remove_image(ALBUM_ART),
                }
                changed = true;
            }
        }
        changed
    }
}

/// Whether program `p` is among the `running` ones.
fn runs(running: &[String], p: &str) -> bool {
    running.iter().any(|r| crate::osd::same_program(r, p))
}

/// Whether the settings `eff` show `layout` at some time, with the programs `running`.
fn wanted(eff: &Effective, running: &[String], layout: &Layout) -> bool {
    eff.layouts().any(|l| l.shown(&|p| runs(running, p)) == *layout)
}

pub(super) struct Worker {
    device: Box<dyn LcdDevice>,
    shared: Arc<Shared>,
    env: LcdEnv,
    /// The device draws its own preview (the virtual motherboard panel).
    self_preview: bool,
    info: LcdInfo,
    caps: LcdCapabilities,
    version: u64,
    settings: Arc<LcdSettings>,
    eff: Effective,
    /// Option values applied to the device (by key; defaults are absent).
    applied_options: BTreeMap<String, Value>,
    applied: Option<Target>,
    applied_brightness: Option<u8>,
    /// The PC slept: the next switch goes out even if the driver says that the
    /// screen is in that mode already.
    slept: bool,
    mode_retry_at: Option<Instant>,
    brightness_retry_at: Option<Instant>,
    dash: Option<Dashboard>,
    /// Which of the programs the dashboard's rules and groups name run, as last
    /// looked, and when.
    running: (Vec<String>, Option<Instant>),
    /// The layout shown for them (see [`Effective::layout_for`]).
    shown: Option<Layout>,
    /// Whose turn it is among the layouts shown in turn (0: the screen's own), and
    /// until when; unset: from the next picture on.
    turn: (usize, Option<Instant>),
    /// Dashboards with graphs that don't show now, and when they last took values.
    resting: Vec<(Dashboard, Option<Instant>)>,
    slot_names: Vec<String>,
    t0: Instant,
    next_frame: Instant,
    next_slots: Instant,
    keepalive: Option<Duration>,
    next_keepalive: Option<Instant>,
    next_readings: Instant,
    /// Reading names published to the signal bus.
    published: Vec<String>,
    errors: u32,
    window: (Instant, u32),
    /// `start` has been called successfully.
    started: bool,
    /// Live pictures stopped after an error: the failures in a row (counted afresh
    /// after [`LIVE_HEALTHY`]), when the live mode is tried again, what the status
    /// says meanwhile, and when it was last entered again.
    live_failures: u32,
    live_retry_at: Option<Instant>,
    live_note: Option<String>,
    live_entered_at: Option<Instant>,
    /// The ASUS panel's tries, which take the place of the pauses above.
    tries: Option<Arc<PanelTries>>,
    /// The PC woke between two tries: the next one starts the screen afresh first.
    restart: bool,
    /// Why the screen couldn't be switched to what it should show, until it could.
    mode_error: Option<String>,
    /// What the user chose and the screen can't do (see [`unavailable`]).
    unavailable: Option<&'static str>,
    /// Flash slots whose writing didn't end well, as [`LcdEnv::slots_written`] has them.
    unsure_slots: Vec<u8>,
    /// When the last [`BEAT`] line was due, and the pictures sent since.
    beat: (Instant, u64),
    /// How bright it is while nobody is there, as last acted on (see [`super::Away`]),
    /// and when the black picture went out while off.
    away: Option<u8>,
    black_at: Option<Instant>,
    /// Against burn-in: since when the layout is unchanged and nobody was seen,
    /// and the touches counted then (see [`super::touched`]).
    care_since: Instant,
    touches: u64,
    /// The last warning logged and when, so the same one isn't logged again and
    /// again (see [`LOG_REMINDER`]).
    warned: Option<(String, Instant)>,
    /// How the dashboard follows the lighting's colours, when it does.
    lit: super::lighting::ScreenLighting,
}

/// The pause before the live mode is tried again after `failures` failures.
pub(super) fn live_pause(failures: u32) -> Duration {
    let i = (failures.max(1) as usize - 1).min(LIVE_PAUSES.len() - 1);
    LIVE_PAUSES[i]
}

/// A pause as people say it: "30 s", "2 min".
fn plain_pause(d: Duration) -> String {
    let s = d.as_secs();
    if s >= 60 && s.is_multiple_of(60) { format!("{} min", s / 60) } else { format!("{s} s") }
}

/// The thread's body.
pub(super) fn run(
    device: Box<dyn LcdDevice>,
    shared: Arc<Shared>,
    env: LcdEnv,
    self_preview: bool,
    applied_options: BTreeMap<String, Value>,
) {
    let mut w = Worker::new(device, shared, env, self_preview, applied_options);
    let mut guard = crate::supervise::Guard::new("a screen's worker");
    let mut panics = 0;
    loop {
        let began = Instant::now();
        let round = guard.run(|| {
            // A screen that can't go back to its own picture and is left alone (a
            // HydroShift II until it gets a dashboard) isn't even started: its
            // start-up sequence would already be the first thing to touch it.
            if !w.waits_for_a_mode() && !w.start() {
                return;
            }
            w.run_loop();
        });
        let Err(mut pause) = round else { break };
        if began.elapsed() >= HEALTHY_AFTER {
            panics = 0;
            guard = crate::supervise::Guard::new("a screen's worker");
            pause = Duration::from_secs(1);
        }
        let name = w.info.said();
        // Stopped as well as that still works, to start afresh.
        if std::mem::take(&mut w.started) {
            w.shared.started.store(false, Ordering::SeqCst);
            let device = &mut w.device;
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| device.stop()));
        }
        // The ASUS panel is only started again as its next try.
        if w.tries.is_some() {
            w.shared.set_state(LcdState::Error, Some("stopped after a crash".into()));
            break;
        }
        panics += 1;
        if panics >= MAX_PANICS {
            tracing::error!("{name}: stopped after {MAX_PANICS} crashes in a row");
            w.shared.set_state(
                LcdState::Error,
                Some("stopped after repeated crashes; rescan to try again".into()),
            );
            break;
        }
        w.shared.set_state(
            LcdState::Error,
            Some(format!("crashed; starting again in {} s", pause.as_secs())),
        );
        if w.shared.wait(pause, w.version).stop {
            break;
        }
        // What the screen shows and was told is unknown now: everything afresh.
        w = w.afresh();
    }
    if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| w.finish())).is_err() {
        tracing::error!("{}: handing the screen back failed", w.info.said());
    }
    let s = lock(&w.shared.status);
    if s.state == LcdState::Error {
        tracing::warn!("{}: closed after an error: {}", w.info.said(), s.error.as_deref().unwrap_or("unknown"));
    } else {
        tracing::info!("{}: closed, as asked", w.info.said());
    }
}

/// Why a screen doesn't show what the user chose, when it can't: one sentence for
/// its status. Without it the screen would fall back to its default, the panel's own
/// screen, with no word about it.
pub fn unavailable(s: &LcdSettings, info: &LcdInfo, caps: &LcdCapabilities) -> Option<&'static str> {
    let mode = s.mode.filter(|m| !super::available_modes(caps).contains(m))?;
    Some(match (mode, super::Needs::of(mode, info)) {
        (_, super::Needs::StreamingFirmware) => {
            "The dashboard can't be shown: Candela has no record of the streaming firmware on this panel."
        }
        (LcdModeName::Dashboard, _) => "This screen can't show the dashboard chosen for it.",
        _ => "This screen can't show what was chosen for it.",
    })
}

impl Worker {
    pub(super) fn new(
        device: Box<dyn LcdDevice>,
        shared: Arc<Shared>,
        env: LcdEnv,
        self_preview: bool,
        applied_options: BTreeMap<String, Value>,
    ) -> Self {
        let info = device.info().clone();
        let caps = device.capabilities();
        let (version, settings) = shared.settings();
        let eff = effective(&settings, &info, &caps);
        let keepalive = caps
            .keepalive_ms
            .map(|ms| Duration::from_millis((ms as u64 / 2).max(50)));
        let now = Instant::now();
        let tries = shared.tries.clone();
        let unsure_slots = env.slots_written.of(&info.id);
        lock(&shared.status).unsure_slots.clone_from(&unsure_slots);
        Self {
            device,
            shared,
            env,
            self_preview,
            slot_names: slot_bindings(&eff.slots),
            info,
            caps,
            version,
            settings,
            eff,
            applied_options,
            applied: None,
            applied_brightness: None,
            slept: false,
            mode_retry_at: None,
            brightness_retry_at: None,
            dash: None,
            running: (Vec::new(), None),
            shown: None,
            turn: (0, None),
            resting: Vec::new(),
            t0: now,
            next_frame: now,
            next_slots: now,
            keepalive,
            next_keepalive: keepalive.map(|k| now + k),
            next_readings: now,
            published: Vec::new(),
            errors: 0,
            window: (now, 0),
            started: false,
            live_failures: 0,
            live_retry_at: None,
            live_note: None,
            live_entered_at: None,
            tries,
            restart: false,
            mode_error: None,
            unavailable: None,
            unsure_slots,
            beat: (now, 0),
            warned: None,
            away: None,
            black_at: None,
            lit: Default::default(),
            care_since: now,
            touches: super::touches(),
        }
    }

    /// Logs a warning, unless the same text was logged less than [`LOG_REMINDER`]
    /// ago (then only at debug level).
    fn warn_once(&mut self, text: String) {
        let now = Instant::now();
        let again = self
            .warned
            .as_ref()
            .is_some_and(|(t, at)| *t == text && now.saturating_duration_since(*at) < LOG_REMINDER);
        if again {
            tracing::debug!("{}: {text} (again)", self.info.said());
            return;
        }
        tracing::warn!("{}: {text}", self.info.said());
        self.warned = Some((text, now));
    }

    /// The driver left the live mode after a failed picture (`e`): no frames until
    /// the live mode is entered again after the next pause.
    fn live_stopped(&mut self, now: Instant, e: &DeviceError) {
        if let Some(tries) = self.tries.clone() {
            self.panel_stopped(now, &tries, e);
            return;
        }
        self.live_failures += 1;
        let pause = live_pause(self.live_failures);
        self.live_retry_at = Some(now + pause);
        self.live_entered_at = None;
        // Not live any more: `ensure_mode` switches back once the pause is over.
        self.applied = None;
        if let Some(d) = &mut self.dash {
            d.renderer.invalidate();
            d.stable = false;
        }
        let note = format!(
            "live pictures stopped after an error ({e}); the screen shows its built-in picture; trying again in {}",
            plain_pause(pause)
        );
        self.warn_once(if self.live_failures == 1 {
            note.clone()
        } else {
            format!("{note} ({} failures in a row)", self.live_failures)
        });
        let mut s = lock(&self.shared.status);
        s.error = Some(note.clone());
        s.fps = 0.0;
        s.live_stopped = true;
        drop(s);
        self.live_note = Some(note);
    }

    /// The ASUS panel's picture or mode failed: nothing is sent until the next try.
    fn panel_stopped(&mut self, now: Instant, tries: &PanelTries, e: &DeviceError) {
        // Failing took a while (timeouts), which `now` doesn't have in it.
        tries.fail(now.max(Instant::now()), Reason::NoAnswer, &e.to_string());
        self.applied = None;
        // What was drawn last isn't on the panel any more.
        self.dash = None;
        self.shared.preview.set(None);
        let note = format!("it doesn't answer ({e})");
        let mut s = lock(&self.shared.status);
        s.error = Some(note.clone());
        s.fps = 0.0;
        s.live_stopped = self.target() == Target::Live;
        drop(s);
        self.live_note = Some(note);
    }

    /// Whether the ASUS panel is left alone now, between two tries or after the last.
    fn rests(&self, now: Instant) -> bool {
        self.tries.as_ref().is_some_and(|t| t.rests(now))
    }

    /// When a switch to the target may be tried: after a failed switch's pause, and
    /// for live pictures that stopped after an error, after their pause.
    fn switch_at(&self, now: Instant) -> Instant {
        if self.rests(now) {
            return self.tries.as_ref().and_then(|t| t.next()).unwrap_or(now + RESTING_WAIT);
        }
        let mut at = self.mode_retry_at.unwrap_or(now);
        if let Some(t) = self.live_retry_at
            && self.target() == Target::Live
        {
            at = at.max(t);
        }
        at
    }

    /// The same screen with a fresh worker state (after a crash): its readings off
    /// the signal bus, nothing counted as sent.
    fn afresh(mut self) -> Self {
        if !self.published.is_empty() {
            let mut bus = lock(&self.env.signals);
            for name in self.published.drain(..) {
                bus.remove_prefix(&name);
            }
        }
        Worker::new(
            self.device,
            self.shared,
            self.env,
            self.self_preview,
            self.applied_options,
        )
    }

    /// What the status says while no command fails: why the screen doesn't show what
    /// it should, if so.
    fn standing_error(&self) -> Option<String> {
        self.live_note
            .clone()
            .or_else(|| self.mode_error.clone())
            .or_else(|| self.unavailable.map(String::from))
    }

    /// Notes (and logs, when it is news) whether the screen can do what was chosen.
    fn check_choice(&mut self) {
        let why = unavailable(&self.settings, &self.info, &self.caps);
        if why == self.unavailable {
            return;
        }
        self.unavailable = why;
        if let Some(why) = why {
            tracing::warn!("{}: {why} It shows {} instead", self.info.said(), self.eff.mode.as_str());
        }
        let error = self.standing_error();
        lock(&self.shared.status).error = error;
    }

    /// The [`BEAT`] line.
    fn log_beat(&mut self, now: Instant) {
        if now.saturating_duration_since(self.beat.0) < BEAT {
            return;
        }
        let error = lock(&self.shared.status).error.clone();
        tracing::debug!(
            "{}: chosen {}, in effect {}, on the screen {}; {} pictures in the last {} min{}",
            self.info.said(),
            self.settings.mode.map_or("nothing", LcdModeName::as_str),
            self.eff.mode.as_str(),
            match &self.applied {
                Some(Target::Live) => "live pictures".to_string(),
                Some(Target::Set(m)) => format!("{m:?}"),
                Some(Target::Idle) => "left as it is".to_string(),
                None => "not switched yet".to_string(),
            },
            self.beat.1,
            BEAT.as_secs() / 60,
            error.map(|e| format!("; {e}")).unwrap_or_default()
        );
        self.beat = (now, 0);
    }

    /// Whether the screen is left alone until a mode that needs it is chosen.
    pub(super) fn waits_for_a_mode(&self) -> bool {
        self.eff.mode == LcdModeName::Idle && !self.caps.has_device_mode
    }

    /// Starts the screen. Returns `false` when it failed (the state says why).
    pub(super) fn start(&mut self) -> bool {
        self.shared.set_state(LcdState::Starting, None);
        if let Err(e) = self.device.start() {
            let msg = match e {
                DeviceError::Disconnected => "disconnected; rescan after plugging it in again".to_string(),
                e => format!("start failed: {e}"),
            };
            self.shared.set_state(LcdState::Error, Some(msg));
            return false;
        }
        self.started = true;
        self.shared.started.store(true, Ordering::SeqCst);
        // `start` may have learnt more about the device (its firmware version).
        self.refresh_view();
        true
    }

    /// Starts a screen that was left alone, now that it is needed.
    fn ensure_started(&mut self) -> DeviceResult<()> {
        if self.started {
            return Ok(());
        }
        self.shared.set_state(LcdState::Starting, None);
        let r = self.device.start();
        self.shared.set_state(LcdState::Running, self.standing_error());
        r?;
        self.started = true;
        self.shared.started.store(true, Ordering::SeqCst);
        self.refresh_view();
        let now = Instant::now();
        self.next_keepalive = self.keepalive.map(|k| now + k);
        self.next_readings = now;
        Ok(())
    }

    fn run_loop(&mut self) {
        if self.shared.take_stop() {
            return;
        }
        self.shared.set_state(LcdState::Running, None);
        let (version, settings) = self.shared.settings();
        self.set_settings(version, settings, Instant::now());
        loop {
            let wait = self.next_wake(Instant::now());
            let mail = self.shared.wait(wait, self.version);
            if mail.stop {
                break;
            }
            for cmd in mail.commands {
                self.handle(cmd);
            }
            if let Some((version, settings)) = mail.settings {
                self.set_settings(version, settings, Instant::now());
            }
            if mail.woke && !self.woke(Instant::now()) {
                break;
            }
            if !self.tick(Instant::now()) {
                break;
            }
        }
    }

    /// The PC slept, and the screen may have lost its power: starts it again and has
    /// everything sent anew, the mode, the brightness (a driver whose panel may store
    /// it skips one it sent already) and the whole picture. It isn't stopped first:
    /// that could show its own picture for a moment, or close it for good. A screen
    /// left alone stays alone. Returns `false` when it failed: the worker ends, and
    /// the screen is opened again.
    pub(super) fn woke(&mut self, now: Instant) -> bool {
        if !self.started || self.target() == Target::Idle {
            return true;
        }
        if self.rests(now) {
            self.restart = true;
            return true;
        }
        tracing::info!("{}: the PC slept; starting the screen afresh", self.info.said());
        if !self.start() {
            return false;
        }
        self.shared.set_state(LcdState::Running, self.standing_error());
        self.slept = true;
        self.applied = None;
        self.applied_brightness = None;
        self.recompute(now);
        true
    }

    /// Hands the screen back (as its driver's `stop` decides), takes its readings off
    /// the signal bus and records the final state.
    pub(super) fn finish(&mut self) {
        if self.started && let Err(e) = self.device.stop() {
            tracing::warn!("{}: stop failed: {e}", self.info.said());
        }
        if !self.published.is_empty() {
            let mut bus = lock(&self.env.signals);
            for name in self.published.drain(..) {
                bus.remove_prefix(&name);
            }
        }
        lock(&self.shared.readings).clear();
        self.env.lighting.unwant(&self.info.id);
        if !self.self_preview {
            self.shared.preview.set(None);
        }
        let mut s = lock(&self.shared.status);
        if s.state != LcdState::Error {
            s.state = LcdState::Stopped;
            s.error = None;
        }
        s.fps = 0.0;
    }

    /// New desired settings.
    pub(super) fn set_settings(&mut self, version: u64, settings: Arc<LcdSettings>, now: Instant) {
        self.version = version;
        self.settings = settings;
        self.sync_options(now);
        self.recompute(now);
    }

    /// Re-derives the effective settings (after a settings or option change).
    fn recompute(&mut self, now: Instant) {
        let eff = effective(&self.settings, &self.info, &self.caps);
        // The user chose something else: the ASUS panel's tries start over with it.
        if eff.mode != self.eff.mode
            && let Some(t) = &self.tries
        {
            t.again(now);
        }
        if eff.slots != self.eff.slots {
            self.slot_names = slot_bindings(&eff.slots);
        }
        if eff.mode != self.eff.mode || eff.slots != self.eff.slots {
            self.next_slots = now;
        }
        if eff.layout != self.eff.layout {
            // The one being worked on stays on the screen for a while.
            self.turn = (0, Some(now + eff.turn_every.max(TURN_HOLD)));
        } else if eff.turn != self.eff.turn || eff.turn_every != self.eff.turn_every {
            self.turn = (0, None);
        }
        self.eff = eff;
        self.resting.retain(|(d, _)| wanted(&self.eff, &self.running.0, &d.layout));
        self.check_choice();
        self.shown = None;
        self.mode_retry_at = None;
        self.brightness_retry_at = None;
        self.next_frame = now;
    }

    /// Applies options whose saved value differs from what the device has: values
    /// saved while the screen was starting (or reset to their default).
    fn sync_options(&mut self, now: Instant) {
        let keys: BTreeSet<String> = self
            .settings
            .options
            .keys()
            .chain(self.applied_options.keys())
            .cloned()
            .collect();
        let mut changed = false;
        for key in keys {
            let want = self.settings.options.get(&key).cloned();
            if want.as_ref() == self.applied_options.get(&key) {
                continue;
            }
            let value = match &want {
                Some(v) => v.clone(),
                None => match self.device.options().into_iter().find(|o| o.key == key) {
                    Some(o) => o.default,
                    None => {
                        self.applied_options.remove(&key);
                        continue;
                    }
                },
            };
            if let Err(e) = self.device.set_option(&key, &value) {
                lock(&self.shared.status).note(format!("could not apply option {key} = {value}: {e}"));
            } else {
                changed = true;
            }
            match want {
                Some(v) => self.applied_options.insert(key, v),
                None => self.applied_options.remove(&key),
            };
        }
        if changed {
            self.after_option_change(now);
        }
    }

    /// Reads back what an option may have changed (the Lian Li HID screens' shape).
    fn after_option_change(&mut self, now: Instant) {
        self.refresh_view();
        // The picture again, whatever the option: a screen that only remembers it (a
        // rotation) shows it with the next picture, and an unchanged one isn't sent.
        if let Some(d) = &mut self.dash {
            if d.shape != self.info.shape {
                d.renderer.set_shape(self.info.shape);
                d.shape = self.info.shape;
            }
            d.renderer.invalidate();
            d.stable = false;
        }
        self.recompute(now);
    }

    fn refresh_view(&mut self) {
        self.info = self.device.info().clone();
        self.caps = self.device.capabilities();
        *lock(&self.shared.view) = View {
            info: self.info.clone(),
            caps: self.caps.clone(),
            options: self.device.options(),
            oled: self.device.oled(),
        };
    }

    /// What the screen should show now: the user's choice, unless it is off while
    /// nobody is there (the driver's own Off, else black pictures, see
    /// [`Worker::black`]).
    fn target(&self) -> Target {
        let chosen = self.chosen();
        if self.away != Some(0) || chosen == Target::Idle {
            return chosen;
        }
        if self.caps.can_turn_off {
            Target::Set(LcdMode::Off)
        } else if self.caps.live.is_some() {
            Target::Live
        } else {
            chosen
        }
    }

    /// What the user chose.
    fn chosen(&self) -> Target {
        let e = &self.eff;
        match e.mode {
            LcdModeName::Dashboard => Target::Live,
            LcdModeName::HardwareMonitor => Target::Set(LcdMode::HardwareMonitor {
                layout: e.hw_layout.clone().unwrap_or_default(),
                theme: e.hw_theme.unwrap_or(1),
            }),
            LcdModeName::Wallpaper => Target::Set(LcdMode::BuiltinWallpaper { index: e.wallpaper }),
            // A slot whose writing didn't end well may hold a broken picture, which can
            // crash the panel's decoder: the built-in wallpaper the driver falls back to.
            LcdModeName::FlashImage if self.unsure_slots.contains(&e.flash_slot) => {
                Target::Set(LcdMode::BuiltinWallpaper { index: 0 })
            }
            LcdModeName::FlashImage => Target::Set(LcdMode::FlashImage { slot: e.flash_slot }),
            LcdModeName::Animation => Target::Set(LcdMode::BuiltinAnimation { index: e.animation }),
            LcdModeName::Device if self.caps.has_device_mode => Target::Set(LcdMode::Device),
            LcdModeName::Device | LcdModeName::Idle => Target::Idle,
            LcdModeName::Off => Target::Set(LcdMode::Off),
        }
    }

    /// Whether the device must be switched to another mode.
    fn wants_switch(&self) -> bool {
        self.applied.as_ref() != Some(&self.target())
    }

    /// When the worker should look again.
    fn next_wake(&self, now: Instant) -> Duration {
        // A dashboard window nobody watches rests until a viewer wakes it.
        let resting = !self.shared.preview.watched(now);
        let mut due = now + if resting { RESTING_WAIT } else { MAX_WAIT };
        match &self.applied {
            Some(Target::Live) if !resting => due = due.min(self.next_frame),
            Some(Target::Set(LcdMode::HardwareMonitor { .. })) => due = due.min(self.next_slots),
            _ => {}
        }
        if self.wants_switch() {
            due = due.min(self.switch_at(now));
        }
        if let Some(k) = self.next_keepalive {
            due = due.min(k);
        }
        if !resting {
            due = due.min(self.next_readings);
        }
        due.saturating_duration_since(now)
    }

    /// Does whatever is due. Returns `false` when the worker must end.
    pub(super) fn tick(&mut self, now: Instant) -> bool {
        self.log_beat(now);
        let away = self.shared.away.get();
        if away != self.away {
            self.away = away;
            self.black_at = None;
            // The whole picture again at once: darkened, black or as usual.
            if let Some(d) = &mut self.dash {
                d.renderer.invalidate();
                d.stable = false;
            }
            self.next_frame = now;
        }
        let r = self.ensure_mode(now);
        if !self.io(r) {
            return false;
        }
        if !self.started {
            return true; // Left alone: no I/O at all.
        }
        if self.rests(now) {
            return true;
        }
        let r = self.ensure_brightness(now);
        if !self.io(r) {
            return false;
        }
        match self.applied.clone() {
            Some(Target::Live) if now >= self.next_frame && self.shared.preview.watched(now) => {
                let r = self.draw(now);
                if !self.io(r) {
                    return false;
                }
                // Drawn, or nothing changed: the picture is current for a viewer
                // who just came back.
                self.shared.preview.confirm();
            }
            Some(Target::Set(LcdMode::HardwareMonitor { .. })) if now >= self.next_slots => {
                self.next_slots = now + SLOT_INTERVAL;
                let r = self.send_slots();
                if !self.io(r) {
                    return false;
                }
            }
            _ => {}
        }
        if let (Some(k), Some(at)) = (self.keepalive, self.next_keepalive)
            && now >= at
        {
            self.next_keepalive = Some(now + k);
            let r = self.device.keepalive();
            if !self.io(r) {
                return false;
            }
        }
        if now >= self.next_readings {
            self.next_readings = now + READINGS_INTERVAL;
            self.publish_readings();
        }
        let elapsed = now.saturating_duration_since(self.window.0);
        if elapsed >= Duration::from_secs(1) {
            let mut s = lock(&self.shared.status);
            s.frames += self.window.1 as u64;
            s.fps = self.window.1 as f32 / elapsed.as_secs_f32();
            self.window = (now, 0);
        }
        // A dashboard window nobody watches draws nothing until it is watched again.
        if !self.shared.preview.watched(now) {
            let mut s = lock(&self.shared.status);
            s.frames += self.window.1 as u64;
            s.fps = 0.0;
            self.window = (now, 0);
        }
        if let Some(t) = &self.tries {
            t.runs(now, self.errors == 0 && !self.wants_switch());
        }
        true
    }

    /// Records an I/O result. Returns `false` when the worker must end.
    fn io(&mut self, r: DeviceResult<()>) -> bool {
        match r {
            Ok(()) => {
                if self.errors > 0 {
                    self.errors = 0;
                    let error = self.standing_error();
                    lock(&self.shared.status).error = error;
                }
                true
            }
            Err(DeviceError::Disconnected) => {
                self.shared.set_state(
                    LcdState::Error,
                    Some("disconnected; rescan after plugging it in again".into()),
                );
                false
            }
            Err(e) => {
                self.errors += 1;
                let fatal = self.errors >= MAX_ERRORS;
                // The first of a run and the last: the log says why a screen went
                // dark or was opened again, without one line per frame.
                if self.errors == 1 {
                    self.warn_once(e.to_string());
                } else if fatal {
                    tracing::warn!("{}: stopped after {} errors in a row, the last: {e}", self.info.said(), self.errors);
                } else {
                    tracing::debug!("{}: {e} ({} in a row)", self.info.said(), self.errors);
                }
                {
                    let mut s = lock(&self.shared.status);
                    s.error = Some(e.to_string());
                    if fatal {
                        s.state = LcdState::Error;
                        s.fps = 0.0;
                    }
                }
                if !fatal {
                    std::thread::sleep(ERROR_PAUSE);
                }
                !fatal
            }
        }
    }

    fn ensure_brightness(&mut self, now: Instant) -> DeviceResult<()> {
        if self.eff.brightness == self.applied_brightness
            || self.brightness_retry_at.is_some_and(|t| now < t)
        {
            return Ok(());
        }
        // Only the newest value is sent: slider drags coalesce here and in the driver.
        let r = match self.eff.brightness {
            Some(b) => self.device.set_brightness(b),
            None => Ok(()),
        };
        match &r {
            // A failed write is tried again a little later; one the screen can't do
            // at all is not.
            Err(e) if !matches!(e, DeviceError::Unsupported(_)) => {
                self.brightness_retry_at = Some(now + BRIGHTNESS_RETRY);
            }
            _ => {
                // Screens whose pictures carry the brightness (the ASUS panel) take it
                // with the next one: the picture again, at the screen's usual pace.
                if r.is_ok()
                    && self.eff.brightness.is_some()
                    && let Some(d) = &mut self.dash
                {
                    d.renderer.invalidate();
                    d.stable = false;
                }
                self.applied_brightness = self.eff.brightness;
                self.brightness_retry_at = None;
            }
        }
        r
    }

    fn ensure_mode(&mut self, now: Instant) -> DeviceResult<()> {
        if !self.wants_switch() || now < self.switch_at(now) {
            return Ok(());
        }
        if let Some(t) = &self.tries {
            t.begin_next(now);
            if std::mem::take(&mut self.restart) {
                if !self.start() {
                    return Err(DeviceError::Disconnected);
                }
                self.shared.set_state(LcdState::Running, self.standing_error());
                self.slept = true;
                self.applied_brightness = None;
            }
        }
        let target = self.target();
        if target != Target::Idle
            && let Err(e) = self.ensure_started()
        {
            self.mode_retry_at = Some(now + MODE_RETRY);
            self.mode_error = Some(e.to_string());
            return Err(e);
        }
        let r = match &target {
            Target::Live if self.slept || self.device.mode() != Some(LcdMode::Live) => self.device.set_mode(&LcdMode::Live),
            Target::Live | Target::Idle => Ok(()),
            Target::Set(m) => {
                // Slots first, so the panel's first picture already has its values.
                let slots = match m {
                    LcdMode::HardwareMonitor { .. } => self.send_slots(),
                    _ => Ok(()),
                };
                slots.and_then(|()| self.device.set_mode(m))
            }
        };
        if let Err(e) = r {
            if let Some(tries) = self.tries.clone()
                && !matches!(e, DeviceError::Disconnected)
            {
                self.panel_stopped(now, &tries, &e);
                return Ok(());
            }
            // Live pictures that stopped after an error and fail to come back: the
            // next, longer pause (a panel gone is `Disconnected` and ends the worker).
            if target == Target::Live && self.live_failures > 0 && !matches!(e, DeviceError::Disconnected) {
                self.live_stopped(now, &e);
                return Ok(());
            }
            self.mode_retry_at = Some(now + MODE_RETRY);
            // Stands in the status until the switch works, also between the tries.
            self.mode_error = Some(e.to_string());
            return Err(e);
        }
        if self.mode_error.take().is_some() {
            let error = self.standing_error();
            lock(&self.shared.status).error = error;
        }
        if target == Target::Live && self.live_note.take().is_some() {
            tracing::info!("{}: live pictures on again", self.info.said());
            self.live_entered_at = Some(now);
            let error = self.standing_error();
            let mut s = lock(&self.shared.status);
            s.error = error;
            s.live_stopped = false;
        }
        if target != Target::Live {
            // Another choice: what happened to live pictures before is over.
            self.live_failures = 0;
            self.live_retry_at = None;
            self.live_entered_at = None;
            if self.live_note.take().is_some() {
                let error = self.standing_error();
                let mut s = lock(&self.shared.status);
                s.error = error;
                s.live_stopped = false;
            }
        }
        self.live_retry_at = None;
        match &target {
            Target::Live => {
                if let Some(d) = &mut self.dash {
                    d.renderer.invalidate();
                    d.stable = false;
                }
                self.next_frame = now;
            }
            Target::Set(m) => {
                self.dash = None;
                self.resting.clear();
                if !self.self_preview {
                    self.shared.preview.set(None);
                }
                if matches!(m, LcdMode::HardwareMonitor { .. }) {
                    self.next_slots = now + SLOT_INTERVAL;
                }
            }
            Target::Idle => {
                self.dash = None;
                self.resting.clear();
            }
        }
        self.applied = Some(target);
        self.slept = false;
        self.mode_retry_at = None;
        let shown = match self.eff.mode {
            LcdModeName::FlashImage if self.unsure_slots.contains(&self.eff.flash_slot) => LcdModeName::Wallpaper,
            mode => mode,
        };
        lock(&self.shared.status).mode = Some(shown);
        Ok(())
    }

    /// Picks the layout to draw (`shown`): the screen's or the one whose turn it is,
    /// or a rule's while one of its programs runs, without the groups that don't show
    /// then. Only the programs the settings name are looked up, at most once a second;
    /// with none named, nothing is.
    fn choose_layout(&mut self, now: Instant) {
        let mut changed = self.take_turn(now) || self.shown.is_none();
        if self.shown.is_none() || self.running.1.is_none_or(|t| now.saturating_duration_since(t) >= PROGRAM_CHECK) {
            let running: Vec<String> = self.eff.programs().into_iter().filter(|p| (self.env.running)(p)).collect();
            changed |= running != self.running.0;
            self.running = (running, Some(now));
        }
        if changed {
            self.shown = self.eff.layout_for(&|p| runs(&self.running.0, p), self.turn.0);
        }
    }

    /// Goes on to the next of the layouts shown in turn when this one's time is over:
    /// whether it did.
    fn take_turn(&mut self, now: Instant) -> bool {
        if self.eff.turn.is_empty() {
            return false;
        }
        let next = Some(now + self.eff.turn_every);
        match self.turn.1 {
            None => self.turn.1 = next,
            Some(until) if now >= until => {
                self.turn = ((self.turn.0 + 1) % (self.eff.turn.len() + 1), next);
                return true;
            }
            Some(_) => {}
        }
        false
    }

    /// Draws the dashboard if it can have changed, and sends it if it did.
    fn draw(&mut self, now: Instant) -> DeviceResult<()> {
        let fps = self.eff.fps.unwrap_or(10.0).max(0.5);
        let interval = Duration::from_secs_f32(1.0 / fps);
        self.next_frame = if now.saturating_duration_since(self.next_frame) > interval {
            now + interval
        } else {
            self.next_frame + interval
        };
        if self.away == Some(0) {
            return self.black(now);
        }
        self.choose_layout(now);
        let Some(layout) = &self.shown else {
            return Ok(());
        };
        let scale = (self.eff.zoom, self.eff.text_scale);
        let size = (self.info.width, self.info.height);
        if self.dash.as_ref().is_none_or(|d| !d.is(layout, scale, size)) {
            let next = match self.resting.iter().position(|(d, _)| d.is(layout, scale, size)) {
                Some(i) => Ok(self.resting.swap_remove(i).0),
                None => Dashboard::new(&self.info, layout, scale),
            };
            match next {
                Ok(next) => {
                    self.care_since = now;
                    if let Some(mut old) = self.dash.replace(next)
                        && old.renderer.has_graphs()
                        && wanted(&self.eff, &self.running.0, &old.layout)
                    {
                        old.rest();
                        self.resting.push((old, None));
                    }
                }
                Err(e) => {
                    lock(&self.shared.status).error = Some(format!("layout: {e}"));
                    return Ok(());
                }
            }
        }
        let t = now.saturating_duration_since(self.t0);
        for (d, last) in &mut self.resting {
            if last.is_none_or(|l| now.saturating_duration_since(l) >= SAMPLE_EVERY) {
                *last = Some(now);
                d.renderer.sample(&self.env.values(&d.bindings), t);
            }
        }
        // The lighting's colours as they are at this frame (none: the layout's own).
        let lighting = self.lit.at(&self.env, &self.info.id, self.eff.lighting.as_ref(), size, now, t);
        let care = self.care(now);
        let window = self.info.driver == super::window::DRIVER;
        let Some(d) = &mut self.dash else {
            return Ok(());
        };
        if d.supply_pictures(&self.env) {
            d.stable = false;
        }
        let changed = d.renderer.set_lighting(lighting.clone());
        if changed {
            d.stable = false;
        }
        if changed | self.lit.moved() {
            let view = self.lit.view(&d.renderer, lighting.as_ref());
            let mut s = lock(&self.shared.status);
            if s.lighting != view {
                s.lighting = view;
            }
        }
        // The picture moves on or dims: the same one again, cared for anew.
        if care != d.care {
            d.renderer.invalidate();
            d.stable = false;
        }
        // The picture has stood for long: the same one again, should the screen have
        // left its live mode unnoticed.
        if let (Some(gap), Some(sent)) = (self.device.live_refresh(), d.last_sent)
            && now.saturating_duration_since(sent) >= gap
        {
            d.renderer.invalidate();
            d.stable = false;
        }
        let mut values = self.env.values(&d.bindings);
        if d.time {
            values.set_local_time(super::clock::now());
        }
        let force = d
            .last_render
            .is_none_or(|t| now.saturating_duration_since(t) >= FORCED_RENDER);
        // An animation's next frame is drawn at the screen's frame rate at most:
        // frames between two draws are skipped, so it keeps its own timing. Moving
        // elements (particles) are drawn at every frame. Values that changed below what
        // the screen shows (a number as printed, a gauge to the pixel) draw nothing; a
        // gauge's glide to a new reading draws until it stands exactly at it.
        if !force && d.stable && !d.renderer.animates() && d.renderer.looks_unchanged(&values, t) {
            self.shared.preview.mark_of_screen(self.lit.of_screen());
            return Ok(()); // It would look the same.
        }
        d.last_render = Some(now);
        let Some(frame) = d.renderer.render_changed_at(&values, t) else {
            d.stable = true;
            self.shared.preview.mark_of_screen(self.lit.of_screen());
            return Ok(());
        };
        d.stable = false;
        // Cared for against burn-in, and darkened while nobody is there (the preview
        // stays as it is, but a dashboard window's, which is what the window shows).
        let cared = care.map(|c| c.apply(&frame));
        let shown = cared.as_ref().unwrap_or(&frame);
        let dimmed = self.away.map(|p| shown.dimmed(p));
        match self.device.show_frame(dimmed.as_ref().unwrap_or(shown)) {
            Ok(()) => {
                d.stable = true;
                d.last_sent = Some(now);
                d.care = care;
                self.window.1 += 1;
                self.beat.1 += 1;
                let preview = match cared {
                    Some(c) if window => c,
                    _ => frame,
                };
                self.shared.preview.set_coloured(preview, self.lit.of_screen());
                if self.live_failures > 0
                    && self.live_entered_at.is_some_and(|t| now.saturating_duration_since(t) >= LIVE_HEALTHY)
                {
                    tracing::debug!("{}: live pictures went well again; pauses start afresh", self.info.said());
                    self.live_failures = 0;
                    self.live_entered_at = None;
                }
                Ok(())
            }
            // The driver left the live mode: it refuses frames until it is entered
            // again, after a pause.
            Err(e) if !matches!(e, DeviceError::Disconnected) && self.device.mode() != Some(LcdMode::Live) => {
                self.live_stopped(now, &e);
                Ok(())
            }
            Err(e) => {
                // Send this picture again next time.
                d.renderer.invalidate();
                Err(e)
            }
        }
    }

    /// The care against burn-in now, `None` when it is off for this screen (unset:
    /// on for an OLED panel). Somebody at the PC starts the wait for the dimming
    /// afresh.
    fn care(&mut self, now: Instant) -> Option<Care> {
        if !self.settings.burn_in.unwrap_or_else(|| self.device.oled()) {
            return None;
        }
        let touches = super::touches();
        if touches != self.touches {
            self.touches = touches;
            self.care_since = now;
        }
        Some(Care::at(now.saturating_duration_since(self.t0), now.saturating_duration_since(self.care_since)))
    }

    /// Off while nobody is there, on a screen without an Off of its own: a black
    /// picture, sent again only as often as the driver wants a picture or a
    /// keepalive.
    fn black(&mut self, now: Instant) -> DeviceResult<()> {
        let again = self.device.live_refresh().or(self.keepalive);
        self.next_frame = now + again.unwrap_or(RESTING_WAIT);
        if self.black_at.is_some_and(|t| again.is_none_or(|g| now.saturating_duration_since(t) < g)) {
            return Ok(());
        }
        self.device.show_frame(&Frame::solid(self.info.width, self.info.height, [0, 0, 0]))?;
        self.black_at = Some(now);
        self.window.1 += 1;
        Ok(())
    }

    /// Fills the hardware-monitor templates with current values and sends them.
    fn send_slots(&mut self) -> DeviceResult<()> {
        let mut values = self.env.values(&self.slot_names);
        if self.eff.slots.iter().any(|t| template_uses_time(&t.label) || template_uses_time(&t.value)) {
            values.set_local_time(super::clock::now());
        }
        let slots: Vec<HwSlot> = self
            .eff
            .slots
            .iter()
            .map(|t| HwSlot::new(format_template(&t.label, &values), format_template(&t.value, &values)))
            .collect();
        self.device.set_hw_monitor_slots(&slots)?;
        let (lmax, vmax) = self
            .caps
            .hw_monitor
            .as_ref()
            .map_or((usize::MAX, usize::MAX), |h| (h.label_max_bytes, h.value_max_bytes));
        lock(&self.shared.status).slots = slots
            .iter()
            .map(|s| HwSlot::new(truncate_utf8(&s.label, lmax), truncate_utf8(&s.value, vmax)))
            .collect();
        Ok(())
    }

    /// Puts the screen's readings (coolant temperature, pump speed) on the signal bus.
    fn publish_readings(&mut self) {
        let readings: Vec<(String, f32)> = self
            .device
            .readings()
            .into_iter()
            .filter(|(_, v)| v.is_finite())
            .collect();
        if readings.is_empty() && self.published.is_empty() {
            return;
        }
        let names: Vec<String> = readings.iter().map(|(n, _)| n.clone()).collect();
        {
            let mut bus = lock(&self.env.signals);
            for gone in self.published.iter().filter(|n| !names.contains(n)) {
                bus.remove_prefix(gone);
            }
            bus.extend(readings.iter().cloned());
        }
        self.published = names;
        *lock(&self.shared.readings) = readings;
    }

    pub(super) fn handle(&mut self, cmd: Command) {
        match cmd {
            Command::SetOption {
                key,
                value,
                reset,
                reply,
            } => {
                let r = self.device.set_option(&key, &value).map_err(|e| e.to_string());
                if r.is_ok() {
                    let options = self.device.options();
                    if reset {
                        self.applied_options.remove(&key);
                    } else {
                        let now_value = options
                            .iter()
                            .find(|o| o.key == key)
                            .map_or(value, |o| o.value.clone());
                        self.applied_options.insert(key, now_value);
                    }
                    self.after_option_change(Instant::now());
                }
                let _ = reply.send(r.map(|()| lock(&self.shared.view).options.clone()));
            }
            Command::FlashWrite {
                slot,
                image,
                consent,
                reply,
            } => {
                if let Err(e) = self.ensure_started() {
                    let _ = reply.send(Err(e));
                    return;
                }
                if let Err(e) = self.note_writing(slot) {
                    let _ = reply.send(Err(e));
                    return;
                }
                lock(&self.shared.status).flashing = true;
                let r = self.device.write_image_to_flash(slot, &image, consent);
                lock(&self.shared.status).flashing = false;
                self.left_live(&r);
                if r.is_ok() {
                    self.written(slot);
                    // The driver shows the new picture: that is the choice now.
                    self.switched_to(Target::Set(LcdMode::FlashImage { slot }), LcdModeName::FlashImage);
                    let (version, settings) = self.shared.edit_settings(|s| {
                        s.mode = Some(LcdModeName::FlashImage);
                        s.flash_slot = slot;
                    });
                    self.set_settings(version, settings, Instant::now());
                }
                let _ = reply.send(r);
            }
            Command::FlashErase { slot, consent, reply } => {
                if let Err(e) = self.ensure_started() {
                    let _ = reply.send(Err(e));
                    return;
                }
                if let Err(e) = self.note_writing(slot) {
                    let _ = reply.send(Err(e));
                    return;
                }
                lock(&self.shared.status).flashing = true;
                let r = self.device.erase_flash_image(slot, consent);
                lock(&self.shared.status).flashing = false;
                self.left_live(&r);
                if r.is_ok() {
                    self.written(slot);
                    // The driver falls back to built-in wallpaper 0. If the erased slot
                    // was the choice, that wallpaper is the choice now; any other choice
                    // is switched back to on the next tick.
                    self.switched_to(Target::Set(LcdMode::BuiltinWallpaper { index: 0 }), LcdModeName::Wallpaper);
                    if self.eff.mode == LcdModeName::FlashImage && self.eff.flash_slot == slot {
                        let (version, settings) = self.shared.edit_settings(|s| {
                            s.mode = Some(LcdModeName::Wallpaper);
                            s.wallpaper = 0;
                        });
                        self.set_settings(version, settings, Instant::now());
                    }
                }
                let _ = reply.send(r);
            }
        }
    }

    /// Notes on disk that `slot` is being written, before its first erase message: if
    /// the write doesn't end well the slot is never shown. Nothing is written when the
    /// note can't be kept.
    fn note_writing(&mut self, slot: u8) -> DeviceResult<()> {
        self.env.slots_written.begin(&self.info.id, slot).map_err(|e| {
            DeviceError::Io(format!("noting on disk that slot {} is being written, so nothing was written: {e}", u32::from(slot) + 1))
        })?;
        self.unsure_slots = self.env.slots_written.of(&self.info.id);
        lock(&self.shared.status).unsure_slots.clone_from(&self.unsure_slots);
        Ok(())
    }

    /// The driver leaves live pictures for a flash write or erase. After one that
    /// failed the live mode is entered again at once, not taken for a screen that
    /// stopped answering. Only then: what else was applied stays, so a slot that may
    /// hold a broken picture isn't switched to again.
    fn left_live(&mut self, r: &DeviceResult<()>) {
        if r.is_err() && self.applied == Some(Target::Live) {
            self.applied = None;
        }
    }

    /// `slot` was written or erased: it holds what Candela put there.
    fn written(&mut self, slot: u8) {
        self.env.slots_written.done(&self.info.id, slot);
        self.unsure_slots = self.env.slots_written.of(&self.info.id);
        lock(&self.shared.status).unsure_slots.clone_from(&self.unsure_slots);
    }

    /// The driver switched modes on its own (after a flash operation).
    fn switched_to(&mut self, target: Target, mode: LcdModeName) {
        self.applied = Some(target);
        self.dash = None;
        if !self.self_preview {
            self.shared.preview.set(None);
        }
        lock(&self.shared.status).mode = Some(mode);
    }
}

#[cfg(test)]
mod tests;
