//! The settings file a host reads: one device's effects, as versioned JSON, a
//! microphone's ([`render`], [`parse`]) or an output's ([`render_output`],
//! [`parse_output`]).
//!
//! The service renders it and a host (on Windows, Candela's audio plugin on that
//! device) reads it. Where the file lives, and how a host learns it changed, come
//! with the host. A microphone's:
//!
//! ```json
//! {
//!   "format": "candela-micfx",
//!   "version": 1,
//!   "kind": "input",
//!   "device": "{0.0.1.00000000}.{6f2a…}",
//!   "name": "Microphone (Elgato Wave:3)",
//!   "enabled": true,
//!   "settings": {
//!     "input_gain": { "on": true, "db": 0.0, "auto": true, "target_db": -20.0 },
//!     "low_cut": { "on": true, "hz": 80 },
//!     "declick": { "on": true, "strength": 50.0 },
//!     "noise": { "mode": "strong", "reduction_db": 24.0, "pause_db": 24.0, "expand_db": 25.0 },
//!     "gate": { "on": false, "mode": "voice", "threshold_db": -50.0, "attack_ms": 2.0, "hold_ms": 300.0, "release_ms": 250.0, "range_db": 10.0 },
//!     "eq": {
//!       "on": true,
//!       "bands": [
//!         { "type": "low_shelf", "on": true, "hz": 120.0, "gain_db": 0.0, "q": 0.71 },
//!         { "type": "peak", "on": true, "hz": 400.0, "gain_db": 0.0, "q": 1.0 },
//!         { "type": "peak", "on": true, "hz": 3000.0, "gain_db": 0.0, "q": 1.0 },
//!         { "type": "high_shelf", "on": true, "hz": 10000.0, "gain_db": 0.0, "q": 0.71 }
//!       ],
//!       "low_shelf": { "hz": 120.0, "gain_db": 0.0, "q": 0.71 },
//!       "peak_1": { "hz": 400.0, "gain_db": 0.0, "q": 1.0 },
//!       "peak_2": { "hz": 3000.0, "gain_db": 0.0, "q": 1.0 },
//!       "high_shelf": { "hz": 10000.0, "gain_db": 0.0, "q": 0.71 }
//!     },
//!     "compressor": { "on": true, "threshold_db": -20.0, "ratio": 2.5, "attack_ms": 10.0, "release_ms": 150.0, "knee_db": 6.0, "makeup_db": 3.0 },
//!     "limiter": { "on": true, "ceiling_db": -1.0 },
//!     "gain": { "on": true, "db": 0.0 }
//!   }
//! }
//! ```
//!
//! An output's has `"version": 2`, `"kind": "output"`, the output's id and name,
//! and [`OutputSettings`]: `eq` (`on` and `bands` only), `compressor`, `limiter`
//! and `gain`, as above.
//!
//! - `format` is always `candela-micfx`. `version` is [`VERSION`] for a
//!   microphone and [`OUTPUT_VERSION`] for an output. A version a host doesn't
//!   know is refused: a later Candela that changes the meaning of a field raises
//!   it. Adding a field doesn't: a host ignores fields it doesn't know, and a
//!   missing one takes its default (a microphone's the "Clean voice" preset's, an
//!   output's the "Flat" preset's).
//! - `kind` says which chain the file is for, `input` (a microphone; missing is
//!   `input`, as in 0.1.19-beta.7's files) or `output`. [`parse`] refuses an output's file and
//!   [`parse_output`] a microphone's, so a host never runs one chain's settings
//!   on the other: a capture plugin can't play an output's file, nor the reverse.
//!   An output's file has version 2 so that a host from before outputs (0.1.19-beta.7,
//!   which reads version 1 and knows no `kind`) refuses it too.
//! - `device` is the device's id as Candela's device list has it (on Windows the
//!   audio endpoint's id), `name` its name when the file was written.
//! - `enabled` false: the host passes the sound through untouched.
//! - `settings` are those of [`Settings`] or [`OutputSettings`], in the units the
//!   names say; a host pulls every value into its limits before it runs them
//!   ([`Settings::sanitized`]).
//! - A microphone's `eq` has its bands (`bands`, up to ten), and also the four
//!   fixed bands of 0.1.19-beta.7's equaliser (`low_shelf`, `peak_1`, `peak_2`,
//!   `high_shelf`; `crate::eq::Legacy`), which 0.1.19-beta.7's plugin reads instead,
//!   ignoring `bands` and `kind`: it runs the bands that fit those four places (a
//!   low shelf at 20–500 Hz, two peaks, a high shelf at 1–20 kHz, each the first
//!   that is on), the others written flat so it skips them, and every other stage
//!   as this version does. A host of this version reads `bands` and ignores the
//!   four when `bands` is there.
//! - `gain` is for the plugins of 0.1.19-beta.8 and earlier, whose chain ends
//!   with a gain after the limiter and which know neither `input_gain` nor
//!   `declick` nor the gate's `mode`: it is the input gain where that turns the
//!   sound down and 0 dB where it would turn it up, since past their limiter a
//!   boost would clip ([`Settings::legacy_gain`]). A host of this version ignores
//!   `gain` when `input_gain` is there; settings without `input_gain` are from
//!   before it and are read as [`Settings`] says.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::output::OutputSettings;
use crate::settings::Settings;

/// The `format` field.
pub const FORMAT: &str = "candela-micfx";
/// The `version` field of a microphone's file, which this crate writes and reads.
pub const VERSION: u32 = 1;
/// The `version` field of an output's file.
pub const OUTPUT_VERSION: u32 = 2;

/// Which chain a file is for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// A microphone's.
    #[default]
    Input,
    /// An output's.
    Output,
}

/// A microphone's file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HostFile {
    pub format: String,
    pub version: u32,
    #[serde(default)]
    pub kind: Kind,
    pub device: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub settings: Settings,
}

/// An output's file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OutputFile {
    pub format: String,
    pub version: u32,
    #[serde(default)]
    pub kind: Kind,
    pub device: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub settings: OutputSettings,
}

/// `v` as JSON with its `f32`s as written (0.71, not 0.7099999785423279).
fn tidy<T: Serialize>(v: &T) -> Value {
    serde_json::to_string(v).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or(Value::Null)
}

/// The file for one microphone, with 0.1.19-beta.7's four bands and the gain
/// of 0.1.19-beta.8 and earlier for their plugins.
pub fn render(device: &str, name: &str, enabled: bool, settings: &Settings) -> String {
    let file = HostFile { format: FORMAT.into(), version: VERSION, kind: Kind::Input, device: device.into(), name: name.into(), enabled, settings: *settings };
    let mut v = tidy(&file);
    if let (Some(eq), Value::Object(old)) = (v.pointer_mut("/settings/eq").and_then(Value::as_object_mut), tidy(&settings.eq.legacy().0)) {
        eq.extend(old);
    }
    if let Some(s) = v.pointer_mut("/settings").and_then(Value::as_object_mut) {
        s.insert("gain".into(), tidy(&settings.legacy_gain()));
    }
    // Strings, numbers and booleans always serialise.
    serde_json::to_string_pretty(&v).unwrap_or_default()
}

/// The file for one output.
pub fn render_output(device: &str, name: &str, enabled: bool, settings: &OutputSettings) -> String {
    let file = OutputFile { format: FORMAT.into(), version: OUTPUT_VERSION, kind: Kind::Output, device: device.into(), name: name.into(), enabled, settings: *settings };
    serde_json::to_string_pretty(&tidy(&file)).unwrap_or_default()
}

/// Reads a microphone's file: its settings pulled into their limits. An output's
/// file is refused.
pub fn parse(text: &str) -> Result<HostFile, String> {
    let mut file: HostFile = serde_json::from_str(text).map_err(|e| format!("not a microphone effects file: {e}"))?;
    if file.format != FORMAT {
        return Err(format!("not a microphone effects file (format {:?})", file.format));
    }
    if file.kind != Kind::Input {
        return Err("an output's effects file, not a microphone's".to_string());
    }
    if file.version != VERSION {
        return Err(format!("microphone effects file version {} (this host reads {VERSION})", file.version));
    }
    file.settings = file.settings.sanitized();
    Ok(file)
}

/// Reads an output's file: its settings pulled into their limits. A microphone's
/// file is refused.
pub fn parse_output(text: &str) -> Result<OutputFile, String> {
    let mut file: OutputFile = serde_json::from_str(text).map_err(|e| format!("not an output effects file: {e}"))?;
    if file.format != FORMAT {
        return Err(format!("not an output effects file (format {:?})", file.format));
    }
    if file.kind != Kind::Output {
        return Err("a microphone's effects file, not an output's".to_string());
    }
    if file.version != OUTPUT_VERSION {
        return Err(format!("output effects file version {} (this host reads {OUTPUT_VERSION})", file.version));
    }
    file.settings = file.settings.sanitized();
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eq::{Band, BandKind};
    use crate::output::OutputPreset;
    use crate::settings::Preset;

    #[test]
    fn a_rendered_file_reads_back() {
        let s = Preset::Broadcast.settings();
        let text = render("{0.0.1.00000000}.{abc}", "Microphone (Elgato Wave:3)", true, &s);
        let file = parse(&text).unwrap();
        let want = HostFile {
            format: FORMAT.into(),
            version: 1,
            kind: Kind::Input,
            device: "{0.0.1.00000000}.{abc}".into(),
            name: "Microphone (Elgato Wave:3)".into(),
            enabled: true,
            settings: s,
        };
        assert_eq!(file, want);
        let v: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(v["format"], "candela-micfx");
        assert_eq!(v["kind"], "input");
        assert_eq!(v["settings"]["noise"]["mode"], "strong");
        assert_eq!(v["settings"]["compressor"]["ratio"], 3.0);
        assert_eq!(v["settings"]["eq"]["bands"][2]["gain_db"], 2.0);
        assert_eq!(v["settings"]["eq"]["peak_2"], serde_json::json!({ "hz": 3500.0, "gain_db": 2.0, "q": 1.0 }));
        assert_eq!(v["settings"]["gate"]["mode"], "voice");
        assert!(text.contains("0.71") && !text.contains("0.70999"), "{text}");

        let o = OutputPreset::ClearVoices.settings();
        let text = render_output("{0.0.0.00000000}.{def}", "Speakers", true, &o);
        let file = parse_output(&text).unwrap();
        assert_eq!((file.version, file.kind, file.settings, file.enabled), (2, Kind::Output, o, true));
        let v: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert!(v["settings"]["eq"].get("peak_1").is_none() && v["settings"].get("noise").is_none());
    }

    #[test]
    fn the_documented_example_reads_as_clean_voice() {
        let doc = include_str!("file.rs");
        let start = doc.find("//! ```json").unwrap();
        let end = start + doc[start..].find("//! ```\n").unwrap();
        let json: String = doc[start..end].lines().skip(1).map(|l| l.trim_start_matches("//!").trim_start()).collect::<Vec<_>>().join("\n");
        let file = parse(&json.replace('…', "")).unwrap();
        assert_eq!(file.settings, Settings::default());
        assert!(file.enabled);
        // What the service writes for Clean voice is the example, field for field.
        let written: serde_json::Value = serde_json::from_str(&render(&file.device, &file.name, true, &Settings::default())).unwrap();
        let doc: serde_json::Value = serde_json::from_str(&json.replace('…', "")).unwrap();
        assert_eq!(written, doc);
    }

    #[test]
    fn other_files_kinds_and_versions_are_refused_and_values_pulled_in() {
        assert!(parse("{}").is_err());
        assert!(parse(r#"{"format":"x","version":1,"device":"d"}"#).unwrap_err().contains("format"));
        assert!(parse(r#"{"format":"candela-micfx","version":2,"device":"d"}"#).unwrap_err().contains("version 2"));
        let f = parse(r#"{"format":"candela-micfx","version":1,"device":"d","settings":{"input_gain":{"db":0,"auto":true},"limiter":{"ceiling_db":9},"future":1}}"#).unwrap();
        assert_eq!(f.settings.limiter.ceiling_db, 0.);
        assert!(!f.enabled);
        assert_eq!(f.settings.gate, Settings::default().gate);
        // A capture host never runs an output's file, nor a render host a
        // microphone's (also one from before kinds, which is a microphone's).
        let out = render_output("o", "Speakers", true, &OutputPreset::Night.settings());
        assert!(parse(&out).unwrap_err().contains("an output's"));
        let mic = render("m", "Mic", true, &Settings::default());
        assert!(parse_output(&mic).unwrap_err().contains("a microphone's"));
        assert!(parse_output(r#"{"format":"candela-micfx","version":1,"device":"d"}"#).unwrap_err().contains("a microphone's"));
        assert!(parse_output(r#"{"format":"candela-micfx","version":3,"kind":"output","device":"d"}"#).unwrap_err().contains("version 3"));
        assert!(parse(r#"{"format":"candela-micfx","version":1,"kind":"speaker","device":"d"}"#).is_err());
        let o = parse_output(r#"{"format":"candela-micfx","version":2,"kind":"output","device":"d","settings":{"gain":{"on":true,"db":99}}}"#).unwrap();
        assert_eq!((o.settings.gain.db, o.settings.eq.on), (12., false), "an output's gain boosts by 12 dB at most");
    }

    #[test]
    fn a_file_for_the_older_plugin_carries_the_bands_it_can_run() {
        // What 0.1.19-beta.7's plugin reads from a new file: the four fixed bands (its
        // `Equaliser`, which ignores `bands`), and every other stage as before.
        #[derive(Deserialize)]
        struct OldEq {
            on: bool,
            low_shelf: crate::eq::LegacyBand,
            peak_1: crate::eq::LegacyBand,
            peak_2: crate::eq::LegacyBand,
            high_shelf: crate::eq::LegacyBand,
        }
        let mut s = Settings::default();
        s.eq.bands = crate::eq::Bands::from_slice(&[
            Band::new(BandKind::LowCut, 70., 0., 0.71),
            Band::new(BandKind::Peak, 250., -3., 1.2),
            Band::new(BandKind::HighShelf, 8000., 2.5, 0.71),
            Band::new(BandKind::Peak, 5000., 1.5, 2.),
            Band::new(BandKind::Peak, 1000., 4., 1.),
        ])
        .unwrap();
        let text = render("d", "Mic", true, &s);
        let v: serde_json::Value = serde_json::from_str(&text).unwrap();
        let old: OldEq = serde_json::from_value(v["settings"]["eq"].clone()).unwrap();
        assert!(old.on);
        assert_eq!((old.low_shelf.gain_db, old.low_shelf.hz), (0., 120.), "no low shelf: flat, skipped");
        assert_eq!((old.peak_1.hz, old.peak_1.gain_db, old.peak_1.q), (250., -3., 1.2));
        assert_eq!((old.peak_2.hz, old.peak_2.gain_db), (5000., 1.5));
        assert_eq!((old.high_shelf.hz, old.high_shelf.gain_db), (8000., 2.5));
        // This version reads the bands, all five.
        assert_eq!(parse(&text).unwrap().settings.eq, s.eq);
    }

    #[test]
    fn a_file_for_the_older_plugin_never_boosts_after_its_limiter() {
        // 0.1.19-beta.8's plugin runs `gain` after its limiter: an input gain that
        // boosts is left out of it, one that turns down is kept.
        let mut s = Settings::default();
        s.input_gain.db = 12.;
        let v: serde_json::Value = serde_json::from_str(&render("d", "Mic", true, &s)).unwrap();
        assert_eq!(v["settings"]["gain"], serde_json::json!({ "on": true, "db": 0.0 }));
        assert_eq!(v["settings"]["input_gain"], serde_json::json!({ "on": true, "db": 12.0, "auto": true, "target_db": -20.0 }));
        s.input_gain.db = -6.;
        let text = render("d", "Mic", true, &s);
        let v: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(v["settings"]["gain"], serde_json::json!({ "on": true, "db": -6.0 }));
        // This version runs the input gain and ignores `gain`.
        assert_eq!(parse(&text).unwrap().settings, s);
        // Every key 0.1.19-beta.8 had is still there, with its meaning.
        for key in ["low_cut", "noise", "gate", "eq", "compressor", "limiter", "gain"] {
            assert!(v["settings"].get(key).is_some(), "{key}");
        }
    }
}
