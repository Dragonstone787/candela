//! What the readers make of another program's lighting, before it meets a
//! Candela device: profiles of devices, each with pieces of lighting (a look
//! and where on the device it goes), and what was left out and why. Then
//! [`resolve`] turns a device's pieces into the layers of that device's own
//! stack on one Candela device (description 6): zones and LEDs found on it,
//! per-LED pictures turned into solid layers.
//!
//! Per-LED pictures (description 6 and 14.14): Candela has no per-LED effect,
//! so a picture becomes one solid layer per colour, limited to the LED ranges
//! (runs of neighbouring LEDs) of that colour. A picture with more than
//! [`MAX_PICTURE_COLORS`] colours keeps the most used ones; every other LED
//! takes the nearest kept colour, and the result says the picture was
//! simplified.

use candela_core::DeviceInfo;
use candela_core::color::Rgb;
use candela_core::device::{ZoneInfo, ZoneLayout};
use candela_core::effects::{EffectSpec, WaveShape};
use candela_core::param::Param;
use candela_core::scene::LayerSpec;
use candela_core::scene::limits::{MAX_LAYERS, MAX_RANGES};
use serde::Serialize;
use std::collections::BTreeMap;

/// Most colours a picture keeps (one layer each).
pub(super) const MAX_PICTURE_COLORS: usize = 16;

/// Something left out, and why.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub(super) struct Skip {
    pub what: String,
    pub why: String,
}

pub(super) fn skip(what: impl Into<String>, why: impl Into<String>) -> Skip {
    Skip { what: what.into(), why: why.into() }
}

/// One LED of a per-LED picture, as the other program addresses it.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Spot {
    /// The device's LED index, counted across its zones from 0.
    Index(u32),
    /// An LED or key name (iCUE's, or a USB HID usage turned into a name).
    Name(String),
}

/// What the light does.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Look {
    Solid(Rgb),
    /// `period` seconds per breath, `min` the lowest brightness.
    Breathing { colors: Vec<Rgb>, period: f32, min: f32 },
    /// `speed` in turns of the colour wheel per second.
    Cycle { speed: f32, saturation: f32 },
    /// `speed` rainbows passing per second; `scale` rainbows across, or
    /// `per_led` rainbows per LED of the zone (the Effects Plugin's wave,
    /// 6.2, worked out on the Candela zone).
    Wave { speed: f32, scale: f32, per_led: Option<f32>, angle: f32, shape: WaveShape },
    /// `tail`: the glow behind the band, as a share of the way across; `bounce`:
    /// there and back (a scanner) instead of starting again on the first side.
    Sweep { color: Rgb, background: Rgb, speed: f32, tail: f32, bounce: bool },
    /// Colours LED by LED. `zone_counts`: the other program's LED count per
    /// zone, which must equal Candela's zone by zone (5.1); `names`: its LED
    /// names, which must agree with Candela's where both have them.
    Picture { spots: Vec<(Spot, Rgb)>, zone_counts: Option<Vec<usize>>, names: Option<Vec<String>> },
}

/// Which part of the device.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Place {
    Device,
    /// Zones by index, in the other program's order.
    Zones(Vec<usize>),
    /// G HUB's main lights.
    Main,
    /// G HUB's logo zone.
    Logo,
    /// LEDs `first`.. of zone `zone` (an OpenRGB segment).
    Span { zone: usize, first: u32, count: u32 },
    /// The LEDs with these names (iCUE's `Concrete·Leds`).
    Names(Vec<String>),
    /// These cells of Razer's 6 × 22 keyboard grid.
    Cells(Vec<(u8, u8)>),
}

/// One layer to be.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Piece {
    /// The other program's name for it ("Static", "CYCLE on ZONE_·PRIMARY").
    pub from: String,
    pub look: Look,
    pub place: Place,
    /// 0..=1: the brightness of an effect without colours to scale.
    pub opacity: f32,
    /// Why the translation is only close, when it is.
    pub approx: Option<String>,
}

impl Piece {
    pub fn new(from: impl Into<String>, look: Look, place: Place) -> Self {
        Piece { from: from.into(), look, place, opacity: 1.0, approx: None }
    }

    pub fn approx(mut self, why: impl Into<String>) -> Self {
        self.approx = Some(why.into());
        self
    }

    pub fn opacity(mut self, o: f32) -> Self {
        self.opacity = o.clamp(0.0, 1.0);
        self
    }
}

/// How a device can be recognised (5).
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub(super) struct Hint {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vendor: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub serial: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<candela_core::device::DeviceKind>,
    /// USB vendor and product id.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usb: Option<(u16, u16)>,
    /// An I2C address (`0x..`), for memory and graphics cards.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub i2c: Option<String>,
    /// G HUB's model prefix.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prefix: Option<String>,
    /// A model text that can confirm a match (iCUE exports, Aura).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// A template for any device of its kind (an iCUE export): never matched
    /// by itself.
    pub template: bool,
}

/// One of the other program's devices in a profile.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Dev {
    /// Unique within the profile.
    pub key: String,
    pub hint: Hint,
    /// Bottom to top.
    pub pieces: Vec<Piece>,
    pub left_out: Vec<Skip>,
    pub notes: Vec<String>,
}

/// One saved profile of the other program.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Prof {
    /// Unique within the file.
    pub key: String,
    pub name: String,
    /// "In use", "Loaded at OpenRGB's start", the G HUB application …
    pub labels: Vec<String>,
    pub devices: Vec<Dev>,
    pub left_out: Vec<Skip>,
    pub notes: Vec<String>,
}

/// A colour in words: `#rrggbb`.
pub(super) fn hex(c: Rgb) -> String {
    c.to_hex()
}

fn num(v: f32) -> String {
    let r = (v * 1000.0).round() / 1000.0;
    format!("{r}")
}

impl Look {
    /// What it is, in words, without the device.
    pub fn words(&self) -> String {
        match self {
            Look::Solid(c) if *c == Rgb::BLACK => "Off (black)".into(),
            Look::Solid(c) => format!("Solid {}", hex(*c)),
            Look::Breathing { colors, period, min } => format!(
                "Breathing {}, {} s per breath{}",
                colors.iter().map(|c| hex(*c)).collect::<Vec<_>>().join(", "),
                num(*period),
                if *min > 0.0 { format!(", never below {} %", num(min * 100.0)) } else { String::new() }
            ),
            Look::Cycle { speed, saturation } => format!(
                "Spectrum cycle, {} turns per second{}",
                num(*speed),
                if *saturation < 1.0 { format!(", saturation {} %", num(saturation * 100.0)) } else { String::new() }
            ),
            Look::Wave { speed, scale, per_led, angle, shape } => format!(
                "{} wave, {} per second, {}, angle {}°",
                match shape {
                    WaveShape::Spiral => "Spiral rainbow",
                    WaveShape::Radial => "Radial rainbow",
                    WaveShape::Straight => "Rainbow",
                },
                num(*speed),
                match per_led {
                    Some(k) => format!("one rainbow per {} LEDs", num(1.0 / k.max(1e-6))),
                    None => format!("{} across", num(*scale)),
                },
                num(*angle)
            ),
            Look::Sweep { color, background, speed, bounce, .. } => format!(
                "Sweep {} over {}, {} per second{}",
                hex(*color),
                hex(*background),
                num(*speed),
                if *bounce { ", there and back" } else { "" }
            ),
            Look::Picture { spots, .. } => {
                let mut colors: Vec<Rgb> = spots.iter().map(|(_, c)| *c).collect();
                colors.sort_by_key(|c| (c.r, c.g, c.b));
                colors.dedup();
                format!("Per-LED colours: {} LEDs in {} colour{}", spots.len(), colors.len(), if colors.len() == 1 { "" } else { "s" })
            }
        }
    }
}

impl Place {
    pub fn words(&self) -> String {
        match self {
            Place::Device => "the whole device".into(),
            Place::Zones(z) if z.len() == 1 => format!("zone {}", z[0] + 1),
            Place::Zones(z) => format!("zones {}", z.iter().map(|i| (i + 1).to_string()).collect::<Vec<_>>().join(", ")),
            Place::Main => "the main lights".into(),
            Place::Logo => "the logo".into(),
            Place::Span { zone, first, count } => format!("LEDs {} to {} of zone {}", first + 1, first + count, zone + 1),
            Place::Names(n) => format!("{} named LEDs", n.len()),
            Place::Cells(c) => format!("{} keys of the keyboard grid", c.len()),
        }
    }
}

/// A Candela device as the import sees it.
#[derive(Clone, Debug)]
pub(super) struct Target {
    pub info: DeviceInfo,
    pub zones: Vec<ZoneInfo>,
}

impl Target {
    fn total(&self) -> u32 {
        self.zones.iter().map(|z| z.led_count as u32).sum()
    }

    fn zone_start(&self, zone: usize) -> u32 {
        self.zones.iter().take(zone).map(|z| z.led_count as u32).sum()
    }

    /// Every LED name with its device index.
    fn names(&self) -> Vec<(u32, &str)> {
        let mut out = Vec::new();
        let mut base = 0u32;
        for z in &self.zones {
            for (i, n) in z.led_names.iter().enumerate().take(z.led_count) {
                out.push((base + i as u32, n.as_str()));
            }
            base += z.led_count as u32;
        }
        out
    }

    /// The device index of the LED called `name` (5.4, 6.3: by name, then by
    /// the key it is on a keyboard).
    fn led_named(&self, name: &str) -> Option<u32> {
        let names = self.names();
        let norm = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase();
        if let Some((i, _)) = names.iter().find(|(_, n)| n.eq_ignore_ascii_case(name)) {
            return Some(*i);
        }
        let want = norm(name);
        if !want.is_empty()
            && let Some((i, _)) = names.iter().find(|(_, n)| norm(n) == want)
        {
            return Some(*i);
        }
        let cell = candela_core::chroma::razer_key(&key_alias(name))?;
        names.iter().find(|(_, n)| candela_core::chroma::razer_key(n) == Some(cell)).map(|(i, _)| *i)
    }

    /// The zone that is the logo: the one named so.
    fn logo(&self) -> Option<usize> {
        self.zones.iter().position(|z| z.name.to_lowercase().contains("logo"))
    }

    /// The main lights: every zone but the logo.
    fn main(&self) -> Vec<usize> {
        let logo = self.logo();
        (0..self.zones.len()).filter(|i| Some(*i) != logo).collect()
    }

    /// LEDs across a zone, for a wave's scale: a matrix's width, else its count.
    fn across(&self, zone: usize) -> usize {
        match self.zones.get(zone).map(|z| &z.layout) {
            Some(ZoneLayout::Matrix { width, .. }) => usize::from(*width),
            Some(_) => self.zones[zone].led_count,
            None => 0,
        }
    }
}

/// Corsair's and others' key names that differ from the names Candela's key
/// table knows (description 4.5 shows `Grave·Accent·And·Tilde`).
fn key_alias(name: &str) -> String {
    match name.to_ascii_lowercase().as_str() {
        "graveaccentandtilde" => "`".into(),
        _ => name.to_string(),
    }
}

/// LED indices as `[first, last]` runs.
fn runs(mut leds: Vec<u32>) -> Vec<[u32; 2]> {
    leds.sort_unstable();
    leds.dedup();
    let mut out: Vec<[u32; 2]> = Vec::new();
    for i in leds {
        match out.last_mut() {
            Some(r) if r[1] + 1 == i => r[1] = i,
            _ => out.push([i, i]),
        }
    }
    out
}

/// What one device becomes on one Candela device.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub(super) struct Resolved {
    #[serde(skip)]
    pub layers: Vec<LayerSpec>,
    /// Each layer in words.
    pub lines: Vec<String>,
    pub left_out: Vec<Skip>,
    pub notes: Vec<String>,
}

fn layer(name: &str, effect: EffectSpec, opacity: f32) -> LayerSpec {
    let mut l = LayerSpec::new(name, effect);
    if opacity < 1.0 {
        l.opacity = Param::Const(opacity);
    }
    l
}

/// The effect of a look that isn't a picture; `across` is the zone's width
/// in LEDs for a per-LED wave scale.
fn effect(look: &Look, across: usize) -> EffectSpec {
    match look {
        Look::Solid(c) => EffectSpec::Solid { color: *c },
        Look::Breathing { colors, period, min } => EffectSpec::Breathing { colors: colors.clone(), period: Param::Const(*period), min: *min },
        Look::Cycle { speed, saturation } => EffectSpec::SpectrumCycle { speed: Param::Const(*speed), saturation: *saturation },
        Look::Wave { speed, scale, per_led, angle, shape } => {
            let mut e = EffectSpec::rainbow_wave(Param::Const(*speed));
            if let EffectSpec::RainbowWave { scale: s, angle: a, shape: sh, .. } = &mut e {
                *s = match per_led {
                    Some(k) if across > 0 => (k * across as f32).max(0.01),
                    _ => *scale,
                };
                *a = *angle;
                *sh = *shape;
            }
            e
        }
        Look::Sweep { color, background, speed, tail, bounce } => {
            let v = serde_json::json!({"type": "sweep", "color": color, "background": background, "speed": speed, "tail": tail, "bounce": bounce});
            serde_json::from_value(v).unwrap_or(EffectSpec::Solid { color: *color })
        }
        Look::Picture { .. } => EffectSpec::Solid { color: Rgb::BLACK },
    }
}

fn dist(a: Rgb, b: Rgb) -> i32 {
    let d = |x: u8, y: u8| i32::from(x) - i32::from(y);
    d(a.r, b.r).pow(2) + d(a.g, b.g).pow(2) + d(a.b, b.b).pow(2)
}

/// The layers of a picture on `t`: one solid layer per colour over its LED
/// runs, at most [`MAX_PICTURE_COLORS`].
fn picture(from: &str, spots: &[(Spot, Rgb)], zone_counts: Option<&Vec<usize>>, names: Option<&Vec<String>>, t: &Target, out: &mut Resolved) {
    let total = t.total();
    // 5.1: per-LED colours need the same LEDs zone by zone.
    let fits = zone_counts.is_none_or(|counts| counts.len() == t.zones.len() && counts.iter().zip(&t.zones).all(|(c, z)| *c == z.led_count));
    let names_agree = names.is_none_or(|theirs| {
        let ours = t.names();
        ours.is_empty() || theirs.is_empty() || ours.iter().all(|(i, n)| theirs.get(*i as usize).is_none_or(|x| x.is_empty() || x.eq_ignore_ascii_case(n)))
    });
    let mut colors: BTreeMap<u32, Rgb> = BTreeMap::new();
    let mut missed = 0usize;
    for (spot, c) in spots {
        let i = match spot {
            Spot::Index(i) if *i < total => Some(*i),
            Spot::Index(_) => None,
            Spot::Name(n) => t.led_named(n),
        };
        match i {
            Some(i) => {
                colors.insert(i, *c);
            }
            None => missed += 1,
        }
    }
    let mut count: BTreeMap<(u8, u8, u8), usize> = BTreeMap::new();
    for c in colors.values() {
        *count.entry((c.r, c.g, c.b)).or_default() += 1;
    }
    let mut by_use: Vec<(Rgb, usize)> = count.into_iter().map(|((r, g, b), n)| (Rgb::new(r, g, b), n)).collect();
    by_use.sort_by(|a, b| b.1.cmp(&a.1).then((a.0.r, a.0.g, a.0.b).cmp(&(b.0.r, b.0.g, b.0.b))));
    if !fits || !names_agree {
        // 8: when unsure, the most common colour as one solid layer.
        let why = if fits { "the LED names differ from Candela’s" } else { "its zones’ LED counts differ from Candela’s" };
        if let Some((c, _)) = by_use.first() {
            out.layers.push(layer(from, EffectSpec::Solid { color: *c }, 1.0));
            out.lines.push(format!("Solid {} on the whole device (the picture’s most common colour)", hex(*c)));
        }
        out.left_out.push(skip(format!("{from}: per-LED colours"), format!("{why}; the most common colour is used instead")));
        return;
    }
    if colors.is_empty() {
        out.left_out.push(skip(format!("{from}: per-LED colours"), "none of its LEDs is on this device"));
        return;
    }
    if missed > 0 {
        out.notes.push(format!("{from}: {missed} LED{} without a match on this device left out", if missed == 1 { "" } else { "s" }));
    }
    let kept: Vec<Rgb> = by_use.iter().take(MAX_PICTURE_COLORS).map(|(c, _)| *c).collect();
    if by_use.len() > kept.len() {
        out.notes.push(format!(
            "{from}: simplified: {} colours, the {} most used kept, every other LED shows the nearest of them",
            by_use.len(),
            kept.len()
        ));
    }
    let mut groups: BTreeMap<usize, Vec<u32>> = BTreeMap::new();
    for (i, c) in &colors {
        let k = kept.iter().enumerate().min_by_key(|(_, k)| dist(**k, *c)).map(|(k, _)| k).unwrap_or(0);
        groups.entry(k).or_default().push(*i);
    }
    for (k, leds) in groups {
        let c = kept[k];
        let mut ranges = runs(leds);
        if ranges.len() > MAX_RANGES {
            out.notes.push(format!("{from}: {} cut to {MAX_RANGES} LED runs", hex(c)));
            ranges.truncate(MAX_RANGES);
        }
        let n: u32 = ranges.iter().map(|r| r[1] - r[0] + 1).sum();
        let mut l = layer(&format!("{from} {}", hex(c)), EffectSpec::Solid { color: c }, 1.0);
        l.leds = Some(ranges);
        out.layers.push(l);
        out.lines.push(format!("Solid {} on {n} LED{}", hex(c), if n == 1 { "" } else { "s" }));
    }
}

/// A layer's zones and LED ranges, and how many LEDs it spans across.
type Where = (Option<Vec<u16>>, Option<Vec<[u32; 2]>>, usize);

/// The zones or LEDs (device indices) of `place` on `t`.
fn where_on(place: &Place, t: &Target) -> Result<Where, String> {
    let zone_list = |z: Vec<usize>| -> Result<Where, String> {
        let across = z.first().map(|i| t.across(*i)).unwrap_or(0);
        Ok((Some(z.into_iter().map(|i| i as u16).collect()), None, across))
    };
    let all = || t.zones.iter().map(|z| z.led_count).max().unwrap_or(0);
    match place {
        Place::Device => Ok((None, None, all())),
        Place::Zones(z) => {
            let missing: Vec<usize> = z.iter().copied().filter(|i| *i >= t.zones.len()).collect();
            if !missing.is_empty() {
                return Err(format!("this device has {} zone{}, not zone {}", t.zones.len(), if t.zones.len() == 1 { "" } else { "s" }, missing[0] + 1));
            }
            zone_list(z.clone())
        }
        Place::Main => {
            let m = t.main();
            if m.is_empty() {
                return Err("this device has no zones".into());
            }
            if m.len() == t.zones.len() { Ok((None, None, all())) } else { zone_list(m) }
        }
        Place::Logo => match t.logo() {
            Some(z) => zone_list(vec![z]),
            None if t.zones.len() == 1 => Err("this device has one zone and no logo zone of its own".into()),
            None => Err("this device has no zone named logo".into()),
        },
        Place::Span { zone, first, count } => {
            let z = t.zones.get(*zone).ok_or_else(|| format!("this device has no zone {}", zone + 1))?;
            if first + count > z.led_count as u32 || *count == 0 {
                return Err(format!("zone {} has {} LEDs, fewer than the part needs", zone + 1, z.led_count));
            }
            let s = t.zone_start(*zone) + first;
            Ok((None, Some(vec![[s, s + count - 1]]), *count as usize))
        }
        Place::Names(names) => {
            let found: Vec<u32> = names.iter().filter_map(|n| t.led_named(n)).collect();
            if found.is_empty() {
                return Err("none of its LEDs is named so on this device".into());
            }
            let n = found.len();
            Ok((None, Some(runs(found)), n))
        }
        Place::Cells(cells) => {
            let found: Vec<u32> = t
                .names()
                .into_iter()
                .filter(|(_, n)| candela_core::chroma::razer_key(n).is_some_and(|c| cells.contains(&c)))
                .map(|(i, _)| i)
                .collect();
            if found.is_empty() {
                return Err("none of its keys is on this device (it has no key names)".into());
            }
            let n = found.len();
            Ok((None, Some(runs(found)), n))
        }
    }
}

/// `pieces` on Candela device `t`: the layers of its own stack, bottom to top.
pub(super) fn resolve(pieces: &[Piece], t: &Target) -> Resolved {
    let mut out = Resolved::default();
    for p in pieces {
        if let Look::Picture { spots, zone_counts, names } = &p.look {
            picture(&p.from, spots, zone_counts.as_ref(), names.as_ref(), t, &mut out);
            continue;
        }
        match where_on(&p.place, t) {
            Ok((zones, leds, across)) => {
                let mut l = layer(&p.from, effect(&p.look, across), p.opacity);
                l.zones = zones;
                l.leds = leds;
                out.layers.push(l);
                let mut line = format!("{} on {}", p.look.words(), p.place.words());
                if p.opacity < 1.0 {
                    line.push_str(&format!(" at {} %", num(p.opacity * 100.0)));
                }
                if let Some(a) = &p.approx {
                    line.push_str(&format!(" (approximate: {a})"));
                }
                out.lines.push(line);
            }
            Err(why) => out.left_out.push(skip(format!("{}: {} on {}", p.from, p.look.words(), p.place.words()), why)),
        }
    }
    if out.layers.len() > MAX_LAYERS {
        out.notes.push(format!("{} layers: only the first {MAX_LAYERS} fit one device", out.layers.len()));
        out.layers.truncate(MAX_LAYERS);
        out.lines.truncate(MAX_LAYERS);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use candela_core::device::DeviceKind;

    pub(crate) fn target(zones: Vec<ZoneInfo>) -> Target {
        Target {
            info: DeviceInfo {
                id: "t".into(),
                name: "T".into(),
                vendor: "V".into(),
                kind: DeviceKind::Keyboard,
                driver: "d".into(),
                location: String::new(),
                serial: None,
                firmware: None,
                product: None,
            },
            zones,
        }
    }

    fn named(names: &[&str]) -> ZoneInfo {
        let mut z = ZoneInfo::new("Keys", names.len(), ZoneLayout::Linear);
        z.led_names = names.iter().map(|s| s.to_string()).collect();
        z
    }

    #[test]
    fn a_picture_becomes_one_layer_per_colour_over_its_runs() {
        let t = target(vec![named(&["A", "B", "C", "D", "Esc"])]);
        let red = Rgb::new(255, 0, 0);
        let spots = vec![(Spot::Index(0), red), (Spot::Index(1), red), (Spot::Index(3), red), (Spot::Name("Escape".into()), Rgb::WHITE), (Spot::Name("Nope".into()), red)];
        let r = resolve(&[Piece::new("Pic", Look::Picture { spots, zone_counts: None, names: None }, Place::Device)], &t);
        assert_eq!(r.layers.len(), 2);
        assert_eq!(r.layers[0].leds, Some(vec![[0, 1], [3, 3]]));
        assert_eq!(r.layers[1].leds, Some(vec![[4, 4]]), "Escape is Esc");
        assert!(r.notes[0].contains("1 LED without a match"));
    }

    #[test]
    fn a_picture_with_many_colours_is_simplified_and_says_so() {
        let t = target(vec![ZoneInfo::new("Strip", 40, ZoneLayout::Linear)]);
        let spots = (0..40u32).map(|i| (Spot::Index(i), Rgb::new(i as u8 * 6, 0, 0))).collect();
        let r = resolve(&[Piece::new("Pic", Look::Picture { spots, zone_counts: Some(vec![40]), names: None }, Place::Device)], &t);
        assert_eq!(r.layers.len(), MAX_PICTURE_COLORS);
        assert!(r.notes.iter().any(|n| n.contains("simplified: 40 colours")));
        // Another LED layout: the most common colour only.
        let spots = vec![(Spot::Index(0), Rgb::WHITE)];
        let r = resolve(&[Piece::new("Pic", Look::Picture { spots, zone_counts: Some(vec![12]), names: None }, Place::Device)], &t);
        assert_eq!(r.layers.len(), 1);
        assert!(r.left_out[0].why.contains("LED counts differ"));
    }

    #[test]
    fn zones_logo_and_spans_are_found_or_left_out() {
        let t = target(vec![ZoneInfo::new("Main", 10, ZoneLayout::Linear), ZoneInfo::new("Logo", 1, ZoneLayout::Single)]);
        let solid = |place| Piece::new("x", Look::Solid(Rgb::WHITE), place);
        let r = resolve(&[solid(Place::Main), solid(Place::Logo), solid(Place::Zones(vec![4])), solid(Place::Span { zone: 0, first: 2, count: 3 })], &t);
        assert_eq!(r.layers[0].zones, Some(vec![0]));
        assert_eq!(r.layers[1].zones, Some(vec![1]));
        assert_eq!(r.layers[2].leds, Some(vec![[2, 4]]));
        assert_eq!(r.left_out.len(), 1);
        assert!(r.left_out[0].why.contains("not zone 5"));
    }
}
