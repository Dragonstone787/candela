//! Corsair iCUE's profiles (description 3.4, 4.5, 5.4, 6.4): XML written by a
//! C++ serialisation library, in the profile folders of iCUE 3, 4 and 5
//! (`{guid}.cueprofiledata`) and in exports (`.cueprofile`).
//!
//! Typed objects are resolved over the whole file first (4.5): every kind
//! name by its id and every object's data by its id, the top bit cleared, so
//! a later reference without data finds the first use's. Device entries are
//! the elements whose `key` holds a `deviceId` or a `modelId`; their layers
//! are drawn in list order, the first at the bottom (which end is on top
//! isn't confirmed, 14.1). Exports carry device-kind templates without ids:
//! the user picks the device (5.4).

use super::model::{Dev, Hint, Look, Piece, Place, Prof, skip};
use super::xml::Node;
use candela_core::color::Rgb;
use candela_core::device::DeviceKind;
use candela_core::effects::WaveShape;
use std::collections::BTreeMap;

const TOP: u64 = 1 << 31;

/// Kind names and object data by id (4.5).
struct Objects<'a> {
    kinds: BTreeMap<u64, &'a str>,
    data: BTreeMap<u64, &'a Node>,
}

fn id_of(n: &Node) -> Option<u64> {
    n.text.trim().parse::<u64>().ok().map(|i| i & !TOP)
}

impl<'a> Objects<'a> {
    fn of(root: &'a Node) -> Self {
        let mut all = Vec::new();
        root.walk(&mut all);
        let mut kinds = BTreeMap::new();
        let mut data = BTreeMap::new();
        for n in all {
            if let (Some(id), Some(name)) = (n.child("polymorphic_id").and_then(id_of), n.child("polymorphic_name")) {
                kinds.entry(id).or_insert(name.text.as_str());
            }
            if n.name == "ptr_wrapper"
                && let (Some(id), Some(d)) = (n.child("id").and_then(id_of), n.child("data"))
            {
                data.entry(id).or_insert(d);
            }
        }
        Objects { kinds, data }
    }

    /// A typed object's kind name and data.
    fn typed(&self, n: &'a Node) -> Option<(&'a str, &'a Node)> {
        let kind = self.kinds.get(&n.child("polymorphic_id").and_then(id_of)?).copied()?;
        let w = n.child("ptr_wrapper")?;
        let data = w.child("data").or_else(|| self.data.get(&w.child("id").and_then(id_of)?).copied())?;
        Some((kind, data))
    }
}

/// The first element called `name` below `n`, breadth first.
fn find<'a>(n: &'a Node, name: &str) -> Option<&'a Node> {
    let mut queue = std::collections::VecDeque::from([n]);
    while let Some(x) = queue.pop_front() {
        for c in &x.children {
            if c.name == name {
                return Some(c);
            }
            queue.push_back(c);
        }
    }
    None
}

/// The items of a list element (`value0`, `value1`, …), in order.
fn items(n: &Node) -> Vec<&Node> {
    let mut list: Vec<(usize, &Node)> = n.children.iter().filter_map(|c| c.name.strip_prefix("value").and_then(|i| i.parse().ok()).map(|i| (i, c))).collect();
    list.sort_by_key(|(i, _)| *i);
    list.into_iter().map(|(_, c)| c).collect()
}

/// A colour in any of the three notations (4.5): `#AARRGGBB`, a 32-bit
/// number with alpha on top, `rgb(r g b)`. Returns the colour and its alpha.
pub(super) fn color(n: &Node) -> Result<(Rgb, f32), String> {
    let t = n.text.trim();
    if let Some(h) = t.strip_prefix('#') {
        let v = u32::from_str_radix(h, 16).ok().filter(|_| h.len() == 8).ok_or_else(|| format!("the colour {t:?} isn’t #AARRGGBB"))?;
        return Ok((Rgb::new((v >> 16) as u8, (v >> 8) as u8, v as u8), (v >> 24) as f32 / 255.0));
    }
    if let Some(inner) = t.strip_prefix("rgb(").and_then(|r| r.strip_suffix(')')) {
        let parts: Vec<f64> = inner.split([' ', ',']).filter(|p| !p.is_empty()).map(|p| p.parse::<f64>()).collect::<Result<_, _>>().map_err(|_| format!("the colour {t:?} isn’t rgb(r g b)"))?;
        if parts.len() != 3 || parts.iter().any(|p| !(0.0..=255.0).contains(p)) {
            return Err(format!("the colour {t:?} isn’t rgb(r g b)"));
        }
        let scale = if parts.iter().any(|p| *p > 1.0) { 1.0 } else { 255.0 };
        let c = |x: f64| (x * scale).round() as u8;
        return Ok((Rgb::new(c(parts[0]), c(parts[1]), c(parts[2])), 1.0));
    }
    if let Ok(v) = t.parse::<u32>() {
        return Ok((Rgb::new((v >> 16) as u8, (v >> 8) as u8, v as u8), (v >> 24) as f32 / 255.0));
    }
    Err(format!("the colour {t:?} isn’t in a known notation"))
}

fn number(n: Option<&Node>) -> Option<f64> {
    n.and_then(|x| x.text.trim().parse::<f64>().ok())
}

/// The speed steps 1 to 3 (4.5).
fn speed(data: &Node) -> Result<u8, String> {
    match number(find(data, "speed")) {
        Some(s) if (1.0..=3.0).contains(&s) && s.fract() == 0.0 => Ok(s as u8),
        Some(s) => Err(format!("a speed of {s}, not 1 to 3")),
        None => Ok(2),
    }
}

const SPEED_GUESS: &str = "iCUE’s three speed steps have no known time; Candela’s speed is the reader’s choice";

/// One layer's effect (6.4).
fn lighting(kind: &str, data: &Node, label: &str, place: Place) -> Result<Option<Piece>, String> {
    let first_color = |n: &Node| -> Result<(Rgb, f32), String> { find(n, "color").map(color).ok_or("no colour")? };
    Ok(Some(match kind {
        "StaticLighting" | "SolidLighting" => {
            let (c, alpha) = first_color(data)?;
            let opacity = number(find(data, "opacity")).map_or(1.0, |o| (o / 255.0).clamp(0.0, 1.0) as f32);
            Piece::new(label, Look::Solid(c), place).opacity(alpha * opacity)
        }
        "SingleColorPulseLighting" => {
            let (c, _) = first_color(data)?;
            let period = [4.0, 2.5, 1.5][usize::from(speed(data)? - 1)];
            Piece::new(label, Look::Breathing { colors: vec![c], period, min: 0.0 }, place).approx(SPEED_GUESS)
        }
        "ColorShiftLighting" => {
            let colors = find(data, "colors").ok_or("no colours")?;
            let a = color(colors.child("first").ok_or("no first colour")?)?.0;
            let b = color(colors.child("second").ok_or("no second colour")?)?.0;
            let period = [4.0, 2.5, 1.5][usize::from(speed(data)? - 1)];
            if find(data, "random").is_some_and(|r| r.text == "true") {
                return Err("random colours: Candela’s breathing has none".into());
            }
            Piece::new(label, Look::Breathing { colors: vec![a, b], period, min: 1.0 }, place)
                .approx("iCUE fades from one colour to the other; Candela’s breathing alternates them at full brightness. Speed is the reader’s choice")
        }
        "RainbowLighting" => {
            let s = [0.05, 0.1, 0.2][usize::from(speed(data)? - 1)];
            Piece::new(label, Look::Cycle { speed: s, saturation: 1.0 }, place).approx(SPEED_GUESS)
        }
        "RainbowWaveLighting" => {
            let s = [0.1, 0.2, 0.4][usize::from(speed(data)? - 1)];
            Piece::new(label, Look::Wave { speed: s, scale: 1.0, per_led: None, angle: 0.0, shape: WaveShape::Straight }, place)
                .approx("left to right: which way iCUE’s direction numbers run isn’t known; speed is the reader’s choice")
        }
        "SpiralRainbowLighting" => {
            let s = [0.1, 0.2, 0.4][usize::from(speed(data)? - 1)];
            let clockwise = find(data, "clockwise").is_none_or(|c| c.text != "false");
            let s = if clockwise { s } else { -s };
            Piece::new(label, Look::Wave { speed: s, scale: 1.0, per_led: None, angle: 0.0, shape: WaveShape::Spiral }, place).approx(SPEED_GUESS)
        }
        _ => return Ok(None),
    }))
}

/// Candela's kind for iCUE's device kind words (4.5).
fn kind(word: &str) -> Option<DeviceKind> {
    Some(match word {
        "Keyboard" => DeviceKind::Keyboard,
        "Mouse" => DeviceKind::Mouse,
        "Headset" => DeviceKind::Headset,
        "MouseMat" => DeviceKind::Mousepad,
        "DRAM" => DeviceKind::Memory,
        "LiquidColler" | "LiquidCooler" => DeviceKind::Cooler,
        "PSU" => DeviceKind::PowerSupply,
        "LightingNode" => DeviceKind::LedStrip,
        "GPU" => DeviceKind::Gpu,
        "MotherBoard" => DeviceKind::Motherboard,
        _ => return None,
    })
}

/// The layers of one device entry's value.
fn layers(value: &Node, objs: &Objects, dev: &mut Dev) {
    let mut lists = Vec::new();
    let mut all = Vec::new();
    value.walk(&mut all);
    for n in all {
        if n.name == "layers" {
            lists.push(n);
        }
    }
    let mut count = 0;
    for list in lists {
        for item in items(list) {
            let Some((_, data)) = objs.typed(item) else {
                dev.left_out.push(skip("A layer", "its kind or data isn’t in the file"));
                continue;
            };
            count += 1;
            let base = data.child("base").unwrap_or(data);
            let name = base.text_at(&["name"]).filter(|n| !n.is_empty()).map_or_else(|| format!("Layer {count}"), str::to_string);
            if base.text_at(&["enabled"]) == Some("false") {
                dev.left_out.push(skip(name, "switched off in iCUE"));
                continue;
            }
            let place = match base.text_at(&["option"]) {
                Some("ConcreteLeds") => {
                    let keys: Vec<String> = base.child("keys").map(|k| items(k).into_iter().map(|i| i.text.clone()).filter(|t| !t.is_empty()).collect()).unwrap_or_default();
                    if keys.is_empty() {
                        dev.left_out.push(skip(name, "it lights no LEDs"));
                        continue;
                    }
                    Place::Names(keys)
                }
                _ => Place::Device,
            };
            let Some((kind, fx)) = data.child("lighting").and_then(|l| objs.typed(l)) else {
                dev.left_out.push(skip(name, "its effect isn’t in the file"));
                continue;
            };
            let label = format!("{name} ({})", kind.trim_end_matches("Lighting"));
            match lighting(kind, fx, &label, place) {
                Ok(Some(p)) => dev.pieces.push(p),
                Ok(None) => dev.left_out.push(skip(label, "an effect Candela has no counterpart for (reactive, timed or animated)")),
                Err(why) => dev.left_out.push(skip(label, why)),
            }
        }
    }
    if dev.pieces.len() > 1 {
        dev.notes.push("iCUE’s layers are stacked with the first at the bottom (which end iCUE draws on top isn’t confirmed).".into());
    }
}

/// The profile element of a file (4.5).
fn profile_node(root: &Node) -> Option<&Node> {
    root.child("profile").or_else(|| root.at(&["value0", "profile"]))
}

/// Whether `root` is an iCUE profile file.
pub(super) fn check(root: &Node) -> Result<(), String> {
    if root.name != "cereal" || profile_node(root).is_none() {
        return Err("not an iCUE profile: no cereal root with a profile".into());
    }
    Ok(())
}

/// The model texts of an export's metadata, by device kind word
/// (`Keyboard` → "K70 RGB MK.2").
fn models(root: &Node) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    if let Some(meta) = find(root, "RGBShareMeta") {
        let mut all = Vec::new();
        meta.walk(&mut all);
        for n in all {
            if let Some(kind) = n.name.strip_suffix("Model")
                && !n.text.is_empty()
            {
                out.insert(kind.to_string(), n.text.clone());
            }
        }
    }
    out
}

/// The profile in `root`: its devices and their layers. `folder`: the iCUE
/// folder it came from (`CUE5` …), `None` for an export.
pub(super) fn read(root: &Node, key: String, fallback: &str) -> Result<Prof, String> {
    check(root)?;
    let p = profile_node(root).expect("checked");
    let objs = Objects::of(root);
    let name = p.text_at(&["name"]).filter(|n| !n.is_empty()).unwrap_or(fallback).to_string();
    let mut prof = Prof { key, name, ..Prof::default() };
    if let Some(v) = find(root, "CueVersion") {
        prof.labels.push(format!("iCUE {}", v.text));
    }
    if p.text_at(&["linkedProgramPath"]).is_some_and(|t| !t.is_empty()) {
        prof.notes.push("iCUE switches to this profile while its linked program runs; the import makes a plain Candela profile.".into());
    }
    let models = models(root);
    let mut entries = Vec::new();
    let mut all = Vec::new();
    p.walk(&mut all);
    for n in all {
        if let (Some(k), Some(v)) = (n.child("key"), n.child("value"))
            && (find(k, "deviceId").is_some() || find(k, "modelId").is_some())
        {
            entries.push((n, k, v));
        }
    }
    // The device kind of each entry: the property whose key is a kind word.
    let mut kinds: Vec<(&Node, &str)> = Vec::new();
    for prop in p.child("properties").map(items).unwrap_or_default() {
        if let Some(k) = prop.child("key")
            && k.children.is_empty()
            && !k.text.is_empty()
        {
            kinds.push((prop, k.text.as_str()));
        }
    }
    let kind_of = |entry: &Node| {
        kinds.iter().find(|(prop, _)| {
            let mut sub = Vec::new();
            prop.walk(&mut sub);
            sub.iter().any(|x| std::ptr::eq(*x, entry))
        })
    };
    for (i, (entry, k, v)) in entries.into_iter().enumerate() {
        let device_id = find(k, "deviceId").map(|d| d.text.clone()).unwrap_or_default();
        let vid = number(find(k, "usbVid")).unwrap_or(0.0) as u32;
        let pid = number(find(k, "usbPid")).unwrap_or(0.0) as u32;
        let word = kind_of(entry).map(|(_, w)| *w).unwrap_or_default();
        let caps = find(k, "hidCaps").map(|c| c.text.clone()).unwrap_or_default();
        let template = device_id.is_empty() && vid == 0;
        let usb = (vid > 0 && vid <= 0xffff && pid <= 0xffff).then_some((vid as u16, pid as u16));
        let mut name = if template { format!("{} template", if word.is_empty() { "Device" } else { word }) } else { format!("Corsair device {}", if device_id.is_empty() { format!("{vid:04x}:{pid:04x}") } else { device_id.clone() }) };
        if !caps.is_empty() {
            name.push_str(&format!(" ({caps})"));
        }
        let mut dev = Dev {
            key: format!("device:{i}"),
            hint: Hint {
                name,
                vendor: Some("Corsair".into()),
                kind: kind(word),
                usb,
                model: models.get(word).cloned(),
                template,
                ..Hint::default()
            },
            ..Dev::default()
        };
        if template {
            dev.notes.push("An export names a kind of device, not a device: choose the device.".into());
        }
        layers(v, &objs, &mut dev);
        prof.devices.push(dev);
    }
    if prof.devices.is_empty() {
        prof.notes.push("No device with lighting layers in it.".into());
    }
    Ok(prof)
}

/// Profile names by id from `tree.cueprofileorder` (4.5): every element with
/// a `name` and an `id`.
pub(super) fn order_names(root: &Node) -> BTreeMap<String, String> {
    let mut all = Vec::new();
    root.walk(&mut all);
    all.into_iter()
        .filter_map(|n| Some((n.text_at(&["id"])?.trim().to_lowercase(), n.text_at(&["name"])?.to_string())))
        .filter(|(id, name)| !id.is_empty() && !name.is_empty())
        .collect()
}

/// The id of the profile iCUE starts with (`config.cuecfg`, 3.4).
pub(super) fn default_profile(root: &Node) -> Option<String> {
    let mut all = Vec::new();
    root.walk(&mut all);
    all.into_iter().find(|n| n.name == "value" && n.attr("name") == Some("defaultProfile")).map(|n| n.text.trim().to_lowercase())
}
