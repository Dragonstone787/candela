//! EasyEffects' presets (description 3.6, 4.6, 6.5): one JSON file each, an
//! output preset (`output`) for an output's effects, an input preset
//! (`input`) for a microphone's. Its first equaliser that isn't bypassed becomes
//! Candela's equaliser (when all are, the first, switched off); its gains Candela's gain. Bands in the cookbook design
//! (`APO (DR)`) are exact, the other designs approximate (their shapes differ
//! slightly). The preset's other effects are listed as left out.

use super::filters::{self, Filter, Made, Shape};
use super::model::{Chain, Item, Line, db, num};
use serde_json::Value;

/// The cookbook design's name in EasyEffects (4.6).
const COOKBOOK: &str = "APO (DR)";

/// A preset's JSON, named `name`: `Err` when it isn't an EasyEffects preset.
pub(super) fn read(v: &Value, name: &str) -> Result<Item, String> {
    let (root, output) = if v["output"].is_object() {
        (&v["output"], true)
    } else if v["input"].is_object() {
        (&v["input"], false)
    } else {
        return Err("not an EasyEffects preset: no output or input effects".into());
    };
    let mut c = Chain::new(output);
    let plugins: Vec<(&String, &Value)> = root.as_object().into_iter().flatten().filter(|(_, p)| p.is_object()).collect();
    let is_eq = |key: &str| key.split('#').next().unwrap_or(key) == "equalizer";
    let bypassed = |p: &Value| p["bypass"].as_bool() == Some(true);
    // The order several equalisers run in isn't described (14.14): the first by key
    // that isn't bypassed is imported, the others are only listed. When all are, the
    // first comes in with the equaliser off.
    let eqs: Vec<&(&String, &Value)> = plugins.iter().filter(|(k, _)| is_eq(k)).collect();
    let in_use = eqs.iter().find(|(_, p)| !bypassed(p));
    let chosen = in_use.or(eqs.first()).map(|(k, _)| k.as_str());
    for (key, p) in &plugins {
        if !is_eq(key) {
            c.left_out((*key).clone(), None, "an effect Candela doesn’t import from EasyEffects");
            continue;
        }
        if Some(key.as_str()) != chosen {
            if bypassed(p) && in_use.is_some() {
                c.left_out((*key).clone(), None, "a bypassed equaliser: the one in use is imported");
            } else {
                c.left_out((*key).clone(), None, "a second equaliser: only the first is imported");
            }
            continue;
        }
        if bypassed(p) {
            c.eq_on = Some(false);
            c.lines.push(Line::exact(format!("{key} bypass: true"), None, "equaliser off"));
        }
        equaliser(key, p, &mut c);
    }
    if chosen.is_none() {
        c.notes.push("This preset has no equaliser.".into());
    }
    Ok(Item::effects(format!("easyeffects:{name}"), name, c))
}

/// An `equalizer` plugin into `c` (6.5).
fn equaliser(key: &str, p: &Value, c: &mut Chain) {
    let gain = ["input-gain", "output-gain"].iter().filter_map(|k| p[*k].as_f64().filter(|g| g.is_finite()).map(|g| (*k, g))).collect::<Vec<_>>();
    for (k, g) in gain {
        if g != 0.0 {
            c.gain(format!("{key} {k}: {}", db(g)), None, g);
        }
    }
    let count = p["num-bands"].as_u64().map_or(usize::MAX, |n| n as usize);
    let split = p["split-channels"].as_bool() == Some(true);
    let bands = |side: &str| -> Vec<&Value> {
        let mut list: Vec<(usize, &Value)> = p[side].as_object().into_iter().flatten().filter_map(|(k, v)| Some((k.strip_prefix("band")?.parse::<usize>().ok()?, v))).filter(|(n, _)| *n < count).collect();
        list.sort_by_key(|(n, _)| *n);
        list.into_iter().map(|(_, v)| v).collect()
    };
    let left = bands("left");
    if split && left != bands("right") {
        c.left_out(format!("{key}: left and right sides"), None, "the two channels have different bands: Candela’s effects treat every channel alike");
        return;
    }
    for (i, b) in left.iter().enumerate() {
        let t = b["type"].as_str().unwrap_or_default();
        let (hz, gain, q) = (b["frequency"].as_f64(), b["gain"].as_f64().unwrap_or(0.0), b["q"].as_f64());
        let mode = b["mode"].as_str().unwrap_or_default();
        let slope = b["slope"].as_str().unwrap_or("x1");
        let found = format!("band {i}: {t} {} Hz {} Q {}{}", hz.map_or("?".into(), |h| num(h, 2)), db(gain), q.map_or("?".into(), |q| num(q, 4)), if mode.is_empty() { String::new() } else { format!(", {mode}") });
        if t == "Off" {
            continue;
        }
        let shape = match t {
            "Bell" => Shape::Peak,
            "Hi-pass" => Shape::HighPass,
            "Lo-pass" => Shape::LowPass,
            "Hi-shelf" => Shape::Shelf { high: true, centre: true },
            "Lo-shelf" => Shape::Shelf { high: false, centre: true },
            _ => {
                c.left_out(found, None, format!("a {} band: Candela’s equaliser has none", if t.is_empty() { "nameless" } else { t }));
                continue;
            }
        };
        let f = Filter { fc: hz, gain: Some(gain), q, ..Filter::new(shape, t) };
        let mut why = Vec::new();
        if mode != COOKBOOK {
            why.push(format!("EasyEffects’ {} design differs slightly from the cookbook filters Candela uses", if mode.is_empty() { "unnamed" } else { mode }));
        }
        // What `slope` means isn't described (14.15): taken as a steeper cut.
        if slope != "x1" && matches!(shape, Shape::HighPass | Shape::LowPass) {
            why.push(format!("slope {slope}: steeper than Candela’s 12 dB per octave cut"));
        }
        match filters::band(&f, 48000.0) {
            Made::Band(mut band, _) => {
                band.on = b["mute"].as_bool() != Some(true);
                c.band(found, None, band, (!why.is_empty()).then(|| why.join("; ")));
            }
            Made::LeftOut(w) => c.left_out(found, None, w),
            Made::Ignored(w) => c.left_out(found, None, w),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::model::Quality;
    use candela_micfx::eq::BandKind;
    use serde_json::json;

    #[test]
    fn a_bypassed_equaliser_is_passed_over_or_comes_in_off() {
        let eq = |bypass: bool, hz: f64| json!({"bypass": bypass, "num-bands": 1, "left": {"band0": {"frequency": hz, "gain": 3.0, "q": 1.0, "type": "Bell", "mode": "APO (DR)"}}});
        // The one in use is taken, though it is the second.
        let it = read(&json!({"output": {"equalizer#0": eq(true, 100.0), "equalizer#1": eq(false, 2000.0)}}), "Two").unwrap();
        let c = it.chain.as_ref().unwrap();
        assert_eq!(c.eq_on, None);
        assert_eq!(c.bands.iter().map(|b| b.hz).collect::<Vec<_>>(), [2000.0]);
        assert!(c.lines.iter().any(|l| l.found == "equalizer#0" && l.candela.is_none()), "{:?}", c.lines);
        // All bypassed: the first, off, and its table says so.
        let it = read(&json!({"output": {"equalizer#0": eq(true, 100.0), "equalizer#1": eq(true, 2000.0)}}), "Off").unwrap();
        let c = it.chain.as_ref().unwrap();
        assert_eq!(c.eq_on, Some(false));
        assert_eq!(c.bands.iter().map(|b| b.hz).collect::<Vec<_>>(), [100.0]);
        assert!(c.lines.iter().any(|l| l.found == "equalizer#0 bypass: true" && l.candela.as_deref() == Some("equaliser off")), "{:?}", c.lines);
        assert_eq!(c.patch()["eq"]["on"], json!(false));
        // Not bypassed: as before.
        let it = read(&json!({"output": {"equalizer#0": eq(false, 100.0)}}), "On").unwrap();
        assert_eq!(it.chain.as_ref().unwrap().eq_on, None);
    }

    #[test]
    fn an_output_preset_becomes_bands_and_the_gain() {
        let v = json!({"output": {
            "blocklist": [],
            "equalizer#0": {"input-gain": -3.0, "output-gain": 1.0, "mode": "IIR", "num-bands": 3, "split-channels": false,
                "left": {"band0": {"frequency": 100.0, "gain": 4.0, "q": 0.7, "type": "Lo-shelf", "mode": "APO (DR)", "slope": "x1", "mute": false},
                         "band1": {"frequency": 1000.0, "gain": -2.0, "q": 1.5, "type": "Bell", "mode": "RLC (BT)", "slope": "x1", "mute": true},
                         "band2": {"frequency": 30.0, "gain": 0.0, "q": 0.7, "type": "Hi-pass", "mode": "APO (DR)", "slope": "x1", "mute": false},
                         "band3": {"frequency": 5000.0, "gain": 9.0, "q": 1.0, "type": "Bell", "mode": "APO (DR)"}},
                "right": {}},
            "compressor#0": {}}});
        let it = read(&v, "Perfect").unwrap();
        let c = it.chain.as_ref().unwrap();
        assert!(c.output);
        assert_eq!(c.bands.iter().map(|b| (b.kind, b.on)).collect::<Vec<_>>(), [(BandKind::LowShelf, true), (BandKind::Peak, false), (BandKind::LowCut, true)]);
        assert_eq!(c.gain_db, Some(-2.0));
        let q: Vec<Quality> = c.lines.iter().map(|l| l.quality).collect();
        assert!(q.contains(&Quality::Approximate) && q.contains(&Quality::LeftOut), "{:#?}", c.lines);
        assert!(read(&json!({"x": 1}), "x").is_err());
        let split = json!({"input": {"equalizer": {"split-channels": true, "left": {"band0": {"type": "Bell", "frequency": 100.0, "q": 1.0}}, "right": {}}}});
        let it = read(&split, "mic").unwrap();
        assert!(!it.chain.as_ref().unwrap().output);
        assert!(!it.importable());
    }
}
