//! Reactions: short animations triggered by events (a kill, a hit, a sensor alarm),
//! drawn on top of the scene's layers. A reaction can also hold for as long as a
//! state lasts ([`ReactionRule::hold`]): War Thunder's overspeed warning stays
//! red until the aircraft is slow enough again. A steady colour
//! ([`ReactionSpec::Solid`]) is made for that: it fades in, stays on without
//! flashing and fades out. Any [`Animation`] can be a reaction too
//! ([`ReactionSpec::Animation`]); held, it repeats its rounds while the state lasts.

use crate::animation::{Animation, Lights, Load, Motion, Placed, Room, Track, canvas_cell};
use crate::color::{BlendMode, Color, Rgb, blend};
use crate::effects::{Band, neighbour_gap};
use crate::layout::LedPoint;
use crate::signals::{Event, SignalBus, event_matches};
use serde::{Deserialize, Serialize};

fn d_true() -> bool {
    true
}
fn is_false(v: &bool) -> bool {
    !*v
}
fn d_flash_ms() -> u32 {
    450
}
fn d_ripple_ms() -> u32 {
    900
}
fn d_ripple_width() -> f32 {
    0.12
}
fn d_pulse_count() -> u32 {
    3
}
fn d_pulse_period() -> u32 {
    300
}
fn d_strobe_ms() -> u32 {
    600
}
fn d_hz() -> f32 {
    3.0
}
fn d_sweep_ms() -> u32 {
    700
}
fn d_sweep_width() -> f32 {
    0.2
}
fn d_solid_ms() -> u32 {
    1000
}
fn d_fade_ms() -> u32 {
    150
}

/// "When this event happens, play this animation".
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ReactionRule {
    #[serde(default = "d_true")]
    pub enabled: bool,
    /// Event name or pattern: `"wt.kill"`, `"wt.*"` or `"*"`.
    pub event: String,
    pub effect: ReactionSpec,
    /// Only these device ids (`None` = all devices).
    #[serde(default)]
    pub devices: Option<Vec<String>>,
    /// Scale the animation's opacity by the event's value (clamped to 0..=1).
    #[serde(default)]
    pub scale_by_value: bool,
    /// Hold for as long as a state lasts: while this signal is on (above 0.5),
    /// such as `wt.overspeed`, or, for the event of a signal event (a
    /// [`crate::signals::ThresholdRule`]), while its reading is past its value
    /// (see [`SignalBus::holds`]). The event starts the animation as usual; it
    /// then repeats (a flash or a steady colour stays lit) until the state ends
    /// (the signal goes off, stale or away), and ends with the round it is in (a
    /// flash or a steady colour fades out). It plays at least once, as a test
    /// event shows, plays once at a time, and draws over the reactions that
    /// don't hold. `None`: the animation plays once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hold: Option<String>,
    /// Drawn beneath what a game lights itself (Razer Chroma, a maker's SDK) instead of
    /// over it: it shows where the game leaves the lights dark.
    #[serde(default, skip_serializing_if = "is_false")]
    pub under: bool,
}

/// The animation a reaction plays.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ReactionSpec {
    /// Everything flashes the colour, then fades out.
    Flash {
        color: Rgb,
        #[serde(default = "d_flash_ms")]
        duration_ms: u32,
    },
    /// A ring expanding from `origin` (canvas 0..=1, default the centre).
    Ripple {
        color: Rgb,
        #[serde(default = "d_ripple_ms")]
        duration_ms: u32,
        #[serde(default = "d_ripple_width")]
        width: f32,
        #[serde(default)]
        origin: Option<[f32; 2]>,
    },
    /// `count` smooth pulses.
    Pulse {
        color: Rgb,
        #[serde(default = "d_pulse_count")]
        count: u32,
        #[serde(default = "d_pulse_period")]
        period_ms: u32,
    },
    /// Hard on/off flashing at `hz`.
    Strobe {
        color: Rgb,
        #[serde(default = "d_strobe_ms")]
        duration_ms: u32,
        #[serde(default = "d_hz")]
        hz: f32,
    },
    /// One band crossing the canvas at `angle` degrees.
    Sweep {
        color: Rgb,
        #[serde(default = "d_sweep_ms")]
        duration_ms: u32,
        #[serde(default)]
        angle: f32,
        #[serde(default = "d_sweep_width")]
        width: f32,
    },
    /// A steady colour: fades in over `fade_ms`, stays on without flashing and
    /// fades out over `fade_ms`, `duration_ms` after it started (fades
    /// included). Held for a state ([`ReactionRule::hold`]) it stays on as long
    /// as the state lasts and fades out when it ends.
    Solid {
        color: Rgb,
        #[serde(default = "d_solid_ms")]
        duration_ms: u32,
        #[serde(default = "d_fade_ms")]
        fade_ms: u32,
    },
    /// An animation of up to eight tracks (see [`crate::animation`]). Held for a
    /// state it repeats its rounds, with its pause, while the state lasts, and fades
    /// out over [`ANIMATION_FADE_S`] when it ends.
    Animation(Animation),
}

/// How long a held animation takes to fade out once its state has ended.
pub const ANIMATION_FADE_S: f32 = 0.35;

impl ReactionSpec {
    /// `"flash"`, `"ripple"`, ... as in the JSON.
    pub fn kind(&self) -> &'static str {
        match self {
            ReactionSpec::Flash { .. } => "flash",
            ReactionSpec::Ripple { .. } => "ripple",
            ReactionSpec::Pulse { .. } => "pulse",
            ReactionSpec::Strobe { .. } => "strobe",
            ReactionSpec::Sweep { .. } => "sweep",
            ReactionSpec::Solid { .. } => "solid",
            ReactionSpec::Animation(_) => "animation",
        }
    }

    /// Its colour; an animation's is the first of its first track.
    pub fn color(&self) -> Rgb {
        match self {
            ReactionSpec::Flash { color, .. }
            | ReactionSpec::Ripple { color, .. }
            | ReactionSpec::Pulse { color, .. }
            | ReactionSpec::Strobe { color, .. }
            | ReactionSpec::Sweep { color, .. }
            | ReactionSpec::Solid { color, .. } => *color,
            ReactionSpec::Animation(a) => a.tracks.first().map_or(Rgb::WHITE, |t| t.palette().colors().get(0)),
        }
    }

    /// Its colour to change; for an animation the first of its first track, which
    /// then gets the motion's own colours written out if it had none.
    pub fn color_mut(&mut self) -> &mut Rgb {
        match self {
            ReactionSpec::Flash { color, .. }
            | ReactionSpec::Ripple { color, .. }
            | ReactionSpec::Pulse { color, .. }
            | ReactionSpec::Strobe { color, .. }
            | ReactionSpec::Sweep { color, .. }
            | ReactionSpec::Solid { color, .. } => color,
            ReactionSpec::Animation(a) => {
                if a.tracks.is_empty() {
                    a.tracks.push(Track::new(Motion::Still));
                }
                let track = &mut a.tracks[0];
                if track.colors.is_empty() {
                    track.colors = track.motion.info().colors.to_vec();
                }
                &mut track.colors[0]
            }
        }
    }

    /// Total length in seconds.
    pub fn duration_s(&self) -> f32 {
        let ms = match self {
            ReactionSpec::Pulse {
                count, period_ms, ..
            } => count.max(&1) * period_ms,
            ReactionSpec::Flash { duration_ms, .. }
            | ReactionSpec::Ripple { duration_ms, .. }
            | ReactionSpec::Strobe { duration_ms, .. }
            | ReactionSpec::Sweep { duration_ms, .. }
            | ReactionSpec::Solid { duration_ms, .. } => *duration_ms,
            ReactionSpec::Animation(a) => return a.round_ms() as f32 / 1000.0,
        };
        (ms as f32 / 1000.0).max(0.01)
    }

    /// A steady colour's fade in (and out) when it plays once, in seconds: at
    /// most half of its length.
    fn fade_once_s(&self) -> f32 {
        match *self {
            ReactionSpec::Solid { fade_ms, .. } => (fade_ms as f32 / 1000.0).min(self.duration_s() / 2.0),
            _ => 0.0,
        }
    }

    /// A steady colour's fade while it holds, in seconds.
    fn fade_held_s(&self) -> f32 {
        match *self {
            ReactionSpec::Solid { fade_ms, .. } => fade_ms as f32 / 1000.0,
            _ => 0.0,
        }
    }

    /// One round of the animation while it holds, in seconds: a pulse's period,
    /// a strobe's flash, a ring's or band's pass. (A flash doesn't repeat: it
    /// stays lit.)
    fn round_s(&self) -> f32 {
        match *self {
            ReactionSpec::Pulse { period_ms, .. } => (period_ms as f32 / 1000.0).max(0.01),
            ReactionSpec::Strobe { hz, .. } => 1.0 / hz.max(0.1),
            _ => self.duration_s(),
        }
    }

    /// When an animation that holds ends, as seconds after its start: with the
    /// round it was `released` in (seconds after its start; `None` while it
    /// holds), and never before it played once. A flash fades out from its
    /// release (or from its peak, if released before).
    fn held_end(&self, released: Option<f32>) -> Option<f32> {
        let released = released?;
        let once = self.duration_s();
        Some(match self {
            // Released in its first round, it plays that round as if not held.
            ReactionSpec::Animation(_) if released < once => once,
            ReactionSpec::Animation(_) => released + ANIMATION_FADE_S,
            ReactionSpec::Flash { .. } => released.max(FLASH_ATTACK * once) + (1.0 - FLASH_ATTACK) * once,
            // Fully on before it fades out; a test event (no state) stays its length.
            ReactionSpec::Solid { .. } => {
                let fade = self.fade_held_s();
                (released.max(fade) + fade).max(once)
            }
            _ => {
                let round = self.round_s();
                ((released / round).ceil() * round).max(once)
            }
        })
    }

    /// Opacity for `led` at `elapsed` seconds into an animation that holds,
    /// released at `released` (see [`ReactionSpec::held_end`]): a flash eases in
    /// and stays lit until it fades out, the others repeat.
    fn held_alpha(&self, elapsed: f32, released: Option<f32>, led: &LedPoint, band: Option<Band>) -> f32 {
        match *self {
            ReactionSpec::Flash { .. } => {
                let once = self.duration_s();
                let peak = FLASH_ATTACK * once;
                if elapsed < peak {
                    return self.alpha(elapsed, led, band);
                }
                match released.map(|r| r.max(peak)) {
                    Some(from) if elapsed >= from => {
                        let f = (1.0 - (elapsed - from) / ((1.0 - FLASH_ATTACK) * once)).max(0.0);
                        f * f
                    }
                    _ => 1.0,
                }
            }
            ReactionSpec::Solid { .. } => steady(elapsed, self.held_end(released), self.fade_held_s()),
            // Their own clock repeats them already.
            ReactionSpec::Pulse { .. } | ReactionSpec::Strobe { .. } => self.alpha(elapsed, led, band),
            ReactionSpec::Ripple { .. } | ReactionSpec::Sweep { .. } => {
                self.alpha(elapsed % self.duration_s(), led, band)
            }
            ReactionSpec::Animation(_) => 0.0,
        }
    }

    /// Opacity for `led` at `elapsed` seconds into the animation. `band`: a ring or
    /// band fitted to the LEDs it crosses (see [`ReactionSpec::band`]), else as set.
    fn alpha(&self, elapsed: f32, led: &LedPoint, band: Option<Band>) -> f32 {
        let t = (elapsed / self.duration_s()).clamp(0.0, 1.0);
        match *self {
            ReactionSpec::Flash { .. } => {
                // Eases in over the first 15 % and fades out, so it glows up rather
                // than switching on at once.
                if t < FLASH_ATTACK {
                    let a = t / FLASH_ATTACK;
                    a * a * (3.0 - 2.0 * a)
                } else {
                    let f = 1.0 - (t - FLASH_ATTACK) / (1.0 - FLASH_ATTACK);
                    f * f
                }
            }
            ReactionSpec::Ripple { width, .. } => {
                let Band { width, peak } = band.unwrap_or(Band { width: width.max(0.01), peak: 1.0 });
                let radius = t * 1.2;
                (1.0 - (self.reach(led) - radius).abs() / width).max(0.0) * (1.0 - t) * peak
            }
            ReactionSpec::Pulse { period_ms, .. } => {
                let period = (period_ms as f32 / 1000.0).max(0.01);
                let phase = (elapsed / period).fract();
                0.5 - 0.5 * (std::f32::consts::TAU * phase).cos()
            }
            ReactionSpec::Strobe { hz, .. } => {
                if (elapsed * hz.max(0.1)).fract() < 0.5 {
                    1.0
                } else {
                    0.0
                }
            }
            ReactionSpec::Sweep { width, .. } => {
                let Band { width: w, peak } = band.unwrap_or(Band { width: width.max(0.01), peak: 1.0 });
                let center = -w + t * (1.0 + 2.0 * w);
                (1.0 - (self.reach(led) - center).abs() / w).max(0.0) * peak
            }
            ReactionSpec::Solid { .. } => steady(elapsed, Some(self.duration_s()), self.fade_once_s()),
            // Drawn light by light through its placed map (see `ReactionRuntime::draw`).
            ReactionSpec::Animation(_) => 0.0,
        }
    }
}

impl ReactionSpec {
    /// How far along its way a ripple's ring or a sweep's band is at `led` when
    /// it reaches it: the distance from the ripple's origin, the place across the
    /// canvas (0..=1) for a sweep.
    fn reach(&self, led: &LedPoint) -> f32 {
        match *self {
            ReactionSpec::Ripple { origin, .. } => {
                let [ox, oy] = origin.unwrap_or([0.5, 0.5]);
                ((led.x - ox).powi(2) + (led.y - oy).powi(2)).sqrt()
            }
            ReactionSpec::Sweep { angle, .. } => {
                let (s, c) = angle.to_radians().sin_cos();
                let proj = led.x * c + led.y * s;
                let corners = [0.0, c, s, c + s];
                let lo = corners.iter().copied().fold(f32::INFINITY, f32::min);
                let hi = corners.iter().copied().fold(f32::NEG_INFINITY, f32::max);
                (proj - lo) / (hi - lo).max(1e-6)
            }
            _ => 0.0,
        }
    }

    /// For an animation: the moment of it to draw at `elapsed` seconds into a
    /// reaction released at `released` (`None` while it holds or for one that doesn't
    /// hold), as ms into the animation, whether it repeats, and how far it has faded
    /// out. `None` for the other kinds.
    fn moment(&self, elapsed: f32, hold: bool, released: Option<f32>) -> Option<(f64, bool, f32)> {
        let ReactionSpec::Animation(_) = self else { return None };
        let ms = f64::from(elapsed) * 1000.0;
        let once = self.duration_s();
        Some(match released {
            _ if !hold => (ms, false, 1.0),
            Some(r) if r < once => (ms, false, 1.0),
            Some(r) => (ms, true, (1.0 - (elapsed - r) / ANIMATION_FADE_S).clamp(0.0, 1.0)),
            None => (ms, true, 1.0),
        })
    }

    /// A ripple's ring or a sweep's band fitted to the LEDs `lit` (see
    /// [`Band`]); `None` for the others.
    fn band(&self, leds: &[LedPoint], lit: impl Fn(usize) -> bool) -> Option<Band> {
        let width = match *self {
            ReactionSpec::Ripple { width, .. } | ReactionSpec::Sweep { width, .. } => width.max(0.01),
            _ => return None,
        };
        Some(Band::fit(width, neighbour_gap(leds, lit, |led| self.reach(led))))
    }
}

/// The part of a flash spent easing in.
const FLASH_ATTACK: f32 = 0.15;

/// A steady colour's opacity at `elapsed` seconds: easing in over `fade`, fully
/// on, and easing out over the `fade` before `end` (`None`: it doesn't end yet).
fn steady(elapsed: f32, end: Option<f32>, fade: f32) -> f32 {
    let ease = |x: f32| {
        let x = x.clamp(0.0, 1.0);
        x * x * (3.0 - 2.0 * x)
    };
    if fade <= 0.0 {
        return if end.is_none_or(|e| elapsed < e) { 1.0 } else { 0.0 };
    }
    let fade_in = ease(elapsed / fade);
    let fade_out = end.map_or(1.0, |e| ease((e - elapsed) / fade));
    fade_in.min(fade_out)
}

/// "flash #ffd700, 0.6 s on all devices": a started reaction for a log. `lit` is how
/// many LEDs its device mask leaves (`None`: every LED).
fn describe(rule: &ReactionRule, strength: f32, lit: Option<usize>) -> String {
    let c = rule.effect.color();
    let mut s = format!(
        "{} #{:02x}{:02x}{:02x}, {:.1} s",
        rule.effect.kind(),
        c.r,
        c.g,
        c.b,
        rule.effect.duration_s()
    );
    match (&rule.devices, lit) {
        (_, Some(0)) => s.push_str(", but on no LED (its devices are off, or have game effects turned off)"),
        (Some(d), _) => s.push_str(&format!(" on {} device{}", d.len(), if d.len() == 1 { "" } else { "s" })),
        (None, _) => s.push_str(" on all devices"),
    }
    if strength < 1.0 {
        s.push_str(&format!(" at {:.0} % (scaled by the event's value)", strength * 100.0));
    }
    if let Some(signal) = &rule.hold {
        s.push_str(&format!(", held while {signal} is on"));
    }
    s
}

/// At most this many reactions run at once; the oldest are dropped first.
pub const MAX_ACTIVE: usize = 32;

/// Whether reactions started by rule `old` play on under rule `new`: same trigger,
/// same animation and the same state to hold for, and `new` is on. Where it plays
/// (`devices`) may change.
fn plays_on(old: &ReactionRule, new: &ReactionRule) -> bool {
    new.enabled && new.event == old.event && new.effect == old.effect && new.hold == old.hold && new.under == old.under
}

/// A flash, pulse or strobe whose rule fires again sooner than this after it
/// last did (seconds) doesn't start anew: the one running goes back up to full
/// and stays there until this long after the last event, then fades once. So
/// a burst of hits is one glow, never more than three flashes a second.
const BURST_GAP: f64 = 1.0 / 3.0;
/// How long the light takes to go back up to full in a burst (seconds).
const BURST_RISE: f32 = 0.06;

/// Where animations that light everything at once are looked at.
const CENTRE: LedPoint = LedPoint {
    x: 0.5,
    y: 0.5,
    device: 0,
    zone: 0,
    index: 0,
    zone_len: 1,
};

/// A running animation kept at full by a burst of events (see [`BURST_GAP`]).
#[derive(Clone, Copy)]
struct Lift {
    /// When it began to go back up, and from what opacity.
    from: f64,
    alpha: f32,
    /// Full until then; then it fades once.
    until: f64,
}

impl ReactionSpec {
    /// Whether a burst of events keeps this animation lit rather than starting it
    /// anew each time: those that light everything at once.
    fn lifts(&self) -> bool {
        matches!(self, ReactionSpec::Flash { .. } | ReactionSpec::Pulse { .. } | ReactionSpec::Strobe { .. })
    }

    /// How long it fades out at the end of a burst (seconds).
    fn burst_fade_s(&self) -> f32 {
        match *self {
            ReactionSpec::Pulse { .. } | ReactionSpec::Strobe { .. } => self.round_s() / 2.0,
            _ => (1.0 - FLASH_ATTACK) * self.duration_s(),
        }
    }
}

struct Active {
    rule: usize,
    start: f64,
    strength: f32,
    /// For a rule that holds: when its signal was first seen off (`None` while
    /// it holds).
    released: Option<f64>,
    /// When its rule last fired it (its start, or a later event of a burst).
    last: f64,
    lift: Option<Lift>,
    /// Started for a state that was on already (see [`STATE_LOOK`]): it fades in.
    fades_in: bool,
}

impl Active {
    /// Whether it still plays at `now`.
    fn plays(&self, rule: &ReactionRule, now: f64) -> bool {
        let elapsed = (now - self.start) as f32;
        if let Some(lift) = self.lift {
            return now < lift.until + f64::from(rule.effect.burst_fade_s());
        }
        if rule.hold.is_none() {
            return elapsed < rule.effect.duration_s();
        }
        let released = self.released.map(|r| (r - self.start).max(0.0) as f32);
        rule.effect.held_end(released).is_none_or(|end| elapsed < end)
    }

    /// Its opacity for `led` at `now`, its ring or band fitted to the LEDs as `band`.
    fn alpha(&self, rule: &ReactionRule, now: f64, led: &LedPoint, band: Option<Band>) -> f32 {
        let elapsed = (now - self.start).max(0.0) as f32;
        let alpha = if let Some(lift) = self.lift {
            if now < lift.until {
                let x = (((now - lift.from) as f32) / BURST_RISE).clamp(0.0, 1.0);
                lift.alpha + (1.0 - lift.alpha) * x * x * (3.0 - 2.0 * x)
            } else {
                let f = (1.0 - ((now - lift.until) as f32) / rule.effect.burst_fade_s().max(0.01)).max(0.0);
                f * f
            }
        } else if rule.hold.is_some() {
            let released = self.released.map(|r| (r - self.start).max(0.0) as f32);
            rule.effect.held_alpha(elapsed, released, led, band)
        } else {
            rule.effect.alpha(elapsed, led, band)
        };
        let fade = if self.fades_in { ease(elapsed / STATE_FADE) } else { 1.0 };
        alpha * self.strength * fade
    }

    /// For an animation: the moment of it to draw at `now` (see
    /// [`ReactionSpec::moment`]), with its strength in the fade.
    fn moment(&self, rule: &ReactionRule, now: f64) -> Option<(f64, bool, f32)> {
        let elapsed = (now - self.start).max(0.0) as f32;
        let released = self.released.map(|r| (r - self.start).max(0.0) as f32);
        let (ms, held, fade) = rule.effect.moment(elapsed, rule.hold.is_some(), released)?;
        Some((ms, held, fade * self.strength))
    }

    /// Whether what it draws stands still at `now`, for as long as it holds: a held
    /// animation that has settled (see [`Animation::still_from`]).
    fn stands_still(&self, rule: &ReactionRule, now: f64) -> bool {
        let ReactionSpec::Animation(a) = &rule.effect else { return false };
        rule.hold.is_some() && self.released.is_none() && a.still_from().is_some_and(|from| (now - self.start) * 1000.0 >= from)
    }
}

/// For this long after the rules change (a profile switch, an edit, a start of
/// the service), a rule that holds for a state starts by itself if that state is
/// on, with no event: "Low health" shows also when the health was low already
/// (seconds). Its signal may come a moment later than the rules.
const STATE_LOOK: f64 = 5.0;
/// Such a reaction fades in over this long, never flashing (seconds).
const STATE_FADE: f32 = 0.5;

/// Smoothstep of `x` clamped to 0..1.
fn ease(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// Holds the rules and the animations currently playing.
#[derive(Default)]
pub struct ReactionRuntime {
    rules: Vec<ReactionRule>,
    colors: Vec<Color>,
    masks: Vec<Option<Vec<bool>>>,
    /// For each rule that plays an animation: where its tracks draw, laid over the
    /// LEDs when they or the rules change (see [`ReactionRuntime::resolve_masks`]).
    placed: Vec<Option<Placed>>,
    /// Per rule: its ripple's ring or sweep's band fitted to the LEDs it lights,
    /// worked out with the masks.
    bands: Vec<Option<Band>>,
    active: Vec<Active>,
    /// When the reactions were last brought up to date (see [`ReactionRuntime::update`]).
    now: f64,
    /// Rules that hold for a state start by themselves while their state is on
    /// until then (see [`STATE_LOOK`]); `Some(None)` until the next render.
    look_for_states: Option<Option<f64>>,
}

impl ReactionRuntime {
    pub fn new() -> Self {
        Self::default()
    }

    /// Replaces the rules. Saving the scene (any layer or rule) mustn't cut what is
    /// playing: a reaction whose rule is still there, enabled, with the same trigger
    /// and animation, plays on; those of rules removed, turned off or changed stop.
    pub fn set_rules(&mut self, rules: Vec<ReactionRule>) {
        // Where each old rule went: the first new rule like it not taken yet, so
        // moved and duplicated rules keep theirs.
        let mut taken = vec![false; rules.len()];
        let moved: Vec<Option<usize>> = self
            .rules
            .iter()
            .map(|old| {
                let j = (0..rules.len()).find(|&j| !taken[j] && plays_on(old, &rules[j]))?;
                taken[j] = true;
                Some(j)
            })
            .collect();
        self.active.retain_mut(|a| match moved.get(a.rule).copied().flatten() {
            Some(j) => {
                a.rule = j;
                true
            }
            None => false,
        });
        self.colors = rules
            .iter()
            .map(|r| Color::from_rgb8(r.effect.color()))
            .collect();
        self.masks = vec![None; rules.len()];
        self.placed = vec![None; rules.len()];
        self.bands = vec![None; rules.len()];
        self.look_for_states = rules.iter().any(|r| r.hold.is_some()).then_some(None);
        self.rules = rules;
    }

    /// Starts every rule that holds for a state that is on and doesn't play yet,
    /// fading in, while the rules are new (see [`STATE_LOOK`]).
    fn start_states(&mut self, now: f64, signals: &SignalBus) {
        let Some(until) = self.look_for_states else { return };
        let until = until.unwrap_or(now + STATE_LOOK);
        self.look_for_states = (now < until).then_some(Some(until));
        if now >= until {
            return;
        }
        for (i, rule) in self.rules.iter().enumerate() {
            let Some(signal) = rule.hold.as_deref().filter(|_| rule.enabled) else { continue };
            if self.active.iter().any(|a| a.rule == i && a.released.is_none()) || !signals.holds(signal) {
                continue;
            }
            self.active.push(Active {
                rule: i,
                start: now,
                strength: 1.0,
                released: None,
                last: now,
                lift: None,
                fades_in: true,
            });
        }
    }

    pub fn rules(&self) -> &[ReactionRule] {
        &self.rules
    }

    /// Recomputes device masks, and where animations draw; call after the device list
    /// or the rules change. `quiet` marks LEDs that no reaction draws on (devices with
    /// reactions off). `lights` are the LEDs as animations see them, in the same order;
    /// they are only needed when a rule plays an animation (see
    /// [`ReactionRuntime::wants_lights`]): without, those rules draw nothing.
    pub fn resolve_masks(&mut self, leds: &[LedPoint], device_ids: &[String], quiet: Option<&[bool]>, lights: Option<&Lights>) {
        self.masks = self
            .rules
            .iter()
            .map(|r| {
                let filter = crate::engine::device_mask(r.devices.as_deref(), leds, device_ids);
                crate::engine::linked_mask(filter, quiet)
            })
            .collect();
        self.bands = self
            .rules
            .iter()
            .zip(&self.masks)
            .map(|(r, mask)| {
                r.effect.band(leds, |i| mask.as_ref().is_none_or(|m| m.get(i).copied().unwrap_or(false)))
            })
            .collect();
        self.placed = self
            .rules
            .iter()
            .zip(&self.masks)
            .map(|(r, mask)| match (&r.effect, lights) {
                (ReactionSpec::Animation(a), Some(lights)) => {
                    let keep = |i: u32| mask.as_ref().is_none_or(|m| m.get(i as usize).copied().unwrap_or(false));
                    Some(Placed::new(a, lights, keep))
                }
                _ => None,
            })
            .collect();
    }

    /// Whether a rule plays an animation, so [`ReactionRuntime::resolve_masks`] needs
    /// the LEDs as animations see them.
    pub fn wants_lights(&self) -> bool {
        self.rules.iter().any(|r| matches!(r.effect, ReactionSpec::Animation(_)))
    }

    /// Starts every enabled rule matching `ev`; returns how many started.
    pub fn trigger(&mut self, ev: &Event, now: f64) -> usize {
        self.trigger_described(ev, now).len()
    }

    /// Like [`ReactionRuntime::trigger`], describing each reaction it started for a
    /// log: "flash #ffd700, 0.6 s on all devices".
    pub fn trigger_described(&mut self, ev: &Event, now: f64) -> Vec<String> {
        let mut started = Vec::new();
        for (i, rule) in self.rules.iter().enumerate() {
            if !rule.enabled || !event_matches(&rule.event, &ev.name) {
                continue;
            }
            // A state's reaction plays once at a time: the one holding goes on.
            if rule.hold.is_some() && self.active.iter().any(|a| a.rule == i && a.released.is_none()) {
                continue;
            }
            let strength = if rule.scale_by_value {
                ev.value.unwrap_or(1.0).clamp(0.0, 1.0)
            } else {
                1.0
            };
            // Soon after the last one: the one running stays lit instead.
            let burst = rule.hold.is_none() && rule.effect.lifts();
            if let Some(a) = self
                .active
                .iter_mut()
                .rev()
                .find(|a| burst && a.rule == i && now >= a.last && now - a.last < BURST_GAP)
            {
                let lift = match a.lift {
                    Some(lift) if now < lift.until => lift,
                    _ => Lift {
                        from: now,
                        alpha: a.alpha(rule, now, &CENTRE, None) / a.strength.max(1e-6),
                        until: now,
                    },
                };
                a.lift = Some(Lift {
                    until: now + BURST_GAP,
                    ..lift
                });
                a.last = now;
                a.strength = a.strength.max(strength);
                let lit = self.masks.get(i).and_then(|m| m.as_ref()).map(|m| m.iter().filter(|b| **b).count());
                started.push(describe(rule, a.strength, lit));
                continue;
            }
            self.active.push(Active {
                rule: i,
                start: now,
                strength,
                released: None,
                last: now,
                lift: None,
                fades_in: false,
            });
            let lit = match self.placed.get(i).and_then(Option::as_ref) {
                Some(placed) => Some(placed.lights().len()),
                None if matches!(rule.effect, ReactionSpec::Animation(_)) => Some(0),
                None => self.masks.get(i).and_then(|m| m.as_ref()).map(|m| m.iter().filter(|b| **b).count()),
            };
            started.push(describe(rule, strength, lit));
        }
        // The oldest go first, those holding for a state last.
        while self.active.len() > MAX_ACTIVE {
            let rules = &self.rules;
            let i = self.active.iter().position(|a| rules[a.rule].hold.is_none()).unwrap_or(0);
            self.active.remove(i);
        }
        started
    }

    /// The running animations in drawing order: those that hold for a state over
    /// the others. With `under`, only those drawn beneath what a game lights itself;
    /// without, only the others.
    fn in_order(&self, under: bool) -> impl Iterator<Item = &Active> {
        let rules = &self.rules;
        let holds = |a: &&Active| rules[a.rule].hold.is_some();
        let mine = move |a: &&Active| rules[a.rule].under == under;
        let all = self.active.iter().filter(mine);
        all.clone().filter(move |a| !holds(a)).chain(all.filter(holds))
    }

    /// Composites all running animations over `canvas` and drops finished ones.
    /// `signals` tell reactions that hold whether their state lasts. Those drawn
    /// beneath a game's own lighting come first: [`ReactionRuntime::update`] and
    /// [`ReactionRuntime::draw`] let something go between.
    pub fn render(&mut self, now: f64, leds: &[LedPoint], canvas: &mut [Color], signals: &SignalBus) {
        self.update(now, signals);
        let mut room = Room::of(self.loads(now));
        self.draw(now, leds, canvas, true, &mut room);
        self.draw(now, leds, canvas, false, &mut room);
    }

    /// Brings the reactions to `now`: those that hold learn whether their state
    /// lasts from `signals`, the finished ones go.
    pub fn update(&mut self, now: f64, signals: &SignalBus) {

        self.start_states(now, signals);
        for a in &mut self.active {
            let Some(signal) = &self.rules[a.rule].hold else { continue };
            if a.released.is_none() && !signals.holds(signal) {
                a.released = Some(now);
            }
        }
        let rules = &self.rules;
        self.active.retain(|a| a.plays(&rules[a.rule], now));
        self.now = now;
    }

    /// What drawing each running animation takes at `now` (see [`Room`]). The other kinds
    /// take a light each, and there are few of them.
    pub fn loads(&self, now: f64) -> impl Iterator<Item = Load> + '_ {
        self.active.iter().filter_map(move |a| {
            a.moment(&self.rules[a.rule], now)?;
            self.placed.get(a.rule)?.as_ref().map(Placed::load)
        })
    }

    /// Composites the running reactions drawn beneath a game's own lighting
    /// (`under`), or the others, over `canvas`, as far as there is `room`.
    pub fn draw(&self, now: f64, leds: &[LedPoint], canvas: &mut [Color], under: bool, room: &mut Room) {
        for a in self.in_order(under) {
            let rule = &self.rules[a.rule];
            if let ReactionSpec::Animation(animation) = &rule.effect {
                let (Some(placed), Some((ms, held, alpha))) = (&self.placed[a.rule], a.moment(rule, now)) else { continue };
                let Some(trail) = room.take(placed.load()) else { continue };
                animation.draw_within(placed, ms, held, trail, |i, color, cover| {
                    if let Some(dst) = canvas.get_mut(i as usize) {
                        *dst = blend(*dst, Color::from_rgb8(color).with_alpha(cover * alpha), BlendMode::Normal, 1.0);
                    }
                });
                continue;
            }
            let color = self.colors[a.rule];
            let mask = self.masks.get(a.rule).and_then(|m| m.as_ref());
            let band = self.bands.get(a.rule).copied().flatten();
            for (i, (dst, led)) in canvas.iter_mut().zip(leds).enumerate() {
                if mask.is_some_and(|m| !m.get(i).copied().unwrap_or(false)) {
                    continue;
                }
                let alpha = a.alpha(rule, now, led, band);
                if alpha > 0.0 {
                    *dst = blend(*dst, color.with_alpha(alpha), BlendMode::Normal, 1.0);
                }
            }
        }
    }

    /// Draws the running animations of rules for every device over `points` (not
    /// LEDs: a picture of the canvas, see [`crate::Engine::render_grid`]), without
    /// changing what runs. Rules limited to devices are left out: the picture has
    /// no devices. So are an animation's tracks that keep to an area, for the same
    /// reason; the others show as one picture over the whole canvas.
    pub fn render_unfiltered(&self, now: f64, points: &[LedPoint], canvas: &mut [Color]) {
        let mut cells = Vec::new();
        let load = |animation: &Animation| {
            let tracks = animation.tracks.iter().filter(|t| t.area.is_none()).count();
            Load { plain: (tracks * points.len()) as u64, moment: 0 }
        };
        let drawn = self.active.iter().filter_map(|a| match &self.rules[a.rule] {
            ReactionRule { devices: None, effect: ReactionSpec::Animation(animation), .. } => a.moment(&self.rules[a.rule], now).map(|_| load(animation)),
            _ => None,
        });
        let mut room = Room::of(drawn);
        for a in self.in_order(true).chain(self.in_order(false)) {
            let rule = &self.rules[a.rule];
            if rule.devices.is_some() || !a.plays(rule, now) {
                continue;
            }
            if let ReactionSpec::Animation(animation) = &rule.effect {
                let Some((ms, held, alpha)) = a.moment(rule, now) else { continue };
                if room.take(load(animation)).is_none() {
                    continue;
                }
                if cells.is_empty() {
                    cells = points.iter().enumerate().map(|(i, p)| canvas_cell(p.x, p.y, i as u32)).collect();
                }
                let plans = self.placed.get(a.rule).and_then(Option::as_ref).map(Placed::plans);
                let drawn = animation.draw_cells_of(&cells, ms, held, plans, |t| t.area.is_none());
                for (dst, (color, cover)) in canvas.iter_mut().zip(drawn) {
                    if cover > 0.0 {
                        *dst = blend(*dst, Color::from_rgb8(color).with_alpha(cover * alpha), BlendMode::Normal, 1.0);
                    }
                }
                continue;
            }
            let color = self.colors[a.rule];
            for (dst, led) in canvas.iter_mut().zip(points) {
                let alpha = a.alpha(rule, now, led, None);
                if alpha > 0.0 {
                    *dst = blend(*dst, color.with_alpha(alpha), BlendMode::Normal, 1.0);
                }
            }
        }
    }

    pub fn active_count(&self) -> usize {
        self.active.len()
    }

    /// Whether what the running reactions draw changes from frame to frame. Not while
    /// every one is a held animation that stands still (see [`Animation::still_from`]):
    /// a loop may rest then, as long as it wakes when their states end (see
    /// [`ReactionRuntime::holding`]).
    pub fn moves(&self) -> bool {
        self.active.iter().any(|a| !a.stands_still(&self.rules[a.rule], self.now))
    }

    /// The states the running reactions hold for and that haven't ended yet.
    pub fn holding(&self) -> impl Iterator<Item = &str> {
        self.active.iter().filter(|a| a.released.is_none()).filter_map(|a| self.rules[a.rule].hold.as_deref())
    }

    /// Whether a reaction is drawn beneath what a game lights itself.
    pub fn any_under(&self) -> bool {
        self.rules.iter().any(|r| r.enabled && r.under)
    }

    /// Whether a reaction playing now draws on any of the LEDs `leds` (canvas
    /// indices, one device's).
    pub fn lights(&self, leds: std::ops::Range<usize>) -> bool {
        self.active.iter().any(|a| {
            if let Some(placed) = self.placed.get(a.rule).and_then(Option::as_ref) {
                return placed.lights().iter().any(|i| leds.contains(&(*i as usize)));
            }
            if matches!(self.rules[a.rule].effect, ReactionSpec::Animation(_)) {
                return false;
            }
            match self.masks.get(a.rule).and_then(Option::as_ref) {
                None => true,
                Some(mask) => mask.get(leds.clone()).is_some_and(|m| m.contains(&true)),
            }
        })
    }
}

#[cfg(test)]
mod animated_tests;

#[cfg(test)]
mod tests {
    use super::*;

    fn led(x: f32, y: f32) -> LedPoint {
        LedPoint {
            x,
            y,
            device: 0,
            zone: 0,
            index: 0,
            zone_len: 1,
        }
    }

    fn rule(event: &str, effect: ReactionSpec) -> ReactionRule {
        ReactionRule {
            enabled: true,
            event: event.into(),
            effect,
            devices: None,
            scale_by_value: false,
            hold: None,
            under: false,
        }
    }

    #[test]
    fn flash_starts_peaks_and_ends() {
        let mut rt = ReactionRuntime::new();
        rt.set_rules(vec![rule(
            "wt.kill",
            ReactionSpec::Flash {
                color: Rgb::WHITE,
                duration_ms: 1000,
            },
        )]);
        let leds = [led(0.5, 0.5)];
        assert_eq!(rt.trigger(&Event::new("wt.hit"), 0.0), 0);
        assert_eq!(rt.trigger(&Event::new("wt.kill"), 0.0), 1);

        let mut canvas = [Color::BLACK];
        rt.render(0.1, &leds, &mut canvas, &SignalBus::new());
        assert!(canvas[0].r > 0.5, "bright shortly after the event");

        let mut canvas = [Color::BLACK];
        rt.render(1.5, &leds, &mut canvas, &SignalBus::new());
        assert_eq!(canvas[0], Color::BLACK);
        assert_eq!(rt.active_count(), 0, "finished reactions are dropped");
    }

    /// The light of rule `effect` over three seconds at 60 frames a second, with
    /// an event every `gap` frames for the first two.
    fn burst(effect: ReactionSpec, gap: usize) -> Vec<f32> {
        let mut rt = ReactionRuntime::new();
        rt.set_rules(vec![rule("cs2.damage", effect)]);
        let leds = [led(0.5, 0.5)];
        (0..180)
            .map(|f| {
                let now = f as f64 / 60.0;
                if f < 120 && f % gap == 0 {
                    rt.trigger(&Event::new("cs2.damage"), now);
                }
                let mut canvas = [Color::BLACK];
                rt.render(now, &leds, &mut canvas, &SignalBus::new());
                canvas[0].r
            })
            .collect()
    }

    /// How many times the light goes up again after it fell, in each second.
    fn dips_per_second(light: &[f32]) -> Vec<usize> {
        let mut dips = vec![0; light.len().div_ceil(60)];
        let mut falling = false;
        for (f, w) in light.windows(2).enumerate() {
            if w[1] < w[0] - 0.01 {
                falling = true;
            } else if w[1] > w[0] + 0.01 && falling {
                dips[(f + 1) / 60] += 1;
                falling = false;
            }
        }
        dips
    }

    #[test]
    fn a_burst_of_events_is_one_glow_not_a_stutter() {
        let flash = ReactionSpec::Flash {
            color: Rgb::WHITE,
            duration_ms: 450,
        };
        let pulse = ReactionSpec::Pulse {
            color: Rgb::WHITE,
            count: 1,
            period_ms: 300,
        };
        let strobe = ReactionSpec::Strobe {
            color: Rgb::WHITE,
            duration_ms: 300,
            hz: 3.0,
        };
        for effect in [flash.clone(), pulse, strobe] {
            // Ten events in two seconds.
            let light = burst(effect.clone(), 12);
            let dips = dips_per_second(&light);
            assert!(dips.iter().all(|&d| d <= 3), "{effect:?}: {dips:?}");
            // Lit through the burst, dark a while after the last event.
            assert!(light[60..115].iter().all(|&v| v > 0.95), "{effect:?}: {light:?}");
            assert!(light[179] < 0.01, "{effect:?}: {}", light[179]);
        }
        // Events further apart than a third of a second each flash on their own.
        let apart = burst(flash, 30);
        assert_eq!(dips_per_second(&apart)[..2], [1, 2], "{apart:?}");
    }

    #[test]
    fn ripple_reaches_edges_later_than_centre() {
        let spec = ReactionSpec::Ripple {
            color: Rgb::WHITE,
            duration_ms: 1000,
            width: 0.1,
            origin: None,
        };
        let centre = spec.alpha(0.02, &led(0.5, 0.5), None);
        let edge_early = spec.alpha(0.02, &led(0.95, 0.5), None);
        let edge_late = spec.alpha(0.38, &led(0.95, 0.5), None);
        assert!(centre > edge_early);
        assert!(edge_late > edge_early);
    }

    #[test]
    fn caps_concurrent_reactions() {
        let mut rt = ReactionRuntime::new();
        rt.set_rules(vec![rule(
            "*",
            ReactionSpec::Flash {
                color: Rgb::WHITE,
                duration_ms: 60_000,
            },
        )]);
        // Far enough apart that each starts one of its own.
        for i in 0..100 {
            rt.trigger(&Event::new("x"), i as f64 * 0.4);
        }
        assert_eq!(rt.active_count(), MAX_ACTIVE);
    }

    #[test]
    fn scale_by_value() {
        let mut rt = ReactionRuntime::new();
        let mut r = rule(
            "hit",
            ReactionSpec::Flash {
                color: Rgb::WHITE,
                duration_ms: 1000,
            },
        );
        r.scale_by_value = true;
        rt.set_rules(vec![r]);
        rt.trigger(&Event::new("hit").with_value(0.0), 0.0);
        let mut canvas = [Color::BLACK];
        rt.render(0.1, &[led(0.5, 0.5)], &mut canvas, &SignalBus::new());
        assert_eq!(canvas[0], Color::BLACK);
    }

    fn flash(color: Rgb) -> ReactionSpec {
        ReactionSpec::Flash {
            color,
            duration_ms: 1000,
        }
    }

    /// The colour of one LED in the middle at `now`.
    fn shown(rt: &mut ReactionRuntime, now: f64) -> Color {
        shown_with(rt, now, &SignalBus::new())
    }

    /// Like [`shown`], with these signals.
    fn shown_with(rt: &mut ReactionRuntime, now: f64, signals: &SignalBus) -> Color {
        let mut canvas = [Color::BLACK];
        rt.render(now, &[led(0.5, 0.5)], &mut canvas, signals);
        canvas[0]
    }

    /// A reaction to `event` that holds while signal `event` is on.
    fn holding(event: &str, effect: ReactionSpec) -> ReactionRule {
        ReactionRule { hold: Some(event.into()), ..rule(event, effect) }
    }

    /// The bus with `signal` on (1) or off (0).
    fn state(signal: &str, on: bool) -> SignalBus {
        let mut bus = SignalBus::new();
        bus.set_for(signal, f32::from(u8::from(on)), std::time::Duration::from_secs(600));
        bus
    }

    fn solid_red(c: Color) -> bool {
        (c.r, c.g, c.b) == (1.0, 0.0, 0.0)
    }

    fn red_flash(ms: u32) -> ReactionSpec {
        ReactionSpec::Flash { color: Rgb::new(255, 0, 0), duration_ms: ms }
    }

    #[test]
    fn a_state_that_is_on_already_lights_after_a_change_of_rules_fading_in() {
        let mut rt = ReactionRuntime::new();
        let on = state("low_health", true);
        rt.set_rules(vec![holding("low_health", red_flash(300)), rule("kill", flash(Rgb::WHITE))]);
        // No event: the state was on before the profile switched.
        let mut prev = 0.0;
        for f in 0..=30 {
            let c = shown_with(&mut rt, 10.0 + f as f64 / 60.0, &on);
            assert!(c.r >= prev - 1e-6 && c.r - prev < 0.15, "frame {f}: {prev} -> {}", c.r);
            prev = c.r;
        }
        assert!(solid_red(shown_with(&mut rt, 11.0, &on)));
        assert_eq!(rt.active_count(), 1, "once, and the kill rule doesn't start");
        // A signal that comes a moment after the rules counts too; later only events do.
        let mut rt = ReactionRuntime::new();
        rt.set_rules(vec![holding("low_health", red_flash(300))]);
        let off = state("low_health", false);
        shown_with(&mut rt, 0.0, &off);
        shown_with(&mut rt, 2.0, &on);
        assert_eq!(rt.active_count(), 1);
        shown_with(&mut rt, 3.0, &off);
        shown_with(&mut rt, 7.0, &on);
        assert_eq!(rt.active_count(), 0, "after the first seconds a new state needs its event");
    }

    #[test]
    fn saving_rules_keeps_the_reactions_of_unchanged_rules() {
        let red = Rgb::new(255, 0, 0);
        let mut rt = ReactionRuntime::new();
        rt.set_rules(vec![rule("kill", flash(red)), rule("hit", flash(Rgb::WHITE))]);
        rt.trigger(&Event::new("kill"), 0.0);
        rt.trigger(&Event::new("hit"), 0.0);
        let before = shown(&mut rt, 0.1);

        // The same rules again (a layer was saved): nothing stops or restarts.
        rt.set_rules(rt.rules().to_vec());
        assert_eq!(rt.active_count(), 2);
        assert_eq!(shown(&mut rt, 0.1), before);

        // A rule added in front, "kill" moved down and "hit" given another colour.
        rt.set_rules(vec![
            rule("new", flash(Rgb::new(0, 0, 255))),
            rule("hit", flash(Rgb::new(0, 255, 0))),
            rule("kill", flash(red)),
        ]);
        assert_eq!(rt.active_count(), 1, "the changed rule's reaction stopped");
        let c = shown(&mut rt, 0.1);
        assert!(c.r > 0.5 && c.g == 0.0 && c.b == 0.0, "the red flash plays on: {c:?}");
        assert_eq!(shown(&mut rt, 1.5), Color::BLACK, "and ends on time");
    }

    #[test]
    fn reactions_of_removed_or_disabled_rules_stop() {
        let mut rt = ReactionRuntime::new();
        rt.set_rules(vec![rule("a", flash(Rgb::WHITE)), rule("b", flash(Rgb::WHITE))]);
        rt.trigger(&Event::new("a"), 0.0);
        rt.trigger(&Event::new("b"), 0.0);
        let mut off = rule("a", flash(Rgb::WHITE));
        off.enabled = false;
        rt.set_rules(vec![off]);
        assert_eq!(rt.active_count(), 0);

        // A rule listed twice keeps one reaction per copy.
        let twice = vec![rule("a", flash(Rgb::WHITE)), rule("a", flash(Rgb::WHITE))];
        rt.set_rules(twice.clone());
        assert_eq!(rt.trigger(&Event::new("a"), 0.0), 2);
        rt.set_rules(twice[..1].to_vec());
        assert_eq!(rt.active_count(), 1);
        // A different device filter still plays it, on the new devices.
        let mut keyboard = rule("a", flash(Rgb::WHITE));
        keyboard.devices = Some(vec!["kbd".into()]);
        rt.set_rules(vec![keyboard]);
        assert_eq!(rt.active_count(), 1);
    }

    #[test]
    fn a_flash_holds_while_its_state_lasts_and_fades_after() {
        let mut rt = ReactionRuntime::new();
        rt.set_rules(vec![holding("wt.overspeed", red_flash(600))]);
        let on = state("wt.overspeed", true);
        let started = rt.trigger_described(&Event::new("wt.overspeed"), 0.0);
        assert_eq!(started, ["flash #ff0000, 0.6 s on all devices, held while wt.overspeed is on"]);
        let easing = shown_with(&mut rt, 0.05, &on).r;
        assert!(easing > 0.0 && easing < 1.0, "it eases in: {easing}");
        for t in [0.2, 0.6, 3.0, 30.0] {
            assert!(solid_red(shown_with(&mut rt, t, &on)), "solid red at {t} s");
        }
        // The state ends: it fades out over the rest of the flash, then stops.
        let off = state("wt.overspeed", false);
        assert_eq!(shown_with(&mut rt, 30.0, &off).r, 1.0);
        let fading = shown_with(&mut rt, 30.3, &off).r;
        assert!(fading > 0.0 && fading < 0.5, "fading: {fading}");
        assert_eq!(shown_with(&mut rt, 30.52, &off), Color::BLACK);
        assert_eq!(rt.active_count(), 0);
        // A signal that went away (the game stopped) ends it too, from the frame
        // that finds it gone.
        rt.trigger(&Event::new("wt.overspeed"), 40.0);
        assert_eq!(shown_with(&mut rt, 40.2, &on).r, 1.0);
        let gone = SignalBus::new();
        assert_eq!(shown_with(&mut rt, 41.0, &gone).r, 1.0);
        assert_eq!(shown_with(&mut rt, 41.52, &gone), Color::BLACK);
    }

    #[test]
    fn a_thin_ring_or_band_never_falls_between_the_leds() {
        // Eight LEDs a seventh apart; ring and band are far thinner than that.
        let leds: Vec<LedPoint> = (0..8u16)
            .map(|index| LedPoint { x: f32::from(index) / 7.0, y: 0.5, device: 0, zone: 0, index, zone_len: 8 })
            .collect();
        let ring = ReactionSpec::Ripple { color: Rgb::WHITE, duration_ms: 1000, width: 0.02, origin: Some([0.0, 0.5]) };
        let band = ReactionSpec::Sweep { color: Rgb::WHITE, duration_ms: 1000, angle: 0.0, width: 0.02 };
        for spec in [ring, band] {
            let mut rt = ReactionRuntime::new();
            rt.set_rules(vec![rule("hit", spec.clone())]);
            rt.resolve_masks(&leds, &["fan".to_string()], None, None);
            rt.trigger(&Event::new("hit"), 0.0);
            // While it crosses the LEDs, one of them always shows it.
            let (mut dark, mut light) = (0, 0.0);
            for f in 6..45 {
                let mut canvas = vec![Color::BLACK; leds.len()];
                rt.render(f64::from(f) / 60.0, &leds, &mut canvas, &SignalBus::new());
                let most = canvas.iter().map(|c| c.r).fold(0.0, f32::max);
                dark += usize::from(most < 0.02);
                light += canvas.iter().map(|c| c.r).sum::<f32>();
            }
            assert_eq!(dark, 0, "{spec:?} fell between the LEDs");
            // Dimmer for being wider: no brighter than a band a step wide at full.
            assert!(light / 39.0 < 1.0, "{spec:?}: {light}");
        }
    }

    #[test]
    fn without_its_state_a_holding_reaction_plays_once() {
        // A test event: nothing holds it, so it is the flash it would be anyway.
        let mut rt = ReactionRuntime::new();
        rt.set_rules(vec![holding("wt.overspeed", red_flash(600))]);
        assert_eq!(rt.trigger(&Event::new("wt.overspeed"), 0.0), 1);
        let peak = shown(&mut rt, 0.09).r;
        assert!(peak > 0.99, "it still glows up: {peak}");
        assert!(shown(&mut rt, 0.4).r < 0.5, "and fades as a flash does");
        assert_eq!(shown(&mut rt, 0.61), Color::BLACK);
        assert_eq!(rt.active_count(), 0);
    }

    #[test]
    fn held_pulses_repeat_and_end_with_their_round() {
        let mut rt = ReactionRuntime::new();
        let pulse = ReactionSpec::Pulse { color: Rgb::new(255, 0, 0), count: 2, period_ms: 400 };
        rt.set_rules(vec![holding("over", pulse)]);
        let on = state("over", true);
        rt.trigger(&Event::new("over"), 0.0);
        // Far past its two pulses, still pulsing: bright mid-period, dark between.
        assert!(shown_with(&mut rt, 5.0, &on).r > 0.99);
        assert!(shown_with(&mut rt, 5.2, &on).r < 0.01);
        // Released at 5.5 s: it finishes that pulse (5.2 to 5.6 s) and stops.
        let off = state("over", false);
        assert!(shown_with(&mut rt, 5.5, &off).r > 0.4);
        assert_eq!(rt.active_count(), 1);
        assert_eq!(shown_with(&mut rt, 5.61, &off), Color::BLACK);
        assert_eq!(rt.active_count(), 0);
    }

    #[test]
    fn held_rings_and_sweeps_go_round_again() {
        let mut rt = ReactionRuntime::new();
        let ring = ReactionSpec::Ripple { color: Rgb::WHITE, duration_ms: 1000, width: 0.2, origin: None };
        rt.set_rules(vec![holding("over", ring)]);
        let on = state("over", true);
        rt.trigger(&Event::new("over"), 0.0);
        let first = shown_with(&mut rt, 0.02, &on).r;
        assert!(first > 0.5, "the ring starts in the middle: {first}");
        assert!((shown_with(&mut rt, 3.02, &on).r - first).abs() < 1e-4, "and again every second");
        assert_eq!(shown_with(&mut rt, 3.5, &state("over", false)), Color::BLACK, "this round's ring is past the middle");
        assert_eq!(rt.active_count(), 1, "it plays its round out");
        rt.render(4.0, &[led(0.5, 0.5)], &mut [Color::BLACK], &SignalBus::new());
        assert_eq!(rt.active_count(), 0);
    }

    #[test]
    fn a_state_plays_once_at_a_time() {
        let mut rt = ReactionRuntime::new();
        rt.set_rules(vec![holding("over", red_flash(600))]);
        let on = state("over", true);
        assert_eq!(rt.trigger(&Event::new("over"), 0.0), 1);
        shown_with(&mut rt, 0.1, &on);
        assert_eq!(rt.trigger(&Event::new("over"), 0.5), 0, "the one holding goes on");
        assert_eq!(rt.active_count(), 1);
        // Ended, a new state starts a new one, even while the last one fades.
        shown_with(&mut rt, 1.0, &state("over", false));
        assert_eq!(rt.trigger(&Event::new("over"), 1.1), 1);
        assert_eq!(rt.active_count(), 2);
    }

    #[test]
    fn holding_reactions_draw_over_the_others_and_outlast_a_flood() {
        let mut rt = ReactionRuntime::new();
        rt.set_rules(vec![holding("over", red_flash(600)), rule("kill", flash(Rgb::WHITE))]);
        let on = state("over", true);
        rt.trigger(&Event::new("over"), 0.0);
        // A kill after it would draw over it; the warning stays on top.
        rt.trigger(&Event::new("kill"), 0.0);
        assert!(solid_red(shown_with(&mut rt, 0.15, &on)));
        // Many events at once drop the oldest reactions, never the state's. (Bands:
        // a flash's burst would be one.)
        let band = ReactionSpec::Sweep {
            color: Rgb::WHITE,
            duration_ms: 1000,
            angle: 0.0,
            width: 0.2,
        };
        rt.set_rules(vec![holding("over", red_flash(600)), rule("kill", flash(Rgb::WHITE)), rule("kill", band.clone())]);
        for i in 0..2 * MAX_ACTIVE {
            rt.trigger(&Event::new("kill"), 0.2 + i as f64 * 0.001);
        }
        assert_eq!(rt.active_count(), MAX_ACTIVE);
        assert!(solid_red(shown_with(&mut rt, 0.3, &on)));
        // A rule that holds for another signal now is another reaction: it stops.
        let mut other = holding("over", red_flash(600));
        other.hold = Some("under".into());
        rt.set_rules(vec![other, rule("kill", flash(Rgb::WHITE)), rule("kill", band)]);
        assert_eq!(rt.active_count(), MAX_ACTIVE - 1);
    }

    fn red_steady(duration_ms: u32, fade_ms: u32) -> ReactionSpec {
        ReactionSpec::Solid { color: Rgb::new(255, 0, 0), duration_ms, fade_ms }
    }

    #[test]
    fn a_steady_colour_fades_in_stays_without_flashing_and_fades_out() {
        let mut rt = ReactionRuntime::new();
        rt.set_rules(vec![rule("kill", red_steady(1000, 200))]);
        assert_eq!(rt.trigger_described(&Event::new("kill"), 0.0), ["solid #ff0000, 1.0 s on all devices"]);
        let easing = shown(&mut rt, 0.1).r;
        assert!(easing > 0.0 && easing < 1.0, "it fades in: {easing}");
        // Fully on, the same every frame, from the end of its fade in to the start of its fade out.
        for t in [0.2, 0.35, 0.5, 0.65, 0.8] {
            assert!(solid_red(shown(&mut rt, t)), "on at {t} s");
        }
        let out = shown(&mut rt, 0.9).r;
        assert!(out > 0.0 && out < 1.0, "it fades out: {out}");
        assert_eq!(shown(&mut rt, 1.0), Color::BLACK);
        assert_eq!(rt.active_count(), 0);
    }

    #[test]
    fn a_steady_colours_fade_is_at_most_half_its_length_and_may_be_none() {
        let short = red_steady(200, 1000);
        assert!((short.alpha(0.1, &led(0.5, 0.5), None) - 1.0).abs() < 1e-6, "the middle of a short one is on");
        let hard = red_steady(500, 0);
        assert_eq!(hard.alpha(0.0, &led(0.5, 0.5), None), 1.0, "no fade: on at once");
        assert_eq!(hard.alpha(0.499, &led(0.5, 0.5), None), 1.0);
    }

    #[test]
    fn a_held_steady_colour_lasts_exactly_as_long_as_its_state() {
        let mut rt = ReactionRuntime::new();
        rt.set_rules(vec![holding("wt.overg", red_steady(1000, 150))]);
        let on = state("wt.overg", true);
        rt.trigger(&Event::new("wt.overg"), 0.0);
        assert!(shown_with(&mut rt, 0.05, &on).r < 1.0, "it fades in");
        for t in [0.15, 1.0, 5.0, 60.0] {
            assert!(solid_red(shown_with(&mut rt, t, &on)), "steady at {t} s, past its length");
        }
        // The state ends: a fade of 150 ms, then nothing.
        let off = state("wt.overg", false);
        assert_eq!(shown_with(&mut rt, 60.0, &off).r, 1.0);
        let fading = shown_with(&mut rt, 60.075, &off).r;
        assert!(fading > 0.2 && fading < 0.8, "fading: {fading}");
        assert_eq!(shown_with(&mut rt, 60.16, &off), Color::BLACK);
        assert_eq!(rt.active_count(), 0);
        // A test event (no state): it stays its length, as one that doesn't hold.
        rt.trigger(&Event::new("wt.overg"), 100.0);
        assert!(solid_red(shown_with(&mut rt, 100.5, &off)));
        assert_eq!(shown_with(&mut rt, 101.0, &off), Color::BLACK);
    }

    #[test]
    fn a_held_reaction_follows_a_signal_events_reading() {
        use crate::signals::ThresholdRule;
        let mut bus = SignalBus::new();
        let rule: ThresholdRule = serde_json::from_str(r#"{"signal": "gpu.temp", "above": 80, "event": "gpu_hot"}"#).unwrap();
        bus.set_thresholds(vec![rule]);
        bus.set("gpu.temp", 70.0);
        bus.set("gpu.temp", 85.0);
        let mut rt = ReactionRuntime::new();
        rt.set_rules(vec![holding("gpu_hot", red_steady(300, 100))]);
        for ev in bus.take_events() {
            rt.trigger(&ev, 0.0);
        }
        assert!(solid_red(shown_with(&mut rt, 2.0, &bus)), "hot: it lasts");
        bus.set("gpu.temp", 75.0);
        shown_with(&mut rt, 3.0, &bus);
        assert_eq!(shown_with(&mut rt, 3.2, &bus), Color::BLACK, "cool again: it faded out");
    }

    #[test]
    fn steady_colours_read_with_their_defaults() {
        let r: ReactionRule = serde_json::from_str(r##"{"event": "x", "effect": {"type": "solid", "color": "#ffb000"}}"##).unwrap();
        assert_eq!(r.effect, ReactionSpec::Solid { color: Rgb::new(255, 176, 0), duration_ms: 1000, fade_ms: 150 });
        assert_eq!(r.effect.kind(), "solid");
        let back = serde_json::to_value(&r.effect).unwrap();
        assert_eq!(back, serde_json::json!({ "type": "solid", "color": "#ffb000", "duration_ms": 1000, "fade_ms": 150 }));
    }

    #[test]
    fn rules_without_hold_save_as_before() {
        let r = rule("wt.kill", flash(Rgb::WHITE));
        assert!(serde_json::to_value(&r).unwrap().get("hold").is_none());
        let held: ReactionRule = serde_json::from_str(
            r##"{"event": "wt.overspeed", "hold": "wt.overspeed", "effect": {"type": "flash", "color": "#ff0000"}}"##,
        )
        .unwrap();
        assert_eq!(held.hold.as_deref(), Some("wt.overspeed"));
    }
}
