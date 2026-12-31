//! What a game wants to see for an event: SteelSeries calls it a handler. It names some
//! lights and how the event's value gives their colours. Read once, then worked out for
//! each value.

use super::zones::{self, Kind, PICTURE};
use crate::chroma::canvas::{Flash, Spot};
use crate::corsair::{blend, scaled};
use candela_core::Rgb;
use serde_json::{Map, Value};
use std::time::Duration;

/// Most ranges in one list, and lists within each other.
const MOST_RANGES: usize = 64;
const DEEPEST: usize = 8;

pub type Problem = String;

fn missing(key: &str) -> Problem {
    format!("the handler has no {key}")
}

/// A number, also as text.
pub fn number(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok().filter(|n: &f64| n.is_finite()),
        Value::Bool(b) => Some(f64::from(u8::from(*b))),
        _ => None,
    }
}

fn channel(v: Option<&Value>) -> Option<u8> {
    v.and_then(number).map(|n| n.round().clamp(0.0, 255.0) as u8)
}

/// A colour as an object with `red`, `green` and `blue`.
pub fn color(v: &Value) -> Option<Rgb> {
    let o = v.as_object()?;
    let [r, g, b] = ["red", "green", "blue"].map(|c| channel(o.get(c)));
    // One that is left out is dark; none at all isn't a colour.
    [r, g, b].iter().any(Option::is_some).then(|| Rgb::new(r.unwrap_or(0), g.unwrap_or(0), b.unwrap_or(0)))
}

/// A colour in a picture: a list of three numbers.
pub fn triple(v: &Value) -> Option<Rgb> {
    match v.as_array()?.as_slice() {
        [r, g, b] => Some(Rgb::new(channel(Some(r))?, channel(Some(g))?, channel(Some(b))?)),
        _ => None,
    }
}

/// Something that depends on the value: the same for all, or one for each range of it.
#[derive(Clone, Debug, PartialEq)]
enum By<T> {
    All(T),
    Ranges(Vec<(f64, f64, By<T>)>),
}

impl<T: Copy> By<T> {
    /// `key` is the name of what a range holds.
    fn read(v: &Value, key: &str, one: &dyn Fn(&Value) -> Option<T>, depth: usize) -> Result<Self, Problem> {
        let Some(list) = v.as_array() else {
            return one(v).map(By::All).ok_or_else(|| format!("not a {key}"));
        };
        if list.len() > MOST_RANGES || depth > DEEPEST {
            return Err(format!("too many ranges of {key}"));
        }
        let range = |r: &Value| {
            let bound = |k: &str| r.get(k).and_then(number).ok_or_else(|| format!("a range of {key} has no {k}"));
            let inner = r.get(key).ok_or_else(|| format!("a range has no {key}"))?;
            Ok((bound("low")?, bound("high")?, Self::read(inner, key, one, depth + 1)?))
        };
        list.iter().map(range).collect::<Result<_, Problem>>().map(By::Ranges)
    }

    fn at(&self, value: f64) -> Option<T> {
        match self {
            By::All(t) => Some(*t),
            By::Ranges(r) => r.iter().find(|(low, high, _)| (*low..=*high).contains(&value)).and_then(|(.., inner)| inner.at(value)),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Paint {
    One(Rgb),
    /// From 0 to 100.
    Gradient(Rgb, Rgb),
}

impl Paint {
    fn read(v: &Value) -> Option<Paint> {
        if let Some(g) = v.get("gradient") {
            return Some(Paint::Gradient(color(g.get("zero")?)?, color(g.get("hundred")?)?));
        }
        color(v).map(Paint::One)
    }

    fn at(self, value: f64) -> Rgb {
        match self {
            // Nothing left, nothing lit.
            Paint::One(_) if value == 0.0 => Rgb::BLACK,
            Paint::One(c) => c,
            Paint::Gradient(zero, hundred) => blend(zero, hundred, (value / 100.0) as f32),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Mode {
    /// All its lights in the value's colour.
    Color(By<Paint>),
    /// As many of them as the value says in hundredths.
    Percent(By<Paint>),
    /// As many of them as the value says.
    Count(By<Paint>),
    /// In the colour that comes with each update, under this key.
    Sent(String),
    /// A picture of the keyboard comes with each update. `around`: it leaves alone the
    /// keys these events light.
    Picture { around: Option<Vec<String>> },
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Rate {
    per_second: Option<By<f64>>,
    times: Option<By<f64>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Handler {
    spots: Vec<Spot>,
    mode: Mode,
    rate: Rate,
}

/// What came with an event's last update.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Update {
    /// Its value; `None` when the game sent none.
    pub value: Option<f64>,
    /// The colours in it, by their keys.
    pub colors: Vec<(String, Rgb)>,
    pub picture: Option<Vec<Rgb>>,
    /// The events whose keys the picture leaves alone, if it says so itself.
    pub around: Option<Vec<String>>,
}

impl Update {
    pub fn read(data: &Map<String, Value>) -> Update {
        let frame = data.get("frame").and_then(Value::as_object);
        let of = |key: &str| frame.and_then(|f| f.get(key));
        let picture = of("bitmap").and_then(Value::as_array).filter(|a| a.len() == PICTURE);
        Update {
            value: data.get("value").and_then(number),
            colors: frame.into_iter().flatten().filter_map(|(k, v)| Some((k.clone(), color(v)?))).collect(),
            picture: picture.and_then(|a| a.iter().map(triple).collect()),
            around: of("excluded-events").and_then(names),
        }
    }
}

fn names(v: &Value) -> Option<Vec<String>> {
    Some(v.as_array()?.iter().filter_map(|n| n.as_str().map(str::to_string)).collect())
}

impl Handler {
    /// Reads the handlers of one event. Those for screens and motors are left out: the
    /// rest of the event still counts.
    pub fn read_all(list: &[Value]) -> Result<Vec<Handler>, Problem> {
        let list = list.iter().map(object).collect::<Result<Vec<_>, _>>()?;
        // "Anything with zones" has as many as the event uses of it.
        let used = list
            .iter()
            .filter(|h| h.get("device-type").and_then(Value::as_str) == Some("rgb-zoned-device"))
            .filter_map(|h| zones::number(h.get("zone")?.as_str()?))
            .max()
            .unwrap_or(1);
        let mut out = Vec::new();
        for h in &list {
            out.extend(Handler::read(h, used)?);
        }
        Ok(out)
    }

    fn read(h: &Map<String, Value>, used: u8) -> Result<Option<Handler>, Problem> {
        let text = |key: &str| h.get(key).and_then(Value::as_str);
        let device_type = text("device-type").ok_or_else(|| missing("device-type"))?;
        let mode = text("mode").ok_or_else(|| missing("mode"))?;
        let kind = Kind::of(device_type).ok_or_else(|| format!("unknown device-type {device_type:?}"))?;
        if kind == Kind::NoLight || matches!(mode, "screen" | "vibrate") {
            return Ok(None);
        }
        if matches!(mode, "bitmap" | "partial-bitmap") {
            let around = (mode == "partial-bitmap").then(|| h.get("excluded-events").and_then(names).unwrap_or_default());
            return Ok(Some(Handler { spots: Vec::new(), mode: Mode::Picture { around }, rate: Rate::default() }));
        }
        let spots = match (h.get("custom-zone-keys").and_then(Value::as_array), text("zone")) {
            // Keys Candela doesn't know are left out; the others keep their order.
            (Some(codes), _) if kind == Kind::Keys => codes.iter().filter_map(|c| zones::hid_key(c.as_u64()?)).collect(),
            (_, Some(zone)) => kind.zone(zone, used).ok_or_else(|| format!("{device_type} has no zone {zone:?}"))?,
            _ => return Err(missing("zone")),
        };
        let paint = || By::read(h.get("color").ok_or_else(|| missing("color"))?, "color", &Paint::read, 0);
        let mode = match mode {
            "context-color" => Mode::Sent(text("context-frame-key").ok_or_else(|| missing("context-frame-key"))?.to_string()),
            // Bars need a light per key.
            "percent" if kind == Kind::Keys => Mode::Percent(paint()?),
            "count" if kind == Kind::Keys => Mode::Count(paint()?),
            "color" | "percent" | "count" => Mode::Color(paint()?),
            _ => return Err(format!("unknown mode {mode:?}")),
        };
        let rate = |key: &str| h.get("rate").and_then(|r| r.get(key)).map(|v| By::read(v, key, &number, 0)).transpose();
        let rate = Rate { per_second: rate("frequency")?, times: rate("repeat_limit")? };
        Ok(Some(Handler { spots, mode, rate }))
    }

    /// The events whose keys its picture leaves alone.
    pub fn around<'a>(&'a self, update: &'a Update) -> &'a [String] {
        match &self.mode {
            Mode::Picture { around: Some(own) } => update.around.as_ref().unwrap_or(own),
            _ => &[],
        }
    }

    /// What it lights after `update`.
    pub fn light(&self, update: &Update) -> Vec<(Spot, Rgb)> {
        // An event that never has a value is simply there.
        let value = update.value.unwrap_or(100.0);
        let all = |c: Rgb| self.spots.iter().map(|s| (*s, c)).collect();
        // What to show for a value in no range isn't documented: dark.
        let paint = |by: &By<Paint>| by.at(value).map_or(Rgb::BLACK, |p| p.at(value));
        let bar = |by: &By<Paint>, lit: f64| {
            let c = paint(by);
            // The last light of a bar shows the part that is left.
            let part = |i: usize| (lit - i as f64).clamp(0.0, 1.0) as f32;
            self.spots.iter().enumerate().map(|(i, s)| (*s, scaled(c, part(i)))).collect()
        };
        match &self.mode {
            Mode::Color(by) => all(paint(by)),
            Mode::Percent(by) => bar(by, value.clamp(0.0, 100.0) / 100.0 * self.spots.len() as f64),
            Mode::Count(by) => bar(by, value.round()),
            Mode::Sent(key) => update.colors.iter().find(|(k, _)| k == key).map(|(_, c)| all(*c)).unwrap_or_default(),
            Mode::Picture { .. } => {
                let Some(colors) = &update.picture else {
                    return Vec::new();
                };
                zones::picture().map(|(s, i)| (s, colors[i])).collect()
            }
        }
    }

    /// How what it lights flashes after `update`, if it does.
    pub fn flash(&self, update: &Update) -> Option<Flash> {
        let value = update.value.unwrap_or(100.0);
        let per_second = self.rate.per_second.as_ref()?.at(value).filter(|f| *f > 0.0)?;
        let times = self.rate.times.as_ref().and_then(|t| t.at(value)).filter(|t| *t > 0.0);
        let lasts = times.map(|t| Duration::try_from_secs_f64(t / per_second).unwrap_or(Duration::MAX));
        Some(Flash { lasts, ..Flash::each_second(per_second) })
    }
}

/// An object, or one written as text.
pub fn object(v: &Value) -> Result<Map<String, Value>, Problem> {
    let read = match v {
        Value::Object(o) => Some(o.clone()),
        Value::String(s) => serde_json::from_str(s).ok(),
        _ => None,
    };
    read.ok_or_else(|| "not a JSON object".to_string())
}
