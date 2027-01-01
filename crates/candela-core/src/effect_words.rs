//! The words the website shows for the effects' settings (`GET /api/effects`):
//! a speed as Still…Fast, a direction as arrows, a share as a percentage,
//! milliseconds in seconds, units after the value instead of in the label, words
//! for choices, and the settings few people change kept under "More".
//!
//! It goes by each setting's key and kind, not by effect, so a setting an effect
//! gains later ("speed", "angle", "smoothing_ms") is shown the same way without
//! a change here. The settings themselves (keys, ranges, what the service takes)
//! are the catalogue's ([`crate::effects::catalog`]); only how they read changes.

use crate::effects::{EffectInfo, ParamInfo, ParamKind, ParamShow};

/// Words for choices that need more than their name, by option.
const OPTION_WORDS: &[(&str, &str)] = &[
    ("along", "Along each zone"),
    ("left_to_right", "Left to right"),
    ("right_to_left", "Right to left"),
    ("bottom_to_top", "Bottom to top"),
    ("top_to_bottom", "Top to bottom"),
    ("custom", "Custom order"),
    ("fill", "Fill"),
    ("color", "Colour"),
    ("colour", "Colour"),
    ("canvas", "From the screen"),
    ("off", "Leave to the layers below"),
    ("level", "Level"),
    ("spectrum", "Spectrum"),
    ("pulse", "Pulse"),
    ("beat", "The beat"),
];

/// Words in place of an engineer's label, by key (the label stays when it is fine).
const LABELS: &[(&str, &str)] = &[
    ("saturation", "Colour strength"),
    ("min", "Lowest brightness"),
    ("depth", "How far in it looks"),
    ("smoothing_ms", "Smoothing"),
    ("hold_ms", "Hold on black"),
    ("fade_ms", "Then fade out"),
    ("fade", "Fade time"),
    ("period", "Breath length"),
    ("density", "Sparkles"),
];

/// Help that says it better, by key; "" drops a help the control makes plain.
const HELP: &[(&str, &str)] = &[
    ("palette", "Pick a palette, or make your own"),
    ("speed", ""),
    ("angle", ""),
    ("saturation", ""),
    ("scale", "How many times the effect fits across your setup"),
];

/// Settings few people change, by effect and key ("*": in every effect).
const ADVANCED: &[(&str, &str)] = &[
    ("screen_ambience", "depth"),
    ("screen_ambience", "smoothing_ms"),
    ("screen_ambience", "unmapped"),
    ("screen_ambience", "letterbox"),
    ("audio", "smoothing_ms"),
    ("audio", "rise_ms"),
    ("*", "background"),
];

fn find(table: &[(&'static str, &'static str)], key: &str) -> Option<&'static str> {
    table.iter().find(|(k, _)| *k == key).map(|(_, v)| *v)
}

/// The label without a unit in brackets: "Fall time (ms)" becomes "Fall time".
/// Other notes in brackets ("Colours (per zone)") stay.
fn without_unit(label: &'static str) -> &'static str {
    match label.rfind(" (") {
        Some(i) if matches!(&label[i..], " (ms)" | " (s)" | " (%)" | " (°)") => &label[..i],
        _ => label,
    }
}

/// Dresses one setting of effect `kind`.
fn dress_param(kind: &str, p: &mut ParamInfo) {
    let number = matches!(p.kind, ParamKind::Number | ParamKind::Bindable);
    let share = number && p.min.is_some_and(|m| m >= 0.0) && p.max.is_some_and(|m| m <= 2.0);
    if number {
        if p.key == "speed" {
            p.show = Some(ParamShow::Speed);
        } else if p.key == "angle" {
            p.show = Some(ParamShow::Direction);
            p.unit = "°";
        } else if p.key.ends_with("_ms") {
            p.show = Some(ParamShow::Seconds);
            p.unit = "s";
        } else if matches!(p.key, "fade" | "period") {
            p.unit = "s";
        } else if p.key == "sensitivity" {
            p.unit = "×";
        } else if share && matches!(p.key, "saturation" | "min" | "width" | "length" | "tail" | "depth" | "intensity" | "opacity") {
            p.show = Some(ParamShow::Percent);
        }
    }
    p.label = find(LABELS, p.key).unwrap_or_else(|| without_unit(p.label));
    if let Some(help) = find(HELP, p.key) {
        p.help = help;
    }
    if p.kind == ParamKind::Choice && p.option_labels.is_empty() {
        let words: Vec<&'static str> = p.options.iter().map(|o| find(OPTION_WORDS, o).unwrap_or("")).collect();
        // Words for every option, or for none (the website words the rest).
        if words.iter().all(|w| !w.is_empty()) {
            p.option_labels = words;
        }
    }
    if ADVANCED.iter().any(|(k, key)| (*k == kind || *k == "*") && *key == p.key) {
        p.advanced = true;
    }
}

/// Dresses every setting of every effect (see the module's notes).
pub fn dress(effects: &mut [EffectInfo]) {
    for e in effects {
        let kind = e.kind;
        for p in &mut e.params {
            dress_param(kind, p);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::effects::{catalog, catalog_described};

    fn param<'a>(all: &'a [EffectInfo], kind: &str, key: &str) -> &'a ParamInfo {
        let e = all.iter().find(|e| e.kind == kind).unwrap_or_else(|| panic!("no effect {kind}"));
        e.params.iter().find(|p| p.key == key).unwrap_or_else(|| panic!("{kind} has no {key}"))
    }

    #[test]
    fn speeds_directions_shares_and_times_read_as_words() {
        let all = catalog_described();
        // Every speed, in every effect that has one.
        for e in &all {
            for p in e.params.iter().filter(|p| p.key == "speed") {
                assert_eq!(p.show, Some(ParamShow::Speed), "{} speed", e.kind);
                assert_eq!(p.help, "", "{}: the words say what the number did", e.kind);
            }
        }
        let angle = param(&all, "rainbow_wave", "angle");
        assert_eq!((angle.show, angle.unit), (Some(ParamShow::Direction), "°"));
        let sat = param(&all, "rainbow_wave", "saturation");
        assert_eq!((sat.show, sat.label), (Some(ParamShow::Percent), "Colour strength"));
        let hold = param(&all, "screen_ambience", "hold_ms");
        assert_eq!((hold.show, hold.unit, hold.label), (Some(ParamShow::Seconds), "s", "Hold on black"));
        let fall = param(&all, "audio", "smoothing_ms");
        assert_eq!((fall.show, fall.unit, fall.label, fall.advanced), (Some(ParamShow::Seconds), "s", "Smoothing", true));
        assert_eq!(param(&all, "twinkle", "fade").label, "Fade time", "the unit goes after the value");
        assert_eq!(param(&all, "twinkle", "fade").unit, "s");
        assert_eq!(param(&all, "sweep", "width").show, Some(ParamShow::Percent));
    }

    #[test]
    fn choices_get_words_for_every_option_and_labels_lose_their_units() {
        let all = catalog_described();
        let dir = param(&all, "gauge", "direction");
        assert_eq!(dir.option_labels.len(), dir.options.len());
        assert_eq!(dir.option_labels[0], "Along each zone");
        let mode = param(&all, "gauge", "mode");
        assert_eq!(mode.option_labels, ["Fill", "Colour"], "colour, as everywhere else on the page");
        for e in &all {
            for p in &e.params {
                assert!(!p.label.contains("(ms)") && !p.label.contains("(s)"), "{}.{}: {}", e.kind, p.key, p.label);
                assert!(p.option_labels.is_empty() || p.option_labels.len() == p.options.len(), "{}.{}", e.kind, p.key);
            }
        }
        assert_eq!(without_unit("Fall time (ms)"), "Fall time");
        assert_eq!(without_unit("Colours (per zone)"), "Colours (per zone)", "a note that isn't a unit stays");
    }

    #[test]
    fn only_the_words_change_never_the_settings() {
        let (plain, dressed) = (catalog(), catalog_described());
        assert_eq!(plain.len(), dressed.len());
        for (a, b) in plain.iter().zip(&dressed) {
            assert_eq!(a.kind, b.kind);
            assert_eq!(a.example, b.example);
            let keys = |e: &EffectInfo| e.params.iter().map(|p| (p.key, p.kind, p.min, p.max, p.options.clone())).collect::<Vec<_>>();
            assert_eq!(keys(a), keys(b), "{}", a.kind);
        }
        // The plain catalogue says nothing of how to show its settings.
        assert!(plain.iter().flat_map(|e| &e.params).all(|p| p.show.is_none() && p.unit.is_empty() && !p.advanced));
    }

    #[test]
    fn a_setting_an_effect_gains_later_is_dressed_by_its_key() {
        let mut e = vec![EffectInfo {
            params: vec![
                crate::effects::info("speed", "Speed", ParamKind::Number, Some((0.0, 2.0)), "Cycles per second"),
                crate::effects::info("glow_ms", "Glow (ms)", ParamKind::Number, Some((0.0, 900.0)), ""),
            ],
            ..catalog().remove(0)
        }];
        dress(&mut e);
        assert_eq!(e[0].params[0].show, Some(ParamShow::Speed));
        assert_eq!((e[0].params[1].show, e[0].params[1].label), (Some(ParamShow::Seconds), "Glow"));
        let json = serde_json::to_value(&e[0].params[1]).unwrap();
        assert_eq!(json["show"], "seconds");
        assert_eq!(json["unit"], "s");
        assert!(json.get("advanced").is_none(), "false is left out: {json}");
    }
}
