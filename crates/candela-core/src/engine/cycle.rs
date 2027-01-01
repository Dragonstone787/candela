//! One cycle of a device's lighting, for devices that play an uploaded loop on
//! their own (wireless fans, whose radio link carries only a few frames a
//! second, but which play an uploaded animation smoothly).
//!
//! The lighting repeats when every layer that lights the device either stands
//! still or comes round by itself at a fixed pace ([`Effect::period`]: a wave, a
//! colour cycle, breathing, a chase), nothing follows a signal, sound or the
//! screen, and no reaction, Chroma game, highlight or profile fade draws over it.
//! Its cycle is then the shortest time after which every layer has come round a
//! whole number of times: an exact one, which the live frames follow.
//!
//! Lighting that moves on steadily but never repeats (fire, plasma, twinkling:
//! [`Effect::steady`]), or whose layers come round together only after too long,
//! gets a seamless loop instead: some seconds of it, the [`CROSSFADE_S`] seconds
//! after them faded into their start, so the last frame leads into the first like
//! any other two. It shows the same colours at the same speed, though not the very
//! sparks the live frames show. Smooth first, long second: its first second, drawn
//! at the device's frames a second, shows how much the lighting changes from frame
//! to frame, and so how many frames a second it needs (`PACE_STEP`: fire, rain
//! and twinkling every one, Watercolour about 5). It is then as long as
//! [`SEAMLESS_FRAMES`] frames at that pace, up to [`SEAMLESS_S`]: 10 s of quick
//! lighting, 20 s of slow. Under it, the layers that do come round (a wave under
//! twinkling) make it a whole number of their laps, at least one. A device that
//! can't hold all of it plays a shorter part, at its pace if it can, never shorter
//! than [`seamless_least`] unless even that doesn't fit thinned out; the loop says
//! how its parts begin ([`DeviceCycle::unfaded`], [`DeviceCycle::shortest`]).
//!
//! A lap longer than [`LONG_LAP_S`] gets at most [`LONG_LAP_FPS`] frames a second
//! (an exact one) and no more frames than a lap of [`LONG_LAP_S`] has: slow
//! lighting costs no more to draw than a quick one.
//!
//! The frames are drawn by layers of their own, built from the same scene and put
//! where the running ones stand, so the devices see nothing of it. Only what
//! lights the devices asked for is drawn, and devices whose cycles have the same
//! length and rate are drawn together ([`Engine::device_cycles`]): three fan
//! clusters cost about what one does, and far less than the whole canvas.
//!
//! An exact cycle's frames sit at fixed moments of the lighting, whole steps from
//! where [`Engine::elapsed`] started, whenever it is worked out: unchanged
//! lighting gives the same frames again, and only where the lighting stands in
//! them ([`DeviceCycle::offset`]) moves on. So a device that plays the cycle
//! already can tell it has it.
//!
//! [`Effect::period`]: crate::effects::Effect::period
//! [`Effect::steady`]: crate::effects::Effect::steady

use super::{Engine, LayerRuntime, Lights, SceneRuntime, draw_scene, resolve_scene, walk};
use crate::color::{Color, Rgb};
use crate::effects::{EffectSpec, RenderContext};
use crate::param::Param;
use crate::signals::SignalBus;
use std::ops::Range;

/// One cycle of a device's lighting (see [`Engine::device_cycle`]).
#[derive(Clone, Debug, PartialEq)]
pub struct DeviceCycle {
    /// The device's frames, as [`Engine::device_frame`] gives them, spread evenly
    /// over the period. For a seamless loop the first one is the moment the last
    /// [`Engine::render`] drew; for an exact cycle that moment is `offset` into it.
    pub frames: Vec<Vec<Rgb>>,
    /// Seconds.
    pub period: f64,
    /// The lighting comes round exactly, and the live frames follow the cycle;
    /// `false`: a seamless loop of lighting that never repeats, which shows what
    /// the live frames show but not in step with them.
    pub exact: bool,
    /// Seconds into the cycle the last [`Engine::render`] drew (0 for a seamless
    /// loop): the first frame showed that long before.
    pub offset: f64,
    /// A seamless loop over layers that come round (a wave under twinkling): the
    /// seconds after which they do. The loop is a whole number of these laps, and a
    /// device that can't hold all of it plays as many whole laps of it as it can.
    /// `None`: any part will do. Either way, not less than [`seamless_least`] unless
    /// even that doesn't fit with its frames thinned out.
    pub lap: Option<f64>,
    /// A seamless loop's first frames as drawn, before its end was faded into them
    /// ([`CROSSFADE_S`] of them): a part of the loop fades its own end into these.
    pub unfaded: Vec<Vec<Rgb>>,
    /// The first frames of a seamless loop's shortest part ([`seamless_least`]) as a
    /// loop of its own, the frames after that part faded into them as the engine
    /// fades (empty when the loop is no longer than that).
    pub shortest: Vec<Vec<Rgb>>,
}

/// How far, as a fraction of its own cycle, a layer may be off where the cycle
/// shared by several layers comes round (half a percent: a seam nobody sees).
const PHASE_SLACK: f64 = 0.005;
/// The most frames one cycle has.
const MAX_FRAMES: usize = 4096;
/// Seconds of lighting that never repeats in one seamless loop, at most.
pub const SEAMLESS_S: f64 = 20.0;
/// Frames in a seamless loop, at most about: quick lighting gets 10 s of it at 20 a
/// second, slow lighting up to [`SEAMLESS_S`] at fewer.
pub const SEAMLESS_FRAMES: f64 = 200.0;
/// The shortest part of a seamless loop that a device plays when it can't hold all
/// of it at its pace, in seconds: shorter, twinkles are seen to come round (see
/// [`seamless_least`]).
pub const SEAMLESS_LEAST_S: f64 = 3.0;
/// The fewest frames a second of a seamless loop.
pub const SEAMLESS_SLOWEST_FPS: f64 = 5.0;
/// How much the colour channel that changes most may change from one frame of a
/// seamless loop to the next, on average over its frames: what sets its frames a
/// second (fire, rain or twinkling change by 14 to 175 at 20 a second and get every
/// one of them; Watercolour changes by 3 to 4.5 and gets 5 or a little more).
const PACE_STEP: f64 = 16.0;
/// A pace above this share of the device's frames a second is the device's own: the
/// lighting's first second, drawn at that pace, stays the loop's start (see
/// [`Engine::device_cycles`]).
const FULL_PACE: f64 = 0.75;
/// Seconds of a seamless loop's lighting drawn first at the device's frames a second,
/// to see how fast it changes.
const PROBE_S: f64 = 1.0;
/// Laps longer than this get fewer frames a second (see [`LONG_LAP_FPS`]).
pub const LONG_LAP_S: f64 = 20.0;
/// The most frames a second of a lap longer than [`LONG_LAP_S`].
pub const LONG_LAP_FPS: f64 = 10.0;
/// Seconds of a seamless loop over which its end fades into its start.
pub const CROSSFADE_S: f64 = 1.0;
/// The longest a seamless loop's effects run before it is recorded, so they look
/// as they do after running a while (twinkles lit).
const MAX_WARMUP_S: f64 = 6.0;

/// Why there is no cycle: the lighting stands still (one frame shows it).
pub const STILL: &str = "the lighting stands still, so there is nothing to loop";
const SOUND: &str = "the effect reacts to sound";

/// How the device's lighting can loop.
#[derive(Debug, PartialEq)]
enum Shape {
    /// It comes round exactly after this many seconds.
    Exact(f64),
    /// It flows on without repeating; its effects look as they do after running
    /// for a while after this many seconds. `lap`: the layers that do come round
    /// come round together after this many seconds.
    Seamless { warmup: f64, lap: Option<f64> },
}

/// How a cycle is drawn. Devices with the same plan are drawn together.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Plan {
    /// One exact lap of `period` seconds in `count` frames.
    Exact { period: f64, count: usize },
    /// A seamless loop at up to `fps` frames a second, its effects warmed up for
    /// `warmup` seconds first; `lap` as in [`DeviceCycle::lap`].
    Seamless { fps: f64, warmup: f64, lap: Option<f64> },
}

impl Plan {
    fn new(shape: Shape, fps: f32) -> Self {
        let fps = if fps.is_finite() && fps > 0.0 { f64::from(fps) } else { 20.0 };
        match shape {
            Shape::Exact(period) => {
                // A long lap: fewer frames a second, and no more than a lap of
                // LONG_LAP_S has.
                let count = if period > LONG_LAP_S {
                    ((period * fps.min(LONG_LAP_FPS)).round() as usize).min((LONG_LAP_S * fps).round() as usize)
                } else {
                    (period * fps).round() as usize
                };
                Self::Exact { period, count: count.clamp(2, MAX_FRAMES) }
            }
            Shape::Seamless { warmup, lap } => {
                Self::Seamless { fps, warmup: warmup.min(MAX_WARMUP_S), lap: lap.filter(|l| l.is_finite() && *l > 0.0) }
            }
        }
    }
}

/// A seamless loop's length in seconds and its frames, at `pace` frames a second (of
/// at most `fps`): as long as [`SEAMLESS_FRAMES`] frames at that pace, up to
/// [`SEAMLESS_S`]; whole laps of `lap`, at least one (a lap over [`LONG_LAP_S`] with
/// no more frames than a lap of [`LONG_LAP_S`] has).
fn seamless_size(pace: f64, fps: f64, lap: Option<f64>) -> (f64, usize) {
    let longest = SEAMLESS_S.min(SEAMLESS_FRAMES / pace);
    let period = match lap {
        Some(lap) => lap * (longest / lap + 1e-9).floor().max(1.0),
        None => longest,
    };
    let count = ((period * pace).round() as usize).min((LONG_LAP_S * fps).round() as usize);
    (period, count.clamp(2, MAX_FRAMES))
}

/// The shortest part of a seamless loop over layers that come round after `lap`
/// seconds (`None`: nothing does) that a device plays when it can't hold all of it
/// at its pace: whole laps, at least [`SEAMLESS_LEAST_S`] of them, or
/// [`SEAMLESS_LEAST_S`].
pub fn seamless_least(lap: Option<f64>) -> f64 {
    match lap {
        Some(lap) if lap.is_finite() && lap > 0.0 => lap * (SEAMLESS_LEAST_S / lap - 1e-9).ceil().max(1.0),
        _ => SEAMLESS_LEAST_S,
    }
}

/// The frames a second lighting needs that changes by `step` (the colour channel that
/// changes most, on average over the frames) from frame to frame at `fps` frames a
/// second: enough that it changes by about [`PACE_STEP`] a frame, at least
/// [`SEAMLESS_SLOWEST_FPS`], and `fps` from [`FULL_PACE`] of it on.
fn pace(step: f64, fps: f64) -> f64 {
    let pace = fps * step / PACE_STEP;
    if pace >= fps * FULL_PACE { fps } else { pace.max(SEAMLESS_SLOWEST_FPS.min(fps)) }
}

/// The largest change of one colour channel from `a` to `b`.
fn biggest_change(a: &[Rgb], b: &[Rgb]) -> u8 {
    a.iter().zip(b).map(|(x, y)| x.r.abs_diff(y.r).max(x.g.abs_diff(y.g)).max(x.b.abs_diff(y.b))).max().unwrap_or(0)
}

impl Engine {
    /// One cycle of what device `device` (an engine index) shows, `fps` frames a
    /// second (at least two frames): an exact one when its lighting repeats within
    /// `longest` seconds, a seamless loop of it when it flows on steadily without
    /// repeating; otherwise why there is none, in a few words for the user ("the
    /// effect reacts to sound"). `signals` as for [`Engine::render`] (no layer
    /// that counts reads one).
    pub fn device_cycle(&self, device: usize, fps: f32, longest: f64, signals: &SignalBus) -> Result<DeviceCycle, String> {
        self.device_cycles(&[(device, fps)], longest, signals).pop().unwrap_or_else(|| Err("no cycle".into()))
    }

    /// [`Engine::device_cycle`] of several devices at once: each of `asks` is a
    /// device's engine index and its frames a second. Devices whose cycles have
    /// the same length and rate are drawn in one go, and only what lights the
    /// devices asked for is drawn.
    pub fn device_cycles(&self, asks: &[(usize, f32)], longest: f64, signals: &SignalBus) -> Vec<Result<DeviceCycle, String>> {
        let plans: Vec<Result<Plan, String>> = asks
            .iter()
            .map(|&(device, fps)| self.cycle_shape(device, longest).map(|shape| Plan::new(shape, fps)))
            .collect();
        let mut out: Vec<Option<Result<DeviceCycle, String>>> =
            plans.iter().map(|p| p.as_ref().err().map(|why| Err(why.clone()))).collect();
        for (i, plan) in plans.iter().enumerate() {
            let Ok(plan) = plan else { continue };
            if out[i].is_some() {
                continue;
            }
            let together: Vec<usize> = (i..asks.len())
                .filter(|&j| out[j].is_none() && plans[j].as_ref() == Ok(plan))
                .collect();
            let devices: Vec<usize> = together.iter().map(|&j| asks[j].0).collect();
            match self.draw_cycles(&devices, *plan, signals) {
                Ok(cycles) => {
                    for (&j, cycle) in together.iter().zip(cycles) {
                        out[j] = Some(Ok(cycle));
                    }
                }
                Err(why) => {
                    for &j in &together {
                        out[j] = Some(Err(why.clone()));
                    }
                }
            }
        }
        out.into_iter().map(|c| c.unwrap_or_else(|| Err("no cycle".into()))).collect()
    }

    /// Draws one cycle of `plan` for each of `devices` (engine indices), in one go.
    fn draw_cycles(&self, devices: &[usize], plan: Plan, signals: &SignalBus) -> Result<Vec<DeviceCycle>, String> {
        let mut rt = SceneRuntime::build(self.drawn_scene())?;
        take_clocks(&mut rt, &self.rt);
        let lights = Lights {
            devices: &self.devices,
            ranges: &self.ranges,
            leds: &self.leds,
            local_leds: &self.local_leds,
            round_leds: self.round_leds.as_deref(),
            round_local_leds: self.round_local_leds.as_deref(),
            device_ids: &self.device_ids,
        };
        resolve_scene(&mut rt, &lights);
        let ranges: Vec<Range<usize>> = devices.iter().map(|&d| self.ranges.get(d).cloned().unwrap_or(0..0)).collect();
        let mut wanted = vec![false; self.leds.len()];
        for r in &ranges {
            wanted[r.clone()].fill(true);
        }
        only_for(&mut rt, &wanted, devices);
        let mut canvas = vec![Color::BLACK; self.leds.len()];
        let mut scratch = vec![Color::TRANSPARENT; self.leds.len()];
        // Draws the scene `dt` seconds on, at `time` seconds into the cycle.
        let mut draw = |canvas: &mut Vec<Color>, time: f64, dt: f32| {
            canvas.fill(Color::BLACK);
            let ctx = RenderContext {
                time,
                dt,
                signals,
                leds: &self.leds,
                device_ids: &self.device_ids,
                layout_gen: self.layout_gen,
                screen: None,
                in_game: false,
                mask: None,
                shown: None,
                hold_clock: false,
                aspect: 1.0,
            };
            draw_scene(&mut rt, &ctx, &lights, &mut scratch, canvas);
        };
        let (fps, warmup, lap) = match plan {
            Plan::Exact { period, count } => {
                // An exact cycle's frames sit at whole steps from where `elapsed`
                // started: the first one drawn is the next step after where the
                // lighting stands.
                let step = period / count as f64;
                let offset = self.elapsed.rem_euclid(period);
                let next = (offset / step).ceil();
                let (first, lead) = (next as usize % count, (next * step - offset) as f32);
                let mut frames: Vec<Vec<Vec<Rgb>>> = devices.iter().map(|_| vec![Vec::new(); count]).collect();
                for k in 0..count {
                    draw(&mut canvas, step * k as f64, if k == 0 { lead } else { step as f32 });
                    let slot = (first + k) % count;
                    for (out, &device) in frames.iter_mut().zip(devices) {
                        self.encode_device(&canvas, slot as u64, device, &mut out[slot], None);
                    }
                }
                return Ok(frames.into_iter().map(|frames| DeviceCycle { frames, period, exact: true, offset, lap: None, unfaded: Vec::new(), shortest: Vec::new() }).collect());
            }
            Plan::Seamless { fps, warmup, lap } => (fps, warmup, lap),
        };
        // A seamless loop starts where the lighting stands, once its effects warmed
        // up, at the devices' frames a second. Its first second shows how fast the
        // lighting changes, and so how many frames a second it needs: at the
        // devices' own, it goes on from there, at fewer it starts again after it.
        let tick = 1.0 / fps;
        let warm = (warmup * fps).ceil() as usize;
        let probe = (PROBE_S * fps).round().max(2.0) as usize;
        let mut time = 0.0;
        let mut kept: Vec<Vec<Color>> = Vec::new();
        let mut seen: Vec<Vec<Rgb>> = vec![Vec::new(); devices.len()];
        let mut shown = vec![Vec::new(); devices.len()];
        let mut changes = vec![0.0f64; devices.len()];
        for k in 0..warm + probe {
            let dt = if k == 0 { 0.0 } else { tick };
            time += dt;
            draw(&mut canvas, time, dt as f32);
            if k >= warm {
                kept.push(ranges.iter().flat_map(|r| canvas[r.clone()].iter().copied()).collect());
                for (i, &device) in devices.iter().enumerate() {
                    self.encode_device(&canvas, k as u64, device, &mut shown[i], None);
                    if !seen[i].is_empty() {
                        changes[i] += f64::from(biggest_change(&seen[i], &shown[i]));
                    }
                    std::mem::swap(&mut seen[i], &mut shown[i]);
                }
            }
        }
        let change = changes.iter().fold(0.0f64, |a, &c| a.max(c / (probe - 1) as f64));
        let (period, count) = seamless_size(pace(change, fps), fps, lap);
        let step = period / count as f64;
        let fade = ((CROSSFADE_S / step).round() as usize).min(count);
        if (step - tick).abs() > tick * 0.01 {
            kept.clear();
        }
        kept.truncate(count + fade);
        // Its colours on the devices, until its end fades into its start.
        while kept.len() < count + fade {
            time += step;
            draw(&mut canvas, time, step as f32);
            kept.push(ranges.iter().flat_map(|r| canvas[r.clone()].iter().copied()).collect());
        }
        // The colours of `frames` on each device, slot by slot.
        let encode = |frames: &[Vec<Color>], canvas: &mut Vec<Color>| -> Vec<Vec<Vec<Rgb>>> {
            let mut out: Vec<Vec<Vec<Rgb>>> = devices.iter().map(|_| vec![Vec::new(); frames.len()]).collect();
            for (slot, colors) in frames.iter().enumerate() {
                let mut at = 0;
                for r in &ranges {
                    canvas[r.clone()].copy_from_slice(&colors[at..at + r.len()]);
                    at += r.len();
                }
                for (out, &device) in out.iter_mut().zip(devices) {
                    self.encode_device(canvas, slot as u64, device, &mut out[slot], None);
                }
            }
            out
        };
        let unfaded = encode(&kept[..fade], &mut canvas);
        // The shortest part as a loop of its own, the frames after it faded into it.
        let least = ((seamless_least(lap) / step).round() as usize).max(1);
        let shortest: Vec<Vec<Color>> = if least < count {
            let fade = fade.min(least);
            (0..fade)
                .map(|i| {
                    let k = i as f32 / fade as f32;
                    kept[least + i].iter().zip(&kept[i]).map(|(a, c)| a.lerp(*c, k)).collect()
                })
                .collect()
        } else {
            Vec::new()
        };
        let shortest = encode(&shortest, &mut canvas);
        // The frames after the end fade into the first ones, so frame 0 follows the
        // last as the frame after it would have.
        let (head, tail) = kept.split_at_mut(count);
        for (i, (start, after)) in head.iter_mut().zip(tail.iter()).enumerate() {
            let k = i as f32 / fade as f32;
            for (c, a) in start.iter_mut().zip(after) {
                *c = a.lerp(*c, k);
            }
        }
        let frames = encode(head, &mut canvas);
        Ok(frames
            .into_iter()
            .zip(unfaded)
            .zip(shortest)
            .map(|((frames, unfaded), shortest)| DeviceCycle { frames, period, exact: false, offset: 0.0, lap, unfaded, shortest })
            .collect())
    }

    /// What draws over device `device`'s lighting for a while, so a cycle of its
    /// lighting wouldn't show what it shows, in a few words for the user ("a game
    /// reaction is playing"); `None` while nothing does. A reaction that lights
    /// only other devices doesn't count, nor does a game's lighting for a device that
    /// takes no game effects.
    pub fn overlay(&self, device: usize) -> Option<&'static str> {
        let (d, range) = (self.devices.get(device)?, self.ranges.get(device)?);
        if self.fade.is_some() {
            Some("a profile switch is fading in")
        } else if self.reactions.lights(range.clone()) {
            Some("a game reaction is playing")
        } else if self.effects.lights(range.clone()) {
            Some("a game effect is showing")
        } else if let Some(game) = self.chroma.frame().filter(|_| d.reactions) {
            Some(game.source.lights_it())
        } else if self.highlights.iter().any(|(id, _)| *id == d.id) {
            Some("it is being identified")
        } else {
            None
        }
    }

    /// Whether what lights device `device` (an engine index) stands still: no layer
    /// that lights it moves or follows a value, sound or the screen, and nothing
    /// [draws over it](Engine::overlay) now. Changes with [`Engine::revision`] and
    /// the overlay only.
    pub fn stands_still(&self, device: usize) -> bool {
        self.cycle_shape(device, 0.0).is_err_and(|why| why == STILL)
    }

    /// How device `device`'s lighting loops, or why it doesn't.
    fn cycle_shape(&self, device: usize, longest: f64) -> Result<Shape, String> {
        if device >= self.devices.len() {
            return Err("the device isn't lit by the scene".into());
        }
        if let Some(why) = self.overlay(device) {
            return Err(why.into());
        }
        let mut periods = Vec::new();
        let mut warmup: Option<f64> = None;
        // Only what shows: a layer covered by an opaque one above doesn't move the
        // light, unless that one lets some LEDs through (see [`see_through`]).
        let shown = self.shown_on(device);
        let layers = if shown.iter().any(|l| see_through(&l.spec.effect)) {
            self.layers_on(device).into_iter().map(|on| on.layer).collect()
        } else {
            shown
        };
        for layer in layers.into_iter().filter(|l| draws(l)) {
            match layer_shape(layer)? {
                Some(Shape::Exact(p)) => periods.push(p),
                Some(Shape::Seamless { warmup: w, .. }) => warmup = Some(warmup.unwrap_or(0.0).max(w)),
                None => {}
            }
        }
        let lap = (!periods.is_empty()).then(|| common_period(&periods, longest)).flatten();
        if let Some(warmup) = warmup {
            return Ok(Shape::Seamless { warmup, lap });
        }
        if periods.is_empty() {
            return Err(STILL.into());
        }
        Ok(lap.map_or(Shape::Seamless { warmup: 0.0, lap: None }, Shape::Exact))
    }
}

/// An effect that leaves some LEDs to the layers under it however opaque its
/// layer is: a gauge in an order that leaves LEDs out, or screen ambience without
/// a picture.
fn see_through(effect: &EffectSpec) -> bool {
    matches!(effect, EffectSpec::Gauge { direction: crate::effects::GaugeDirection::Custom, .. } | EffectSpec::ScreenAmbience(_))
}

/// The layer is on and not invisible for good.
fn draws(layer: &LayerRuntime) -> bool {
    layer.spec.enabled && !matches!(layer.spec.opacity, Param::Const(v) if v <= 0.0)
}

/// How a layer loops (`None`: it stands still), or why it can't.
fn layer_shape(layer: &LayerRuntime) -> Result<Option<Shape>, String> {
    let spec = &layer.spec;
    match spec.effect {
        EffectSpec::Audio(_) => return Err(SOUND.into()),
        EffectSpec::ScreenAmbience(_) => return Err("the effect follows the screen".into()),
        _ => {}
    }
    let mut names = Vec::new();
    if let Ok(v) = serde_json::to_value(spec) {
        walk(&v, &mut names);
    }
    if names.iter().any(|n| n.starts_with("audio.")) {
        return Err(SOUND.into());
    }
    if let Some(name) = names.first() {
        return Err(format!("the effect follows a live value ({name})"));
    }
    if layer.effect.is_static() {
        return Ok(None);
    }
    if let Some(p) = layer.effect.period() {
        return Ok(Some(Shape::Exact(p)));
    }
    if let Some(warmup) = layer.effect.steady() {
        return Ok(Some(Shape::Seamless { warmup, lap: None }));
    }
    Err("the effect doesn't move at a steady pace".into())
}

/// Whether a layer moves at a pace of its own: it neither stands still nor follows a
/// value, sound or the screen.
pub(super) fn moves_steadily(layer: &LayerRuntime) -> bool {
    matches!(layer_shape(layer), Ok(Some(_)))
}

/// The shortest time, up to `longest`, after which each of `periods` has come
/// round a whole number of times (within [`PHASE_SLACK`]).
fn common_period(periods: &[f64], longest: f64) -> Option<f64> {
    let base = periods.iter().copied().fold(0.0, f64::max);
    if !(base.is_finite() && base > 0.0) {
        return None;
    }
    (1u32..)
        .map(|k| base * f64::from(k))
        .take_while(|p| *p <= longest * (1.0 + 1e-9))
        .find(|p| {
            periods.iter().all(|q| {
                let laps = p / q;
                (laps - laps.round()).abs() <= PHASE_SLACK
            })
        })
}

/// Puts every layer of `rt` (just built from the running scene) where the running
/// layer it copies stands, stack by stack.
fn take_clocks(rt: &mut SceneRuntime, running: &SceneRuntime) {
    fn stack(mine: &mut [LayerRuntime], theirs: &[LayerRuntime]) {
        for (m, t) in mine.iter_mut().zip(theirs) {
            if let (true, Some(clock)) = (m.spec == t.spec, t.effect.clock()) {
                m.effect.set_clock(clock);
            }
        }
    }
    stack(&mut rt.layers, &running.layers);
    for ds in &mut rt.devices {
        if let Some(t) = running.devices.iter().find(|t| t.id == ds.id) {
            stack(&mut ds.layers, &t.layers);
        }
    }
    for gs in &mut rt.groups {
        if let Some(t) = running.groups.iter().find(|t| t.id == gs.id) {
            stack(&mut gs.layers, &t.layers);
        }
    }
}

/// Leaves `rt` (resolved) drawing only what shows on `devices` (engine indices;
/// `wanted`: their LEDs, over the whole canvas): layers that light none of them
/// aren't drawn at all, and the others only there.
fn only_for(rt: &mut SceneRuntime, wanted: &[bool], devices: &[usize]) {
    fn narrow(layer: &mut LayerRuntime, wanted: &[bool]) {
        let shown: Vec<bool> = match &layer.mask {
            Some(mask) => mask.iter().zip(wanted).map(|(m, w)| *m && *w).collect(),
            None => wanted.to_vec(),
        };
        layer.unseen = !shown.contains(&true);
        layer.shown = Some(shown);
    }
    for layer in &mut rt.layers {
        narrow(layer, wanted);
    }
    // A group's LEDs that show its colours: not those of members whose own
    // effects replace them.
    for gs in &mut rt.groups {
        let wanted: Vec<bool> = gs
            .indices
            .iter()
            .zip(&gs.skip)
            .map(|(&i, &skip)| !skip && wanted.get(i).copied().unwrap_or(false))
            .collect();
        for layer in &mut gs.layers {
            narrow(layer, &wanted);
        }
    }
    for ds in &mut rt.devices {
        let seen = ds.device.is_some_and(|d| devices.contains(&d));
        for layer in &mut ds.layers {
            layer.unseen = !seen;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::device::{DeviceKind, OutputMode, ZoneInfo, ZoneLayout};
    use crate::engine::{Calibration, EngineDevice};
    use crate::layout::Placement;
    use crate::color::BlendMode;
    use serde_json::json;
    use crate::output::OutputCurve;
    use crate::param::Binding;
    use crate::reactions::{ReactionRule, ReactionSpec};
    use crate::scene::{DeviceScene, LayerSpec, SceneSpec};
    use crate::signals::Event;

    fn fans(id: &str) -> EngineDevice {
        EngineDevice {
            id: id.into(),
            kind: DeviceKind::Fan,
            zones: (0..3).map(|f| ZoneInfo::new(format!("Fan {f}"), 44, ZoneLayout::Ring)).collect(),
            placement: Placement::default(),
            parts: Vec::new(),
            output: OutputMode::Live { max_fps: 20.0 },
            calibration: Calibration::default(),
            reactions: true,
        }
    }

    fn engine(layers: Vec<EffectSpec>) -> Engine {
        let mut e = Engine::new();
        e.set_devices(vec![fans("a"), fans("b")]);
        let layers = layers.into_iter().enumerate().map(|(i, fx)| LayerSpec::new(format!("l{i}"), fx)).collect();
        e.set_scene(SceneSpec { layers, ..Default::default() }).unwrap();
        e
    }

    /// [`engine`] with the layers above the first at half opacity, so the ones
    /// under them show through.
    fn blended(layers: Vec<EffectSpec>) -> Engine {
        let mut e = engine(layers);
        let mut scene = e.scene().clone();
        for l in scene.layers.iter_mut().skip(1) {
            l.opacity = Param::Const(0.5);
        }
        e.set_scene(scene).unwrap();
        e
    }

    fn wave(speed: f32) -> EffectSpec {
        EffectSpec::rainbow_wave(Param::Const(speed))
    }

    fn cycle_err(e: &Engine) -> String {
        e.device_cycle(0, 20.0, 20.0, &SignalBus::default()).unwrap_err()
    }

    #[test]
    fn a_rainbow_wave_gives_one_exact_lap_that_matches_the_live_frames() {
        let signals = SignalBus::default();
        let mut e = engine(vec![wave(0.25)]);
        // Running for a while: the cycle starts where the wave stands.
        for _ in 0..37 {
            e.render(0.0, 0.05, &signals);
        }
        let cycle = e.device_cycle(1, 20.0, 20.0, &signals).unwrap();
        assert!((cycle.period - 4.0).abs() < 1e-9, "{}", cycle.period);
        assert_eq!(cycle.frames.len(), 80);
        assert!(cycle.frames.iter().all(|f| f.len() == 132));
        assert_ne!(cycle.frames[0], cycle.frames[40], "it moves");
        // The live frames from here on follow the cycle, round and round, from
        // where the lighting stands in it.
        assert!((cycle.offset - 1.85).abs() < 1e-6, "{}", cycle.offset);
        let at = (cycle.offset / 0.05).round() as usize;
        let mut live = Vec::new();
        for k in 0..=200 {
            if k > 0 {
                e.render(0.0, 0.05, &signals);
            }
            e.device_frame(1, &mut live);
            let off = most_off(&live, &cycle.frames[(at + k) % 80]);
            assert!(off <= 1, "frame {k} differs by {off}");
        }
    }

    /// The most a colour channel differs between two frames.
    fn most_off(a: &[Rgb], b: &[Rgb]) -> u8 {
        assert_eq!(a.len(), b.len());
        a.iter().zip(b).map(|(a, b)| a.r.abs_diff(b.r).max(a.g.abs_diff(b.g)).max(a.b.abs_diff(b.b))).max().unwrap_or(0)
    }

    #[test]
    fn unchanged_lighting_gives_the_same_cycle_whenever_it_is_worked_out() {
        let signals = SignalBus::default();
        let breathe = EffectSpec::Breathing { colors: vec![Rgb::new(0, 0, 255)], period: Param::Const(2.0), min: 0.0 };
        let mut e = blended(vec![wave(0.25), breathe]);
        for _ in 0..37 {
            e.render(0.0, 0.05, &signals);
        }
        let first = e.device_cycle(0, 20.0, 20.0, &signals).unwrap();
        // Later, at a rate that doesn't fit the cycle's steps.
        for _ in 0..23 {
            e.render(0.0, 0.037, &signals);
        }
        let again = e.device_cycle(0, 20.0, 20.0, &signals).unwrap();
        assert!(first.exact && again.exact);
        for (k, (a, b)) in first.frames.iter().zip(&again.frames).enumerate() {
            assert!(most_off(a, b) <= 1, "frame {k}");
        }
        // Only where the lighting stands in it moved on, by what it ran.
        let laps = (again.offset - first.offset - 23.0 * f64::from(0.037f32)) / 4.0;
        assert!((laps - laps.round()).abs() < 1e-6, "{} then {}", first.offset, again.offset);
    }

    #[test]
    fn devices_drawn_together_get_what_each_gets_alone() {
        let signals = SignalBus::default();
        let mut sticks = fans("m");
        sticks.kind = DeviceKind::Memory;
        sticks.zones = (0..4).map(|s| ZoneInfo::new(format!("Stick {s}"), 11, ZoneLayout::Linear)).collect();
        sticks.placement = Placement { x: 40.0, y: 30.0, w: 8.0, h: 10.0, rotation: 0.0, mirror: false };
        let mut e = Engine::new();
        e.set_devices(vec![fans("a"), fans("b"), sticks]);
        let breathe = |period: f32| EffectSpec::Breathing { colors: vec![Rgb::new(0, 0, 255)], period: Param::Const(period), min: 0.0 };
        let mut red_on_b = LayerSpec::new("red", EffectSpec::Solid { color: Rgb::new(255, 0, 0) });
        red_on_b.devices = Some(vec!["b".into()]);
        red_on_b.opacity = Param::Const(0.5);
        let mut glow = LayerSpec::new("glow", breathe(2.0));
        glow.opacity = Param::Const(0.6);
        let mut scene = SceneSpec { layers: vec![LayerSpec::new("wave", wave(0.25)), red_on_b, glow], ..Default::default() };
        // The sticks share a wave across them; fan cluster "a" breathes over the rest.
        let mut sticks_wave = LayerSpec::new("sticks", wave(0.5));
        sticks_wave.opacity = Param::Const(0.5);
        let shared = DeviceScene::own(vec![sticks_wave], true);
        scene.groups.insert("memory".into(), shared);
        let mut own = LayerSpec::new("own", breathe(1.0));
        own.opacity = Param::Const(0.5);
        scene.devices.insert("a".into(), DeviceScene::own(vec![own], true));
        e.set_scene(scene).unwrap();
        for _ in 0..29 {
            e.render(0.0, 0.05, &signals);
        }
        let alone: Vec<DeviceCycle> = (0..3).map(|d| e.device_cycle(d, 20.0, 20.0, &signals).unwrap()).collect();
        assert!(alone.iter().all(|c| c.exact && c.frames.len() == 80));
        let together = e.device_cycles(&[(0, 20.0), (1, 20.0), (2, 20.0)], 20.0, &signals);
        let backwards = e.device_cycles(&[(2, 20.0), (1, 20.0), (0, 20.0)], 20.0, &signals);
        for d in 0..3 {
            assert_eq!(together[d].as_ref().unwrap(), &alone[d], "device {d}");
            assert_eq!(backwards[2 - d].as_ref().unwrap(), &alone[d], "device {d}");
        }
        // A cycle at another rate is drawn on its own, and so is lighting that can't loop.
        let mixed = e.device_cycles(&[(0, 20.0), (1, 10.0), (9, 20.0)], 20.0, &signals);
        assert_eq!(mixed[0].as_ref().unwrap(), &alone[0]);
        assert_eq!(mixed[1].as_ref().unwrap().frames.len(), 40);
        assert!(mixed[2].is_err());
        // And each is what the device shows: its own layers, the group's, the red on
        // "b" only.
        assert_ne!(alone[0].frames, alone[1].frames);
        let at = (alone[0].offset / 0.05).round() as usize;
        let mut live = Vec::new();
        for k in 0..=80 {
            if k > 0 {
                e.render(0.0, 0.05, &signals);
            }
            for (d, cycle) in alone.iter().enumerate() {
                e.device_frame(d, &mut live);
                let off = most_off(&live, &cycle.frames[(at + k) % 80]);
                assert!(off <= 1, "device {d}, frame {k} differs by {off}");
            }
        }
    }

    #[test]
    fn layers_come_round_together_or_not_at_all() {
        let breathe = |period: f32| EffectSpec::Breathing { colors: vec![Rgb::new(0, 0, 255)], period: Param::Const(period), min: 0.0 };
        // A 4 s wave under a 3 s breath (opacity blends them): 12 s.
        let e = blended(vec![wave(0.25), breathe(3.0)]);
        let c = e.device_cycle(0, 20.0, 20.0, &SignalBus::default()).unwrap();
        assert!((c.period - 12.0).abs() < 1e-9 && c.frames.len() == 240 && c.exact, "{}", c.period);
        // A solid colour under the wave adds nothing.
        let e = engine(vec![EffectSpec::Solid { color: Rgb::new(9, 9, 9) }, wave(0.5)]);
        assert!((e.device_cycle(0, 10.0, 20.0, &SignalBus::default()).unwrap().period - 2.0).abs() < 1e-9);
        // 4 s and 3.7 s meet only after 148 s: a seamless loop instead.
        let e = blended(vec![wave(0.25), breathe(3.7)]);
        assert!(!e.device_cycle(0, 20.0, 20.0, &SignalBus::default()).unwrap().exact);
    }

    /// Mean difference per colour channel between two frames.
    fn step(a: &[Rgb], b: &[Rgb]) -> f32 {
        let sum: u32 = a.iter().zip(b).map(|(a, b)| u32::from(a.r.abs_diff(b.r)) + u32::from(a.g.abs_diff(b.g)) + u32::from(a.b.abs_diff(b.b))).sum();
        sum as f32 / (a.len() * 3) as f32
    }

    #[test]
    fn fire_becomes_a_seamless_loop_in_its_own_colours_at_its_own_speed() {
        let signals = SignalBus::default();
        let fire: EffectSpec = serde_json::from_value(serde_json::json!({ "type": "fire" })).unwrap();
        let mut e = engine(vec![fire]);
        for _ in 0..20 {
            e.render(0.0, 0.05, &signals);
        }
        let cycle = e.device_cycle(0, 20.0, 20.0, &signals).unwrap();
        assert!(!cycle.exact && cycle.lap.is_none());
        // Quick lighting: every frame of 20 a second, 10 s of them.
        assert!((cycle.period - 10.0).abs() < 1e-9, "{}", cycle.period);
        let n = cycle.frames.len();
        assert_eq!(n, 200);
        assert!(cycle.frames.iter().all(|f| f.len() == 132));
        // Its first second as drawn, and the start of its first 3 s as a loop of
        // their own: what came after them fades into them.
        assert_eq!((cycle.unfaded.len(), cycle.shortest.len()), (20, 20));
        assert_eq!(cycle.shortest[0], cycle.frames[60]);
        assert_ne!(cycle.unfaded[0], cycle.frames[0], "the loop's own start is faded");
        // The live fire, for comparison: its colours and how fast they change.
        let mut live = Vec::new();
        for _ in 0..120 {
            e.render(0.0, 0.05, &signals);
            let mut f = Vec::new();
            e.device_frame(0, &mut f);
            live.push(f);
        }
        let steps: Vec<f32> = (0..n).map(|k| step(&cycle.frames[k], &cycle.frames[(k + 1) % n])).collect();
        let live_step = live.windows(2).map(|w| step(&w[0], &w[1])).sum::<f32>() / (live.len() - 1) as f32;
        let loop_step = steps.iter().sum::<f32>() / n as f32;
        // The join, last frame to first, is a step like any other, not a jump.
        let seam = steps[n - 1];
        let biggest = steps[..n - 1].iter().copied().fold(0.0, f32::max);
        assert!(seam <= biggest, "seam {seam}, steps up to {biggest}");
        assert!(seam > 0.0, "it keeps moving across the join");
        // Without the fade, the first and last frames would be far apart.
        assert!(step(&cycle.frames[n - 1], &live[0]) > seam);
        // The same speed (the fade smooths it a little) ...
        assert!(loop_step > live_step * 0.6 && loop_step < live_step * 1.4, "loop {loop_step}, live {live_step}");
        // ... and the same colours: every channel within what the live fire shows,
        // and as bright on average.
        let max = |frames: &[Vec<Rgb>], ch: fn(&Rgb) -> u8| frames.iter().flatten().map(ch).max().unwrap();
        let mean = |frames: &[Vec<Rgb>]| {
            frames.iter().flatten().map(|c| u32::from(c.r) + u32::from(c.g) + u32::from(c.b)).sum::<u32>() as f32 / frames.iter().flatten().count() as f32
        };
        for ch in [|c: &Rgb| c.r, |c: &Rgb| c.g, |c: &Rgb| c.b] {
            assert!(max(&cycle.frames, ch) <= max(&live, ch));
        }
        // Fire's palette: no LED bluer than it is green, or greener than red.
        assert!(cycle.frames.iter().flatten().all(|c| c.r >= c.g && c.g >= c.b), "fire colours only");
        let (a, b) = (mean(&cycle.frames), mean(&live));
        assert!((a - b).abs() < b * 0.25, "loop {a}, live {b}");
    }

    #[test]
    fn twinkles_loop_once_they_glow_as_they_do_running() {
        let twinkle = EffectSpec::Twinkle { colors: vec![], density: 1.0, fade: 0.5, background: Rgb::new(0, 0, 0) };
        let c = engine(vec![twinkle]).device_cycle(0, 20.0, 20.0, &SignalBus::default()).unwrap();
        assert!(!c.exact && c.frames.len() == 200);
        // Warmed up: sparkles from the first frame on.
        assert!(c.frames[0].iter().any(|c| c.r.max(c.g).max(c.b) > 40));
        // Layers that only meet after too long loop seamlessly too.
        let breathe = EffectSpec::Breathing { colors: vec![Rgb::new(0, 0, 255)], period: Param::Const(3.7), min: 0.0 };
        let c = blended(vec![wave(0.25), breathe]).device_cycle(0, 20.0, 20.0, &SignalBus::default()).unwrap();
        assert!(!c.exact && c.lap.is_none() && c.period >= 10.0 - 1e-9);
    }

    #[test]
    fn a_seamless_loop_gets_the_frames_a_second_its_lighting_needs() {
        let signals = SignalBus::default();
        let fx = |json: serde_json::Value| -> EffectSpec { serde_json::from_value(json).unwrap() };
        // (lighting, its frames a second, at most and at least)
        for (lighting, most, least) in [
            (json!({ "type": "fire" }), 20.0, 20.0),
            (json!({ "type": "rain" }), 20.0, 20.0),
            (json!({ "type": "twinkle" }), 20.0, 20.0),
            (json!({ "type": "plasma" }), 20.0, 20.0),
            // Hardly changing from frame to frame: few frames, 20 s of them.
            (json!({ "type": "watercolour" }), 10.0, 5.0),
        ] {
            let c = engine(vec![fx(lighting.clone())]).device_cycle(0, 20.0, 20.0, &signals).unwrap();
            let fps = c.frames.len() as f64 / c.period;
            assert!(!c.exact && fps <= most + 1e-6 && fps >= least - 1e-6, "{lighting}: {fps}/s");
            let seconds = if most > 10.0 { 10.0 } else { 20.0 };
            assert!((c.period - seconds).abs() < 1e-9, "{lighting}: {} s", c.period);
        }
        // A device that takes fewer frames a second gets no more.
        let c = engine(vec![fx(json!({ "type": "fire" }))]).device_cycle(0, 8.0, 20.0, &signals).unwrap();
        assert!((c.frames.len() as f64 / c.period - 8.0).abs() < 1e-6 && (c.period - 20.0).abs() < 1e-9);
    }

    /// The tens of hue that LED `led` shows in `frames` (grey and dark ones left out).
    fn hues(frames: &[Vec<Rgb>], led: usize) -> std::collections::BTreeSet<i32> {
        frames
            .iter()
            .filter_map(|f| {
                let c = f[led];
                let (r, g, b) = (f32::from(c.r), f32::from(c.g), f32::from(c.b));
                let (max, min) = (r.max(g).max(b), r.min(g).min(b));
                (max >= 30.0 && max - min >= 20.0).then(|| {
                    let d = max - min;
                    let h = if max == r { ((g - b) / d).rem_euclid(6.0) } else if max == g { (b - r) / d + 2.0 } else { (r - g) / d + 4.0 };
                    (h * 60.0) as i32 / 10
                })
            })
            .collect()
    }

    #[test]
    fn slow_lighting_loops_its_whole_lap_up_to_a_minute_at_fewer_frames() {
        let signals = SignalBus::default();
        let spectrum = |speed: f32| EffectSpec::SpectrumCycle { speed: Param::Const(speed), saturation: 1.0 };
        let six = ["#ff0000", "#00ff00", "#0000ff", "#ffff00", "#ff00ff", "#00ffff"].map(|c| Rgb::from_hex(c).unwrap());
        let breathe = EffectSpec::Breathing { colors: six.to_vec(), period: Param::Const(4.0), min: 0.0 };
        // (lighting, its lap, frames in the loop)
        for (layers, lap, frames) in [
            (vec![spectrum(0.04)], 25.0, 250),
            (vec![spectrum(0.02)], 50.0, 400),
            (vec![breathe], 24.0, 240),
            // Normal speeds as ever: every frame of 20 a second.
            (vec![wave(0.25)], 4.0, 80),
            (vec![wave(0.05)], 20.0, 400),
        ] {
            let c = engine(layers).device_cycle(0, 20.0, 60.0, &signals).unwrap();
            assert!(c.exact && (c.period - lap).abs() < 1e-4 && c.frames.len() == frames, "{} s, {}", c.period, c.frames.len());
        }
        // The whole colour wheel goes round, not a piece of it.
        let c = engine(vec![spectrum(0.04)]).device_cycle(0, 20.0, 60.0, &signals).unwrap();
        assert_eq!(hues(&c.frames, 0).len(), 36);
        // Longer than a minute: a seamless loop.
        assert!(!engine(vec![spectrum(0.01)]).device_cycle(0, 20.0, 60.0, &signals).unwrap().exact);
    }

    #[test]
    fn a_wave_under_twinkling_loops_whole_laps_of_the_wave() {
        let signals = SignalBus::default();
        let twinkle = EffectSpec::Twinkle { colors: vec![Rgb::new(255, 255, 255)], density: 0.05, fade: 0.5, background: Rgb::new(0, 0, 0) };
        // Sparkles added on top of a wave.
        let engine = |speed: f32| {
            let mut e = engine(vec![wave(speed), twinkle.clone()]);
            let mut scene = e.scene().clone();
            scene.layers[1].blend = BlendMode::Add;
            e.set_scene(scene).unwrap();
            e
        };
        // The starter wave: a lap of 6.7 s, once, at 20 frames a second (two would
        // be over 200 frames).
        let mut e = engine(0.15);
        e.render(0.0, 0.05, &signals);
        let c = e.device_cycle(0, 20.0, 60.0, &signals).unwrap();
        let lap = 1.0 / 0.15;
        assert!(!c.exact && (c.period - lap).abs() < 1e-4 && c.frames.len() == 133, "{} s, {}", c.period, c.frames.len());
        assert!(c.lap.is_some_and(|l| (l - lap).abs() < 1e-4));
        // Its shortest part: the whole lap, as it is longer than 3 s.
        assert!((seamless_least(c.lap) - lap).abs() < 1e-4 && c.shortest.is_empty());
        // An LED goes through every hue of the wave, as it does live.
        assert!(hues(&c.frames, 7).len() >= 34, "{:?}", hues(&c.frames, 7));
        // A quick wave: as many whole laps as 200 frames hold; its shortest part 3 laps.
        let c = engine(1.0).device_cycle(0, 20.0, 60.0, &signals).unwrap();
        assert!((c.period - 10.0).abs() < 1e-4 && c.frames.len() == 200, "{}", c.period);
        assert!((seamless_least(c.lap) - 3.0).abs() < 1e-4 && c.shortest.len() == 20);
        // A lap longer than that: one lap, with no more frames than 20 s of them.
        let c = engine(0.04).device_cycle(0, 20.0, 60.0, &signals).unwrap();
        assert!((c.period - 25.0).abs() < 1e-4 && c.frames.len() == 400, "{} s, {}", c.period, c.frames.len());
    }

    #[test]
    fn lighting_that_cannot_loop_says_why() {
        assert_eq!(cycle_err(&engine(vec![EffectSpec::Audio(Default::default())])), SOUND);
        // Sound under a fire that would loop: still live.
        let fire: EffectSpec = serde_json::from_value(serde_json::json!({ "type": "fire" })).unwrap();
        assert_eq!(cycle_err(&engine(vec![fire, EffectSpec::Audio(Default::default())])), SOUND);
        assert_eq!(cycle_err(&engine(vec![EffectSpec::Solid { color: Rgb::new(1, 2, 3) }])), STILL);
        let bound = |signal: &str| {
            let b: Binding = serde_json::from_value(serde_json::json!({ "signal": signal, "input": [0, 1], "output": [0, 1] })).unwrap();
            EffectSpec::rainbow_wave(Param::Bound(b))
        };
        assert_eq!(cycle_err(&engine(vec![bound("gpu.temp")])), "the effect follows a live value (gpu.temp)");
        assert_eq!(cycle_err(&engine(vec![bound("audio.bass")])), SOUND);
        let hot: EffectSpec = serde_json::from_value(serde_json::json!({
            "type": "fire", "intensity": { "signal": "cpu.temp", "input": [30, 90], "output": [0.3, 1] }
        }))
        .unwrap();
        assert_eq!(cycle_err(&engine(vec![hot])), "the effect follows a live value (cpu.temp)");
    }

    #[test]
    fn only_what_lights_the_device_counts_and_reactions_hold_it_off() {
        // Sound on the other device only: this one still loops.
        let mut e = engine(vec![wave(0.25)]);
        let mut scene = e.scene().clone();
        let mut sound = LayerSpec::new("sound", EffectSpec::Audio(Default::default()));
        sound.devices = Some(vec!["b".into()]);
        scene.layers.push(sound);
        scene.reactions.push(ReactionRule {
            enabled: true,
            event: "hit".into(),
            effect: ReactionSpec::Flash { color: Rgb::new(255, 0, 0), duration_ms: 500 },
            devices: None,
            scale_by_value: false,
            hold: None,
            under: false,
        });
        e.set_scene(scene).unwrap();
        let signals = SignalBus::default();
        assert!(e.device_cycle(0, 20.0, 20.0, &signals).is_ok());
        assert_eq!(e.device_cycle(1, 20.0, 20.0, &signals).unwrap_err(), SOUND);
        e.push_event(&Event::new("hit"), 0.0);
        assert!(cycle_err(&e).contains("reaction"));
    }

    #[test]
    fn lighting_stands_still_only_with_nothing_moving_bound_or_drawn_over_it() {
        let signals = SignalBus::default();
        let red = EffectSpec::Solid { color: Rgb::new(255, 0, 0) };
        let mut e = engine(vec![red.clone()]);
        assert!(e.stands_still(0) && e.stands_still(1));
        assert!(!e.stands_still(2), "no such device");
        // A wave on one device only: the other still stands still.
        let mut scene = e.scene().clone();
        scene.devices.insert("b".into(), DeviceScene { layers: vec![LayerSpec::new("w", wave(0.25))], ..Default::default() });
        e.set_scene(scene.clone()).unwrap();
        assert!(e.stands_still(0) && !e.stands_still(1));
        // Its opacity follows a value: not still, whatever the value does.
        scene.devices.clear();
        scene.layers[0].opacity = Param::Bound(Binding { signal: "cpu.load".into(), input: [0.0, 100.0], ..Default::default() });
        e.set_scene(scene).unwrap();
        assert!(!e.stands_still(0));
        // A slow wave, and one that comes round after a minute, move as well.
        let mut e = engine(vec![red, wave(0.01)]);
        assert!(!e.stands_still(0));
        // Identifying the device draws over it.
        e.set_scene(SceneSpec::default()).unwrap();
        assert!(e.stands_still(0));
        e.set_highlight("a", Some(crate::engine::Highlight { fill: Rgb::WHITE, ranges: vec![], until: 3.0 }));
        assert!(!e.stands_still(0) && e.stands_still(1));
        e.render(3.5, 0.05, &signals);
        assert!(e.stands_still(0));
    }

    #[test]
    fn black_over_a_rainbow_stands_still_and_is_black() {
        let signals = SignalBus::default();
        let mut e = engine(vec![wave(0.25), EffectSpec::Solid { color: Rgb::new(0, 0, 0) }]);
        let mut still = fans("a");
        still.output = OutputMode::Still { min_interval_ms: 2000 };
        e.set_devices(vec![still, fans("b")]);
        assert!(e.stands_still(0), "the rainbow under the black doesn't show");
        e.render(0.5, 0.05, &signals);
        let mut out = Vec::new();
        e.device_frame(0, &mut out);
        assert!(!out.is_empty() && out.iter().all(|c| *c == Rgb::new(0, 0, 0)), "{:?}", out.first());
    }

    #[test]
    fn a_device_for_still_lighting_gets_no_dithered_frames() {
        let signals = SignalBus::default();
        let mut e = engine(vec![EffectSpec::Solid { color: Rgb::new(40, 20, 10) }]);
        let mut still = fans("a");
        still.output = OutputMode::Still { min_interval_ms: 2000 };
        e.set_devices(vec![still, fans("b")]);
        e.set_master_brightness(0.13);
        for id in ["a", "b"] {
            e.set_output_curve(id, OutputCurve { dither: true, ..Default::default() });
        }
        let mut frames = |device: usize| {
            let mut all = std::collections::HashSet::new();
            for k in 0..16 {
                e.render(f64::from(k) / 60.0, 1.0 / 60.0, &signals);
                let mut out = Vec::new();
                e.device_frame(device, &mut out);
                all.insert(out.iter().map(|c| c.to_hex()).collect::<String>());
            }
            all.len()
        };
        assert_eq!(frames(0), 1);
        assert!(frames(1) > 1, "the other one is dithered");
    }

    #[test]
    fn only_what_draws_over_the_device_itself_holds_its_loop_off() {
        let signals = SignalBus::default();
        let mut e = engine(vec![wave(0.25)]);
        let mut scene = e.scene().clone();
        let flash = |event: &str, devices: Option<Vec<String>>| ReactionRule {
            enabled: true,
            event: event.into(),
            effect: ReactionSpec::Flash { color: Rgb::new(255, 0, 0), duration_ms: 500 },
            devices,
            scale_by_value: false,
            hold: None,
            under: false,
        };
        scene.reactions = vec![flash("hit", Some(vec!["b".into()])), flash("boom", None)];
        e.set_scene(scene).unwrap();
        assert_eq!((e.overlay(0), e.overlay(1)), (None, None));
        // A reaction on the other device only.
        e.push_event(&Event::new("hit"), 0.0);
        e.render(0.1, 0.05, &signals);
        assert_eq!(e.overlay(0), None);
        assert!(e.device_cycle(0, 20.0, 20.0, &signals).is_ok());
        assert_eq!(e.overlay(1), Some("a game reaction is playing"));
        assert!(e.device_cycle(1, 20.0, 20.0, &signals).is_err());
        // Once over, the device loops again.
        e.render(1.0, 0.05, &signals);
        assert_eq!(e.overlay(1), None);
        // A reaction on every device leaves out one that takes none.
        let mut devices = vec![fans("a"), fans("b")];
        devices[0].reactions = false;
        e.set_devices(devices);
        e.push_event(&Event::new("boom"), 2.0);
        e.render(2.1, 0.05, &signals);
        assert_eq!((e.overlay(0), e.overlay(1)), (None, Some("a game reaction is playing")));
        // Identifying a device holds its loop off until it ends.
        e.set_highlight("a", Some(crate::engine::Highlight { fill: Rgb::WHITE, ranges: vec![], until: 3.0 }));
        assert_eq!(e.overlay(0), Some("it is being identified"));
        e.render(3.5, 0.05, &signals);
        assert_eq!(e.overlay(0), None);
    }
}

