//! A device's page of its own, as a manufacturer's package describes it: which of the
//! device's settings, readings, fans and buttons stand together, with pictures, texts and
//! links. Candela draws it with its own controls, so it looks like every other page and
//! works in every language, on a phone and with a keyboard.
//!
//! For what no control can show there is [`Item::Area`]: the device's module draws it with
//! simple [`Shape`]s in the theme's colours.

use serde::{Deserialize, Serialize};

fn no(b: &bool) -> bool {
    !*b
}

/// A device's page.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Page {
    /// The product's photo: an address on this service.
    pub picture: Option<String>,
    pub sections: Vec<Section>,
}

/// A card on the page.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Section {
    pub title: String,
    /// Behind its "?".
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub help: String,
    pub items: Vec<Item>,
}

/// How a reading is shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Look {
    /// The number.
    #[default]
    Value,
    /// The number with a bar from `min` to `max`.
    Bar,
    /// The number with its last minutes.
    Graph,
}

/// One thing in a section. What the device doesn't have (a setting it didn't describe, a
/// reading it didn't report) is left out while it doesn't.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "show", rename_all = "snake_case", deny_unknown_fields)]
pub enum Item {
    /// One of its settings.
    Option { key: String },
    /// A sensor, or a fan's or pump's speed, by its id.
    Reading {
        of: String,
        #[serde(default, rename = "as")]
        look: Look,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        min: Option<f32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max: Option<f32>,
    },
    /// A fan or pump with its speed and the way to its curve.
    Fan { id: String },
    /// A button. With `confirm`, Candela asks that first.
    Button {
        key: String,
        label: String,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        help: String,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        confirm: String,
    },
    /// A picture. `file` is an address on this service (in a package, the file's name).
    Picture {
        file: String,
        /// What it shows, for people who can't see it.
        label: String,
    },
    Text { text: String },
    Link { label: String, url: String },
    /// A drawing by the device's module.
    Area {
        id: String,
        /// What it shows, for people who can't see it.
        label: String,
        width: u16,
        height: u16,
        /// Pictures a second while somebody looks at it.
        #[serde(default = "ten")]
        fps: u8,
        /// It takes clicks and drags.
        #[serde(default, skip_serializing_if = "no")]
        touch: bool,
    },
}

fn ten() -> u8 {
    10
}

/// A colour: one of the theme's, so that a drawing fits the light and the dark look, or
/// one of its own, such as an LED's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Paint {
    Text,
    Dim,
    Line,
    Panel,
    Accent,
    Good,
    Warn,
    Bad,
    Own(crate::Rgb),
}

impl Paint {
    const NAMES: [(&'static str, Paint); 8] = [
        ("text", Paint::Text),
        ("dim", Paint::Dim),
        ("line", Paint::Line),
        ("panel", Paint::Panel),
        ("accent", Paint::Accent),
        ("good", Paint::Good),
        ("warn", Paint::Warn),
        ("bad", Paint::Bad),
    ];
}

impl Serialize for Paint {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Paint::Own(c) => s.serialize_str(&format!("#{:02x}{:02x}{:02x}", c.r, c.g, c.b)),
            p => s.serialize_str(Paint::NAMES.iter().find(|(_, n)| n == p).map_or("text", |(n, _)| n)),
        }
    }
}

impl<'de> Deserialize<'de> for Paint {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let text = std::borrow::Cow::<str>::deserialize(d)?;
        if let Some((_, p)) = Paint::NAMES.iter().find(|(n, _)| *n == text) {
            return Ok(*p);
        }
        let bytes = text.strip_prefix('#').filter(|h| h.len() == 6 && h.is_ascii()).and_then(|h| u32::from_str_radix(h, 16).ok());
        let [_, r, g, b] = bytes
            .ok_or_else(|| serde::de::Error::custom(format!("{text:?} is no colour: a theme's name or #rrggbb")))?
            .to_be_bytes();
        Ok(Paint::Own(crate::Rgb { r, g, b }))
    }
}

/// Where a text stands beside its point.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
}

/// One shape of a drawing area, in the area's own units (`width` x `height`), drawn in
/// their order.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "snake_case", deny_unknown_fields)]
pub enum Shape {
    Rect {
        at: [f32; 4],
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fill: Option<Paint>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        line: Option<Paint>,
        #[serde(default = "one")]
        width: f32,
        #[serde(default)]
        round: f32,
    },
    Circle {
        at: [f32; 3],
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fill: Option<Paint>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        line: Option<Paint>,
        #[serde(default = "one")]
        width: f32,
    },
    /// A part of a circle's line, from and to in degrees, 0 at the top, clockwise.
    Arc {
        at: [f32; 3],
        from: f32,
        to: f32,
        line: Paint,
        #[serde(default = "one")]
        width: f32,
    },
    /// Points joined by straight lines: open with `line`, closed and filled with `fill`.
    Path {
        points: Vec<[f32; 2]>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fill: Option<Paint>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        line: Option<Paint>,
        #[serde(default = "one")]
        width: f32,
    },
    Text {
        text: String,
        at: [f32; 2],
        size: f32,
        fill: Paint,
        #[serde(default)]
        align: Align,
    },
    /// A picture of the package. `file` is an address on this service (from a module, the
    /// file's name).
    Picture { file: String, at: [f32; 4] },
}

fn one() -> f32 {
    1.0
}

/// What the pointer does on a drawing area.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TouchKind {
    Down,
    Move,
    Up,
}

/// A click or drag on a drawing area, in its own units.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Touch {
    pub area: String,
    pub what: TouchKind,
    pub x: f32,
    pub y: f32,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn items_and_shapes_read_as_written() {
        let items = json!([
            { "show": "option", "key": "speed" },
            { "show": "reading", "of": "water", "as": "graph" },
            { "show": "area", "id": "wave", "label": "Wave", "width": 320, "height": 80, "fps": 10 }
        ]);
        let read: Vec<Item> = serde_json::from_value(items.clone()).unwrap();
        assert_eq!(serde_json::to_value(&read).unwrap(), items);
        assert!(serde_json::from_value::<Item>(json!({ "show": "option", "key": "a", "html": "<b>" })).is_err());
        assert!(serde_json::from_value::<Item>(json!({ "show": "page", "url": "https://example.com" })).is_err());
        let s: Shape = serde_json::from_value(json!({ "is": "rect", "at": [0, 0, 4, 2], "fill": "accent" })).unwrap();
        assert_eq!(serde_json::to_value(&s).unwrap()["fill"], "accent");
        let s: Shape = serde_json::from_value(json!({ "is": "circle", "at": [1, 1, 1], "line": "#FF8000" })).unwrap();
        assert_eq!(serde_json::to_value(&s).unwrap()["line"], "#ff8000");
        for bad in ["red", "#ff80", "url(x)", "#gg0000", ""] {
            assert!(serde_json::from_value::<Shape>(json!({ "is": "circle", "at": [1, 1, 1], "fill": bad })).is_err(), "{bad}");
        }
    }
}
