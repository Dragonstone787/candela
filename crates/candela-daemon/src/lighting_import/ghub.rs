//! Logitech G HUB's settings document (description 3.3, 4.4, 5.3, 6.3): the
//! JSON in the newest row of `settings.db`'s `data` table (read from private
//! copies of the database and its log, [`super::sqlite`]), or the same JSON
//! as a plain file.
//!
//! Per G HUB profile: each device's lighting is the card assigned to its
//! `<prefix>_lighting_setting_firmware` slot; a profile's sync card applies to
//! the known lighting devices without a slot card of their own (G HUB's
//! precedence isn't confirmed, 14.15); a profile's software card adds per-key
//! pictures (4.4.3) over the device's own effects. Missing numbers are G
//! HUB's defaults (4.4: the file omits them). Effects G HUB also put into the
//! device's memory (`persistent`) are imported as live effects only (11).

use super::model::{Dev, Hint, Look, Piece, Place, Prof, Spot, skip};
use candela_core::color::Rgb;
use candela_core::device::DeviceKind;
use candela_core::effects::WaveShape;
use serde_json::{Map, Value};
use std::collections::BTreeMap;

/// The slot of a device's firmware lighting card (4.4.1).
const SLOT_TAIL: &str = "_lighting_setting_firmware";

/// The document from a file's bytes: SQLite (with the log's bytes) or JSON.
pub(crate) fn document(bytes: &[u8], wal: &[u8]) -> Result<Value, String> {
    let json: Vec<u8> = if super::sqlite::is_sqlite(bytes) {
        let db = super::sqlite::Db::open(bytes, wal)?;
        let (cols, rows) = db.table("data")?;
        let file = cols.iter().position(|c| c == "file").ok_or("the data table has no file column")?;
        let id = cols.iter().position(|c| c == "_id");
        let key = |r: &super::sqlite::Row| match id.and_then(|i| r.values.get(i)) {
            Some(super::sqlite::Value::Int(v)) => *v,
            _ => r.rowid,
        };
        let row = rows.iter().max_by_key(|r| key(r)).ok_or("the data table is empty")?;
        match row.values.get(file) {
            Some(super::sqlite::Value::Blob(b)) => b.clone(),
            Some(super::sqlite::Value::Text(t)) => t.clone().into_bytes(),
            _ => return Err("the settings row holds no document".into()),
        }
    } else {
        bytes.to_vec()
    };
    let text = std::str::from_utf8(&json).map_err(|_| "the settings document isn’t UTF-8")?;
    let v: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| format!("the settings document isn’t JSON: {e}"))?;
    if !v["profiles"]["profiles"].is_array() || !v["cards"]["cards"].is_array() {
        return Err("not G HUB’s settings: no profiles and cards lists".into());
    }
    Ok(v)
}

/// The glow behind a scanner's band, as a share of the way across (the reader's choice).
const SCANNER_TAIL: f32 = 0.2;

fn s<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or_default()
}

/// A number, G HUB's default when missing (4.4).
fn f(v: &Value, k: &str, default: f64) -> f64 {
    v[k].as_f64().unwrap_or(default)
}

/// A colour (4.4.2): `hex` "#rrggbb", or `rgba` with fractions, missing
/// channels 0. `Err` for a value out of range.
pub(super) fn color(c: &Value) -> Result<Rgb, String> {
    if let Some(h) = c["hex"].as_str() {
        return Rgb::from_hex(h).ok_or_else(|| format!("the colour {h:?} isn’t #rrggbb"));
    }
    if c["rgba"].is_object() {
        let ch = |k: &str| -> Result<u8, String> {
            let x = c["rgba"][k].as_f64().unwrap_or(0.0);
            if !(0.0..=1.0).contains(&x) {
                return Err(format!("a colour’s {k} of {x} is outside 0 to 1"));
            }
            Ok((x * 255.0).round() as u8)
        };
        return Ok(Rgb::new(ch("red")?, ch("green")?, ch("blue")?));
    }
    Err("a colour without hex or rgba".into())
}

/// `intensity`: a fraction, or a percent above 1 (4.4.2).
fn intensity(p: &Value) -> Result<f32, String> {
    let x = f(p, "intensity", 1.0);
    let x = if x > 1.0 { x / 100.0 } else { x };
    if !(0.0..=1.0).contains(&x) {
        return Err(format!("an intensity of {x} is outside 0 to 1"));
    }
    Ok(x as f32)
}

fn period(p: &Value, default: f64) -> Result<f32, String> {
    let ms = f(p, "periodInMs", default);
    if ms <= 0.0 {
        return Err(format!("a period of {ms} ms"));
    }
    Ok((ms / 1000.0) as f32)
}

fn place(zone: &str) -> Option<Place> {
    Some(match zone {
        "ZONE_PRIMARY" => Place::Main,
        "ZONE_BRANDING" => Place::Logo,
        "ZONE_ALL" | "" => Place::Device,
        "ZONE_ONE" => Place::Zones(vec![0]),
        "ZONE_TWO" => Place::Zones(vec![1]),
        "ZONE_THREE" => Place::Zones(vec![2]),
        "ZONE_FOUR" => Place::Zones(vec![3]),
        "ZONE_FIVE" => Place::Zones(vec![4]),
        _ => return None,
    })
}

/// One effect of a card (6.3).
fn effect(e: &Value, dev: &mut Dev) {
    let id = s(e, "id");
    let zone = s(e, "zoneType");
    let label = format!("{id} on {}", if zone.is_empty() { "the device" } else { zone });
    let Some(place) = place(zone) else {
        dev.left_out.push(skip(label, format!("the zone {zone} isn’t known")));
        return;
    };
    let numbered = matches!(place, Place::Zones(_));
    let params = |k: &str| e.get(k).cloned().unwrap_or(Value::Object(Map::new()));
    let piece = (|| -> Result<Option<Piece>, String> {
        Ok(Some(match id {
            "OFF" => Piece::new(&label, Look::Solid(Rgb::BLACK), place.clone()),
            "FIXED" => {
                let p = params("fixedParams");
                Piece::new(&label, Look::Solid(color(&p["color"])?.scaled(intensity(&p)?)), place.clone())
            }
            "BREATHING" => {
                let p = params("breathingParams");
                let c = color(&p["color"])?.scaled(intensity(&p)?);
                Piece::new(&label, Look::Breathing { colors: vec![c], period: period(&p, 4000.0)?, min: 0.0 }, place.clone())
                    .approx("one breath per G HUB period is assumed")
            }
            "CYCLE" | "COLOR_CYCLE_S" => {
                let p = params("cycleParams");
                let sat = f(&p, "saturation", 255.0);
                if !(0.0..=255.0).contains(&sat) {
                    return Err(format!("a saturation of {sat}"));
                }
                Piece::new(&label, Look::Cycle { speed: 1.0 / period(&p, 10000.0)?, saturation: (sat / 255.0) as f32 }, place.clone()).opacity(intensity(&p)?)
            }
            "COLORWAVE" | "COLORWAVE_S" => {
                let p = params("colorwaveParams");
                let angle = match s(&p, "direction") {
                    "LEFT" => 180.0,
                    "DOWN" | "VERTICAL" => 90.0,
                    "UP" => 270.0,
                    _ => 0.0,
                };
                let look = Look::Wave { speed: 1.0 / period(&p, 10000.0)?, scale: 1.0, per_led: None, angle, shape: WaveShape::Straight };
                Piece::new(&label, look, place.clone()).opacity(intensity(&p)?).approx("which way G HUB’s direction words run isn’t confirmed")
            }
            "KITT" => {
                let p = params("kittParams");
                let c = color(&p["color"])?.scaled(intensity(&p)?);
                let bg = if p["bgColor"].is_object() { color(&p["bgColor"])? } else { Rgb::BLACK };
                // A scanner runs there and back with a glow behind it; how long G HUB's glow is
                // isn't known.
                let look = Look::Sweep { color: c, background: bg, speed: 1.0 / period(&p, 5000.0)?, tail: SCANNER_TAIL, bounce: true };
                Piece::new(&label, look, place.clone()).approx("the length of G HUB’s scanner glow isn’t known")
            }
            _ => return Ok(None),
        }))
    })();
    match piece {
        Ok(Some(mut p)) => {
            if numbered {
                p = p.approx("G HUB’s numbered zones are taken in Candela’s zone order");
            }
            if e["persistent"].as_bool() == Some(true) {
                dev.notes.push(format!("{label}: G HUB also stored it in the device’s memory; Candela imports it only as a live effect"));
            }
            dev.pieces.push(p);
        }
        Ok(None) => dev.left_out.push(skip(label, "an effect Candela has no counterpart for")),
        Err(why) => dev.left_out.push(skip(label, why)),
    }
}

/// A card's effects (4.4.2).
fn card_effects(card: &Value, dev: &mut Dev) {
    let (settings, list) = match s(card, "attribute") {
        "FIRMWARE_LIGHTING_SETTINGS" => ("firmwareLightingSettings", "effects"),
        "SYNC_LIGHTING_SETTINGS" => ("syncLightingSettings", "effects"),
        "LIGHTING_SETTINGS" => ("lightingSettings", "firmwareEffects"),
        other => {
            dev.left_out.push(skip(format!("Card {}", s(card, "name")), format!("a card of kind {other} isn’t imported")));
            return;
        }
    };
    let st = &card[settings];
    for e in st[list].as_array().into_iter().flatten() {
        effect(e, dev);
    }
    if st["powerSavingEffects"].as_array().is_some_and(|l| !l.is_empty()) {
        dev.left_out.push(skip("Effects while idle", "what G HUB shows when the device is idle isn’t imported"));
    }
    if settings == "lightingSettings" && st["brightness"]["isOff"].as_bool() == Some(true) {
        dev.notes.push("G HUB had this device’s lighting switched off".into());
    }
}

/// G HUB's code of a key in a per-key picture, as Candela's Logitech key
/// names (6.3); `None`: no name.
fn key_name(group: &str, code: u32) -> Option<String> {
    match group {
        "PERKEY_KEYBOARD" => u16::try_from(code).ok().and_then(candela_drivers::logitech_hidpp::key_name_of_usage),
        "PERKEY_CONSUMER" => match code {
            181 => Some("Next track".into()),
            182 => Some("Previous track".into()),
            205 => Some("Play/Pause".into()),
            226 => Some("Mute".into()),
            _ => None,
        },
        "PERKEY_GKEY" => (1..=9).contains(&code).then(|| format!("G{code}")),
        "PERKEY_BRANDING" => (code == 1).then(|| "Logo".into()),
        _ => None,
    }
}

/// A per-key picture (4.4.3): `(spots, codes without a name)`.
fn picture(fx: &Value) -> Result<(Vec<(Spot, Rgb)>, usize), String> {
    let map = &fx["fixedInfo"]["lightingSlots"]["infoMap"];
    let mut groups: Vec<(String, &Value)> = Vec::new();
    match map {
        Value::Object(o) => groups.extend(o.iter().map(|(k, v)| (k.clone(), v))),
        Value::Array(a) => {
            for x in a {
                if let Some(o) = x.as_object() {
                    groups.extend(o.iter().filter(|(k, _)| k.starts_with("PERKEY_")).map(|(k, v)| (k.clone(), v)));
                }
            }
        }
        _ => return Err("a picture without its key map".into()),
    }
    let mut spots = Vec::new();
    let mut missed = 0;
    for (group, g) in groups {
        let Some(codes) = g["perKeyMap"]["colorCodeMap"].as_object() else { continue };
        for (code, c) in codes {
            let c = color(c)?;
            match code.parse::<u32>().ok().and_then(|n| key_name(&group, n)) {
                Some(name) => spots.push((Spot::Name(name), c)),
                None => missed += 1,
            }
        }
    }
    Ok((spots, missed))
}

/// The model prefix of a slot id, `g815` of `g815_lighting_setting_firmware`.
fn prefix_of(slot: &str) -> Option<&str> {
    slot.strip_suffix(SLOT_TAIL).filter(|p| !p.is_empty())
}

/// Candela's kind for G HUB's device type words.
fn kind(t: &str) -> Option<DeviceKind> {
    Some(match t {
        "KEYBOARD" => DeviceKind::Keyboard,
        "MOUSE" => DeviceKind::Mouse,
        "HEADSET" => DeviceKind::Headset,
        "MOUSEPAD" | "MOUSE_PAD" => DeviceKind::Mousepad,
        _ => return None,
    })
}

/// Every profile of the document, the desktop's active one first (4.4.1).
pub(super) fn profiles(doc: &Value) -> Vec<Prof> {
    let cards: BTreeMap<&str, &Value> = doc["cards"]["cards"].as_array().into_iter().flatten().map(|c| (s(c, "id"), c)).collect();
    let apps: BTreeMap<&str, &str> = doc["applications"]["applications"].as_array().into_iter().flatten().map(|a| (s(a, "applicationId"), s(a, "name"))).collect();
    let known: Vec<(&str, &str, &str)> = doc["devices/known"]["knownList"].as_array().into_iter().flatten().map(|d| (s(d, "modelId"), s(d, "serialNumber"), s(d, "type"))).collect();
    let app_name = |id: &str| match apps.get(id).copied() {
        Some("APPLICATION_NAME_DESKTOP") => "Desktop".to_string(),
        Some(n) if !n.is_empty() => n.to_string(),
        _ => "an application".to_string(),
    };
    let new_dev = |prefix: &str| {
        let k = known.iter().find(|(m, _, _)| *m == prefix);
        Dev {
            key: prefix.to_string(),
            hint: Hint {
                name: prefix.to_uppercase(),
                vendor: Some("Logitech".into()),
                serial: k.map(|(_, s, _)| s.to_string()).filter(|s| !s.is_empty()),
                kind: k.and_then(|(_, _, t)| kind(t)),
                prefix: Some(prefix.to_string()),
                ..Hint::default()
            },
            ..Dev::default()
        }
    };
    let mut out: Vec<(bool, Prof)> = Vec::new();
    for p in doc["profiles"]["profiles"].as_array().into_iter().flatten() {
        let app = s(p, "applicationId");
        let desktop = apps.get(app).copied() == Some("APPLICATION_NAME_DESKTOP");
        let active = p["activeForApplication"].as_bool() == Some(true);
        let name = match s(p, "name") {
            "PROFILE_NAME_DEFAULT" | "" => "Default".to_string(),
            n => n.to_string(),
        };
        let mut prof = Prof { key: format!("profile:{}", s(p, "id")), name: format!("{} · {name}", app_name(app)), ..Prof::default() };
        if active {
            prof.labels.push("In use".into());
        }
        let mut devs: Vec<Dev> = Vec::new();
        for a in p["assignments"].as_array().into_iter().flatten() {
            let Some(prefix) = prefix_of(s(a, "slotId")) else { continue };
            let mut d = new_dev(prefix);
            match cards.get(s(a, "cardId")) {
                Some(card) => card_effects(card, &mut d),
                None => d.left_out.push(skip("Its lighting card", "the profile points at a card the file doesn’t have")),
            }
            devs.push(d);
        }
        // The sync card: devices without a slot card of their own (14.15).
        if let Some(id) = p["syncLightingCard"].as_str().filter(|x| !x.is_empty()) {
            match cards.get(id) {
                Some(card) => {
                    for (model, _, t) in &known {
                        if kind(t).is_none() || devs.iter().any(|d| d.key == *model) {
                            continue;
                        }
                        let mut d = new_dev(model);
                        card_effects(card, &mut d);
                        d.notes.push("From the profile’s sync lighting, which G HUB shows on every LIGHTSYNC device without lighting of its own (not confirmed).".into());
                        devs.push(d);
                    }
                }
                None => prof.left_out.push(skip("Sync lighting", "the profile points at a card the file doesn’t have")),
            }
        }
        // The software card: per-key pictures over the device's effects.
        if let Some(id) = p["lightingCard"].as_str().filter(|x| !x.is_empty()) {
            match cards.get(id) {
                Some(card) if s(card, "attribute") == "SOFTWARE_LIGHTING_SETTINGS" || card["softwareLightingSettings"].is_object() => {
                    software(doc, card, &mut devs, &new_dev);
                }
                Some(card) => {
                    // A lighting card of another kind: one set for the profile.
                    let mut d = Dev { key: "lighting-card".into(), hint: Hint { name: "Profile lighting".into(), vendor: Some("Logitech".into()), ..Hint::default() }, ..Dev::default() };
                    card_effects(card, &mut d);
                    devs.push(d);
                }
                None => prof.left_out.push(skip("Software lighting", "the profile points at a card the file doesn’t have")),
            }
        }
        prof.devices = devs;
        out.push((desktop && active, prof));
    }
    out.sort_by_key(|(first, _)| !*first);
    out.into_iter().map(|(_, p)| p).collect()
}

/// A software card's pictures onto its devices (4.4.3).
fn software(doc: &Value, card: &Value, devs: &mut Vec<Dev>, new_dev: &dyn Fn(&str) -> Dev) {
    let st = if card["softwareLightingSettings"].is_object() { &card["softwareLightingSettings"] } else { card };
    let prefixes: Vec<String> = st["devices"].as_object().map(|o| o.keys().cloned().collect()).unwrap_or_default();
    let prefabs: BTreeMap<&str, &str> = doc["lighting_prefabs"]["list"].as_array().into_iter().flatten().map(|p| (s(p, "id"), s(p, "name"))).collect();
    for e in st["effects"].as_array().into_iter().flatten() {
        let uuid = s(e, "id");
        let label = prefabs.get(uuid).copied().filter(|n| !n.is_empty()).map_or_else(|| "Software lighting".to_string(), str::to_string);
        let fx = &doc[format!("lighting_effects/{uuid}").as_str()];
        for prefix in &prefixes {
            let i = match devs.iter().position(|d| d.key == *prefix) {
                Some(i) => i,
                None => {
                    devs.push(new_dev(prefix));
                    devs.len() - 1
                }
            };
            let d = &mut devs[i];
            if fx.is_null() {
                d.left_out.push(skip(&label, "the effect it points at isn’t in the file"));
            } else if !fx["fixedInfo"].is_object() {
                d.left_out.push(skip(&label, "a software effect other than a still picture (screen sampler, animation) isn’t imported"));
            } else {
                match picture(fx) {
                    Ok((spots, missed)) => {
                        if missed > 0 {
                            d.notes.push(format!("{label}: {missed} lights without a key name (indicators, unknown codes) left out"));
                        }
                        if !d.pieces.is_empty() {
                            d.notes.push(format!("{label} is drawn over the device’s own effects (which one G HUB shows isn’t confirmed)"));
                        }
                        d.pieces.push(Piece::new(label.clone(), Look::Picture { spots, zone_counts: None, names: None }, Place::Device));
                    }
                    Err(why) => d.left_out.push(skip(&label, why)),
                }
            }
        }
    }
}

/// G HUB's version text, when the file has one.
pub(super) fn version(doc: &Value) -> Option<String> {
    doc["last_run_version"].as_str().map(str::to_string)
}
