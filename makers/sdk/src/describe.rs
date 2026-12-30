use crate::Rgb;
use crate::json::{Json, list, number, quoted};
use core::ops::RangeInclusive;

/// What the device has. Candela asks for it when it opens the device; [`Description::tell`]
/// tells it again when something changed.
#[derive(Clone, Debug, Default)]
pub struct Description {
    firmware: String,
    hardware: String,
    fps: Option<f32>,
    still_every: Option<u32>,
    keepalive: Option<u32>,
    zones: Vec<Zone>,
    settings: Vec<Setting>,
    notes: Vec<String>,
}

impl Description {
    pub fn new() -> Self {
        Self::default()
    }

    /// The version of its firmware, as you write it: `1.3.0`.
    pub fn firmware(mut self, version: impl Into<String>) -> Self {
        self.firmware = version.into();
        self
    }

    /// Its hardware revision, where your list of firmware tells them apart.
    pub fn hardware(mut self, revision: impl Into<String>) -> Self {
        self.hardware = revision.into();
        self
    }

    /// The most pictures a second it takes: 30 without this, 120 at most.
    pub fn fps(mut self, fps: f32) -> Self {
        self.fps = Some(fps);
        self
    }

    /// In place of [`Self::fps`]: it only takes lighting that stands still, one change in
    /// this many milliseconds.
    pub fn still_every(mut self, ms: u32) -> Self {
        self.still_every = Some(ms);
        self
    }

    /// It goes back to its own lighting unless it hears something this often.
    pub fn keepalive(mut self, ms: u32) -> Self {
        self.keepalive = Some(ms);
        self
    }

    pub fn zone(mut self, zone: Zone) -> Self {
        self.zones.push(zone);
        self
    }

    pub fn setting(mut self, setting: Setting) -> Self {
        self.settings.push(setting);
        self
    }

    /// A sentence the user should know.
    pub fn note(mut self, sentence: impl Into<String>) -> Self {
        self.notes.push(sentence.into());
        self
    }

    /// Tells Candela. What `open` gives back is told by itself.
    pub fn tell(&self) {
        crate::host::describe(&self.json());
    }

    pub(crate) fn json(&self) -> String {
        let mut o = Json::object();
        if !self.firmware.is_empty() {
            o.text("firmware", &self.firmware);
        }
        if !self.hardware.is_empty() {
            o.text("hardware", &self.hardware);
        }
        if let Some(fps) = self.fps {
            o.number("fps", fps.into());
        }
        if let Some(ms) = self.still_every {
            o.number("still_every_ms", ms.into());
        }
        if let Some(ms) = self.keepalive {
            o.number("keepalive_ms", ms.into());
        }
        o.raw("zones", &list(self.zones.iter().map(Zone::json)));
        o.raw("options", &list(self.settings.iter().map(Setting::json)));
        o.raw("notes", &list(self.notes.iter().map(|n| quoted(n))));
        o.end()
    }
}

/// A group of LEDs: a strip, a ring, a key matrix.
#[derive(Clone, Debug)]
pub struct Zone {
    name: String,
    leds: usize,
    layout: String,
    between: Option<[usize; 2]>,
    names: Vec<String>,
}

impl Zone {
    fn new(name: &str, leds: usize, layout: String) -> Self {
        Self { name: name.into(), leds, layout, between: None, names: Vec::new() }
    }

    /// LEDs that always have the same colour.
    pub fn single(name: &str) -> Self {
        Self::new(name, 1, r#"{"type":"single"}"#.into())
    }

    /// LEDs in a row.
    pub fn row(name: &str, leds: usize) -> Self {
        Self::new(name, leds, r#"{"type":"linear"}"#.into())
    }

    /// LEDs on a circle, the first one at the top, clockwise.
    pub fn ring(name: &str, leds: usize) -> Self {
        Self::new(name, leds, r#"{"type":"ring"}"#.into())
    }

    /// A grid of `width` cells a row: for each cell its LED, or `None`.
    pub fn grid(name: &str, width: usize, cells: &[Option<u16>]) -> Self {
        let leds = cells.iter().flatten().max().map_or(0, |m| usize::from(*m) + 1);
        let map = list(cells.iter().map(|c| c.map_or("null".into(), |c| c.to_string())));
        let height = cells.len() / width.max(1);
        Self::new(name, leds, format!(r#"{{"type":"matrix","width":{width},"height":{height},"map":{map}}}"#))
    }

    /// LEDs at these places of the zone's box, from 0 to 1.
    pub fn points(name: &str, points: &[[f32; 2]]) -> Self {
        let all = list(points.iter().map(|[x, y]| format!("[{},{}]", number((*x).into()), number((*y).into()))));
        Self::new(name, points.len(), format!(r#"{{"type":"points","points":{all}}}"#))
    }

    /// The user says how many LEDs there are, from `least` to `most`
    /// ([`Device::resize`](crate::Device::resize)).
    pub fn between(mut self, least: usize, most: usize) -> Self {
        self.between = Some([least, most]);
        self
    }

    /// A name for each LED, such as the keys.
    pub fn names<'a>(mut self, names: impl IntoIterator<Item = &'a str>) -> Self {
        self.names = names.into_iter().map(str::to_string).collect();
        self
    }

    fn json(&self) -> String {
        let mut o = Json::object();
        o.text("name", &self.name).number("leds", self.leds as f64).raw("layout", &self.layout);
        if let Some([least, most]) = self.between {
            o.raw("between", &format!("[{least},{most}]"));
        }
        if !self.names.is_empty() {
            o.raw("led_names", &list(self.names.iter().map(|n| quoted(n))));
        }
        o.end()
    }
}

/// Where a setting is shown, beside the device's own settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Mouse,
    Lighting,
    Output,
    Layout,
    Audio,
}

/// A setting for the user ([`Device::setting`](crate::Device::setting) hears of changes).
#[derive(Clone, Debug)]
pub struct Setting {
    key: String,
    label: String,
    help: String,
    kind: String,
    value: String,
    default: String,
    group: Option<Group>,
    kept: bool,
}

impl Setting {
    fn new(key: &str, label: &str, kind: String, value: String) -> Self {
        let (key, label) = (key.into(), label.into());
        Self { key, label, help: String::new(), kind, default: value.clone(), value, group: None, kept: false }
    }

    /// A number within `limits`, in steps of `step`, with its unit (`""` for none).
    pub fn number(key: &str, label: &str, limits: RangeInclusive<f32>, step: f32, unit: &str, value: f32) -> Self {
        let kind = format!(
            r#""type":"number","min":{},"max":{},"step":{},"unit":{}"#,
            number((*limits.start()).into()),
            number((*limits.end()).into()),
            number(step.into()),
            quoted(unit)
        );
        Self::new(key, label, kind, number(value.into()))
    }

    pub fn switch(key: &str, label: &str, on: bool) -> Self {
        Self::new(key, label, r#""type":"bool""#.into(), on.to_string())
    }

    /// One of `choices`.
    pub fn choice(key: &str, label: &str, choices: &[&str], value: &str) -> Self {
        let kind = format!(r#""type":"choice","options":{}"#, list(choices.iter().map(|c| quoted(c))));
        Self::new(key, label, kind, quoted(value))
    }

    pub fn colour(key: &str, label: &str, value: Rgb) -> Self {
        Self::new(key, label, r#""type":"color""#.into(), colour(value))
    }

    /// What it does, behind the "?".
    pub fn help(mut self, text: &str) -> Self {
        self.help = text.into();
        self
    }

    pub fn group(mut self, group: Group) -> Self {
        self.group = Some(group);
        self
    }

    /// The value it has out of the box, if that isn't the one it has now.
    pub fn default_number(mut self, value: f32) -> Self {
        self.default = number(value.into());
        self
    }

    /// The device keeps it: Candela shows what the device says and doesn't set it again at
    /// each start. `read`: whether the value given is the device's own; without one Candela
    /// shows none until the user sets it.
    pub fn kept_by_device(mut self, read: bool) -> Self {
        self.kept = true;
        if !read {
            self.value = "null".into();
        }
        self
    }

    fn json(&self) -> String {
        let mut o = Json::object();
        o.text("key", &self.key).text("label", &self.label);
        o.item(&self.kind).raw("value", &self.value).raw("default", &self.default);
        if !self.help.is_empty() {
            o.text("help", &self.help);
        }
        if let Some(group) = self.group {
            let name = match group {
                Group::Mouse => "mouse",
                Group::Lighting => "lighting",
                Group::Output => "output",
                Group::Layout => "layout",
                Group::Audio => "audio",
            };
            o.text("group", name);
        }
        if self.kept {
            o.raw("on_device", "true");
        }
        o.end()
    }
}

pub(crate) fn colour(c: Rgb) -> String {
    format!("\"#{:02x}{:02x}{:02x}\"", c.r, c.g, c.b)
}
