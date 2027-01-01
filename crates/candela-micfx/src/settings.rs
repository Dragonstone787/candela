//! The settings of one microphone's chain: each stage with its switch and values,
//! the limits of every value (for checks and the website's sliders) and the three
//! presets. An output's chain has its own settings (`output.rs`) with the same
//! equaliser, compressor and limiter, and a gain at the end, with the same limits
//! (its gain's are its own).
//!
//! A stage that is missing from a file, or a value missing from a stage, takes its
//! default: the "Clean voice" preset's ([`Settings::default`]); settings from
//! before the input gain are read as that version meant them ([`Settings`]). Values outside
//! their limits are refused by [`Settings::check`] (the service, before it saves
//! them) and pulled inside by [`Settings::sanitized`] (a host, before it runs
//! them: a file is never trusted).

use serde::{Deserialize, Serialize};

pub use crate::eq::{Band, BandKind, Bands, Equaliser, MAX_BANDS};

/// The low cut's two frequencies.
pub const LOW_CUT_HZ: [u16; 2] = [80, 120];

/// A value's limits, its step and its unit, as the website shows it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Limit {
    pub min: f32,
    pub max: f32,
    pub step: f32,
    /// "dB", "Hz", "ms", ":1" (a ratio), "%", or "" (Q).
    pub unit: &'static str,
}

impl Limit {
    const fn new(min: f32, max: f32, step: f32, unit: &'static str) -> Self {
        Self { min, max, step, unit }
    }

    /// `v` inside the limits; a value that isn't a number becomes `fallback`.
    pub fn clamp(&self, v: f32, fallback: f32) -> f32 {
        if v.is_nan() { fallback } else { v.clamp(self.min, self.max) }
    }

    pub fn contains(&self, v: f32) -> bool {
        v >= self.min && v <= self.max
    }
}

/// The limits of every value, by its path in the settings (`gate.threshold_db`);
/// the equaliser's bands share theirs (`eq.hz`, `eq.gain_db`, `eq.q` for
/// `eq.bands.0.hz` and so on).
pub const LIMITS: &[(&str, Limit)] = &[
    ("input_gain.db", Limit::new(-24.0, 36.0, 0.5, "dB")),
    ("input_gain.target_db", Limit::new(-36.0, -10.0, 1.0, "dB")),
    ("declick.strength", Limit::new(0.0, 100.0, 1.0, "%")),
    ("noise.reduction_db", Limit::new(0.0, 60.0, 1.0, "dB")),
    ("noise.pause_db", Limit::new(0.0, 60.0, 1.0, "dB")),
    ("noise.expand_db", Limit::new(0.0, 40.0, 1.0, "dB")),
    ("gate.threshold_db", Limit::new(-80.0, 0.0, 1.0, "dB")),
    ("gate.attack_ms", Limit::new(0.1, 50.0, 0.1, "ms")),
    ("gate.hold_ms", Limit::new(0.0, 1000.0, 5.0, "ms")),
    ("gate.release_ms", Limit::new(5.0, 2000.0, 5.0, "ms")),
    ("gate.range_db", Limit::new(0.0, 80.0, 1.0, "dB")),
    ("eq.hz", Limit::new(20.0, 20000.0, 1.0, "Hz")),
    ("eq.gain_db", Limit::new(-18.0, 18.0, 0.5, "dB")),
    ("eq.q", Limit::new(0.1, 10.0, 0.01, "")),
    ("compressor.threshold_db", Limit::new(-60.0, 0.0, 1.0, "dB")),
    ("compressor.ratio", Limit::new(1.0, 20.0, 0.1, ":1")),
    ("compressor.attack_ms", Limit::new(0.1, 200.0, 0.1, "ms")),
    ("compressor.release_ms", Limit::new(5.0, 2000.0, 5.0, "ms")),
    ("compressor.knee_db", Limit::new(0.0, 24.0, 0.5, "dB")),
    ("compressor.makeup_db", Limit::new(0.0, 24.0, 0.5, "dB")),
    ("limiter.ceiling_db", Limit::new(-24.0, 0.0, 0.1, "dB")),
];

/// What an output's values are held to where they differ from a microphone's,
/// and its gain's: sound that goes into someone's ears is never boosted by more
/// than 12 dB, by the gain or by an equaliser band (docs/protocols/windows-render-apo.md,
/// section 6, whose proposal these are: the gain from -30 to +12 dB, each band
/// within ±12 dB).
pub const OUTPUT_LIMITS: &[(&str, Limit)] = &[
    ("eq.gain_db", Limit::new(-12.0, 12.0, 0.5, "dB")),
    ("gain.db", Limit::new(-30.0, 12.0, 0.5, "dB")),
    ("pre_gain.db", Limit::new(-30.0, 12.0, 0.5, "dB")),
];

/// The path `path`'s limits are kept under: a band's value under the entry the
/// bands share; `None` for a band past the last.
fn shared_path(path: &str) -> Option<String> {
    match path.strip_prefix("eq.bands.").and_then(|rest| rest.split_once('.')) {
        Some((i, field)) if i.parse::<usize>().is_ok_and(|i| i < MAX_BANDS) => Some(format!("eq.{field}")),
        Some(_) => None,
        None => Some(path.to_string()),
    }
}

/// The limits of the value at `path` (a band's by the entries the bands share).
pub fn limit(path: &str) -> Option<Limit> {
    let shared = shared_path(path)?;
    LIMITS.iter().find(|(p, _)| *p == shared).map(|(_, l)| *l)
}

/// The limits of an output's value at `path`: [`OUTPUT_LIMITS`] where they
/// differ, else a microphone's.
pub fn output_limit(path: &str) -> Option<Limit> {
    let shared = shared_path(path)?;
    OUTPUT_LIMITS.iter().find(|(p, _)| *p == shared).map(|(_, l)| *l).or_else(|| limit(path))
}

/// An output's last stage: a gain (and the gain after the limiter of
/// 0.1.19-beta.8's microphones and earlier).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Gain {
    pub on: bool,
    pub db: f32,
}

impl Default for Gain {
    fn default() -> Self {
        Self { on: true, db: 0.0 }
    }
}

/// Stage 1: a microphone's input gain, set by hand or automatic. It comes first,
/// so every stage after it works on the voice at a known level: the noise
/// remover (DeepFilterNet takes more of a quiet voice away with the noise), the
/// gate's threshold, the compressor and the limiter, which catches what a
/// boost takes past its ceiling.
///
/// Automatic (`auto`), it listens to the voice after the noise removal, only
/// while someone speaks, and turns the gain slowly (a few dB a second, faster
/// while it first finds the level) until the voice is at `target_db`, between
/// [`AUTO_MIN_DB`] and [`AUTO_MAX_DB`]; in pauses it stays where it is, so the
/// noise between words is never turned up. By hand it is `db`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct InputGain {
    pub on: bool,
    /// The gain by hand, dB; with `auto`, where the automatic level starts.
    pub db: f32,
    /// The level is set automatically, to `target_db`.
    pub auto: bool,
    /// How loud the voice is made with `auto`: its level while speaking (the
    /// RMS of its 10 ms blocks), dBFS.
    pub target_db: f32,
}

/// The automatic level's range, dB.
pub const AUTO_MIN_DB: f32 = -20.0;
pub const AUTO_MAX_DB: f32 = 30.0;

impl Default for InputGain {
    fn default() -> Self {
        Self { on: true, db: 0.0, auto: true, target_db: -20.0 }
    }
}

impl InputGain {
    /// The gain by hand, without the automatic level (settings from before it).
    pub const fn manual(on: bool, db: f32) -> Self {
        Self { on, db, auto: false, target_db: -20.0 }
    }
}

/// Stage 2: a high-pass filter (12 dB per octave) that takes out rumble and
/// handling noise.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LowCut {
    pub on: bool,
    /// 80 or 120 Hz ([`LOW_CUT_HZ`]).
    pub hz: u16,
}

impl Default for LowCut {
    fn default() -> Self {
        Self { on: true, hz: 80 }
    }
}

/// Stage 3: click removal. Short clicks (a mouse button, a key, a lip smack)
/// are found by how far they stand out from what the voice around them predicts
/// and filled in from the sound on both sides; anything that lasts, as a
/// consonant does, is left alone.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Declick {
    pub on: bool,
    /// How readily a sound counts as a click, 0 to 100 %: higher catches softer
    /// clicks.
    pub strength: f32,
}

impl Default for Declick {
    fn default() -> Self {
        Self { on: true, strength: 50.0 }
    }
}

/// How noise is removed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoiseMode {
    Off,
    /// RNNoise: little CPU.
    Light,
    /// DeepFilterNet 3: better, more CPU.
    Strong,
}

/// Stage 4: noise removal, at most `reduction_db` deep while someone speaks
/// (DeepFilterNet's attenuation limit, and for RNNoise the dry sound mixed back
/// in to the same ceiling: some of the room left keeps a voice natural), and
/// `pause_db` deeper while nobody does, judged by the remover frame by frame.
///
/// What the remover keeps between words (a quiet room it takes for no noise at
/// all, a voice further away, music, a key's click) is turned down by up to
/// `expand_db` more: a downward expander after the remover, opened by the
/// remover's own judgement that the user speaks (and only by a sound near the
/// user's voice's level), never by a click.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NoiseRemoval {
    pub mode: NoiseMode,
    pub reduction_db: f32,
    pub pause_db: f32,
    /// How far the expander turns down what is left between words, at most, dB;
    /// 0 is none.
    pub expand_db: f32,
}

impl Default for NoiseRemoval {
    fn default() -> Self {
        NoiseStrength::Medium.removal().unwrap_or(NoiseRemoval { mode: NoiseMode::Strong, reduction_db: 24.0, pause_db: 24.0, expand_db: 25.0 })
    }
}

impl NoiseRemoval {
    /// Whether these settings remove noise at all: a remover, and a reduction of
    /// at least 0.5 dB (less is none, and the stage stays dry).
    pub fn on(&self) -> bool {
        self.mode != NoiseMode::Off && self.reduction_db >= 0.5
    }

    /// The strength these settings are exactly, `None` for any other mode and
    /// reduction ("custom"). Noise removal that is off is [`NoiseStrength::Off`]
    /// whatever its reduction.
    pub fn strength(&self) -> Option<NoiseStrength> {
        if !self.on() {
            return Some(NoiseStrength::Off);
        }
        NoiseStrength::ALL.into_iter().find(|s| s.removal().is_some_and(|r| r == *self))
    }
}

/// Noise removal's four strengths, as the effects window offers them: each a
/// remover, a reduction, the pauses' and the expander's ([`NoiseRemoval`], which
/// stays the setting, so any other values can still be set exactly). Medium is Clean
/// voice's. All three use DeepFilterNet; RNNoise (Light) stays for a slow PC,
/// set by hand.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoiseStrength {
    Off,
    /// The noise turned well down, a little of the room left around the voice.
    Low,
    /// The noise gone in pauses, and mostly while speaking.
    Medium,
    /// All the noise the model finds taken away; a voice in a loud room may
    /// sound a little processed.
    High,
}

impl NoiseStrength {
    pub const ALL: [NoiseStrength; 4] = [NoiseStrength::Off, NoiseStrength::Low, NoiseStrength::Medium, NoiseStrength::High];

    pub fn id(self) -> &'static str {
        match self {
            NoiseStrength::Off => "off",
            NoiseStrength::Low => "low",
            NoiseStrength::Medium => "medium",
            NoiseStrength::High => "high",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            NoiseStrength::Off => "Off",
            NoiseStrength::Low => "Low",
            NoiseStrength::Medium => "Medium",
            NoiseStrength::High => "High",
        }
    }

    pub fn from_id(id: &str) -> Option<NoiseStrength> {
        NoiseStrength::ALL.into_iter().find(|s| s.id() == id)
    }

    /// Its remover and reduction; `None` for Off, which keeps the reduction it
    /// finds ([`NoiseStrength::apply`]).
    pub fn removal(self) -> Option<NoiseRemoval> {
        match self {
            NoiseStrength::Off => None,
            NoiseStrength::Low => Some(NoiseRemoval { mode: NoiseMode::Strong, reduction_db: 12.0, pause_db: 12.0, expand_db: 15.0 }),
            NoiseStrength::Medium => Some(NoiseRemoval { mode: NoiseMode::Strong, reduction_db: 24.0, pause_db: 24.0, expand_db: 25.0 }),
            NoiseStrength::High => Some(NoiseRemoval { mode: NoiseMode::Strong, reduction_db: 40.0, pause_db: 40.0, expand_db: 40.0 }),
        }
    }

    /// `noise` set to this strength: Off switches the remover off and keeps the
    /// reductions.
    pub fn apply(self, noise: &mut NoiseRemoval) {
        match self.removal() {
            Some(r) => *noise = r,
            None => noise.mode = NoiseMode::Off,
        }
    }
}

/// What opens the gate.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GateMode {
    /// A voice: sound that stands out from the background noise for longer than
    /// a click, and is above the threshold.
    #[default]
    Voice,
    /// Any sound above the threshold.
    Level,
}

/// Stage 5: a noise gate. It listens to the sound before noise removal, 30 ms
/// ahead of what it turns down, so it is open before a word starts; it stays open
/// for the hold time after the sound stops, then closes over the release time,
/// turning the sound down by the range.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Gate {
    pub on: bool,
    pub mode: GateMode,
    /// The quietest sound that opens it, in dB below full scale.
    pub threshold_db: f32,
    /// How long it takes to open fully.
    pub attack_ms: f32,
    pub hold_ms: f32,
    /// How long it takes to close.
    pub release_ms: f32,
    /// How far it closes: the sound is turned down this much.
    pub range_db: f32,
}

impl Default for Gate {
    fn default() -> Self {
        // The automatic level puts a voice near -20 dBFS: -50 dBFS is well under
        // its quiet syllables, and over what noise removal leaves.
        Self { on: false, mode: GateMode::Voice, threshold_db: -50.0, attack_ms: 2.0, hold_ms: 300.0, release_ms: 250.0, range_db: 10.0 }
    }
}

/// Stage 7: a compressor with a soft knee and make-up gain.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Compressor {
    pub on: bool,
    pub threshold_db: f32,
    pub ratio: f32,
    pub attack_ms: f32,
    pub release_ms: f32,
    pub knee_db: f32,
    pub makeup_db: f32,
}

impl Default for Compressor {
    fn default() -> Self {
        Self { on: true, threshold_db: -20.0, ratio: 2.5, attack_ms: 10.0, release_ms: 150.0, knee_db: 6.0, makeup_db: 3.0 }
    }
}

/// Stage 8, the last: a limiter that never lets the sound above its ceiling.
/// Off, a microphone's still holds the sound to full scale (0 dBFS), which
/// leaves anything a microphone can send untouched.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Limiter {
    pub on: bool,
    /// dB below full scale.
    pub ceiling_db: f32,
}

impl Default for Limiter {
    fn default() -> Self {
        Self { on: true, ceiling_db: -1.0 }
    }
}

/// One microphone's chain, in the order it runs. The default is the "Clean
/// voice" preset.
///
/// Settings from earlier versions are read as they were meant ([`Stored`]):
///
/// - Saved before the automatic level and the pauses' noise removal
///   (0.1.19-beta.9 to beta.22, with an `input_gain` without `auto`): one of that
///   version's presets left as it was becomes that preset as it is now; otherwise
///   every value stays, the input gain by hand, and a noise removal that was one
///   of that version's strengths becomes the same strength as it is now (others
///   keep their values, without the pauses' removal, as they ran).
/// - Saved before the input gain (0.1.19-beta.8 and earlier, which had a gain
///   after the limiter, `gain`, and no `input_gain`): what they lacked takes that
///   version's defaults; if they were one of its presets unchanged they become
///   that preset as it is now; otherwise the old gain becomes the input gain and
///   the compressor's and gate's thresholds move by as much, so they act on the
///   same sound as before and the voice comes out as loud (louder than the
///   limiter's ceiling it can no longer go, which was clipping).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(from = "Stored")]
pub struct Settings {
    pub input_gain: InputGain,
    pub low_cut: LowCut,
    pub declick: Declick,
    pub noise: NoiseRemoval,
    pub gate: Gate,
    pub eq: Equaliser,
    pub compressor: Compressor,
    pub limiter: Limiter,
}

/// Settings as a file or the service's configuration has them: any stage may
/// be missing, those from before the input gain have `gain` instead, and those
/// from before the automatic level have an `input_gain` without `auto` (and a
/// noise removal without `pause_db`).
#[derive(Default, Deserialize)]
#[serde(default)]
struct Stored {
    input_gain: Option<StoredInputGain>,
    low_cut: Option<LowCut>,
    declick: Option<Declick>,
    noise: Option<StoredNoise>,
    gate: Option<Gate>,
    eq: Option<Equaliser>,
    compressor: Option<Compressor>,
    limiter: Option<Limiter>,
    /// The gain after the limiter, before the input gain.
    gain: Option<Gain>,
}

/// An input gain as stored: `auto` is missing in one from before it.
#[derive(Default, Deserialize)]
#[serde(default)]
struct StoredInputGain {
    on: Option<bool>,
    db: Option<f32>,
    auto: Option<bool>,
    target_db: Option<f32>,
}

/// A noise removal as stored: `pause_db` is missing in one from before it
/// (0.1.19-beta.22 and earlier), `expand_db` in one from before the expander
/// (0.1.19-beta.23 and earlier).
#[derive(Default, Deserialize)]
#[serde(default)]
struct StoredNoise {
    mode: Option<NoiseMode>,
    reduction_db: Option<f32>,
    pause_db: Option<f32>,
    expand_db: Option<f32>,
}

impl StoredNoise {
    /// The values it has, the others `d`'s.
    fn or(&self, d: NoiseRemoval) -> NoiseRemoval {
        NoiseRemoval {
            mode: self.mode.unwrap_or(d.mode),
            reduction_db: self.reduction_db.unwrap_or(d.reduction_db),
            pause_db: self.pause_db.unwrap_or(d.pause_db),
            expand_db: self.expand_db.unwrap_or(d.expand_db),
        }
    }
}

impl From<Stored> for Settings {
    fn from(s: Stored) -> Settings {
        let Some(ig) = &s.input_gain else {
            return Before::from(s).migrated();
        };
        let Some(auto) = ig.auto else {
            return beta22::migrated(&s);
        };
        if s.noise.as_ref().is_some_and(|n| n.expand_db.is_none()) {
            return beta23::migrated(&s);
        }
        let d = Settings::default();
        Settings {
            input_gain: InputGain {
                on: ig.on.unwrap_or(d.input_gain.on),
                db: ig.db.unwrap_or(d.input_gain.db),
                auto,
                target_db: ig.target_db.unwrap_or(d.input_gain.target_db),
            },
            low_cut: s.low_cut.unwrap_or(d.low_cut),
            declick: s.declick.unwrap_or(d.declick),
            noise: s.noise.as_ref().map_or(d.noise, |n| n.or(d.noise)),
            gate: s.gate.unwrap_or(d.gate),
            eq: s.eq.unwrap_or(d.eq),
            compressor: s.compressor.unwrap_or(d.compressor),
            limiter: s.limiter.unwrap_or(d.limiter),
        }
    }
}

/// Settings of 0.1.19-beta.9 to beta.22: an input gain by hand only, noise
/// removal without the pauses', and that version's presets and strengths.
mod beta22 {
    use super::*;

    /// That version's Clean voice, its defaults.
    pub(super) fn clean_voice() -> Settings {
        Settings {
            input_gain: InputGain::manual(true, 0.0),
            low_cut: LowCut { on: true, hz: 80 },
            declick: Declick { on: true, strength: 50.0 },
            noise: NoiseRemoval { mode: NoiseMode::Strong, reduction_db: 18.0, pause_db: 0.0, expand_db: 0.0 },
            gate: Gate { on: false, mode: GateMode::Voice, threshold_db: -60.0, attack_ms: 2.0, hold_ms: 300.0, release_ms: 250.0, range_db: 10.0 },
            eq: Equaliser::default(),
            compressor: Compressor { on: true, threshold_db: -20.0, ratio: 2.5, attack_ms: 10.0, release_ms: 150.0, knee_db: 6.0, makeup_db: 3.0 },
            limiter: Limiter { on: true, ceiling_db: -1.0 },
        }
    }

    fn presets() -> [(Preset, Settings); 3] {
        let clean = clean_voice();
        let mut off = clean;
        off.input_gain.on = false;
        off.low_cut.on = false;
        off.declick.on = false;
        off.noise.mode = NoiseMode::Off;
        off.gate.on = false;
        off.eq.on = false;
        off.compressor.on = false;
        off.limiter.on = false;
        let broadcast = Settings {
            gate: Gate { on: true, mode: GateMode::Voice, threshold_db: -55.0, attack_ms: 2.0, hold_ms: 300.0, release_ms: 200.0, range_db: 12.0 },
            eq: Equaliser {
                on: true,
                bands: crate::eq::Legacy {
                    low_shelf: crate::eq::LegacyBand { hz: 100.0, gain_db: 2.0, q: 0.71 },
                    peak_1: crate::eq::LegacyBand { hz: 300.0, gain_db: -2.0, q: 1.0 },
                    peak_2: crate::eq::LegacyBand { hz: 3500.0, gain_db: 2.0, q: 1.0 },
                    high_shelf: crate::eq::LegacyBand { hz: 10000.0, gain_db: 1.5, q: 0.71 },
                }
                .bands(),
            },
            compressor: Compressor { on: true, threshold_db: -24.0, ratio: 3.0, attack_ms: 5.0, release_ms: 120.0, knee_db: 8.0, makeup_db: 5.0 },
            ..clean
        };
        [(Preset::CleanVoice, clean), (Preset::Off, off), (Preset::Broadcast, broadcast)]
    }

    /// That version's strengths.
    fn strength(n: &NoiseRemoval) -> Option<NoiseStrength> {
        let (mode, db) = (n.mode, n.reduction_db);
        match mode {
            NoiseMode::Light if db == 12.0 => Some(NoiseStrength::Low),
            NoiseMode::Strong if db == 18.0 => Some(NoiseStrength::Medium),
            NoiseMode::Strong if db == 30.0 => Some(NoiseStrength::High),
            _ => None,
        }
    }

    /// `s` in this version: see [`Settings`].
    pub(super) fn migrated(s: &Stored) -> Settings {
        let d = clean_voice();
        let ig = s.input_gain.as_ref();
        let old = Settings {
            input_gain: InputGain::manual(ig.and_then(|g| g.on).unwrap_or(true), ig.and_then(|g| g.db).unwrap_or(0.0)),
            low_cut: s.low_cut.unwrap_or(d.low_cut),
            declick: s.declick.unwrap_or(d.declick),
            noise: s.noise.as_ref().map_or(d.noise, |n| n.or(d.noise)),
            gate: s.gate.unwrap_or(d.gate),
            eq: s.eq.unwrap_or(d.eq),
            compressor: s.compressor.unwrap_or(d.compressor),
            limiter: s.limiter.unwrap_or(d.limiter),
        };
        if let Some((p, _)) = presets().into_iter().find(|(_, b)| *b == old) {
            return p.settings();
        }
        let mut new = old;
        if let Some(st) = strength(&old.noise) {
            st.apply(&mut new.noise);
        }
        new
    }
}

/// Settings of 0.1.19-beta.23: noise removal without the expander, and that
/// version's presets and strengths.
mod beta23 {
    use super::*;

    /// That version's noise removal at Medium, Clean voice's.
    const MEDIUM: NoiseRemoval = NoiseRemoval { mode: NoiseMode::Strong, reduction_db: 24.0, pause_db: 24.0, expand_db: 0.0 };

    /// That version's Clean voice, its defaults.
    pub(super) fn clean_voice() -> Settings {
        Settings {
            input_gain: InputGain { on: true, db: 0.0, auto: true, target_db: -20.0 },
            low_cut: LowCut { on: true, hz: 80 },
            declick: Declick { on: true, strength: 50.0 },
            noise: MEDIUM,
            gate: Gate { on: false, mode: GateMode::Voice, threshold_db: -50.0, attack_ms: 2.0, hold_ms: 300.0, release_ms: 250.0, range_db: 10.0 },
            eq: Equaliser::default(),
            compressor: Compressor { on: true, threshold_db: -20.0, ratio: 2.5, attack_ms: 10.0, release_ms: 150.0, knee_db: 6.0, makeup_db: 3.0 },
            limiter: Limiter { on: true, ceiling_db: -1.0 },
        }
    }

    fn presets() -> [(Preset, Settings); 3] {
        let clean = clean_voice();
        let mut off = clean;
        off.input_gain.on = false;
        off.low_cut.on = false;
        off.declick.on = false;
        off.noise.mode = NoiseMode::Off;
        off.gate.on = false;
        off.eq.on = false;
        off.compressor.on = false;
        off.limiter.on = false;
        let broadcast = Settings {
            eq: Equaliser {
                on: true,
                bands: crate::eq::Legacy {
                    low_shelf: crate::eq::LegacyBand { hz: 100.0, gain_db: 2.0, q: 0.71 },
                    peak_1: crate::eq::LegacyBand { hz: 300.0, gain_db: -2.0, q: 1.0 },
                    peak_2: crate::eq::LegacyBand { hz: 3500.0, gain_db: 2.0, q: 1.0 },
                    high_shelf: crate::eq::LegacyBand { hz: 10000.0, gain_db: 1.5, q: 0.71 },
                }
                .bands(),
            },
            compressor: Compressor { on: true, threshold_db: -24.0, ratio: 3.0, attack_ms: 5.0, release_ms: 120.0, knee_db: 8.0, makeup_db: 5.0 },
            ..clean
        };
        [(Preset::CleanVoice, clean), (Preset::Off, off), (Preset::Broadcast, broadcast)]
    }

    /// That version's strengths.
    pub(super) fn strength(n: &NoiseRemoval) -> Option<NoiseStrength> {
        if n.mode != NoiseMode::Strong || n.pause_db != n.reduction_db {
            return None;
        }
        match n.reduction_db {
            12.0 => Some(NoiseStrength::Low),
            24.0 => Some(NoiseStrength::Medium),
            40.0 => Some(NoiseStrength::High),
            _ => None,
        }
    }

    /// `s` in this version: one of that version's presets left as it was is that
    /// preset as it is now; otherwise every value stays, and a noise removal that
    /// was one of its strengths is the same strength now (one of its own keeps
    /// its values, without the expander, as it ran).
    pub(super) fn migrated(s: &Stored) -> Settings {
        let d = clean_voice();
        let ig = s.input_gain.as_ref();
        let old = Settings {
            input_gain: InputGain {
                on: ig.and_then(|g| g.on).unwrap_or(d.input_gain.on),
                db: ig.and_then(|g| g.db).unwrap_or(d.input_gain.db),
                auto: ig.and_then(|g| g.auto).unwrap_or(d.input_gain.auto),
                target_db: ig.and_then(|g| g.target_db).unwrap_or(d.input_gain.target_db),
            },
            low_cut: s.low_cut.unwrap_or(d.low_cut),
            declick: s.declick.unwrap_or(d.declick),
            noise: s.noise.as_ref().map_or(d.noise, |n| n.or(d.noise)),
            gate: s.gate.unwrap_or(d.gate),
            eq: s.eq.unwrap_or(d.eq),
            compressor: s.compressor.unwrap_or(d.compressor),
            limiter: s.limiter.unwrap_or(d.limiter),
        };
        if let Some((p, _)) = presets().into_iter().find(|(_, b)| *b == old) {
            return p.settings();
        }
        let mut new = old;
        if let Some(st) = strength(&old.noise) {
            st.apply(&mut new.noise);
        }
        new
    }
}

/// A microphone's settings as 0.1.19-beta.8 and earlier had them: the chain
/// ended with the gain, after the limiter.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Before {
    low_cut: LowCut,
    declick: Option<Declick>,
    noise: NoiseRemoval,
    gate: Gate,
    eq: Equaliser,
    compressor: Compressor,
    limiter: Limiter,
    gain: Gain,
}

impl From<Stored> for Before {
    /// What was missing takes that version's defaults (its Clean voice).
    fn from(s: Stored) -> Before {
        let d = Before::clean_voice();
        Before {
            low_cut: s.low_cut.unwrap_or(d.low_cut),
            declick: s.declick,
            noise: s.noise.as_ref().map_or(d.noise, |n| n.or(d.noise)),
            gate: s.gate.unwrap_or(d.gate),
            eq: s.eq.unwrap_or(d.eq),
            compressor: s.compressor.unwrap_or(d.compressor),
            limiter: s.limiter.unwrap_or(d.limiter),
            gain: s.gain.unwrap_or(d.gain),
        }
    }
}

impl Before {
    /// That version's Clean voice, its defaults.
    fn clean_voice() -> Before {
        Before {
            low_cut: LowCut { on: true, hz: 80 },
            declick: None,
            noise: NoiseRemoval { mode: NoiseMode::Strong, reduction_db: 24.0, pause_db: 0.0, expand_db: 0.0 },
            gate: Gate { on: true, mode: GateMode::default(), threshold_db: -50.0, attack_ms: 2.0, hold_ms: 150.0, release_ms: 200.0, range_db: 15.0 },
            eq: Equaliser::default(),
            compressor: Compressor { on: true, threshold_db: -20.0, ratio: 2.5, attack_ms: 10.0, release_ms: 150.0, knee_db: 6.0, makeup_db: 3.0 },
            limiter: Limiter { on: true, ceiling_db: -1.0 },
            gain: Gain { on: true, db: 0.0 },
        }
    }

    /// That version's presets.
    fn preset(&self) -> Option<Preset> {
        let clean = Before::clean_voice();
        let off = Before {
            low_cut: LowCut { on: false, ..clean.low_cut },
            noise: NoiseRemoval { mode: NoiseMode::Off, ..clean.noise },
            gate: Gate { on: false, ..clean.gate },
            eq: Equaliser { on: false, ..clean.eq },
            compressor: Compressor { on: false, ..clean.compressor },
            limiter: Limiter { on: false, ..clean.limiter },
            gain: Gain { on: false, ..clean.gain },
            ..clean
        };
        let broadcast = Before {
            gate: Gate { threshold_db: -45.0, attack_ms: 1.0, hold_ms: 120.0, release_ms: 150.0, range_db: 20.0, ..clean.gate },
            eq: Equaliser {
                on: true,
                bands: crate::eq::Legacy {
                    low_shelf: crate::eq::LegacyBand { hz: 100.0, gain_db: 2.5, q: 0.71 },
                    peak_1: crate::eq::LegacyBand { hz: 300.0, gain_db: -2.5, q: 1.0 },
                    peak_2: crate::eq::LegacyBand { hz: 4000.0, gain_db: 3.0, q: 1.0 },
                    high_shelf: crate::eq::LegacyBand { hz: 10000.0, gain_db: 2.0, q: 0.71 },
                }
                .bands(),
            },
            compressor: Compressor { threshold_db: -24.0, ratio: 4.0, attack_ms: 5.0, release_ms: 100.0, makeup_db: 6.0, ..clean.compressor },
            ..clean
        };
        let this = Before { declick: None, ..*self };
        [(Preset::CleanVoice, clean), (Preset::Off, off), (Preset::Broadcast, broadcast)].into_iter().find(|(_, b)| *b == this).map(|(p, _)| p)
    }

    /// These settings in this version's chain: a preset as the preset is now;
    /// otherwise the gain at the front, with the thresholds after it moved by as
    /// much.
    fn migrated(self) -> Settings {
        if let Some(p) = self.preset()
            && self.declick.is_none()
        {
            return p.settings();
        }
        let mut s = Settings {
            input_gain: InputGain::manual(self.gain.on, self.gain.db),
            low_cut: self.low_cut,
            declick: self.declick.unwrap_or_default(),
            noise: self.noise,
            gate: self.gate,
            eq: self.eq,
            compressor: self.compressor,
            limiter: self.limiter,
        };
        let db = s.input_gain.db;
        if s.input_gain.on && db.is_finite() {
            let db = db.clamp(-24., 24.);
            s.compressor.threshold_db = (s.compressor.threshold_db + db).clamp(-60., 0.);
            s.gate.threshold_db = (s.gate.threshold_db + db).clamp(-80., 0.);
        }
        s
    }
}

/// The presets, by id: they set every value, which can be changed after.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Preset {
    /// Every stage off: the sound passes through untouched.
    Off,
    /// A new microphone's settings: the automatic level, click removal, the low
    /// cut at 80 Hz, noise removal at Medium (DeepFilterNet 3, 24 dB while
    /// speaking and 24 dB more in pauses), no gate (the noise removal already
    /// quiets the pauses), a flat equaliser, light compression and the limiter.
    CleanVoice,
    /// Clean voice with a stronger compressor and an equaliser for a radio voice:
    /// some warmth, less mud, more presence and air.
    Broadcast,
}

impl Preset {
    pub const ALL: [Preset; 3] = [Preset::Off, Preset::CleanVoice, Preset::Broadcast];

    pub fn id(self) -> &'static str {
        match self {
            Preset::Off => "off",
            Preset::CleanVoice => "clean_voice",
            Preset::Broadcast => "broadcast",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Preset::Off => "Off",
            Preset::CleanVoice => "Clean voice",
            Preset::Broadcast => "Broadcast",
        }
    }

    pub fn from_id(id: &str) -> Option<Preset> {
        Preset::ALL.into_iter().find(|p| p.id() == id)
    }

    pub fn settings(self) -> Settings {
        match self {
            Preset::Off => Settings::off(),
            Preset::CleanVoice => Settings::default(),
            Preset::Broadcast => Settings::broadcast(),
        }
    }
}

impl Settings {
    /// Every stage off (the "Off" preset): the values stay those of Clean voice,
    /// for when a stage is switched on again.
    pub fn off() -> Self {
        let mut s = Self::default();
        s.input_gain.on = false;
        s.low_cut.on = false;
        s.declick.on = false;
        s.noise.mode = NoiseMode::Off;
        s.gate.on = false;
        s.eq.on = false;
        s.compressor.on = false;
        s.limiter.on = false;
        s
    }

    /// The "Broadcast" preset.
    pub fn broadcast() -> Self {
        Self {
            eq: Equaliser {
                on: true,
                bands: crate::eq::Legacy {
                    low_shelf: crate::eq::LegacyBand { hz: 100.0, gain_db: 2.0, q: 0.71 },
                    peak_1: crate::eq::LegacyBand { hz: 300.0, gain_db: -2.0, q: 1.0 },
                    peak_2: crate::eq::LegacyBand { hz: 3500.0, gain_db: 2.0, q: 1.0 },
                    high_shelf: crate::eq::LegacyBand { hz: 10000.0, gain_db: 1.5, q: 0.71 },
                }
                .bands(),
            },
            compressor: Compressor {
                on: true,
                threshold_db: -24.0,
                ratio: 3.0,
                attack_ms: 5.0,
                release_ms: 120.0,
                knee_db: 8.0,
                makeup_db: 5.0,
            },
            ..Self::default()
        }
    }

    /// The preset these settings are exactly, if any.
    pub fn preset(&self) -> Option<Preset> {
        Preset::ALL.into_iter().find(|p| p.settings() == *self)
    }

    /// Every value with its path, to read or change.
    fn values_mut(&mut self, mut f: impl FnMut(&str, &mut f32)) {
        f("input_gain.db", &mut self.input_gain.db);
        f("input_gain.target_db", &mut self.input_gain.target_db);
        f("declick.strength", &mut self.declick.strength);
        f("noise.reduction_db", &mut self.noise.reduction_db);
        f("noise.pause_db", &mut self.noise.pause_db);
        f("noise.expand_db", &mut self.noise.expand_db);
        f("gate.threshold_db", &mut self.gate.threshold_db);
        f("gate.attack_ms", &mut self.gate.attack_ms);
        f("gate.hold_ms", &mut self.gate.hold_ms);
        f("gate.release_ms", &mut self.gate.release_ms);
        f("gate.range_db", &mut self.gate.range_db);
        eq_values(&mut self.eq, &mut f);
        dynamics_values(&mut self.compressor, &mut self.limiter, &mut f);
    }

    /// The first value outside its limits, as a message naming it; the low cut
    /// takes 80 or 120 Hz only.
    pub fn check(&self) -> Result<(), String> {
        if !LOW_CUT_HZ.contains(&self.low_cut.hz) {
            return Err(format!("low_cut.hz must be 80 or 120, not {}", self.low_cut.hz));
        }
        let mut copy = *self;
        check_values(limit, |f| copy.values_mut(f))
    }

    /// These settings with every value pulled inside its limits; one that isn't a
    /// number takes the default's value. What a host runs.
    pub fn sanitized(&self) -> Settings {
        let mut out = *self;
        let mut fallback = Settings::default();
        sanitize_values(limit, |f| fallback.values_mut(f), |f| out.values_mut(f));
        if !LOW_CUT_HZ.contains(&out.low_cut.hz) {
            out.low_cut.hz = if out.low_cut.hz >= 100 { 120 } else { 80 };
        }
        out
    }

    /// The gain after the limiter that 0.1.19-beta.8's plugin and earlier run
    /// (`gain` in the file), for the file it reads: the input gain by hand where
    /// it turns the sound down, nothing where it would turn it up, which that
    /// plugin would do past its limiter.
    pub fn legacy_gain(&self) -> Gain {
        Gain { on: self.input_gain.on, db: self.input_gain.db.min(0.) }
    }
}

/// The equaliser's values with their paths (`eq.bands.0.hz`, …).
pub(crate) fn eq_values(eq: &mut Equaliser, f: &mut impl FnMut(&str, &mut f32)) {
    for (i, band) in eq.bands.as_mut_slice().iter_mut().enumerate() {
        f(&format!("eq.bands.{i}.hz"), &mut band.hz);
        f(&format!("eq.bands.{i}.gain_db"), &mut band.gain_db);
        f(&format!("eq.bands.{i}.q"), &mut band.q);
    }
}

/// The values of the compressor and the limiter, which both chains have.
pub(crate) fn dynamics_values(compressor: &mut Compressor, limiter: &mut Limiter, f: &mut impl FnMut(&str, &mut f32)) {
    f("compressor.threshold_db", &mut compressor.threshold_db);
    f("compressor.ratio", &mut compressor.ratio);
    f("compressor.attack_ms", &mut compressor.attack_ms);
    f("compressor.release_ms", &mut compressor.release_ms);
    f("compressor.knee_db", &mut compressor.knee_db);
    f("compressor.makeup_db", &mut compressor.makeup_db);
    f("limiter.ceiling_db", &mut limiter.ceiling_db);
}

/// The first of the values `each` goes through that is outside its limits, as a
/// message naming it.
pub(crate) fn check_values(limit: fn(&str) -> Option<Limit>, each: impl FnOnce(&mut dyn FnMut(&str, &mut f32))) -> Result<(), String> {
    let mut wrong = None;
    each(&mut |path, v| {
        let Some(l) = limit(path) else { return };
        if wrong.is_none() && !l.contains(*v) {
            let unit = if l.unit.is_empty() || l.unit == ":1" { String::new() } else { format!(" {}", l.unit) };
            wrong = Some(format!("{path} must be between {} and {}{unit}", l.min, l.max));
        }
    });
    wrong.map_or(Ok(()), Err)
}

/// Pulls the values `out` goes through into their limits; one that isn't a number
/// takes the value at the same path in `fallback` (a band the fallback doesn't
/// have: the default band's).
pub(crate) fn sanitize_values(
    limit: fn(&str) -> Option<Limit>,
    fallback: impl FnOnce(&mut dyn FnMut(&str, &mut f32)),
    out: impl FnOnce(&mut dyn FnMut(&str, &mut f32)),
) {
    let mut defaults = Vec::new();
    fallback(&mut |path, v| defaults.push((path.to_string(), *v)));
    let band = Band::default();
    out(&mut |path, v| {
        let Some(l) = limit(path) else { return };
        let d = defaults.iter().find(|(p, _)| p == path).map(|(_, d)| *d).unwrap_or(match path.rsplit('.').next() {
            Some("hz") => band.hz,
            Some("q") => band.q,
            _ => 0.0,
        });
        *v = l.clamp(*v, l.clamp(d, l.min));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_presets_are_valid_and_found_by_their_values() {
        for p in Preset::ALL {
            let s = p.settings();
            assert_eq!(s.check(), Ok(()), "{p:?}");
            assert_eq!(s.sanitized(), s, "{p:?}");
            assert_eq!(s.preset(), Some(p));
            assert_eq!(Preset::from_id(p.id()), Some(p));
            assert_eq!(serde_json::to_value(p).unwrap(), p.id());
            // What the service saves reads back as the same preset.
            let again: Settings = serde_json::from_value(serde_json::to_value(s).unwrap()).unwrap();
            assert_eq!(again, s, "{p:?}");
        }
        // A new microphone gets Clean voice: the automatic level (to -20 dBFS,
        // from 0 dB), the low cut at 80 Hz, click removal, strong noise removal at
        // 24 dB and 24 dB more in pauses (Medium), no gate, a flat equaliser,
        // light compression, the limiter at -1 dB; the expander up to 25 dB.
        let s = Settings::default();
        assert_eq!(s.input_gain, InputGain { on: true, db: 0., auto: true, target_db: -20. });
        assert!(s.low_cut.on && s.low_cut.hz == 80);
        assert!(s.declick.on && s.declick.strength == 50.);
        assert_eq!(s.noise, NoiseRemoval { mode: NoiseMode::Strong, reduction_db: 24., pause_db: 24., expand_db: 25. });
        assert_eq!(s.noise.strength(), Some(NoiseStrength::Medium));
        assert!(!s.gate.on && s.gate.mode == GateMode::Voice && s.gate.range_db <= 12. && s.gate.hold_ms >= 300.);
        assert!(s.eq.on && s.compressor.on && s.limiter.on);
        assert!(s.eq.bands.iter().all(|b| b.gain_db == 0.0) && s.eq.bands.len() == 4);
        assert_eq!(s.limiter.ceiling_db, -1.0);
        // Off switches everything off, Broadcast compresses harder.
        let off = Settings::off();
        assert!(!off.input_gain.on && !off.low_cut.on && !off.declick.on && off.noise.mode == NoiseMode::Off && !off.gate.on && !off.eq.on);
        assert!(!off.compressor.on && !off.limiter.on);
        let b = Settings::broadcast();
        assert!(b.compressor.ratio > s.compressor.ratio && b.compressor.threshold_db < s.compressor.threshold_db);
        assert!(b.eq.bands.iter().any(|band| band.gain_db != 0.0));
        assert_eq!((b.gate, b.noise, b.input_gain), (s.gate, s.noise, s.input_gain));
        // A change makes them no preset.
        let mut changed = s;
        changed.gate.hold_ms += 5.0;
        assert_eq!(changed.preset(), None);
    }

    #[test]
    fn missing_values_take_the_defaults_and_wrong_ones_are_named() {
        let s: Settings = serde_json::from_str(r#"{"input_gain": {"db": 3}, "gate": {"threshold_db": -40}, "noise": {"mode": "light"}}"#).unwrap();
        // An input gain without `auto` is from before it: by hand, and its noise
        // removal as it ran (no pauses' removal).
        assert_eq!(s.input_gain, InputGain::manual(true, 3.));
        assert_eq!(s.gate.threshold_db, -40.0);
        assert_eq!(s.gate.hold_ms, 300.);
        assert_eq!(s.noise, NoiseRemoval { mode: NoiseMode::Light, reduction_db: 18.0, pause_db: 0., expand_db: 0. });
        // With `auto`, what is missing takes this version's defaults (a noise
        // removal without `expand_db` is 0.1.19-beta.23's: its own, no expander).
        let s: Settings = serde_json::from_str(r#"{"input_gain": {"auto": false, "db": 3}, "noise": {"mode": "light"}}"#).unwrap();
        assert_eq!(s.input_gain, InputGain::manual(true, 3.));
        assert_eq!(s.noise, NoiseRemoval { mode: NoiseMode::Light, expand_db: 0., ..NoiseRemoval::default() });
        let s: Settings = serde_json::from_str(r#"{"input_gain": {"auto": false}, "noise": {"mode": "light", "expand_db": 10}}"#).unwrap();
        assert_eq!(s.noise, NoiseRemoval { mode: NoiseMode::Light, expand_db: 10., ..NoiseRemoval::default() });
        assert_eq!((s.compressor, s.declick, s.limiter), (Compressor::default(), Declick::default(), Limiter::default()));
        let empty: Settings = serde_json::from_str("{}").unwrap();
        assert_eq!(empty, Settings::default());

        let mut bad = Settings::default();
        bad.compressor.ratio = 50.0;
        assert_eq!(bad.check(), Err("compressor.ratio must be between 1 and 20".into()));
        bad = Settings::default();
        bad.eq.bands.as_mut_slice()[2].q = 0.0;
        assert_eq!(bad.check(), Err("eq.bands.2.q must be between 0.1 and 10".into()));
        bad = Settings::default();
        bad.gate.threshold_db = f32::NAN;
        assert_eq!(bad.check(), Err("gate.threshold_db must be between -80 and 0 dB".into()));
        bad = Settings::default();
        bad.declick.strength = 120.;
        assert_eq!(bad.check(), Err("declick.strength must be between 0 and 100 %".into()));
        bad = Settings::default();
        bad.input_gain.db = 40.;
        assert_eq!(bad.check(), Err("input_gain.db must be between -24 and 36 dB".into()));
        bad = Settings::default();
        bad.input_gain.target_db = -5.;
        assert_eq!(bad.check(), Err("input_gain.target_db must be between -36 and -10 dB".into()));
        bad = Settings::default();
        bad.noise.pause_db = -1.;
        assert_eq!(bad.check(), Err("noise.pause_db must be between 0 and 60 dB".into()));
        bad = Settings::default();
        bad.low_cut.hz = 100;
        assert!(bad.check().unwrap_err().contains("80 or 120"));
        // Sanitized: inside the limits, not a number back to the default.
        let mut wild = Settings::default();
        wild.gate.threshold_db = f32::NAN;
        wild.eq.bands.as_mut_slice()[3].hz = 50_000.0;
        wild.eq.bands.push(Band { hz: f32::NAN, q: 50.0, ..Band::default() });
        wild.limiter.ceiling_db = 6.0;
        wild.low_cut.hz = 150;
        wild.input_gain.db = f32::NAN;
        wild.declick.strength = -5.;
        let s = wild.sanitized();
        assert_eq!(s.gate.threshold_db, Gate::default().threshold_db);
        assert_eq!(s.eq.bands.as_slice()[3].hz, 20_000.0);
        assert_eq!((s.eq.bands.as_slice()[4].hz, s.eq.bands.as_slice()[4].q), (1000.0, 10.0), "a fifth band falls back to the default band");
        assert_eq!(s.limiter.ceiling_db, 0.0);
        assert_eq!(s.low_cut.hz, 120);
        assert_eq!((s.input_gain.db, s.declick.strength), (0., 0.));
        assert_eq!(s.check(), Ok(()));
    }

    #[test]
    fn the_strengths_set_a_remover_and_a_reduction_and_are_found_again() {
        for st in NoiseStrength::ALL {
            let mut n = NoiseRemoval { mode: NoiseMode::Light, reduction_db: 7.0, pause_db: 3.0, expand_db: 1.0 };
            st.apply(&mut n);
            assert_eq!(n.strength(), Some(st), "{st:?}");
            assert_eq!(NoiseStrength::from_id(st.id()), Some(st));
            assert_eq!(serde_json::to_value(st).unwrap(), st.id());
            let s = Settings { noise: n, ..Settings::default() };
            assert_eq!(s.check(), Ok(()), "{st:?}");
        }
        // Off keeps the reductions, for when it is switched on again exactly.
        let mut n = NoiseRemoval { mode: NoiseMode::Strong, reduction_db: 20.0, pause_db: 10.0, expand_db: 5.0 };
        NoiseStrength::Off.apply(&mut n);
        assert_eq!(n, NoiseRemoval { mode: NoiseMode::Off, reduction_db: 20.0, pause_db: 10.0, expand_db: 5.0 });
        // Clean voice's is Medium, Off's Off; a reduction of nothing is off too.
        assert_eq!(Settings::default().noise.strength(), Some(NoiseStrength::Medium));
        assert_eq!(Settings::off().noise.strength(), Some(NoiseStrength::Off));
        assert_eq!(NoiseRemoval { mode: NoiseMode::Strong, reduction_db: 0.0, pause_db: 24.0, expand_db: 25.0 }.strength(), Some(NoiseStrength::Off));
        // Anything else is custom.
        assert_eq!(NoiseRemoval { mode: NoiseMode::Strong, reduction_db: 24.0, pause_db: 0.0, expand_db: 25.0 }.strength(), None);
        assert_eq!(NoiseRemoval { mode: NoiseMode::Light, reduction_db: 24.0, pause_db: 24.0, expand_db: 25.0 }.strength(), None);
        assert_eq!(NoiseRemoval { mode: NoiseMode::Strong, reduction_db: 24.0, pause_db: 24.0, expand_db: 0.0 }.strength(), None);
        // Low is lighter than Medium, Medium than High, in speech and in pauses;
        // all three run DeepFilterNet.
        let r = |s: NoiseStrength| s.removal().unwrap();
        let (low, medium, high) = (r(NoiseStrength::Low), r(NoiseStrength::Medium), r(NoiseStrength::High));
        assert!(low.reduction_db < medium.reduction_db && medium.reduction_db < high.reduction_db);
        assert!(low.pause_db < medium.pause_db && medium.pause_db < high.pause_db);
        assert!([low, medium, high].iter().all(|n| n.mode == NoiseMode::Strong));
        // 0.1.19-beta.8's Clean voice changed (24 dB, no strengths then) is custom.
        assert_eq!(beta8(r#"{"gain": {"db": 3.0}}"#).noise.strength(), None);
    }

    #[test]
    fn every_value_has_its_limits() {
        let mut paths = Vec::new();
        Settings::default().values_mut(|p, _| paths.push(p.to_string()));
        assert_eq!(paths.len(), 2 + 1 + 3 + 5 + 4 * 3 + 6 + 1);
        for p in &paths {
            let l = limit(p).unwrap_or_else(|| panic!("no limits for {p}"));
            assert!(l.min < l.max && l.step > 0.0, "{p}");
        }
        assert_eq!(limit("eq.bands.0.gain_db"), limit("eq.bands.9.gain_db"));
        assert_eq!(limit("eq.bands.3.hz").map(|l| (l.min, l.max)), Some((20.0, 20000.0)));
        assert!(limit("eq.bands.10.hz").is_none() && limit("eq.bands.x.hz").is_none() && limit("eq.nope.hz").is_none());
        // A microphone has no gain after its limiter any more; an output does.
        assert!(limit("gain.db").is_none());
        assert_eq!(output_limit("gain.db").map(|l| (l.min, l.max)), Some((-30.0, 12.0)));
    }

    #[test]
    fn settings_from_before_the_band_list_sound_the_same() {
        // 0.1.19-beta.7's Broadcast, as its service wrote it: Broadcast as it is now.
        let old = r#"{"eq": {"on": true, "low_shelf": {"hz": 100.0, "gain_db": 2.5, "q": 0.71}, "peak_1": {"hz": 300.0, "gain_db": -2.5, "q": 1.0},
            "peak_2": {"hz": 4000.0, "gain_db": 3.0, "q": 1.0}, "high_shelf": {"hz": 10000.0, "gain_db": 2.0, "q": 0.71}},
            "gate": {"on": true, "threshold_db": -45.0, "attack_ms": 1.0, "hold_ms": 120.0, "release_ms": 150.0, "range_db": 20.0},
            "compressor": {"on": true, "threshold_db": -24.0, "ratio": 4.0, "attack_ms": 5.0, "release_ms": 100.0, "knee_db": 6.0, "makeup_db": 6.0}}"#;
        let s: Settings = serde_json::from_str(old).unwrap();
        assert_eq!(s.preset(), Some(Preset::Broadcast));
        let kinds: Vec<_> = s.eq.bands.iter().map(|b| (b.kind, b.on)).collect();
        assert_eq!(kinds, [(BandKind::LowShelf, true), (BandKind::Peak, true), (BandKind::Peak, true), (BandKind::HighShelf, true)]);
        // And Clean voice's flat four.
        let clean: Settings = serde_json::from_str(r#"{"eq": {"on": true, "low_shelf": {"hz": 120.0, "gain_db": 0.0, "q": 0.71}}}"#).unwrap();
        assert_eq!(clean, Settings::default());
    }

    /// 0.1.19-beta.8's Clean voice as its service saved it, with `changes` made.
    fn beta8(changes: &str) -> Settings {
        let mut v = serde_json::json!({
            "low_cut": {"on": true, "hz": 80},
            "noise": {"mode": "strong", "reduction_db": 24.0},
            "gate": {"on": true, "threshold_db": -50.0, "attack_ms": 2.0, "hold_ms": 150.0, "release_ms": 200.0, "range_db": 15.0},
            "eq": serde_json::to_value(Equaliser::default()).unwrap(),
            "compressor": {"on": true, "threshold_db": -20.0, "ratio": 2.5, "attack_ms": 10.0, "release_ms": 150.0, "knee_db": 6.0, "makeup_db": 3.0},
            "limiter": {"on": true, "ceiling_db": -1.0},
            "gain": {"on": true, "db": 0.0}
        });
        let changes: serde_json::Value = serde_json::from_str(changes).unwrap();
        for (stage, values) in changes.as_object().unwrap() {
            for (k, x) in values.as_object().unwrap() {
                v[stage][k] = x.clone();
            }
        }
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn settings_from_before_the_input_gain_keep_their_loudness() {
        // A preset left as it was is that preset as it is now.
        assert_eq!(beta8("{}"), Settings::default());
        let off = r#"{"low_cut": {"on": false}, "noise": {"mode": "off"}, "gate": {"on": false}, "eq": {"on": false},
            "compressor": {"on": false}, "limiter": {"on": false}, "gain": {"on": false}}"#;
        assert_eq!(beta8(off), Settings::off());
        // Changed settings keep their values; the gain after the limiter becomes
        // the input gain, and the compressor's and gate's thresholds move with it,
        // so they still act on the same sound.
        let s = beta8(r#"{"gain": {"db": 6.0}, "noise": {"reduction_db": 30.0}}"#);
        assert_eq!(s.input_gain, InputGain::manual(true, 6.));
        assert_eq!((s.compressor.threshold_db, s.gate.threshold_db), (-14., -44.));
        assert_eq!((s.noise.reduction_db, s.gate.hold_ms, s.gate.on, s.gate.mode), (30., 150., true, GateMode::Voice));
        assert_eq!(s.declick, Declick::default());
        let s = beta8(r#"{"gain": {"db": -9.5}, "compressor": {"threshold_db": -55.0}}"#);
        assert_eq!((s.input_gain.db, s.compressor.threshold_db, s.gate.threshold_db), (-9.5, -60., -59.5));
        let s = beta8(r#"{"gain": {"db": 24.0}, "compressor": {"threshold_db": -10.0}}"#);
        assert_eq!((s.input_gain.db, s.compressor.threshold_db), (24., 0.));
        // A gain that was off moves nothing.
        let s = beta8(r#"{"gain": {"on": false, "db": 12.0}, "gate": {"hold_ms": 100.0}}"#);
        assert_eq!((s.input_gain, s.compressor.threshold_db), (InputGain::manual(false, 12.), -20.));
        // Settings of this version ignore an old gain.
        let s: Settings = serde_json::from_str(r#"{"input_gain": {"on": true, "db": -3.0}, "gain": {"on": true, "db": 12.0}}"#).unwrap();
        assert_eq!((s.input_gain.db, s.compressor.threshold_db), (-3., -20.));
    }

    #[test]
    fn the_older_plugins_gain_never_boosts() {
        let mut s = Settings::default();
        s.input_gain.db = 10.;
        assert_eq!(s.legacy_gain(), Gain { on: true, db: 0. });
        s.input_gain = InputGain::manual(false, -4.);
        assert_eq!(s.legacy_gain(), Gain { on: false, db: -4. });
    }

    /// 0.1.19-beta.22's Clean voice as its service saved it, with `changes` made.
    fn beta22(changes: serde_json::Value) -> Settings {
        let mut v = serde_json::to_value(super::beta22::clean_voice()).unwrap();
        // That version had neither `auto` nor `target_db` nor `pause_db`.
        v["input_gain"] = serde_json::json!({"on": true, "db": 0.0});
        v["noise"] = serde_json::json!({"mode": "strong", "reduction_db": 18.0});
        for (stage, values) in changes.as_object().unwrap() {
            for (k, x) in values.as_object().unwrap() {
                v[stage][k] = x.clone();
            }
        }
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn settings_from_before_the_automatic_level_keep_what_was_chosen() {
        // A preset left as it was is that preset as it is now: a new
        // microphone's Clean voice gets the automatic level and Medium as it is.
        assert_eq!(beta22(serde_json::json!({})), Settings::default());
        let broadcast = serde_json::json!({
            "gate": {"on": true, "threshold_db": -55.0, "release_ms": 200.0, "range_db": 12.0},
            "eq": serde_json::to_value(Settings::broadcast().eq).unwrap(),
            "compressor": {"threshold_db": -24.0, "ratio": 3.0, "attack_ms": 5.0, "release_ms": 120.0, "knee_db": 8.0, "makeup_db": 5.0}
        });
        assert_eq!(beta22(broadcast), Settings::broadcast());
        let off = serde_json::json!({"input_gain": {"on": false}, "low_cut": {"on": false}, "declick": {"on": false}, "noise": {"mode": "off"},
            "eq": {"on": false}, "compressor": {"on": false}, "limiter": {"on": false}});
        assert_eq!(beta22(off), Settings::off());
        // Changed: every value stays, the gain by hand; a strength of that version
        // is the same strength now.
        let s = beta22(serde_json::json!({"input_gain": {"db": 9.0}, "eq": {"on": false}}));
        assert_eq!(s.input_gain, InputGain::manual(true, 9.));
        assert!(!s.eq.on);
        assert_eq!(s.noise.strength(), Some(NoiseStrength::Medium));
        for (old, now) in [(("light", 12.0), NoiseStrength::Low), (("strong", 30.0), NoiseStrength::High), (("off", 18.0), NoiseStrength::Off)] {
            let s = beta22(serde_json::json!({"noise": {"mode": old.0, "reduction_db": old.1}, "low_cut": {"hz": 120}}));
            assert_eq!(s.noise.strength(), Some(now), "{old:?}");
            assert_eq!(s.low_cut.hz, 120);
        }
        // Off kept its reduction, and keeps it; a reduction of its own stays as it
        // ran, without the pauses' removal.
        let s = beta22(serde_json::json!({"noise": {"mode": "off", "reduction_db": 18.0}, "low_cut": {"hz": 120}}));
        assert_eq!((s.noise.reduction_db, s.noise.pause_db), (18., 0.));
        let s = beta22(serde_json::json!({"noise": {"reduction_db": 21.0}}));
        assert_eq!(s.noise, NoiseRemoval { mode: NoiseMode::Strong, reduction_db: 21., pause_db: 0., expand_db: 0. });
        assert_eq!(s.noise.strength(), None);
        // And what this version saves reads back as it was, whatever it is.
        for s in [s, Settings::default(), Settings::off(), beta22(serde_json::json!({"input_gain": {"db": -3.0}}))] {
            let again: Settings = serde_json::from_value(serde_json::to_value(s).unwrap()).unwrap();
            assert_eq!(again, s);
        }
    }

    /// 0.1.19-beta.23's Clean voice as its service saved it, with `changes` made.
    fn beta23(changes: serde_json::Value) -> Settings {
        let mut v = serde_json::to_value(super::beta23::clean_voice()).unwrap();
        // That version had no `expand_db`.
        v["noise"].as_object_mut().unwrap().remove("expand_db");
        for (stage, values) in changes.as_object().unwrap() {
            for (k, x) in values.as_object().unwrap() {
                v[stage][k] = x.clone();
            }
        }
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn settings_from_before_the_expander_keep_what_was_chosen() {
        // A preset left as it was is that preset as it is now, the expander with it.
        assert_eq!(beta23(serde_json::json!({})), Settings::default());
        assert_eq!(beta23(serde_json::json!({})).noise.expand_db, 25.);
        let mut b = serde_json::to_value(Settings::broadcast()).unwrap();
        b["noise"].as_object_mut().unwrap().remove("expand_db");
        assert_eq!(serde_json::from_value::<Settings>(b).unwrap(), Settings::broadcast());
        let off = serde_json::json!({"input_gain": {"on": false}, "low_cut": {"on": false}, "declick": {"on": false}, "noise": {"mode": "off"},
            "eq": {"on": false}, "compressor": {"on": false}, "limiter": {"on": false}});
        assert_eq!(beta23(off), Settings::off());
        // Changed: every value stays; a strength of that version is the same
        // strength now, with its expander.
        let s = beta23(serde_json::json!({"input_gain": {"auto": false, "db": 9.0}, "eq": {"on": false}}));
        assert_eq!(s.input_gain, InputGain::manual(true, 9.));
        assert!(!s.eq.on);
        assert_eq!(s.noise.strength(), Some(NoiseStrength::Medium));
        for (old, now) in [(12.0, NoiseStrength::Low), (24.0, NoiseStrength::Medium), (40.0, NoiseStrength::High)] {
            let s = beta23(serde_json::json!({"noise": {"reduction_db": old, "pause_db": old}, "low_cut": {"hz": 120}}));
            assert_eq!(s.noise.strength(), Some(now), "{old:?}");
            assert_eq!(s.noise, now.removal().unwrap());
            assert_eq!(s.low_cut.hz, 120);
        }
        // Off, and a noise removal of its own, keep their values and run as they
        // did: no expander.
        let s = beta23(serde_json::json!({"noise": {"mode": "off"}, "low_cut": {"hz": 120}}));
        assert_eq!(s.noise, NoiseRemoval { mode: NoiseMode::Off, reduction_db: 24., pause_db: 24., expand_db: 0. });
        let s = beta23(serde_json::json!({"noise": {"mode": "light", "reduction_db": 18.0, "pause_db": 6.0}}));
        assert_eq!(s.noise, NoiseRemoval { mode: NoiseMode::Light, reduction_db: 18., pause_db: 6., expand_db: 0. });
        assert_eq!(s.noise.strength(), None);
        // A file with `expand_db` is this version's, read as it is.
        let mut v = serde_json::to_value(Settings::default()).unwrap();
        v["noise"]["expand_db"] = serde_json::json!(7.0);
        let s: Settings = serde_json::from_value(v).unwrap();
        assert_eq!(s.noise.expand_db, 7.);
        for s in [s, beta23(serde_json::json!({"noise": {"reduction_db": 21.0}}))] {
            let again: Settings = serde_json::from_value(serde_json::to_value(s).unwrap()).unwrap();
            assert_eq!(again, s);
        }
    }
}
