//! The effect library.
//!
//! Every effect computes a colour for each LED from its canvas position, the time and
//! live signals, so one effect flows across all devices at once. Speeds and other
//! numeric parameters are [`Param`]s: constants, or bound to a sensor or game value.

use crate::color::{Color, Rgb, srgb_to_linear};
use crate::layout::LedPoint;
use crate::noise::{Rng, fbm3_f64, noise3_f64, random3};
use crate::palette::{Palette, PaletteSpec};
use crate::param::{LiveParam, Param};
use crate::screen::{ScreenAmbience, ScreenAmbienceSpec, ScreenFrame};
use crate::signals::SignalBus;
use serde::{Deserialize, Serialize};
use std::any::Any;

/// What an effect gets each frame.
pub struct RenderContext<'a> {
    /// Seconds since the engine started.
    pub time: f64,
    /// Seconds since the previous frame.
    pub dt: f32,
    pub signals: &'a SignalBus,
    /// The LEDs to colour: every LED on the canvas for a linked layer, or one
    /// device's LEDs in that device's own space for a device scene's layer (see
    /// [`Engine`](crate::Engine)). `out` in [`Effect::render`] has the same length.
    pub leds: &'a [LedPoint],
    /// Engine device ids; [`LedPoint::device`] indexes into this.
    pub device_ids: &'a [String],
    /// Changes whenever `leds` is rebuilt, so effects can cache per-LED data.
    pub layout_gen: u64,
    /// The latest screen picture for screen ambience, while capture delivers one.
    pub screen: Option<&'a ScreenFrame>,
    /// A game runs now: screen ambience then takes a black picture as the game's
    /// own (a loading screen, a fade to black) and follows it at once.
    pub in_game: bool,
    /// Which of `leds` the layer lights (`None` = all): its device or zone filter,
    /// or the LEDs picked for it. Effects that fit themselves to what they light
    /// (a gauge's bar across one keyboard row) use it; the rest ignore it.
    pub mask: Option<&'a [bool]>,
    /// Which of `leds` anyone sees the layer's colours on (`None` = all): those it
    /// lights, or fewer when only some devices' colours are wanted (a loop of one
    /// device's lighting). Effects that colour each LED by itself alone skip the
    /// others; effects that keep something per LED, or fit themselves to the LEDs
    /// they light, colour them all. Either way what shows stays the same.
    pub shown: Option<&'a [bool]>,
    /// The animation stands where [`Effect::set_clock`] put it: `dt` still moves
    /// parameters that glide, but not the effect's clock. For a second copy of an
    /// effect showing the moment the first one shows (see
    /// [`Engine::render_grid`](crate::Engine::render_grid)).
    pub hold_clock: bool,
    /// The width of the space `leds` are in over its height, as it really is: a
    /// device scene's device (a keyboard about 3), 1 on the canvas, which is
    /// square. Positions stay 0..=1 either way; rings, spirals, blotches, plasma
    /// and angles use it so circles stay round (see [`Space`]).
    pub aspect: f32,
}

impl<'a> RenderContext<'a> {
    /// A context without device ids or screen picture (tests, previews).
    pub fn new(time: f64, dt: f32, signals: &'a SignalBus, leds: &'a [LedPoint]) -> Self {
        Self {
            time,
            dt,
            signals,
            leds,
            device_ids: &[],
            layout_gen: 0,
            screen: None,
            in_game: false,
            mask: None,
            shown: None,
            hold_clock: false,
            aspect: 1.0,
        }
    }

    /// Seconds the effect's clock moves on by in this frame: `dt`, or none while
    /// it is held (see [`RenderContext::hold_clock`]).
    pub fn clock_dt(&self) -> f32 {
        if self.hold_clock { 0.0 } else { self.dt }
    }
}

/// The LEDs anyone sees (see [`RenderContext::shown`]), each with its colour in
/// `out`: for effects that colour each LED by itself alone.
fn shown_leds<'a>(ctx: &RenderContext<'a>, out: &'a mut [Color]) -> impl Iterator<Item = (&'a mut Color, &'a LedPoint)> {
    let shown = ctx.shown;
    out.iter_mut()
        .zip(ctx.leds)
        .enumerate()
        .filter(move |(i, _)| shown.is_none_or(|s| s.get(*i).copied().unwrap_or(false)))
        .map(|(_, led)| led)
}

/// A running effect instance. Created from an [`EffectSpec`] by [`build`].
pub trait Effect: Send {
    /// Writes one colour per LED into `out` (at least for the LEDs anyone sees,
    /// [`RenderContext::shown`]). Alpha below 1 lets lower layers show through.
    fn render(&mut self, ctx: &RenderContext<'_>, out: &mut [Color]);

    /// Whether the output stays the same from frame to frame as long as nothing
    /// else changes: the LEDs, which of them the layer lights, and the values of
    /// the signals its parameters are bound to. Effects that move by themselves (a
    /// phase, a clock, randomness) say no. While every layer is static the render
    /// loop can sleep (see [`crate::Engine::is_settled`]).
    fn is_static(&self) -> bool {
        false
    }

    /// For a static effect ([`Effect::is_static`]): whether a smoothed parameter is
    /// still on its way to its signal's value, so that frames have to go on, even
    /// while they look the same (a gauge crossing a stretch of one colour).
    fn glides(&self) -> bool {
        false
    }

    /// Takes over the running state of `old`, the effect this one replaces after an
    /// edit of the layer's options (the same effect type, built from the new
    /// options): its phase or clock, its sparkles, the smoothing of parameters that
    /// didn't change. So dragging a slider doesn't start the animation again.
    /// Default: nothing is taken over.
    fn resume_from(&mut self, old: &mut dyn Effect) {
        let _ = old;
    }

    /// How far the animation has run (its phase, or its own clock), for effects
    /// that keep one; `None` for the rest.
    fn clock(&self) -> Option<f64> {
        None
    }

    /// Puts the animation where [`Effect::clock`] of another copy of this effect
    /// says (it does nothing for effects without a clock).
    fn set_clock(&mut self, clock: f64) {
        let _ = clock;
    }

    /// Seconds after which the effect's output comes round to exactly the same
    /// colours again, as long as its options stay as they are: one lap of a wave,
    /// one breath through all its colours. `None` for effects that never repeat
    /// exactly (noise, random sparkles), whose options follow signals, or that stand
    /// still (see [`Effect::is_static`]). Devices that play an uploaded loop on their
    /// own (wireless fans) get one such cycle instead of live frames (see
    /// [`crate::Engine::device_cycle`]).
    fn period(&self) -> Option<f64> {
        None
    }

    /// For an effect that moves on by itself at a steady pace without ever
    /// repeating exactly (flowing noise, random sparkles), as long as its options
    /// stay as they are: the seconds a fresh copy of it needs to look like one that
    /// has been running for a while (0 when it takes its clock over, see
    /// [`Effect::set_clock`]). A few seconds of such an effect, their end
    /// cross-faded into their start, loop without a seam (see
    /// [`crate::Engine::device_cycle`]). `None` for every other effect.
    fn steady(&self) -> Option<f64> {
        None
    }

    /// The effect as [`Any`], so [`Effect::resume_from`] can recognise its own type.
    fn as_any_mut(&mut self) -> Option<&mut dyn Any> {
        None
    }

    /// Whether the effect goes round each zone by LED order (a chase, a gauge
    /// filling along its zone). Such effects go round each ring part of a zone
    /// instead (a fan on an ARGB header's chain): they see those LEDs numbered
    /// round their ring (see [`crate::layout::round_rings`]).
    fn goes_round(&self) -> bool {
        false
    }
}

/// `old` as an effect of type `T`, if it is one (for [`Effect::resume_from`]).
pub(crate) fn same_kind<T: 'static>(old: &mut dyn Effect) -> Option<&mut T> {
    old.as_any_mut()?.downcast_mut::<T>()
}

/// A numeric option as an effect runs it: the [`Param`] it was built from and its
/// live value, so an edit that leaves the parameter alone keeps its smoothing.
#[derive(Clone, Debug)]
struct Knob {
    spec: Param,
    live: LiveParam,
}

impl Knob {
    fn new(spec: Param) -> Self {
        Self {
            live: LiveParam::new(spec.clone()),
            spec,
        }
    }

    fn get(&mut self, signals: &SignalBus, dt: f32) -> f32 {
        self.live.get(signals, dt)
    }

    /// Keeps `old`'s smoothing when the parameter is the same.
    fn resume(&mut self, old: &Knob) {
        if self.spec == old.spec {
            self.live = old.live.clone();
        }
    }

    /// Whether it is the constant 0: a speed that stands still.
    fn is_zero(&self) -> bool {
        self.spec == Param::Const(0.0)
    }

    /// Seconds per lap of a phase that moves on by this many laps a second: for a
    /// constant, non-zero speed only (a bound one changes the pace).
    fn lap(&self) -> Option<f64> {
        match self.spec {
            Param::Const(v) if v.is_finite() && v != 0.0 => Some(1.0 / f64::from(v.abs())),
            _ => None,
        }
    }
}

fn p(v: f32) -> Param {
    Param::Const(v)
}
fn d_speed() -> Param {
    p(0.25)
}
fn d_slow() -> Param {
    p(0.1)
}
fn d_zero_p() -> Param {
    p(0.0)
}
fn d_one_p() -> Param {
    p(1.0)
}
fn d_one() -> f32 {
    1.0
}
fn d_period() -> Param {
    p(4.0)
}
fn d_density() -> f32 {
    0.15
}
fn d_fade() -> f32 {
    0.8
}
fn d_length() -> f32 {
    0.35
}
fn d_width() -> f32 {
    0.15
}
fn d_half() -> f32 {
    0.5
}
/// Rain: three blues, the lighter ones like drops that catch the light.
fn d_rain() -> Vec<Rgb> {
    vec![Rgb::new(30, 110, 255), Rgb::new(60, 170, 255), Rgb::new(170, 220, 255)]
}
fn d_fall() -> Param {
    p(0.4)
}
fn d_drop() -> f32 {
    0.15
}
fn d_down() -> f32 {
    90.0
}
fn d_rainbow() -> PaletteSpec {
    PaletteSpec::preset("rainbow")
}
fn d_watercolour() -> PaletteSpec {
    PaletteSpec::preset("watercolour")
}
fn d_soft() -> f32 {
    0.6
}
fn d_drift() -> Param {
    p(0.15)
}
fn d_party() -> PaletteSpec {
    PaletteSpec::preset("party")
}
fn d_fire() -> PaletteSpec {
    PaletteSpec::preset("fire")
}
fn d_heat() -> PaletteSpec {
    PaletteSpec::preset("heat")
}
fn d_breath() -> Vec<Rgb> {
    vec![Rgb::new(0, 160, 255)]
}
fn d_chase() -> Vec<Rgb> {
    vec![Rgb::new(255, 40, 0)]
}

/// The shape of a rainbow wave's bands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WaveShape {
    /// Straight bands across the canvas, at `angle`.
    #[default]
    Straight,
    /// One arm winding round the centre; `angle` turns it.
    Spiral,
    /// Rings growing out of the centre (inwards with a negative speed).
    Radial,
}

/// How a gauge shows its value.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GaugeMode {
    /// Each zone fills up like a bar, coloured along the palette.
    #[default]
    Fill,
    /// Everything takes the palette colour at the current value.
    Color,
}

/// Which way a gauge's bar fills.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GaugeDirection {
    /// Along each zone's LEDs, from its first LED to its last.
    #[default]
    Along,
    /// Across the LEDs the layer lights, by where they sit: one bar over all of
    /// them (a keyboard row, the RAM sticks side by side).
    LeftToRight,
    RightToLeft,
    BottomToTop,
    TopToBottom,
    /// In the order picked on the device (`order`): LED by LED, each run of
    /// `[from, to]` in turn (backwards when `from > to`). LEDs not in the order
    /// aren't part of the gauge and show the layers below.
    Custom,
}

/// An effect as stored in configuration. `type` selects the effect.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum EffectSpec {
    Solid {
        color: Rgb,
    },
    Gradient {
        #[serde(default = "d_rainbow")]
        palette: PaletteSpec,
        /// Direction in degrees (0 = left to right, 90 = top to bottom).
        #[serde(default)]
        angle: f32,
        /// Scroll speed in palette lengths per second.
        #[serde(default = "d_zero_p")]
        speed: Param,
        /// How many palette repeats fit across the canvas.
        #[serde(default = "d_one")]
        scale: f32,
    },
    RainbowWave {
        #[serde(default = "d_speed")]
        speed: Param,
        /// How many rainbows fit across the canvas (the wave's width).
        #[serde(default = "d_one")]
        scale: f32,
        /// Direction in degrees (0 = left to right): a straight wave's way, a
        /// spiral's turn.
        #[serde(default)]
        angle: f32,
        #[serde(default = "d_one")]
        saturation: f32,
        #[serde(default)]
        shape: WaveShape,
        /// A spiral's or radial wave's centre on the canvas, 0..=1 across.
        #[serde(default = "d_half")]
        center_x: f32,
        /// 0..=1 down.
        #[serde(default = "d_half")]
        center_y: f32,
        /// 1 = colours flow into each other (the classic wave); towards 0 they
        /// become bands with sharper edges.
        #[serde(default = "d_one")]
        softness: f32,
        /// The colours of the wave. `"rainbow"` is the classic hue wheel. They
        /// change only the colours: a palette that doesn't come round (its last
        /// colour isn't its first) goes there and back instead of jumping.
        #[serde(default = "d_rainbow")]
        palette: PaletteSpec,
        /// 0 = even bands; towards 1 their edges ripple and bleed like wet paint
        /// (with soft pastel colours, a watercolour wave).
        #[serde(default)]
        flow: f32,
    },
    /// Soft blotches of colour drifting and bleeding into each other, like paint
    /// on wet paper.
    Watercolour {
        #[serde(default = "d_watercolour")]
        palette: PaletteSpec,
        /// How fast the paint moves.
        #[serde(default = "d_drift")]
        speed: Param,
        /// Blotch size: 1 fits about two across the canvas.
        #[serde(default = "d_one")]
        size: f32,
        /// 0 = crisp blotches with dark wet edges, 1 = colours fully blended.
        #[serde(default = "d_soft")]
        softness: f32,
        #[serde(default = "d_one")]
        saturation: f32,
    },
    SpectrumCycle {
        #[serde(default = "d_slow")]
        speed: Param,
        #[serde(default = "d_one")]
        saturation: f32,
    },
    Breathing {
        #[serde(default = "d_breath")]
        colors: Vec<Rgb>,
        /// Seconds per breath.
        #[serde(default = "d_period")]
        period: Param,
        /// Lowest brightness, 0..=1.
        #[serde(default)]
        min: f32,
    },
    Plasma {
        #[serde(default = "d_party")]
        palette: PaletteSpec,
        #[serde(default = "d_speed")]
        speed: Param,
        #[serde(default = "d_one")]
        scale: f32,
    },
    Fire {
        #[serde(default = "d_fire")]
        palette: PaletteSpec,
        #[serde(default = "d_one_p")]
        intensity: Param,
        #[serde(default = "d_one_p")]
        speed: Param,
    },
    Twinkle {
        /// Empty means random hues.
        #[serde(default)]
        colors: Vec<Rgb>,
        /// New sparkles per LED per second.
        #[serde(default = "d_density")]
        density: f32,
        /// Seconds for a sparkle to fade out.
        #[serde(default = "d_fade")]
        fade: f32,
        #[serde(default)]
        background: Rgb,
    },
    Chase {
        #[serde(default = "d_chase")]
        colors: Vec<Rgb>,
        /// Laps per second along each zone (negative reverses).
        #[serde(default = "d_speed")]
        speed: Param,
        /// Tail length as a fraction of the zone.
        #[serde(default = "d_length")]
        length: f32,
        /// How many run on a zone at once, evenly spread.
        #[serde(default = "d_one")]
        count: f32,
        /// There and back instead of round and round.
        #[serde(default)]
        bounce: bool,
    },
    Sweep {
        color: Rgb,
        #[serde(default = "d_speed")]
        speed: Param,
        #[serde(default = "d_width")]
        width: f32,
        #[serde(default)]
        angle: f32,
        #[serde(default)]
        background: Rgb,
        /// The glow it leaves behind, as a share of the way across: 0 = a plain
        /// band, more = a comet.
        #[serde(default)]
        tail: f32,
        /// There and back instead of starting again on the first side.
        #[serde(default)]
        bounce: bool,
    },
    /// Drops falling across the canvas, each with a tail.
    Rain {
        /// Each drop takes one of them.
        #[serde(default = "d_rain")]
        colors: Vec<Rgb>,
        /// Canvas heights per second; the drops differ a little.
        #[serde(default = "d_fall")]
        speed: Param,
        /// How much of it: 0 = no drops, 1 = a downpour.
        #[serde(default = "d_half")]
        amount: f32,
        /// Tail length as a fraction of the canvas.
        #[serde(default = "d_drop")]
        length: f32,
        /// The way they fall in degrees (90 = down).
        #[serde(default = "d_down")]
        angle: f32,
        #[serde(default)]
        background: Rgb,
    },
    Gauge {
        /// 0..=1, usually bound to a signal such as `gpu.temp`.
        value: Param,
        #[serde(default = "d_heat")]
        palette: PaletteSpec,
        #[serde(default)]
        mode: GaugeMode,
        /// Which way the bar fills (`fill` mode).
        #[serde(default)]
        direction: GaugeDirection,
        /// For `direction: custom`: the LEDs in the order the bar fills them, as
        /// `[from, to]` runs of LED indices counted from 0 across each device's
        /// zones (backwards when `from > to`). Every device the layer lights fills
        /// in this order.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        order: Vec<[u32; 2]>,
        #[serde(default)]
        background: Rgb,
    },
    /// LEDs behind a monitor take their colour from the screen edge in front of them.
    ScreenAmbience(ScreenAmbienceSpec),
    /// Lights to what the PC plays (see [`crate::audio`]).
    Audio(crate::audio::AudioSpec),
}

impl EffectSpec {
    /// A classic rainbow wave (left to right, one rainbow across the canvas) at
    /// `speed`.
    pub fn rainbow_wave(speed: Param) -> Self {
        EffectSpec::RainbowWave {
            speed,
            scale: 1.0,
            angle: 0.0,
            saturation: 1.0,
            shape: WaveShape::Straight,
            center_x: 0.5,
            center_y: 0.5,
            softness: 1.0,
            palette: d_rainbow(),
            flow: 0.0,
        }
    }
}

/// Builds a running effect from its configuration.
pub fn build(spec: &EffectSpec) -> Result<Box<dyn Effect>, String> {
    Ok(match spec.clone() {
        EffectSpec::Solid { color } => Box::new(Solid(Color::from_rgb8(color))),
        EffectSpec::Gradient {
            palette,
            angle,
            speed,
            scale,
        } => Box::new(Gradient {
            palette: Palette::from_spec(&palette)?,
            dir: direction(angle),
            speed: Knob::new(speed),
            scale,
            phase: 0.0,
        }),
        EffectSpec::RainbowWave {
            speed,
            scale,
            angle,
            saturation,
            shape,
            center_x,
            center_y,
            softness,
            palette,
            flow,
        } => {
            // The preset "rainbow" is the hue wheel itself, worked out as it always was.
            let classic = matches!(&palette, PaletteSpec::Preset(name) if name.eq_ignore_ascii_case("rainbow"));
            let palette = if classic { None } else { Some(Palette::from_spec(&palette)?) };
            let round = palette.as_ref().is_none_or(comes_round);
            Box::new(RainbowWave {
                speed: Knob::new(speed),
                scale,
                dir: direction(angle),
                turn: angle.to_radians(),
                saturation: saturation.clamp(0.0, 1.0),
                shape,
                center: (unit_or_half(center_x), unit_or_half(center_y)),
                softness: softness.clamp(0.0, 1.0),
                // A palette that comes round steps through its colours but the last
                // (the first again); one that doesn't, from its first to its last.
                bands: match &palette {
                    None => 6.0,
                    Some(p) if round => bands_of(p),
                    Some(p) => (p.stop_count().max(2) - 1) as f32,
                },
                round,
                flow: if flow.is_finite() { flow.clamp(0.0, 1.0) } else { 0.0 },
                palette,
                phase: 0.0,
            })
        }
        EffectSpec::Watercolour {
            palette,
            speed,
            size,
            softness,
            saturation,
        } => {
            let palette = Palette::from_spec(&palette)?;
            Box::new(Watercolour {
                bands: bands_of(&palette),
                round: comes_round(&palette),
                palette,
                speed: Knob::new(speed),
                size: if size.is_finite() { size.clamp(0.1, 10.0) } else { 1.0 },
                softness: softness.clamp(0.0, 1.0),
                saturation: saturation.clamp(0.0, 1.0),
                t: 0.0,
            })
        }
        EffectSpec::SpectrumCycle { speed, saturation } => Box::new(SpectrumCycle {
            speed: Knob::new(speed),
            saturation,
            phase: 0.0,
        }),
        EffectSpec::Breathing { colors, period, min } => Box::new(Breathing {
            colors: non_empty(colors, Rgb::WHITE),
            period: Knob::new(period),
            min: min.clamp(0.0, 1.0),
            phase: 0.0,
        }),
        EffectSpec::Plasma {
            palette,
            speed,
            scale,
        } => {
            let palette = Palette::from_spec(&palette)?;
            Box::new(Plasma {
                round: comes_round(&palette),
                palette,
                speed: Knob::new(speed),
                scale,
                t: 0.0,
            })
        }
        EffectSpec::Fire {
            palette,
            intensity,
            speed,
        } => Box::new(Fire {
            palette: Palette::from_spec(&palette)?,
            intensity: Knob::new(intensity),
            speed: Knob::new(speed),
            t: 0.0,
        }),
        EffectSpec::Twinkle {
            colors,
            density,
            fade,
            background,
        } => Box::new(Twinkle {
            colors: colors.into_iter().map(Color::from_rgb8).collect(),
            density: density.max(0.0),
            fade: fade.max(0.01),
            background: Color::from_rgb8(background),
            state: Vec::new(),
            rng: Rng::new(0x5eed_1234),
        }),
        EffectSpec::Chase {
            colors,
            speed,
            length,
            count,
            bounce,
        } => Box::new(Chase {
            colors: non_empty(colors, Rgb::WHITE),
            speed: Knob::new(speed),
            length: length.clamp(0.01, 1.0),
            count: count.round().clamp(1.0, MAX_CHASERS),
            bounce,
            phase: 0.0,
            back: false,
        }),
        EffectSpec::Sweep {
            color,
            speed,
            width,
            angle,
            background,
            tail,
            bounce,
        } => Box::new(Sweep {
            color: Color::from_rgb8(color),
            speed: Knob::new(speed),
            width: width.max(0.01),
            tail: tail.clamp(0.0, 1.0),
            bounce,
            dir: direction(angle),
            background: Color::from_rgb8(background),
            phase: 0.0,
            back: false,
            band: None,
        }),
        EffectSpec::Rain {
            colors,
            speed,
            amount,
            length,
            angle,
            background,
        } => Box::new(Rain {
            colors: if colors.is_empty() { d_rain() } else { colors }.into_iter().map(Color::from_rgb8).collect(),
            speed: Knob::new(speed),
            amount: amount.clamp(0.0, 1.0),
            length: length.clamp(0.02, 1.0),
            dir: direction(angle),
            background: Color::from_rgb8(background),
            t: 0.0,
        }),
        EffectSpec::Gauge {
            value,
            palette,
            mode,
            direction,
            order,
            background,
        } => Box::new(Gauge {
            value: Knob::new(value),
            palette: Palette::from_spec(&palette)?,
            mode,
            direction,
            order: custom_order(&order),
            background: Color::from_rgb8(background),
            steps: None,
        }),
        EffectSpec::ScreenAmbience(spec) => Box::new(ScreenAmbience::new(spec)),
        EffectSpec::Audio(spec) => Box::new(crate::audio::AudioEffect::new(spec)?),
    })
}

fn non_empty(colors: Vec<Rgb>, fallback: Rgb) -> Vec<Color> {
    if colors.is_empty() {
        vec![Color::from_rgb8(fallback)]
    } else {
        colors.into_iter().map(Color::from_rgb8).collect()
    }
}

fn direction(angle_deg: f32) -> (f32, f32) {
    let (s, c) = angle_deg.to_radians().sin_cos();
    (c, s)
}

/// The space a layer's LEDs are in, for shapes that keep their proportions (see
/// [`RenderContext::aspect`]): positions scaled so that the longer side is 1 and
/// the other as long as it really is. On the square canvas it changes nothing.
#[derive(Clone, Copy)]
struct Space {
    ax: f32,
    ay: f32,
}

impl Space {
    fn of(ctx: &RenderContext<'_>) -> Self {
        let a = if ctx.aspect.is_finite() && ctx.aspect > 0.0 { ctx.aspect } else { 1.0 };
        if a >= 1.0 { Self { ax: 1.0, ay: 1.0 / a } } else { Self { ax: a, ay: 1.0 } }
    }

    /// An LED's place in it.
    fn at(&self, led: &LedPoint) -> (f32, f32) {
        (led.x * self.ax, led.y * self.ay)
    }

    /// How far along `dir` an LED is in it.
    fn project(&self, led: &LedPoint, dir: (f32, f32)) -> f32 {
        let (x, y) = self.at(led);
        x * dir.0 + y * dir.1
    }

    /// [`projection_range`] over it.
    fn range(&self, dir: (f32, f32)) -> (f32, f32) {
        projection_range((dir.0 * self.ax, dir.1 * self.ay))
    }
}

/// Range of a projection along `dir` over the unit square, to normalise projections to 0..=1.
fn projection_range(dir: (f32, f32)) -> (f32, f32) {
    let corners = [0.0, dir.0, dir.1, dir.0 + dir.1];
    let lo = corners.iter().copied().fold(f32::INFINITY, f32::min);
    let hi = corners.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    (lo, (hi - lo).max(1e-6))
}

/// The widest step between neighbouring LEDs of one zone (a strip, a ring, a fan)
/// along `at`, a place along a band's way, over the LEDs `lit`: a band narrower
/// than this falls between them and nothing lights for a moment. 0 when no zone
/// has two LEDs apart that way. Gaps between zones and devices don't count: it is
/// dark there anyway.
pub(crate) fn neighbour_gap(leds: &[LedPoint], lit: impl Fn(usize) -> bool, at: impl Fn(&LedPoint) -> f32) -> f32 {
    let mut zones: std::collections::HashMap<(u32, u32), Vec<f32>> = std::collections::HashMap::new();
    for (i, led) in leds.iter().enumerate() {
        let p = at(led);
        if lit(i) && p.is_finite() {
            zones.entry((u32::from(led.device), u32::from(led.zone))).or_default().push(p);
        }
    }
    let mut gap = 0.0f32;
    for places in zones.values_mut() {
        places.sort_by(f32::total_cmp);
        for w in places.windows(2) {
            gap = gap.max(w[1] - w[0]);
        }
    }
    gap
}

/// A band (a sweep, a ripple's ring) fitted to the LEDs it crosses: at least as
/// wide as the step between neighbouring LEDs, so one of them always shows it,
/// and dimmer for it, so it gives about the light it would.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Band {
    pub width: f32,
    /// How bright its middle is, 0..=1.
    pub peak: f32,
}

impl Band {
    /// A band `width` wide over LEDs `gap` apart (see [`neighbour_gap`]).
    pub(crate) fn fit(width: f32, gap: f32) -> Self {
        let wide = width.max(gap.min(0.5));
        Self {
            width: wide,
            peak: if wide > 0.0 { (width / wide).sqrt() } else { 1.0 },
        }
    }
}

/// A centre coordinate in 0..=1, or the middle for a bad value.
fn unit_or_half(v: f32) -> f32 {
    if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.5 }
}

/// Whether a palette goes round: its last colour is its first.
pub(crate) fn comes_round(palette: &Palette) -> bool {
    palette.stop_count() > 2 && palette.sample(0.0).to_rgb8() == palette.sample(1.0).to_rgb8()
}

/// How many colours a palette steps through when it is cut into bands: its stops,
/// less one when the last repeats the first (a palette that goes round).
fn bands_of(palette: &Palette) -> f32 {
    let n = palette.stop_count();
    (if comes_round(palette) { n - 1 } else { n }).max(2) as f32
}

/// Cuts a position along a palette into `bands` flat colours with soft edges, and
/// says how far into an edge it is (0 on a flat colour, 1 in the middle of an
/// edge). `softness` 1 leaves the position as it is (colours flow into each
/// other), 0 makes hard edges.
fn soft_bands(pos: f32, bands: f32, softness: f32) -> (f32, f32) {
    if softness >= 1.0 {
        return (pos, 0.0);
    }
    let x = pos * bands;
    let base = x.floor();
    let f = x - base;
    let lin = if softness <= 1e-4 { 0.0 } else { ((f - (1.0 - softness)) / softness).clamp(0.0, 1.0) };
    // Eased towards hard edges, linear at softness 1, so the look changes evenly.
    let eased = lin * lin * (3.0 - 2.0 * lin);
    let u = eased + (lin - eased) * softness;
    let edge = if softness <= 1e-4 { 0.0 } else { 4.0 * lin * (1.0 - lin) };
    ((base + u) / bands, edge)
}

/// Less colourful by `1 - s`: each channel towards the brightest, as HSV's
/// saturation does, so 0 is white at full brightness.
pub(crate) fn saturated(c: Color, s: f32) -> Color {
    if s >= 1.0 {
        return c;
    }
    let v = c.r.max(c.g).max(c.b);
    Color::rgba(v - (v - c.r) * s, v - (v - c.g) * s, v - (v - c.b) * s, c.a)
}

/// A wave's position along a palette that doesn't come round, `steps` colours
/// after its first: there and back, up from the first colour to the last over half
/// a unit and down again over the other half, so the wave never jumps from the
/// last colour to the first. Below `softness` 1 each colour gets a band of its
/// own, as [`soft_bands`] gives a palette that comes round.
fn there_and_back(pos: f32, steps: f32, softness: f32) -> f32 {
    let (y, _) = soft_bands(pos.rem_euclid(1.0), 2.0 * steps, softness);
    1.0 - (2.0 * y - 1.0).abs()
}

/// The colour at `pos` of a palette walked round and round if it comes `round`,
/// else there and back, so its two different ends never meet: once there in each
/// unit of `pos` either way, so the colours change as fast. (It repeats every 2.)
fn palette_walk(palette: &Palette, round: bool, pos: f32) -> Color {
    if round {
        palette.sample_wrapped(pos)
    } else {
        palette.sample(there_and_back(pos * 0.5, 1.0, 1.0))
    }
}

/// How far wet paint pushes a wave's colours along at an LED, about -1..=1: slow
/// noise whose time goes round a circle once a lap (the cosine and sine of the
/// wave's phase), so the wave still comes round exactly.
fn paint_flow(led: &LedPoint, (c, s): (f64, f64)) -> f32 {
    const R: f64 = 0.3;
    let (x, y) = (f64::from(led.x) * 2.2, f64::from(led.y) * 2.2);
    let wide = noise3_f64(x + R * c, y, R * s + 3.7);
    let fine = noise3_f64(x * 2.0 - 5.1, y * 2.0 + R * s, R * c + 11.3);
    wide * 0.75 + fine * 0.4
}

fn advance(phase: &mut f64, rate: f32, dt: f32) {
    *phase = (*phase + rate as f64 * dt as f64).rem_euclid(1.0);
}

struct Solid(Color);

impl Effect for Solid {
    fn render(&mut self, _ctx: &RenderContext<'_>, out: &mut [Color]) {
        out.fill(self.0);
    }

    fn is_static(&self) -> bool {
        true
    }
}

struct Gradient {
    palette: Palette,
    dir: (f32, f32),
    speed: Knob,
    scale: f32,
    phase: f64,
}

impl Effect for Gradient {
    fn render(&mut self, ctx: &RenderContext<'_>, out: &mut [Color]) {
        let speed = self.speed.get(ctx.signals, ctx.dt);
        advance(&mut self.phase, speed, ctx.clock_dt());
        let sp = Space::of(ctx);
        let (lo, span) = sp.range(self.dir);
        for (o, led) in shown_leds(ctx, out) {
            let pos = (sp.project(led, self.dir) - lo) / span;
            let t = pos * self.scale - self.phase as f32;
            // The far end of a lap is the palette's last colour, not the first of
            // the next lap: the last LED of a still gradient sits exactly there.
            *o = if t > 0.0 && t.fract() == 0.0 {
                self.palette.sample(1.0)
            } else {
                self.palette.sample_wrapped(t)
            };
        }
    }

    fn is_static(&self) -> bool {
        self.speed.is_zero()
    }

    fn resume_from(&mut self, old: &mut dyn Effect) {
        if let Some(old) = same_kind::<Self>(old) {
            self.phase = old.phase;
            self.speed.resume(&old.speed);
        }
    }

    fn period(&self) -> Option<f64> {
        self.speed.lap()
    }

    fn clock(&self) -> Option<f64> {
        Some(self.phase)
    }

    fn set_clock(&mut self, clock: f64) {
        self.phase = clock;
    }

    fn as_any_mut(&mut self) -> Option<&mut dyn Any> {
        Some(self)
    }
}

struct RainbowWave {
    speed: Knob,
    scale: f32,
    dir: (f32, f32),
    /// `angle` in radians: how far a spiral is turned.
    turn: f32,
    saturation: f32,
    shape: WaveShape,
    center: (f32, f32),
    softness: f32,
    /// How many bands the colours make when `softness` is below 1: for a palette
    /// that doesn't come round, the steps from its first colour to its last.
    bands: f32,
    /// Whether the palette comes round (the hue wheel does): the wave goes round
    /// it; otherwise there and back (see [`there_and_back`]).
    round: bool,
    /// How much the band edges ripple like wet paint, 0..=1.
    flow: f32,
    /// `None`: the classic hue wheel.
    palette: Option<Palette>,
    phase: f64,
}

impl RainbowWave {
    /// Where an LED sits along the wave, before the scroll: one unit is one rainbow.
    fn position(&self, sp: Space, led: &LedPoint, lo: f32, span: f32, reach: f32) -> f32 {
        let (dx, dy) = ((led.x - self.center.0) * sp.ax, (led.y - self.center.1) * sp.ay);
        match self.shape {
            WaveShape::Straight => (sp.project(led, self.dir) - lo) / span * self.scale,
            WaveShape::Radial => dx.hypot(dy) / reach * self.scale,
            WaveShape::Spiral => {
                // One whole rainbow per turn round the centre, so the seam where the
                // angle wraps lines up.
                let around = (dy.atan2(dx) - self.turn) / std::f32::consts::TAU;
                dx.hypot(dy) / reach * self.scale + around
            }
        }
    }
}

impl Effect for RainbowWave {
    fn render(&mut self, ctx: &RenderContext<'_>, out: &mut [Color]) {
        let speed = self.speed.get(ctx.signals, ctx.dt);
        advance(&mut self.phase, speed, ctx.clock_dt());
        let sp = Space::of(ctx);
        let (lo, span) = sp.range(self.dir);
        // The farthest corner of the canvas from the centre.
        let (cx, cy) = self.center;
        let reach = (cx.max(1.0 - cx) * sp.ax).hypot(cy.max(1.0 - cy) * sp.ay).max(1e-3);
        let phase = self.phase as f32;
        let turn = (std::f64::consts::TAU * self.phase).sin_cos();
        let turn = (turn.1, turn.0);
        for (o, led) in shown_leds(ctx, out) {
            let mut pos = self.position(sp, led, lo, span, reach) - phase;
            if self.flow > 0.0 {
                pos += self.flow * 0.3 * paint_flow(led, turn);
            }
            let pos = if self.round { soft_bands(pos, self.bands, self.softness).0 } else { there_and_back(pos, self.bands, self.softness) };
            *o = match &self.palette {
                None => Color::from_hsv(pos * 360.0, self.saturation, 1.0),
                Some(p) if self.round => saturated(p.sample_wrapped(pos), self.saturation),
                Some(p) => saturated(p.sample(pos), self.saturation),
            };
        }
    }

    fn is_static(&self) -> bool {
        self.speed.is_zero()
    }

    fn resume_from(&mut self, old: &mut dyn Effect) {
        if let Some(old) = same_kind::<Self>(old) {
            self.phase = old.phase;
            self.speed.resume(&old.speed);
        }
    }

    fn period(&self) -> Option<f64> {
        self.speed.lap()
    }

    fn clock(&self) -> Option<f64> {
        Some(self.phase)
    }

    fn set_clock(&mut self, clock: f64) {
        self.phase = clock;
    }

    fn as_any_mut(&mut self) -> Option<&mut dyn Any> {
        Some(self)
    }
}

struct Watercolour {
    palette: Palette,
    bands: f32,
    /// Its palette comes round: it goes round it, else there and back.
    round: bool,
    speed: Knob,
    size: f32,
    softness: f32,
    saturation: f32,
    /// The effect's own clock (speed times seconds), as an `f64` for the same
    /// reason as [`Plasma`]'s.
    t: f64,
}

impl Effect for Watercolour {
    fn render(&mut self, ctx: &RenderContext<'_>, out: &mut [Color]) {
        self.t += f64::from(self.speed.get(ctx.signals, ctx.dt)) * f64::from(ctx.clock_dt());
        let t = self.t;
        let f = f64::from(2.0 / self.size);
        // The colours drift slowly round the palette, once every 40 units of the clock
        // (there and back in 80).
        let drift = (t * 0.025).rem_euclid(2.0) as f32;
        let sp = Space::of(ctx);
        for (o, led) in shown_leds(ctx, out) {
            let (x, y) = sp.at(led);
            let (x, y) = (f64::from(x) * f, f64::from(y) * f);
            // The paper is wet: the paint's shape is pushed about by a slower flow
            // (domain warping), so blotches stretch and curl instead of drifting.
            let wx = f64::from(noise3_f64(x * 0.5 + 17.3, y * 0.5, t * 0.21));
            let wy = f64::from(noise3_f64(x * 0.5, y * 0.5 - 41.7, t * 0.21 + 9.1));
            let n = fbm3_f64(x + wx * 1.1, y + wy * 1.1, t * 0.35, 3);
            let pos = n * 0.9 + 0.5 + drift;
            // A palette whose ends differ is walked there and back, so they never meet.
            let (pos, edge) = if self.round {
                soft_bands(pos, self.bands, self.softness)
            } else {
                let (y, edge) = soft_bands((pos * 0.5).rem_euclid(1.0), 2.0 * self.bands, self.softness);
                (1.0 - (2.0 * y - 1.0).abs(), edge)
            };
            // Pigment gathers where two colours meet: a darker rim, more so the crisper the paint.
            let rim = 1.0 - 0.35 * edge * (1.0 - self.softness);
            let colour = if self.round { self.palette.sample_wrapped(pos) } else { self.palette.sample(pos) };
            *o = saturated(colour, self.saturation).scale(rim);
        }
    }

    fn is_static(&self) -> bool {
        self.speed.is_zero()
    }

    fn steady(&self) -> Option<f64> {
        self.speed.lap().map(|_| 0.0)
    }

    fn resume_from(&mut self, old: &mut dyn Effect) {
        if let Some(old) = same_kind::<Self>(old) {
            self.t = old.t;
            self.speed.resume(&old.speed);
        }
    }

    fn clock(&self) -> Option<f64> {
        Some(self.t)
    }

    fn set_clock(&mut self, clock: f64) {
        self.t = clock;
    }

    fn as_any_mut(&mut self) -> Option<&mut dyn Any> {
        Some(self)
    }
}

struct SpectrumCycle {
    speed: Knob,
    saturation: f32,
    phase: f64,
}

impl Effect for SpectrumCycle {
    fn render(&mut self, ctx: &RenderContext<'_>, out: &mut [Color]) {
        let speed = self.speed.get(ctx.signals, ctx.dt);
        advance(&mut self.phase, speed, ctx.clock_dt());
        out.fill(Color::from_hsv(self.phase as f32 * 360.0, self.saturation, 1.0));
    }

    fn is_static(&self) -> bool {
        self.speed.is_zero()
    }

    fn resume_from(&mut self, old: &mut dyn Effect) {
        if let Some(old) = same_kind::<Self>(old) {
            self.phase = old.phase;
            self.speed.resume(&old.speed);
        }
    }

    fn period(&self) -> Option<f64> {
        self.speed.lap()
    }

    fn clock(&self) -> Option<f64> {
        Some(self.phase)
    }

    fn set_clock(&mut self, clock: f64) {
        self.phase = clock;
    }

    fn as_any_mut(&mut self) -> Option<&mut dyn Any> {
        Some(self)
    }
}

struct Breathing {
    colors: Vec<Color>,
    period: Knob,
    min: f32,
    /// Breaths completed, fractional.
    phase: f64,
}

impl Effect for Breathing {
    fn render(&mut self, ctx: &RenderContext<'_>, out: &mut [Color]) {
        let period = self.period.get(ctx.signals, ctx.dt).max(0.05);
        self.phase += (ctx.clock_dt() / period) as f64;
        // Keep the phase bounded but aligned to whole colour cycles.
        let cycle = self.colors.len() as f64;
        if self.phase > cycle * 1_000.0 {
            self.phase -= cycle * 1_000.0;
        }
        let n = self.colors.len();
        let idx = self.phase.floor() as usize % n;
        let frac = self.phase.fract() as f32;
        let wave = 0.5 - 0.5 * (std::f32::consts::TAU * frac).cos();
        // Ease in perceptual space so the fade looks even.
        let level = srgb_to_linear(self.min + (1.0 - self.min) * wave);
        // A breath that never goes dark fades to the next colour over its darkest
        // third, so the colour doesn't jump; one that goes dark changes there.
        const THIRD: f32 = 1.0 / 3.0;
        let ease = |t: f32| t * t * (3.0 - 2.0 * t);
        let colour = if self.min <= 0.0 || n < 2 {
            self.colors[idx]
        } else if frac >= 1.0 - THIRD / 2.0 {
            let next = self.colors[(idx + 1) % n];
            self.colors[idx].mix_oklab(next, ease((frac - (1.0 - THIRD / 2.0)) / THIRD))
        } else if frac < THIRD / 2.0 {
            let last = self.colors[(idx + n - 1) % n];
            last.mix_oklab(self.colors[idx], ease(0.5 + frac / THIRD))
        } else {
            self.colors[idx]
        };
        out.fill(colour.scale(level));
    }

    fn is_static(&self) -> bool {
        // Never dimming, and nothing to step through.
        self.min >= 1.0 && self.colors.len() == 1
    }

    fn resume_from(&mut self, old: &mut dyn Effect) {
        if let Some(old) = same_kind::<Self>(old) {
            self.phase = old.phase;
            self.period.resume(&old.period);
        }
    }

    /// One breath per colour, each `period` seconds (at least 0.05, as rendered).
    fn period(&self) -> Option<f64> {
        match self.period.spec {
            Param::Const(v) if v.is_finite() => Some(f64::from(v.max(0.05)) * self.colors.len() as f64),
            _ => None,
        }
    }

    fn clock(&self) -> Option<f64> {
        Some(self.phase)
    }

    fn set_clock(&mut self, clock: f64) {
        self.phase = clock;
    }

    fn as_any_mut(&mut self) -> Option<&mut dyn Any> {
        Some(self)
    }
}

struct Plasma {
    palette: Palette,
    /// Its palette comes round: it goes round it, else there and back.
    round: bool,
    speed: Knob,
    scale: f32,
    /// The effect's own clock (speed times seconds). Kept and used as an `f64`:
    /// as an `f32` it would move in coarse steps after days of running, and the
    /// noise with it.
    t: f64,
}

impl Effect for Plasma {
    fn render(&mut self, ctx: &RenderContext<'_>, out: &mut [Color]) {
        self.t += f64::from(self.speed.get(ctx.signals, ctx.dt)) * f64::from(ctx.clock_dt());
        let s = 3.0 * self.scale;
        // The palette drifts round once every 20 units of the clock (there and back
        // in 40).
        let drift = (self.t * 0.05).rem_euclid(2.0) as f32;
        let sp = Space::of(ctx);
        for (o, led) in shown_leds(ctx, out) {
            let (x, y) = sp.at(led);
            let n = fbm3_f64(f64::from(x * s), f64::from(y * s), self.t, 3);
            *o = palette_walk(&self.palette, self.round, n * 0.75 + 0.5 + drift);
        }
    }

    fn is_static(&self) -> bool {
        self.speed.is_zero()
    }

    fn steady(&self) -> Option<f64> {
        self.speed.lap().map(|_| 0.0)
    }

    fn resume_from(&mut self, old: &mut dyn Effect) {
        if let Some(old) = same_kind::<Self>(old) {
            self.t = old.t;
            self.speed.resume(&old.speed);
        }
    }

    fn clock(&self) -> Option<f64> {
        Some(self.t)
    }

    fn set_clock(&mut self, clock: f64) {
        self.t = clock;
    }

    fn as_any_mut(&mut self) -> Option<&mut dyn Any> {
        Some(self)
    }
}

struct Fire {
    palette: Palette,
    intensity: Knob,
    speed: Knob,
    /// The effect's own clock, an `f64` as in [`Plasma`].
    t: f64,
}

impl Effect for Fire {
    fn render(&mut self, ctx: &RenderContext<'_>, out: &mut [Color]) {
        let intensity = self.intensity.get(ctx.signals, ctx.dt).max(0.0);
        self.t += f64::from(self.speed.get(ctx.signals, ctx.dt)) * f64::from(ctx.clock_dt());
        let t = self.t;
        for (o, led) in shown_leds(ctx, out) {
            // Noise scrolls upwards; the bottom of the canvas (y = 1) burns hottest.
            let n = fbm3_f64(f64::from(led.x * 5.0), f64::from(led.y * 4.0) + t * 1.6, t * 0.35, 3) * 0.5 + 0.5;
            let heat = n * (0.25 + 0.95 * led.y) * intensity * 1.25;
            *o = self.palette.sample(heat);
        }
    }

    fn is_static(&self) -> bool {
        self.speed.is_zero()
    }

    /// A fire that stands still can have an intensity that doesn't.
    fn glides(&self) -> bool {
        self.intensity.live.glides()
    }

    fn steady(&self) -> Option<f64> {
        let constant = matches!(self.intensity.spec, Param::Const(_));
        self.speed.lap().filter(|_| constant).map(|_| 0.0)
    }

    fn resume_from(&mut self, old: &mut dyn Effect) {
        if let Some(old) = same_kind::<Self>(old) {
            self.t = old.t;
            self.intensity.resume(&old.intensity);
            self.speed.resume(&old.speed);
        }
    }

    fn clock(&self) -> Option<f64> {
        Some(self.t)
    }

    fn set_clock(&mut self, clock: f64) {
        self.t = clock;
    }

    fn as_any_mut(&mut self) -> Option<&mut dyn Any> {
        Some(self)
    }
}

struct Twinkle {
    colors: Vec<Color>,
    density: f32,
    fade: f32,
    background: Color,
    state: Vec<(f32, Color)>,
    rng: Rng,
}

impl Effect for Twinkle {
    fn render(&mut self, ctx: &RenderContext<'_>, out: &mut [Color]) {
        if self.state.len() != out.len() {
            self.state = vec![(0.0, Color::BLACK); out.len()];
        }
        let decay = (-ctx.dt / self.fade).exp();
        let spawn = self.density * ctx.dt;
        for (o, (level, color)) in out.iter_mut().zip(self.state.iter_mut()) {
            *level *= decay;
            if self.rng.next_f32() < spawn {
                *level = 1.0;
                *color = if self.colors.is_empty() {
                    Color::from_hsv(self.rng.next_f32() * 360.0, 0.85, 1.0)
                } else {
                    let i = (self.rng.next_f32() * self.colors.len() as f32) as usize;
                    self.colors[i.min(self.colors.len() - 1)]
                };
            }
            *o = self.background.lerp(*color, *level);
        }
    }

    /// A fresh copy has no sparkles lit: after three fade times, as many glow as
    /// in one that has been running.
    fn steady(&self) -> Option<f64> {
        (self.density > 0.0).then(|| f64::from(self.fade.max(0.0)) * 3.0)
    }

    fn resume_from(&mut self, old: &mut dyn Effect) {
        // The sparkles lit now fade out as they were; new ones take the new colours.
        if let Some(old) = same_kind::<Self>(old) {
            self.state = std::mem::take(&mut old.state);
            self.rng = old.rng.clone();
        }
    }

    fn as_any_mut(&mut self) -> Option<&mut dyn Any> {
        Some(self)
    }
}

/// The most comets of a chase on one zone.
const MAX_CHASERS: f32 = 8.0;

/// How far something that goes there and back is past `pos`, counted along its way:
/// there from 0 to 1, then back to 0, so `path` goes round every 2. `every`: how far
/// apart several of them follow each other (2 for one alone).
fn past(path: f32, pos: f32, every: f32) -> f32 {
    (path - pos).rem_euclid(every).min((path + pos).rem_euclid(every))
}

/// One round there and back takes two crossings: half as many of them a second, so it
/// moves as fast as without.
fn pace(bounce: bool) -> f32 {
    if bounce { 0.5 } else { 1.0 }
}

struct Chase {
    colors: Vec<Color>,
    speed: Knob,
    length: f32,
    count: f32,
    bounce: bool,
    phase: f64,
    /// It goes backwards (a speed below 0): the tail is on the other side.
    back: bool,
}

impl Effect for Chase {
    fn render(&mut self, ctx: &RenderContext<'_>, out: &mut [Color]) {
        let speed = self.speed.get(ctx.signals, ctx.dt);
        advance(&mut self.phase, speed * pace(self.bounce), ctx.clock_dt());
        if speed != 0.0 {
            self.back = speed < 0.0;
        }
        let way = if self.back { -1.0 } else { 1.0 };
        let head = self.phase as f32 * way;
        let length = if self.bounce { self.length } else { self.length.min(1.0 / self.count) };
        for (o, led) in shown_leds(ctx, out) {
            let behind = if self.bounce {
                past(head * 2.0, led.u(), 2.0 / self.count)
            } else {
                // Distance behind the head, wrapping around the zone: by lap position,
                // so the step from the last LED back to the first is like any other.
                (head - led.lap() * way).rem_euclid(1.0 / self.count)
            };
            let color = self.colors[led.zone as usize % self.colors.len()];
            *o = if behind < length {
                let k = 1.0 - behind / length;
                color.scale(k * k)
            } else {
                Color::BLACK
            };
        }
    }

    fn is_static(&self) -> bool {
        self.speed.is_zero()
    }

    fn goes_round(&self) -> bool {
        true
    }

    fn resume_from(&mut self, old: &mut dyn Effect) {
        if let Some(old) = same_kind::<Self>(old) {
            self.phase = old.phase;
            self.back = old.back;
            self.speed.resume(&old.speed);
        }
    }

    fn period(&self) -> Option<f64> {
        self.speed.lap().map(|lap| lap / f64::from(pace(self.bounce)))
    }

    fn clock(&self) -> Option<f64> {
        Some(self.phase)
    }

    fn set_clock(&mut self, clock: f64) {
        self.phase = clock;
    }

    fn as_any_mut(&mut self) -> Option<&mut dyn Any> {
        Some(self)
    }
}

struct Sweep {
    color: Color,
    speed: Knob,
    width: f32,
    tail: f32,
    bounce: bool,
    dir: (f32, f32),
    background: Color,
    phase: f64,
    /// It goes backwards (a speed below 0): the tail is on the other side.
    back: bool,
    /// The band fitted to the LEDs it crosses, and for which (see [`Band`]).
    band: Option<(Band, u64, usize, Option<Vec<bool>>)>,
}

impl Effect for Sweep {
    fn render(&mut self, ctx: &RenderContext<'_>, out: &mut [Color]) {
        let speed = self.speed.get(ctx.signals, ctx.dt);
        advance(&mut self.phase, speed * pace(self.bounce), ctx.clock_dt());
        if speed != 0.0 {
            self.back = speed < 0.0;
        }
        // Backwards is the same way seen in a mirror.
        let phase = if self.back { 1.0 - self.phase as f32 } else { self.phase as f32 };
        let sp = Space::of(ctx);
        let (lo, span) = sp.range(self.dir);
        let fits = |b: &(Band, u64, usize, Option<Vec<bool>>)| b.1 == ctx.layout_gen && b.2 == ctx.leds.len() && b.3.as_deref() == ctx.mask;
        if !self.band.as_ref().is_some_and(fits) {
            let lit = |i: usize| ctx.mask.is_none_or(|m| m.get(i).copied().unwrap_or(false));
            let gap = neighbour_gap(ctx.leds, lit, |led| (sp.project(led, self.dir) - lo) / span);
            self.band = Some((Band::fit(self.width, gap), ctx.layout_gen, ctx.leds.len(), ctx.mask.map(<[bool]>::to_vec)));
        }
        let band = self.band.as_ref().map_or(Band { width: self.width, peak: 1.0 }, |b| b.0);
        let width = band.width;
        // The band fades over its width in front, over the tail too behind it.
        let glow = width + self.tail;
        let center = phase * (1.0 + width + glow) - width;
        for (o, led) in shown_leds(ctx, out) {
            let pos = (sp.project(led, self.dir) - lo) / span;
            let (behind, ahead) = if self.bounce {
                (past(phase * 2.0, pos, 2.0), past(-phase * 2.0, pos, 2.0))
            } else {
                let behind = center - if self.back { 1.0 - pos } else { pos };
                if behind < 0.0 { (f32::INFINITY, -behind) } else { (behind, f32::INFINITY) }
            };
            let k = (1.0 - (behind / glow).min(ahead / width)).max(0.0) * band.peak;
            *o = self.background.lerp(self.color, k * k);
        }
    }

    fn is_static(&self) -> bool {
        self.speed.is_zero()
    }

    fn resume_from(&mut self, old: &mut dyn Effect) {
        if let Some(old) = same_kind::<Self>(old) {
            self.phase = old.phase;
            self.back = old.back;
            self.speed.resume(&old.speed);
        }
    }

    fn period(&self) -> Option<f64> {
        self.speed.lap().map(|lap| lap / f64::from(pace(self.bounce)))
    }

    fn clock(&self) -> Option<f64> {
        Some(self.phase)
    }

    fn set_clock(&mut self, clock: f64) {
        self.phase = clock;
    }

    fn as_any_mut(&mut self) -> Option<&mut dyn Any> {
        Some(self)
    }
}

/// Most LEDs a custom gauge order may list (a long strip of strips).
pub const MAX_ORDER_LEDS: usize = 4096;

/// The LED indices of a custom order, runs unrolled in turn, each LED once.
fn custom_order(runs: &[[u32; 2]]) -> Vec<u32> {
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for &[from, to] in runs {
        let span: Box<dyn Iterator<Item = u32>> = if from <= to { Box::new(from..=to) } else { Box::new((to..=from).rev()) };
        for i in span {
            if out.len() >= MAX_ORDER_LEDS {
                return out;
            }
            if seen.insert(i) {
                out.push(i);
            }
        }
    }
    out
}

/// Columns of drops across the canvas: about one for each column of keys of a
/// keyboard that takes a third of it.
const RAIN_COLUMNS: f32 = 64.0;
/// How far the drops of a column are apart at least, from the end of a tail to the next
/// drop, and how softly a drop's front comes up: fractions of the canvas.
const RAIN_GAP: f32 = 0.15;
const RAIN_FRONT: f32 = 0.03;

/// Drops in columns. Where they are follows from the clock alone: each column has its
/// own pace and is cut into stretches with one drop or none, somewhere in it.
struct Rain {
    colors: Vec<Color>,
    speed: Knob,
    amount: f32,
    length: f32,
    dir: (f32, f32),
    background: Color,
    /// How far the drops have come, an `f64` as in [`Plasma`].
    t: f64,
}

impl Effect for Rain {
    fn render(&mut self, ctx: &RenderContext<'_>, out: &mut [Color]) {
        self.t += f64::from(self.speed.get(ctx.signals, ctx.dt)) * f64::from(ctx.clock_dt());
        let across = (-self.dir.1, self.dir.0);
        let sp = Space::of(ctx);
        let ((down_lo, down), (side_lo, side)) = (sp.range(self.dir), sp.range(across));
        let stretch = self.length + RAIN_GAP;
        let last = self.colors.len() - 1;
        for (o, led) in shown_leds(ctx, out) {
            let column = ((sp.project(led, across) - side_lo) / side * RAIN_COLUMNS) as i32;
            let pace = 0.75 + 0.5 * random3(column, 0, 1);
            let way = self.t * f64::from(pace) + f64::from(random3(column, 0, 2)) * 8.0;
            // How many stretches have passed this LED, and how far the next one has.
            let passed = (way - f64::from((sp.project(led, self.dir) - down_lo) / down)) / f64::from(stretch);
            let nth = passed.floor();
            let (into, nth) = ((passed - nth) as f32 * stretch, nth as i64 as i32);
            let mut k = 0.0;
            if random3(column, nth, 3) < self.amount {
                let behind = into - RAIN_FRONT - random3(column, nth, 4) * (RAIN_GAP - RAIN_FRONT);
                k = if behind < 0.0 { 1.0 + behind / RAIN_FRONT } else { 1.0 - behind / self.length }.max(0.0);
            }
            let color = self.colors[((random3(column, nth, 5) * self.colors.len() as f32) as usize).min(last)];
            *o = self.background.lerp(color, k * k);
        }
    }

    fn is_static(&self) -> bool {
        self.speed.is_zero()
    }

    fn steady(&self) -> Option<f64> {
        self.speed.lap().map(|_| 0.0)
    }

    fn resume_from(&mut self, old: &mut dyn Effect) {
        if let Some(old) = same_kind::<Self>(old) {
            self.t = old.t;
            self.speed.resume(&old.speed);
        }
    }

    fn clock(&self) -> Option<f64> {
        Some(self.t)
    }

    fn set_clock(&mut self, clock: f64) {
        self.t = clock;
    }

    fn as_any_mut(&mut self) -> Option<&mut dyn Any> {
        Some(self)
    }
}

struct Gauge {
    value: Knob,
    palette: Palette,
    mode: GaugeMode,
    direction: GaugeDirection,
    /// The custom order's LED indices (`direction: custom`), in fill order.
    order: Vec<u32>,
    background: Color,
    /// For a bar across the LEDs: each LED's step along the bar and the number of
    /// steps, for the LEDs (and mask) they were worked out for.
    steps: Option<GaugeSteps>,
}

struct GaugeSteps {
    layout_gen: u64,
    len: usize,
    /// The LEDs lit when it was worked out (`None`: all): a layer's LEDs can change
    /// while the effect keeps running (see [`Effect::resume_from`]).
    mask: Option<Vec<bool>>,
    /// Per LED: its step (LEDs level with each other share one), 0 = first lit;
    /// `u32::MAX` for an LED that isn't part of the bar (a custom order without it).
    step: Vec<u32>,
    count: u32,
}

/// Marks an LED that isn't part of a custom order.
const NOT_IN_ORDER: u32 = u32::MAX;

impl GaugeSteps {
    /// LEDs closer than this along the bar (in canvas or device space, 0..=1) count
    /// as level with each other: a keyboard column, two LEDs of a light bar's width.
    const LEVEL: f32 = 0.004;

    /// Steps in the order picked on the device: every device the layer lights fills
    /// in `order`, its LEDs counted from 0 across its zones.
    fn custom(ctx: &RenderContext<'_>, order: &[u32]) -> Self {
        let lit = |i: usize| ctx.mask.is_none_or(|m| m.get(i).copied().unwrap_or(false));
        let place: std::collections::HashMap<u32, u32> =
            order.iter().enumerate().map(|(k, &led)| (led, k as u32)).collect();
        let mut step = vec![NOT_IN_ORDER; ctx.leds.len()];
        // A device's LEDs come together and in order: count them per device.
        let mut index_in_device = 0u32;
        let mut device = None;
        for (i, l) in ctx.leds.iter().enumerate() {
            if device != Some(l.device) {
                device = Some(l.device);
                index_in_device = 0;
            }
            if lit(i)
                && let Some(&k) = place.get(&index_in_device)
            {
                step[i] = k;
            }
            index_in_device += 1;
        }
        Self {
            layout_gen: ctx.layout_gen,
            len: ctx.leds.len(),
            mask: ctx.mask.map(<[bool]>::to_vec),
            step,
            count: (order.len() as u32).max(1),
        }
    }

    fn new(ctx: &RenderContext<'_>, direction: GaugeDirection) -> Self {
        let lit = |i: usize| ctx.mask.is_none_or(|m| m.get(i).copied().unwrap_or(false));
        let at = |l: &LedPoint| match direction {
            GaugeDirection::LeftToRight | GaugeDirection::Along | GaugeDirection::Custom => l.x,
            GaugeDirection::RightToLeft => 1.0 - l.x,
            GaugeDirection::TopToBottom => l.y,
            GaugeDirection::BottomToTop => 1.0 - l.y,
        };
        let mut order: Vec<(f32, usize)> = ctx
            .leds
            .iter()
            .enumerate()
            .filter(|&(i, _)| lit(i))
            .map(|(i, l)| (at(l), i))
            .collect();
        order.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut step = vec![0u32; ctx.leds.len()];
        let mut count = 0u32;
        let mut last = f32::NEG_INFINITY;
        for (pos, i) in order {
            if pos - last > Self::LEVEL {
                count += 1;
                last = pos;
            }
            step[i] = count.saturating_sub(1);
        }
        Self {
            layout_gen: ctx.layout_gen,
            len: ctx.leds.len(),
            mask: ctx.mask.map(<[bool]>::to_vec),
            step,
            count: count.max(1),
        }
    }

    fn fits(&self, ctx: &RenderContext<'_>) -> bool {
        self.layout_gen == ctx.layout_gen && self.len == ctx.leds.len() && self.mask.as_deref() == ctx.mask
    }
}

impl Effect for Gauge {
    fn render(&mut self, ctx: &RenderContext<'_>, out: &mut [Color]) {
        let v = self.value.get(ctx.signals, ctx.dt).clamp(0.0, 1.0);
        match (self.mode, self.direction) {
            (GaugeMode::Color, _) => out.fill(self.palette.sample(v)),
            (GaugeMode::Fill, GaugeDirection::Along) => {
                for (o, led) in out.iter_mut().zip(ctx.leds) {
                    let n = led.zone_len.max(1) as f32;
                    // How much of this LED is "filled": soft edge one LED wide.
                    let fill = (v * n - led.index as f32).clamp(0.0, 1.0);
                    *o = self.background.lerp(self.palette.sample(led.u()), fill);
                }
            }
            (GaugeMode::Fill, direction) => {
                if !self.steps.as_ref().is_some_and(|s| s.fits(ctx)) {
                    self.steps = Some(if direction == GaugeDirection::Custom && !self.order.is_empty() {
                        GaugeSteps::custom(ctx, &self.order)
                    } else {
                        GaugeSteps::new(ctx, direction)
                    });
                }
                let Some(steps) = &self.steps else { return };
                // One step (a flat strip filled bottom to top): the colour at the value.
                if steps.count == 1 {
                    let colour = self.palette.sample(v);
                    for (o, &k) in out.iter_mut().zip(&steps.step) {
                        *o = if k == NOT_IN_ORDER { Color::TRANSPARENT } else { colour };
                    }
                    return;
                }
                let n = steps.count as f32;
                let last = (steps.count - 1).max(1) as f32;
                for (o, &k) in out.iter_mut().zip(&steps.step) {
                    if k == NOT_IN_ORDER {
                        *o = Color::TRANSPARENT;
                        continue;
                    }
                    // The same soft edge, one step wide, coloured along the bar.
                    let fill = (v * n - k as f32).clamp(0.0, 1.0);
                    *o = self.background.lerp(self.palette.sample(k as f32 / last), fill);
                }
            }
        }
    }

    /// It moves only when its value does.
    fn is_static(&self) -> bool {
        true
    }

    fn glides(&self) -> bool {
        self.value.live.glides()
    }

    fn goes_round(&self) -> bool {
        self.mode == GaugeMode::Fill && self.direction == GaugeDirection::Along
    }

    fn resume_from(&mut self, old: &mut dyn Effect) {
        if let Some(old) = same_kind::<Self>(old) {
            self.value.resume(&old.value);
        }
    }

    fn as_any_mut(&mut self) -> Option<&mut dyn Any> {
        Some(self)
    }
}

/// UI description of an effect parameter.
#[derive(Clone, Debug, Serialize)]
pub struct ParamInfo {
    pub key: &'static str,
    pub label: &'static str,
    pub kind: ParamKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max: Option<f32>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<&'static str>,
    /// Words for `options`, in the same order (`"Straight"` for `"straight"`).
    /// Empty when the options need none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub option_labels: Vec<&'static str>,
    /// Words for points along a number's range, from `min` to `max`: the setting
    /// reads as the nearest one (`[[0, "Crisp"], [1, "Blended"]]`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub marks: Vec<(f32, &'static str)>,
    /// Shown only while another setting of the effect has one of some values.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shown_if: Option<ShownIf>,
    pub help: &'static str,
    /// How the website shows the value, in words rather than numbers (see
    /// [`ParamShow`]); `None` for a plain field. Set by
    /// [`crate::effect_words::dress`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub show: Option<ParamShow>,
    /// The unit shown after the value ("s", "°", "×"), not in the label.
    #[serde(skip_serializing_if = "str::is_empty")]
    pub unit: &'static str,
    /// A whole number.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub int: bool,
    /// A setting few people change: the website keeps it under "More".
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub advanced: bool,
}

/// How the website shows a number in words (see [`ParamInfo::show`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ParamShow {
    /// A speed: a slider from Still to Fast with a word for its value; a range
    /// below zero adds a Reverse switch for the negative speeds.
    Speed,
    /// An angle in degrees: arrows (left to right, down and the like), with
    /// any other angle under "Custom angle".
    Direction,
    /// A share from 0 to 1, shown as a percentage.
    Percent,
    /// Milliseconds, shown in seconds.
    Seconds,
}

/// When a parameter matters: while the setting `key` has one of `values`.
#[derive(Clone, Debug, Serialize)]
pub struct ShownIf {
    pub key: &'static str,
    pub values: Vec<&'static str>,
}

impl ParamInfo {
    fn labelled(self, options: &[&'static str], labels: &[&'static str]) -> Self {
        Self { options: options.to_vec(), option_labels: labels.to_vec(), ..self }
    }

    fn marks(self, marks: &[(f32, &'static str)]) -> Self {
        Self { marks: marks.to_vec(), ..self }
    }

    pub(crate) fn shown_if(self, key: &'static str, values: &[&'static str]) -> Self {
        Self { shown_if: Some(ShownIf { key, values: values.to_vec() }), ..self }
    }
}

/// Which input widget a parameter needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ParamKind {
    /// One `"#rrggbb"` colour.
    Color,
    /// A list of colours.
    Colors,
    /// A plain number.
    Number,
    /// A number or a signal binding ([`Param`]).
    Bindable,
    /// A [`PaletteSpec`]: preset name or stops.
    Palette,
    /// One of `options`.
    Choice,
    /// `true` or `false`.
    Bool,
    /// A screen index from `GET /api/screens`.
    Monitor,
    /// A list of [`EdgeMapEntry`](crate::screen::EdgeMapEntry): LED ranges along monitor edges.
    EdgeMap,
    /// A list of `[from, to]` LED runs in order, picked on a device's LEDs (a
    /// gauge's custom fill order).
    LedOrder,
    /// Where an audio effect's sound comes from: absent for the global choice
    /// (the Audio page), or an [`AudioSourceRef`](crate::audio::AudioSourceRef)
    /// from `GET /api/audio/devices`.
    AudioSource,
}

/// UI description of an effect type.
#[derive(Clone, Debug, Serialize)]
pub struct EffectInfo {
    /// The `type` value in [`EffectSpec`].
    pub kind: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub params: Vec<ParamInfo>,
    /// A complete spec with default values, used when adding the effect.
    pub example: EffectSpec,
    /// Kept for layers saved with it, which load, look and edit as before, but no
    /// longer offered for new ones: another effect does the same (Gradient: a
    /// still or slow Rainbow wave with the palette).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub retired: bool,
}

pub(crate) fn info(
    key: &'static str,
    label: &'static str,
    kind: ParamKind,
    range: Option<(f32, f32)>,
    help: &'static str,
) -> ParamInfo {
    ParamInfo {
        key,
        label,
        kind,
        min: range.map(|r| r.0),
        max: range.map(|r| r.1),
        options: Vec::new(),
        option_labels: Vec::new(),
        marks: Vec::new(),
        shown_if: None,
        help,
        show: None,
        unit: "",
        int: false,
        advanced: false,
    }
}

/// [`catalog`] with the words the website shows for each setting: how it shows
/// the value, units, words for choices, the settings kept under "More" (see
/// [`crate::effect_words`]).
pub fn catalog_described() -> Vec<EffectInfo> {
    let mut all = catalog();
    crate::effect_words::dress(&mut all);
    all
}

/// Every effect type with its parameters, for building editors.
pub fn catalog() -> Vec<EffectInfo> {
    use ParamKind::*;
    let palette = || info("palette", "Palette", Palette, None, "Preset name or colour stops");
    let speed = |range| info("speed", "Speed", Bindable, Some(range), "Cycles per second; negative reverses");
    let angle = || info("angle", "Direction", Number, Some((0.0, 360.0)), "Degrees, 0 = left to right");
    let background = || info("background", "Background", Color, None, "Colour behind the effect");
    vec![
        EffectInfo {
            kind: "solid",
            retired: false,
            name: "Solid colour",
            description: "One colour everywhere.",
            params: vec![info("color", "Colour", Color, None, "")],
            example: EffectSpec::Solid {
                color: Rgb::new(255, 120, 0),
            },
        },
        EffectInfo {
            kind: "rainbow_wave",
            retired: false,
            name: "Rainbow wave",
            description: "A rainbow or a palette flowing across every device.",
            params: vec![
                speed((-2.0, 2.0)),
                info("shape", "Shape", Choice, None, "Straight bands, a spiral round a point, or rings out of a point")
                    .labelled(&["straight", "spiral", "radial"], &["Straight", "Spiral", "Rings"]),
                info("scale", "Waves across canvas", Number, Some((0.1, 4.0)), "How many times the colours come round across the setup")
                    .marks(&[(0.1, "One wide wave"), (0.5, "Once across"), (1.0, "One wave"), (2.0, "Two"), (4.0, "Many narrow")]),
                ParamInfo { help: "Degrees, 0 = left to right; turns a spiral", ..angle() }.shown_if("shape", &["straight", "spiral"]),
                info("center_x", "Centre across", Number, Some((0.0, 1.0)), "Where the spiral or rings start, 0 = left edge")
                    .shown_if("shape", &["spiral", "radial"]),
                info("center_y", "Centre down", Number, Some((0.0, 1.0)), "0 = top edge").shown_if("shape", &["spiral", "radial"]),
                palette(),
                info("softness", "Softness", Number, Some((0.0, 1.0)), "Colours flowing into each other, or bands with edges")
                    .marks(&[(0.0, "Hard bands"), (0.5, "Soft bands"), (1.0, "Flowing")]),
                info("flow", "Flow", Number, Some((0.0, 1.0)), "Even bands, or edges that ripple and bleed like watercolour")
                    .marks(&[(0.0, "Even"), (0.5, "Like watercolour"), (1.0, "Wandering")]),
                info("saturation", "Saturation", Number, Some((0.0, 1.0)), "").marks(&[(0.0, "White"), (0.5, "Pastel"), (1.0, "Full colour")]),
            ],
            example: EffectSpec::rainbow_wave(p(0.25)),
        },
        EffectInfo {
            kind: "watercolour",
            retired: false,
            name: "Watercolour",
            description: "Soft blotches of colour drifting into each other.",
            params: vec![
                palette(),
                speed((0.0, 1.0)),
                info("size", "Blotch size", Number, Some((0.2, 4.0)), "1 fits about two blotches across the setup")
                    .marks(&[(0.2, "Fine"), (1.0, "Medium"), (4.0, "Large")]),
                info("softness", "Softness", Number, Some((0.0, 1.0)), "Crisp blotches with darker edges, or colours fully blended")
                    .marks(&[(0.0, "Crisp"), (0.6, "Soft"), (1.0, "Blended")]),
                info("saturation", "Saturation", Number, Some((0.0, 1.0)), "").marks(&[(0.0, "White"), (0.5, "Pastel"), (1.0, "Full colour")]),
            ],
            example: EffectSpec::Watercolour {
                palette: d_watercolour(),
                speed: d_drift(),
                size: 1.0,
                softness: d_soft(),
                saturation: 1.0,
            },
        },
        EffectInfo {
            kind: "gradient",
            retired: true,
            name: "Gradient",
            description: "A palette laid across the canvas, optionally scrolling.",
            params: vec![
                palette(),
                angle(),
                speed((-2.0, 2.0)),
                info("scale", "Repeats", Number, Some((0.1, 4.0)), ""),
            ],
            example: EffectSpec::Gradient {
                palette: PaletteSpec::preset("sunset"),
                angle: 0.0,
                speed: p(0.05),
                scale: 1.0,
            },
        },
        EffectInfo {
            kind: "spectrum_cycle",
            retired: false,
            name: "Spectrum cycle",
            description: "Everything fades through the colour wheel together.",
            params: vec![
                speed((-1.0, 1.0)),
                info("saturation", "Saturation", Number, Some((0.0, 1.0)), ""),
            ],
            example: EffectSpec::SpectrumCycle {
                speed: p(0.1),
                saturation: 1.0,
            },
        },
        EffectInfo {
            kind: "breathing",
            retired: false,
            name: "Breathing",
            description: "Slow fade in and out, stepping through the colours.",
            params: vec![
                info("colors", "Colours", Colors, None, ""),
                info("period", "Seconds per breath", Bindable, Some((0.5, 20.0)), ""),
                info("min", "Lowest brightness", Number, Some((0.0, 1.0)), ""),
            ],
            example: EffectSpec::Breathing {
                colors: d_breath(),
                period: d_period(),
                min: 0.0,
            },
        },
        EffectInfo {
            kind: "plasma",
            retired: false,
            name: "Plasma",
            description: "Smooth flowing noise through a palette.",
            params: vec![
                palette(),
                speed((0.0, 2.0)),
                info("scale", "Detail", Number, Some((0.2, 4.0)), ""),
            ],
            example: EffectSpec::Plasma {
                palette: d_party(),
                speed: p(0.25),
                scale: 1.0,
            },
        },
        EffectInfo {
            kind: "fire",
            retired: false,
            name: "Fire",
            description: "Flames rising from the bottom of the canvas.",
            params: vec![
                palette(),
                info("intensity", "Intensity", Bindable, Some((0.0, 2.0)), "Bind to GPU power for a load-reactive fire"),
                speed((0.0, 3.0)),
            ],
            example: EffectSpec::Fire {
                palette: d_fire(),
                intensity: p(1.0),
                speed: p(1.0),
            },
        },
        EffectInfo {
            kind: "twinkle",
            retired: false,
            name: "Twinkle",
            description: "Random sparkles fading out.",
            params: vec![
                info("colors", "Colours (empty = random)", Colors, None, ""),
                info("density", "Sparkles per LED per second", Number, Some((0.0, 2.0)), ""),
                info("fade", "Fade time (s)", Number, Some((0.05, 5.0)), ""),
                background(),
            ],
            example: EffectSpec::Twinkle {
                colors: Vec::new(),
                density: 0.15,
                fade: 0.8,
                background: Rgb::BLACK,
            },
        },
        EffectInfo {
            kind: "chase",
            retired: false,
            name: "Chase",
            description: "A comet running along every zone, fan ring or strip.",
            params: vec![
                info("colors", "Colours (per zone)", Colors, None, ""),
                speed((-3.0, 3.0)),
                info("length", "Tail length", Number, Some((0.05, 1.0)), ""),
                ParamInfo { int: true, ..info("count", "How many", Number, Some((1.0, MAX_CHASERS)), "") },
                info("bounce", "There and back", Bool, None, ""),
            ],
            example: EffectSpec::Chase {
                colors: d_chase(),
                speed: p(0.5),
                length: 0.35,
                count: 1.0,
                bounce: false,
            },
        },
        EffectInfo {
            kind: "sweep",
            retired: false,
            name: "Sweep",
            description: "A band of light sweeping across the canvas.",
            params: vec![
                info("color", "Colour", Color, None, ""),
                speed((-2.0, 2.0)),
                info("width", "Width", Number, Some((0.02, 1.0)), ""),
                info("tail", "Tail", Number, Some((0.0, 1.0)), "The glow it leaves behind"),
                angle(),
                info("bounce", "There and back", Bool, None, ""),
                background(),
            ],
            example: EffectSpec::Sweep {
                color: Rgb::new(0, 200, 255),
                speed: p(0.3),
                width: 0.15,
                angle: 0.0,
                background: Rgb::BLACK,
                tail: 0.0,
                bounce: false,
            },
        },
        EffectInfo {
            kind: "rain",
            retired: false,
            name: "Rain",
            description: "Drops falling across your setup, each with a tail.",
            params: vec![
                info("colors", "Colours", Colors, None, ""),
                info("amount", "How much", Number, Some((0.0, 1.0)), "")
                    .marks(&[(0.1, "A few drops"), (0.35, "Light rain"), (0.6, "Rain"), (1.0, "Downpour")]),
                speed((0.0, 2.0)),
                info("length", "Tail length", Number, Some((0.05, 1.0)), ""),
                angle(),
                background(),
            ],
            example: EffectSpec::Rain {
                colors: d_rain(),
                speed: d_fall(),
                amount: 0.5,
                length: d_drop(),
                angle: d_down(),
                background: Rgb::BLACK,
            },
        },
        EffectInfo {
            kind: "gauge",
            retired: false,
            name: "Gauge",
            description: "A live value from a sensor or game, as a bar or a colour.",
            params: vec![
                info(
                    "value",
                    "Value",
                    Bindable,
                    Some((0.0, 1.0)),
                    "Bind to a sensor or a game value, e.g. GPU temperature 30-90 °C or War Thunder's fuel",
                ),
                palette(),
                ParamInfo {
                    options: vec!["fill", "color"],
                    ..info("mode", "Mode", Choice, None, "")
                },
                ParamInfo {
                    options: vec!["along", "left_to_right", "right_to_left", "bottom_to_top", "top_to_bottom", "custom"],
                    ..info(
                        "direction",
                        "Direction",
                        Choice,
                        None,
                        "Along each zone: every zone fills from its first LED. Left to right and the others: one bar across all LEDs of this layer. Custom order: as you pick them on the device.",
                    )
                },
                info(
                    "order",
                    "Fill order",
                    LedOrder,
                    None,
                    "With Custom order: click the LEDs in the order the bar fills them",
                ),
                background(),
            ],
            example: EffectSpec::Gauge {
                value: Param::Bound(crate::param::Binding {
                    signal: "gpu.temp".into(),
                    input: [30.0, 90.0],
                    output: [0.0, 1.0],
                    smoothing: 1.0,
                    fallback: None,
                    ..Default::default()
                }),
                palette: d_heat(),
                mode: GaugeMode::Fill,
                direction: GaugeDirection::Along,
                order: Vec::new(),
                background: Rgb::BLACK,
            },
        },
        EffectInfo {
            kind: "screen_ambience",
            retired: false,
            name: "Screen ambience",
            description: "LEDs behind a monitor take the colour of its edge.",
            params: vec![
                info("screen", "Screen", Monitor, None, "The monitor to follow"),
                info("map", "LED map", EdgeMap, None, "Which LEDs sit along which screen edge"),
                ParamInfo {
                    options: vec!["canvas", "off"],
                    ..info(
                        "unmapped",
                        "Unmapped LEDs",
                        Choice,
                        None,
                        "From the screen: the screen's colour at the LED's place on the canvas. Leave to the layers below: this layer leaves them out.",
                    )
                },
                info("depth", "Sample depth", Number, Some((0.02, 0.5)), "How far into the picture each LED looks"),
                info("smoothing_ms", "Smoothing (ms)", Number, Some((0.0, 1000.0)), "Higher is calmer, lower reacts faster"),
                info("saturation", "Saturation", Number, Some((0.0, 2.0)), "1 = as on screen"),
                info("letterbox", "Skip black bars", Bool, None, "Ignore letterbox and pillarbox bars"),
                info(
                    "hold_ms",
                    "Hold on black (ms)",
                    Number,
                    Some((0.0, 10000.0)),
                    "Keep the last colours this long when capture stops, or the picture goes black outside a game",
                ),
                info("fade_ms", "Then fade out (ms)", Number, Some((0.0, 20000.0)), "Fade time after the hold"),
            ],
            example: EffectSpec::ScreenAmbience(ScreenAmbienceSpec::default()),
        },
        crate::audio::catalog_entry(),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn leds(n: usize) -> Vec<LedPoint> {
        (0..n)
            .map(|i| LedPoint {
                x: i as f32 / n as f32,
                y: 0.5,
                device: 0,
                zone: 0,
                index: i as u16,
                zone_len: n as u16,
            })
            .collect()
    }

    fn run(spec: &EffectSpec, frames: usize, signals: &SignalBus) -> Vec<Color> {
        let l = leds(20);
        let mut e = build(spec).unwrap();
        let mut out = vec![Color::TRANSPARENT; l.len()];
        for f in 0..frames {
            let ctx = RenderContext::new(f as f64 / 60.0, 1.0 / 60.0, signals, &l);
            e.render(&ctx, &mut out);
        }
        out
    }

    #[test]
    fn every_catalog_example_builds_renders_and_round_trips() {
        let bus = SignalBus::new();
        for info in catalog() {
            let json = serde_json::to_string(&info.example).unwrap();
            assert!(json.contains(&format!("\"type\":\"{}\"", info.kind)), "{json}");
            let back: EffectSpec = serde_json::from_str(&json).unwrap();
            assert_eq!(back, info.example);
            let out = run(&info.example, 120, &bus);
            assert!(
                out.iter().all(|c| c.r.is_finite() && c.g.is_finite() && c.b.is_finite()),
                "{} produced non-finite colours",
                info.kind
            );
        }
    }

    /// The biggest change of an 8-bit channel from one frame to the next over
    /// six one-second breaths of `colors` at lowest brightness `min`.
    fn breath_steps(colors: &[Rgb], min: f32) -> (u8, Vec<Color>) {
        let spec = EffectSpec::Breathing { colors: colors.to_vec(), period: Param::Const(1.0), min };
        let l = leds(1);
        let mut e = build(&spec).unwrap();
        let bus = SignalBus::new();
        let mut out = vec![Color::TRANSPARENT; 1];
        let mut shown = Vec::new();
        for f in 0..360 {
            e.render(&RenderContext::new(f as f64 / 60.0, 1.0 / 60.0, &bus, &l), &mut out);
            shown.push(out[0]);
        }
        let step = shown
            .windows(2)
            .map(|w| {
                let (a, b) = (w[0].to_rgb8(), w[1].to_rgb8());
                a.r.abs_diff(b.r).max(a.g.abs_diff(b.g)).max(a.b.abs_diff(b.b))
            })
            .max()
            .unwrap();
        (step, shown)
    }

    #[test]
    fn a_breath_that_never_goes_dark_fades_between_its_colours() {
        let three = [Rgb::new(255, 0, 0), Rgb::new(0, 255, 0), Rgb::new(0, 0, 255)];
        let (step, _) = breath_steps(&three, 0.3);
        // About as much as one colour breathing alone (10); it jumped by 77.
        assert!(step <= 16, "a jump of {step}");
        // Going dark, it is as it was: the colour changes in the dark.
        let (_, shown) = breath_steps(&three, 0.0);
        for (f, c) in shown.iter().enumerate() {
            let want = Color::from_rgb8(three[(f / 60) % 3]);
            let lit = [c.r, c.g, c.b].iter().filter(|v| **v > 0.0).count();
            assert!(lit <= 1 && (c.r > 0.0) <= (want.r > 0.0) && (c.g > 0.0) <= (want.g > 0.0), "frame {f}: {c:?}");
        }
    }

    #[test]
    fn plasma_and_watercolour_walk_every_palette_without_a_hard_edge() {
        for name in crate::palette::PRESETS {
            let palette = Palette::from_spec(&PaletteSpec::preset(name)).unwrap();
            let round = comes_round(&palette);
            // Past the ends too, where the palette starts again.
            let walk: Vec<Rgb> = (-200..=400).map(|i| palette_walk(&palette, round, i as f32 * 0.01).to_rgb8()).collect();
            let step = |a: Rgb, b: Rgb| a.r.abs_diff(b.r).max(a.g.abs_diff(b.g)).max(a.b.abs_diff(b.b));
            // A palette may have a steeper step of its own (a channel leaving 0 in
            // sRGB): the walk adds none, where the ends meet least of all.
            let own = (0..100)
                .map(|i| step(palette.sample(i as f32 * 0.01).to_rgb8(), palette.sample((i + 1) as f32 * 0.01).to_rgb8()))
                .max()
                .unwrap();
            for w in walk.windows(2) {
                assert!(step(w[0], w[1]) <= own.max(60), "{name}: {:?} next to {:?}", w[0], w[1]);
            }
        }
    }

    #[test]
    fn rings_stay_round_on_a_wide_device() {
        let at = |x: f32, y: f32| LedPoint { x, y, device: 0, zone: 0, index: 0, zone_len: 1 };
        // As far from the centre on a device three times as wide as high.
        let l = [at(0.65, 0.5), at(0.5, 0.95)];
        let bus = SignalBus::new();
        for shape in ["radial", "spiral"] {
            let json = format!(r#"{{"type":"rainbow_wave","shape":"{shape}","speed":0.2,"palette":"ocean"}}"#);
            let colours = |aspect: f32| {
                let mut e = build(&serde_json::from_str(&json).unwrap()).unwrap();
                let mut out = vec![Color::TRANSPARENT; 2];
                e.render(&RenderContext { aspect, ..RenderContext::new(0.0, 1.0 / 60.0, &bus, &l) }, &mut out);
                (out[0].to_rgb8(), out[1].to_rgb8())
            };
            let (a, b) = colours(3.0);
            if shape == "radial" {
                assert_eq!(a, b, "{shape}");
            }
            let (c, d) = colours(1.0);
            assert_ne!(c, d, "{shape}: stretched in a square");
            assert!(shape == "spiral" || a != c, "{shape}");
        }
        // Positions stay 0 to 1: left to right is the same at any aspect.
        let line: Vec<LedPoint> = (0..5).map(|i| at(i as f32 / 4.0, 0.2)).collect();
        let json = r#"{"type":"rainbow_wave","speed":0,"palette":"ocean"}"#;
        let render = |aspect: f32| {
            let mut e = build(&serde_json::from_str(json).unwrap()).unwrap();
            let mut out = vec![Color::TRANSPARENT; 5];
            e.render(&RenderContext { aspect, ..RenderContext::new(0.0, 1.0 / 60.0, &bus, &line) }, &mut out);
            out
        };
        assert_eq!(render(3.0), render(1.0));
    }

    #[test]
    fn a_narrow_sweep_never_falls_between_the_leds() {
        // Eight LEDs a seventh apart, a band a fiftieth wide.
        let l: Vec<LedPoint> = (0..8u16)
            .map(|index| LedPoint { x: f32::from(index) / 7.0, y: 0.5, device: 0, zone: 0, index, zone_len: 8 })
            .collect();
        let spec: EffectSpec = serde_json::from_str(r##"{"type":"sweep","color":"#ffffff","background":"#000000","width":0.02,"tail":0,"speed":0.5}"##).unwrap();
        let mut e = build(&spec).unwrap();
        let mut out = vec![Color::TRANSPARENT; l.len()];
        let signals = SignalBus::new();
        let (mut dark, mut light) = (0, 0.0);
        for f in 0..240 {
            let ctx = RenderContext::new(f as f64 / 60.0, 1.0 / 60.0, &signals, &l);
            e.render(&ctx, &mut out);
            let most = out.iter().map(|c| c.r).fold(0.0, f32::max);
            // On its way over the LEDs (not before the first or after the last).
            if (8..=112).contains(&(f % 120)) {
                dark += usize::from(most < 0.01);
            }
            light += out.iter().map(|c| c.r).sum::<f32>();
        }
        assert_eq!(dark, 0, "the band fell between the LEDs");
        assert!(light / 240.0 < 0.5, "and is dimmer for being wider: {light}");
    }

    #[test]
    fn a_gauge_with_one_step_shows_the_colour_at_its_value() {
        // A flat strip filled bottom to top has one step.
        let spec: EffectSpec = serde_json::from_str(r#"{"type":"gauge","value":0.62,"palette":"heat","direction":"bottom_to_top"}"#).unwrap();
        let out = run(&spec, 1, &SignalBus::new());
        let EffectSpec::Gauge { palette, .. } = &spec else { unreachable!() };
        let want = Palette::from_spec(palette).unwrap().sample(0.62).to_rgb8();
        assert!(out.iter().all(|c| c.to_rgb8() == want), "{:?} for {want:?}", out[0].to_rgb8());
    }

    #[test]
    fn minimal_json_uses_defaults() {
        let spec: EffectSpec = serde_json::from_str(r#"{"type":"rainbow_wave"}"#).unwrap();
        assert!(matches!(spec, EffectSpec::RainbowWave { scale, .. } if scale == 1.0));
        let spec: EffectSpec = serde_json::from_str(r#"{"type":"fire"}"#).unwrap();
        assert!(build(&spec).is_ok());
    }

    #[test]
    fn gauge_follows_bound_signal() {
        let spec: EffectSpec = serde_json::from_str(
            r##"{"type":"gauge","value":{"signal":"x"},"palette":[{"pos":0,"color":"#ffffff"},{"pos":1,"color":"#ffffff"}]}"##,
        )
        .unwrap();
        let mut bus = SignalBus::new();
        bus.set("x", 0.5);
        let out = run(&spec, 1, &bus);
        assert!(out[0].r > 0.9, "start of the bar is lit");
        assert!(out[19].r < 0.01, "end of the bar is dark");
    }

    #[test]
    fn a_gauge_bar_spans_only_the_lit_leds_by_position() {
        // A keyboard of two rows of four keys, LEDs in row order; the layer lights
        // the bottom row only (LEDs 4..8), whose keys sit right to left in LED order.
        let mut l = Vec::new();
        for (row, y) in [(0u16, 0.2f32), (1, 0.8)] {
            for k in 0..4u16 {
                let x = if row == 0 { 0.1 + 0.25 * f32::from(k) } else { 0.85 - 0.25 * f32::from(k) };
                l.push(LedPoint { x, y, device: 0, zone: 0, index: row * 4 + k, zone_len: 8 });
            }
        }
        let mask = [false, false, false, false, true, true, true, true];
        let spec: EffectSpec = serde_json::from_str(
            r##"{"type":"gauge","value":{"signal":"fuel"},"direction":"left_to_right",
                "palette":[{"pos":0,"color":"#ffffff"},{"pos":1,"color":"#ffffff"}]}"##,
        )
        .unwrap();
        let mut e = build(&spec).unwrap();
        let mut bus = SignalBus::new();
        bus.set("fuel", 0.5);
        let mut out = vec![Color::TRANSPARENT; l.len()];
        let ctx = RenderContext { mask: Some(&mask), ..RenderContext::new(0.0, 1.0 / 60.0, &bus, &l) };
        e.render(&ctx, &mut out);
        let lit: Vec<bool> = out.iter().map(|c| c.r > 0.5).collect();
        // Half of the row from the left: the keys at x 0.10 and 0.35 (LEDs 7 and 6).
        assert_eq!(lit[4..], [false, false, true, true], "{out:?}");
        // Bottom to top over both rows: half lights the bottom row.
        let spec = EffectSpec::Gauge {
            value: Param::Const(0.5),
            palette: PaletteSpec::preset("heat"),
            mode: GaugeMode::Fill,
            direction: GaugeDirection::BottomToTop,
            order: Vec::new(),
            background: Rgb::BLACK,
        };
        let mut e = build(&spec).unwrap();
        let ctx = RenderContext::new(0.0, 1.0 / 60.0, &bus, &l);
        e.render(&ctx, &mut out);
        assert!(out[..4].iter().all(|c| c.r + c.g + c.b < 0.01), "top row dark: {out:?}");
        assert!(out[4..].iter().all(|c| c.r + c.g + c.b > 0.01), "bottom row lit: {out:?}");
    }

    #[test]
    fn a_custom_order_fills_the_leds_as_picked_on_every_device() {
        // Two devices of four LEDs each; the order: LED 3, then 0 to 1, then 2.
        let l: Vec<LedPoint> = (0..8u16)
            .map(|i| LedPoint { x: f32::from(i % 4) / 4.0, y: 0.5, device: i / 4, zone: 0, index: i % 4, zone_len: 4 })
            .collect();
        let spec: EffectSpec = serde_json::from_str(
            r##"{"type":"gauge","value":{"signal":"v"},"direction":"custom","order":[[3,3],[0,1]],
                "palette":[{"pos":0,"color":"#ffffff"},{"pos":1,"color":"#ffffff"}]}"##,
        )
        .unwrap();
        let mut e = build(&spec).unwrap();
        let mut bus = SignalBus::new();
        let mut out = vec![Color::TRANSPARENT; l.len()];
        let mut lit = |v: f32, e: &mut Box<dyn Effect>, out: &mut Vec<Color>| -> Vec<char> {
            bus.set("v", v);
            let ctx = RenderContext::new(0.0, 1.0 / 60.0, &bus, &l);
            e.render(&ctx, out);
            out.iter()
                .map(|c| if c.a < 0.01 { '-' } else if c.r > 0.5 { '#' } else { '.' })
                .collect()
        };
        // A third (one of three LEDs): LED 3 of each device; LED 2 isn't in the order.
        assert_eq!(lit(1.0 / 3.0, &mut e, &mut out).iter().collect::<String>(), "..-#..-#");
        // Two thirds: LED 3 and LED 0.
        assert_eq!(lit(2.0 / 3.0, &mut e, &mut out).iter().collect::<String>(), "#.-##.-#");
        assert_eq!(lit(1.0, &mut e, &mut out).iter().collect::<String>(), "##-###-#");
        // Runs backwards, and each LED once.
        assert_eq!(custom_order(&[[2, 0], [1, 4]]), [2, 1, 0, 3, 4]);
        // Without an order, custom fills left to right.
        let plain: EffectSpec = serde_json::from_str(r##"{"type":"gauge","value":0.5,"direction":"custom"}"##).unwrap();
        assert!(build(&plain).is_ok());
    }

    #[test]
    fn a_chase_laps_a_ring_evenly() {
        // A fan ring of 8: the head passes each LED once a lap and goes from the
        // last LED to the first in one step; the two are never lit together.
        let ring: Vec<LedPoint> = (0..8u16)
            .map(|i| {
                let a = std::f32::consts::TAU * f32::from(i) / 8.0;
                LedPoint { x: 0.5 + 0.45 * a.sin(), y: 0.5 - 0.45 * a.cos(), device: 0, zone: 0, index: i, zone_len: 8 }
            })
            .collect();
        let spec = EffectSpec::Chase { colors: vec![Rgb::WHITE], speed: p(1.0), length: 0.05, count: 1.0, bounce: false };
        let mut e = build(&spec).unwrap();
        let bus = SignalBus::new();
        let mut out = vec![Color::TRANSPARENT; 8];
        for k in 0..16 {
            // One frame at the start, then an eighth of a lap per frame.
            let dt = if k == 0 { 0.0 } else { 1.0 / 8.0 };
            e.render(&RenderContext::new(0.0, dt, &bus, &ring), &mut out);
            let lit: Vec<usize> = (0..8).filter(|&i| out[i].r > 0.5).collect();
            assert_eq!(lit, vec![k % 8], "an eighth of a lap times {k}: {out:?}");
        }
        assert_eq!((ring[7].u(), ring[7].lap()), (1.0, 0.875), "u ends at 1, a lap one step short");
    }

    /// How much the output moves from frame to frame at 60 fps: the mean absolute
    /// change over the LEDs, for `frames` frames, after the effect's clock is moved
    /// on to `start` seconds (at speed 1).
    fn motion(spec: &EffectSpec, start: f32, frames: usize) -> Vec<f32> {
        let l = leds(20);
        let bus = SignalBus::new();
        let mut e = build(spec).unwrap();
        let mut out = vec![Color::TRANSPARENT; l.len()];
        e.render(&RenderContext::new(0.0, start, &bus, &l), &mut out);
        let mut moved = Vec::new();
        for _ in 0..frames {
            let before = out.clone();
            e.render(&RenderContext::new(0.0, 1.0 / 60.0, &bus, &l), &mut out);
            let d: f32 = out.iter().zip(&before).map(|(a, b)| (a.r - b.r).abs() + (a.g - b.g).abs() + (a.b - b.b).abs()).sum();
            moved.push(d / l.len() as f32);
        }
        moved
    }

    #[test]
    fn plasma_and_fire_stay_smooth_after_days() {
        let plasma = EffectSpec::Plasma { palette: d_party(), speed: p(1.0), scale: 1.0 };
        let fire = EffectSpec::Fire { palette: d_fire(), intensity: p(1.0), speed: p(1.0) };
        for spec in [plasma, fire] {
            let mean = |v: &[f32]| v.iter().sum::<f32>() / v.len() as f32;
            let early = motion(&spec, 10.0, 60);
            // Eleven and a half days later (the clocks used to be f32s, which by then
            // only move in steps of 1/16: still for several frames, then a jump).
            let late = motion(&spec, 1.0e6, 60);
            for (when, steps) in [("at 10 s", &early), ("at 1e6 s", &late)] {
                let m = mean(steps);
                assert!(
                    steps.iter().all(|&d| d > 0.05 * m && d < 4.0 * m),
                    "{spec:?} {when}: every frame moves a little, none jumps: {steps:?}"
                );
            }
            let ratio = mean(&late) / mean(&early);
            assert!((0.25..4.0).contains(&ratio), "{spec:?}: as lively late as early ({ratio})");
        }
    }

    /// A still gradient shown once along a strip: the LED at the very end (layouts
    /// put the last LED of a row at exactly 1) shows the palette's last colour,
    /// not its first again.
    #[test]
    fn a_still_gradient_ends_on_its_last_colour() {
        let spec: EffectSpec = serde_json::from_str(r#"{"type":"gradient","palette":"sunset","angle":0,"speed":0}"#).unwrap();
        let palette = Palette::from_spec(&PaletteSpec::preset("sunset")).unwrap();
        let (first, last) = (palette.sample(0.0), palette.sample(1.0));
        assert_ne!(first.to_rgb8(), last.to_rgb8());
        let l: Vec<LedPoint> = [0.0, 0.5, 1.0]
            .into_iter()
            .enumerate()
            .map(|(i, x)| LedPoint { x, y: 0.5, device: 0, zone: 0, index: i as u16, zone_len: 3 })
            .collect();
        let mut e = build(&spec).unwrap();
        let mut out = vec![Color::TRANSPARENT; 3];
        let bus = SignalBus::new();
        e.render(&RenderContext::new(0.0, 1.0 / 60.0, &bus, &l), &mut out);
        assert_eq!(out[0].to_rgb8(), first.to_rgb8());
        assert_eq!(out[2].to_rgb8(), last.to_rgb8());
    }

    #[test]
    fn effects_say_when_they_are_static() {
        let still = |json: &str| build(&serde_json::from_str(json).unwrap()).unwrap().is_static();
        assert!(still(r##"{"type":"solid","color":"#ff0000"}"##));
        assert!(still(r##"{"type":"gradient","speed":0}"##));
        assert!(!still(r##"{"type":"gradient","speed":0.1}"##));
        assert!(!still(r#"{"type":"rainbow_wave"}"#));
        assert!(still(r#"{"type":"rainbow_wave","speed":0}"#));
        assert!(!still(r#"{"type":"rainbow_wave","speed":{"signal":"x"}}"#), "a bound speed moves");
        assert!(still(r#"{"type":"gauge","value":{"signal":"gpu.temp"}}"#), "moves only with its value");
        assert!(!still(r#"{"type":"twinkle"}"#));
        assert!(!still(r#"{"type":"breathing"}"#));
        assert!(still(r#"{"type":"plasma","speed":0}"#) && still(r#"{"type":"fire","speed":0}"#));
        assert!(!still(r#"{"type":"screen_ambience"}"#));
    }

    /// Twenty LEDs in a row from left to right, or from top to bottom.
    fn row(down: bool) -> Vec<LedPoint> {
        (0..20u16)
            .map(|index| {
                let at = f32::from(index) / 19.0;
                let (x, y) = if down { (0.5, at) } else { (at, 0.5) };
                LedPoint { x, y, device: 0, zone: 0, index, zone_len: 20 }
            })
            .collect()
    }

    /// How bright each LED of [`row`] is, `times` seconds in.
    fn lit(json: &str, times: &[f32], down: bool) -> Vec<Vec<f32>> {
        let spec: EffectSpec = serde_json::from_str(json).unwrap();
        times.iter().map(|&t| frame_at(&spec, t, &row(down)).iter().map(|c| c.g).collect()).collect()
    }

    fn brightest(frame: &[f32]) -> usize {
        (0..frame.len()).max_by(|&a, &b| frame[a].total_cmp(&frame[b])).unwrap()
    }

    #[test]
    fn a_comet_drags_its_tail_whichever_way_it_goes() {
        let sweep = |more: &str| format!(r##"{{"type":"sweep","color":"#ffffff","width":0.1,"tail":0.5{more}}}"##);
        for (json, right) in [
            (sweep(r#","speed":0.5"#), true),
            (sweep(r#","speed":-0.5"#), false),
            (r##"{"type":"chase","colors":["#ffffff"],"speed":0.5}"##.to_owned(), true),
            (r##"{"type":"chase","colors":["#ffffff"],"speed":-0.5}"##.to_owned(), false),
        ] {
            let f = lit(&json, &[1.0, 1.1], false);
            let (head, later) = (brightest(&f[0]), brightest(&f[1]));
            assert_eq!(later > head, right, "{json}: from {head} to {later}");
            let (left_of, right_of) = (f[0][head - 3], f[0][head + 3]);
            let (tail, front) = if right { (left_of, right_of) } else { (right_of, left_of) };
            assert!(tail > 0.1 && front < 0.01, "{json}: tail {tail}, in front {front}");
        }
        // Without a tail it is the plain band it always was, the same on both sides.
        let f = &lit(r##"{"type":"sweep","color":"#ffffff","width":0.3,"speed":0.5}"##, &[1.0], false)[0];
        assert!((0..20).all(|i| (f[i] - f[19 - i]).abs() < 1e-4), "{f:?}");
    }

    #[test]
    fn there_and_back_turns_at_the_ends_without_a_jump() {
        for json in [
            r##"{"type":"sweep","color":"#ffffff","width":0.1,"tail":0.4,"speed":1,"bounce":true}"##,
            r##"{"type":"chase","colors":["#ffffff"],"speed":1,"length":0.4,"bounce":true}"##,
        ] {
            let times: Vec<f32> = (0..=200u8).map(|i| f32::from(i) * 0.01).collect();
            let frames = lit(json, &times, false);
            let at = |s: usize| brightest(&frames[s]);
            assert!(at(0) == 0 && (9..=10).contains(&at(50)) && at(100) == 19 && (9..=10).contains(&at(150)), "{json}");
            // One crossing a second, so there and back in two.
            assert_eq!(build(&serde_json::from_str(json).unwrap()).unwrap().period(), Some(2.0), "{json}");
            for (now, next) in frames.iter().zip(&frames[1..]) {
                // The tail only fades: an LED that isn't being reached never jumps down.
                assert!(now.iter().zip(next).all(|(a, b)| a - b < 0.3), "{json}: {now:?} to {next:?}");
            }
        }
    }

    #[test]
    fn several_comets_share_a_zone_evenly() {
        let f = &lit(r##"{"type":"chase","colors":["#ffffff"],"speed":0.5,"length":1,"count":4}"##, &[0.02], false)[0];
        let heads: Vec<usize> = (0..20).filter(|&i| f[i] > f[(i + 1) % 20] && f[i] > 0.5).collect();
        assert_eq!(heads.len(), 4, "{f:?}");
        assert!(heads.windows(2).all(|w| w[1] - w[0] == 5), "{heads:?}");
        // The page may send any number.
        for odd in ["0", "2.4", "900"] {
            assert!(build(&serde_json::from_str(&format!(r#"{{"type":"chase","count":{odd}}}"#)).unwrap()).is_ok());
        }
        // One saved before there could be several is still one, round and round.
        let old: EffectSpec = serde_json::from_str(r##"{"type":"chase","colors":["#ff2800"],"speed":0.5,"length":0.35}"##).unwrap();
        assert_eq!(old, catalog().into_iter().find(|e| e.kind == "chase").unwrap().example);
    }

    #[test]
    fn rain_falls_the_same_way_every_time_and_more_of_it_lights_more() {
        let rain = |more: &str| format!(r##"{{"type":"rain","colors":["#ffffff"],"speed":0.5{more}}}"##);
        let times: Vec<f32> = (0..400u16).map(|i| f32::from(i) * 0.05).collect();
        let share = |amount: f32| {
            let frames = lit(&rain(&format!(r#","amount":{amount}"#)), &times, true);
            frames.iter().flatten().sum::<f32>() / (400.0 * 20.0)
        };
        let (none, some, much) = (share(0.0), share(0.3), share(1.0));
        assert!(none == 0.0 && some > 0.005 && much > some * 2.0 && much < 0.4, "{none} {some} {much}");
        assert_eq!(lit(&rain(""), &times, true), lit(&rain(""), &times, true));
        // A drop's front goes down, its tail is above it.
        let frames = lit(&rain(r#","amount":1,"length":0.3"#), &times, true);
        let falls = frames.windows(2).filter(|w| w[0][8] > 0.8 && w[0][11] < 0.01).count();
        assert!(falls > 0, "drops come by LED 8");
        for w in frames.windows(2).filter(|w| w[0][8] > 0.8 && w[0][11] < 0.01) {
            assert!(w[0][6] > 0.02, "a tail above it: {:?}", w[0]);
        }
        // Days later it still moves smoothly.
        let spec: EffectSpec = serde_json::from_str(&rain(r#","amount":1"#)).unwrap();
        let mut fx = build(&spec).unwrap();
        fx.set_clock(500_000.0);
        let (l, bus) = (row(true), SignalBus::new());
        let mut last: Option<Vec<Color>> = None;
        for _ in 0..200 {
            let mut out = vec![Color::BLACK; 20];
            fx.render(&RenderContext::new(0.0, 0.005, &bus, &l), &mut out);
            if let Some(last) = &last {
                assert!(last.iter().zip(&out).all(|(a, b)| (a.g - b.g).abs() < 0.35), "{last:?} to {out:?}");
            }
            last = Some(out);
        }
    }

    #[test]
    fn unknown_palette_is_an_error() {
        let spec = EffectSpec::Plasma {
            palette: PaletteSpec::preset("nope"),
            speed: p(1.0),
            scale: 1.0,
        };
        assert!(build(&spec).is_err());
    }

    /// Two devices of two zones of 12 LEDs.
    fn two_devices() -> Vec<LedPoint> {
        (0..48u16)
            .map(|i| {
                let (device, zone, index) = (i / 24, i / 12 % 2, i % 12);
                let x = 0.05 + 0.45 * f32::from(device) + 0.035 * f32::from(index);
                LedPoint { x, y: 0.3 + 0.4 * f32::from(zone), device, zone, index, zone_len: 12 }
            })
            .collect()
    }

    #[test]
    fn costly_effects_colour_only_the_leds_anyone_sees() {
        let (l, bus) = (two_devices(), SignalBus::new());
        let seen: Vec<bool> = (0..48).map(|i| i >= 24).collect();
        let untouched = Color::rgb(9.0, 9.0, 9.0);
        for kind in ["gradient", "rainbow_wave", "plasma", "fire", "chase", "sweep", "rain", "watercolour"] {
            let spec = serde_json::json!({ "type": kind, "color": "#ffffff" });
            let mut fx = build(&serde_json::from_value(spec).unwrap()).unwrap();
            let mut out = vec![untouched; 48];
            fx.render(&RenderContext { shown: Some(&seen), ..RenderContext::new(0.0, 0.5, &bus, &l) }, &mut out);
            for (i, c) in out.iter().enumerate() {
                assert_eq!(*c == untouched, !seen[i], "{kind}, LED {i}");
            }
        }
    }

    #[test]
    fn effects_show_the_same_whether_or_not_they_skip_the_leds_nobody_sees() {
        // The layer lights the second device and a few LEDs of the first.
        let l = two_devices();
        let mask: Vec<bool> = (0..48).map(|i| i >= 24 || i % 5 == 0).collect();
        // Seen: what the layer lights; only the second device's LEDs (its loop);
        // nothing at all.
        let second: Vec<bool> = mask.iter().enumerate().map(|(i, on)| *on && i >= 24).collect();
        let none = vec![false; 48];
        let mut bus = SignalBus::new();
        for (name, v) in [("x", 0.6), ("audio.level", 0.7), ("audio.beat", 1.0), ("audio.band.3", 0.5)] {
            bus.set(name, v);
        }
        let mut specs: Vec<EffectSpec> = catalog().into_iter().map(|info| info.example).collect();
        for json in [
            r#"{"type":"gradient","speed":0.3,"angle":30}"#,
            r#"{"type":"rainbow_wave","speed":-0.4,"angle":75,"scale":2}"#,
            r#"{"type":"rainbow_wave","shape":"spiral","center_x":0.3,"softness":0.2,"palette":"ocean"}"#,
            r#"{"type":"rainbow_wave","shape":"radial","speed":-0.3,"saturation":0.5}"#,
            r#"{"type":"watercolour","size":0.5,"softness":0.1,"saturation":0.6}"#,
            r##"{"type":"chase","colors":["#ff0000","#00ff00"],"speed":0.7}"##,
            r##"{"type":"chase","count":3,"bounce":true,"speed":-0.7}"##,
            r##"{"type":"sweep","color":"#ffffff","speed":0.5,"angle":45}"##,
            r##"{"type":"sweep","color":"#ffffff","speed":-0.5,"tail":0.4,"bounce":true}"##,
            r#"{"type":"fire","speed":1.5,"intensity":{"signal":"x"}}"#,
            r#"{"type":"gauge","value":{"signal":"x"},"direction":"left_to_right"}"#,
            r#"{"type":"gauge","value":0.5,"direction":"custom","order":[[3,0],[8,11]]}"#,
            r#"{"type":"audio","mode":"spectrum","direction":"bottom_to_top"}"#,
            r#"{"type":"audio","mode":"pulse"}"#,
        ] {
            specs.push(serde_json::from_str(json).unwrap());
        }
        for spec in &specs {
            for seen in [&mask, &second, &none] {
                let (mut all, mut some) = (build(spec).unwrap(), build(spec).unwrap());
                let (mut a, mut b) = (vec![Color::TRANSPARENT; 48], vec![Color::TRANSPARENT; 48]);
                for frame in 0..90 {
                    let ctx = RenderContext { mask: Some(&mask), ..RenderContext::new(frame as f64 / 60.0, 1.0 / 60.0, &bus, &l) };
                    all.render(&ctx, &mut a);
                    some.render(&RenderContext { shown: Some(seen), ..ctx }, &mut b);
                    for i in (0..48).filter(|&i| seen[i]) {
                        assert_eq!(a[i], b[i], "{spec:?}, frame {frame}, LED {i}");
                    }
                }
                // What the skipping effect said about itself is the same too.
                assert_eq!((all.clock(), all.is_static()), (some.clock(), some.is_static()), "{spec:?}");
            }
        }
    }

    /// A grid of `n` × `n` LEDs over the canvas.
    fn grid(n: u16) -> Vec<LedPoint> {
        (0..n * n)
            .map(|i| LedPoint {
                x: (f32::from(i % n) + 0.5) / f32::from(n),
                y: (f32::from(i / n) + 0.5) / f32::from(n),
                device: 0,
                zone: 0,
                index: i,
                zone_len: n * n,
            })
            .collect()
    }

    /// One frame at `seconds` (the clock moved there in one step), on `l`.
    fn frame_at(spec: &EffectSpec, seconds: f32, l: &[LedPoint]) -> Vec<Color> {
        let bus = SignalBus::new();
        let mut e = build(spec).unwrap();
        let mut out = vec![Color::TRANSPARENT; l.len()];
        e.render(&RenderContext::new(f64::from(seconds), seconds, &bus, l), &mut out);
        out
    }

    fn rgb8(c: &[Color]) -> Vec<Rgb> {
        c.iter().map(|c| c.to_rgb8()).collect()
    }

    #[test]
    fn an_old_rainbow_wave_looks_as_it_did() {
        // Saved before shape, centre, softness and palette existed.
        let old: EffectSpec = serde_json::from_str(r#"{"type":"rainbow_wave","speed":0.25,"scale":1.5,"angle":30,"saturation":0.8}"#).unwrap();
        let EffectSpec::RainbowWave { shape, center_x, center_y, softness, palette, .. } = &old else { panic!() };
        assert_eq!((*shape, *center_x, *center_y, *softness), (WaveShape::Straight, 0.5, 0.5, 1.0));
        assert_eq!(palette, &PaletteSpec::preset("rainbow"));
        // What the wave worked out before, LED by LED.
        let l = grid(8);
        let dir = direction(30.0);
        let (lo, span) = projection_range(dir);
        let phase = (0.25f64 * 1.7).rem_euclid(1.0) as f32;
        let want: Vec<Color> = l
            .iter()
            .map(|led| Color::from_hsv((((led.x * dir.0 + led.y * dir.1) - lo) / span * 1.5 - phase) * 360.0, 0.8, 1.0))
            .collect();
        assert_eq!(rgb8(&frame_at(&old, 1.7, &l)), rgb8(&want));
        assert_eq!(EffectSpec::rainbow_wave(p(0.25)), serde_json::from_str(r#"{"type":"rainbow_wave"}"#).unwrap());
    }

    #[test]
    fn rainbow_wave_options_round_trip_and_give_the_same_frame_each_time() {
        let json = r##"{"type":"rainbow_wave","speed":-0.3,"scale":2.0,"angle":45.0,"saturation":0.7,"shape":"spiral",
            "center_x":0.25,"center_y":0.75,"softness":0.3,"palette":[{"pos":0,"color":"#ff0000"},{"pos":1,"color":"#0000ff"}]}"##;
        let spec: EffectSpec = serde_json::from_str(json).unwrap();
        let back: EffectSpec = serde_json::from_str(&serde_json::to_string(&spec).unwrap()).unwrap();
        assert_eq!(back, spec);
        let l = grid(10);
        for shape in ["straight", "spiral", "radial"] {
            let mut v: serde_json::Value = serde_json::from_str(json).unwrap();
            v["shape"] = shape.into();
            let spec: EffectSpec = serde_json::from_value(v).unwrap();
            let a = frame_at(&spec, 2.5, &l);
            assert_eq!(rgb8(&a), rgb8(&frame_at(&spec, 2.5, &l)), "{shape}: the same time gives the same frame");
            assert_ne!(rgb8(&a), rgb8(&frame_at(&spec, 3.0, &l)), "{shape}: it moves");
        }
    }

    #[test]
    fn rings_share_a_colour_at_the_same_distance_and_a_spiral_turns() {
        let l = grid(9);
        let at = |x: usize, y: usize| y * 9 + x;
        let rings: EffectSpec = serde_json::from_str(r#"{"type":"rainbow_wave","shape":"radial","speed":0}"#).unwrap();
        let out = rgb8(&frame_at(&rings, 0.0, &l));
        // The centre is the middle LED: its four neighbours are as far away.
        assert!([at(3, 4), at(5, 4), at(4, 5)].iter().all(|&i| out[i] == out[at(4, 3)]), "{out:?}");
        assert_ne!(out[at(4, 4)], out[at(4, 0)]);
        let spiral: EffectSpec = serde_json::from_str(r#"{"type":"rainbow_wave","shape":"spiral","speed":0}"#).unwrap();
        let out = rgb8(&frame_at(&spiral, 0.0, &l));
        // As far from the centre, but round it: a different colour each way.
        let ways = [out[at(5, 4)], out[at(4, 5)], out[at(3, 4)], out[at(4, 3)]];
        for i in 0..4 {
            assert_ne!(ways[i], ways[(i + 1) % 4], "{ways:?}");
        }
    }

    #[test]
    fn softness_zero_cuts_the_wave_into_bands() {
        let l = leds(200);
        let distinct = |json: &str| {
            let mut c = rgb8(&frame_at(&serde_json::from_str(json).unwrap(), 0.3, &l));
            c.sort_by_key(|c| (c.r, c.g, c.b));
            c.dedup();
            c.len()
        };
        assert_eq!(distinct(r#"{"type":"rainbow_wave","softness":0}"#), 6, "the six colours of the wheel");
        assert_eq!(distinct(r#"{"type":"rainbow_wave","softness":0,"palette":"ocean"}"#), 4, "ocean's four stops");
        assert!(distinct(r#"{"type":"rainbow_wave"}"#) > 100, "flowing");
        assert!(distinct(r#"{"type":"rainbow_wave","softness":0.4}"#) > 6, "soft bands blend at their edges");
        // White at saturation 0.
        let white = frame_at(&serde_json::from_str(r#"{"type":"rainbow_wave","saturation":0,"palette":"ocean"}"#).unwrap(), 0.3, &l);
        assert!(white.iter().all(|c| (c.r - c.g).abs() < 1e-4 && (c.g - c.b).abs() < 1e-4), "{white:?}");
    }

    /// The largest colour change between neighbouring LEDs (the sum over the channels).
    fn biggest_step(c: &[Color]) -> f32 {
        c.windows(2).map(|w| (w[0].r - w[1].r).abs() + (w[0].g - w[1].g).abs() + (w[0].b - w[1].b).abs()).fold(0.0, f32::max)
    }

    #[test]
    fn a_palette_changes_only_the_colours_of_the_wave() {
        let l = leds(400);
        let wave = |json: &str| -> EffectSpec { serde_json::from_str(json).unwrap() };
        // Ocean doesn't come round (dark blue to light green): the wave goes there and
        // back instead of jumping from its last colour to its first.
        let ocean = frame_at(&wave(r#"{"type":"rainbow_wave","palette":"ocean"}"#), 1.3, &l);
        let rainbow = frame_at(&wave(r#"{"type":"rainbow_wave"}"#), 1.3, &l);
        assert!(biggest_step(&ocean) < 0.06, "no seam: {}", biggest_step(&ocean));
        assert!(biggest_step(&rainbow) < 0.06, "{}", biggest_step(&rainbow));
        let pal = Palette::from_spec(&PaletteSpec::preset("ocean")).unwrap();
        let darkest = |c: &[Color]| c.iter().map(|c| c.r + c.g + c.b).fold(f32::INFINITY, f32::min);
        assert!(darkest(&ocean) <= darkest(&[pal.sample(0.0)]) + 0.02, "its first colour shows");
        // Cut into bands, each of ocean's four colours is a band of its own, as it is.
        let banded = rgb8(&frame_at(&wave(r#"{"type":"rainbow_wave","palette":"ocean","softness":0}"#), 1.3, &l));
        for k in 0..4 {
            let stop = pal.sample(k as f32 / 3.0).to_rgb8();
            assert!(banded.contains(&stop), "stop {k} {stop:?}");
        }
        // The same motion whatever the colours: one lap in the same time, still when the speed is.
        for json in [r#"{"type":"rainbow_wave","palette":"ocean"}"#, r#"{"type":"rainbow_wave","palette":"party"}"#, r#"{"type":"rainbow_wave"}"#] {
            assert_eq!(build(&wave(json)).unwrap().period(), Some(4.0), "{json}");
        }
        // A palette that comes round flows through it as it did.
        let party = wave(r#"{"type":"rainbow_wave","palette":"party","scale":1.5}"#);
        let pal = Palette::from_spec(&PaletteSpec::preset("party")).unwrap();
        let phase = (0.25f64 * 1.3).rem_euclid(1.0) as f32;
        let want: Vec<Color> = l.iter().map(|led| pal.sample_wrapped(led.x * 1.5 - phase)).collect();
        assert_eq!(rgb8(&frame_at(&party, 1.3, &l)), rgb8(&want));
    }

    #[test]
    fn flow_makes_the_bands_ripple_and_the_wave_still_comes_round() {
        let l = grid(12);
        let wave = |json: &str| -> EffectSpec { serde_json::from_str(json).unwrap() };
        let even = wave(r#"{"type":"rainbow_wave","palette":"pastel"}"#);
        assert_eq!(rgb8(&frame_at(&even, 1.0, &l)), rgb8(&frame_at(&wave(r#"{"type":"rainbow_wave","palette":"pastel","flow":0}"#), 1.0, &l)));
        for shape in ["straight", "spiral", "radial"] {
            let json = format!(r#"{{"type":"rainbow_wave","palette":"pastel","flow":0.5,"shape":"{shape}"}}"#);
            let paint = wave(&json);
            let a = rgb8(&frame_at(&paint, 1.0, &l));
            assert_ne!(a, rgb8(&frame_at(&wave(&json.replace("0.5", "0")), 1.0, &l)), "{shape}: the edges ripple");
            // A lap is 4 s at speed 0.25, with the paint's flow too: a loop for devices that play one.
            assert_eq!(build(&paint).unwrap().period(), Some(4.0));
            assert_eq!(a, rgb8(&frame_at(&paint, 5.0, &l)), "{shape}: a lap later, the same frame");
            assert_ne!(a, rgb8(&frame_at(&paint, 2.0, &l)), "{shape}: it moves");
        }
        // Rippling, not noisy: neighbours stay close.
        let line = leds(400);
        let strong = frame_at(&wave(r#"{"type":"rainbow_wave","palette":"pastel","flow":1}"#), 1.0, &line);
        assert!(biggest_step(&strong) < 0.12, "{}", biggest_step(&strong));
        assert!(build(&wave(r#"{"type":"rainbow_wave","flow":1,"speed":0}"#)).unwrap().is_static());
        // A bad value: no ripple.
        let EffectSpec::RainbowWave { flow, .. } = wave(r#"{"type":"rainbow_wave","flow":-2}"#) else { panic!() };
        assert_eq!(flow, -2.0, "kept as written");
        assert_eq!(rgb8(&frame_at(&wave(r#"{"type":"rainbow_wave","flow":-2}"#), 1.0, &l)), rgb8(&frame_at(&wave(r#"{"type":"rainbow_wave"}"#), 1.0, &l)));
    }

    #[test]
    fn saved_waves_and_gradients_keep_loading_with_defaults_for_what_they_lack() {
        // Settings this version doesn't know are ignored; missing ones take their defaults.
        let spec: EffectSpec =
            serde_json::from_str(r#"{"type":"rainbow_wave","speed":0.3,"palette":"ocean","sparkle":true,"swirl":{"arms":3}}"#).unwrap();
        let EffectSpec::RainbowWave { speed, flow, shape, softness, ref palette, .. } = spec else { panic!() };
        assert_eq!((speed, flow, shape, softness), (p(0.3), 0.0, WaveShape::Straight, 1.0));
        assert_eq!(palette, &PaletteSpec::preset("ocean"));
        // A wave saved by 0.1.19-beta.5, before flow, loads with flow 0.
        let beta5: EffectSpec = serde_json::from_str(
            r#"{"type":"rainbow_wave","speed":0.25,"scale":1.0,"angle":0.0,"saturation":1.0,"shape":"spiral","center_x":0.3,"center_y":0.5,"softness":0.4,"palette":"neon"}"#,
        )
        .unwrap();
        assert!(matches!(beta5, EffectSpec::RainbowWave { flow, shape: WaveShape::Spiral, .. } if flow == 0.0));
        // The catalogue's example is the defaults, and says flow.
        let example = catalog().into_iter().find(|e| e.kind == "rainbow_wave").unwrap().example;
        assert_eq!(serde_json::from_str::<EffectSpec>(r#"{"type":"rainbow_wave"}"#).unwrap(), example);
        assert_eq!(serde_json::to_value(&example).unwrap()["flow"], 0.0);
        // Watercolour too.
        let water: EffectSpec = serde_json::from_str(r#"{"type":"watercolour","style":"wave","size":2}"#).unwrap();
        assert!(matches!(water, EffectSpec::Watercolour { size, softness, .. } if size == 2.0 && softness == 0.6));
        // A gradient, no longer offered for new layers, loads and looks as it did.
        let gradient: EffectSpec = serde_json::from_str(r#"{"type":"gradient","palette":"sunset","angle":0,"speed":0.05,"scale":1.0,"extra":1}"#).unwrap();
        let l = leds(64);
        let pal = Palette::from_spec(&PaletteSpec::preset("sunset")).unwrap();
        let phase = (0.05f64 * 3.0).rem_euclid(1.0) as f32;
        let want: Vec<Color> = l.iter().map(|led| pal.sample_wrapped(led.x - phase)).collect();
        assert_eq!(rgb8(&frame_at(&gradient, 3.0, &l)), rgb8(&want));
        let gradient = catalog().into_iter().find(|e| e.kind == "gradient").unwrap();
        assert!(gradient.retired);
        assert_eq!(serde_json::to_value(&gradient).unwrap()["retired"], true);
        let wave = serde_json::to_value(catalog().into_iter().find(|e| e.kind == "rainbow_wave").unwrap()).unwrap();
        assert!(wave.get("retired").is_none(), "left out when false");
        assert!(catalog().iter().filter(|e| e.retired).count() == 1, "only the gradient");
    }

    #[test]
    fn watercolour_defaults_round_trip_and_frames_repeat() {
        let spec: EffectSpec = serde_json::from_str(r#"{"type":"watercolour"}"#).unwrap();
        let example = catalog().into_iter().find(|e| e.kind == "watercolour").unwrap().example;
        assert_eq!(spec, example, "the defaults are the catalogue's example");
        let EffectSpec::Watercolour { size, softness, saturation, ref palette, .. } = spec else { panic!() };
        assert_eq!((size, softness, saturation), (1.0, 0.6, 1.0));
        assert_eq!(palette, &PaletteSpec::preset("watercolour"));
        let full: EffectSpec = serde_json::from_str(r#"{"type":"watercolour","palette":"sunset","speed":0.4,"size":2.5,"softness":0.2,"saturation":0.5}"#).unwrap();
        assert_eq!(serde_json::from_str::<EffectSpec>(&serde_json::to_string(&full).unwrap()).unwrap(), full);
        let l = grid(16);
        for s in [&spec, &full] {
            let a = rgb8(&frame_at(s, 12.0, &l));
            assert_eq!(a, rgb8(&frame_at(s, 12.0, &l)), "the same time gives the same frame");
            let mut kinds = a.clone();
            kinds.sort_by_key(|c| (c.r, c.g, c.b));
            kinds.dedup();
            assert!(kinds.len() > 20, "colours vary over the canvas: {}", kinds.len());
        }
        // Neighbouring LEDs are close in colour: blotches, not noise.
        let c = frame_at(&spec, 5.0, &l);
        let diff = |a: usize, b: usize| (c[a].r - c[b].r).abs() + (c[a].g - c[b].g).abs() + (c[a].b - c[b].b).abs();
        let pairs: Vec<usize> = (0..l.len() - 1).filter(|i| i % 16 != 15).collect();
        let next: f32 = pairs.iter().map(|&i| diff(i, i + 1)).sum::<f32>() / pairs.len() as f32;
        let far: f32 = pairs.iter().map(|&i| diff(i, (i * 37 + 101) % l.len())).sum::<f32>() / pairs.len() as f32;
        assert!(next < 0.5 * far, "neighbours {next}, LEDs far apart {far}");
        // Grey at saturation 0.
        let grey = frame_at(&serde_json::from_str(r#"{"type":"watercolour","saturation":0}"#).unwrap(), 5.0, &l);
        assert!(grey.iter().all(|c| (c.r - c.g).abs() < 1e-4 && (c.g - c.b).abs() < 1e-4));
        assert!(build(&serde_json::from_str(r#"{"type":"watercolour","speed":0}"#).unwrap()).unwrap().is_static());
    }

    #[test]
    fn watercolour_stays_smooth_after_days() {
        let spec = EffectSpec::Watercolour { palette: d_watercolour(), speed: p(1.0), size: 1.0, softness: 1.0, saturation: 1.0 };
        let mean = |v: &[f32]| v.iter().sum::<f32>() / v.len() as f32;
        let (early, late) = (motion(&spec, 10.0, 60), motion(&spec, 1.0e6, 60));
        let ratio = mean(&late) / mean(&early);
        assert!((0.2..5.0).contains(&ratio), "as lively late as early ({ratio})");
        assert!(late.iter().all(|&d| d < 6.0 * mean(&late)), "no jumps: {late:?}");
    }

    #[test]
    fn catalogue_words_and_conditions_fit_their_settings() {
        for e in catalog() {
            let example = serde_json::to_value(&e.example).unwrap();
            for p in &e.params {
                assert!(p.option_labels.is_empty() || p.option_labels.len() == p.options.len(), "{}.{}", e.kind, p.key);
                for (at, _) in &p.marks {
                    assert!(p.min.is_some_and(|lo| *at >= lo) && p.max.is_some_and(|hi| *at <= hi), "{}.{} mark {at}", e.kind, p.key);
                }
                if let Some(cond) = &p.shown_if {
                    let other = e.params.iter().find(|q| q.key == cond.key).unwrap_or_else(|| panic!("{}.{}", e.kind, p.key));
                    assert!(cond.values.iter().all(|v| other.options.contains(v)), "{}.{}", e.kind, p.key);
                }
                if !matches!(p.kind, ParamKind::AudioSource | ParamKind::LedOrder) && e.kind != "screen_ambience" && e.kind != "audio" {
                    assert!(example.get(p.key).is_some(), "{}: the example has {}", e.kind, p.key);
                }
            }
        }
        let wave = catalog().into_iter().find(|e| e.kind == "rainbow_wave").unwrap();
        let keys: Vec<&str> = wave.params.iter().map(|p| p.key).collect();
        for k in ["shape", "angle", "scale", "saturation", "softness", "palette", "center_x", "center_y"] {
            assert!(keys.contains(&k), "{k}");
        }
        let json = serde_json::to_value(&wave.params).unwrap();
        assert_eq!(json[1]["option_labels"], serde_json::json!(["Straight", "Spiral", "Rings"]));
        assert_eq!(json[3]["shown_if"], serde_json::json!({ "key": "shape", "values": ["straight", "spiral"] }));
        assert!(json[0].get("marks").is_none() && json[0].get("shown_if").is_none(), "absent when unused");
    }
}
