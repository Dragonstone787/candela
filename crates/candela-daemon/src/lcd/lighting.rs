//! Screens in the colours of the lighting: a screen's `lighting` setting, and the
//! lights taken from the render loop for it.
//!
//! A screen with the setting asks for the lights of its source each time it draws
//! ([`LightingTap::want`]). Only while some screen asks does the render loop take
//! them, after it has drawn a frame and at most [`EVERY`] (15 a second): the colours
//! of the LEDs on the canvas, in linear light before brightness and the devices'
//! colour correction, with everything that draws on them (the scene, a game's
//! lighting, reactions, highlights), and for a device that plays an effect of its own
//! or takes only still lighting, the colour that stands for it. Lights that didn't
//! change since the last time are handed on as they were, so a screen sees at once
//! that nothing is new. A screen that stops asking costs nothing after [`WANT_FOR`].
//! A new or changed ask wakes the render loop, so the first colours come at once
//! even while it rests; with still lights it rests again after that frame.
//!
//! While graphics card and memory lighting holds still in a game
//! (`game_hold.rs`), a screen taking its colours from such a device keeps the
//! colours it had, as the lights do.
//!
//! Lights that copy the monitor ([`Lights::of_screen`]) colour the screen like any
//! others, but what is made from them stays on this PC: other computers get neither the
//! picture's preview nor the colours in its status, just as they get those lights dark.

use super::LcdEnv;
use crate::state::{AppState, lock};
use candela_core::{Engine, Rgb};
use candela_lcd::render::lighting::{Backdrop, Follow, Light, Lighting, backdrop, backdrop_size, pick};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// The lights are taken this often at most while a screen wants them.
pub const EVERY: Duration = Duration::from_millis(66);
/// A screen takes new colours this often at most, a little under [`EVERY`] so that a
/// screen of 30 pictures a second takes them with every second one. Nobody sees a colour
/// glide in more steps than that, and each step is a whole picture to draw.
const STEP: Duration = Duration::from_millis(60);
/// A screen's ask counts this long; one that doesn't ask again is forgotten.
const WANT_FOR: Duration = Duration::from_secs(2);
/// The most lights a screen's colours are made from: of more (all devices of a big
/// desk) every so many is taken, evenly.
const MAX_LIGHTS: usize = 256;
/// The longest a source's name (a device id) may be.
const MAX_FROM: usize = 200;

/// A screen's `lighting` setting: its dashboard takes its colours from the lights
/// of a device, or of all of them, and maybe the lights as its background.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LcdLighting {
    /// `"own"` (the device the screen is built into), `"all"` or a lighting device's
    /// id. An id this PC doesn't have (from another PC's settings) counts as `"own"`,
    /// and a screen without a device of its own takes all lights.
    #[serde(default = "own")]
    pub from: String,
    /// The lights, blurred and dimmed, are the background (a layout's picture stays).
    #[serde(default, skip_serializing_if = "is_false")]
    pub background: bool,
}

fn own() -> String {
    "own".into()
}

fn is_false(b: &bool) -> bool {
    !*b
}

impl Default for LcdLighting {
    fn default() -> Self {
        Self { from: own(), background: false }
    }
}

/// `lighting` of a `PATCH`: `null` or `{ "from", "background" }`, both optional.
pub fn parse(v: &Value) -> Result<Option<LcdLighting>, String> {
    if v.is_null() {
        return Ok(None);
    }
    let obj = v.as_object().ok_or("lighting must be { from, background } or null")?;
    if let Some(k) = obj.keys().find(|k| !matches!(k.as_str(), "from" | "background")) {
        return Err(format!("unknown field lighting.{k}"));
    }
    let from = match obj.get("from") {
        None | Some(Value::Null) => own(),
        Some(Value::String(s)) if !s.trim().is_empty() && s.len() <= MAX_FROM => s.trim().to_string(),
        Some(_) => return Err("lighting.from must be \"own\", \"all\" or a lighting device's id".into()),
    };
    let background = match obj.get("background") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(_) => return Err("lighting.background must be true or false".into()),
    };
    Ok(Some(LcdLighting { from, background }))
}

/// Whose lights a screen takes, as found on this PC.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Source {
    All,
    Device(String),
}

impl Source {
    /// As the API says it: `"all"` or the device's id.
    pub fn name(&self) -> &str {
        match self {
            Source::All => "all",
            Source::Device(id) => id,
        }
    }
}

/// The lights of a source at a moment.
#[derive(Debug, PartialEq)]
pub struct Lights {
    pub source: Source,
    pub lights: Vec<Light>,
    /// The lighting is off (the brightness at zero, the device's own too): nothing of
    /// it shows.
    pub dark: bool,
    /// Some of them show what is on the monitor (a layer that copies the screen): what is
    /// made from them is for this PC only, as the lights themselves are.
    pub of_screen: bool,
    /// Bumped only when the lights changed.
    pub seq: u64,
}

/// What a screen asked for, and when it last did.
struct Want {
    from: String,
    asked: Instant,
}

/// The lights for the screens that want them: what they ask for, filled in by the
/// render loop (see the module's description).
#[derive(Default)]
pub struct LightingTap {
    wants: Mutex<HashMap<String, Want>>,
    /// Some screen asked (the render loop's quick look).
    any: AtomicBool,
    /// Each screen's device (`AppState::screen_devices`), for `"own"`.
    owners: Mutex<HashMap<String, String>>,
    /// The lights each screen gets, by screen id; screens with the same source share them.
    taken: Mutex<HashMap<String, Arc<Lights>>>,
    seq: AtomicU64,
    next: Mutex<Option<Instant>>,
    wake: OnceLock<Arc<crate::render::Wake>>,
}

impl LightingTap {
    /// Screen `screen` wants the lights `from` says (see [`LcdLighting::from`]) now;
    /// the lights it gets, once the render loop took them. A new or changed ask wakes
    /// the render loop.
    pub fn want(&self, screen: &str, from: &str, now: Instant) -> Option<Arc<Lights>> {
        let fresh = {
            let mut wants = lock(&self.wants);
            let fresh = wants.get(screen).is_none_or(|w| w.from != from);
            wants.insert(screen.to_string(), Want { from: from.to_string(), asked: now });
            fresh
        };
        self.any.store(true, Ordering::Release);
        if fresh {
            lock(&self.taken).remove(screen);
            *lock(&self.next) = None;
            if let Some(w) = self.wake.get() {
                w.wake();
            }
        }
        lock(&self.taken).get(screen).cloned()
    }

    /// Screen `screen` doesn't want lights any more.
    pub fn unwant(&self, screen: &str) {
        lock(&self.wants).remove(screen);
        lock(&self.taken).remove(screen);
    }

    /// How many screens ask now.
    #[cfg(test)]
    pub(crate) fn asking(&self) -> usize {
        lock(&self.wants).len()
    }

    /// Each screen's device, by screen id (as `AppState::screen_devices` has them).
    pub fn set_owners(&self, owners: impl IntoIterator<Item = (String, String)>) {
        *lock(&self.owners) = owners.into_iter().collect();
    }

    /// Whether the lights are to be taken at `now`: some screen wants them and the
    /// last time is [`EVERY`] ago.
    pub(crate) fn due(&self, now: Instant) -> bool {
        if !self.any.load(Ordering::Acquire) {
            return false;
        }
        let mut next = lock(&self.next);
        if next.is_some_and(|n| now < n) {
            return false;
        }
        *next = Some(now + EVERY);
        true
    }

    /// Takes the lights for the screens that want them from `engine`'s last frame.
    /// `flat` gives, by the device's index in the engine, the one colour a device
    /// shows instead of its LEDs (an effect of its own, still lighting); `held` are the
    /// devices whose lighting holds still now.
    pub fn take(&self, engine: &Engine, flat: &dyn Fn(usize) -> Option<Rgb>, held: &[String], now: Instant) {
        let wants: Vec<(String, String)> = {
            let mut wants = lock(&self.wants);
            wants.retain(|_, w| now.saturating_duration_since(w.asked) < WANT_FOR);
            if wants.is_empty() {
                self.any.store(false, Ordering::Release);
                lock(&self.taken).clear();
                return;
            }
            wants.iter().map(|(screen, w)| (screen.clone(), w.from.clone())).collect()
        };
        let owners = lock(&self.owners).clone();
        let copied = engine.screen_leds();
        let here = |id: &str| engine.devices().iter().position(|d| d.id == id);
        let resolve = |screen: &str, from: &str| -> Source {
            let own = || owners.get(screen).filter(|id| here(id).is_some()).map_or(Source::All, |id| Source::Device(id.clone()));
            match from {
                "all" => Source::All,
                "own" => own(),
                id if here(id).is_some() => Source::Device(id.to_string()),
                _ => own(),
            }
        };
        let mut taken = lock(&self.taken);
        let before: HashMap<Source, Arc<Lights>> = taken.values().map(|l| (l.source.clone(), Arc::clone(l))).collect();
        let mut made: HashMap<Source, Arc<Lights>> = HashMap::new();
        let mut next: HashMap<String, Arc<Lights>> = HashMap::new();
        for (screen, from) in wants {
            let source = resolve(&screen, &from);
            let lights = match made.get(&source) {
                Some(l) => Arc::clone(l),
                None => {
                    let old = before.get(&source);
                    let holds = matches!(&source, Source::Device(id) if held.contains(id));
                    let lights = match old {
                        Some(old) if holds => Arc::clone(old),
                        _ => {
                            let (lights, dark) = lights_of(engine, &source, flat);
                            let of_screen = copied.as_ref().is_some_and(|lit| shows_screen(engine, &source, lit));
                            match old {
                                Some(old) if old.lights == lights && old.dark == dark && old.of_screen == of_screen => Arc::clone(old),
                                _ => {
                                    let seq = self.seq.fetch_add(1, Ordering::Relaxed) + 1;
                                    Arc::new(Lights { source: source.clone(), lights, dark, of_screen, seq })
                                }
                            }
                        }
                    };
                    made.insert(source, Arc::clone(&lights));
                    lights
                }
            };
            next.insert(screen, lights);
        }
        *taken = next;
    }
}

/// The lights of `source` on `engine`'s canvas, and whether its lighting is off. A
/// device's lights are where they are on it, all lights where they are on the desk.
fn lights_of(engine: &Engine, source: &Source, flat: &dyn Fn(usize) -> Option<Rgb>) -> (Vec<Light>, bool) {
    let off = engine.master_brightness() * engine.dim() <= 0.0;
    let canvas = engine.canvas();
    let devices: Vec<usize> = match source {
        Source::All => (0..engine.devices().len()).collect(),
        Source::Device(id) => engine.devices().iter().position(|d| d.id == *id).into_iter().collect(),
    };
    let points = match source {
        Source::All => engine.leds(),
        Source::Device(_) => engine.local_leds(),
    };
    let total: usize = devices.iter().filter_map(|&i| engine.led_range(i)).map(|r| r.len()).sum();
    let stride = total.div_ceil(MAX_LIGHTS).max(1);
    let linear = |c: Rgb| [c.r, c.g, c.b].map(|v| candela_core::color::srgb_to_linear(f32::from(v) / 255.0));
    let mut out = Vec::with_capacity(total.min(MAX_LIGHTS));
    let mut lit_devices = 0;
    let mut k = 0usize;
    for &i in &devices {
        let Some(range) = engine.led_range(i) else { continue };
        let device = &engine.devices()[i];
        let shows = device.calibration.brightness > 0.0;
        lit_devices += usize::from(shows);
        let one = flat(i).map(linear);
        for led in range {
            let skip = !k.is_multiple_of(stride);
            k += 1;
            if skip {
                continue;
            }
            let (Some(p), Some(c)) = (points.get(led), canvas.get(led)) else { continue };
            let rgb = if !shows { [0.0; 3] } else { one.unwrap_or([c.r, c.g, c.b].map(|v| v.clamp(0.0, 1.0))) };
            out.push(Light { x: p.x, y: p.y, rgb });
        }
    }
    (out, off || lit_devices == 0)
}

/// Whether any LED of `source` is among those a layer that copies the monitor lights
/// (`lit`, see [`Engine::screen_leds`]).
fn shows_screen(engine: &Engine, source: &Source, lit: &[bool]) -> bool {
    (0..engine.devices().len())
        .filter(|&i| matches!(source, Source::All) || engine.devices()[i].id == source.name())
        .filter_map(|i| engine.led_range(i))
        .any(|range| lit.get(range).is_some_and(|l| l.contains(&true)))
}

/// Takes the lights for the screens that want them, after the render loop drew a
/// frame: cheap when none does, and at most every [`EVERY`].
pub fn sample(state: &AppState, engine: &Engine, flat: &dyn Fn(usize) -> Option<Rgb>, now: Instant) {
    let tap = &state.lcds.lighting;
    tap.wake.get_or_init(|| Arc::clone(&state.render_wake));
    if !tap.due(now) {
        return;
    }
    let held = {
        let hold = lock(&state.game_hold);
        if hold.holding { hold.devices.clone() } else { Vec::new() }
    };
    tap.take(engine, flat, &held, now);
}

/// What a screen shows of the lighting now, for its status (`status.lighting`).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct LitNow {
    /// Whose lights: `"all"` or a device's id.
    pub from: String,
    /// The colours as drawn: readable on the layout, `amount` of the way from the
    /// layout's own.
    pub accent: String,
    pub secondary: String,
    /// 0 (the layout's own colours, the lights are off) to 1.
    pub amount: f32,
    /// The lights as the background: its cells, row by row from the top, as
    /// `#rrggbb` each.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub backdrop: Option<BackdropView>,
    /// Made from lights that show what is on the monitor: other computers don't get it.
    #[serde(skip)]
    pub of_screen: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct BackdropView {
    pub cols: u32,
    pub rows: u32,
    pub colors: Vec<String>,
}

/// How one screen follows the lights: what it last heard of them, the glide of its
/// colours, its background.
#[derive(Default)]
pub(super) struct ScreenLighting {
    follow: Follow,
    /// The lights last heard (their `seq`) and whose they were.
    seq: Option<u64>,
    source: Option<Source>,
    /// The lights last heard while they were lit, and the background made from them for a
    /// screen of that size, once the setting wants one.
    heard: Option<Arc<Lights>>,
    backdrop: Option<((u32, u32), Backdrop)>,
    wanted: bool,
    /// What was last shown ([`STEP`]).
    shown: Option<Shown>,
    /// The lights come from somewhere else now (for the status, even when they look
    /// the same).
    moved: bool,
    /// The lights last heard show what is on the monitor, and until when colours from such
    /// lights are still in what shows (they glide, see [`TRACE`]).
    from_screen: bool,
    trace_until: Duration,
    /// What shows now is made from such lights.
    of_screen: bool,
}

/// The colours the lights had are out of the screen's this long after the lights changed:
/// a dozen times what the glide takes for most of the way.
const TRACE: Duration = Duration::from_secs(1);

/// The colours a screen was last given, when, and the setting and size they were made for.
struct Shown {
    at: Duration,
    setting: LcdLighting,
    size: (u32, u32),
    lighting: Option<Lighting>,
}

impl ScreenLighting {
    /// The lighting dashboard `screen` (`size` pixels) shows at `t` (`now` on the clock),
    /// with the setting `setting`: `None` when it shows its layout's own colours.
    pub(super) fn at(&mut self, env: &LcdEnv, screen: &str, setting: Option<&LcdLighting>, size: (u32, u32), now: Instant, t: Duration) -> Option<Lighting> {
        let Some(setting) = setting else {
            if std::mem::take(&mut self.wanted) {
                env.lighting.unwant(screen);
                *self = Self::default();
            }
            return None;
        };
        self.wanted = true;
        if let Some(shown) = &self.shown
            && shown.setting == *setting
            && shown.size == size
            && t.saturating_sub(shown.at) < STEP
        {
            return shown.lighting.clone();
        }
        let lighting = self.now(env, screen, setting, size, now, t);
        self.shown = Some(Shown { at: t, setting: setting.clone(), size, lighting: lighting.clone() });
        lighting
    }

    /// The colours to show at `t`, worked out (see [`ScreenLighting::at`]).
    fn now(&mut self, env: &LcdEnv, screen: &str, setting: &LcdLighting, size: (u32, u32), now: Instant, t: Duration) -> Option<Lighting> {
        if let Some(lights) = env.lighting.want(screen, &setting.from, now)
            && self.seq != Some(lights.seq)
        {
            self.seq = Some(lights.seq);
            self.from_screen = lights.of_screen;
            if self.source.as_ref() != Some(&lights.source) {
                self.source = Some(lights.source.clone());
                self.moved = true;
            }
            let picked = if lights.dark { None } else { pick(&lights.lights) };
            self.follow.hear(picked, t);
            if picked.is_some_and(|p| p.lit > 0.0) {
                self.heard = Some(lights);
                self.backdrop = None;
            }
        }
        // Made when the lights are new, and when the setting is: still lights say nothing new.
        if !setting.background {
            self.backdrop = None;
        } else if self.backdrop.as_ref().is_none_or(|(made_for, _)| *made_for != size)
            && let Some(heard) = &self.heard
        {
            let (cols, rows) = backdrop_size(size.0, size.1);
            self.backdrop = Some((size, Backdrop { cols, rows, rgb: backdrop(&heard.lights, cols, rows) }));
        }
        self.follow.step(t);
        if self.from_screen {
            self.trace_until = t + TRACE;
        }
        let of_screen = t < self.trace_until || self.heard.as_ref().is_some_and(|h| h.of_screen);
        let shown = self.follow.shown();
        let of_screen = of_screen && shown.is_some();
        self.moved |= self.of_screen != of_screen;
        self.of_screen = of_screen;
        let (accent, secondary, amount) = shown?;
        let backdrop = self.backdrop.as_ref().map(|(_, b)| b.clone());
        Some(Lighting { accent, secondary, amount, backdrop })
    }

    /// Whether the lights came from somewhere else since the last time asked.
    pub(super) fn moved(&mut self) -> bool {
        std::mem::take(&mut self.moved)
    }

    /// Whether what shows is made from lights that show what is on the monitor.
    pub(super) fn of_screen(&self) -> bool {
        self.wanted && self.of_screen
    }

    /// What the status says of it, with the colours as `renderer` draws them: `None`
    /// while it shows the layout's own (no lights yet, or they are off).
    pub(super) fn view(&self, renderer: &candela_lcd::render::Renderer, lighting: Option<&Lighting>) -> Option<LitNow> {
        let lit = renderer.lit_colours()?;
        let from = self.source.as_ref().map_or("", Source::name).to_string();
        let backdrop = lighting.and_then(|l| l.backdrop.as_ref()).map(|b| BackdropView {
            cols: b.cols,
            rows: b.rows,
            colors: b.rgb.chunks_exact(3).map(|c| format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])).collect(),
        });
        Some(LitNow {
            from,
            accent: lit.accent.to_hex(),
            secondary: lit.secondary.to_hex(),
            amount: (lit.amount * 100.0).round() / 100.0,
            backdrop,
            of_screen: self.of_screen,
        })
    }
}

#[cfg(test)]
mod tests;
