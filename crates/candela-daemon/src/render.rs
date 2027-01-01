//! The render loop: one thread that renders the scene at the configured frame rate
//! and hands each device its frame.
//!
//! While nothing can change from one frame to the next (a still scene, see
//! [`candela_core::Engine::is_settled`], or the lights off with no preview open or
//! with the screen off) it
//! rests instead of drawing the same frame again and again. It wakes when something changes: the engine announces changes
//! to the scene, devices, brightness, highlights and output curves; events wake it
//! (see [`Wake`]), and so do devices that take frames again; while resting it looks
//! every 100 ms for a new live-preview client, Razer Chroma lighting and events that
//! thresholds fired, and every 33 ms at the signals the scene's parameters are bound
//! to (a value that goes stale counts as a change: the binding falls back). About
//! once a second it sends a frame anyway, which also takes what only a frame looks
//! at: whether sound and the song playing are still used (`audio.rs`).
//!
//! Devices that play uploaded loops (wireless fans, whose link carries only a few
//! frames a second) also get one cycle of their lighting (exact, or a seamless
//! loop of lighting that never repeats), or why there is none ([`CycleOffers`]).
//!
//! Devices that only take lighting that stands still
//! ([`candela_core::OutputMode::Still`]) get a frame once theirs has settled; while
//! an effect moves on them, one in a single colour that fits it ([`StillFrames`]).
//!
//! The lights are off while the brightness or the session's dimming (the screen
//! off, the PC locked: `session_events.rs`) is at zero
//! ([`candela_core::Engine::is_dark`]): screen capture and the scene's sound stop
//! then (screens that show sound values keep theirs), and a preview open in a
//! window is drawn at its own rate only.

use crate::config::StillShows;
use crate::devices::Show;
use crate::state::{AppState, EVENT_LOG_LEN, EventLogEntry, Live, lock};
use candela_core::{OwnEffect, Rgb};
use serde_json::json;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

mod views;

/// The game log's line for an event: what it started, or why nothing shows.
fn effect_line(ev: &candela_core::Event, effects: &[String], brightness: f32) -> String {
    let value = match ev.value {
        Some(v) if (v - 1.0).abs() > f32::EPSILON => format!(" (value {v})"),
        _ => String::new(),
    };
    let what = match effects {
        [] => "no effect: none is set up for this event (Lighting → Effects → Reactions)".to_string(),
        list => list.join("; "),
    };
    let dark = if !effects.is_empty() && brightness <= 0.0 { " (but the lighting is off, so nothing shows)" } else { "" };
    format!("{}{value} → {what}{dark}", ev.name)
}

pub fn spawn(state: Arc<AppState>) -> std::io::Result<JoinHandle<()>> {
    std::thread::Builder::new()
        .name("render".into())
        .spawn(move || run(state))
}

/// Preview frames for the website are capped at this rate.
const PREVIEW_INTERVAL: Duration = Duration::from_millis(33);
/// A preview or canvas picture is due this much before its interval is up, so a
/// frame that wakes a little early (the loop runs at 30 fps with the lights off,
/// or that is the frame rate set) doesn't leave it for the frame after.
const EARLY: Duration = Duration::from_millis(2);
/// The render loop draws at least this many frames a second (unless the rate set
/// is lower): what a device shows is at most a frame of this older than the
/// moment it is drawn for (33 ms; 17 ms at 60 frames a second).
const RATE_FLOOR: f32 = 30.0;
/// The render loop draws this many times as many frames as the fastest device
/// takes. Each device is then clearly slower than the loop: it drops a fifth of
/// the frames or more, so its worker shows it the lighting for the moment of each
/// write, drawn between two frames, as at 60 (see `worker::Sampler`), instead of
/// a device that keeps up with the loop most of the time and skips a frame now
/// and then (its motion would stutter by a frame each time).
const DEVICE_HEADROOM: f32 = 1.25;
/// The picture of the effect over the canvas goes out at most this often (15 a
/// second: enough for a backdrop, and a fraction of the LED preview's cost).
const CANVAS_INTERVAL: Duration = Duration::from_millis(66);
/// Cells across the longer side of that picture: it starts at the first, and
/// follows what the effect costs to draw between the others (see
/// [`views::Pictures::draw`]). Cheap effects get a fine picture, so hard edges
/// don't show as steps; costly ones keep the coarse one.
pub(crate) const CANVAS_CELLS: f32 = 96.0;
pub(crate) const CANVAS_CELLS_MIN: f32 = 64.0;
pub(crate) const CANVAS_CELLS_MAX: f32 = 256.0;
/// How long the pictures of one round may take on the render loop (all views
/// together, 15 rounds a second): past it they get coarser, under half of it finer.
pub(crate) const CANVAS_BUDGET: Duration = Duration::from_micros(2500);
/// While resting, a frame still goes out this often.
const KEEP_ALIVE: Duration = Duration::from_secs(1);
/// While resting, how often to look for what can't wake the loop itself: a new
/// live-preview client, a Razer Chroma app starting to light the devices.
const IDLE_POLL: Duration = Duration::from_millis(100);
/// How long lighting in a song's colours takes to change to the next song's.
const SONG_FADE: Duration = Duration::from_millis(1500);
/// While resting with parameters bound to signals, how often to look at those.
const SIGNAL_POLL: Duration = Duration::from_millis(33);

/// Wakes the render loop while it rests.
#[derive(Default)]
pub struct Wake {
    pending: Mutex<bool>,
    cv: Condvar,
}

impl Wake {
    /// Something changed: the render loop draws a frame now if it rests. Cheap, and
    /// it never waits, so it can be called with any lock held.
    pub fn wake(&self) {
        *lock(&self.pending) = true;
        self.cv.notify_one();
    }

    /// Before a frame: changes from now on wake the next rest.
    pub(crate) fn clear(&self) {
        *lock(&self.pending) = false;
    }

    /// Waits up to `timeout` for [`Wake::wake`]; returns whether it came.
    pub(crate) fn wait(&self, timeout: Duration) -> bool {
        let pending = lock(&self.pending);
        let (pending, _) = self
            .cv
            .wait_timeout_while(pending, timeout, |pending| !*pending)
            .unwrap_or_else(|e| e.into_inner());
        *pending
    }
}

/// What the last frame saw, to tell while resting whether something changed.
#[derive(Default)]
struct Seen {
    /// When it was drawn.
    at: Option<Instant>,
    /// Live-preview clients then.
    clients: usize,
    /// The signals the scene's parameters are bound to, and their values then.
    signals: Vec<(String, Option<f32>)>,
    /// The states that reactions showing a still picture hold for, and whether each
    /// lasted then (see [`candela_core::Engine::held_states`]).
    holds: Vec<(String, bool)>,
    /// The lights were off: only changes from outside the engine matter.
    dark: bool,
}

/// Rests until something may have changed since the frame `seen` describes: a
/// [`Wake`], a new live-preview client, Chroma lighting, an event a threshold fired,
/// a bound signal's value (stale reads as none), the end of a state a reaction holds
/// for, shutting down, or the keep-alive frame being due.
fn rest(state: &AppState, wake: &Wake, seen: &Seen) {
    let deadline = seen.at.unwrap_or_else(Instant::now) + KEEP_ALIVE;
    let poll = if seen.signals.is_empty() && seen.holds.is_empty() { IDLE_POLL } else { SIGNAL_POLL };
    loop {
        let now = Instant::now();
        if now >= deadline || state.shutdown.load(Ordering::Relaxed) {
            return;
        }
        if wake.wait(poll.min(deadline - now)) {
            return;
        }
        if state.live_clients.load(Ordering::Relaxed) > seen.clients {
            return;
        }
        if !seen.dark && state.chroma.current_frame().is_some_and(|f| !f.is_empty()) {
            return;
        }
        let bus = lock(&state.signals);
        // Thresholds fire as values come in, which wakes nothing: shown at once all
        // the same, like any other event.
        if bus.has_events() || seen.signals.iter().any(|(name, value)| bus.get(name) != *value) {
            return;
        }
        if seen.holds.iter().any(|(name, on)| bus.holds(name) != *on) {
            return;
        }
    }
}

/// The grid for the picture of the canvas part `view`: `cells` across its longer
/// side, the other side in proportion (the canvas is `CANVAS_W` × `CANVAS_H` units).
fn grid_size(view: [f32; 4], cells: f32) -> (usize, usize) {
    use candela_core::layout::{CANVAS_H, CANVAS_W};
    let w = ((view[2] - view[0]) * CANVAS_W).abs().max(1e-3);
    let h = ((view[3] - view[1]) * CANVAS_H).abs().max(1e-3);
    let k = cells / w.max(h);
    (((w * k).round() as usize).max(1), ((h * k).round() as usize).max(1))
}

/// How often the render loop looks whether a device that plays loops needs a new
/// cycle of its lighting.
const CYCLE_CHECK: Duration = Duration::from_millis(100);
/// After a change that follows another within this long (a slider being dragged
/// changes the scene many times a second), a device's cycle waits until what it
/// depends on has stood still this long. The first change after a rest goes at
/// once, and so do flashes starting or ending.
const CYCLE_SETTLE: Duration = Duration::from_millis(400);
/// How often an exact cycle's phase is looked at again: the device plays it on
/// its own clock, and a render loop that fell behind moves the lighting's phase.
/// Only if it moved does the cycle go again, as it was, started anew. (A
/// seamless one isn't looked at: its phase doesn't matter.)
const CYCLE_REOFFER: Duration = Duration::from_secs(10);
/// The longest exact cycle worked out, in seconds (laps over 20 s get fewer frames
/// a second): a slow colour cycle or breathing through six colours fits a wireless
/// fan's memory; longer ones get a seamless loop. One that doesn't fit after all is
/// sent live by the driver.
const CYCLE_LONGEST_S: f64 = 60.0;

/// What a device's cycle depends on besides its LEDs: the engine's revision
/// (scene, devices, brightness, curves, highlights), the dimming, what draws
/// over the device's lighting for a while, and how often the device was started.
#[derive(Clone, Debug, PartialEq)]
struct CycleKey {
    engine_index: usize,
    revision: u64,
    dim: u32,
    /// What draws over its lighting for a while: a flash, a fade, a game,
    /// identifying it (see [`candela_core::Engine::overlay`]).
    overlay: Option<&'static str>,
    /// A device started again (after sleep, a pause, an error) has forgotten its
    /// loop.
    starts: u64,
}

/// What went to a device last.
struct Sent {
    key: CycleKey,
    at: Instant,
    /// The exact cycle that went, whose phase is looked at again now and then
    /// (`None`: a seamless loop, or why there is none).
    cycle: Option<candela_core::LightCycle>,
}

/// What a device that plays loops needs now (see [`CycleOffers::due`]).
#[derive(Debug, PartialEq)]
enum Due {
    /// A cycle worked out anew.
    New,
    /// The exact cycle it has, if the lighting moved in it (see
    /// [`CycleOffers::moved`]).
    Again,
}

/// Cycles offered to the devices that play loops (see
/// [`candela_core::Device::offer_cycle`]), by device key
/// ([`crate::devices::DeviceManager::frame_keys`]).
#[derive(Default)]
struct CycleOffers {
    /// What the key was when last looked at, and since when.
    seen: std::collections::HashMap<u64, (CycleKey, Instant)>,
    sent: std::collections::HashMap<u64, Sent>,
    next_check: Option<Instant>,
}

impl CycleOffers {
    /// What device `index` should be offered now, its key being `key`.
    fn due(&mut self, index: u64, key: CycleKey, now: Instant) -> Option<Due> {
        let (since, rested) = match self.seen.get(&index) {
            Some((k, since)) if *k == key => (*since, false),
            before => {
                let rested = before.is_none_or(|(_, since)| now >= *since + CYCLE_SETTLE);
                self.seen.insert(index, (key.clone(), now));
                (now, rested)
            }
        };
        let settled = now >= since + CYCLE_SETTLE;
        let due = match self.sent.get_mut(&index) {
            Some(s) if s.key != key => (settled || rested || s.key.overlay != key.overlay).then_some(Due::New),
            Some(s) if s.cycle.is_some() && now >= s.at + CYCLE_REOFFER => {
                s.at = now;
                Some(Due::Again)
            }
            Some(_) => None,
            None => Some(Due::New),
        };
        if due == Some(Due::New) {
            self.sent.insert(index, Sent { key, at: now, cycle: None });
        }
        due
    }

    /// The cycle that went to device `index` just now: kept if it is an exact one.
    fn sent_cycle(&mut self, index: u64, cycle: Option<&candela_core::LightCycle>) {
        if let Some(s) = self.sent.get_mut(&index) {
            s.cycle = cycle.filter(|c| c.exact).cloned();
        }
    }

    /// The exact cycle that went to device `index`, started where the lighting
    /// stands in it at `now` (`elapsed`: [`candela_core::Engine::elapsed`] then),
    /// if that moved by half a frame or more; `None` if it didn't.
    fn moved(&mut self, index: u64, elapsed: f64, now: Instant) -> Option<candela_core::LightCycle> {
        let cycle = self.sent.get_mut(&index)?.cycle.as_mut()?;
        let period = cycle.period.as_secs_f64();
        let start = cycle_start(now, elapsed.rem_euclid(period), period);
        let shift = if start >= cycle.start {
            (start - cycle.start).as_secs_f64()
        } else {
            -(cycle.start - start).as_secs_f64()
        };
        let laps = shift / period;
        if (laps - laps.round()).abs() * (cycle.frames.len() as f64) < 0.5 {
            return None;
        }
        cycle.start = start;
        Some(cycle.clone())
    }
}

/// When a cycle `period` seconds long started, the lighting standing `offset`
/// seconds into it at `now`.
fn cycle_start(now: Instant, offset: f64, period: f64) -> Instant {
    let secs = |s: f64| Duration::try_from_secs_f64(s).unwrap_or_default();
    now.checked_sub(secs(offset)).unwrap_or_else(|| now + secs(period - offset))
}

/// How long the lighting of a device that only takes what stands still has to be
/// the same before it goes out: a colour picked by dragging goes once, not on the
/// way.
const STILL_SETTLE: Duration = Duration::from_millis(900);

/// A frame's values before rounding, in 8.8 fixed point (see `devices::Posted::fine`).
type Fine = Vec<[u16; 3]>;

/// What a device that only takes lighting that stands still shows.
#[derive(Clone, Debug, PartialEq)]
enum Look {
    /// What the engine draws on it: that stands still.
    Drawn,
    /// This frame in one colour: the accent, or the one that fits lighting that moves
    /// (see [`candela_core::Engine::one_colour`]).
    Flat(Rgb, Show),
    /// The effect of its own that comes closest to lighting that moves (see
    /// [`candela_core::Engine::own_play`]).
    Own(Show),
    /// What it shows already: its lighting moves, and there is no colour for it.
    Keep,
}

impl Look {
    /// `shows`: the user's choice for the device, which has the effects `own`.
    fn of(engine: &candela_core::Engine, device: usize, shows: StillShows, own: &[OwnEffect]) -> Self {
        let frame = |colour| {
            let mut frame = Vec::new();
            engine.flat_frame(device, colour, &mut frame);
            Show::Frame(frame)
        };
        if shows == StillShows::Accent
            && !engine.lights_off(device)
            && let Some(accent) = engine.accent()
        {
            return Look::Flat(accent, frame(accent));
        }
        if engine.stands_still(device) {
            return Look::Drawn;
        }
        if shows == StillShows::Effect
            && let Some(play) = engine.own_play(device, own)
        {
            // Dark, it gets a frame: no effect plays without light.
            return Look::Own(if play.brightness > 0.0 { Show::Own(play) } else { frame(Rgb::BLACK) });
        }
        engine.one_colour(device).map_or(Look::Keep, |colour| Look::Flat(colour, frame(colour)))
    }
}

/// What devices that only take lighting that stands still get
/// ([`candela_core::OutputMode::Still`]), by device key.
#[derive(Default)]
struct StillFrames(std::collections::HashMap<u64, StillFrame>);

struct StillFrame {
    /// The engine's revision `look` was worked out for.
    revision: u64,
    look: Look,
    /// What it last came to, and since when it has been the same.
    show: Option<(Show, Instant)>,
    /// When that last went to the device's worker.
    posted: Option<Instant>,
}

impl StillFrames {
    /// What goes to device `key` now, if anything: `drawn` (what the engine draws on
    /// it) or what stands in for it, once it has been the same for [`STILL_SETTLE`]. It
    /// goes again every [`KEEP_ALIVE`], as the worker leaves out one that comes too soon
    /// after the last or repeats it. `look` is only asked when the engine's `revision`
    /// changed; `overlay`: something draws over the lighting for a while.
    fn due(&mut self, key: u64, revision: u64, look: impl FnOnce() -> Look, overlay: bool, drawn: &[Rgb], now: Instant) -> Option<&Show> {
        let s = self.0.entry(key).or_insert_with(|| StillFrame { revision: u64::MAX, look: Look::Keep, show: None, posted: None });
        if overlay {
            // A flash or a fade: what is under it counts again once it is over.
            (s.revision, s.look, s.show) = (u64::MAX, Look::Keep, None);
            return None;
        }
        if s.revision != revision {
            (s.revision, s.look) = (revision, look());
        }
        let last = s.show.as_ref().map(|(show, _)| show);
        let new = match &s.look {
            Look::Drawn if matches!(last, Some(Show::Frame(frame)) if frame == drawn) => None,
            Look::Drawn => Some(Show::Frame(drawn.to_vec())),
            Look::Flat(_, show) | Look::Own(show) => (last != Some(show)).then(|| show.clone()),
            Look::Keep => {
                s.show = None;
                return None;
            }
        };
        if let Some(show) = new {
            s.show = Some((show, now));
            s.posted = None;
        }
        let (show, since) = s.show.as_ref()?;
        if now < *since + STILL_SETTLE || s.posted.is_some_and(|at| now < at + KEEP_ALIVE - EARLY) {
            return None;
        }
        s.posted = Some(now);
        Some(show)
    }

    /// The one colour device `key` shows in place of what the engine draws on it.
    fn flat(&self, key: u64) -> Option<Rgb> {
        match self.0.get(&key)?.look {
            Look::Flat(colour, _) => Some(colour),
            _ => None,
        }
    }
}

/// What went out of the picture of the effect over the canvas, so a still one is
/// sent once (and again with the keep-alive frame, or for a new request to
/// watch), not 15 times a second.
#[derive(Default)]
struct CanvasSent {
    /// Someone watched: the engine keeps a grid to free when nobody does.
    watched: bool,
    /// When the next picture may go out.
    next: Option<Instant>,
    /// The last message, when it went, and the requests to watch by then
    /// ([`crate::state::CanvasWatch::asks`]).
    last: Vec<u8>,
    at: Option<Instant>,
    asks: u64,
}

impl CanvasSent {
    /// The message for a picture just drawn, if it should go out: `[2u8][columns:
    /// u16 LE][rows: u16 LE][left, top, right, bottom: f32 LE][r, g, b per cell,
    /// row by row from the top left]`.
    fn frame(
        &mut self,
        view: [f32; 4],
        cols: usize,
        rows: usize,
        colors: &[candela_core::Color],
        asks: u64,
        now: Instant,
    ) -> Option<Vec<u8>> {
        self.watched = true;
        self.next = Some(next_after(self.next, CANVAS_INTERVAL, now));
        let mut bytes = Vec::with_capacity(21 + colors.len() * 3);
        bytes.push(2u8);
        bytes.extend_from_slice(&(cols as u16).to_le_bytes());
        bytes.extend_from_slice(&(rows as u16).to_le_bytes());
        for v in view {
            bytes.extend_from_slice(&v.to_le_bytes());
        }
        for c in colors {
            let c = c.to_rgb8();
            bytes.extend_from_slice(&[c.r, c.g, c.b]);
        }
        let due = self.at.is_none_or(|at| now >= at + KEEP_ALIVE);
        if bytes == self.last && asks == self.asks && !due {
            return None;
        }
        self.last.clone_from(&bytes);
        self.at = Some(now);
        self.asks = asks;
        Some(bytes)
    }
}

/// When the next preview or canvas picture is due after one that goes out at
/// `now` and was due at `due`: an interval after it was due, so they come as often
/// at any frame rate (at 40 frames a second a preview of 30 a second goes out at
/// three frames of four), but not sooner than half an interval after this one,
/// and an interval after it when it is late by more than an interval (a pause).
fn next_after(due: Option<Instant>, interval: Duration, now: Instant) -> Instant {
    match due.map(|d| d + interval) {
        Some(next) if next > now => next.max(now + interval / 2),
        _ => now + interval,
    }
}

/// The frames a second the render loop draws: the rate set, but no more than what
/// takes frames now needs. `devices` is the fastest rate of the devices that take
/// frames as they come ([`crate::devices::DeviceManager::frame_rate`]); the
/// loop draws [`DEVICE_HEADROOM`] times that. The preview on a page wants its 30
/// pictures a second, the canvas picture its 15. Never below [`RATE_FLOOR`]:
/// devices that only take lighting that stands still, loops for wireless fans,
/// events and the status go by the clock, not by frames.
fn frame_rate(set: f32, devices: Option<f32>, preview: bool, canvas: bool) -> f32 {
    let per_second = |interval: Duration| 1.0 / interval.as_secs_f32();
    let wanted = [
        devices.map(|d| d * DEVICE_HEADROOM),
        preview.then(|| per_second(PREVIEW_INTERVAL)),
        canvas.then(|| per_second(CANVAS_INTERVAL)),
    ];
    let wanted = wanted.into_iter().flatten().fold(RATE_FLOOR, f32::max);
    wanted.min(set.max(1.0))
}

fn run(state: Arc<AppState>) {
    let wake = Arc::clone(&state.render_wake);
    let mut last = Instant::now();
    let mut next = Instant::now();
    let mut buf: Vec<Rgb> = Vec::new();
    // With a dithering device's values before rounding (see `Engine::device_frame_fine`).
    let mut posts: Vec<(u64, Show, Option<Fine>)> = Vec::new();
    let mut fine = Vec::new();
    let mut next_preview = Instant::now();
    let mut next_status = Instant::now();
    let (mut window_start, mut window_frames, mut window_busy) =
        (Instant::now(), 0u32, Duration::ZERO);
    let mut resting = false;
    let mut seen = Seen::default();
    let mut canvas = views::Pictures::default();
    let mut offers = CycleOffers::default();
    let mut stills = StillFrames::default();
    // The last picture had no room for all its game effects and reactions.
    let mut crowded = false;
    let mut cycle_posts: Vec<(u64, Result<candela_core::LightCycle, String>)> = Vec::new();
    // The fastest device's rate, looked at again once a second (with the devices'
    // changes, see below): a device that comes or goes moves the rate within it.
    let mut device_rate = state.devices.frame_rate(state.fps());

    while !state.shutdown.load(Ordering::Relaxed) {
        // Effects move by the time between frames, not by frames: a change of rate
        // changes how often they are drawn, not how they move.
        let limit = frame_rate(
            state.fps(),
            device_rate,
            state.live_leds.load(Ordering::Acquire) > 0,
            state.canvas_watch.clients.load(Ordering::Relaxed) > 0,
        );
        let frame_time = Duration::from_secs_f32(1.0 / limit);
        if resting {
            rest(&state, &wake, &seen);
            if state.shutdown.load(Ordering::Relaxed) {
                break;
            }
            // Nothing moved while resting: the first frame back moves on by one
            // frame (a parameter starts gliding from where it was), not by the pause.
            let now = Instant::now();
            last = now.checked_sub(frame_time).unwrap_or(last);
            next = now;
        }
        wake.clear();
        let now = Instant::now();
        let dt = (now - last).as_secs_f32().min(0.25);
        last = now;
        let t = state.now_s();

        // A snapshot, which shares the values (let go of once the frame is drawn).
        let signals = lock(&state.signals).clone();
        let mut events = std::mem::take(&mut *lock(&state.pending_events));
        // Events of thresholds, fired as the values came in (`SignalBus::take_events`).
        events.extend(lock(&state.signals).take_events());
        let clients = state.live_clients.load(Ordering::Acquire);
        let viewers = state.live_leds.load(Ordering::Acquire);
        let want_preview = viewers > 0 && (now + EARLY >= next_preview || resting);
        let mut preview = None;
        let watchers = state.canvas_watch.clients.load(Ordering::Relaxed);
        let asks = state.canvas_watch.asks.load(Ordering::Relaxed);
        let want_canvas = watchers > 0 && (canvas.next.is_none_or(|next| now + EARLY >= next) || resting);
        let parts = if want_canvas { state.canvas_watch.pictures() } else { Vec::new() };
        let viewers_away = state.live_leds_away.load(Ordering::Acquire);
        let mut canvas_out = Vec::new();
        let mut logged = Vec::with_capacity(events.len());
        let settled;
        let lights_off;
        // Devices that play loops, looked up before the engine is locked.
        let looping = if offers.next_check.is_none_or(|t| now >= t) {
            offers.next_check = Some(now + CYCLE_CHECK);
            state.devices.cycle_devices()
        } else {
            Vec::new()
        };
        let dim = state.devices.dim().to_bits();
        let away = crate::session_events::away(&state);

        {
            let mut engine = lock(&state.engine);
            // The session's dimming scales the light in the engine, with the
            // brightness (see `Engine::set_dim`).
            engine.set_dim(f32::from_bits(dim));
            lights_off = engine.is_dark();
            for ev in events {
                let effects = engine.push_event_described(&ev, t);
                state.game_log.from("effects", effect_line(&ev, &effects, engine.master_brightness() * engine.dim()));
                logged.push(EventLogEntry {
                    at_s: t,
                    reactions: effects.len(),
                    event: ev,
                    effects,
                });
            }
            // Starts, stops or switches screen capture as the scene requires
            // (never blocks), and hands screen-ambience layers the latest picture.
            // With the lights off nothing needs it, nor with the screen off or the
            // PC locked: nobody looks, and the layers fade out as without a picture.
            let frame = lock(&state.screen).update(if lights_off || away { None } else { engine.screen_request() });
            engine.set_screen_frame(frame);
            engine.set_in_game(state.in_game.load(Ordering::Relaxed));
            // Likewise sound and the media session (see audio.rs; with the lights
            // off only screens that show their values keep them).
            state.audio.update(&engine, &state.signals);
            engine.set_album(&state.audio.texts().album(now), SONG_FADE);
            // The lighting of the game in charge, if any.
            engine.set_chroma(state.chroma.current_frame());
            engine.render(t, dt, &signals);
            if engine.is_crowded() != crowded {
                crowded = !crowded;
                if crowded {
                    tracing::info!("more game effects and reactions show at once than one picture has room for: trails are shorter, the lowest may be left out");
                } else {
                    tracing::debug!("the game effects and reactions fit into a picture again");
                }
            }
            // Each engine device's key in the device manager: a frame finds its
            // device by it wherever a scan has moved it in the list meanwhile.
            let map = lock(&state.engine_keys).clone();
            for (engine_index, &device_index) in map.iter().enumerate() {
                engine.device_frame_fine(engine_index, &mut buf, &mut fine);
                if engine.devices().get(engine_index).is_none_or(|d| d.output.still().is_none()) {
                    posts.push((device_index, Show::Frame(buf.clone()), (!fine.is_empty()).then(|| fine.clone())));
                    continue;
                }
                let look = || {
                    let choices = lock(&state.still_shows);
                    let (shows, own) = choices.get(&device_index).map_or((StillShows::Colour, &[][..]), |(shows, own)| (*shows, own));
                    Look::of(&engine, engine_index, shows, own)
                };
                let overlay = engine.overlay(engine_index).is_some();
                if let Some(show) = stills.due(device_index, engine.revision(), look, overlay, &buf, now) {
                    posts.push((device_index, show.clone(), None));
                }
            }
            // Screens in the lighting's colours take the lights (lcd/lighting.rs).
            crate::lcd::lighting::sample(&state, &engine, &|i| map.get(i).and_then(|&key| stills.flat(key)), now);
            let mut fresh = Vec::new();
            for &(device_index, fps, starts) in &looping {
                let Some(engine_index) = map.iter().position(|&d| d == device_index) else {
                    continue;
                };
                let key = CycleKey {
                    engine_index,
                    revision: engine.revision(),
                    dim,
                    overlay: engine.overlay(engine_index),
                    starts,
                };
                match offers.due(device_index, key, now) {
                    Some(Due::New) => fresh.push((device_index, engine_index, fps)),
                    Some(Due::Again) => {
                        if let Some(cycle) = offers.moved(device_index, engine.elapsed(), now) {
                            cycle_posts.push((device_index, Ok(cycle)));
                        }
                    }
                    None => {}
                }
            }
            if !fresh.is_empty() {
                // Worked out together: devices with cycles alike are drawn at once.
                let wanted: Vec<(usize, f32)> = fresh.iter().map(|&(_, engine_index, fps)| (engine_index, fps)).collect();
                let cycles = engine.device_cycles(&wanted, CYCLE_LONGEST_S, &signals);
                for (&(device_index, ..), cycle) in fresh.iter().zip(cycles) {
                    let cycle = cycle.map(|c| candela_core::LightCycle {
                        start: cycle_start(now, c.offset, c.period),
                        frames: c.frames,
                        period: Duration::from_secs_f64(c.period),
                        exact: c.exact,
                        lap: c.lap.map(Duration::from_secs_f64),
                        unfaded: c.unfaded,
                        shortest: c.shortest,
                    });
                    offers.sent_cycle(device_index, cycle.as_ref().ok());
                    cycle_posts.push((device_index, cycle));
                }
            }
            if want_preview {
                let generation = state.layout_gen.load(Ordering::Relaxed);
                let mut colors = engine.preview();
                // A device in one colour for its lighting: as it looks. (One that plays
                // an effect of its own: the lighting that stands for, as nobody knows
                // where in it the device is.)
                for (engine_index, &key) in map.iter().enumerate() {
                    if let (Some(colour), Some(leds)) = (stills.flat(key), engine.led_range(engine_index)) {
                        colors[leds].fill(colour);
                    }
                }
                let frame = |colors: &[Rgb]| {
                    let mut bytes = Vec::with_capacity(5 + colors.len() * 3);
                    bytes.push(1u8);
                    bytes.extend_from_slice(&generation.to_le_bytes());
                    for c in colors {
                        bytes.extend_from_slice(&[c.r, c.g, c.b]);
                    }
                    bytes
                };
                // Other computers get the LEDs a layer copying the screen lights
                // black, made only while one of them looks. While such a layer
                // lights any, this PC's frame is for this PC only.
                let away = engine.screen_leds().map(|lit| {
                    (viewers_away > 0).then(|| {
                        let mut dark = colors.clone();
                        for (c, _) in dark.iter_mut().zip(&lit).filter(|(_, lit)| **lit) {
                            *c = Rgb::BLACK;
                        }
                        frame(&dark)
                    })
                });
                preview = Some((frame(&colors), away));
                // On a fixed beat, whatever the frame rate (see `next_after`).
                next_preview = next_after(Some(next_preview), PREVIEW_INTERVAL, now);
            }
            if want_canvas {
                // One picture for each part of the canvas that clients show.
                canvas_out = canvas.draw(&mut engine, &parts, asks, t, &signals, now);
            } else if watchers == 0 && canvas.watched {
                engine.drop_grid();
                canvas = views::Pictures::default();
            }
            // The picture of the canvas moves on its own too while it is watched,
            // even with no LEDs to light.
            let still = engine.is_settled() && !(watchers > 0 && engine.grid_animates());
            // With the lights off and no preview to show, nothing that goes out can
            // change, whatever moves. Dimmed to dark, the screen is off or the PC
            // locked: nobody looks at a preview either.
            let dark = lights_off && (viewers == 0 || f32::from_bits(dim) <= 0.0);
            settled = still || dark;
            seen.dark = dark;
            seen.signals = if still && !dark {
                engine.bound_signals().iter().map(|name| (name.clone(), signals.get(name))).collect()
            } else {
                Vec::new()
            };
            seen.holds = if still && !dark {
                engine.held_states().map(|name| (name.to_string(), signals.holds(name))).collect()
            } else {
                Vec::new()
            };
        }
        drop(signals);
        seen.at = Some(now);
        seen.clients = clients;
        if settled != resting {
            lock(&state.stats).idle = settled;
        }
        resting = settled;

        for (index, show, fine) in posts.drain(..) {
            // Drawn for `now`: a device slower than the render loop is shown the
            // lighting for the moment its write goes out (see `worker::Sampler`).
            state.devices.post_fine_at(index, show, fine, now);
        }
        for (index, cycle) in cycle_posts.drain(..) {
            state.devices.post_cycle(index, cycle);
        }
        match preview {
            Some((p, None)) => {
                let _ = state.live.send(Live::Frame(Arc::new(p)));
            }
            Some((p, Some(away))) => {
                let _ = state.live.send(Live::FrameFor { here: true, bytes: Arc::new(p) });
                if let Some(away) = away {
                    let _ = state.live.send(Live::FrameFor { here: false, bytes: Arc::new(away) });
                }
            }
            None => {}
        }
        for (away, c) in canvas_out {
            let _ = state.live.send(Live::Canvas { away, bytes: Arc::new(c) });
        }
        if !logged.is_empty() {
            let mut log = lock(&state.recent_events);
            for entry in logged {
                state.broadcast_json(&json!({ "type": "event", "entry": entry }));
                log.push_back(entry);
            }
            while log.len() > EVENT_LOG_LEN {
                log.pop_front();
            }
        }

        window_frames += 1;
        window_busy += now.elapsed();
        let window = window_start.elapsed();
        if window >= Duration::from_secs(1) {
            let mut stats = lock(&state.stats);
            stats.fps = window_frames as f32 / window.as_secs_f32();
            stats.render_ms = window_busy.as_secs_f32() * 1000.0 / window_frames.max(1) as f32;
            stats.limit = limit;
            window_start = Instant::now();
            window_frames = 0;
            window_busy = Duration::ZERO;
            drop(stats);
            if state.devices.output_changed() {
                state.rebuild_engine();
            }
            device_rate = state.devices.frame_rate(state.fps());
        }
        if clients > 0 && now >= next_status {
            next_status = now + Duration::from_secs(1);
            let stats = lock(&state.stats).clone();
            let devices: Vec<_> = state
                .devices
                .snapshot()
                .into_iter()
                .map(|d| {
                    json!({
                        "id": d.info.id,
                        "status": d.status,
                        "held": d.held,
                        // Handed back or taken back, here or elsewhere: pages
                        // fetch the device list again for the details.
                        "handed_back": d.handed_back,
                        // `still.plays` of the device list.
                        "plays": d.plays(),
                    })
                })
                .collect();
            let (scene_gen, album) = {
                let engine = lock(&state.engine);
                (engine.scene_gen(), engine.album().to_vec())
            };
            let status = json!({
                "type": "status",
                // An open page reloads at once when an update brought another version.
                "version": env!("CARGO_PKG_VERSION"),
                "fps": stats.fps,
                // The rate the loop draws at now: the rate set at most (see `frame_rate`).
                "fps_limit": stats.limit,
                "render_ms": stats.render_ms,
                "idle": stats.idle,
                // As in the LEDs' frames, for pages that take none.
                "layout_gen": state.layout_gen.load(Ordering::Relaxed),
                // Pages that show effects look whether theirs changed.
                "scene_gen": scene_gen,
                // The song's colours, while lighting shows in them (for its pictures).
                "album": album,
                "devices": devices,
                // The screens handed back now (with their device or on their own),
                // by id: pages fetch the screen list again when it changes.
                "screens_handed_back": state.lcds.handed().ids,
                "profile": state.profile_view(true),
                "fans": state.fans.live_summary(),
                "alerts": crate::alerts::live_view(&state),
            });
            state.broadcast_apart(status, "profile", state.profile_view(false));
        }

        if resting {
            continue;
        }
        // With the lights off only the preview moves: at its own rate.
        next += if lights_off { frame_time.max(PREVIEW_INTERVAL) } else { frame_time };
        let after = Instant::now();
        if next > after {
            std::thread::sleep(next - after);
        } else {
            next = after; // Running late: don't try to catch up with a burst.
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The loop draws a quarter more frames than the fastest device takes, as many
    /// as a page that is watched wants, at least 30, and never more than the rate set.
    #[test]
    fn the_loop_draws_no_faster_than_what_takes_frames() {
        assert_eq!(frame_rate(240.0, Some(40.0), false, false), 50.0, "the fastest device's 40, and a quarter");
        assert_eq!(frame_rate(60.0, Some(40.0), false, false), 50.0);
        assert_eq!(frame_rate(60.0, Some(60.0), false, false), 60.0, "the rate set at most");
        assert_eq!(frame_rate(30.0, Some(40.0), true, true), 30.0);
        assert_eq!(frame_rate(240.0, None, false, false), RATE_FLOOR, "nothing takes frames");
        assert_eq!(frame_rate(240.0, Some(10.0), false, false), RATE_FLOOR, "a slow hub alone");
        let preview = frame_rate(240.0, None, true, false);
        assert!((preview - 1000.0 / 33.0).abs() < 0.01, "the preview's 30 a second: {preview}");
        assert_eq!(frame_rate(240.0, None, false, true), RATE_FLOOR, "the canvas picture's 15");
        assert_eq!(frame_rate(240.0, Some(240.0), true, true), 240.0, "a device without a rate takes the rate set");
        assert_eq!(frame_rate(0.0, Some(40.0), false, false), 1.0);
    }

    /// The preview and the canvas picture go out as often at any frame rate: on a
    /// beat of their own, not every so many frames.
    #[test]
    fn previews_and_pictures_come_as_often_at_any_frame_rate() {
        let t0 = Instant::now();
        for (interval, per_second) in [(PREVIEW_INTERVAL, 1000.0f64 / 33.0), (CANVAS_INTERVAL, 1000.0 / 66.0)] {
            for fps in [30.3f64, 40.0, 50.0, 60.0, 75.0, 144.0, 240.0] {
                let frame = Duration::from_secs_f64(1.0 / fps);
                let mut next = t0;
                let mut gaps = Vec::new();
                let mut last = None;
                // Ten seconds of frames, each a hair late or early as the loop's are.
                for k in 0..(fps * 10.0) as u32 {
                    let wobble = Duration::from_micros(u64::from(k % 3) * 300);
                    let now = t0 + frame * k + wobble;
                    if now + EARLY >= next {
                        if let Some(l) = last {
                            gaps.push(now - l);
                        }
                        last = Some(now);
                        next = next_after(Some(next), interval, now);
                    }
                }
                let rate = gaps.len() as f64 / (gaps.iter().sum::<Duration>().as_secs_f64());
                let wanted = per_second.min(fps);
                assert!((rate - wanted).abs() / wanted < 0.03, "{interval:?} at {fps}: {rate:.1} a second, not {wanted:.1}");
                let shortest = gaps.iter().min().copied().unwrap_or_default();
                assert!(shortest >= (interval / 2).min(frame) - Duration::from_millis(1), "{interval:?} at {fps}: {shortest:?} apart");
            }
        }
        // After a pause the beat starts anew: no burst to catch up.
        let late = t0 + Duration::from_secs(5);
        assert_eq!(next_after(Some(t0), PREVIEW_INTERVAL, late), late + PREVIEW_INTERVAL);
        assert_eq!(next_after(None, PREVIEW_INTERVAL, late), late + PREVIEW_INTERVAL);
    }

    #[test]
    fn the_canvas_picture_follows_the_view_and_goes_out_when_new() {
        assert_eq!(grid_size([0.0, 0.0, 1.0, 1.0], CANVAS_CELLS), (96, 96));
        assert_eq!(grid_size([0.0, 0.25, 1.0, 0.75], CANVAS_CELLS), (96, 48));
        assert_eq!(grid_size([0.4, 0.0, 0.6, 1.0], CANVAS_CELLS), (19, 96));
        assert_eq!(grid_size([0.0, 0.0, 1.0, 1.0], 256.0), (256, 256));
        let mut sent = CanvasSent::default();
        let black = vec![candela_core::Color::BLACK; 6];
        let t0 = Instant::now();
        let view = [0.0, 0.0, 1.0, 1.0];
        let first = sent.frame(view, 3, 2, &black, 1, t0).expect("the first picture goes out");
        // (`asks` counts requests to watch: 1 so far.)
        assert_eq!(first.len(), 21 + 18);
        assert_eq!(first[..5], [2, 3, 0, 2, 0]);
        assert_eq!(f32::from_le_bytes(first[13..17].try_into().unwrap()), 1.0);
        // The same picture again: not sent, unless someone asks again or a
        // second has gone by.
        assert!(sent.frame(view, 3, 2, &black, 1, t0 + CANVAS_INTERVAL).is_none());
        assert!(sent.frame(view, 3, 2, &black, 2, t0 + CANVAS_INTERVAL * 2).is_some());
        assert!(sent.frame(view, 3, 2, &black, 2, t0 + CANVAS_INTERVAL * 3).is_none(), "asked once");
        assert!(sent.frame(view, 3, 2, &black, 2, t0 + KEEP_ALIVE * 2).is_some());
        // Something changed: sent.
        let white = vec![candela_core::Color::WHITE; 6];
        assert!(sent.frame(view, 3, 2, &white, 2, t0 + KEEP_ALIVE * 2 + CANVAS_INTERVAL).is_some());
        assert!(sent.frame([0.0, 0.0, 0.5, 1.0], 3, 2, &white, 2, t0 + KEEP_ALIVE * 2 + CANVAS_INTERVAL * 2).is_some());
    }

    /// An exact cycle of 40 frames over 2 s, starting at `start`.
    fn exact_cycle(start: Instant) -> candela_core::LightCycle {
        candela_core::LightCycle { frames: vec![vec![Rgb::new(1, 2, 3); 4]; 40], period: Duration::from_secs(2), start, exact: true, lap: None, unfaded: Vec::new(), shortest: Vec::new() }
    }

    #[test]
    fn cycles_are_offered_at_once_after_a_rest_then_once_a_drag_settles() {
        let mut offers = CycleOffers::default();
        let key = |revision| CycleKey { engine_index: 0, revision, dim: 1, overlay: None, starts: 1 };
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        let exact = exact_cycle(t0);
        // A new device: at once.
        assert_eq!(offers.due(3, key(1), at(0)), Some(Due::New));
        offers.sent_cycle(3, Some(&exact));
        assert_eq!(offers.due(3, key(1), at(250)), None);
        // Another effect after a rest: at once, no waiting.
        assert_eq!(offers.due(3, key(2), at(1000)), Some(Due::New));
        offers.sent_cycle(3, Some(&exact));
        // A slider dragged right after: nothing more until it rests.
        for ms in (1100..2000).step_by(100) {
            assert_eq!(offers.due(3, key(ms), at(ms)), None, "{ms}");
        }
        assert_eq!(offers.due(3, key(1900), at(2200)), None);
        assert_eq!(offers.due(3, key(1900), at(2300)), Some(Due::New));
        offers.sent_cycle(3, Some(&exact));
        // Unchanged: the exact cycle's phase is looked at again after 10 s.
        assert_eq!(offers.due(3, key(1900), at(12_000)), None);
        assert_eq!(offers.due(3, key(1900), at(12_300)), Some(Due::Again));
        assert_eq!(offers.due(3, key(1900), at(12_400)), None);
        // A flash starts within the settling time: at once, and when it ends.
        assert_eq!(offers.due(3, key(1901), at(12_400)), Some(Due::New));
        let flash = CycleKey { overlay: Some("a game reaction is playing"), ..key(1901) };
        assert_eq!(offers.due(3, flash, at(12_500)), Some(Due::New));
        assert_eq!(offers.due(3, key(1901), at(12_900)), Some(Due::New));
        // A seamless loop (fire) isn't looked at again: it would go up anew.
        offers.sent_cycle(3, Some(&candela_core::LightCycle { exact: false, ..exact.clone() }));
        assert_eq!(offers.due(3, key(1901), at(60_000)), None);
        // The device started again (after sleep, a pause): its loop again, at once.
        assert_eq!(offers.due(3, CycleKey { starts: 2, ..key(1901) }, at(60_100)), Some(Due::New));
    }

    #[test]
    fn lighting_that_stands_still_goes_out_once_it_has_settled() {
        let mut stills = StillFrames::default();
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        let red = [Rgb::new(255, 0, 0)];
        let mut asked = 0;
        let mut due = |revision: u64, still: bool, overlay: bool, frame: &[Rgb], now: Instant| {
            let look = || { asked += 1; if still { Look::Drawn } else { Look::Keep } };
            let sent = stills.due(7, revision, look, overlay, frame, now);
            assert!(sent.is_none_or(|s| *s == Show::Frame(frame.to_vec())));
            sent.is_some()
        };
        // A colour dragged along: nothing on the way, the last one once it rests.
        for ms in (0..1000u64).step_by(50) {
            assert!(!due(ms, true, false, &[Rgb::new(0, (ms / 5) as u8, 0)], at(ms)), "{ms}");
        }
        assert!(!due(2000, true, false, &red, at(1000)));
        assert!(!due(2000, true, false, &red, at(1800)));
        assert!(due(2000, true, false, &red, at(1950)));
        // Then once a second, for a worker that had to leave it out.
        assert!(!due(2000, true, false, &red, at(2500)));
        assert!(due(2000, true, false, &red, at(2950)));
        // An effect that moves and has no colour: never, however alike its frames are.
        assert!(!due(2001, false, false, &red, at(4000)));
        assert!(!due(2001, false, false, &red, at(9000)));
        // Back to standing still: from then on.
        assert!(!due(2002, true, false, &red, at(9100)));
        assert!(due(2002, true, false, &red, at(10_100)));
        // A flash over it, and the same again after it.
        assert!(!due(2002, true, true, &[Rgb::WHITE], at(10_200)));
        assert!(!due(2002, true, true, &red, at(12_000)));
        assert!(!due(2002, true, false, &red, at(12_100)));
        assert!(due(2002, true, false, &red, at(13_100)));
        // How it looks is only worked out for a new revision (or after a flash).
        assert_eq!(asked, 20 + 1 + 1 + 1 + 1);
    }

    #[test]
    fn lighting_that_moves_goes_out_as_one_colour_and_again_when_that_changes() {
        let mut stills = StillFrames::default();
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        let (blue, green) = (Rgb::new(0, 0, 255), Rgb::new(0, 255, 0));
        // Shown darker than the colour, as every frame of the device is.
        let shown = |c: Rgb| Show::Frame(vec![c.scaled(0.5); 2]);
        let flat = |c: Rgb| Look::Flat(c, shown(c));
        // An effect moves on it: other colours in every frame, one goes out.
        let mut sent = Vec::new();
        for ms in (0..4000u64).step_by(100) {
            let moving = [Rgb::new((ms / 20) as u8, 0, 0); 2];
            sent.extend(stills.due(7, 1, || flat(blue), false, &moving, at(ms)).map(|s| (ms, s.clone())));
        }
        assert_eq!(sent, [900, 1900, 2900, 3900].map(|ms| (ms, shown(blue))));
        assert_eq!(stills.flat(7), Some(blue), "the preview shows it as it looks");
        // The accent changes: the new colour, once that has settled.
        assert_eq!(stills.due(7, 2, || flat(green), false, &[Rgb::BLACK; 2], at(4000)), None);
        assert_eq!(stills.due(7, 2, || flat(green), false, &[Rgb::BLACK; 2], at(4900)), Some(&shown(green)));
        // A change that leaves the colour as it is doesn't start over.
        assert_eq!(stills.due(7, 3, || flat(green), false, &[Rgb::BLACK; 2], at(5900)), Some(&shown(green)));
        // Nothing while something plays over it.
        assert_eq!(stills.due(7, 3, || flat(green), true, &[Rgb::WHITE; 2], at(7000)), None);
        assert_eq!(stills.flat(7), None);
    }

    /// A lamp of two LEDs that only takes what stands still, under an engine, with the
    /// clock in the test's hand.
    struct Lamp {
        engine: candela_core::Engine,
        stills: StillFrames,
        now: Instant,
        t: f64,
        shows: StillShows,
        own: Vec<OwnEffect>,
        last: Option<Show>,
    }

    const BLUE: Rgb = Rgb::new(0, 0, 255);
    const RED: Rgb = Rgb::new(255, 0, 0);

    impl Lamp {
        /// `own`: whether it plays Breathing (one colour) and a rainbow by itself.
        fn new(shows: StillShows, own: bool) -> Self {
            use candela_core::{Calibration, DeviceKind, Engine, EngineDevice, OutputMode, OwnKind, Placement, ZoneInfo, ZoneLayout};
            let mut engine = Engine::new();
            engine.set_devices(vec![EngineDevice {
                id: "lamp".into(),
                kind: DeviceKind::Other,
                zones: vec![ZoneInfo::new("Lamp", 2, ZoneLayout::Linear)],
                placement: Placement::default(),
                parts: Vec::new(),
                output: OutputMode::Still { min_interval_ms: 1000 },
                calibration: Calibration::default(),
                reactions: true,
            }]);
            engine.set_accent(Some(BLUE));
            let effects = [OwnEffect::new("Breathing", OwnKind::Breathing, 1), OwnEffect::new("Rainbow", OwnKind::RainbowWave, 0)];
            let own = if own { effects.into() } else { Vec::new() };
            Self { engine, stills: StillFrames::default(), now: Instant::now(), t: 0.0, shows, own, last: None }
        }

        fn light(&mut self, effect: serde_json::Value) {
            self.engine.set_scene(scene_of(effect)).unwrap();
        }

        /// What it is written over the next two seconds: the worker leaves out what
        /// repeats the last.
        fn written(&mut self) -> Vec<Show> {
            let (mut out, mut drawn) = (Vec::new(), Vec::new());
            for _ in 0..40 {
                self.now += Duration::from_millis(50);
                self.t += 0.05;
                self.engine.render(self.t, 0.05, &Default::default());
                self.engine.device_frame(0, &mut drawn);
                let (engine, overlay) = (&self.engine, self.engine.overlay(0).is_some());
                let look = || Look::of(engine, 0, self.shows, &self.own);
                let due = self.stills.due(7, engine.revision(), look, overlay, &drawn, self.now);
                if let Some(show) = due.filter(|s| self.last.as_ref() != Some(s)) {
                    out.push(show.clone());
                    self.last = Some(show.clone());
                }
            }
            out
        }
    }

    fn scene_of(effect: serde_json::Value) -> candela_core::SceneSpec {
        serde_json::from_value(json!({ "layers": [{ "effect": effect }] })).unwrap()
    }

    fn all(colour: Rgb) -> Show {
        Show::Frame(vec![colour; 2])
    }

    /// The effect of its own that `shows` is, and its colours.
    fn plays(shows: &[Show]) -> Vec<(&str, &[Rgb])> {
        let mut out = Vec::new();
        for show in shows {
            out.push(match show {
                Show::Own(play) => (play.id.as_str(), &play.colours[..]),
                Show::Frame(frame) => ("frame", &frame[..]),
            });
        }
        out
    }

    #[test]
    fn a_still_only_device_shows_what_was_chosen_for_it() {
        let solid = || json!({ "type": "solid", "color": "#ff0000" });
        let green = || json!({ "type": "breathing", "colors": ["#00ff00"] });
        let rainbow = || json!({ "type": "rainbow_wave" });
        let shown = |shows, own| {
            let mut lamp = Lamp::new(shows, own);
            [solid(), green(), rainbow()].map(|effect| {
                lamp.light(effect);
                lamp.written()
            })
        };
        // Standing still, as drawn; moving, by the choice.
        let green = Rgb::new(0, 255, 0);
        assert_eq!(shown(StillShows::Colour, true), [vec![all(RED)], vec![all(green)], vec![all(BLUE)]]);
        let [still, breathing, waving] = shown(StillShows::Effect, true);
        assert_eq!(still, [all(RED)]);
        assert_eq!(plays(&breathing), [("breathing", &[green][..])]);
        assert_eq!(plays(&waving), [("rainbow", &[][..])]);
        // Without effects of its own, or with none that comes close: one colour.
        assert_eq!(shown(StillShows::Effect, false), [vec![all(RED)], vec![all(green)], vec![all(BLUE)]]);
        let mut lamp = Lamp::new(StillShows::Effect, true);
        lamp.light(json!({ "type": "twinkle", "colors": ["#00ff00"] }));
        assert_eq!(lamp.written(), [all(green)]);
        // The accent whatever its lighting does.
        assert_eq!(shown(StillShows::Accent, true), [vec![all(BLUE)], vec![], vec![]]);
    }

    #[test]
    fn a_change_costs_a_still_only_device_one_write_and_an_overlay_none() {
        let mut lamp = Lamp::new(StillShows::Effect, true);
        lamp.light(json!({ "type": "rainbow_wave" }));
        assert_eq!(plays(&lamp.written()), [("rainbow", &[][..])]);
        // Another profile, faded in: nothing on the way.
        let scene = scene_of(json!({ "type": "breathing", "colors": ["#ff0000"] }));
        lamp.engine.set_scene_faded(scene.clone(), Duration::from_millis(400)).unwrap();
        assert!(lamp.engine.overlay(0).is_some());
        assert_eq!(plays(&lamp.written()), [("breathing", &[RED][..])]);
        // A flash over it, then the same lighting set again.
        let flash = candela_core::Highlight { fill: Rgb::WHITE, ranges: vec![], until: lamp.t + 1.0 };
        lamp.engine.set_highlight("lamp", Some(flash));
        assert_eq!(lamp.written(), []);
        lamp.engine.set_scene(scene).unwrap();
        assert_eq!(lamp.written(), []);
        // Dark, and light again.
        lamp.engine.set_dim(0.0);
        assert_eq!(lamp.written(), [all(Rgb::BLACK)]);
        lamp.engine.set_dim(1.0);
        assert_eq!(plays(&lamp.written()), [("breathing", &[RED][..])]);
        assert_eq!(lamp.stills.flat(7), None, "the preview keeps moving");
        // Another choice.
        lamp.shows = StillShows::Accent;
        lamp.engine.set_devices(lamp.engine.devices().to_vec());
        assert_eq!(lamp.written(), [all(BLUE)]);
        assert_eq!(lamp.stills.flat(7), Some(BLUE));
        // Another accent; it doesn't count for the other choices.
        lamp.engine.set_accent(Some(RED));
        assert_eq!(lamp.written(), [all(RED)]);
        lamp.shows = StillShows::Effect;
        lamp.engine.set_devices(lamp.engine.devices().to_vec());
        assert_eq!(plays(&lamp.written()), [("breathing", &[RED][..])]);
        lamp.engine.set_accent(Some(BLUE));
        assert_eq!(lamp.written(), []);
    }

    #[test]
    fn the_accent_shows_where_nothing_lights_but_not_with_the_lights_off() {
        let mut lamp = Lamp::new(StillShows::Accent, false);
        lamp.engine.set_scene(Default::default()).unwrap();
        assert_eq!(lamp.written(), [all(BLUE)]);
        let off = serde_json::from_value(json!({ "devices": { "lamp": { "layers": [], "over_linked": false } } })).unwrap();
        lamp.engine.set_scene(off).unwrap();
        assert_eq!(lamp.written(), [all(Rgb::BLACK)]);
        assert_eq!(lamp.stills.flat(7), None);
        // Its brightness counts.
        lamp.engine.set_scene(Default::default()).unwrap();
        lamp.engine.set_master_brightness(0.5);
        let half = lamp.written();
        assert!(matches!(&half[..], [Show::Frame(f)] if (120..136).contains(&f[0].b) && f[0].r == 0), "{half:?}");
        // Without an accent, as without the choice.
        lamp.engine.set_accent(None);
        lamp.light(json!({ "type": "solid", "color": "#ff0000" }));
        assert!(matches!(&lamp.written()[..], [Show::Frame(f)] if f[0].r > 0));
    }

    #[test]
    fn an_unchanged_cycle_goes_again_only_if_the_lighting_moved_in_it() {
        let mut offers = CycleOffers::default();
        let key = CycleKey { engine_index: 0, revision: 1, dim: 1, overlay: None, starts: 1 };
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        // Sent with the lighting 0.5 s into it (the engine had run 10.5 s).
        assert_eq!(offers.due(3, key.clone(), at(500)), Some(Due::New));
        offers.sent_cycle(3, Some(&exact_cycle(t0)));
        // 10 s later the engine has run 10 s more: the same phase, nothing goes.
        assert_eq!(offers.due(3, key.clone(), at(10_500)), Some(Due::Again));
        assert_eq!(offers.moved(3, 20.5, at(10_500)), None);
        // It fell behind by 0.2 s (four frames): the same frames, started anew.
        assert_eq!(offers.due(3, key.clone(), at(20_500)), Some(Due::Again));
        let again = offers.moved(3, 30.3, at(20_500)).expect("moved");
        let off = again.start.max(at(20_200)) - again.start.min(at(20_200));
        assert!(off < Duration::from_micros(1), "{off:?}");
        assert_eq!(again.frames, exact_cycle(t0).frames);
        // And from there on it is the phase to keep.
        assert_eq!(offers.moved(3, 40.3, at(30_500)), None);
    }

    #[test]
    fn a_wake_ends_a_rest_and_a_cleared_one_does_not() {
        let wake = Arc::new(Wake::default());
        assert!(!wake.wait(Duration::from_millis(1)), "nothing to wake for");
        wake.wake();
        assert!(wake.wait(Duration::from_secs(5)), "pending: no waiting");
        wake.clear();
        let w = Arc::clone(&wake);
        let waker = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(20));
            w.wake();
        });
        let start = Instant::now();
        assert!(wake.wait(Duration::from_secs(5)));
        assert!(start.elapsed() < Duration::from_secs(4), "woken, not timed out");
        waker.join().unwrap();
    }

    /// A service without devices, its configuration in a folder of its own.
    fn service(name: &str) -> (Arc<AppState>, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("candela-render-{}-{name}", std::process::id()));
        let state = AppState::new(crate::config::Config::default(), dir.join("config.json"), Default::default());
        (state, dir)
    }

    /// How long a rest lasts when `poke` runs 30 ms into it.
    fn rest_with(state: &Arc<AppState>, seen: &Seen, poke: impl FnOnce(&AppState) + Send + 'static) -> Duration {
        let s = Arc::clone(state);
        let poker = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(30));
            poke(&s);
        });
        let start = Instant::now();
        rest(state, &state.render_wake, seen);
        poker.join().unwrap();
        start.elapsed()
    }

    #[test]
    fn a_rest_ends_on_changes_or_for_the_keep_alive_frame() {
        let (state, dir) = service("rest");
        // A frame just drawn, with `cpu.temp` bound (at its value now).
        let seen = || Seen {
            at: Some(Instant::now()),
            clients: 0,
            signals: vec![("cpu.temp".into(), lock(&state.signals).get("cpu.temp"))],
            holds: Vec::new(),
            dark: false,
        };
        // Nothing happens: the keep-alive frame is due after a second.
        let quiet = rest_with(&state, &seen(), |_| {});
        assert!(quiet >= Duration::from_millis(950), "{quiet:?}");
        // An event, a change in the engine, a new live client, a bound signal: at once.
        let quick = Duration::from_millis(700);
        let event = rest_with(&state, &seen(), |s| s.push_event(candela_core::Event::new("wt.kill")));
        assert!(event < quick, "{event:?}");
        state.render_wake.clear();
        let brighter = rest_with(&state, &seen(), |s| lock(&s.engine).set_master_brightness(0.5));
        assert!(brighter < quick, "{brighter:?}");
        state.render_wake.clear();
        // The screen turned off, the PC was locked: dimmed at once.
        let dimmed = rest_with(&state, &seen(), |s| s.devices.set_dim(0.3));
        assert!(dimmed < quick, "{dimmed:?}");
        state.render_wake.clear();
        let client = rest_with(&state, &seen(), |s| {
            s.live_clients.fetch_add(1, Ordering::SeqCst);
        });
        assert!(client < quick, "{client:?}");
        state.live_clients.store(0, Ordering::SeqCst);
        let signal = rest_with(&state, &seen(), |s| lock(&s.signals).set("cpu.temp", 60.0));
        assert!(signal < quick, "{signal:?}");
        // A signal no parameter is bound to doesn't count.
        let other = rest_with(&state, &seen(), |s| lock(&s.signals).set("gpu.temp", 60.0));
        assert!(other >= Duration::from_millis(950), "{other:?}");
        state.shutdown.store(true, Ordering::SeqCst);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The render loop with an animated scene that captures the screen and listens
    /// to sound (demo sources) on a strip of 10 LEDs, and a window open.
    fn lit_with_capture(name: &str) -> (Arc<AppState>, std::path::PathBuf, JoinHandle<()>) {
        let dir = std::env::temp_dir().join(format!("candela-render-{}-{name}", std::process::id()));
        let overrides = crate::config::Overrides {
            demo: true,
            no_hid: true,
            ..Default::default()
        };
        let state = AppState::new(crate::config::Config::default(), dir.join("config.json"), overrides);
        let scene: candela_core::SceneSpec = serde_json::from_value(json!({ "layers": [
            { "name": "Wave", "effect": { "type": "rainbow_wave" } },
            { "name": "Screen", "opacity": 0.5, "effect": { "type": "screen_ambience" } },
            { "name": "Sound", "opacity": 0.5, "effect": { "type": "audio" } }
        ] }))
        .unwrap();
        {
            let mut engine = lock(&state.engine);
            engine.set_devices(vec![candela_core::EngineDevice {
                id: "strip".into(),
                kind: candela_core::DeviceKind::LedStrip,
                zones: vec![candela_core::ZoneInfo::new("z", 10, candela_core::ZoneLayout::Linear)],
                placement: Default::default(),
                parts: Vec::new(),
                output: candela_core::OutputMode::Live { max_fps: 60.0 },
                calibration: Default::default(),
                reactions: true,
            }]);
            engine.set_scene(scene).unwrap();
        }
        state.live_leds.fetch_add(1, Ordering::SeqCst);
        state.live_clients.fetch_add(1, Ordering::SeqCst);
        let render = spawn(Arc::clone(&state)).unwrap();
        (state, dir, render)
    }

    fn captures(state: &AppState) -> (bool, bool) {
        (lock(&state.screen).status().active, state.audio.status().2.active)
    }

    /// Frames drawn over `span`.
    fn frames_in(state: &AppState, span: Duration) -> u64 {
        let count = || lock(&state.engine).frames();
        let before = count();
        std::thread::sleep(span);
        count() - before
    }

    /// Idle "Off" when the screen turns off: the animated scene isn't drawn 60 times
    /// a second all night, an open window doesn't keep it going (nobody looks at
    /// it), and screen capture and sound stop. Back on, all of it comes back at once.
    #[test]
    fn dimmed_to_dark_the_loop_rests_and_capture_stops() {
        let (state, dir, render) = lit_with_capture("dark");
        wait_for("the screen and sound captured", || captures(&state) == (true, true));
        // No device takes frames: the preview's 30 a second (see `frame_rate`).
        assert!(frames_in(&state, Duration::from_millis(500)) > 10, "30 frames a second");
        state.devices.set_dim(0.0);
        wait_for("it rests", || lock(&state.stats).idle);
        assert!(!captures(&state).0, "the screen capture stops at once");
        wait_for("the sound stops after its linger", || !captures(&state).1);
        let drawn = frames_in(&state, Duration::from_millis(2500));
        assert!(drawn <= 4, "{drawn} frames in 2.5 s: only the keep-alive ones");
        // The screen turned on again: woken at once, not by the keep-alive frame.
        let on = Instant::now();
        state.devices.set_dim(1.0);
        wait_for("drawing again", || !lock(&state.stats).idle);
        assert!(on.elapsed() < Duration::from_millis(500), "{:?}", on.elapsed());
        wait_for("captured again", || captures(&state) == (true, true));
        state.shutdown.store(true, Ordering::SeqCst);
        render.join().unwrap();
        state.audio.shutdown();
        lock(&state.screen).shutdown();
        let _ = std::fs::remove_dir_all(dir);
    }

    /// With the screen off or the PC locked nobody looks: capture stops while the
    /// lights stay on (the idle rule "keep"), and comes back with the screen.
    #[test]
    fn with_the_screen_off_or_locked_nothing_is_captured() {
        let (state, dir, render) = lit_with_capture("away");
        wait_for("the screen captured", || captures(&state).0);
        crate::session_events::set_screen_off(&state, true);
        wait_for("capture stops with the screen off", || !captures(&state).0);
        assert!(!lock(&state.stats).idle, "the lights go on");
        crate::session_events::set_screen_off(&state, false);
        wait_for("captured again", || captures(&state).0);
        crate::session_events::set_locked(&state, true);
        wait_for("capture stops while locked", || !captures(&state).0);
        crate::session_events::set_locked(&state, false);
        wait_for("captured once unlocked", || captures(&state).0);
        state.shutdown.store(true, Ordering::SeqCst);
        render.join().unwrap();
        state.audio.shutdown();
        lock(&state.screen).shutdown();
        let _ = std::fs::remove_dir_all(dir);
    }

    /// From the scene to the device: a rainbow has no colour for a lamp that only
    /// takes still ones, so it shows the accent, and the preview shows it so too.
    #[test]
    fn a_still_only_lamp_shows_the_accent_while_a_rainbow_moves() {
        use candela_core::virtual_device::VirtualDevice;
        let (state, dir) = service("still-only");
        let zones = vec![candela_core::ZoneInfo::new("Lamp", 3, candela_core::ZoneLayout::Linear)];
        let lamp = VirtualDevice::new("lamp", "Lamp", candela_core::DeviceKind::Other, zones);
        let lamp = lamp.only_still(Duration::from_millis(50));
        let shown = lamp.last_frame();
        state.devices.adopt(Box::new(lamp), &Default::default());
        state.rebuild_engine();
        let rainbow = serde_json::from_value(json!({ "layers": [{ "effect": { "type": "rainbow_wave" } }] })).unwrap();
        lock(&state.engine).set_scene(rainbow).unwrap();
        state.live_leds.fetch_add(1, Ordering::SeqCst);
        state.live_clients.fetch_add(1, Ordering::SeqCst);
        let render = spawn(Arc::clone(&state)).unwrap();
        for accent in [Rgb::new(0, 0, 255), Rgb::new(255, 0, 0)] {
            let mut frame = Vec::new();
            {
                let mut engine = lock(&state.engine);
                engine.set_accent(Some(accent));
                engine.flat_frame(0, accent, &mut frame);
            }
            wait_for("the accent on the lamp", || *lock(&shown) == frame);
            let live = std::cell::RefCell::new(state.live.subscribe());
            let flat = [accent.r, accent.g, accent.b].repeat(3);
            wait_for("the accent in the preview", || {
                matches!(live.borrow_mut().try_recv(), Ok(Live::Frame(bytes)) if bytes[5..] == flat)
            });
        }
        state.shutdown.store(true, Ordering::SeqCst);
        render.join().unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }

    /// From the scene to the device, and back to the pages: a lamp plays the effect of
    /// its own that comes closest, and shows something else as soon as that is chosen,
    /// without being opened again.
    #[test]
    fn a_lamp_with_effects_of_its_own_plays_the_closest_until_another_is_chosen() {
        let (state, dir) = service("own-effects");
        let own = vec![OwnEffect::new("Rainbow wave", candela_core::OwnKind::RainbowWave, 0)];
        let (lamp, told) = crate::devices::testing::Keeper::new("lamp", Duration::from_millis(10), own);
        state.devices.adopt(Box::new(lamp), &Default::default());
        state.rebuild_engine();
        {
            let mut engine = lock(&state.engine);
            engine.set_accent(Some(BLUE));
            engine.set_scene(scene_of(json!({ "type": "rainbow_wave" }))).unwrap();
        }
        state.live_clients.fetch_add(1, Ordering::SeqCst);
        let live = std::cell::RefCell::new(state.live.subscribe());
        let told_plays = |plays: serde_json::Value| {
            let mut live = live.borrow_mut();
            std::iter::from_fn(|| live.try_recv().ok()).any(|m| {
                let Live::Text(text) = m else { return false };
                let message: serde_json::Value = serde_json::from_str(&text).unwrap();
                message["type"] == "status" && message["devices"][0]["plays"] == plays
            })
        };
        let render = spawn(Arc::clone(&state)).unwrap();
        wait_for("its own effect", || !lock(&told).shows.is_empty());
        wait_for("the pages hear which", || told_plays(json!("Rainbow wave")));
        assert!(state.devices.snapshot()[0].plays() == Some("Rainbow wave"));
        let choice = crate::config::DeviceSettings { still_shows: Some(StillShows::Accent), ..Default::default() };
        lock(&state.config).devices.insert("virtual:lamp".into(), choice);
        state.rebuild_engine();
        wait_for("the accent", || lock(&told).shows.len() > 1);
        wait_for("the pages hear that too", || told_plays(json!(null)));
        state.shutdown.store(true, Ordering::SeqCst);
        render.join().unwrap();
        let told = lock(&told);
        assert!(matches!(&told.so_far()[..], [Show::Own(_), Show::Frame(f)] if f[..] == [BLUE]), "{:?}", told.shows);
        assert_eq!(told.starts, 1);
        drop(told);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A lamp that says once it runs that it keeps nothing it is told gets the lighting
    /// as it moves, and one colour again when that changes.
    #[test]
    fn a_lamp_that_turns_out_to_keep_nothing_gets_the_lighting_as_it_moves() {
        let (state, dir) = service("keeps-nothing");
        let (lamp, told) = crate::devices::testing::Keeper::new("lamp", Duration::from_millis(10), Vec::new());
        state.devices.adopt(Box::new(lamp), &Default::default());
        state.rebuild_engine();
        {
            let mut engine = lock(&state.engine);
            engine.set_accent(Some(BLUE));
            engine.set_scene(scene_of(json!({ "type": "rainbow_wave", "speed": 1.0 }))).unwrap();
        }
        let render = spawn(Arc::clone(&state)).unwrap();
        let written = || lock(&told).shows.len();
        wait_for("one colour", || written() == 1);
        lock(&told).keeps_nothing = true;
        wait_for("the lighting as it moves", || written() > 20);
        lock(&told).keeps_nothing = false;
        wait_for("one colour again", || lock(&told).so_far().last() == Some(&Show::Frame(vec![BLUE])));
        state.shutdown.store(true, Ordering::SeqCst);
        render.join().unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Lights off with a window open: the preview still moves, at its own rate,
    /// but nothing is captured for lights nobody sees.
    #[test]
    fn with_the_lights_off_a_window_gets_its_preview_without_capture() {
        let (state, dir, render) = lit_with_capture("lights-off");
        wait_for("the screen and sound captured", || captures(&state) == (true, true));
        lock(&state.engine).set_master_brightness(0.0);
        wait_for("the screen capture stops", || !captures(&state).0);
        wait_for("the sound stops after its linger", || !captures(&state).1);
        assert!(!lock(&state.stats).idle, "the preview moves");
        let drawn = frames_in(&state, Duration::from_secs(2));
        assert!((40..=70).contains(&drawn), "{drawn} frames in 2 s: the preview's 30 a second");
        state.shutdown.store(true, Ordering::SeqCst);
        render.join().unwrap();
        state.audio.shutdown();
        lock(&state.screen).shutdown();
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The same with only pages open that show no LEDs: nothing that goes out moves, so
    /// nothing is drawn but the frame a second, and their status still comes.
    #[test]
    fn with_the_lights_off_and_no_leds_on_the_page_the_loop_rests() {
        let (state, dir, render) = lit_with_capture("lights-off-no-leds");
        wait_for("the first frame", || lock(&state.engine).frames() > 0);
        state.live_leds.store(0, Ordering::SeqCst);
        lock(&state.engine).set_master_brightness(0.0);
        wait_for("it rests", || lock(&state.stats).idle);
        let mut live = state.live.subscribe();
        let drawn = frames_in(&state, Duration::from_millis(2500));
        assert!(drawn <= 4, "{drawn} frames in 2.5 s: only the keep-alive ones");
        let heard: Vec<_> = std::iter::from_fn(|| live.try_recv().ok()).collect();
        assert!(!heard.iter().any(|m| matches!(m, Live::Frame(_))), "no colours for nobody");
        assert!(heard.iter().any(|m| matches!(m, Live::Text(_))), "the status comes");
        state.shutdown.store(true, Ordering::SeqCst);
        render.join().unwrap();
        state.audio.shutdown();
        lock(&state.screen).shutdown();
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A threshold on `room.temp`: above 25 fires `room_hot`.
    fn room_hot() -> candela_core::signals::ThresholdRule {
        serde_json::from_value(json!({ "signal": "room.temp", "above": 25, "event": "room_hot" })).unwrap()
    }

    #[test]
    fn a_rest_ends_when_a_bound_signal_goes_stale() {
        let (state, dir) = service("stale");
        state.render_wake.clear();
        // Fresh for a moment, then stale: the binding falls back, so a frame is due
        // then, not only with the keep-alive frame.
        lock(&state.signals).set_for("room.light", 1.0, Duration::from_millis(150));
        let seen = Seen {
            at: Some(Instant::now()),
            clients: 0,
            signals: vec![("room.light".into(), Some(1.0))],
            holds: Vec::new(),
            dark: false,
        };
        let start = Instant::now();
        rest(&state, &state.render_wake, &seen);
        let took = start.elapsed();
        assert!(took >= Duration::from_millis(140), "{took:?}: it was fresh still");
        assert!(took < Duration::from_millis(700), "{took:?}: woken when it went stale");
        state.shutdown.store(true, Ordering::SeqCst);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_rest_ends_when_a_state_a_still_reaction_holds_for_ends() {
        let (state, dir) = service("held");
        lock(&state.signals).set("game.shield", 1.0);
        state.render_wake.clear();
        let seen = || Seen { at: Some(Instant::now()), holds: vec![("game.shield".into(), true)], ..Seen::default() };
        let other = rest_with(&state, &seen(), |s| lock(&s.signals).set("game.shield", 0.9));
        assert!(other >= Duration::from_millis(950), "{other:?}: the shield is up still");
        let ended = rest_with(&state, &seen(), |s| lock(&s.signals).set("game.shield", 0.0));
        assert!(ended < Duration::from_millis(700), "{ended:?}");
        state.shutdown.store(true, Ordering::SeqCst);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_rest_ends_when_a_threshold_fires() {
        let (state, dir) = service("threshold");
        lock(&state.signals).set_thresholds(vec![room_hot()]);
        lock(&state.signals).set("room.temp", 24.0);
        state.render_wake.clear();
        // Nothing bound: the rest looks at the bus for fired events all the same.
        let seen = Seen {
            at: Some(Instant::now()),
            ..Seen::default()
        };
        let quiet = rest_with(&state, &seen, |s| lock(&s.signals).set("room.temp", 24.5));
        assert!(quiet >= Duration::from_millis(950), "{quiet:?}: nothing crossed");
        let seen = Seen {
            at: Some(Instant::now()),
            ..Seen::default()
        };
        let fired = rest_with(&state, &seen, |s| lock(&s.signals).set("room.temp", 26.0));
        assert!(fired < Duration::from_millis(700), "{fired:?}");
        state.shutdown.store(true, Ordering::SeqCst);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Waits for `done`, for at most 30 s (a busy computer takes its time).
    fn wait_for(what: &str, done: impl Fn() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(30);
        while !done() {
            assert!(Instant::now() < deadline, "{what}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// The render loop with a demo wireless fan cluster playing fire as a loop:
    /// paused while a game runs, or put to sleep with the PC, it forgets its loop
    /// (as the real fans do), and gets it again once it runs again.
    #[test]
    fn a_cluster_gets_its_loop_again_after_a_pause_or_a_sleep() {
        let (state, dir) = service("loop-again");
        let cluster = candela_core::virtual_device::VirtualDevice::wireless_cluster("cluster", "Cluster", 2, false);
        state.devices.adopt(Box::new(cluster), &crate::config::DeviceSettings::default());
        state.rebuild_engine();
        let fire = serde_json::from_value(json!({ "layers": [{ "name": "Fire", "effect": { "type": "fire" } }] })).unwrap();
        lock(&state.engine).set_scene(fire).unwrap();
        let render = spawn(Arc::clone(&state)).unwrap();
        let looping = || {
            let devices = state.devices.snapshot();
            matches!(devices[0].status.playback, Some(candela_core::Playback::Loop { seamless: true, .. }))
        };
        wait_for("the loop goes up", looping);
        for pause in [true, false] {
            if pause {
                state.devices.set_paused(&["virtual:cluster".to_string()].into());
                std::thread::sleep(Duration::from_millis(1200));
                state.devices.set_paused(&Default::default());
            } else {
                state.devices.suspend_all(Duration::from_secs(2));
                std::thread::sleep(Duration::from_millis(1200));
                state.devices.wake_all();
            }
            // Its status, read from the device at least once a second: the loop
            // again, not the live frames.
            std::thread::sleep(Duration::from_millis(1500));
            assert!(looping(), "after a {}: {:?}", if pause { "pause" } else { "sleep" }, state.devices.snapshot()[0].status.playback);
        }
        state.shutdown.store(true, Ordering::SeqCst);
        render.join().unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The render loop itself, resting on a still scene: a threshold's event still
    /// reaches the engine (and the event log).
    #[test]
    fn threshold_events_reach_the_engine_while_the_loop_rests() {
        let (state, dir) = service("threshold-loop");
        lock(&state.signals).set_thresholds(vec![room_hot()]);
        lock(&state.signals).set("room.temp", 24.0);
        let render = spawn(Arc::clone(&state)).unwrap();
        wait_for("it rests", || lock(&state.stats).idle);
        std::thread::sleep(Duration::from_millis(100));
        lock(&state.signals).set("room.temp", 26.0);
        let fired = Instant::now();
        wait_for("the event arrives", || {
            lock(&state.recent_events).iter().any(|e| e.event.name == "room_hot")
        });
        assert!(fired.elapsed() < Duration::from_millis(700), "{:?}: not left for the keep-alive frame", fired.elapsed());
        state.shutdown.store(true, Ordering::SeqCst);
        render.join().unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Whether sound is used is looked at by frames only: while the loop rests, the
    /// keep-alive frame (once a second) still does, so the capture stops once
    /// nothing uses it and starts when a screen reads a sound value.
    #[test]
    fn sound_is_still_looked_after_while_the_loop_rests() {
        let dir = std::env::temp_dir().join(format!("candela-render-{}-sound", std::process::id()));
        let overrides = crate::config::Overrides {
            demo: true,
            no_hid: true,
            ..Default::default()
        };
        let state = AppState::new(crate::config::Config::default(), dir.join("config.json"), overrides);
        let capturing = || state.audio.status().2.active;
        let scene = |opacity: serde_json::Value| -> candela_core::SceneSpec {
            serde_json::from_value(json!({ "layers": [
                { "name": "Solid", "opacity": opacity, "effect": { "type": "solid", "color": "#ff0000" } }
            ] }))
            .unwrap()
        };
        let follows_the_sound = json!({ "signal": "audio.level", "input": [0, 1], "output": [1, 1] });
        lock(&state.engine).set_scene(scene(follows_the_sound)).unwrap();
        let render = spawn(Arc::clone(&state)).unwrap();
        wait_for("a binding to sound starts the capture", capturing);
        // Nothing uses sound any more: the loop rests, and the capture stops after
        // its linger all the same.
        lock(&state.engine).set_scene(scene(json!(1.0))).unwrap();
        wait_for("it rests", || lock(&state.stats).idle);
        wait_for("the capture stops", || !capturing());
        assert!(lock(&state.stats).idle, "stopped while the loop rested");
        // A screen that shows a sound value starts it again, within about a second.
        state.audio.texts().values(&lock(&state.signals), &["audio.level".to_string()]);
        let read = Instant::now();
        wait_for("a screen's read starts the capture", capturing);
        assert!(read.elapsed() < Duration::from_millis(1500), "{:?}", read.elapsed());
        state.shutdown.store(true, Ordering::SeqCst);
        render.join().unwrap();
        state.audio.shutdown();
        let _ = std::fs::remove_dir_all(dir);
    }
}
