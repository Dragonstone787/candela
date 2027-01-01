//! The settings of one output's chain (speakers, headphones, a monitor's
//! speakers): a gain before the equaliser, the equaliser, the compressor, the
//! limiter and the output gain, in that order, each with its switch. The gain
//! before the equaliser takes an imported preamp, so the equaliser's boosts are
//! turned down before they reach the compressor and the limiter; it is off at
//! 0 dB in every preset and in older settings. The first three are a microphone's last
//! three, with the same values and limits ([`crate::settings::LIMITS`]), except
//! that the equaliser's bands boost by 12 dB at most, as the gain does
//! ([`crate::settings::OUTPUT_LIMITS`]); the engine runs them on every channel of
//! the output at once (`OutputEngine`, with the `engine` feature), and keeps the
//! sound under the limiter's ceiling whatever the gain. And the four output
//! presets.
//!
//! A stage missing from a file takes the "Flat" preset's (everything off); a
//! value missing from a stage takes that stage's default, as a microphone's does.

use serde::{Deserialize, Serialize};

use crate::eq::{Equaliser, Legacy, LegacyBand};
use crate::settings::{Compressor, Gain, Limiter, check_values, dynamics_values, eq_values, output_limit, sanitize_values};

/// One output's chain, in the order it runs. The default is the "Flat" preset.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OutputSettings {
    /// A gain before the equaliser (an imported preamp), as limited as the output gain.
    pub pre_gain: Gain,
    pub eq: Equaliser,
    pub compressor: Compressor,
    pub limiter: Limiter,
    pub gain: Gain,
}

impl Default for OutputSettings {
    fn default() -> Self {
        OutputSettings::flat()
    }
}

/// The output presets, by id: they set every value, which can be changed after.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutputPreset {
    /// Every stage off: the sound passes through untouched. The equaliser keeps
    /// four flat bands ready to be moved.
    Flat,
    /// More low end: a low shelf up 6 dB below 100 Hz, a little less of the low
    /// mids, and the limiter so the boost doesn't clip.
    BassBoost,
    /// Voices clearer: less rumble and boom, more presence around 3 kHz, light
    /// compression and the limiter.
    ClearVoices,
    /// Loud and quiet evened out, for listening late: strong compression of the
    /// loud parts with the quiet ones brought up, and the limiter.
    Night,
}

impl OutputPreset {
    pub const ALL: [OutputPreset; 4] = [OutputPreset::Flat, OutputPreset::BassBoost, OutputPreset::ClearVoices, OutputPreset::Night];

    pub fn id(self) -> &'static str {
        match self {
            OutputPreset::Flat => "flat",
            OutputPreset::BassBoost => "bass_boost",
            OutputPreset::ClearVoices => "clear_voices",
            OutputPreset::Night => "night",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            OutputPreset::Flat => "Flat",
            OutputPreset::BassBoost => "Bass boost",
            OutputPreset::ClearVoices => "Clear voices",
            OutputPreset::Night => "Night",
        }
    }

    pub fn from_id(id: &str) -> Option<OutputPreset> {
        OutputPreset::ALL.into_iter().find(|p| p.id() == id)
    }

    pub fn settings(self) -> OutputSettings {
        match self {
            OutputPreset::Flat => OutputSettings::flat(),
            OutputPreset::BassBoost => OutputSettings::bass_boost(),
            OutputPreset::ClearVoices => OutputSettings::clear_voices(),
            OutputPreset::Night => OutputSettings::night(),
        }
    }
}

/// The four flat bands every preset starts from, with these gains (dB) and, for
/// the shelves and peaks, these frequencies and Qs.
fn four(low: (f32, f32), mid: (f32, f32, f32), presence: (f32, f32, f32), air: f32) -> Equaliser {
    let d = Legacy::default();
    let bands = Legacy {
        low_shelf: LegacyBand { hz: low.0, gain_db: low.1, q: d.low_shelf.q },
        peak_1: LegacyBand { hz: mid.0, gain_db: mid.1, q: mid.2 },
        peak_2: LegacyBand { hz: presence.0, gain_db: presence.1, q: presence.2 },
        high_shelf: LegacyBand { gain_db: air, ..d.high_shelf },
    }
    .bands();
    Equaliser { on: true, bands }
}

impl OutputSettings {
    /// The "Flat" preset: every stage off, the values ready for when one is
    /// switched on.
    pub fn flat() -> Self {
        OutputSettings {
            pre_gain: Gain { on: false, ..Gain::default() },
            eq: Equaliser { on: false, ..Equaliser::default() },
            compressor: Compressor { on: false, ..Compressor::default() },
            limiter: Limiter { on: false, ..Limiter::default() },
            gain: Gain { on: false, ..Gain::default() },
        }
    }

    /// The "Bass boost" preset.
    pub fn bass_boost() -> Self {
        OutputSettings {
            eq: four((100.0, 6.0), (400.0, -1.5, 1.0), (3000.0, 0.0, 1.0), 0.0),
            limiter: Limiter { on: true, ceiling_db: -1.0 },
            ..OutputSettings::flat()
        }
    }

    /// The "Clear voices" preset.
    pub fn clear_voices() -> Self {
        OutputSettings {
            eq: four((150.0, -4.0), (400.0, -2.0, 1.0), (3000.0, 4.0, 0.9), 1.0),
            compressor: Compressor { on: true, threshold_db: -28.0, ratio: 3.0, attack_ms: 5.0, release_ms: 120.0, knee_db: 6.0, makeup_db: 4.0 },
            limiter: Limiter { on: true, ceiling_db: -1.0 },
            ..OutputSettings::flat()
        }
    }

    /// The "Night" preset.
    pub fn night() -> Self {
        OutputSettings {
            compressor: Compressor { on: true, threshold_db: -38.0, ratio: 4.0, attack_ms: 3.0, release_ms: 250.0, knee_db: 10.0, makeup_db: 10.0 },
            limiter: Limiter { on: true, ceiling_db: -1.0 },
            ..OutputSettings::flat()
        }
    }

    /// The preset these settings are exactly, if any.
    pub fn preset(&self) -> Option<OutputPreset> {
        OutputPreset::ALL.into_iter().find(|p| p.settings() == *self)
    }

    /// Every value with its path, to read or change.
    fn values_mut(&mut self, mut f: impl FnMut(&str, &mut f32)) {
        f("pre_gain.db", &mut self.pre_gain.db);
        eq_values(&mut self.eq, &mut f);
        dynamics_values(&mut self.compressor, &mut self.limiter, &mut f);
        f("gain.db", &mut self.gain.db);
    }

    /// The first value outside its limits, as a message naming it.
    pub fn check(&self) -> Result<(), String> {
        let mut copy = *self;
        check_values(output_limit, |f| copy.values_mut(f))
    }

    /// These settings with every value pulled inside its limits; one that isn't a
    /// number takes Flat's value. What a host runs.
    pub fn sanitized(&self) -> OutputSettings {
        let mut out = *self;
        let mut fallback = OutputSettings::flat();
        sanitize_values(output_limit, |f| fallback.values_mut(f), |f| out.values_mut(f));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eq::BandKind;

    #[test]
    fn the_output_presets_are_valid_and_found_by_their_values() {
        for p in OutputPreset::ALL {
            let s = p.settings();
            assert_eq!(s.check(), Ok(()), "{p:?}");
            assert_eq!(s.sanitized(), s, "{p:?}");
            assert_eq!(s.preset(), Some(p));
            assert_eq!(OutputPreset::from_id(p.id()), Some(p));
            assert_eq!(serde_json::to_value(p).unwrap(), p.id());
        }
        // A new output is Flat: nothing runs.
        let flat = OutputSettings::default();
        assert!(!flat.pre_gain.on && !flat.eq.on && !flat.compressor.on && !flat.limiter.on && !flat.gain.on);
        assert_eq!(flat.pre_gain.db, 0.0);
        assert!(flat.eq.bands.iter().all(|b| b.gain_db == 0.0));
        // Bass boost lifts the low end; Clear voices the presence; Night
        // compresses hardest, all three with the limiter.
        let r = 48000.0;
        let bass = OutputSettings::bass_boost();
        assert!(bass.eq.response_db(r, 40.0) > 5.0 && bass.eq.response_db(r, 5000.0).abs() < 0.5);
        let voices = OutputSettings::clear_voices();
        assert!(voices.eq.response_db(r, 3000.0) > 3.0 && voices.eq.response_db(r, 60.0) < -3.0);
        let night = OutputSettings::night();
        assert!(night.compressor.ratio >= voices.compressor.ratio && night.compressor.threshold_db < voices.compressor.threshold_db);
        assert!([bass, voices, night].iter().all(|s| s.limiter.on));
        assert_eq!(bass.eq.bands.iter().map(|b| b.kind).collect::<Vec<_>>(), [BandKind::LowShelf, BandKind::Peak, BandKind::Peak, BandKind::HighShelf]);
    }

    #[test]
    fn missing_stages_are_flat_and_wrong_values_are_named() {
        let s: OutputSettings = serde_json::from_str(r#"{"limiter": {"on": true}}"#).unwrap();
        assert_eq!(s, OutputSettings { limiter: Limiter { on: true, ceiling_db: -1.0 }, ..OutputSettings::flat() });
        let mut bad = OutputSettings::night();
        bad.eq.bands.as_mut_slice()[0].gain_db = 30.0;
        assert_eq!(bad.check(), Err("eq.bands.0.gain_db must be between -12 and 12 dB".into()));
        assert_eq!(bad.sanitized().eq.bands.as_slice()[0].gain_db, 12.0);
        // An output boosts by 12 dB at most, the gain as each band; it may cut
        // further than a microphone.
        bad.eq.bands.as_mut_slice()[0].gain_db = -30.0;
        bad.gain.db = 20.0;
        assert_eq!(bad.check(), Err("eq.bands.0.gain_db must be between -12 and 12 dB".into()));
        let held = bad.sanitized();
        assert_eq!((held.eq.bands.as_slice()[0].gain_db, held.gain.db), (-12.0, 12.0));
        bad.gain.db = -30.0;
        assert_eq!(bad.sanitized().gain.db, -30.0);
        bad.compressor.ratio = f32::NAN;
        assert_eq!(bad.sanitized().compressor.ratio, Compressor::default().ratio);
    }
}
