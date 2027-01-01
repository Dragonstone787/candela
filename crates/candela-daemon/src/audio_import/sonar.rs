//! SteelSeries Sonar's presets (description 3.4, 4.4, 5.4, 6.2): the rows of
//! `configs` in its `database.db`, read from private in-memory copies of the
//! database and its log ([`crate::import_files::sqlite`]; Sonar's live
//! database is never opened with SQLite, 11), each row's `data` a JSON preset
//! for one of Sonar's channels.
//!
//! Columns are found by name, never by place. A preset belongs to a Sonar
//! channel, not a device: the user chooses the output (or, for the
//! microphone channel's presets, the microphone) it is for (5.4).

use super::model::{Chain, Item, Line, Target, db, num};
use crate::import_files::sqlite::{Db, Row, Value as Cell};
use candela_micfx::eq::{Band, BandKind};
use serde_json::Value;

/// The newest preset layout seen (7.2).
pub(super) const NEWEST_SCHEMA: i64 = 4;

/// Sonar's channel by its number in `vad` (3.4).
fn channel(vad: i64) -> Option<(&'static str, bool)> {
    Some(match vad {
        1 => ("Game", true),
        2 => ("Chat", true),
        3 => ("Microphone", false),
        4 => ("Media", true),
        5 => ("Aux", true),
        _ => return None,
    })
}

fn cell_text(c: Option<&Cell>) -> Option<String> {
    match c? {
        Cell::Text(t) => Some(t.clone()),
        Cell::Blob(b) => Some(String::from_utf8_lossy(b).into_owned()),
        Cell::Int(i) => Some(i.to_string()),
        Cell::Real(r) => Some(r.to_string()),
        Cell::Null => None,
    }
}

fn cell_int(c: Option<&Cell>) -> Option<i64> {
    match c? {
        Cell::Int(i) => Some(*i),
        Cell::Text(t) => t.trim().parse().ok(),
        _ => None,
    }
}

/// Column `name`'s place in `cols`.
fn col(cols: &[String], name: &str) -> Option<usize> {
    cols.iter().position(|c| c.eq_ignore_ascii_case(name))
}

/// Every preset of the database `main` (with its log `wal`).
pub(super) fn presets(main: &[u8], wal: &[u8]) -> Result<Vec<Item>, String> {
    let db = Db::open(main, wal)?;
    let (cols, rows) = db.table("configs")?;
    let need = |n: &str| col(&cols, n).ok_or_else(|| format!("an unknown layout: the table configs has no column {n}"));
    let (id, name, vad, data) = (need("id")?, need("name")?, need("vad")?, need("data")?);
    let (schema, preset) = (col(&cols, "schema_version"), col(&cols, "is_preset"));
    // Which preset each channel uses now.
    let selected: Vec<(i64, String)> = match db.table("selected_config") {
        Ok((scols, srows)) => match (col(&scols, "vad"), col(&scols, "config_id")) {
            // `vad` may be the table's integer key, which SQLite keeps as the
            // row's id with the column empty.
            (Some(v), Some(c)) => srows.iter().filter_map(|r| Some((cell_int(r.values.get(v)).unwrap_or(r.rowid), cell_text(r.values.get(c))?))).collect(),
            _ => Vec::new(),
        },
        Err(_) => Vec::new(),
    };
    let mut out = Vec::new();
    for r in &rows {
        out.push(item(r, (id, name, vad, data, schema, preset), &selected));
    }
    // The user's own first, then by channel and name.
    out.sort_by_key(|i| (i.labels.iter().any(|l| l == "Built in"), i.name.to_lowercase()));
    Ok(out)
}

type Cols = (usize, usize, usize, usize, Option<usize>, Option<usize>);

fn item(r: &Row, (id, name, vad, data, schema, preset): Cols, selected: &[(i64, String)]) -> Item {
    let v = |i: usize| r.values.get(i);
    let key = cell_text(v(id)).unwrap_or_else(|| format!("row {}", r.rowid));
    let title = cell_text(v(name)).filter(|n| !n.trim().is_empty()).unwrap_or_else(|| "Unnamed".into());
    let channel_no = cell_int(v(vad)).unwrap_or(0);
    let Some((ch, output)) = channel(channel_no) else {
        let mut it = Item::new(format!("sonar:{key}"), title, Target::Listed);
        it.problem = Some(format!("for Sonar channel {channel_no}, which Candela doesn’t know"));
        return it;
    };
    let full = format!("{ch} · {title}");
    let builtin = preset.and_then(|p| cell_int(v(p))).is_some_and(|x| x != 0);
    let in_use = selected.iter().any(|(sv, cid)| *sv == channel_no && *cid == key);
    let schema_v = schema.and_then(|s| cell_int(v(s)));
    let parsed: Result<Value, String> = cell_text(v(data)).ok_or_else(|| "it holds no settings".to_string()).and_then(|t| serde_json::from_str(&t).map_err(|e| format!("its settings aren’t JSON: {e}")));
    let mut it = match parsed {
        Ok(d) if d.is_object() => Item::effects(format!("sonar:{key}"), full, chain(&d, output)),
        Ok(_) => {
            let mut it = Item::new(format!("sonar:{key}"), full, if output { Target::Output } else { Target::Microphone });
            it.problem = Some("its settings aren’t a JSON object".into());
            it
        }
        Err(why) => {
            let mut it = Item::new(format!("sonar:{key}"), full, if output { Target::Output } else { Target::Microphone });
            it.problem = Some(why);
            it
        }
    };
    if builtin {
        it.labels.push("Built in".into());
    }
    if in_use {
        it.labels.push("In use".into());
    }
    if let Some(s) = schema_v.filter(|s| *s > NEWEST_SCHEMA) {
        it.notes.push(format!("Layout version {s} is newer than the {NEWEST_SCHEMA} Candela knows: read as far as it is understood."));
    }
    it
}

/// A state object's `enabled`.
fn on(v: &Value) -> bool {
    v["enabled"].as_bool() == Some(true) || v.as_bool() == Some(true)
}

/// A preset's JSON as an output's (`output`) or a microphone's effects (6.2).
pub(super) fn chain(d: &Value, output: bool) -> Chain {
    let mut c = Chain::new(output);
    if d["globalEnableState"].as_bool() == Some(false) {
        c.enabled = Some(false);
        c.lines.push(Line::exact("globalEnableState: false", None, "the device’s effects off"));
    }
    let eq = &d["parametricEQ"];
    if eq.is_object() {
        let enabled = eq["enabled"].as_bool();
        if let Some(e) = enabled {
            c.eq_on = Some(e);
        }
        // filter1, filter2, … in their numbers' order.
        let mut filters: Vec<(u32, &Value)> = eq.as_object().into_iter().flatten().filter_map(|(k, v)| Some((k.strip_prefix("filter")?.parse::<u32>().ok()?, v))).collect();
        filters.sort_by_key(|(n, _)| *n);
        for (n, f) in filters {
            let at = Some(format!("filter{n}"));
            let kind = match f["type"].as_str().unwrap_or_default() {
                "peakingEQ" => Some(BandKind::Peak),
                "lowShelving" => Some(BandKind::LowShelf),
                "highShelving" => Some(BandKind::HighShelf),
                "highPass" => Some(BandKind::LowCut),
                _ => None,
            };
            let (hz, gain, q) = (f["frequency"].as_f64(), f["gain"].as_f64().unwrap_or(0.0), f["qFactor"].as_f64());
            let band_on = f["enabled"].as_bool().unwrap_or(true);
            let found = format!("{} {} Hz {} Q {}{}", f["type"].as_str().unwrap_or("?"), hz.map_or("?".into(), |h| num(h, 2)), db(gain), q.map_or("?".into(), |q| num(q, 4)), if band_on { "" } else { ", not enabled" });
            let Some(kind) = kind else {
                c.left_out(found, at, "a filter type Candela has no counterpart for");
                continue;
            };
            match (hz.filter(|h| h.is_finite() && *h > 0.0), q.filter(|q| q.is_finite() && *q > 0.0)) {
                (Some(hz), Some(q)) if gain.is_finite() => {
                    let b = Band { kind, on: band_on, hz: hz as f32, gain_db: gain as f32, q: q as f32 };
                    c.band(found, at, b, None);
                }
                _ => c.left_out(found, at, "its frequency, gain or Q is missing or not a number above 0"),
            }
        }
        if !c.bands.is_empty() {
            // Description 14.
            c.notes.push("Sonar’s filters are taken to be the Audio EQ Cookbook’s, as Candela’s are; one source says so, Sonar’s own description doesn’t.".into());
        }
    }
    if output {
        if let Some(g) = d["generalGain"].as_f64().filter(|g| g.is_finite()) {
            c.gain(format!("generalGain: {}", num(g, 2)), None, g);
        }
        for (key, what) in [
            ("bassBoostState", "bass boost"),
            ("trebleBoostState", "treble boost"),
            ("voiceClarityState", "voice clarity"),
            ("smartVolume", "smart volume"),
            ("virtualSurroundState", "virtual surround"),
        ] {
            if on(&d[key]) {
                c.left_out(format!("{key}: on"), None, format!("{what}: Candela has nothing like it"));
            }
        }
        if d["reverbGainDB"].as_f64().is_some_and(|g| g != 0.0) {
            c.left_out("reverbGainDB", None, "reverb: Candela has none");
        }
    } else {
        let gate = &d["noiseGateState"];
        if gate.is_object() {
            let threshold = gate["value"].as_f64().filter(|v| v.is_finite());
            c.gate = Some((on(gate), threshold));
            let words = match (on(gate), threshold) {
                (true, Some(t)) => format!("noise gate on, opened by level, threshold {}", db(t.clamp(-80.0, 0.0))),
                (true, None) => "noise gate on".into(),
                (false, _) => "noise gate off".into(),
            };
            c.lines.push(Line::approx(format!("noiseGateState: {}{}", if on(gate) { "on" } else { "off" }, threshold.map_or(String::new(), |t| format!(", value {}", num(t, 2)))), None, words, "Sonar’s gate value is taken to be a threshold in dB; its unit isn’t confirmed")); // Description 14.
        }
        for (key, what) in [
            ("noiseReductionState", "noise reduction"),
            ("noiseCancelingState", "noise cancelling"),
            ("volumeStabilizerState", "volume stabiliser"),
            ("impactNoiseReductionState", "impact noise reduction"),
            ("automaticNoiseGateState", "automatic noise gate"),
            ("acousticEchoCancelingState", "echo cancelling"),
        ] {
            if on(&d[key]) {
                c.left_out(format!("{key}: on"), None, format!("{what}: its scale isn’t known; switch Candela’s noise removal on by hand if you want it"));
            }
        }
    }
    c
}

#[cfg(test)]
// 0.7071 is the Q the description's examples write, not 1/√2 itself.
#[allow(clippy::approx_constant)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Golden G5, its keys in another order than the description's table.
    #[test]
    fn a_game_preset_becomes_an_outputs_effects() {
        let d = json!({
            "bassBoostState": {"value": 3.0, "enabled": true},
            "parametricEQ": {
                "filter4": {"qFactor": 0.7071, "gain": 0.0, "frequency": 20.0, "type": "highPass", "enabled": true},
                "filter3": {"enabled": false, "type": "peakingEQ", "frequency": 2000.0, "gain": 4.0, "qFactor": 0.7071},
                "enabled": true,
                "filter2": {"type": "peakingEQ", "qFactor": 1.2, "frequency": 250.0, "gain": -1.5, "enabled": true},
                "filter1": {"frequency": 40.0, "type": "lowShelving", "enabled": true, "gain": 3.5, "qFactor": 0.7071},
            },
            "generalGain": -2.0,
            "globalEnableState": true,
        });
        let c = chain(&d, true);
        let got: Vec<(BandKind, bool, f32, f32, f32)> = c.bands.iter().map(|b| (b.kind, b.on, b.hz, b.gain_db, b.q)).collect();
        assert_eq!(
            got,
            [
                (BandKind::LowShelf, true, 40.0, 3.5, 0.7071),
                (BandKind::Peak, true, 250.0, -1.5, 1.2),
                (BandKind::Peak, false, 2000.0, 4.0, 0.7071),
                (BandKind::LowCut, true, 20.0, 0.0, 0.7071),
            ]
        );
        let p = c.patch();
        assert_eq!(p["eq"]["on"], true);
        assert_eq!(p["pre_gain"], json!({"on": true, "db": -2.0}));
        assert_eq!(c.enabled, None);
        assert!(c.lines.iter().any(|l| l.found == "bassBoostState: on" && l.candela.is_none()));
    }

    #[test]
    fn a_microphone_preset_sets_the_gate_and_lists_the_rest() {
        let d = json!({"noiseGateState": {"enabled": true, "value": -50.0}, "noiseCancelingState": {"enabled": true, "value": 0.9}, "globalEnableState": false});
        let c = chain(&d, false);
        assert_eq!(c.patch()["gate"], json!({"on": true, "mode": "level", "threshold_db": -50.0}));
        assert_eq!(c.enabled, Some(false));
        assert!(c.lines.iter().any(|l| l.found.starts_with("noiseCancelingState") && l.candela.is_none()));
    }
}
