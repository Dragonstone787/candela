//! The `audio` effect: LEDs follow what the PC plays, as a level bar, a spectrum or
//! a pulse. Also the names of the audio and media signals, and what a scene needs
//! from the sources that publish them.
//!
//! The effect only reads the `audio.*` signals (see [`LEVEL`], [`BANDS`], ...), which
//! the service's audio source publishes while something uses them. So it works the
//! same with any source, and while there are no signals (nothing uses audio yet,
//! the platform can't capture, the feature is off) it shows its idle state: the
//! background colour, fading there smoothly.

use crate::color::{Color, Rgb, srgb_to_linear};
use crate::effects::{
    Effect, EffectInfo, EffectSpec, GaugeDirection, ParamInfo, ParamKind, RenderContext, same_kind,
};
use crate::layout::LedPoint;
use crate::palette::{Palette, PaletteSpec};
use crate::param::{Binding, Param};
use crate::scene::{LayerSpec, SceneSpec};
use serde::{Deserialize, Serialize};
use std::any::Any;

/// Loudness: the RMS level on a dB scale, 0..1.
pub const LEVEL: &str = "audio.level";
/// The sample peak on the same scale as [`LEVEL`] (never below it).
pub const PEAK: &str = "audio.peak";
/// 1 on a beat (an onset in the low end), then decaying towards 0.
pub const BEAT: &str = "audio.beat";
/// Energy below 250 Hz, 0..1.
pub const BASS: &str = "audio.bass";
/// Energy from 250 Hz to 4 kHz, 0..1.
pub const MID: &str = "audio.mid";
/// Energy above 4 kHz, 0..1.
pub const TREBLE: &str = "audio.treble";
/// How many spectrum bands there are.
pub const BAND_COUNT: usize = 16;
/// The spectrum: 16 log-spaced bands from 30 Hz to 16 kHz, lowest first, 0..1.
pub const BANDS: [&str; BAND_COUNT] = [
    "audio.band.0",
    "audio.band.1",
    "audio.band.2",
    "audio.band.3",
    "audio.band.4",
    "audio.band.5",
    "audio.band.6",
    "audio.band.7",
    "audio.band.8",
    "audio.band.9",
    "audio.band.10",
    "audio.band.11",
    "audio.band.12",
    "audio.band.13",
    "audio.band.14",
    "audio.band.15",
];
/// Every audio signal starts with this.
pub const AUDIO_PREFIX: &str = "audio.";

/// 1 while the current media session (the app the media keys control) plays, else 0.
pub const MEDIA_PLAYING: &str = "media.playing";
/// The current song's or video's title: a text value, for LCD text fields.
pub const MEDIA_TITLE: &str = "media.title";
/// Its artist: a text value.
pub const MEDIA_ARTIST: &str = "media.artist";
/// Every media signal and text starts with this.
pub const MEDIA_PREFIX: &str = "media.";
/// The signals of an audio effect's own source start with this, then the
/// source's [`AudioSourceRef::tag`] and a dot (`audio.src.1f2e3d4c.level`).
pub const SOURCE_PREFIX: &str = "audio.src.";

/// One place sound can come from, as chosen on the Audio page or for one audio
/// effect. Devices are kept by their system id with the name they had when picked,
/// so a device that isn't connected can still be named.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AudioSourceRef {
    /// What the default output device plays, following a change of default.
    DefaultOutput,
    /// The default input device (microphone), following a change of default.
    DefaultInput,
    /// What one output device plays (loopback).
    Output {
        id: String,
        #[serde(default)]
        name: String,
    },
    /// One input device: a microphone or line-in.
    Input {
        id: String,
        #[serde(default)]
        name: String,
    },
    /// What one app plays (Windows 10 2004 and later), by its program file
    /// (`spotify.exe`), with the processes it starts.
    App {
        exe: String,
        #[serde(default)]
        name: String,
    },
}

/// The longest device id, app or name a source may have.
pub const SOURCE_TEXT_MAX: usize = 512;

impl AudioSourceRef {
    /// What identifies it (names don't count): `default_output`, `output:<id>`,
    /// `app:spotify.exe` (programs lower case, as Windows compares them).
    pub fn key(&self) -> String {
        match self {
            Self::DefaultOutput => "default_output".into(),
            Self::DefaultInput => "default_input".into(),
            Self::Output { id, .. } => format!("output:{id}"),
            Self::Input { id, .. } => format!("input:{id}"),
            Self::App { exe, .. } => format!("app:{}", exe.to_lowercase()),
        }
    }

    /// Whether it is an input device (a microphone), rather than what plays.
    pub fn is_input(&self) -> bool {
        matches!(self, Self::DefaultInput | Self::Input { .. })
    }

    /// A short name for it: the device's or app's name, else its id.
    pub fn label(&self) -> String {
        let named = |name: &str, or: &str| {
            if name.trim().is_empty() {
                or.to_string()
            } else {
                name.trim().to_string()
            }
        };
        match self {
            Self::DefaultOutput => "the default output".into(),
            Self::DefaultInput => "the default input".into(),
            Self::Output { id, name } | Self::Input { id, name } => named(name, id),
            Self::App { exe, name } => named(name, exe),
        }
    }

    /// Empty ids and overlong texts are refused.
    pub fn validate(&self) -> Result<(), String> {
        let check = |what: &str, text: &str, required: bool| {
            if required && text.trim().is_empty() {
                Err(format!("an audio source's {what} is empty"))
            } else if text.len() > SOURCE_TEXT_MAX {
                Err(format!("an audio source's {what} is too long"))
            } else {
                Ok(())
            }
        };
        match self {
            Self::DefaultOutput | Self::DefaultInput => Ok(()),
            Self::Output { id, name } | Self::Input { id, name } => {
                check("id", id, true)?;
                check("name", name, false)
            }
            Self::App { exe, name } => {
                check("program", exe, true)?;
                check("name", name, false)
            }
        }
    }

    /// Eight hex digits from the key (FNV-1a), for signal names: the same source
    /// always gets the same tag.
    pub fn tag(&self) -> String {
        let mut h: u32 = 0x811c_9dc5;
        for b in self.key().bytes() {
            h ^= u32::from(b);
            h = h.wrapping_mul(0x0100_0193);
        }
        format!("{h:08x}")
    }

    /// The prefix of the signals an effect with this source reads
    /// (`audio.src.<tag>.`); the names after it are those of the global signals
    /// without `audio.` (`level`, `beat`, `band.0`, ...).
    pub fn signal_prefix(&self) -> String {
        format!("{SOURCE_PREFIX}{}.", self.tag())
    }
}

/// `name` (an `audio.*` signal) for sound from `prefix` (see
/// [`AudioSourceRef::signal_prefix`]); the global name itself without one.
pub fn source_signal(prefix: Option<&str>, name: &str) -> String {
    match prefix {
        Some(p) => format!("{p}{}", name.strip_prefix(AUDIO_PREFIX).unwrap_or(name)),
        None => name.to_string(),
    }
}

/// What the effect shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AudioMode {
    /// A bar that fills with the loudness, coloured along the palette.
    Level,
    /// The bands spread out, lowest first, each lit as strongly as its band.
    #[default]
    Spectrum,
    /// Everything lights up with the beat or the loudness.
    Pulse,
}

/// What drives the brightness in [`AudioMode::Pulse`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PulseOn {
    /// A flash on every beat that fades until the next.
    #[default]
    Beat,
    /// The loudness.
    Level,
}

fn d_palette() -> PaletteSpec {
    PaletteSpec::preset("heat")
}
fn d_one() -> f32 {
    1.0
}
fn d_true() -> bool {
    true
}

/// Settings of the `audio` effect.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AudioSpec {
    #[serde(default)]
    pub mode: AudioMode,
    /// Colours along the bar or the bands (lowest band first), or across the LEDs
    /// for a pulse.
    #[serde(default = "d_palette")]
    pub palette: PaletteSpec,
    /// Which way the bar and the bands run: along each zone, or across the LEDs
    /// the layer lights by where they sit (as for a gauge).
    #[serde(default)]
    pub direction: GaugeDirection,
    /// What a pulse follows.
    #[serde(default)]
    pub pulse: PulseOn,
    /// Multiplies the values before they are shown: above 1 for quiet sound.
    #[serde(default = "d_one")]
    pub sensitivity: f32,
    /// How slowly values fall (ms). 0 shows the signals as they come.
    #[serde(default)]
    pub smoothing_ms: f32,
    /// How slowly values rise (ms). 0 shows rises at once.
    #[serde(default)]
    pub rise_ms: f32,
    /// With a pulse on the beat: at most three flashes a second, each rising over
    /// 60 ms at least and never falling below 35 % of its peak while beats come
    /// (see [`BeatLimit`]). Off shows every beat as it comes.
    #[serde(default = "d_true")]
    pub flash_limit: bool,
    /// The colour of the unlit part, and of everything while there is no sound.
    #[serde(default)]
    pub background: Rgb,
    /// Where the sound comes from; none: the global choice (the Audio page).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<AudioSourceRef>,
}

impl Default for AudioSpec {
    fn default() -> Self {
        Self {
            mode: AudioMode::default(),
            palette: d_palette(),
            direction: GaugeDirection::default(),
            pulse: PulseOn::default(),
            sensitivity: 1.0,
            smoothing_ms: 0.0,
            rise_ms: 0.0,
            flash_limit: true,
            background: Rgb::BLACK,
            source: None,
        }
    }
}

/// The effect catalogue's entry for `audio`.
pub(crate) fn catalog_entry() -> EffectInfo {
    use ParamKind::*;
    let info = crate::effects::info;
    EffectInfo {
        kind: "audio",
        retired: false,
        name: "Audio",
        description: "Lights to what the PC plays or a microphone hears.",
        params: vec![
            ParamInfo {
                options: vec!["level", "spectrum", "pulse"],
                ..info(
                    "mode",
                    "Mode",
                    Choice,
                    None,
                    "Level: a bar that fills with the loudness. Spectrum: the bands from bass to treble. Pulse: everything lights up with the beat or the loudness.",
                )
            },
            info(
                "palette",
                "Palette",
                Palette,
                None,
                "Colours along the bar or the bands, bass first",
            ),
            ParamInfo {
                options: vec![
                    "along",
                    "left_to_right",
                    "right_to_left",
                    "bottom_to_top",
                    "top_to_bottom",
                ],
                ..info(
                    "direction",
                    "Direction",
                    Choice,
                    None,
                    "Along each zone, or across all LEDs of this layer, by where they sit",
                )
            },
            ParamInfo {
                options: vec!["beat", "level"],
                ..info(
                    "pulse",
                    "Pulse follows",
                    Choice,
                    None,
                    "With Pulse: The beat flashes on every beat, Level follows the loudness",
                )
            },
            info(
                "sensitivity",
                "Sensitivity",
                Number,
                Some((0.25, 4.0)),
                "Above 1 for quiet sound",
            ),
            info(
                "smoothing_ms",
                "Fall time (ms)",
                Number,
                Some((0.0, 1000.0)),
                "How slowly lights fall back",
            ),
            info(
                "rise_ms",
                "Rise time",
                Number,
                Some((0.0, 300.0)),
                "How slowly lights rise",
            ),
            info(
                "flash_limit",
                "Limit flashes",
                Bool,
                None,
                "At most 3 flashes a second",
            )
            .shown_if("mode", &["pulse"]),
            info(
                "background",
                "Background",
                Color,
                None,
                "The unlit part, and everything while there is no sound",
            ),
            info(
                "source",
                "Sound from",
                AudioSource,
                None,
                "What this layer listens to: the choice on the Audio page, or its own device or app",
            ),
        ],
        example: EffectSpec::Audio(AudioSpec::default()),
    }
}

/// One LED's place on the bar: its step `k` of `n` (along a zone a step is one LED;
/// across the LEDs by position, LEDs level with each other, such as a keyboard
/// column, share one), its position 0..1 along the bar and its palette colour.
#[derive(Clone, Copy)]
struct BarLed {
    k: f32,
    n: f32,
    pos: f32,
    color: Color,
}

/// Every LED's place on the bar, for the LEDs (and mask) it was worked out for.
struct Bar {
    layout_gen: u64,
    len: usize,
    masked: usize,
    leds: Vec<BarLed>,
}

impl Bar {
    /// LEDs closer than this along the bar count as level with each other.
    const LEVEL: f32 = 0.004;

    fn new(ctx: &RenderContext<'_>, direction: GaugeDirection, palette: &Palette) -> Self {
        let steps: Vec<(u32, u32)> = match direction {
            GaugeDirection::Along => ctx
                .leds
                .iter()
                .map(|l| (u32::from(l.index), u32::from(l.zone_len.max(1))))
                .collect(),
            _ => Self::steps(ctx, direction),
        };
        let leds = steps
            .into_iter()
            .map(|(k, n)| {
                let (k, n) = (k as f32, n as f32);
                let pos = if n > 1.0 {
                    (k / (n - 1.0)).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                BarLed {
                    k,
                    n,
                    pos,
                    color: palette.sample(pos),
                }
            })
            .collect();
        Self {
            layout_gen: ctx.layout_gen,
            len: ctx.leds.len(),
            masked: masked(ctx),
            leds,
        }
    }

    /// Steps across the LEDs the layer lights, by where they sit.
    fn steps(ctx: &RenderContext<'_>, direction: GaugeDirection) -> Vec<(u32, u32)> {
        let lit = |i: usize| ctx.mask.is_none_or(|m| m.get(i).copied().unwrap_or(false));
        let at = |l: &LedPoint| match direction {
            // A custom order is the gauge's own: the bars fill left to right.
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
        let count = count.max(1);
        step.into_iter().map(|k| (k, count)).collect()
    }

    fn fits(&self, ctx: &RenderContext<'_>) -> bool {
        self.layout_gen == ctx.layout_gen
            && self.len == ctx.leds.len()
            && self.masked == masked(ctx)
    }
}

fn masked(ctx: &RenderContext<'_>) -> usize {
    ctx.mask
        .map_or(usize::MAX, |m| m.iter().filter(|on| **on).count())
}

/// Moves a shown value towards `target` (clamped to 0..1): rises ease by `rise`
/// per frame, falls by `fall` (1: at once).
fn follow(shown: &mut f32, target: f32, rise: f32, fall: f32) {
    let target = if target.is_nan() {
        0.0
    } else {
        target.clamp(0.0, 1.0)
    };
    let k = if target >= *shown { rise } else { fall };
    *shown += (target - *shown) * k;
}

/// The share of the way to its target a value eased with time constant `tau`
/// (seconds) goes in `dt`: 1 without easing.
fn ease(tau: f32, dt: f32) -> f32 {
    if tau > 0.0 {
        1.0 - (-dt.max(0.0) / tau).exp()
    } else {
        1.0
    }
}

/// Whether `signal` is a beat: [`BEAT`], or the beat of an effect's own source.
pub fn is_beat(signal: &str) -> bool {
    signal == BEAT
        || signal
            .strip_prefix(SOURCE_PREFIX)
            .is_some_and(|rest| rest.ends_with(".beat"))
}

/// Flashes on the beat that can't set off a seizure (WCAG 2.3.1): at most
/// [`BeatLimit::PER_SECOND`] flashes a second (a beat sooner after the last flash
/// starts none), each rising over 60 ms, and while beats keep coming the light
/// never falls below 35 % of the last flash. It reads a beat signal (1 on a beat,
/// then falling) and gives the light to show, 0..1 and above as the beat was.
/// The engine puts every pulse on the beat and every binding to a beat through
/// one, so no page or script can leave it out.
#[derive(Clone, Debug)]
pub(crate) struct BeatLimit {
    /// The beat signal last frame: a jump above it is a new beat.
    last: f32,
    /// Seconds since the last flash started, and since the last beat came.
    since_flash: f32,
    since_beat: f32,
    /// How strong the last flash is, and where its rise started.
    peak: f32,
    from: f32,
    shown: f32,
}

impl BeatLimit {
    /// The most flashes a second.
    pub(crate) const PER_SECOND: f32 = 3.0;
    /// How long a flash takes to rise (seconds).
    const RISE: f32 = 0.06;
    /// The share of a flash's peak the light keeps while beats keep coming...
    const FLOOR: f32 = 0.35;
    /// ...that is, up to this long after the last beat (seconds).
    const HOLD: f32 = 0.5;
    /// How fast a flash falls (seconds): as the beat signal does.
    const FALL: f32 = 0.15;
    /// A rise of the beat signal by more than this is a new beat.
    const ONSET: f32 = 0.05;

    pub(crate) fn new() -> Self {
        Self {
            last: 0.0,
            since_flash: f32::INFINITY,
            since_beat: f32::INFINITY,
            peak: 0.0,
            from: 0.0,
            shown: 0.0,
        }
    }

    /// The light shown last frame.
    pub(crate) fn shown(&self) -> f32 {
        self.shown
    }

    /// The light for this frame, from the beat signal `beat` (missing: 0) and the
    /// frame time `dt` in seconds.
    pub(crate) fn step(&mut self, beat: f32, dt: f32) -> f32 {
        let beat = if beat.is_finite() { beat.max(0.0) } else { 0.0 };
        let dt = if dt.is_finite() { dt.max(0.0) } else { 0.0 };
        let rising = self.since_flash < Self::RISE;
        self.since_flash += dt;
        self.since_beat += dt;
        if beat > self.last + Self::ONSET {
            self.since_beat = 0.0;
            if self.since_flash >= 1.0 / Self::PER_SECOND {
                self.since_flash = 0.0;
                self.from = self.shown;
                self.peak = beat.max(self.shown);
            }
        }
        self.last = beat;
        self.shown = if self.since_flash < Self::RISE {
            self.from + (self.peak - self.from) * (self.since_flash / Self::RISE)
        } else if rising {
            // The rise ended within this frame: fall from the peak on.
            self.peak * (-(self.since_flash - Self::RISE) / Self::FALL).exp()
        } else {
            self.shown * (-dt / Self::FALL).exp()
        };
        if self.since_beat < Self::HOLD && self.since_flash >= Self::RISE {
            self.shown = self.shown.max(Self::FLOOR * self.peak);
        }
        self.shown
    }
}

/// The running `audio` effect.
pub(crate) struct AudioEffect {
    mode: AudioMode,
    palette: Palette,
    direction: GaugeDirection,
    pulse: PulseOn,
    sensitivity: f32,
    /// Fall and rise time constants in seconds.
    tau: f32,
    rise: f32,
    /// What a pulse on the beat goes through, unless its limit is off.
    limit: Option<BeatLimit>,
    background: Color,
    /// The signals read: the global ones, or those of the effect's own source.
    level: String,
    beat: String,
    band_names: Vec<String>,
    /// The values shown: the loudness or beat (level and pulse modes) and the bands.
    value: f32,
    bands: [f32; BAND_COUNT],
    bar: Option<Bar>,
}

impl AudioEffect {
    pub(crate) fn new(spec: AudioSpec) -> Result<Self, String> {
        let finite = |v: f32, fallback: f32| if v.is_finite() { v } else { fallback };
        if let Some(source) = &spec.source {
            source.validate()?;
        }
        let prefix = spec.source.as_ref().map(AudioSourceRef::signal_prefix);
        let name = |n: &str| source_signal(prefix.as_deref(), n);
        Ok(Self {
            level: name(LEVEL),
            beat: name(BEAT),
            band_names: BANDS.iter().map(|b| name(b)).collect(),
            mode: spec.mode,
            palette: Palette::from_spec(&spec.palette)?,
            direction: spec.direction,
            pulse: spec.pulse,
            sensitivity: finite(spec.sensitivity, 1.0).clamp(0.0, 16.0),
            tau: finite(spec.smoothing_ms, 0.0).clamp(0.0, 10_000.0) / 1000.0,
            rise: finite(spec.rise_ms, 0.0).clamp(0.0, 300.0) / 1000.0,
            limit: (spec.mode == AudioMode::Pulse && spec.pulse == PulseOn::Beat && spec.flash_limit)
                .then(BeatLimit::new),
            background: Color::from_rgb8(spec.background),
            value: 0.0,
            bands: [0.0; BAND_COUNT],
            bar: None,
        })
    }

    /// A signal as the effect shows it: missing counts as silence.
    fn read(&self, ctx: &RenderContext<'_>, name: &str) -> f32 {
        ctx.signals.get(name).unwrap_or(0.0) * self.sensitivity
    }

    /// The band value at `b` (0 = lowest band, 1 = highest), between band centres.
    fn band_at(&self, b: f32) -> f32 {
        let x = b.clamp(0.0, 1.0) * (BAND_COUNT - 1) as f32;
        let i = (x.floor() as usize).min(BAND_COUNT - 2);
        let f = x - i as f32;
        self.bands[i] + (self.bands[i + 1] - self.bands[i]) * f
    }
}

impl Effect for AudioEffect {
    fn render(&mut self, ctx: &RenderContext<'_>, out: &mut [Color]) {
        let fall = ease(self.tau, ctx.dt);
        let rise = ease(self.rise, ctx.dt);
        match self.mode {
            AudioMode::Level => {
                let v = self.read(ctx, &self.level);
                follow(&mut self.value, v, rise, fall);
            }
            AudioMode::Pulse => {
                let v = if let Some(limit) = &mut self.limit {
                    let beat = ctx.signals.get(&self.beat).unwrap_or(0.0);
                    limit.step(beat, ctx.dt) * self.sensitivity
                } else if self.pulse == PulseOn::Beat {
                    self.read(ctx, &self.beat)
                } else {
                    self.read(ctx, &self.level)
                };
                follow(&mut self.value, v, rise, fall);
            }
            AudioMode::Spectrum => {
                for i in 0..BAND_COUNT {
                    let v = self.read(ctx, &self.band_names[i]);
                    follow(&mut self.bands[i], v, rise, fall);
                }
            }
        }
        if !self.bar.as_ref().is_some_and(|b| b.fits(ctx)) {
            self.bar = Some(Bar::new(ctx, self.direction, &self.palette));
        }
        let Some(bar) = &self.bar else { return };
        let pulse = srgb_to_linear(self.value);
        for (o, l) in out.iter_mut().zip(&bar.leds) {
            *o = match self.mode {
                // Filled up to the loudness, with a soft edge one step wide.
                AudioMode::Level => self
                    .background
                    .lerp(l.color, (self.value * l.n - l.k).clamp(0.0, 1.0)),
                // Brightness eases in perceptual space, so quiet bands still show.
                AudioMode::Spectrum => self
                    .background
                    .lerp(l.color, srgb_to_linear(self.band_at(l.pos))),
                AudioMode::Pulse => self.background.lerp(l.color, pulse),
            };
        }
    }

    /// What is falling back falls on, as other colours.
    fn resume_from(&mut self, old: &mut dyn Effect) {
        if let Some(old) = same_kind::<Self>(old) {
            self.value = old.value;
            self.bands = old.bands;
            if let (Some(limit), Some(was)) = (&mut self.limit, &old.limit) {
                *limit = was.clone();
            }
        }
    }

    fn as_any_mut(&mut self) -> Option<&mut dyn Any> {
        Some(self)
    }
}

/// What a scene needs from the audio sources.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AudioDemand {
    /// The `audio.*` signals: an audio layer, or a binding to an audio signal.
    pub audio: bool,
    /// The `media.*` signals: a binding to `media.playing`.
    pub media: bool,
}

impl AudioDemand {
    pub fn any(self) -> bool {
        self.audio || self.media
    }

    fn add(&mut self, signal: &str) {
        self.audio |= signal.starts_with(AUDIO_PREFIX);
        self.media |= signal.starts_with(MEDIA_PREFIX);
    }
}

/// The bindable parameters of an effect. Every `bindable` parameter of the effect
/// catalogue must be here (a test checks), so a binding to an audio signal starts
/// the audio source.
fn effect_params(e: &EffectSpec) -> [Option<&Param>; 2] {
    match e {
        EffectSpec::Gradient { speed, .. }
        | EffectSpec::RainbowWave { speed, .. }
        | EffectSpec::SpectrumCycle { speed, .. }
        | EffectSpec::Plasma { speed, .. }
        | EffectSpec::Chase { speed, .. }
        | EffectSpec::Sweep { speed, .. }
        | EffectSpec::Rain { speed, .. }
        | EffectSpec::Watercolour { speed, .. } => [Some(speed), None],
        EffectSpec::Breathing { period, .. } => [Some(period), None],
        EffectSpec::Fire {
            intensity, speed, ..
        } => [Some(intensity), Some(speed)],
        EffectSpec::Gauge { value, .. } => [Some(value), None],
        EffectSpec::Solid { .. }
        | EffectSpec::Twinkle { .. }
        | EffectSpec::ScreenAmbience(_)
        | EffectSpec::Audio(_) => [None, None],
    }
}

/// What one layer needs: nothing unless it is enabled and visible (a constant
/// opacity of 0 counts as unused, as for screen capture).
fn layer_demand(l: &LayerSpec, demand: &mut AudioDemand) {
    if !l.enabled || matches!(l.opacity, Param::Const(o) if o <= 0.0) {
        return;
    }
    // An audio layer with its own source needs that source, not the global one.
    demand.audio |= matches!(&l.effect, EffectSpec::Audio(a) if a.source.is_none());
    demand.media |= l.in_album();
    let params = std::iter::once(&l.opacity).chain(effect_params(&l.effect).into_iter().flatten());
    for p in params {
        if let Param::Bound(b) = p {
            for signal in binding_signals(b) {
                demand.add(signal);
            }
        }
    }
}

/// Every signal a binding reads: its own, and the one it is combined with.
fn binding_signals(b: &Binding) -> impl Iterator<Item = &str> {
    std::iter::once(b.signal.as_str()).chain(b.combine.as_ref().map(|c| c.with.as_str()))
}

impl SceneSpec {
    /// What this scene needs from the audio sources: audio layers and bindings to
    /// `audio.*` or `media.*` signals in enabled, visible layers (linked layers,
    /// device scenes and group scenes).
    pub fn audio_demand(&self) -> AudioDemand {
        self.audio_demand_for(|_| true)
    }

    /// Like [`SceneSpec::audio_demand`], counting only the device scenes of devices
    /// for which `present` is true: the scene of a device that isn't connected draws
    /// nothing, so it needn't keep the audio source running.
    pub fn audio_demand_for(&self, present: impl Fn(&str) -> bool) -> AudioDemand {
        let mut demand = AudioDemand::default();
        for l in self.counted_layers(&present) {
            layer_demand(l, &mut demand);
        }
        demand
    }

    /// Whether an enabled reaction plays on the event of an enabled threshold on
    /// an `audio.*` signal ("On the beat"): such thresholds hear nothing unless
    /// the audio source runs, so it counts as using it.
    pub fn reacts_to_audio(&self, thresholds: &[crate::signals::ThresholdRule]) -> bool {
        thresholds.iter().any(|t| {
            t.enabled
                && t.signal.starts_with(AUDIO_PREFIX)
                && self.reactions.iter().any(|r| r.enabled && crate::signals::event_matches(&r.event, &t.event))
        })
    }

    /// The sources of audio layers that have their own (enabled and visible, in
    /// the layers [`SceneSpec::audio_demand_for`] counts), each once, by
    /// [`AudioSourceRef::key`].
    pub fn audio_sources_for(
        &self,
        present: impl Fn(&str) -> bool,
    ) -> std::collections::BTreeMap<String, AudioSourceRef> {
        let mut out = std::collections::BTreeMap::new();
        for l in self.counted_layers(&present) {
            if !l.enabled || matches!(l.opacity, Param::Const(o) if o <= 0.0) {
                continue;
            }
            if let EffectSpec::Audio(AudioSpec {
                source: Some(source),
                ..
            }) = &l.effect
            {
                out.entry(source.key()).or_insert_with(|| source.clone());
            }
        }
        out
    }

    /// The layers that draw: the scene's own, the device scenes of present
    /// devices, and the groups'.
    fn counted_layers<'a>(
        &'a self,
        present: &'a impl Fn(&str) -> bool,
    ) -> impl Iterator<Item = &'a LayerSpec> {
        let device_layers = self
            .devices
            .iter()
            .filter(|(id, _)| present(id))
            .flat_map(|(_, d)| d.all_layers());
        let group_layers = self.groups.values().flat_map(|g| g.all_layers());
        self.layers.iter().chain(device_layers).chain(group_layers)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::effects::build;
    use crate::scene::DeviceScene;
    use crate::signals::SignalBus;

    /// A strip of `n` LEDs across the canvas, left to right.
    fn strip(n: usize) -> Vec<LedPoint> {
        (0..n)
            .map(|i| LedPoint {
                x: (i as f32 + 0.5) / n as f32,
                y: 0.5,
                device: 0,
                zone: 0,
                index: i as u16,
                zone_len: n as u16,
            })
            .collect()
    }

    fn white() -> PaletteSpec {
        serde_json::from_str(r##"[{"pos":0,"color":"#ffffff"},{"pos":1,"color":"#ffffff"}]"##)
            .unwrap()
    }

    fn spec(mode: AudioMode) -> AudioSpec {
        AudioSpec {
            mode,
            palette: white(),
            ..AudioSpec::default()
        }
    }

    /// Renders `frames` frames of 1/60 s with the same signals; returns the last output.
    fn run(spec: &AudioSpec, leds: &[LedPoint], bus: &SignalBus, frames: usize) -> Vec<Color> {
        let mut e = AudioEffect::new(spec.clone()).unwrap();
        let mut out = vec![Color::TRANSPARENT; leds.len()];
        for f in 0..frames {
            e.render(
                &RenderContext::new(f as f64 / 60.0, 1.0 / 60.0, bus, leds),
                &mut out,
            );
        }
        out
    }

    fn lit(c: &Color) -> bool {
        c.r > 0.5
    }

    fn dark(c: &Color) -> bool {
        c.r + c.g + c.b < 1e-4
    }

    #[test]
    fn without_signals_every_mode_shows_the_background() {
        let bus = SignalBus::new();
        for mode in [AudioMode::Level, AudioMode::Spectrum, AudioMode::Pulse] {
            let out = run(&spec(mode), &strip(10), &bus, 30);
            assert!(
                out.iter().all(|c| dark(c) && c.a == 1.0),
                "{mode:?}: {out:?}"
            );
            let base = AudioSpec {
                background: Rgb::new(0, 0, 80),
                ..spec(mode)
            };
            let want = Color::from_rgb8(Rgb::new(0, 0, 80));
            let out = run(&base, &strip(10), &bus, 30);
            assert!(out.iter().all(|c| *c == want), "{mode:?}: {out:?}");
        }
    }

    #[test]
    fn garbage_signals_never_show_garbage() {
        let mut bus = SignalBus::new();
        // Out of range values clamp; the bus itself never stores NaN or infinity.
        bus.set(LEVEL, 7.0);
        bus.set(BEAT, -3.0);
        for name in BANDS {
            bus.set(name, 1e30);
        }
        for mode in [AudioMode::Level, AudioMode::Spectrum, AudioMode::Pulse] {
            let s = AudioSpec {
                sensitivity: f32::NAN,
                smoothing_ms: f32::INFINITY,
                ..spec(mode)
            };
            for c in run(&s, &strip(8), &bus, 10) {
                for v in [c.r, c.g, c.b, c.a] {
                    // (OKLab palette sampling may round a hair past 1.)
                    assert!(
                        v.is_finite() && (0.0..=1.0 + 1e-5).contains(&v),
                        "{mode:?}: {c:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn level_fills_a_bar_along_the_zone() {
        let mut bus = SignalBus::new();
        bus.set(LEVEL, 0.5);
        let out = run(&spec(AudioMode::Level), &strip(10), &bus, 1);
        let on: Vec<bool> = out.iter().map(lit).collect();
        assert_eq!(
            on,
            [
                true, true, true, true, true, false, false, false, false, false
            ]
        );
        bus.set(LEVEL, 1.0);
        assert!(
            run(&spec(AudioMode::Level), &strip(10), &bus, 1)
                .iter()
                .all(lit)
        );
        bus.set(LEVEL, 0.0);
        assert!(
            run(&spec(AudioMode::Level), &strip(10), &bus, 1)
                .iter()
                .all(dark)
        );
    }

    #[test]
    fn level_bar_runs_by_position_across_the_lit_leds() {
        // LEDs listed right to left; the bar fills from the left by where they sit.
        let mut leds = strip(4);
        leds.reverse();
        let mut bus = SignalBus::new();
        bus.set(LEVEL, 0.5);
        let s = AudioSpec {
            direction: GaugeDirection::LeftToRight,
            ..spec(AudioMode::Level)
        };
        let out = run(&s, &leds, &bus, 1);
        assert_eq!(
            out.iter().map(lit).collect::<Vec<_>>(),
            [false, false, true, true]
        );
    }

    #[test]
    fn spectrum_spreads_the_bands_from_bass_to_treble() {
        let mut bus = SignalBus::new();
        for (i, name) in BANDS.iter().enumerate() {
            // Loud bass, silent treble.
            bus.set(*name, if i < 8 { 1.0 } else { 0.0 });
        }
        let out = run(&spec(AudioMode::Spectrum), &strip(16), &bus, 1);
        assert!(out[..7].iter().all(lit), "{out:?}");
        assert!(out[9..].iter().all(dark), "{out:?}");
        // Brightness follows each band: half a band is dimmer than a full one,
        // brighter than none, and eased perceptually.
        for name in BANDS {
            bus.set(name, 0.5);
        }
        let half = run(&spec(AudioMode::Spectrum), &strip(16), &bus, 1);
        assert!(
            half.iter()
                .all(|c| (c.r - srgb_to_linear(0.5)).abs() < 1e-4),
            "{half:?}"
        );
    }

    #[test]
    fn spectrum_colours_follow_the_palette() {
        let mut bus = SignalBus::new();
        for name in BANDS {
            bus.set(name, 1.0);
        }
        let s = AudioSpec {
            palette: serde_json::from_str(
                r##"[{"pos":0,"color":"#ff0000"},{"pos":1,"color":"#0000ff"}]"##,
            )
            .unwrap(),
            ..spec(AudioMode::Spectrum)
        };
        let out = run(&s, &strip(16), &bus, 1);
        assert!(
            out[0].r > 0.99 && out[0].b < 0.01,
            "bass end red: {:?}",
            out[0]
        );
        assert!(
            out[15].b > 0.99 && out[15].r < 0.01,
            "treble end blue: {:?}",
            out[15]
        );
    }

    #[test]
    fn pulse_follows_the_beat_or_the_level() {
        let mut bus = SignalBus::new();
        bus.set(BEAT, 1.0);
        bus.set(LEVEL, 0.0);
        let unlimited = AudioSpec {
            flash_limit: false,
            ..spec(AudioMode::Pulse)
        };
        let beat = run(&unlimited, &strip(5), &bus, 1);
        assert!(beat.iter().all(|c| c.r > 0.99), "{beat:?}");
        let on_level = AudioSpec {
            pulse: PulseOn::Level,
            ..spec(AudioMode::Pulse)
        };
        assert!(run(&on_level, &strip(5), &bus, 1).iter().all(dark));
    }

    #[test]
    fn values_rise_at_once_and_fall_with_the_smoothing() {
        let leds = strip(3);
        let s = AudioSpec {
            smoothing_ms: 200.0,
            pulse: PulseOn::Level,
            ..spec(AudioMode::Pulse)
        };
        let mut e = AudioEffect::new(s).unwrap();
        let mut out = vec![Color::TRANSPARENT; 3];
        let mut bus = SignalBus::new();
        bus.set(LEVEL, 1.0);
        e.render(&RenderContext::new(0.0, 1.0 / 60.0, &bus, &leds), &mut out);
        assert!(out[0].r > 0.99, "a rise shows at once");
        // The sound stops (the signal goes away): the light falls smoothly.
        let quiet = SignalBus::new();
        let mut prev = out[0].r;
        for f in 0..60 {
            e.render(
                &RenderContext::new(f as f64 / 60.0, 1.0 / 60.0, &quiet, &leds),
                &mut out,
            );
            assert!(
                out[0].r <= prev && prev - out[0].r < 0.2,
                "frame {f}: {prev} -> {}",
                out[0].r
            );
            prev = out[0].r;
        }
        // After a second, e^-5 of the value is left: about black.
        assert!(prev < 0.01, "{prev}");
    }

    /// The brightness of a pulse on the beat over `secs` at 60 frames a second,
    /// with a beat every `gap` frames (1, falling as the beat signal does).
    fn beat_pulse(s: &AudioSpec, gap: usize, secs: f64) -> Vec<f32> {
        let leds = strip(2);
        let mut e = AudioEffect::new(s.clone()).unwrap();
        let mut out = vec![Color::TRANSPARENT; 2];
        let mut bus = SignalBus::new();
        let frames = (secs * 60.0) as usize;
        (0..frames)
            .map(|f| {
                let t = f as f64 / 60.0;
                let since = (f % gap) as f64 / 60.0;
                bus.set(BEAT, (-since / 0.15).exp() as f32);
                e.render(&RenderContext::new(t, 1.0 / 60.0, &bus, &leds), &mut out);
                out[0].r
            })
            .collect()
    }

    /// How many times the light rises again after it fell.
    fn dips(light: &[f32]) -> usize {
        let (mut dips, mut falling) = (0, false);
        for w in light.windows(2) {
            if w[1] < w[0] - 0.005 {
                falling = true;
            } else if w[1] > w[0] + 0.02 && falling {
                dips += 1;
                falling = false;
            }
        }
        dips
    }

    #[test]
    fn a_pulse_on_fast_beats_flashes_at_most_three_times_a_second() {
        let pulse = spec(AudioMode::Pulse);
        assert!(pulse.flash_limit, "on by default, old layers too");
        // Five beats a second, for four seconds.
        let light = beat_pulse(&pulse, 12, 4.0);
        assert!(dips(&light) <= 12, "{} dips: {light:?}", dips(&light));
        // While beats come it never gets darker than 35 % of a flash (in light).
        let lowest = light[30..].iter().copied().fold(1.0, f32::min);
        assert!(lowest >= srgb_to_linear(0.35) - 0.01, "{lowest}");
        // Without the limit every beat shows, from dark.
        let off = AudioSpec {
            flash_limit: false,
            ..pulse
        };
        let free = beat_pulse(&off, 12, 4.0);
        assert!(dips(&free) >= 18, "{} dips", dips(&free));
    }

    #[test]
    fn a_flash_on_the_beat_rises_over_60_ms_and_fades_when_the_beats_stop() {
        let light = beat_pulse(&spec(AudioMode::Pulse), 600, 1.5);
        assert!(light[0] < 0.01 && light[2] < 0.5, "{:?}", &light[..6]);
        assert!(light[4] > 0.85, "at its peak after 60 ms: {:?}", &light[..6]);
        assert!(light[89] < 0.01, "dark again: {}", light[89]);
    }

    #[test]
    fn rise_time_eases_level_and_pulse_rises() {
        let mut bus = SignalBus::new();
        bus.set(LEVEL, 1.0);
        let s = AudioSpec {
            rise_ms: 100.0,
            pulse: PulseOn::Level,
            ..spec(AudioMode::Pulse)
        };
        let first = run(&s, &strip(3), &bus, 1);
        assert!(first[0].r < 0.5, "{:?}", first[0]);
        assert!(run(&s, &strip(3), &bus, 60)[0].r > 0.99);
        let level = AudioSpec {
            rise_ms: 100.0,
            ..spec(AudioMode::Level)
        };
        let lit_now = run(&level, &strip(10), &bus, 1).iter().filter(|c| lit(c)).count();
        assert!(lit_now < 10, "{lit_now}");
    }

    #[test]
    fn sensitivity_scales_the_values() {
        let mut bus = SignalBus::new();
        bus.set(LEVEL, 0.25);
        let s = AudioSpec {
            sensitivity: 2.0,
            ..spec(AudioMode::Level)
        };
        let out = run(&s, &strip(10), &bus, 1);
        assert_eq!(out.iter().filter(|c| lit(c)).count(), 5, "{out:?}");
    }

    #[test]
    fn json_defaults_and_round_trip() {
        let s: EffectSpec = serde_json::from_str(r#"{"type":"audio"}"#).unwrap();
        assert_eq!(s, EffectSpec::Audio(AudioSpec::default()));
        let s: EffectSpec = serde_json::from_str(
            r##"{"type":"audio","mode":"pulse","pulse":"level","direction":"bottom_to_top",
                "palette":"fire","sensitivity":2,"smoothing_ms":150,"background":"#001020"}"##,
        )
        .unwrap();
        let EffectSpec::Audio(a) = &s else {
            panic!("{s:?}")
        };
        assert_eq!(
            (a.mode, a.pulse, a.direction),
            (
                AudioMode::Pulse,
                PulseOn::Level,
                GaugeDirection::BottomToTop
            )
        );
        let back: EffectSpec = serde_json::from_value(serde_json::to_value(&s).unwrap()).unwrap();
        assert_eq!(back, s);
        assert!(build(&s).is_ok());
        let bad = EffectSpec::Audio(AudioSpec {
            palette: PaletteSpec::preset("nope"),
            ..AudioSpec::default()
        });
        assert!(build(&bad).is_err(), "an unknown palette is an error");
    }

    #[test]
    fn catalog_entry_matches_the_spec() {
        let info = crate::effects::catalog()
            .into_iter()
            .find(|e| e.kind == "audio")
            .unwrap();
        let json = serde_json::to_value(&info).unwrap();
        let example = json["example"].as_object().unwrap();
        let params = json["params"].as_array().unwrap();
        // `source` is left out while it is the global choice.
        for p in params.iter().filter(|p| p["key"] != "source") {
            assert!(example.contains_key(p["key"].as_str().unwrap()), "{p}");
        }
        assert_eq!(example.len(), params.len(), "plus `type`, less `source`");
        // Every choice offers exactly what the spec accepts.
        for p in params.iter().filter(|p| p["kind"] == "choice") {
            for option in p["options"].as_array().unwrap() {
                let mut e = json["example"].clone();
                e[p["key"].as_str().unwrap()] = option.clone();
                assert!(
                    serde_json::from_value::<EffectSpec>(e).is_ok(),
                    "{} = {option}",
                    p["key"]
                );
            }
        }
    }

    /// A parameter bound to `signal`, as the website saves one.
    fn bound(signal: &str) -> Param {
        serde_json::from_value(serde_json::json!({ "signal": signal })).unwrap()
    }

    fn scene(layers: Vec<LayerSpec>) -> SceneSpec {
        SceneSpec {
            layers,
            ..Default::default()
        }
    }

    #[test]
    fn demand_comes_from_visible_audio_layers_and_bindings() {
        let solid = || LayerSpec::new("base", EffectSpec::Solid { color: Rgb::WHITE });
        let audio = || LayerSpec::new("audio", EffectSpec::Audio(AudioSpec::default()));
        assert_eq!(scene(vec![solid()]).audio_demand(), AudioDemand::default());
        assert_eq!(
            scene(vec![solid(), audio()]).audio_demand(),
            AudioDemand {
                audio: true,
                media: false
            }
        );
        // Hidden or invisible layers need nothing.
        let mut off = audio();
        off.enabled = false;
        assert!(!scene(vec![off]).audio_demand().any());
        let mut clear = audio();
        clear.opacity = Param::Const(0.0);
        assert!(!scene(vec![clear]).audio_demand().any());
        // A binding to an audio signal, or to the media session, anywhere in a layer.
        let mut fading = solid();
        fading.opacity = bound(BEAT);
        assert!(scene(vec![fading]).audio_demand().audio);
        let gauge = LayerSpec::new(
            "playing",
            EffectSpec::Gauge {
                value: bound(MEDIA_PLAYING),
                palette: PaletteSpec::preset("heat"),
                mode: crate::effects::GaugeMode::Color,
                direction: GaugeDirection::Along,
                order: Vec::new(),
                background: Rgb::BLACK,
            },
        );
        assert_eq!(
            scene(vec![gauge]).audio_demand(),
            AudioDemand {
                audio: false,
                media: true
            }
        );
        // Other signals don't count.
        let mut warm = solid();
        warm.opacity = bound("gpu.temp");
        assert!(!scene(vec![warm]).audio_demand().any());
        // Combined with a sound or media signal, they do.
        let combined = |with: &str| -> Param {
            serde_json::from_value(serde_json::json!({
                "signal": "gpu.temp", "combine": { "op": "max", "with": with }
            }))
            .unwrap()
        };
        let mut louder = solid();
        louder.opacity = combined(LEVEL);
        assert_eq!(
            scene(vec![louder]).audio_demand(),
            AudioDemand {
                audio: true,
                media: false
            }
        );
        let mut playing = solid();
        playing.opacity = combined(MEDIA_PLAYING);
        assert!(scene(vec![playing]).audio_demand().media);
        let mut cooler = solid();
        cooler.opacity = combined("cpu.temp");
        assert!(!scene(vec![cooler]).audio_demand().any());
    }

    #[test]
    fn device_scenes_count_only_while_their_device_is_present() {
        let mut s = SceneSpec::default();
        s.devices.insert(
            "strip".into(),
            DeviceScene::own(vec![LayerSpec::new(
                    "audio",
                    EffectSpec::Audio(AudioSpec::default()),
                )], false),
        );
        assert!(s.audio_demand().audio);
        assert!(
            !s.audio_demand_for(|id| id != "strip").audio,
            "the strip isn't connected"
        );
        let mut g = SceneSpec::default();
        g.groups.insert(
            "memory".into(),
            DeviceScene::own(vec![LayerSpec::new(
                    "audio",
                    EffectSpec::Audio(AudioSpec::default()),
                )], false),
        );
        assert!(g.audio_demand().audio);
    }

    #[test]
    fn sources_have_stable_keys_tags_and_json() {
        let mic = AudioSourceRef::Input {
            id: "{0.0.1.00000000}.{abc}".into(),
            name: "Microphone (USB)".into(),
        };
        assert_eq!(mic.key(), "input:{0.0.1.00000000}.{abc}");
        assert_eq!(mic.label(), "Microphone (USB)");
        // The name doesn't change what it is.
        let renamed = AudioSourceRef::Input {
            id: "{0.0.1.00000000}.{abc}".into(),
            name: "Mic".into(),
        };
        assert_eq!(renamed.tag(), mic.tag());
        assert_eq!(mic.tag().len(), 8);
        assert_ne!(mic.tag(), AudioSourceRef::DefaultInput.tag());
        let app = AudioSourceRef::App {
            exe: "Spotify.exe".into(),
            name: String::new(),
        };
        assert_eq!(app.key(), "app:spotify.exe");
        assert_eq!(app.label(), "Spotify.exe");
        assert_eq!(
            serde_json::to_value(&app).unwrap(),
            serde_json::json!({ "kind": "app", "exe": "Spotify.exe", "name": "" })
        );
        let back: AudioSourceRef =
            serde_json::from_value(serde_json::json!({ "kind": "default_output" })).unwrap();
        assert_eq!(back, AudioSourceRef::DefaultOutput);
        assert!(
            AudioSourceRef::Output {
                id: " ".into(),
                name: String::new()
            }
            .validate()
            .is_err()
        );
        let p = mic.signal_prefix();
        assert!(p.starts_with(SOURCE_PREFIX) && p.ends_with('.'));
        assert_eq!(source_signal(Some(&p), LEVEL), format!("{p}level"));
        assert_eq!(source_signal(Some(&p), BANDS[3]), format!("{p}band.3"));
        assert_eq!(source_signal(None, BEAT), BEAT);
    }

    #[test]
    fn an_effect_with_its_own_source_reads_its_signals() {
        let leds = strip(10);
        let mic = AudioSourceRef::DefaultInput;
        let spec = AudioSpec {
            source: Some(mic.clone()),
            ..spec(AudioMode::Pulse)
        };
        // The global sound is loud, the microphone's quiet: the layer stays dark.
        let mut bus = SignalBus::new();
        bus.set(BEAT, 1.0);
        assert!(run(&spec, &leds, &bus, 3).iter().all(dark));
        bus.set(source_signal(Some(&mic.signal_prefix()), BEAT), 1.0);
        assert!(run(&spec, &leds, &bus, 6).iter().all(lit));
        // It needs its own source, not the global one.
        let s = scene(vec![LayerSpec::new("mic", EffectSpec::Audio(spec.clone()))]);
        assert!(!s.audio_demand().audio);
        let sources = s.audio_sources_for(|_| true);
        assert_eq!(sources.into_values().collect::<Vec<_>>(), [mic]);
        let mut off = LayerSpec::new("mic", EffectSpec::Audio(spec));
        off.enabled = false;
        assert!(scene(vec![off]).audio_sources_for(|_| true).is_empty());
    }

    /// Every bindable parameter in the catalogue starts the audio source when bound
    /// to an audio signal: guards `effect_params` against new parameters.
    #[test]
    fn every_bindable_parameter_is_seen() {
        for info in crate::effects::catalog() {
            for p in info
                .params
                .iter()
                .filter(|p| matches!(p.kind, ParamKind::Bindable))
            {
                let mut json = serde_json::to_value(&info.example).unwrap();
                json[p.key] = serde_json::json!({ "signal": LEVEL });
                let effect: EffectSpec = serde_json::from_value(json).unwrap();
                let demand = scene(vec![LayerSpec::new("x", effect)]).audio_demand();
                assert!(
                    demand.audio,
                    "{}.{} bound to {LEVEL} isn't seen",
                    info.kind, p.key
                );
            }
        }
    }

    #[test]
    fn render_cost_is_small() {
        let leds = strip(300);
        let mut bus = SignalBus::new();
        for (i, name) in BANDS.iter().enumerate() {
            bus.set(*name, i as f32 / 16.0);
        }
        bus.set(LEVEL, 0.6);
        for mode in [AudioMode::Level, AudioMode::Spectrum, AudioMode::Pulse] {
            let s = AudioSpec {
                smoothing_ms: 100.0,
                direction: GaugeDirection::LeftToRight,
                ..AudioSpec {
                    mode,
                    ..AudioSpec::default()
                }
            };
            let mut e = AudioEffect::new(s).unwrap();
            let mut out = vec![Color::TRANSPARENT; leds.len()];
            let n = 500;
            let t = std::time::Instant::now();
            for f in 0..n {
                e.render(
                    &RenderContext::new(f as f64 / 60.0, 1.0 / 60.0, &bus, &leds),
                    &mut out,
                );
            }
            let us = t.elapsed().as_secs_f64() * 1e6 / n as f64;
            eprintln!("{mode:?}, 300 LEDs: {us:.1} us per frame");
            let budget = if cfg!(debug_assertions) {
                3000.0
            } else {
                100.0
            };
            assert!(us < budget, "{mode:?}: {us} us");
        }
    }
}
