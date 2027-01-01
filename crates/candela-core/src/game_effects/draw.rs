//! The scene's game effects as they run: each laid over the LEDs once, when the devices
//! or the scene change, brought up to date every frame and drawn.

use super::bar::{self, Laid};
use super::levels::{State, level_of};
use super::{GameEffect, Level, Play, When};
use crate::animation::{Animation, Light, Lights, Load, Place, Placed, Room};
use crate::color::{BlendMode, Color, Rgb, blend};
use crate::layout::LedPoint;
use crate::signals::{Event, SignalBus};
use std::collections::HashMap;

/// Where an effect draws: for each level, the lights its animation takes with their
/// places; for a bar, where each light lies along it.
#[derive(Debug, Default)]
struct Laying {
    placed: Vec<Option<Placed>>,
    bar: Option<Laid>,
}

impl Laying {
    fn new(e: &GameEffect, lights: &Lights, keep: &dyn Fn(u32) -> bool) -> Self {
        let placed: Vec<Option<Placed>> =
            e.levels.iter().map(|l| l.animation.as_ref().map(|a| Placed::new(a, lights, keep))).collect();
        // A bar runs over every light any of its levels takes.
        let bar = e.bar.as_ref().filter(|_| e.lasting()).map(|b| {
            let mut takes = vec![false; lights.len()];
            for i in placed.iter().flatten().flat_map(Placed::lights) {
                takes[*i as usize] = true;
            }
            Laid::new(b, lights, |i| takes[i as usize])
        });
        Laying { placed, bar }
    }

    /// What drawing level `n`'s animation takes.
    fn load(&self, n: usize) -> Option<Load> {
        self.placed.get(n)?.as_ref().map(Placed::load)
    }

    fn lights(&self) -> impl Iterator<Item = u32> + '_ {
        self.placed.iter().flatten().flat_map(|p| p.lights().iter().copied())
    }
}

struct Running {
    spec: GameEffect,
    state: State,
    laid: Laying,
}

impl Running {
    fn new(spec: GameEffect) -> Self {
        Running { spec, state: State::default(), laid: Laying::default() }
    }
}

/// The most places the canvas picture's effects are laid over at once, its points counted
/// for each track: some 50 MB. What is beyond it isn't in that picture.
const MOST_LAID: u64 = 2_000_000;

/// How long a trial of a value lasts after the last call.
pub const TRIAL_S: f64 = 10.0;

/// An effect or an animation tried out from the editor, over the scene's effects.
struct Trial {
    running: Running,
    /// The value it shows, until `until`.
    value: Option<f32>,
    until: f64,
}

/// The scene's game effects, playing.
#[derive(Default)]
pub struct GameEffects {
    running: Vec<Running>,
    /// The same laid over the points of the canvas picture, while it is drawn: for the
    /// points of which generation (see [`crate::Engine::render_grid`]).
    /// Only those that showed since are laid.
    grid: Option<(u64, Vec<Option<Laying>>)>,
    /// When they were last brought up to date.
    now: f64,
    trial: Option<Trial>,
}

impl GameEffects {
    /// Replaces the effects. An effect that is still there as it was (same id, same
    /// everything) goes on where it was; the others start afresh, so saving the scene
    /// neither cuts nor replays what shows. Call [`GameEffects::resolve`] after.
    pub fn set_effects(&mut self, effects: Vec<GameEffect>) {
        let mut old: Vec<Option<Running>> = std::mem::take(&mut self.running).into_iter().map(Some).collect();
        self.running = effects
            .into_iter()
            .map(|spec| {
                let same = old.iter_mut().find(|o| o.as_ref().is_some_and(|o| o.spec == spec));
                let state = same.and_then(Option::take).map(|o| o.state).unwrap_or_default();
                Running { state, ..Running::new(spec) }
            })
            .collect();
        self.grid = None;
    }

    pub fn effects(&self) -> impl Iterator<Item = &GameEffect> {
        self.running.iter().map(|r| &r.spec)
    }

    /// Everything that runs: the scene's effects and the trial, which comes last.
    fn all(&self) -> impl Iterator<Item = &Running> {
        self.running.iter().chain(self.trial.as_ref().map(|t| &t.running))
    }

    /// Plays `animation` once at `now`, over the scene's effects, in place of any trial.
    /// Lay it with [`GameEffects::resolve`] after.
    pub fn try_animation(&mut self, animation: Animation, now: f64) {
        let level = Level { play: Play::Once, ..Level::new(0.0, Some(animation)) };
        let spec = GameEffect {
            id: String::new(),
            name: "Trial".into(),
            enabled: true,
            game: None,
            when: When::Event { event: String::new(), count_ms: None },
            levels: vec![level],
            margin: 0.0,
            blend: false,
            bar: None,
            only: None,
            under: false,
        };
        let mut running = Running::new(spec);
        running.state.start(&running.spec, 0, false, now);
        self.trial = Some(Trial { running, value: None, until: now });
    }

    /// Whether a trial shows `effect` now (see [`GameEffects::try_effect`]).
    pub fn tries(&self, effect: &GameEffect) -> bool {
        let shown = self.trial.as_ref().map(|t| &t.running.spec);
        shown.is_some_and(|s| *s == GameEffect { enabled: true, only: None, ..effect.clone() })
    }

    /// Shows `effect` at `now` as if its value were `value`, whatever other values say,
    /// for [`TRIAL_S`]: a value for as long as that, an event or a change as one more
    /// of them, playing the level of `value`. Calling it again with the same effect
    /// goes on with it. Returns whether it must be laid ([`GameEffects::resolve`]).
    pub fn try_effect(&mut self, effect: GameEffect, value: f32, now: f64) -> bool {
        let fresh = !self.tries(&effect);
        let spec = GameEffect { enabled: true, only: None, ..effect };
        if fresh {
            self.trial = Some(Trial { running: Running::new(spec), value: None, until: now });
        }
        let Some(t) = &mut self.trial else { return fresh };
        let (spec, state) = (&t.running.spec, &mut t.running.state);
        let level = level_of(&spec.levels, value, None, 0.0);
        let once = match spec.when {
            // A value's first one only tells where it is; a trial shows its once all the same.
            When::Value { .. } => state.value.is_none() && level.is_some_and(|n| spec.levels[n].play == Play::Once),
            When::Change { .. } | When::Event { .. } => true,
        };
        if let Some(n) = level.filter(|_| once) {
            state.start(spec, n, false, now);
        }
        t.value = Some(value);
        t.until = now + TRIAL_S;
        fresh
    }

    /// Ends the trial: what it shows fades out.
    pub fn stop_trial(&mut self, now: f64) {
        if let Some(t) = &mut self.trial {
            t.running.state.stop(now);
            t.value = None;
            t.until = now;
        }
    }

    /// Whether an effect has something to draw, so [`GameEffects::resolve`] needs the
    /// LEDs as animations see them.
    pub fn wants_lights(&self) -> bool {
        self.all().any(|r| r.spec.enabled && r.spec.levels.iter().any(|l| l.animation.is_some()))
    }

    /// Lays the effects over `lights` (the LEDs in canvas order; none: they draw
    /// nothing), leaving out the LEDs `quiet` marks (devices with game effects off).
    pub fn resolve(&mut self, lights: Option<&Lights>, quiet: Option<&[bool]>) {
        let keep = |i: u32| quiet.is_none_or(|q| !q.get(i as usize).copied().unwrap_or(false));
        let trial = self.trial.as_mut().map(|t| &mut t.running);
        for r in self.running.iter_mut().chain(trial) {
            r.laid = lights.map_or_else(Laying::default, |l| Laying::new(&r.spec, l, &keep));
        }
        self.grid = None;
    }

    /// Brings every effect to `now` with the values in `signals`.
    pub fn update(&mut self, now: f64, signals: &SignalBus) {
        for r in &mut self.running {
            let (value, allowed) = (r.spec.value(signals), r.spec.allowed(signals));
            r.state.update(&r.spec, value, allowed, now);
        }
        if let Some(t) = &mut self.trial {
            // Only a value lasts; an event or a change came at the call.
            let lasts = matches!(t.running.spec.when, When::Value { .. }) && now < t.until;
            t.running.state.update(&t.running.spec, t.value.filter(|_| lasts), true, now);
            if now >= t.until && !t.running.state.shows() {
                self.trial = None;
            }
        }
        self.now = now;
    }

    /// An event came at `now`; returns the names of the effects it started.
    pub fn event(&mut self, ev: &Event, now: f64) -> Vec<&str> {
        let mut started = Vec::new();
        for r in &mut self.running {
            if r.state.event(&r.spec, ev, now) {
                started.push(r.spec.name.as_str());
            }
        }
        started
    }

    /// What each picture the effects show at `now` takes (see [`Room`]).
    pub fn loads(&self, now: f64) -> impl Iterator<Item = Load> + '_ {
        self.all().flat_map(move |r| pictures(&r.spec, &r.state, now).into_iter().filter_map(|n| r.laid.load(n)))
    }

    /// Draws the effects beneath a game's own lighting (`under`), or the others, over
    /// `canvas` (the LEDs), later ones over earlier ones, as far as there is `room`.
    pub fn draw(&self, now: f64, canvas: &mut [Color], under: bool, room: &mut Room) {
        for r in self.all().filter(|r| r.spec.under == under) {
            draw_one(&r.spec, &r.state, &r.laid, now, canvas, room);
        }
    }

    /// Draws every effect over `points` of the canvas picture (see
    /// [`crate::Engine::render_grid`]), whose places changed with `generation`: the
    /// picture is one device without keys, so only what doesn't keep to an area of
    /// keys, kinds or devices shows.
    pub fn draw_grid(&mut self, now: f64, points: &[LedPoint], generation: u64, canvas: &mut [Color]) {
        if !self.all().any(|r| r.state.shows()) {
            return;
        }
        let count = self.all().count();
        if self.grid.as_ref().is_none_or(|(g, laid)| *g != generation || laid.len() != count) {
            self.grid = Some((generation, std::iter::repeat_with(|| None).take(count).collect()));
        }
        let Some((_, mut laid)) = self.grid.take() else { return };
        // Those that show are laid, the topmost first to have room; one that only ever
        // waits for its event costs nothing.
        let size = |r: &Running| {
            let tracks: usize = r.spec.levels.iter().filter_map(|l| l.animation.as_ref()).map(|a| a.tracks.len()).sum();
            Load { plain: (tracks * points.len()) as u64, moment: 0 }
        };
        let mut room = Room::within(MOST_LAID, self.all().filter(|r| r.state.shows()).map(size).sum());
        let fits: Vec<bool> = self.all().map(|r| r.state.shows() && room.take(size(r)).is_some()).collect();
        if fits.iter().zip(&laid).any(|(fits, laid)| *fits && laid.is_none()) {
            let lights: Vec<Light> = points
                .iter()
                .enumerate()
                .map(|(i, p)| Light {
                    at: [p.x, p.y],
                    canvas: [p.x, p.y],
                    place: Place::Keys,
                    seed: i as u32,
                    device: "",
                    kind: None,
                    key: None,
                    led: i as u32,
                })
                .collect();
            let lights = Lights::new(&lights);
            for ((r, fits), laid) in self.all().zip(&fits).zip(&mut laid) {
                if !fits {
                    *laid = None;
                } else if laid.is_none() {
                    *laid = Some(Laying::new(&r.spec, &lights, &|_| true));
                }
            }
        }
        let shown = || self.all().zip(&laid).filter_map(|(r, laid)| Some((r, laid.as_ref()?)));
        let mut room = Room::of(shown().flat_map(|(r, laid)| pictures(&r.spec, &r.state, now).into_iter().filter_map(|n| laid.load(n))));
        for under in [true, false] {
            for (r, laid) in shown().filter(|(r, _)| r.spec.under == under) {
                draw_one(&r.spec, &r.state, laid, now, canvas, &mut room);
            }
        }
        self.grid = Some((generation, laid));
    }

    /// Whether what the effects show changes from frame to frame while no value
    /// changes (see [`crate::Engine::is_settled`]).
    pub fn moves(&self) -> bool {
        self.all().any(|r| r.state.moves(&r.spec, self.now))
    }

    /// Whether an effect is drawn beneath what a game lights itself.
    pub fn any_under(&self) -> bool {
        self.all().any(|r| r.spec.enabled && r.spec.under)
    }

    /// Whether an effect shows something on any of the LEDs `leds` (canvas indices,
    /// one device's).
    pub fn lights(&self, leds: std::ops::Range<usize>) -> bool {
        self.all().any(|r| r.state.shows() && r.laid.lights().any(|i| leds.contains(&(i as usize))))
    }

    /// Every signal the effects read, for the loop that draws to wake on.
    pub fn signals(&self) -> impl Iterator<Item = &str> {
        self.running.iter().filter(|r| r.spec.enabled).flat_map(|r| r.spec.signals())
    }
}

/// The levels whose animations effect `e` shows at `now`, in the order they are drawn: one
/// that shows twice is there twice.
fn pictures(e: &GameEffect, state: &State, now: f64) -> Vec<usize> {
    if !e.lasting() {
        return state.shown.iter().filter(|s| s.strength(e, now).is_some()).map(|s| s.level).collect();
    }
    let Some((v, _)) = state.lasting(now) else { return Vec::new() };
    if e.bar.is_some() {
        return (0..e.levels.len()).collect();
    }
    blended(e, state, v).into_iter().filter(|(_, weight)| *weight > 0.0).map(|(n, _)| n).collect()
}

/// The level a lasting effect is in: once the value has gone, the one it was in.
fn lasting_level(e: &GameEffect, state: &State, v: f32) -> Option<usize> {
    if state.value.is_some() { state.level } else { level_of(&e.levels, v, None, 0.0) }
}

/// The two levels a blend mixes at `v`, with how much of each: by where the value is
/// between them.
fn blended(e: &GameEffect, state: &State, v: f32) -> Vec<(usize, f32)> {
    let Some(n) = lasting_level(e, state, v) else { return Vec::new() };
    let k = e.levels.get(n + 1).map_or(0.0, |next| {
        let from = e.levels[n].from;
        ((v - from) / (next.from - from)).clamp(0.0, 1.0)
    });
    vec![(n, 1.0 - k), (n + 1, k)]
}

/// Draws what effect `e` shows at `now` over `canvas`, where `laid` says, as far as there
/// is `room`.
fn draw_one(e: &GameEffect, state: &State, laid: &Laying, now: f64, canvas: &mut [Color], room: &mut Room) {
    if e.lasting() {
        return draw_lasting(e, state, laid, now, canvas, room);
    }
    for s in &state.shown {
        let (Some(k), Some(level), Some(Some(placed))) = (s.strength(e, now), e.levels.get(s.level), laid.placed.get(s.level))
        else {
            continue;
        };
        let (Some(a), Some(trail)) = (&level.animation, room.take(placed.load())) else { continue };
        let alpha = k * level.opacity();
        a.draw_within(placed, (now - s.start) * 1000.0, s.held, trail, |i, c, cover| paint(canvas, i, c, cover * alpha));
    }
}

/// A bar or a blend: the pictures of the levels, all running from when the value came.
fn draw_lasting(e: &GameEffect, state: &State, laid: &Laying, now: f64, canvas: &mut [Color], room: &mut Room) {
    let Some((v, fade)) = state.lasting(now) else { return };
    let ms = (now - state.since) * 1000.0;
    if let (Some(b), Some(on_bar)) = (&e.bar, &laid.bar) {
        let level = lasting_level(e, state, v);
        let filled = bar::filled(b, v);
        for (n, l) in e.levels.iter().enumerate() {
            let (Some(a), Some(Some(placed))) = (&l.animation, laid.placed.get(n)) else { continue };
            let Some(trail) = room.take(placed.load()) else { continue };
            let alpha = l.opacity() * fade;
            a.draw_within(placed, ms, true, trail, |i, c, cover| {
                let Some((lit, place)) = on_bar.at(i, filled) else { return };
                // Each light shows the level of the value it stands for, or with
                // `whole` the level of the value now.
                let own = if b.whole { level } else { level_of(&e.levels, bar::value_at(b, place), None, 0.0) };
                if lit > 0.0 && own == Some(n) {
                    paint(canvas, i, c, cover * lit * alpha);
                }
            });
        }
        return;
    }
    // Each light's colour in linear light times its cover, and its cover.
    let mut mixed: HashMap<u32, [f32; 4]> = HashMap::new();
    for (m, weight) in blended(e, state, v) {
        let Some(l) = e.levels.get(m).filter(|_| weight > 0.0) else { continue };
        let (Some(a), Some(Some(placed))) = (&l.animation, laid.placed.get(m)) else { continue };
        let Some(trail) = room.take(placed.load()) else { continue };
        let weight = weight * l.opacity();
        a.draw_within(placed, ms, true, trail, |i, c, cover| {
            let (lin, a) = (Color::from_rgb8(c), cover * weight);
            let sum = mixed.entry(i).or_default();
            *sum = [sum[0] + lin.r * a, sum[1] + lin.g * a, sum[2] + lin.b * a, sum[3] + a];
        });
    }
    for (i, [r, g, b, a]) in mixed {
        if let Some(dst) = canvas.get_mut(i as usize).filter(|_| a > 0.0) {
            *dst = blend(*dst, Color::rgb(r / a, g / a, b / a).with_alpha(a.min(1.0) * fade), BlendMode::Normal, 1.0);
        }
    }
}

fn paint(canvas: &mut [Color], i: u32, color: Rgb, alpha: f32) {
    if let Some(dst) = canvas.get_mut(i as usize) {
        *dst = blend(*dst, Color::from_rgb8(color).with_alpha(alpha), BlendMode::Normal, 1.0);
    }
}
