//! ASUS Armoury Crate / Aura Sync's last state (description 3.5, 4.6, 5.5,
//! 6.5): `LastProfile.xml` (each device kind's mode while the PC runs) and,
//! for mode 100, the script effect in `LastScript.xml`.
//!
//! Values may be attributes or child elements; numbers may be written with a
//! decimal comma (3.5). The sleep scene (`Non-S0`) isn't imported (6.5). A
//! device kind with its own state uses it, else the synced `Group` state
//! (which of them Aura shows isn't confirmed, 14).

use super::model::{Dev, Hint, Look, Piece, Place, Prof, skip};
use super::xml::Node;
use candela_core::color::Rgb;
use candela_core::device::DeviceKind;
use candela_core::effects::WaveShape;

/// The mode number that says "the effect is in the script" (4.6).
const SCRIPT_MODE: &str = "100";

/// A value given as an attribute or as a child element.
fn val<'a>(n: &'a Node, k: &str) -> Option<&'a str> {
    n.attr(k).or_else(|| n.child(k).map(|c| c.text.as_str()))
}

/// A number, a decimal comma read as a point (3.5).
pub(super) fn number(n: &Node, k: &str) -> Option<f64> {
    val(n, k).and_then(|v| v.trim().replace(',', ".").parse::<f64>().ok()).filter(|x| x.is_finite())
}

/// Hue, saturation and lightness (each 0..=1) as sRGB bytes.
pub(super) fn hsl(h: f64, s: f64, l: f64) -> Rgb {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let h6 = h.rem_euclid(1.0) * 6.0;
    let x = c * (1.0 - (h6 % 2.0 - 1.0).abs());
    let (r, g, b) = match h6 as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = l - c / 2.0;
    let byte = |v: f64| ((v + m).clamp(0.0, 1.0) * 255.0).round() as u8;
    Rgb::new(byte(r), byte(g), byte(b))
}

/// A colour from hue, saturation and lightness (0..=1), else `color`
/// (OpenRGB's packing, 4.6).
fn led_color(n: &Node) -> Result<Rgb, String> {
    let (h, s, l) = (number(n, "hue").unwrap_or(0.0), number(n, "saturation").unwrap_or(0.0), number(n, "lightness").unwrap_or(0.0));
    if [h, s, l].iter().any(|x| !(0.0..=1.0).contains(x)) {
        return Err("hue, saturation or lightness outside 0 to 1".into());
    }
    if h == 0.0 && s == 0.0 && l == 0.0 {
        let c = number(n, "color").ok_or("no colour")?;
        let c = c as u32;
        return Ok(Rgb::new(c as u8, (c >> 8) as u8, (c >> 16) as u8));
    }
    Ok(hsl(h, s, l))
}

/// Candela's kind and words for Aura's device kind keys (5.5).
fn kind(word: &str) -> (Option<DeviceKind>, bool) {
    let w = word.to_lowercase();
    if w.starts_with("mainboard") {
        (Some(DeviceKind::Motherboard), false)
    } else if w == "vga" || w.contains("vga") {
        (Some(DeviceKind::Gpu), false)
    } else if w.contains("dram") || w == "dimm" {
        (Some(DeviceKind::Memory), false)
    } else if w.contains("addressable") {
        (Some(DeviceKind::Motherboard), true)
    } else {
        (None, false)
    }
}

fn hint(word: &str, model: Option<&str>) -> Hint {
    let (k, _) = kind(word);
    Hint {
        name: model.filter(|m| !m.is_empty() && *m != "Unkown").map_or_else(|| word.to_string(), |m| format!("{m} ({word})")),
        // Memory carries the sticks' maker, not ASUS's.
        vendor: (k != Some(DeviceKind::Memory)).then(|| "ASUS".into()),
        kind: k,
        model: model.map(str::to_string).filter(|m| !m.is_empty() && m != "Unkown"),
        template: true,
        ..Hint::default()
    }
}

/// The place of a device kind on its Candela device: an ARGB header is a
/// zone of the motherboard (header 1 = id 0, 5.5).
fn place(word: &str, argb: Option<u32>) -> Place {
    match (kind(word).1, argb) {
        (true, Some(i)) => Place::Zones(vec![i as usize]),
        _ => Place::Device,
    }
}

/// The mode of scene S0 of a `device` element: its number and element.
fn running_mode(device: &Node) -> Option<(&str, &Node)> {
    let scene = device.all("scene").find(|s| s.attr("key") == Some("S0"))?;
    let mode = scene.child("mode")?;
    Some((mode.attr("key").unwrap_or_default(), mode))
}

/// A hardware mode (not 100) of `LastProfile.xml` (6.5).
fn hardware(mode_no: &str, mode: &Node, label: &str, place: Place, dev: &mut Dev) {
    let leds: Vec<&Node> = mode.all("led").collect();
    let plain = val(mode, "color_type").is_none_or(|t| t == "Plain");
    let static_mode = mode_no == "1";
    if !static_mode && !(plain && leds.iter().all(|l| led_color(l).is_ok_and(|c| c == Rgb::BLACK))) {
        dev.left_out.push(skip(format!("{label}: built-in mode {mode_no}"), "a built-in mode other than static (its numbers come from an older tool, not confirmed)"));
        return;
    }
    let colors: Result<Vec<Rgb>, String> = leds.iter().map(|l| led_color(l)).collect();
    match colors {
        Ok(list) if list.is_empty() => dev.left_out.push(skip(label, "no LED colours")),
        Ok(list) => {
            let first = list[0];
            if list.iter().all(|c| *c == first) {
                dev.pieces.push(Piece::new(label, Look::Solid(first), place).approx("Aura’s mode numbers come from an older tool (not confirmed)"));
            } else {
                // Each LED its colour, by index.
                let spots = list.into_iter().enumerate().map(|(i, c)| (super::model::Spot::Index(i as u32), c)).collect();
                dev.pieces.push(Piece::new(label, Look::Picture { spots, zone_counts: None, names: None }, place));
            }
        }
        Err(why) => dev.left_out.push(skip(label, why)),
    }
}

/// A script effect (6.5) by its name without the trailing number.
fn script_piece(effect: &Node, name: &str, label: &str, place: Place) -> Result<Option<Piece>, String> {
    let base: String = name.trim_end_matches(|c: char| c.is_ascii_digit()).to_string();
    let init = effect.child("initColor").or_else(|| find_named(effect, "initColor"));
    let color = || -> Result<Rgb, String> {
        let c = init.ok_or("no starting colour")?;
        let (h, s, l) = (number(c, "hue").unwrap_or(0.0), number(c, "saturation").unwrap_or(0.0), number(c, "lightness").unwrap_or(0.0));
        if [h, s, l].iter().any(|x| !(0.0..=1.0).contains(x)) {
            return Err("hue, saturation or lightness outside 0 to 1".into());
        }
        Ok(hsl(h, s, l))
    };
    let freq = || -> Option<f64> {
        let mut all = Vec::new();
        effect.walk(&mut all);
        all.into_iter().filter(|n| n.name == "wave").find_map(|w| number(w, "freq"))
    };
    Ok(Some(match base.as_str() {
        "StaticSingleEff" => Piece::new(label, Look::Solid(color()?), place),
        "BreathSingleEff" => {
            let f = freq().unwrap_or(0.8);
            if f <= 0.0 {
                return Err(format!("a frequency of {f}"));
            }
            Piece::new(label, Look::Breathing { colors: vec![color()?], period: (1.0 / f) as f32, min: 0.0 }, place)
        }
        "ColorCycleSingleEff" => {
            let f = freq().unwrap_or(-0.02);
            let speed = (0.1 * (f / -0.02).abs()) as f32;
            if speed <= 0.0 {
                return Err("a frequency of 0".into());
            }
            Piece::new(label, Look::Cycle { speed, saturation: 1.0 }, place).approx("Aura’s frequency has no known time unit: 0.1 turns per second at its default, in proportion")
        }
        "RainbowSingleEff" => {
            let f = freq().unwrap_or(0.2);
            let speed = (0.2 * (f / 0.2)) as f32;
            if speed == 0.0 {
                return Err("a frequency of 0".into());
            }
            Piece::new(label, Look::Wave { speed, scale: 1.0, per_led: None, angle: 0.0, shape: WaveShape::Straight }, place)
                .approx("Aura’s frequency has no known time unit: 0.2 per second at its default, in proportion")
        }
        _ => return Ok(None),
    }))
}

fn find_named<'a>(n: &'a Node, name: &str) -> Option<&'a Node> {
    let mut all = Vec::new();
    n.walk(&mut all);
    all.into_iter().find(|x| x.name == name)
}

/// Whether `root` is one of Aura's files: `"ASUS_AURA"` or `"AURA_3.0"`.
pub(super) fn header(root: &Node) -> Option<&str> {
    let h = root.text_at(&["header"]).map(str::trim)?;
    matches!(h, "ASUS_AURA" | "AURA_3.0").then_some(h)
}

/// The last state: `profile` (LastProfile.xml) and, when read, `script`
/// (LastScript.xml).
pub(super) fn read(profile: Option<&Node>, script: Option<&Node>, script_problem: Option<String>) -> Result<Prof, String> {
    let mut prof = Prof { key: "last".into(), name: "Armoury Crate · last state".into(), ..Prof::default() };
    prof.labels.push("Applied by Aura at every start".into());
    let mut use_script = profile.is_none();
    if let Some(root) = profile {
        if header(root) != Some("ASUS_AURA") {
            return Err("not Aura’s LastProfile.xml: no ASUS_AURA header".into());
        }
        let mut devices: Vec<&Node> = Vec::new();
        let mut all = Vec::new();
        root.walk(&mut all);
        devices.extend(all.into_iter().filter(|n| n.name == "device"));
        let group = devices.iter().find(|d| d.attr("key") == Some("Group")).copied();
        let mut kinds: Vec<String> = Vec::new();
        let mut walk = Vec::new();
        root.walk(&mut walk);
        for n in walk.iter().filter(|n| n.name == "connecteddevice") {
            if let Some(k) = n.attr("key") {
                kinds.push(k.to_string());
            }
        }
        for d in &devices {
            if let Some(k) = d.attr("key").filter(|k| *k != "Group")
                && !kinds.iter().any(|x| x == k)
            {
                kinds.push(k.to_string());
            }
        }
        for (i, k) in kinds.iter().enumerate() {
            let own = devices.iter().find(|d| d.attr("key") == Some(k.as_str())).copied();
            let Some(state) = own.or(group) else { continue };
            let Some((mode_no, mode)) = running_mode(state) else { continue };
            if mode_no == SCRIPT_MODE {
                use_script = true;
                continue;
            }
            let mut dev = Dev { key: format!("device:{i}"), hint: hint(k, None), ..Dev::default() };
            if own.is_none() {
                dev.notes.push("From Aura’s synced state.".into());
            }
            hardware(mode_no, mode, &format!("{k} mode {mode_no}"), place(k, None), &mut dev);
            prof.devices.push(dev);
        }
        if root.walk_any("scene", |s| s.attr("key") == Some("Non-S0")) {
            // Description 6.5.
            prof.left_out.push(skip("What Aura shows while the PC sleeps or is off", "Candela doesn’t import this"));
        }
    }
    if use_script {
        match (script, script_problem) {
            (Some(s), _) => script_devices(s, &mut prof)?,
            (None, Some(why)) => prof.left_out.push(skip("The script effect (LastScript.xml)", why)),
            (None, None) => prof.left_out.push(skip("The script effect", "LastScript.xml isn’t there")),
        }
    }
    Ok(prof)
}

impl Node {
    fn walk_any(&self, name: &str, test: impl Fn(&Node) -> bool) -> bool {
        let mut all = Vec::new();
        self.walk(&mut all);
        all.into_iter().any(|n| n.name == name && test(n))
    }
}

/// The devices of `LastScript.xml` (4.6): each viewport group names a device
/// and the effect it shows.
fn script_devices(root: &Node, prof: &mut Prof) -> Result<(), String> {
    if header(root) != Some("AURA_3.0") {
        return Err("not Aura’s LastScript.xml: no AURA_3.0 header".into());
    }
    let mut all = Vec::new();
    root.walk(&mut all);
    let effects: Vec<&Node> = all.iter().copied().filter(|n| n.name == "effect" && n.child("waveList").is_some()).collect();
    let groups: Vec<&Node> = all.iter().copied().filter(|n| n.name == "group").collect();
    for (i, g) in groups.iter().enumerate() {
        let key = g.attr("key").unwrap_or_default();
        let word = val(g, "type").unwrap_or("device").to_string();
        let model = val(g, "model");
        let argb = val(g, "argbid").and_then(|a| a.trim().parse::<u32>().ok());
        let mut dev = Dev { key: format!("script:{i}"), hint: hint(&word, model), ..Dev::default() };
        let label = format!("{} ({key})", key.trim_end_matches(|c: char| c.is_ascii_digit()));
        match effects.iter().find(|e| e.attr("key") == Some(key)) {
            Some(e) => match script_piece(e, key, &label, place(&word, argb)) {
                Ok(Some(p)) => dev.pieces.push(p),
                Ok(None) if key.starts_with("Smart") => dev.left_out.push(skip(label, "Candela’s gauge effect bound to the CPU temperature does this: set it up on the Lighting page")),
                Ok(None) => dev.left_out.push(skip(label, "an effect Candela has no counterpart for")),
                Err(why) => dev.left_out.push(skip(label, why)),
            },
            None => dev.left_out.push(skip(label, "the effect it names isn’t in the script")),
        }
        prof.devices.push(dev);
    }
    Ok(())
}
