//! OpenRGB's profiles and its Effects Plugin's sets (description 3.1, 3.2,
//! 4.1 to 4.3, 5.1, 5.2, 6.1, 6.2).
//!
//! - `.orp` (up to 1.0rc3): binary, little-endian, file versions 1 to 5; each
//!   device block must be used up exactly by the fields of its version and
//!   nothing is ever read past it (13, L1).
//! - `profiles/*.json` (1.0 and later): the same devices as JSON, with the
//!   Effects Plugin's set under `plugins`.
//! - The Effects Plugin's own files (before 1.0): JSON, `version` 2 only.
//!
//! Per device: the active mode by its name (Direct, Custom, Static with
//! per-LED colours; Static, Breathing, Spectrum Cycle, Rainbow Wave, Off),
//! speeds as their place in the mode's range (6.1, the reader's formulas,
//! marked approximate), brightness scaling the colours. A remote or virtual
//! device has no Candela counterpart (4.2).

use super::model::{Dev, Hint, Look, Piece, Place, Prof, Spot, skip};
use candela_core::color::Rgb;
use candela_core::device::DeviceKind;
use candela_core::effects::WaveShape;
use serde_json::Value;

/// The Effects Plugin's entry in a 1.0 profile's `plugins` (4.3).
const PLUGIN: &str = "OpenRGB Effects Plugin";

/// One device of a profile.
#[derive(Clone, Debug, Default)]
pub(super) struct ORDevice {
    pub name: String,
    pub vendor: String,
    pub description: String,
    pub version: String,
    pub serial: String,
    pub location: String,
    pub kind: i64,
    pub flags: u64,
    pub active_mode: i64,
    pub modes: Vec<ORMode>,
    pub zones: Vec<ORZone>,
    pub led_names: Vec<String>,
    pub colors: Vec<u32>,
}

#[derive(Clone, Debug, Default)]
pub(super) struct ORMode {
    pub name: String,
    pub flags: u64,
    pub speed_min: i64,
    pub speed_max: i64,
    pub brightness_min: i64,
    pub brightness_max: i64,
    pub speed: i64,
    pub brightness: i64,
    pub direction: i64,
    pub color_mode: i64,
    pub colors: Vec<u32>,
}

#[derive(Clone, Debug, Default)]
pub(super) struct ORZone {
    pub leds: u32,
    pub width: Option<u32>,
    /// Name, first LED, LED count.
    pub segments: Vec<(String, u32, u32)>,
    /// A zone's own modes (JSON version 6).
    pub modes: Vec<ORMode>,
    pub active_mode: Option<i64>,
}

/// OpenRGB's colour: red in the lowest byte (4.2).
pub(super) fn color(v: u32) -> Rgb {
    Rgb::new(v as u8, (v >> 8) as u8, (v >> 16) as u8)
}

// ---- 4.1: the binary profile ----

struct Bytes<'a> {
    b: &'a [u8],
    at: usize,
    /// Where the current block ends: nothing is read past it.
    end: usize,
}

impl Bytes<'_> {
    fn take(&mut self, n: usize) -> Result<&[u8], String> {
        if self.at + n > self.end {
            return Err(format!("a length runs past the end of its block at byte {}", self.at));
        }
        let s = &self.b[self.at..self.at + n];
        self.at += n;
        Ok(s)
    }
    fn u16(&mut self) -> Result<u16, String> {
        let s = self.take(2)?;
        Ok(u16::from_le_bytes([s[0], s[1]]))
    }
    fn u32(&mut self) -> Result<u32, String> {
        let s = self.take(4)?;
        Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
    }
    fn i32(&mut self) -> Result<i64, String> {
        Ok(i64::from(self.u32()? as i32))
    }
    fn string(&mut self) -> Result<String, String> {
        let n = usize::from(self.u16()?);
        let at = self.at;
        let s = self.take(n)?;
        match s.split_last() {
            Some((0, text)) => Ok(String::from_utf8_lossy(text).into_owned()),
            _ => Err(format!("a string at byte {at} has no closing zero")),
        }
    }
}

/// The devices of an `.orp` file and its version.
pub(super) fn read_orp(b: &[u8]) -> Result<(u32, Vec<ORDevice>), String> {
    if b.len() < 20 || &b[..16] != b"OPENRGB_PROFILE\0" {
        return Err("not an OpenRGB profile (its first bytes aren’t OPENRGB_PROFILE)".into());
    }
    let version = u32::from_le_bytes([b[16], b[17], b[18], b[19]]);
    if !(1..=5).contains(&version) {
        return Err(format!("OpenRGB profile version {version}: only versions 1 to 5 are binary"));
    }
    // Version 1 files have version 0's layout (4.1).
    let v = if version == 1 { 0 } else { version };
    let mut at = 20;
    let mut out = Vec::new();
    while at < b.len() {
        if b.len() - at < 4 {
            return Err("the file ends inside a device block".into());
        }
        let size = u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]) as usize;
        if size < 4 || at + size > b.len() {
            return Err(format!("a device block at byte {at} says it is {size} bytes, past the end of the file"));
        }
        let mut r = Bytes { b, at: at + 4, end: at + size };
        let d = device(&mut r, v)?;
        if r.at != r.end {
            return Err(format!("a device block at byte {at} has {} bytes its version doesn’t explain", r.end - r.at));
        }
        out.push(d);
        at += size;
    }
    if out.is_empty() {
        // OpenRGB saves every device it has: a file of none is cut short.
        return Err("no device in it (the file may be cut short)".into());
    }
    Ok((version, out))
}

fn device(r: &mut Bytes, v: u32) -> Result<ORDevice, String> {
    let mut d = ORDevice { kind: r.i32()?, name: r.string()?, ..ORDevice::default() };
    if v >= 1 {
        d.vendor = r.string()?;
    }
    d.description = r.string()?;
    d.version = r.string()?;
    d.serial = r.string()?;
    d.location = r.string()?;
    let modes = r.u16()?;
    d.active_mode = r.i32()?;
    for _ in 0..modes {
        d.modes.push(mode(r, v)?);
    }
    let zones = r.u16()?;
    for _ in 0..zones {
        d.zones.push(zone(r, v)?);
    }
    let leds = r.u16()?;
    for _ in 0..leds {
        d.led_names.push(r.string()?);
        r.u32()?;
    }
    let colors = r.u16()?;
    for _ in 0..colors {
        d.colors.push(r.u32()?);
    }
    if v >= 5 {
        let alt = r.u16()?;
        for _ in 0..alt {
            r.string()?;
        }
        d.flags = u64::from(r.u32()?);
    }
    Ok(d)
}

fn mode(r: &mut Bytes, v: u32) -> Result<ORMode, String> {
    let mut m = ORMode { name: r.string()?, ..ORMode::default() };
    r.i32()?;
    m.flags = u64::from(r.u32()?);
    m.speed_min = r.i32()?;
    m.speed_max = r.i32()?;
    if v >= 3 {
        m.brightness_min = r.i32()?;
        m.brightness_max = r.i32()?;
    }
    r.u32()?;
    r.u32()?;
    m.speed = r.i32()?;
    if v >= 3 {
        m.brightness = r.i32()?;
    }
    m.direction = r.i32()?;
    m.color_mode = r.i32()?;
    let n = r.u16()?;
    for _ in 0..n {
        m.colors.push(r.u32()?);
    }
    Ok(m)
}

fn zone(r: &mut Bytes, v: u32) -> Result<ORZone, String> {
    r.string()?;
    let mut z = ORZone::default();
    r.i32()?;
    r.u32()?;
    r.u32()?;
    z.leds = r.u32()?;
    let len = usize::from(r.u16()?);
    if len > 0 {
        let m = r.take(len)?;
        if len < 8 {
            return Err("a zone’s matrix is cut short".into());
        }
        let h = u32::from_le_bytes([m[0], m[1], m[2], m[3]]) as usize;
        let w = u32::from_le_bytes([m[4], m[5], m[6], m[7]]) as usize;
        if h.checked_mul(w).and_then(|c| c.checked_mul(4)).and_then(|c| c.checked_add(8)) != Some(len) {
            return Err("a zone’s matrix size doesn’t match its length".into());
        }
        z.width = Some(w as u32);
    }
    if v >= 4 {
        let n = r.u16()?;
        for _ in 0..n {
            let name = r.string()?;
            r.i32()?;
            let first = r.u32()?;
            let count = r.u32()?;
            z.segments.push((name, first, count));
        }
    }
    if v >= 5 {
        r.u32()?;
    }
    Ok(z)
}

// ---- 4.2: the JSON profile ----

fn s(v: &Value, k: &str) -> String {
    v[k].as_str().unwrap_or_default().to_string()
}

fn int(v: &Value, k: &str) -> i64 {
    v[k].as_i64().unwrap_or(0)
}

fn colors(v: &Value) -> Vec<u32> {
    v.as_array().into_iter().flatten().filter_map(Value::as_u64).map(|c| c as u32).collect()
}

fn json_mode(m: &Value) -> ORMode {
    ORMode {
        name: s(m, "name"),
        flags: m["flags"].as_u64().unwrap_or(0),
        speed_min: int(m, "speed_min"),
        speed_max: int(m, "speed_max"),
        brightness_min: int(m, "brightness_min"),
        brightness_max: int(m, "brightness_max"),
        speed: int(m, "speed"),
        brightness: int(m, "brightness"),
        direction: int(m, "direction"),
        color_mode: int(m, "color_mode"),
        colors: colors(&m["colors"]),
    }
}

fn json_device(c: &Value) -> ORDevice {
    let zones = c["zones"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|z| ORZone {
            leds: z["leds_count"].as_u64().unwrap_or(0) as u32,
            width: z["matrix_map"]["width"].as_u64().filter(|w| *w > 0).map(|w| w as u32),
            segments: z["segments"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|g| (s(g, "name"), g["start_idx"].as_u64().unwrap_or(0) as u32, g["leds_count"].as_u64().unwrap_or(0) as u32))
                .collect(),
            modes: z["modes"].as_array().into_iter().flatten().map(json_mode).collect(),
            active_mode: z["active_mode"].as_i64(),
        })
        .collect();
    ORDevice {
        name: s(c, "name"),
        vendor: s(c, "vendor"),
        description: s(c, "description"),
        version: s(c, "version"),
        serial: s(c, "serial"),
        location: s(c, "location"),
        kind: c["type"].as_i64().unwrap_or(21),
        flags: c["flags"].as_u64().unwrap_or(0),
        active_mode: c["active_mode"].as_i64().unwrap_or(-1),
        modes: c["modes"].as_array().into_iter().flatten().map(json_mode).collect(),
        zones,
        led_names: c["leds"].as_array().into_iter().flatten().map(|l| s(l, "name")).collect(),
        colors: colors(&c["colors"]),
    }
}

/// A 1.0 profile: its version, name, base colour, devices and Effects
/// Plugin set.
pub(super) struct JsonProfile {
    pub version: i64,
    pub name: String,
    pub base: Option<u32>,
    pub devices: Vec<ORDevice>,
    pub effects: Option<Value>,
}

pub(super) fn read_json(v: &Value) -> Result<JsonProfile, String> {
    let list = v["controllers"].as_array().ok_or("not an OpenRGB profile: it has no list of controllers")?;
    Ok(JsonProfile {
        version: v["profile_version"].as_i64().unwrap_or(0),
        name: s(v, "profile_name"),
        base: v["base_color"].as_u64().map(|c| c as u32),
        devices: list.iter().map(json_device).collect(),
        effects: v["plugins"].get(PLUGIN).cloned(),
    })
}

/// The newest JSON profile version seen (4.2).
pub(super) const NEWEST_JSON: i64 = 6;

// ---- matching hints (5.1) ----

/// Candela's device kind for OpenRGB's type number (4.2).
fn kind(t: i64) -> Option<DeviceKind> {
    Some(match t {
        0 => DeviceKind::Motherboard,
        1 => DeviceKind::Memory,
        2 => DeviceKind::Gpu,
        3 => DeviceKind::Cooler,
        4 => DeviceKind::LedStrip,
        5 | 18 => DeviceKind::Keyboard,
        6 => DeviceKind::Mouse,
        7 => DeviceKind::Mousepad,
        8 => DeviceKind::Headset,
        10 => DeviceKind::Controller,
        20 => DeviceKind::Display,
        _ => return None,
    })
}

/// USB ids from a Windows HID path (`VID_vvvv&PID_pppp`).
pub(super) fn usb_in(path: &str) -> Option<(u16, u16)> {
    let up = path.to_ascii_uppercase();
    let hex4 = |key: &str| -> Option<u16> {
        let at = up.find(key)? + key.len();
        u16::from_str_radix(up.get(at..at + 4)?, 16).ok()
    };
    Some((hex4("VID_")?, hex4("PID_")?))
}

fn hint(name: &str, vendor: &str, serial: &str, location: &str, t: Option<i64>) -> Hint {
    let mut h = Hint {
        name: name.to_string(),
        vendor: Some(vendor.to_string()).filter(|v| !v.is_empty()),
        serial: Some(serial.trim().to_string()).filter(|v| !v.is_empty()),
        kind: t.and_then(kind),
        ..Hint::default()
    };
    if let Some(path) = location.strip_prefix("HID: ") {
        h.usb = usb_in(path);
    } else if let Some(bus) = location.strip_prefix("I2C: ") {
        h.i2c = bus.rsplit(',').next().map(|a| a.trim().to_ascii_lowercase()).filter(|a| a.starts_with("0x"));
    }
    h
}

// ---- 6.1: a device's state ----

/// The place of a value within a range, 0 (slowest, dimmest) to 1; a range
/// whose minimum is above its maximum reads the other way (6.1).
fn fraction(v: i64, min: i64, max: i64) -> Option<f32> {
    if min == max {
        return None;
    }
    let f = (v - min) as f32 / (max - min) as f32;
    Some(f.clamp(0.0, 1.0))
}

/// Candela's angle for OpenRGB's direction (6.1).
fn angle(direction: i64) -> f32 {
    match direction {
        0 => 180.0,
        2 => 270.0,
        3 | 5 => 90.0,
        6 => 225.0,
        7 => 315.0,
        8 => 135.0,
        9 => 45.0,
        _ => 0.0,
    }
}

const HAS_SPEED: u64 = 1 << 0;
const HAS_BRIGHTNESS: u64 = 1 << 4;

/// The pieces of mode `m` on `place`; per-LED colours from `d`.
fn mode_pieces(d: &ORDevice, m: &ORMode, place: Place, out: &mut Dev) {
    let name = m.name.trim();
    let lower = name.to_lowercase();
    let speed = if m.flags & HAS_SPEED != 0 { fraction(m.speed, m.speed_min, m.speed_max) } else { None };
    let bright = if m.flags & HAS_BRIGHTNESS != 0 { fraction(m.brightness, m.brightness_min, m.brightness_max).unwrap_or(1.0) } else { 1.0 };
    let f = speed.unwrap_or(0.5);
    let approx = format!(
        "OpenRGB’s speed {} of {} to {} has no time unit; Candela’s speed is worked out from its place in that range",
        m.speed, m.speed_min, m.speed_max
    );
    let from = format!("Mode {name}");
    let has_wave = d.modes.iter().any(|x| matches!(x.name.to_lowercase().as_str(), "rainbow wave" | "wave"));
    let own: Vec<Rgb> = m.colors.iter().map(|c| color(*c).scaled(bright)).collect();
    let piece = match lower.as_str() {
        "direct" | "custom" | "static" if m.color_mode == 1 => {
            let leds: Vec<Rgb> = d.colors.iter().map(|c| color(*c).scaled(bright)).collect();
            if leds.is_empty() {
                out.left_out.push(skip(from, "per-LED colours, but the file holds none"));
                return;
            }
            if place == Place::Device && leds.iter().all(|c| *c == leds[0]) {
                Piece::new(from, Look::Solid(leds[0]), place)
            } else if place != Place::Device {
                out.left_out.push(skip(from, "per-LED colours of one zone’s own mode aren’t imported"));
                return;
            } else {
                let spots = leds.into_iter().enumerate().map(|(i, c)| (Spot::Index(i as u32), c)).collect();
                let zone_counts = Some(d.zones.iter().map(|z| z.leds as usize).collect());
                let names = Some(d.led_names.clone()).filter(|n| !n.is_empty());
                Piece::new(from, Look::Picture { spots, zone_counts, names }, place)
            }
        }
        "static" if m.color_mode == 2 && !own.is_empty() => Piece::new(from, Look::Solid(own[0]), place),
        "breathing" => {
            if m.color_mode != 2 || own.is_empty() {
                let why = if m.color_mode == 3 { "random colours: Candela’s breathing has none" } else { "breathing without colours of its own" };
                out.left_out.push(skip(from, why));
                return;
            }
            Piece::new(from, Look::Breathing { colors: own, period: 8.0 - 6.5 * f, min: 0.0 }, place).approx(approx)
        }
        "spectrum cycle" | "cycle" | "spectrum" => Piece::new(from, Look::Cycle { speed: 0.03 + 0.27 * f, saturation: 1.0 }, place).approx(approx).opacity(bright),
        "rainbow" if !has_wave => Piece::new(from, Look::Cycle { speed: 0.03 + 0.27 * f, saturation: 1.0 }, place).approx(approx).opacity(bright),
        "rainbow wave" | "wave" => Piece::new(
            from,
            Look::Wave { speed: 0.05 + 0.45 * f, scale: 1.0, per_led: None, angle: angle(m.direction), shape: WaveShape::Straight },
            place,
        )
        .approx(approx)
        .opacity(bright),
        "off" => Piece::new(from, Look::Solid(Rgb::BLACK), place),
        _ => {
            out.left_out.push(skip(from, "a mode Candela has no counterpart for"));
            return;
        }
    };
    out.pieces.push(piece);
}

/// Device flags (4.2): remote, virtual.
const REMOTE: u64 = 1 << 1;
const VIRTUAL: u64 = 1 << 2;

/// One device's state as Candela pieces (6.1).
pub(super) fn translate_device(d: &ORDevice, key: String, base: Option<u32>) -> Dev {
    let mut out = Dev { key, hint: hint(&d.name, &d.vendor, &d.serial, &d.location, Some(d.kind)), ..Dev::default() };
    if d.flags & (REMOTE | VIRTUAL) != 0 {
        out.left_out.push(skip(d.name.clone(), "a device of another OpenRGB server or a virtual one: Candela has no counterpart"));
        return out;
    }
    if let Some(b) = base {
        out.pieces.push(Piece::new("Base colour", Look::Solid(color(b)), Place::Device));
    }
    match usize::try_from(d.active_mode).ok().and_then(|i| d.modes.get(i)) {
        Some(m) => mode_pieces(d, m, Place::Device, &mut out),
        None if d.modes.is_empty() => out.left_out.push(skip(d.name.clone(), "no modes in the file")),
        None => out.left_out.push(skip(d.name.clone(), format!("its active mode {} isn’t one of its modes", d.active_mode))),
    }
    for (zi, z) in d.zones.iter().enumerate() {
        if let Some(m) = z.active_mode.and_then(|i| usize::try_from(i).ok()).and_then(|i| z.modes.get(i)) {
            mode_pieces(d, m, Place::Zones(vec![zi]), &mut out);
        }
    }
    out
}

/// A whole profile from `.orp` devices or a 1.0 JSON profile.
pub(super) fn profile(key: String, name: String, devices: &[ORDevice], base: Option<u32>, effects: Option<&Value>) -> Prof {
    let mut p = Prof { key, name, ..Prof::default() };
    for (i, d) in devices.iter().enumerate() {
        p.devices.push(translate_device(d, format!("device:{i}"), base));
    }
    if let Some(set) = effects {
        match effect_devices(set, devices) {
            Ok(list) => merge(&mut p, list),
            Err(why) => p.left_out.push(skip("The Effects Plugin’s set", why)),
        }
    }
    p
}

// ---- 4.3, 6.2: the Effects Plugin ----

/// A zone of an effect: whose and which part.
fn zone_hint(z: &Value) -> Hint {
    hint(&s(z, "name"), &s(z, "vendor"), &s(z, "serial"), &s(z, "location"), None)
}

/// The same device's strings (5.2): name, serial, description, version, vendor.
fn same_device(z: &Value, d: &ORDevice) -> bool {
    s(z, "name") == d.name && s(z, "serial") == d.serial && s(z, "description") == d.description && s(z, "version") == d.version && s(z, "vendor") == d.vendor
}

/// The devices an Effects Plugin set drives, each with its pieces. `known`:
/// the profile's devices, for segments and device keys.
pub(super) fn effect_devices(set: &Value, known: &[ORDevice]) -> Result<Vec<Dev>, String> {
    if set["version"].as_i64() != Some(2) {
        return Err(format!("set version {}: only version 2 is known", set["version"]));
    }
    let effects = set["Effects"].as_array().ok_or("the set has no list of effects")?;
    let mut devs: Vec<(Value, Dev)> = Vec::new();
    for e in effects {
        let class = s(e, "EffectClassName");
        let custom = s(e, "CustomName");
        let label = if custom.is_empty() { class.clone() } else { format!("{custom} ({class})") };
        let running = e["AutoStart"].as_bool().unwrap_or(true);
        let zones = e["ControllerZones"].as_array().cloned().unwrap_or_default();
        for z in &zones {
            let pos = devs.iter().position(|(k, _)| s(k, "name") == s(z, "name") && s(k, "serial") == s(z, "serial") && s(k, "description") == s(z, "description") && s(k, "version") == s(z, "version") && s(k, "vendor") == s(z, "vendor"));
            let i = match pos {
                Some(i) => i,
                None => {
                    let key = match known.iter().position(|d| same_device(z, d)) {
                        Some(k) => format!("device:{k}"),
                        None => format!("effects:{}", devs.len()),
                    };
                    devs.push((z.clone(), Dev { key, hint: zone_hint(z), ..Dev::default() }));
                    devs.len() - 1
                }
            };
            let dev = &mut devs[i].1;
            if !running {
                dev.left_out.push(skip(label.clone(), "it wasn’t running when the set was saved"));
                continue;
            }
            let zi = z["zone_idx"].as_u64().unwrap_or(0) as usize;
            let place = if z["is_segment"].as_bool() == Some(true) {
                let seg = z["segment_idx"].as_i64().unwrap_or(-1);
                let found = known.iter().find(|d| same_device(z, d)).and_then(|d| d.zones.get(zi)).and_then(|zone| usize::try_from(seg).ok().and_then(|g| zone.segments.get(g)));
                match found {
                    Some((_, first, count)) => Place::Span { zone: zi, first: *first, count: *count },
                    None => {
                        dev.left_out.push(skip(label.clone(), "it runs on a segment whose LEDs the file doesn’t give"));
                        continue;
                    }
                }
            } else {
                Place::Zones(vec![zi])
            };
            effect_piece(e, &label, &class, z, place, dev);
        }
        if zones.is_empty() {
            let mut d = Dev { key: format!("effects:{}", devs.len()), hint: Hint { name: label.clone(), ..Hint::default() }, ..Dev::default() };
            d.left_out.push(skip(label, "it drives no zone"));
            devs.push((Value::Null, d));
        }
    }
    Ok(devs.into_iter().map(|(_, d)| d).collect())
}

fn effect_piece(e: &Value, label: &str, class: &str, z: &Value, place: Place, dev: &mut Dev) {
    let speed = e["Speed"].as_f64().unwrap_or(0.0) as f32;
    let bright = (e["Brightness"].as_f64().unwrap_or(100.0) / 100.0 * z["self_brightness"].as_f64().unwrap_or(100.0) / 100.0) as f32;
    if e["Temperature"].as_f64().unwrap_or(0.0) != 0.0 || e["Tint"].as_f64().unwrap_or(0.0) != 0.0 {
        dev.notes.push(format!("{label}: its colour temperature and tint correction were left out"));
    }
    let reverse = z["reverse"].as_bool() == Some(true);
    let piece = match class {
        "SpectrumCycling" => {
            if speed <= 0.0 {
                dev.left_out.push(skip(label, "a speed of 0"));
                return;
            }
            if e["CustomSettings"].get("saturation").is_some() {
                dev.notes.push(format!("{label}: its saturation was left at full (the plugin’s saturation range isn’t known)"));
            }
            Piece::new(label, Look::Cycle { speed: speed / 360.0, saturation: 1.0 }, place).opacity(bright)
        }
        "RainbowWave" => {
            let slider = e["Slider2Val"].as_f64().unwrap_or(10.0) as f32;
            if speed <= 0.0 || slider <= 0.0 {
                dev.left_out.push(skip(label, "a speed or frequency of 0"));
                return;
            }
            let look = Look::Wave { speed: speed * slider / 360.0, scale: 1.0, per_led: Some(slider / 360.0), angle: if reverse { 180.0 } else { 0.0 }, shape: WaveShape::Straight };
            Piece::new(label, look, place).opacity(bright)
        }
        "Breathing" => {
            if e["RandomColors"].as_bool() == Some(true) {
                dev.left_out.push(skip(label, "random colours: Candela’s breathing has none"));
                return;
            }
            if speed <= 0.0 {
                dev.left_out.push(skip(label, "a speed of 0"));
                return;
            }
            let list = colors(&e["CustomSettings"]["colors"]);
            let list = if list.is_empty() { colors(&e["UserColors"]) } else { list };
            if list.is_empty() {
                dev.left_out.push(skip(label, "no colours"));
                return;
            }
            let colors = list.into_iter().map(|c| color(c).scaled(bright)).collect();
            Piece::new(label, Look::Breathing { colors, period: 100.0 * std::f32::consts::PI / speed, min: 0.0 }, place)
                .approx("the plugin’s breath follows the cube of a half sine; Candela’s shape differs slightly")
        }
        _ => {
            dev.left_out.push(skip(label, "an effect Candela has no counterpart for"));
            return;
        }
    };
    dev.pieces.push(piece);
}

/// Adds the Effects Plugin's devices to a profile's: onto the same device,
/// above its own pieces, or as devices of their own.
fn merge(p: &mut Prof, list: Vec<Dev>) {
    for d in list {
        match p.devices.iter_mut().find(|x| x.key == d.key) {
            Some(x) => {
                if !d.pieces.is_empty() {
                    x.notes.push("The Effects Plugin’s effects are drawn over the device’s mode, as the plugin drives it in software.".into());
                }
                x.pieces.extend(d.pieces);
                x.left_out.extend(d.left_out);
                x.notes.extend(d.notes);
            }
            None => p.devices.push(d),
        }
    }
}

/// A standalone Effects Plugin set (before 1.0).
pub(super) fn effects_profile(key: String, name: String, set: &Value) -> Result<Prof, String> {
    let devices = effect_devices(set, &[])?;
    Ok(Prof { key, name, devices, ..Prof::default() })
}
