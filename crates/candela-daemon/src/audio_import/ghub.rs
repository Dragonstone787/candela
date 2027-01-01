//! Logitech G HUB's cards that aren't lighting (description 4.3, 5.3, 6.3),
//! from the same settings document the lighting import reads
//! ([`crate::lighting_import::ghub_document`]: private in-memory copies of
//! `settings.db` and its log, never the live database).
//!
//! - A PRO X 2 equaliser card (`CENTURION_EQUALIZER`): the PRO X 2 family's
//!   own equaliser setting, shown with the value it would take. The import
//!   never writes it (11); the user sets it on the headset's page.
//! - A 10-band equaliser card (`EQUALIZER`, `ADVANCED`): G HUB's software
//!   equaliser, as an output's ten peak bands at octave centres with Q 1.41,
//!   approximate (G HUB's frequencies and Q are a guess, 4.3).
//! - The 5-band "Pro" card and the 2-value simple card: listed, left out (their
//!   frequencies aren't known, 14).
//! - Mouse cards: listed with their DPI steps and report rate, left out
//!   (Candela has no settings for Logitech mice).

use super::model::{Chain, HeadsetWant, Item, Line, OptionWant, Target, Wanted, db, num};
use candela_micfx::eq::{Band, BandKind};
use serde_json::{Value, json};

/// The PRO X 2 family's driver.
pub(super) const CENTURION: &str = "logitech_centurion";
/// Its equaliser's bands (logitech-centurion.md; the driver's option keys).
const CENTURION_HZ: [u16; 5] = [80, 240, 750, 2200, 6600];
/// The presets Candela's PRO X 2 driver offers, with their gains (as in
/// `candela_drivers::logitech_centurion::equaliser`): a card with the same
/// gains takes the preset's name.
const CENTURION_PRESETS: [(&str, [i64; 5]); 5] =
    [("Flat", [0, 0, 0, 0, 0]), ("Bass Boost", [4, 2, 0, 0, 0]), ("Team Chat", [-1, 2, 1, 3, 3]), ("Shooter", [-1, -1, 4, 3, 2]), ("MOBA", [0, 1, 1, 2, 4])];
/// The guess for the 10-band card's bands (4.3).
const OCTAVES: [f32; 10] = [32.0, 64.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0];

fn s<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or_default()
}

/// A card's name for people: G HUB's text keys without their prefix
/// (`EQUALIZER_FPS` → FPS).
fn card_name(card: &Value, settings: &Value) -> String {
    let raw = [s(settings, "name"), s(card, "name")].into_iter().find(|n| !n.is_empty()).unwrap_or("Unnamed");
    match raw.strip_prefix("EQUALIZER_") {
        Some(rest) if !rest.is_empty() => rest.replace('_', " "),
        _ => raw.to_string(),
    }
}

/// A model prefix in G HUB's way of writing products: `g502x` → "G502 X".
pub(super) fn model_words(prefix: &str) -> String {
    let up = prefix.to_uppercase();
    let mut out = String::new();
    let mut last: Option<char> = None;
    for c in up.chars() {
        if last.is_some_and(|l| l.is_ascii_digit()) && c.is_ascii_alphabetic() {
            out.push(' ');
        }
        out.push(c);
        last = Some(c);
    }
    out
}

/// The slots each card is assigned to, by card id.
fn slots_of(doc: &Value, card: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for p in doc["profiles"]["profiles"].as_array().into_iter().flatten() {
        for a in p["assignments"].as_array().into_iter().flatten() {
            if s(a, "cardId") == card && !out.iter().any(|x| x == s(a, "slotId")) {
                out.push(s(a, "slotId").to_string());
            }
        }
    }
    out
}

/// Every equaliser and mouse card of G HUB's document `doc`.
pub(super) fn items(doc: &Value) -> Vec<Item> {
    let mut out = Vec::new();
    for card in doc["cards"]["cards"].as_array().into_iter().flatten() {
        let id = s(card, "id");
        let key = format!("ghub:{id}");
        let built_in = card["readOnly"].as_bool() == Some(true);
        let mut it = match s(card, "attribute") {
            "CENTURION_EQUALIZER" => centurion(&key, card),
            "PRO_EQUALIZER" => {
                let st = &card["proEqualizer"];
                let gains: Vec<String> = st["bands"].as_array().into_iter().flatten().map(|g| g.as_f64().map_or("?".into(), db)).collect();
                let mut it = Item::new(key, format!("Pro equaliser · {}", card_name(card, st)), Target::Listed);
                // Description 14.
                it.lines.push(Line::left_out(format!("5 bands: {}", gains.join(", ")), None, "the card doesn’t say the bands’ frequencies and Q, and they aren’t known yet"));
                it
            }
            "EQUALIZER" => equaliser(&key, card),
            "MOUSE_SETTINGS" => mouse(&key, card, doc),
            _ => continue,
        };
        if built_in {
            it.labels.push("Built in".into());
        }
        out.push(it);
    }
    // The user's own first.
    out.sort_by_key(|i| i.labels.iter().any(|l| l == "Built in"));
    out
}

/// A PRO X 2 equaliser card (6.3, golden G6).
fn centurion(key: &str, card: &Value) -> Item {
    let st = &card["centurionEqualizer"];
    let mut it = Item::new(key, format!("PRO X 2 equaliser · {}", card_name(card, st)), Target::Headset);
    let gains: Vec<Option<f64>> = st["gains"].as_array().into_iter().flatten().map(Value::as_f64).collect();
    let found = format!("gains {}", gains.iter().map(|g| g.map_or("?".into(), db)).collect::<Vec<_>>().join(", "));
    if gains.len() != CENTURION_HZ.len() || gains.iter().any(|g| !g.is_some_and(f64::is_finite)) {
        it.problem = Some(format!("{found}: not five numbers"));
        return it;
    }
    // Whole dB within ±12, as the headset takes them.
    let whole: Vec<i64> = gains.iter().map(|g| g.unwrap_or(0.0).round().clamp(-12.0, 12.0) as i64).collect();
    let mut want = HeadsetWant { drivers: vec![CENTURION], ..HeadsetWant::default() };
    match CENTURION_PRESETS.iter().find(|(_, g)| g.as_slice() == whole.as_slice()) {
        Some((name, _)) => want.settings.push(OptionWant { key: "equaliser", found: found.clone(), value: Wanted::Exact(json!(name)) }),
        None => {
            want.settings.push(OptionWant { key: "equaliser", found: found.clone(), value: Wanted::Exact(json!("Custom")) });
            for (hz, (g, w)) in CENTURION_HZ.iter().zip(gains.iter().zip(&whole)) {
                let raw = g.unwrap_or(0.0);
                let key: &'static str = match hz {
                    80 => "equaliser_80hz",
                    240 => "equaliser_240hz",
                    750 => "equaliser_750hz",
                    2200 => "equaliser_2200hz",
                    _ => "equaliser_6600hz",
                };
                let found = if raw == *w as f64 { format!("{hz} Hz {}", db(raw)) } else { format!("{hz} Hz {} (rounded to whole dB within ±12)", db(raw)) };
                want.settings.push(OptionWant { key, found, value: Wanted::Exact(json!(w)) });
            }
        }
    }
    it.headset = Some(want);
    it.notes.push("G HUB doesn’t say which headset this card is for: it fits the PRO X 2 family.".into());
    it
}

/// A 10-band equaliser card (6.3).
fn equaliser(key: &str, card: &Value) -> Item {
    let st = &card["equalizer"];
    let name = card_name(card, st);
    let speaker = s(st, "deviceType") == "SPEAKER";
    let label = format!("{} equaliser · {name}", if speaker { "Speaker" } else { "Headset" });
    if s(st, "type") != "ADVANCED" {
        let mut it = Item::new(key, label, Target::Listed);
        let vals: Vec<String> = st["simple"].as_array().into_iter().flatten().map(|g| g.as_f64().map_or("?".into(), |g| num(g, 2))).collect();
        it.lines.push(Line::left_out(format!("simple equaliser: {}", vals.join(", ")), None, "what its two values do isn’t known (probably bass and treble)"));
        return it;
    }
    let mut c = Chain::new(true);
    let gains: Vec<Option<f64>> = st["advanced"].as_array().into_iter().flatten().map(Value::as_f64).collect();
    for (i, g) in gains.iter().enumerate() {
        let Some(hz) = OCTAVES.get(i) else {
            c.left_out(format!("band {}", i + 1), None, "more than ten bands");
            continue;
        };
        match g.filter(|g| g.is_finite()) {
            Some(g) => {
                let b = Band { kind: BandKind::Peak, on: true, hz: *hz, gain_db: g as f32, q: 1.41 };
                // Description 14.
                c.band(format!("band {} {}", i + 1, db(g)), None, b, Some("G HUB’s band frequencies and Q aren’t in the card: octave centres and one octave wide are a guess".into()));
            }
            None => c.left_out(format!("band {}", i + 1), None, "not a number"),
        }
    }
    c.notes.push("G HUB’s own equaliser runs on the headset’s or the speakers’ sound: choose that output.".into());
    Item::effects(key, label, c)
}

/// A mouse card (6.3, golden G7): listed, left out.
fn mouse(key: &str, card: &Value, doc: &Value) -> Item {
    let st = &card["mouseSettings"];
    let models: Vec<String> = slots_of(doc, s(card, "id")).iter().filter_map(|slot| slot.strip_suffix("_mouse_settings").map(model_words)).collect();
    let name = if models.is_empty() { "Mouse".to_string() } else { models.join(", ") };
    let mut it = Item::new(key, format!("{name} · mouse settings"), Target::Listed);
    let t = &st["dpiTable"];
    let levels: Vec<String> = t["levels"].as_array().into_iter().flatten().filter_map(Value::as_f64).map(|v| num(v, 0)).collect();
    let mut found = format!("{name}: DPI steps {}", if levels.is_empty() { "–".into() } else { levels.join(", ") });
    let mut extra = Vec::new();
    if let Some(d) = t["defaultDpi"].as_f64() {
        extra.push(format!("starts at {}", num(d, 0)));
    }
    if let Some(d) = t["shiftDpi"].as_f64() {
        extra.push(format!("shift {}", num(d, 0)));
    }
    if !extra.is_empty() {
        found.push_str(&format!(" ({})", extra.join(", ")));
    }
    if let Some(r) = st["reportRate"]["value"].as_f64() {
        found.push_str(&format!(", {} Hz", num(r, 0)));
    }
    it.lines.push(Line::left_out(found, None, "Candela has no settings for this mouse"));
    it
}

#[cfg(test)]
mod tests {
    use super::*;

    /// G HUB's document with these cards, the mouse card on a G502 X slot.
    pub(crate) fn doc(cards: Value) -> Value {
        json!({
            "profiles": {"profiles": [{"id": "p", "assignments": [{"slotId": "g502x_mouse_settings", "cardId": "m"}]}]},
            "cards": {"cards": cards},
        })
    }

    /// Golden G6: an FPS card for the PRO X 2 family; all 0 is Flat.
    #[test]
    fn a_pro_x_2_card_is_the_headsets_equaliser() {
        let card = |gains: Value| json!({"id": "c", "attribute": "CENTURION_EQUALIZER", "readOnly": true, "name": "EQUALIZER_FPS", "centurionEqualizer": {"deviceType": "HEADSET", "type": "CENTURION", "gains": gains, "name": "EQUALIZER_FPS"}});
        let it = &items(&doc(json!([card(json!([2, 2, 0, 4, 1]))])))[0];
        assert_eq!(it.target, Target::Headset);
        let want = it.headset.as_ref().unwrap();
        let got: Vec<(&str, Value)> = want.settings.iter().map(|o| (o.key, match &o.value { Wanted::Exact(v) => v.clone(), other => panic!("{other:?}") })).collect();
        assert_eq!(
            got,
            [("equaliser", json!("Custom")), ("equaliser_80hz", json!(2)), ("equaliser_240hz", json!(2)), ("equaliser_750hz", json!(0)), ("equaliser_2200hz", json!(4)), ("equaliser_6600hz", json!(1))]
        );
        assert_eq!(it.labels, ["Built in"]);
        let flat = &items(&doc(json!([card(json!([0, 0, 0, 0, 0]))])))[0];
        assert_eq!(flat.headset.as_ref().unwrap().settings.len(), 1);
        assert_eq!(flat.headset.as_ref().unwrap().settings[0].value, Wanted::Exact(json!("Flat")));
    }

    /// Golden G7: a mouse card listed, left out.
    #[test]
    fn a_mouse_card_is_listed_and_left_out() {
        let card = json!({"id": "m", "attribute": "MOUSE_SETTINGS", "mouseSettings": {"dpiTable": {"levels": [400, 800, 1600, 3200], "defaultDpi": 800, "shiftDpi": 400}, "reportRate": {"value": 1000}}});
        let it = &items(&doc(json!([card])))[0];
        assert_eq!(it.target, Target::Listed);
        assert_eq!(it.lines[0].found, "G502 X: DPI steps 400, 800, 1600, 3200 (starts at 800, shift 400), 1000 Hz");
        assert_eq!(it.lines[0].why.as_deref(), Some("Candela has no settings for this mouse"));
    }

    #[test]
    fn a_ten_band_card_is_approximate_and_the_others_listed() {
        let cards = json!([
            {"id": "e", "attribute": "EQUALIZER", "equalizer": {"type": "ADVANCED", "deviceType": "HEADSET", "name": "Mine", "advanced": [0.96, 3.6, 4.32, 7.68, 0, 0, 0, 0, -17, 1]}},
            {"id": "s", "attribute": "EQUALIZER", "equalizer": {"type": "SIMPLE", "simple": [0, 0]}},
            {"id": "p", "attribute": "PRO_EQUALIZER", "proEqualizer": {"bands": [2, 2, 0, 4, 1], "type": "PRO"}},
        ]);
        let list = items(&doc(cards));
        let c = list[0].chain.as_ref().unwrap();
        assert_eq!(c.bands.len(), 10);
        assert_eq!((c.bands[8].hz, c.bands[8].gain_db), (8000.0, -12.0), "clamped");
        assert!(c.lines.iter().all(|l| l.quality == super::super::model::Quality::Approximate));
        assert_eq!((list[1].target, list[2].target), (Target::Listed, Target::Listed));
    }
}
