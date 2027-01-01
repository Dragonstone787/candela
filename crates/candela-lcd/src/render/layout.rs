//! The dashboard layout: plain serde JSON, so the website can edit it.
//!
//! Coordinates are fractions: `x` of the width, `y` of the height. Sizes (font
//! sizes, radii, thicknesses) are fractions of the shorter side, so one layout fits
//! every square or round screen. Angles are degrees clockwise from 12 o'clock.
//! Values are bound by signal name (`"cpu.temp"`, `"wireview.power"`, `"wt.speed"`).
//!
//! ```json
//! { "name": "Example", "background": { "type": "solid", "color": "#0b0f17" },
//!   "elements": [
//!     { "type": "ring", "value": "cpu.temp", "min": 20, "max": 95,
//!       "center": [0.5, 0.5], "radius": 0.42, "thickness": 0.06,
//!       "colors": [{ "pos": 0, "color": "#2fd1ff" }, { "pos": 1, "color": "#ff3b6b" }],
//!       "gradient": true },
//!     { "type": "value", "value": "cpu.temp", "pos": [0.5, 0.5], "size": 0.2,
//!       "unit": "°", "label": "CPU" } ] }
//! ```

use crate::device::LcdShape;
use crate::frame::Fit;
use crate::render::text::{Align, Font, FontStyle};
use crate::render::time::is_time_name;
use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// An 8-bit sRGB colour with alpha. Serialises as `"#rrggbb"` or `"#rrggbbaa"`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgba8 {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Rgba8 {
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    pub const WHITE: Rgba8 = Rgba8::rgb(255, 255, 255);

    pub fn from_hex(s: &str) -> Option<Self> {
        let s = s.trim();
        let s = s.strip_prefix('#').unwrap_or(s);
        if !(s.len() == 6 || s.len() == 8) || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let byte = |i: usize| u8::from_str_radix(&s[i..i + 2], 16).ok();
        Some(Self {
            r: byte(0)?,
            g: byte(2)?,
            b: byte(4)?,
            a: if s.len() == 8 { byte(6)? } else { 255 },
        })
    }

    pub fn to_hex(self) -> String {
        if self.a == 255 {
            format!("#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
        } else {
            format!("#{:02x}{:02x}{:02x}{:02x}", self.r, self.g, self.b, self.a)
        }
    }

    /// Linear interpolation in sRGB.
    pub fn lerp(self, o: Rgba8, t: f32) -> Rgba8 {
        let t = t.clamp(0.0, 1.0);
        let m = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t).round() as u8;
        Rgba8 {
            r: m(self.r, o.r),
            g: m(self.g, o.g),
            b: m(self.b, o.b),
            a: m(self.a, o.a),
        }
    }

    pub fn to_skia(self) -> tiny_skia::Color {
        tiny_skia::Color::from_rgba8(self.r, self.g, self.b, self.a)
    }
}

impl Serialize for Rgba8 {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.to_hex())
    }
}

impl<'de> Deserialize<'de> for Rgba8 {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        Rgba8::from_hex(&s).ok_or_else(|| {
            D::Error::custom(format!("invalid colour {s:?}, expected \"#rrggbb\" or \"#rrggbbaa\""))
        })
    }
}

/// One of a theme's colours, named in a layout in place of `"#rrggbb"`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// Gauges, bars and graphs.
    Accent,
    /// The far end of a gauge's or bar's colours.
    Secondary,
    /// Numbers and text.
    Text,
    /// Labels beside them.
    Label,
    /// Behind everything.
    Background,
    /// Where the background's gradients end: darker on a dark theme, a little
    /// deeper on a light one.
    BackgroundEnd,
    /// A reading that is fine (colour by value).
    Good,
    /// A reading getting high.
    Warn,
    /// A reading too high.
    Critical,
}

impl Role {
    pub const ALL: [Role; 9] = [
        Role::Accent,
        Role::Secondary,
        Role::Text,
        Role::Label,
        Role::Background,
        Role::BackgroundEnd,
        Role::Good,
        Role::Warn,
        Role::Critical,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Role::Accent => "accent",
            Role::Secondary => "secondary",
            Role::Text => "text",
            Role::Label => "label",
            Role::Background => "background",
            Role::BackgroundEnd => "background_end",
            Role::Good => "good",
            Role::Warn => "warn",
            Role::Critical => "critical",
        }
    }
}

/// A colour of a layout: a fixed one (`"#rrggbb"`, `"#rrggbbaa"`) or one of the
/// layout's theme (`"accent"`, see [`Role`]), which changes with the theme, also
/// see-through (`"accent/20"`: at 20 % opacity).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Color {
    Fixed(Rgba8),
    Theme(Role),
    /// A theme colour at an opacity in percent (0 to 100).
    Faded(Role, u8),
}

/// A colour at `percent` opacity (of its own).
fn faded(c: Rgba8, percent: u8) -> Rgba8 {
    Rgba8 { a: (f32::from(c.a) * f32::from(percent.min(100)) / 100.0).round() as u8, ..c }
}

impl Color {
    /// The colour itself; a theme's colour as the default theme has it (a layout
    /// is drawn [`Layout::resolved`], where every colour is fixed).
    pub fn rgba(self) -> Rgba8 {
        match self {
            Color::Fixed(c) => c,
            Color::Theme(role) => Theme::default().color(role),
            Color::Faded(role, percent) => faded(Theme::default().color(role), percent),
        }
    }

    /// The colour in `theme`.
    pub fn in_theme(self, theme: &Theme) -> Rgba8 {
        match self {
            Color::Fixed(c) => c,
            Color::Theme(role) => theme.color(role),
            Color::Faded(role, percent) => faded(theme.color(role), percent),
        }
    }

    pub fn to_skia(self) -> tiny_skia::Color {
        self.rgba().to_skia()
    }
}

impl From<Rgba8> for Color {
    fn from(c: Rgba8) -> Self {
        Color::Fixed(c)
    }
}

impl Serialize for Color {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Color::Fixed(c) => c.serialize(s),
            Color::Theme(role) => s.serialize_str(role.name()),
            Color::Faded(role, percent) => s.serialize_str(&format!("{}/{percent}", role.name())),
        }
    }
}

impl<'de> Deserialize<'de> for Color {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        if let Some(c) = Rgba8::from_hex(&s) {
            return Ok(Color::Fixed(c));
        }
        let (name, percent) = match s.trim().split_once('/') {
            Some((name, p)) => (name.trim(), Some(p.trim().parse::<u8>().ok().filter(|p| *p <= 100))),
            None => (s.trim(), None),
        };
        let role = Role::ALL.into_iter().find(|r| r.name() == name);
        match (role, percent) {
            (Some(role), None) => Ok(Color::Theme(role)),
            (Some(role), Some(Some(p))) => Ok(Color::Faded(role, p)),
            _ => Err(D::Error::custom(format!(
                "invalid colour {s:?}, expected \"#rrggbb\", \"#rrggbbaa\" or a theme colour (accent, secondary, text, label, background, background_end, good, warn, critical; \"accent/20\" at 20 % opacity)"
            ))),
        }
    }
}

/// How a theme draws corners: of bars, boxes and the ends of gauges.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Corners {
    /// As each element says (bars and gauges have round ends).
    #[default]
    Round,
    /// Slightly rounded bars and boxes, gauges with flat ends.
    Soft,
    /// Square everywhere.
    Square,
}

/// A layout's colours, font and corners. Colours an element leaves unset, or
/// names (`"accent"`), come from it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Theme {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(default = "d_accent")]
    pub accent: Rgba8,
    #[serde(default = "d_secondary")]
    pub secondary: Rgba8,
    #[serde(default = "d_text_color")]
    pub text: Rgba8,
    #[serde(default = "d_label")]
    pub label: Rgba8,
    #[serde(default = "d_background")]
    pub background: Rgba8,
    /// Unset: the background at 47 % over black, where the gradients of the
    /// built-in layouts always ended.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background_end: Option<Rgba8>,
    /// Colours for readings by value (see [`Threshold`]): fine, getting high, too high.
    #[serde(default = "d_good")]
    pub good: Rgba8,
    #[serde(default = "d_warn")]
    pub warn: Rgba8,
    #[serde(default = "d_critical")]
    pub critical: Rgba8,
    #[serde(default)]
    pub font: FontStyle,
    #[serde(default)]
    pub corners: Corners,
}

fn d_accent() -> Rgba8 {
    Rgba8::rgb(0x2f, 0xd1, 0xff)
}
fn d_secondary() -> Rgba8 {
    Rgba8::rgb(0x8a, 0x5c, 0xff)
}
fn d_text_color() -> Rgba8 {
    Rgba8::WHITE
}
fn d_label() -> Rgba8 {
    Rgba8::rgb(0x8f, 0xa3, 0xc0)
}
fn d_background() -> Rgba8 {
    Rgba8::rgb(0x0b, 0x0f, 0x17)
}
fn d_good() -> Rgba8 {
    Rgba8::rgb(0x2e, 0xe6, 0xa6)
}
fn d_warn() -> Rgba8 {
    Rgba8::rgb(0xff, 0xd2, 0x3f)
}
fn d_critical() -> Rgba8 {
    Rgba8::rgb(0xff, 0x3b, 0x6b)
}

/// The background at 47 % over black.
fn background_end_of(c: Rgba8) -> Rgba8 {
    let f = |v: u8| (f32::from(v) * 0.47).round() as u8;
    Rgba8 { r: f(c.r), g: f(c.g), b: f(c.b), a: c.a }
}

/// The colours of a layout without a theme: the ones Candela always drew.
impl Default for Theme {
    fn default() -> Self {
        Self {
            name: String::new(),
            accent: d_accent(),
            secondary: d_secondary(),
            text: d_text_color(),
            label: d_label(),
            background: d_background(),
            background_end: Some(background_end_of(d_background())),
            good: d_good(),
            warn: d_warn(),
            critical: d_critical(),
            font: FontStyle::default(),
            corners: Corners::default(),
        }
    }
}

impl Theme {
    pub fn color(&self, role: Role) -> Rgba8 {
        match role {
            Role::Accent => self.accent,
            Role::Secondary => self.secondary,
            Role::Text => self.text,
            Role::Label => self.label,
            Role::Background => self.background,
            Role::BackgroundEnd => self.background_end.unwrap_or_else(|| background_end_of(self.background)),
            Role::Good => self.good,
            Role::Warn => self.warn,
            Role::Critical => self.critical,
        }
    }
}

/// The lighting's colours as a layout is drawn in them ([`Layout::resolved_lit`]):
/// made readable on its background already, and how much of them shows (0: the
/// layout's own colours, 1: the lighting's).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LitColours {
    pub accent: Rgba8,
    pub secondary: Rgba8,
    pub amount: f32,
}

/// Over which programs a group of elements shows, as the on-screen display's
/// groups say it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum When {
    #[default]
    Always,
    /// Only while one of the programs listed runs.
    Only,
    /// Except while one of them runs.
    Except,
}

/// Elements that belong together (their `group`): moved together in the editor,
/// hidden together, and shown only while certain programs run, or not then.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Group {
    pub name: String,
    /// Not shown at all.
    #[serde(default, skip_serializing_if = "is_false")]
    pub hidden: bool,
    #[serde(default)]
    pub when: When,
    /// Program names, such as `"cs2.exe"` (case and `.exe` don't matter).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub programs: Vec<String>,
}

fn is_false(b: &bool) -> bool {
    !*b
}

fn is_default<T: Default + PartialEq>(v: &T) -> bool {
    *v == T::default()
}

impl Group {
    /// Whether its elements show, `runs` saying whether a program runs.
    pub fn shows(&self, runs: &dyn Fn(&str) -> bool) -> bool {
        if self.hidden {
            return false;
        }
        let named = || self.programs.iter().any(|p| runs(p));
        match self.when {
            When::Always => true,
            When::Only => named(),
            When::Except => !named(),
        }
    }
}

/// Most groups in a layout, and programs in a group's list.
pub const MAX_GROUPS: usize = 32;
pub const MAX_PROGRAMS: usize = 64;

/// A colour at a position `pos` (0..=1) of a gradient or value range.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Stop {
    pub pos: f32,
    pub color: Color,
}

/// The colour at fraction `t` of `stops` (sorted by position), or `fallback`.
pub fn color_at(stops: &[Stop], t: f32, fallback: Rgba8) -> Rgba8 {
    let Some(first) = stops.first() else {
        return fallback;
    };
    if t <= first.pos {
        return first.color.rgba();
    }
    for w in stops.windows(2) {
        if t <= w[1].pos {
            let span = (w[1].pos - w[0].pos).max(1e-6);
            return w[0].color.rgba().lerp(w[1].color.rgba(), (t - w[0].pos) / span);
        }
    }
    stops.last().map_or(fallback, |s| s.color.rgba())
}

/// A colour by value: from `above` up (strictly above), the element takes
/// `color` in place of its own. With several, the highest one passed wins.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Threshold {
    pub above: f32,
    pub color: Color,
}

/// Most thresholds an element has.
pub const MAX_THRESHOLDS: usize = 8;

/// The colour of the highest threshold `v` is above, if any.
pub fn threshold_color(rules: &[Threshold], v: Option<f64>) -> Option<Color> {
    let v = v.filter(|v| v.is_finite())? as f32;
    rules
        .iter()
        .filter(|r| v > r.above)
        .max_by(|a, b| a.above.total_cmp(&b.above))
        .map(|r| r.color)
}

/// A box behind a number or text: filled, maybe outlined, with rounded corners,
/// reaching `padding` past the words on every side.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Plate {
    #[serde(default = "d_plate")]
    pub color: Color,
    /// Corner radius, fraction of the shorter side.
    #[serde(default)]
    pub corner: f32,
    /// Fraction of the shorter side.
    #[serde(default = "d_padding")]
    pub padding: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub border: Option<Color>,
    #[serde(default = "d_line")]
    pub border_width: f32,
}

fn d_plate() -> Color {
    Color::Faded(Role::Text, 8)
}
fn d_padding() -> f32 {
    0.02
}

/// A copy of the words drawn behind them, moved by `offset` (fractions of the
/// shorter side, right and down).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Shadow {
    #[serde(default = "d_shadow")]
    pub color: Color,
    #[serde(default = "d_offset")]
    pub offset: [f32; 2],
}

fn d_shadow() -> Color {
    Color::Fixed(Rgba8 { r: 0, g: 0, b: 0, a: 160 })
}
fn d_offset() -> [f32; 2] {
    [0.006, 0.006]
}

fn d_true() -> bool {
    true
}
fn d_smoothing() -> u32 {
    250
}
fn d_max() -> f32 {
    100.0
}
fn d_start() -> f32 {
    -135.0
}
fn d_sweep() -> f32 {
    270.0
}
fn d_track() -> Color {
    Color::Fixed(Rgba8 {
        r: 255,
        g: 255,
        b: 255,
        a: 24,
    })
}
fn d_text() -> Color {
    Color::Theme(Role::Text)
}
fn d_one() -> f32 {
    1.0
}
fn d_samples() -> u32 {
    60
}
fn d_interval() -> u32 {
    1000
}
fn d_line() -> f32 {
    0.008
}
fn d_hand() -> f32 {
    0.02
}
fn d_spread() -> f32 {
    0.04
}
fn d_count() -> u32 {
    48
}
fn d_dot() -> f32 {
    0.008
}
fn d_speed() -> f32 {
    24.0
}

/// What fills the screen behind the elements.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Background {
    Solid {
        color: Color,
    },
    /// `angle`: direction in degrees as in CSS `linear-gradient`: 0 points up, 90 right,
    /// 180 (the default) down.
    LinearGradient {
        stops: Vec<Stop>,
        #[serde(default = "d_angle")]
        angle: f32,
    },
    RadialGradient {
        stops: Vec<Stop>,
        #[serde(default = "d_center")]
        center: [f32; 2],
        /// Fraction of the shorter side.
        #[serde(default = "d_half")]
        radius: f32,
    },
    /// A picture supplied with [`crate::render::Renderer::insert_image`], darkened by `dim`.
    Image {
        image: String,
        #[serde(default)]
        fit: Fit,
        #[serde(default)]
        dim: f32,
    },
}

fn d_angle() -> f32 {
    180.0
}
fn is_d_angle(a: &f32) -> bool {
    *a == d_angle()
}
fn d_center() -> [f32; 2] {
    [0.5, 0.5]
}
fn d_half() -> f32 {
    0.5
}

impl Default for Background {
    fn default() -> Self {
        Background::Solid {
            color: Color::Fixed(Rgba8::rgb(0, 0, 0)),
        }
    }
}

/// Where a picture of a fixed shape sits in its rectangle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    Top,
    #[default]
    Middle,
    Bottom,
}

impl ImageElement {
    /// The box the picture fills, in pixels, given `rect` in pixels.
    pub fn shaped(&self, (x, y, w, h): (f32, f32, f32, f32)) -> (f32, f32, f32, f32) {
        let Some(a) = self.aspect.filter(|a| a.is_finite() && *a > 0.0) else {
            return (x, y, w, h);
        };
        if h <= 0.0 || w / h > a {
            let bw = h * a;
            (x + (w - bw) / 2.0, y, bw, h)
        } else {
            let bh = w / a;
            let free = h - bh;
            let dy = match self.place {
                Place::Top => 0.0,
                Place::Middle => free / 2.0,
                Place::Bottom => free,
            };
            (x, y + dy, w, bh)
        }
    }
}

/// Where a value's label goes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LabelPos {
    #[default]
    Above,
    Below,
}

/// An arc or ring gauge (suits round screens).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Ring {
    pub value: String,
    #[serde(default)]
    pub min: f32,
    #[serde(default = "d_max")]
    pub max: f32,
    pub center: [f32; 2],
    /// Radius to the middle of the stroke.
    pub radius: f32,
    pub thickness: f32,
    #[serde(default = "d_start")]
    pub start_angle: f32,
    /// 360 draws a full ring.
    #[serde(default = "d_sweep")]
    pub sweep: f32,
    #[serde(default = "d_track")]
    pub track: Color,
    /// One colour, or a range: with `gradient` the colours run along the arc,
    /// otherwise the whole arc takes the colour at the current value.
    #[serde(default)]
    pub colors: Vec<Stop>,
    #[serde(default)]
    pub gradient: bool,
    #[serde(default = "d_true")]
    pub round_caps: bool,
    /// Colours by value, over `colors`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub thresholds: Vec<Threshold>,
    /// The [`Group`] it belongs to, by name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
}

/// A horizontal or vertical bar.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Bar {
    pub value: String,
    #[serde(default)]
    pub min: f32,
    #[serde(default = "d_max")]
    pub max: f32,
    /// `[x, y, width, height]`.
    pub rect: [f32; 4],
    #[serde(default = "d_track")]
    pub track: Color,
    #[serde(default)]
    pub colors: Vec<Stop>,
    #[serde(default)]
    pub gradient: bool,
    /// Fills bottom to top instead of left to right.
    #[serde(default)]
    pub vertical: bool,
    /// Corner rounding, 0 (square) to 1 (fully round ends).
    #[serde(default = "d_one")]
    pub rounding: f32,
    /// Colours by value, over `colors`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub thresholds: Vec<Threshold>,
    /// The [`Group`] it belongs to, by name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
}

/// A big number with optional unit and label.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ValueText {
    pub value: String,
    /// Centre of the digits (cap height) for `align: center`.
    pub pos: [f32; 2],
    pub size: f32,
    #[serde(default)]
    pub decimals: u8,
    /// Multiplier applied before display (e.g. `0.001` for kHz to MHz).
    #[serde(default = "d_one")]
    pub scale: f32,
    #[serde(default)]
    pub unit: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub label_pos: LabelPos,
    #[serde(default = "d_text")]
    pub color: Color,
    #[serde(default)]
    pub label_color: Option<Color>,
    /// Optional colour by value, over `min..max`.
    #[serde(default)]
    pub colors: Vec<Stop>,
    #[serde(default)]
    pub min: f32,
    #[serde(default = "d_max")]
    pub max: f32,
    #[serde(default)]
    pub align: Align,
    /// Shrinks the number, its unit and label to fit this fraction of the width:
    /// for screens narrower than the layout was drawn for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_width: Option<f32>,
    /// Words before and after the number, in the number's size and colour
    /// (`"x"` in `"x2.5"`).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub prefix: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub suffix: String,
    /// The gap before the unit, a fraction of the number's size; unset: a
    /// little, less for a degree sign.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit_gap: Option<f32>,
    /// Colours by value, over `color` and `colors`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub thresholds: Vec<Threshold>,
    /// The font as drawn for this element; unset: the theme's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font: Option<FontStyle>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plate: Option<Plate>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shadow: Option<Shadow>,
    /// The [`Group`] it belongs to, by name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
}

/// Text with `{signal}` or `{signal:decimals}` placeholders.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Text {
    pub text: String,
    pub pos: [f32; 2],
    pub size: f32,
    #[serde(default = "d_text")]
    pub color: Color,
    #[serde(default)]
    pub align: Align,
    /// Shrinks the text to fit this fraction of the width.
    #[serde(default)]
    pub max_width: Option<f32>,
    /// Shown instead when none of the fields has a value: no song playing, a
    /// sensor this PC doesn't have.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fallback: Option<String>,
    /// The font as drawn for this element; unset: the theme's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font: Option<FontStyle>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plate: Option<Plate>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shadow: Option<Shadow>,
    /// The [`Group`] it belongs to, by name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
}

/// A small history graph.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sparkline {
    pub value: String,
    pub rect: [f32; 4],
    /// Fixed range; automatic from the visible history when absent.
    #[serde(default)]
    pub min: Option<f32>,
    #[serde(default)]
    pub max: Option<f32>,
    /// The least an automatic range spans, so that noise stays small; unset: 5 for
    /// a temperature, 10 for a percentage, a tenth of the value otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_span: Option<f32>,
    #[serde(default = "d_samples")]
    pub samples: u32,
    #[serde(default = "d_interval")]
    pub interval_ms: u32,
    #[serde(default = "d_text")]
    pub color: Color,
    /// Area under the line, fading out downwards.
    #[serde(default)]
    pub fill: Option<Color>,
    #[serde(default = "d_line")]
    pub line_width: f32,
    /// Line colours by the latest value, over `color`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub thresholds: Vec<Threshold>,
    /// The [`Group`] it belongs to, by name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
}

/// A decorative circle.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CircleShape {
    pub center: [f32; 2],
    pub radius: f32,
    #[serde(default)]
    pub fill: Option<Color>,
    #[serde(default)]
    pub stroke: Option<Color>,
    #[serde(default = "d_line")]
    pub stroke_width: f32,
    /// The [`Group`] it belongs to, by name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
}

/// A decorative (rounded) rectangle.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RectShape {
    pub rect: [f32; 4],
    #[serde(default)]
    pub fill: Option<Color>,
    /// A gradient in place of `fill`, across the rectangle along `angle`: a soft
    /// shade that keeps text readable over any picture.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stops: Vec<Stop>,
    /// The gradient's direction as in CSS `linear-gradient`: 0 points up, 90
    /// right, 180 (the default) down.
    #[serde(default = "d_angle", skip_serializing_if = "is_d_angle")]
    pub angle: f32,
    #[serde(default)]
    pub stroke: Option<Color>,
    #[serde(default = "d_line")]
    pub stroke_width: f32,
    /// Corner radius, fraction of the shorter side.
    #[serde(default)]
    pub corner: f32,
    /// The [`Group`] it belongs to, by name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
}

/// The hands of an analog clock showing the local time
/// ([`crate::render::Values::local_time`]; no hands without one), with marks for the
/// minutes and hours around the face.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ClockHands {
    pub center: [f32; 2],
    /// The face's radius, to the outer end of the marks.
    pub radius: f32,
    /// The minute hand's width; the hour hand is wider, the second hand thinner.
    #[serde(default = "d_hand")]
    pub width: f32,
    /// The hour and minute hands.
    #[serde(default = "d_text")]
    pub color: Color,
    /// The second hand; without a colour there is none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub second_color: Option<Color>,
    /// The marks around the face; without a colour there are none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ticks: Option<Color>,
    /// The [`Group`] it belongs to, by name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
}

/// Dots circling a centre in a band around `radius`, each at its own pace, size
/// and brightness, twinkling. Bound to a `value` they circle faster as it rises
/// (a fifth of `speed` at `min`, all of it at `max`) and all take the colour of
/// the value in `colors`; unbound, each keeps a colour of its own from `colors`.
/// They move in every frame, so a screen showing them is drawn at its full frame
/// rate.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Particles {
    pub center: [f32; 2],
    /// The middle of the band they circle in.
    pub radius: f32,
    /// How far they stray inside and outside `radius`.
    #[serde(default = "d_spread")]
    pub spread: f32,
    /// How many: 1 to [`MAX_PARTICLES`].
    #[serde(default = "d_count")]
    pub count: u32,
    /// The radius of the largest dot; most are smaller.
    #[serde(default = "d_dot")]
    pub size: f32,
    /// Degrees a second, clockwise (negative: anticlockwise).
    #[serde(default = "d_speed")]
    pub speed: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    #[serde(default)]
    pub min: f32,
    #[serde(default = "d_max")]
    pub max: f32,
    #[serde(default)]
    pub colors: Vec<Stop>,
    /// A soft glow around each dot.
    #[serde(default = "d_true")]
    pub glow: bool,
    /// The [`Group`] it belongs to, by name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
}

/// The most dots a [`Particles`] element draws.
pub const MAX_PARTICLES: u32 = 200;

/// A picture supplied with [`crate::render::Renderer::insert_image`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ImageElement {
    pub image: String,
    pub rect: [f32; 4],
    #[serde(default)]
    pub fit: Fit,
    #[serde(default = "d_one")]
    pub opacity: f32,
    /// Width over height: the picture fills the largest box of this shape inside
    /// `rect` (an album cover stays square on any screen); unset: all of `rect`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aspect: Option<f32>,
    /// Where that box sits in `rect` when there is room above and below it; across,
    /// it is always in the middle.
    #[serde(default, skip_serializing_if = "is_default")]
    pub place: Place,
    /// The [`Group`] it belongs to, by name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
}

/// One thing drawn on the dashboard, in order (later elements draw on top).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Element {
    Ring(Ring),
    Bar(Bar),
    Value(ValueText),
    Text(Text),
    Sparkline(Sparkline),
    Circle(CircleShape),
    Rect(RectShape),
    Image(ImageElement),
    Clock(ClockHands),
    Particles(Particles),
}

impl Element {
    /// The [`Group`] it belongs to, by name.
    pub fn group(&self) -> Option<&str> {
        match self {
            Element::Ring(x) => x.group.as_deref(),
            Element::Bar(x) => x.group.as_deref(),
            Element::Value(x) => x.group.as_deref(),
            Element::Text(x) => x.group.as_deref(),
            Element::Sparkline(x) => x.group.as_deref(),
            Element::Circle(x) => x.group.as_deref(),
            Element::Rect(x) => x.group.as_deref(),
            Element::Image(x) => x.group.as_deref(),
            Element::Clock(x) => x.group.as_deref(),
            Element::Particles(x) => x.group.as_deref(),
        }
    }

    /// Every colour of the element, to fill in from a theme.
    fn colors_mut(&mut self) -> Vec<&mut Color> {
        fn stops(s: &mut [Stop]) -> Vec<&mut Color> {
            s.iter_mut().map(|s| &mut s.color).collect()
        }
        fn rules(s: &mut [Threshold]) -> Vec<&mut Color> {
            s.iter_mut().map(|s| &mut s.color).collect()
        }
        fn looks<'a>(plate: &'a mut Option<Plate>, shadow: &'a mut Option<Shadow>) -> Vec<&'a mut Color> {
            let mut out = Vec::new();
            if let Some(p) = plate {
                out.push(&mut p.color);
                out.extend(p.border.as_mut());
            }
            out.extend(shadow.as_mut().map(|s| &mut s.color));
            out
        }
        match self {
            Element::Ring(r) => [&mut r.track].into_iter().chain(stops(&mut r.colors)).chain(rules(&mut r.thresholds)).collect(),
            Element::Bar(b) => [&mut b.track].into_iter().chain(stops(&mut b.colors)).chain(rules(&mut b.thresholds)).collect(),
            Element::Value(v) => [&mut v.color]
                .into_iter()
                .chain(v.label_color.as_mut())
                .chain(stops(&mut v.colors))
                .chain(rules(&mut v.thresholds))
                .chain(looks(&mut v.plate, &mut v.shadow))
                .collect(),
            Element::Text(t) => [&mut t.color].into_iter().chain(looks(&mut t.plate, &mut t.shadow)).collect(),
            Element::Sparkline(s) => [&mut s.color].into_iter().chain(s.fill.as_mut()).chain(rules(&mut s.thresholds)).collect(),
            Element::Circle(c) => c.fill.as_mut().into_iter().chain(c.stroke.as_mut()).collect(),
            Element::Rect(r) => r.fill.as_mut().into_iter().chain(r.stroke.as_mut()).chain(stops(&mut r.stops)).collect(),
            Element::Clock(c) => [&mut c.color].into_iter().chain(c.second_color.as_mut()).chain(c.ticks.as_mut()).collect(),
            Element::Particles(p) => stops(&mut p.colors),
            Element::Image(_) => Vec::new(),
        }
    }

    /// The signal a ring, bar, value or sparkline is bound to.
    fn bound(&self) -> Option<&str> {
        match self {
            Element::Ring(r) => Some(&r.value),
            Element::Bar(b) => Some(&b.value),
            Element::Value(v) => Some(&v.value),
            Element::Sparkline(s) => Some(&s.value),
            Element::Particles(p) => p.value.as_deref(),
            _ => None,
        }
    }

    fn bound_mut(&mut self) -> Option<&mut String> {
        match self {
            Element::Ring(r) => Some(&mut r.value),
            Element::Bar(b) => Some(&mut b.value),
            Element::Value(v) => Some(&mut v.value),
            Element::Sparkline(s) => Some(&mut s.value),
            Element::Particles(p) => p.value.as_mut(),
            _ => None,
        }
    }

    /// The lowest and highest value a gauge, bar or number goes to, by its settings.
    fn scale_of(&self) -> Option<(&str, f32, f32)> {
        match self {
            Element::Ring(r) => Some((&r.value, r.min, r.max)),
            Element::Bar(b) => Some((&b.value, b.min, b.max)),
            Element::Particles(p) => p.value.as_deref().map(|v| (v, p.min, p.max)),
            _ => None,
        }
    }

    /// The signals this element reads (date and time fields are not signals).
    pub fn bindings(&self) -> Vec<String> {
        match self {
            Element::Text(t) => crate::render::template_bindings(&t.text),
            _ => self
                .bound()
                .filter(|name| !is_time_name(name))
                .map(String::from)
                .into_iter()
                .collect(),
        }
    }

    /// Whether the element shows the date or time: a clock, a `{time}` field, or
    /// a gauge bound to a clock value (`time.second`).
    pub fn uses_time(&self) -> bool {
        match self {
            Element::Clock(_) => true,
            Element::Text(t) => crate::render::template_uses_time(&t.text),
            _ => self.bound().is_some_and(is_time_name),
        }
    }

    /// Whether the element changes from frame to frame whatever the values:
    /// particles.
    pub fn moves(&self) -> bool {
        matches!(self, Element::Particles(_))
    }

    /// Whether the element looks the same every frame.
    pub fn is_static(&self) -> bool {
        self.bindings().is_empty() && !self.uses_time() && !self.moves()
    }

    /// Bounding box `[x0, y0, x1, y1]` in fractions of width/height, given the
    /// shorter side as fractions of width (`ux`) and height (`uy`). Text is measured
    /// with wide sample values (see [`Widest`]).
    pub(crate) fn bounds(&self, ux: f32, uy: f32, font: &Font) -> [f32; 4] {
        let around = |c: [f32; 2], r: f32| [c[0] - r * ux, c[1] - r * uy, c[0] + r * ux, c[1] + r * uy];
        let rect = |r: [f32; 4]| [r[0], r[1], r[0] + r[2], r[1] + r[3]];
        // Horizontal extent of a block `w` wide (short-side units) anchored at `x`.
        let span = |x: f32, w: f32, align: Align| match align {
            Align::Left => (x, x + w * ux),
            Align::Center => (x - w * ux / 2.0, x + w * ux / 2.0),
            Align::Right => (x - w * ux, x),
        };
        match self {
            Element::Ring(r) => around(r.center, r.radius + r.thickness / 2.0),
            Element::Bar(b) => rect(b.rect),
            Element::Sparkline(s) => rect(s.rect),
            Element::Rect(r) => rect(r.rect),
            Element::Image(i) => rect(i.rect),
            Element::Circle(c) => around(c.center, c.radius),
            Element::Clock(c) => around(c.center, c.radius),
            Element::Particles(p) => around(p.center, p.radius + p.spread + p.size * GLOW),
            Element::Value(v) => {
                let digits = Widest::digits(&v.value);
                let sample = if v.decimals > 0 {
                    format!("{}{digits}.{}{}", v.prefix, "8".repeat(v.decimals as usize), v.suffix)
                } else {
                    format!("{}{digits}{}", v.prefix, v.suffix)
                };
                let k = styled(font, v.font);
                let mut w = font.measure(&sample, v.size, true) * k;
                if !v.unit.is_empty() {
                    let (unit_size, gap) = crate::render::unit_size(&v.unit, v.size, v.unit_gap);
                    w += gap + font.measure(&v.unit, unit_size, false) * k;
                }
                let mut w = w.max(font.measure(&v.label, v.size * 0.3, false) * k);
                if let Some(max) = v.max_width {
                    w = w.min(max / ux);
                }
                let cap = font.cap_height(v.size);
                let label = if v.label.is_empty() {
                    0.0
                } else {
                    v.size * 0.16 + font.cap_height(v.size * 0.3)
                };
                let (up, down) = match v.label_pos {
                    LabelPos::Above => (cap / 2.0 + label, cap / 2.0),
                    LabelPos::Below => (cap / 2.0, cap / 2.0 + label),
                };
                let (x0, x1) = span(v.pos[0], w, v.align);
                padded([x0, v.pos[1] - up * uy, x1, v.pos[1] + down * uy], v.plate.as_ref(), ux, uy)
            }
            Element::Text(t) => {
                let sample = crate::render::format_template(&t.text, &Widest);
                let k = styled(font, t.font);
                let mut w = font.measure(&sample, t.size, true) * k;
                if let Some(f) = &t.fallback {
                    w = w.max(font.measure(f, t.size, false) * k);
                }
                if let Some(max) = t.max_width {
                    w = w.min(max / ux);
                }
                let h = font.cap_height(t.size) / 2.0;
                let (x0, x1) = span(t.pos[0], w, t.align);
                padded([x0, t.pos[1] - h * uy, x1, t.pos[1] + h * uy], t.plate.as_ref(), ux, uy)
            }
        }
    }
}

/// How much wider an element's own font draws than `font`'s.
fn styled(font: &Font, own: Option<FontStyle>) -> f32 {
    own.map_or(1.0, |f| f.width() / font.style().width())
}

/// A box grown by a plate's padding (and half its border).
fn padded(b: [f32; 4], plate: Option<&Plate>, ux: f32, uy: f32) -> [f32; 4] {
    match plate {
        Some(p) => {
            let pad = p.padding.max(0.0) + p.border.map_or(0.0, |_| p.border_width / 2.0);
            [b[0] - pad * ux, b[1] - pad * uy, b[2] + pad * ux, b[3] + pad * uy]
        }
        None => b,
    }
}

/// How far a particle's glow reaches, in its radius.
pub(crate) const GLOW: f32 = 2.6;

/// Values for measuring text: four digits for clocks and fan or pump speeds, three
/// for every other number, the widest date and time.
struct Widest;

impl Widest {
    fn digits(name: &str) -> &'static str {
        if name.ends_with("clock") || name.ends_with("rpm") { "8888" } else { "888" }
    }
}

impl crate::render::Values for Widest {
    fn value(&self, name: &str) -> Option<f64> {
        Widest::digits(name).parse().ok()
    }

    fn local_time(&self) -> Option<crate::render::LocalTime> {
        Some(crate::render::LocalTime::WIDEST)
    }
}

/// A dashboard.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Layout {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub background: Background,
    /// Blacks out everything outside the visible circle on round screens.
    #[serde(default = "d_true")]
    pub mask_round: bool,
    /// Gauges and bars glide to a new reading over this many milliseconds, then
    /// stand exactly at it (0: they jump).
    #[serde(default = "d_smoothing")]
    pub smoothing_ms: u32,
    #[serde(default)]
    pub elements: Vec<Element>,
    /// The colours, font and corners elements take unless they set their own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theme: Option<Theme>,
    /// Groups of elements, by the name elements give in `group`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<Group>,
}

/// Limits that keep a hostile or broken layout from costing much CPU.
pub const MAX_ELEMENTS: usize = 64;
pub const MAX_TEXT: usize = 200;

impl Layout {
    /// The pictures the layout draws (its `image` background and elements),
    /// without duplicates.
    pub fn image_names(&self) -> Vec<&str> {
        let background = match &self.background {
            Background::Image { image, .. } => Some(image.as_str()),
            _ => None,
        };
        let elements = self.elements.iter().filter_map(|e| match e {
            Element::Image(im) => Some(im.image.as_str()),
            _ => None,
        });
        let mut out: Vec<&str> = Vec::new();
        for name in background.into_iter().chain(elements) {
            if !out.contains(&name) {
                out.push(name);
            }
        }
        out
    }

    /// Whether the layout shows the date or time, which then has to come with the
    /// values ([`crate::render::Values::local_time`]).
    pub fn uses_time(&self) -> bool {
        self.elements.iter().any(Element::uses_time)
    }

    /// Whether the picture changes from frame to frame even with the same values
    /// (particles move).
    pub fn moves(&self) -> bool {
        self.elements.iter().any(Element::moves)
    }

    /// Every signal the layout reads, without duplicates.
    pub fn bindings(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for b in self.elements.iter().flat_map(Element::bindings) {
            if !out.contains(&b) {
                out.push(b);
            }
        }
        out
    }

    /// Has every element bound to the signal `name`, and every field of a text, read
    /// `to(name)` instead, where that gives one.
    pub fn rebind(&mut self, to: impl Fn(&str) -> Option<String>) {
        for e in &mut self.elements {
            if let Element::Text(t) = e {
                if let Some(text) = crate::render::rebind_template(&t.text, &to) {
                    t.text = text;
                }
            } else if let Some(bound) = e.bound_mut()
                && let Some(name) = to(bound)
            {
                *bound = name;
            }
        }
    }

    /// Has the layout draw the picture `to(name)` for `name`, where that gives one.
    pub fn repicture(&mut self, to: impl Fn(&str) -> Option<String>) {
        let background = match &mut self.background {
            Background::Image { image, .. } => Some(image),
            _ => None,
        };
        let elements = self.elements.iter_mut().filter_map(|e| match e {
            Element::Image(im) => Some(&mut im.image),
            _ => None,
        });
        for image in background.into_iter().chain(elements) {
            if let Some(name) = to(image) {
                *image = name;
            }
        }
    }

    /// The scale of each signal a gauge or bar shows, `(signal, lowest, highest)`.
    pub fn scales(&self) -> impl Iterator<Item = (&str, f32, f32)> {
        self.elements.iter().filter_map(Element::scale_of)
    }

    /// The layout as it is drawn: every theme colour (`"accent"`) as the theme
    /// has it, and with a theme, what elements leave unset from it too: a gauge's,
    /// bar's or dots' colours, a value's label colour, the corners. Without a
    /// theme a layout looks as it always did. The same layout gives the same
    /// result, so drawing stays deterministic.
    pub fn resolved(&self) -> Layout {
        self.resolved_in(&self.theme.clone().unwrap_or_default())
    }

    /// The layout as drawn in the colours of the lighting (`lit`, see
    /// [`crate::render::lighting`]): its theme's accent and secondary colour become
    /// the lighting's, as far as `lit.amount` says (0: the layout's own). Rings, bars and
    /// dots that run through the good, warn and critical colours (their `colors`) follow
    /// too, as do those that take the accent without a theme. Where one of those colours
    /// stands for a line of its own, in a graph, its legend's dot and its title, warn
    /// becomes the accent and good the second line's colour
    /// ([`super::lighting::second_line`]), or the accent when it is the only one. Thresholds, numbers and fixed `#rrggbb` colours keep their own. Without
    /// `lit` it is [`Layout::resolved`].
    pub fn resolved_lit(&self, lit: Option<LitColours>) -> Layout {
        let Some(lit) = lit.filter(|l| l.amount > 0.0) else {
            return self.resolved();
        };
        let own = self.theme.clone().unwrap_or_default();
        let k = lit.amount.clamp(0.0, 1.0);
        let theme = Theme {
            accent: own.accent.lerp(lit.accent, k),
            secondary: own.secondary.lerp(lit.secondary, k),
            ..own.clone()
        };
        let mid = lit.accent.lerp(lit.secondary, 0.5);
        let decoration = |role: Role| match role {
            Role::Good => Some(own.good.lerp(lit.accent, k)),
            Role::Warn => Some(own.warn.lerp(mid, k)),
            Role::Critical => Some(own.critical.lerp(lit.secondary, k)),
            _ => None,
        };
        // Good on its own, with nothing in the accent beside it, is the first line itself.
        let second = if self.has_first_line() {
            super::lighting::second_line(lit.accent, lit.secondary, own.text, own.background)
        } else {
            lit.accent
        };
        let line = |role: Role| match role {
            Role::Good => Some(own.good.lerp(second, k)),
            Role::Warn => Some(own.warn.lerp(lit.accent, k)),
            _ => None,
        };
        let follow = |c: &mut Color, to: &dyn Fn(Role) -> Option<Rgba8>| match *c {
            Color::Theme(role) => {
                if let Some(v) = to(role) {
                    *c = Color::Fixed(v);
                }
            }
            Color::Faded(role, percent) => {
                if let Some(v) = to(role) {
                    *c = Color::Fixed(faded(v, percent));
                }
            }
            Color::Fixed(_) => {}
        };
        let themed = self.theme.is_some();
        // Without a theme a gauge without colours takes the accent (as drawn).
        let accent = || vec![Stop { pos: 0.0, color: Color::Theme(Role::Accent) }];
        let mut src = self.clone();
        for e in &mut src.elements {
            let stops = match e {
                Element::Ring(r) => &mut r.colors,
                Element::Bar(b) => &mut b.colors,
                Element::Particles(p) => &mut p.colors,
                Element::Sparkline(s) => {
                    follow(&mut s.color, &line);
                    s.fill.iter_mut().for_each(|c| follow(c, &line));
                    continue;
                }
                Element::Circle(c) => {
                    c.fill.iter_mut().for_each(|c| follow(c, &line));
                    continue;
                }
                Element::Text(t) => {
                    follow(&mut t.color, &line);
                    continue;
                }
                _ => continue,
            };
            if stops.is_empty() && !themed {
                *stops = accent();
            }
            if let [one] = &mut stops[..] {
                follow(&mut one.color, &line);
            } else {
                stops.iter_mut().for_each(|s| follow(&mut s.color, &decoration));
            }
        }
        src.resolved_in(&theme)
    }

    /// Whether something is drawn in the accent, or a line in the warn colour, beside
    /// which a line in the good colour is a second one.
    fn has_first_line(&self) -> bool {
        let role = |c: &Color| match c {
            Color::Theme(r) | Color::Faded(r, _) => Some(*r),
            Color::Fixed(_) => None,
        };
        let first = |c: &Color| matches!(role(c), Some(Role::Accent | Role::Warn));
        self.elements.iter().any(|e| {
            let stops = match e {
                Element::Ring(r) => &r.colors,
                Element::Bar(b) => &b.colors,
                Element::Particles(p) => &p.colors,
                Element::Sparkline(s) => return first(&s.color),
                Element::Circle(c) => return c.fill.as_ref().is_some_and(first),
                Element::Text(t) => return first(&t.color),
                _ => return false,
            };
            match &stops[..] {
                [] => true,
                [one] => first(&one.color),
                all => all.iter().any(|s| role(&s.color) == Some(Role::Accent)),
            }
        })
    }

    /// [`Layout::resolved`] with the colours of `theme`; what elements leave unset
    /// comes from it only when the layout has a theme of its own.
    fn resolved_in(&self, theme: &Theme) -> Layout {
        let mut out = self.clone();
        let theme = theme.clone();
        let fix = |c: &mut Color| *c = Color::Fixed(c.in_theme(&theme));
        match &mut out.background {
            Background::Solid { color } => fix(color),
            Background::LinearGradient { stops, .. } | Background::RadialGradient { stops, .. } => {
                stops.iter_mut().for_each(|s| fix(&mut s.color));
            }
            Background::Image { .. } => {}
        }
        let themed = self.theme.is_some();
        // A gauge without colours of its own runs from the accent to the
        // secondary colour when it is a gradient, else takes the accent.
        let range = |gradient: bool| {
            let stop = |pos: f32, role| Stop { pos, color: Color::Theme(role) };
            if gradient {
                vec![stop(0.0, Role::Accent), stop(1.0, Role::Secondary)]
            } else {
                vec![stop(0.0, Role::Accent)]
            }
        };
        for e in &mut out.elements {
            if themed {
                match e {
                    Element::Ring(r) => {
                        if r.colors.is_empty() {
                            r.colors = range(r.gradient);
                        }
                        if theme.corners != Corners::Round {
                            r.round_caps = false;
                        }
                    }
                    Element::Bar(b) => {
                        if b.colors.is_empty() {
                            b.colors = range(b.gradient);
                        }
                        match theme.corners {
                            Corners::Round => {}
                            Corners::Soft => b.rounding = b.rounding.min(0.35),
                            Corners::Square => b.rounding = 0.0,
                        }
                    }
                    Element::Particles(p) if p.colors.is_empty() => p.colors = range(true),
                    Element::Value(v) if v.label_color.is_none() => v.label_color = Some(Color::Theme(Role::Label)),
                    Element::Rect(r) => match theme.corners {
                        Corners::Round => {}
                        Corners::Soft => r.corner = r.corner.min(0.015),
                        Corners::Square => r.corner = 0.0,
                    },
                    _ => {}
                }
            }
            e.colors_mut().into_iter().for_each(fix);
        }
        out
    }

    /// The layout as shown while the programs `runs` says run: without the
    /// elements of groups that are hidden or whose programs say no. An element
    /// naming a group the layout doesn't have shows.
    pub fn shown(&self, runs: &dyn Fn(&str) -> bool) -> Layout {
        let mut out = self.clone();
        let hide: Vec<&str> = self
            .groups
            .iter()
            .filter(|g| !g.shows(runs))
            .map(|g| g.name.as_str())
            .collect();
        if !hide.is_empty() {
            out.elements.retain(|e| e.group().is_none_or(|g| !hide.contains(&g)));
        }
        out
    }

    /// The programs whose running changes what the layout shows, without duplicates.
    pub fn programs(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for g in self.groups.iter().filter(|g| !g.hidden && g.when != When::Always) {
            for p in &g.programs {
                if !out.contains(p) {
                    out.push(p.clone());
                }
            }
        }
        out
    }

    /// Checks the layout can be drawn safely. Errors name the element.
    pub fn validate(&self) -> Result<(), String> {
        if self.elements.len() > MAX_ELEMENTS {
            return Err(format!("too many elements ({}, at most {MAX_ELEMENTS})", self.elements.len()));
        }
        if self.groups.len() > MAX_GROUPS {
            return Err(format!("too many groups ({}, at most {MAX_GROUPS})", self.groups.len()));
        }
        for g in &self.groups {
            if g.name.len() > MAX_TEXT || g.programs.len() > MAX_PROGRAMS || g.programs.iter().any(|p| p.len() > MAX_TEXT) {
                return Err(format!("group {:?}: name or programs too long", g.name));
            }
        }
        if self.theme.as_ref().is_some_and(|t| t.name.len() > MAX_TEXT) {
            return Err("theme name too long".into());
        }
        if self.elements.iter().any(|e| e.group().is_some_and(|g| g.len() > MAX_TEXT)) {
            return Err("a group name is too long".into());
        }
        let finite = |vals: &[f32]| vals.iter().all(|v| v.is_finite());
        let stops_ok = |s: &[Stop]| s.iter().all(|s| s.pos.is_finite()) && s.len() <= 16;
        let rules_ok = |r: &[Threshold]| r.len() <= MAX_THRESHOLDS && r.iter().all(|r| r.above.is_finite());
        let small = |v: f32| v.is_finite() && (0.0..=1.0).contains(&v);
        let looks_ok = |plate: &Option<Plate>, shadow: &Option<Shadow>| {
            plate.is_none_or(|p| small(p.corner) && small(p.padding) && small(p.border_width))
                && shadow.is_none_or(|s| s.offset.iter().all(|o| o.is_finite() && o.abs() <= 0.2))
        };
        match &self.background {
            Background::LinearGradient { stops, angle } if !stops_ok(stops) || !angle.is_finite() => {
                return Err("background gradient is invalid".into());
            }
            Background::RadialGradient { stops, center, radius }
                if !stops_ok(stops) || !finite(center) || !(*radius > 0.0 && radius.is_finite()) =>
            {
                return Err("background gradient is invalid".into());
            }
            Background::Image { dim, .. } if !(0.0..=1.0).contains(dim) => {
                return Err("background dim must be within 0..1".into());
            }
            _ => {}
        }
        for (i, e) in self.elements.iter().enumerate() {
            let bad = |what: &str| Err(format!("element {i}: {what}"));
            let size_ok = |s: f32| s.is_finite() && s > 0.0 && s <= 2.0;
            let rect_ok = |r: &[f32; 4]| finite(r) && r[2] > 0.0 && r[3] > 0.0;
            match e {
                Element::Ring(r) => {
                    if !finite(&[r.center[0], r.center[1], r.min, r.max, r.start_angle])
                        || !size_ok(r.radius)
                        || !size_ok(r.thickness)
                        || !(r.sweep > 0.0 && r.sweep <= 360.0)
                        || !stops_ok(&r.colors)
                        || !rules_ok(&r.thresholds)
                    {
                        return bad("ring has invalid numbers");
                    }
                }
                Element::Bar(b) => {
                    if !rect_ok(&b.rect) || !finite(&[b.min, b.max, b.rounding]) || !stops_ok(&b.colors) || !rules_ok(&b.thresholds) {
                        return bad("bar has invalid numbers");
                    }
                }
                Element::Value(v) => {
                    if !finite(&v.pos)
                        || !size_ok(v.size)
                        || !finite(&[v.scale, v.min, v.max])
                        || v.decimals > 6
                        || v.max_width.is_some_and(|w| !size_ok(w))
                        || v.unit_gap.is_some_and(|g| !small(g))
                        || !rules_ok(&v.thresholds)
                        || !looks_ok(&v.plate, &v.shadow)
                    {
                        return bad("value has invalid numbers");
                    }
                    if v.unit.len() > MAX_TEXT
                        || v.label.len() > MAX_TEXT
                        || v.prefix.len() > MAX_TEXT
                        || v.suffix.len() > MAX_TEXT
                        || !stops_ok(&v.colors)
                    {
                        return bad("value text too long");
                    }
                }
                Element::Text(t) => {
                    if !finite(&t.pos)
                        || !size_ok(t.size)
                        || t.max_width.is_some_and(|w| !size_ok(w))
                        || !looks_ok(&t.plate, &t.shadow)
                    {
                        return bad("text has invalid numbers");
                    }
                    if t.text.len() > MAX_TEXT || t.fallback.as_ref().is_some_and(|f| f.len() > MAX_TEXT) {
                        return bad("text too long");
                    }
                }
                Element::Sparkline(s) => {
                    if !rect_ok(&s.rect)
                        || !(2..=600).contains(&s.samples)
                        || s.interval_ms < 50
                        || !size_ok(s.line_width)
                        || !finite(&[s.min.unwrap_or(0.0), s.max.unwrap_or(0.0)])
                        || !rules_ok(&s.thresholds)
                    {
                        return bad("sparkline has invalid numbers");
                    }
                }
                Element::Circle(c) => {
                    if !finite(&c.center) || !size_ok(c.radius) || !size_ok(c.stroke_width) {
                        return bad("circle has invalid numbers");
                    }
                }
                Element::Rect(r) => {
                    if !rect_ok(&r.rect)
                        || !size_ok(r.stroke_width)
                        || !(r.corner.is_finite() && r.corner >= 0.0)
                        || !stops_ok(&r.stops)
                        || !r.angle.is_finite()
                    {
                        return bad("rect has invalid numbers");
                    }
                }
                Element::Image(im) => {
                    if !rect_ok(&im.rect)
                        || !(0.0..=1.0).contains(&im.opacity)
                        || im.aspect.is_some_and(|a| !(a.is_finite() && (0.05..=20.0).contains(&a)))
                    {
                        return bad("image has invalid numbers");
                    }
                }
                Element::Clock(c) => {
                    if !finite(&c.center) || !size_ok(c.radius) || !size_ok(c.width) {
                        return bad("clock has invalid numbers");
                    }
                }
                Element::Particles(p) => {
                    if !finite(&[p.center[0], p.center[1], p.min, p.max])
                        || !size_ok(p.radius)
                        || !(p.spread.is_finite() && (0.0..=2.0).contains(&p.spread))
                        || !size_ok(p.size)
                        || !(1..=MAX_PARTICLES).contains(&p.count)
                        || !(p.speed.is_finite() && p.speed.abs() <= 3600.0)
                        || !stops_ok(&p.colors)
                    {
                        return bad("particles have invalid numbers");
                    }
                }
            }
        }
        Ok(())
    }

    /// Warnings for the editor: elements leaving the screen, or the visible circle of
    /// a round screen (with a 3 % margin).
    pub fn lint(&self, width: u32, height: u32, shape: LcdShape) -> Vec<String> {
        let short = width.min(height) as f32;
        let (ux, uy) = (short / width as f32, short / height as f32);
        let font = Font::embedded();
        let mut out = Vec::new();
        for (i, e) in self.elements.iter().enumerate() {
            let [x0, y0, x1, y1] = e.bounds(ux, uy, &font);
            if x0 < -0.01 || y0 < -0.01 || x1 > 1.01 || y1 > 1.01 {
                out.push(format!("element {i} reaches past the edge of the screen"));
                continue;
            }
            if shape == LcdShape::Round {
                let r = 0.5 - 0.03;
                let outside = [(x0, y0), (x1, y0), (x0, y1), (x1, y1)].iter().any(|&(x, y)| {
                    // Back to shorter-side units around the centre.
                    let dx = (x - 0.5) / ux;
                    let dy = (y - 0.5) / uy;
                    (dx * dx + dy * dy).sqrt() > r
                });
                // A band or shade running edge to edge is meant to be cut by the frame.
                let band = |r: &RectShape| {
                    r.stroke.is_none() && ((x0 <= 0.0 && x1 >= 1.0) || (y0 <= 0.0 && y1 >= 1.0))
                };
                let fills_circle = match e {
                    Element::Ring(_) | Element::Circle(_) | Element::Image(_) | Element::Clock(_) | Element::Particles(_) => true,
                    Element::Rect(r) => band(r),
                    _ => false,
                };
                if outside && !fills_circle {
                    out.push(format!("element {i} may be cut off by the round screen"));
                }
            }
        }
        out
    }

    /// The same layout zoomed around the middle of the screen by `zoom` (1 = as
    /// designed), with text and numbers grown by a further `text`. For screens that
    /// are physically small, or whose frame hides the edge of the picture. Both
    /// factors are clamped to [`ZOOM_RANGE`] and [`TEXT_SCALE_RANGE`]; the
    /// background is left as it is, as it fills the screen anyway.
    pub fn scaled(&self, zoom: f32, text: f32) -> Layout {
        let z = if zoom.is_finite() { zoom.clamp(ZOOM_RANGE.0, ZOOM_RANGE.1) } else { 1.0 };
        let t = if text.is_finite() { text.clamp(TEXT_SCALE_RANGE.0, TEXT_SCALE_RANGE.1) } else { 1.0 };
        let mut out = self.clone();
        if z == 1.0 && t == 1.0 {
            return out;
        }
        let at = |p: [f32; 2]| [0.5 + (p[0] - 0.5) * z, 0.5 + (p[1] - 0.5) * z];
        let rect = |r: [f32; 4]| [0.5 + (r[0] - 0.5) * z, 0.5 + (r[1] - 0.5) * z, r[2] * z, r[3] * z];
        // Sizes stay within what `validate` accepts.
        let size = |s: f32| (s * z).min(2.0);
        let text_size = |s: f32| (s * z * t).min(2.0);
        let looks = |plate: &mut Option<Plate>, shadow: &mut Option<Shadow>| {
            if let Some(p) = plate {
                p.padding = (p.padding * z * t).min(1.0);
                p.corner = (p.corner * z * t).min(1.0);
                p.border_width = (p.border_width * z).min(1.0);
            }
            if let Some(s) = shadow {
                s.offset = s.offset.map(|o| (o * z * t).clamp(-0.2, 0.2));
            }
        };
        for e in &mut out.elements {
            match e {
                Element::Ring(r) => {
                    r.center = at(r.center);
                    r.radius = size(r.radius);
                    r.thickness = size(r.thickness);
                }
                Element::Bar(b) => b.rect = rect(b.rect),
                Element::Value(v) => {
                    v.pos = at(v.pos);
                    v.size = text_size(v.size);
                    v.max_width = v.max_width.map(size);
                    looks(&mut v.plate, &mut v.shadow);
                }
                Element::Text(x) => {
                    x.pos = at(x.pos);
                    x.size = text_size(x.size);
                    x.max_width = x.max_width.map(size);
                    looks(&mut x.plate, &mut x.shadow);
                }
                Element::Sparkline(s) => {
                    s.rect = rect(s.rect);
                    s.line_width = size(s.line_width);
                }
                Element::Circle(c) => {
                    c.center = at(c.center);
                    c.radius = size(c.radius);
                    c.stroke_width = size(c.stroke_width);
                }
                Element::Rect(r) => {
                    r.rect = rect(r.rect);
                    r.stroke_width = size(r.stroke_width);
                    r.corner *= z;
                }
                Element::Image(i) => i.rect = rect(i.rect),
                Element::Clock(c) => {
                    c.center = at(c.center);
                    c.radius = size(c.radius);
                    c.width = size(c.width);
                }
                Element::Particles(p) => {
                    p.center = at(p.center);
                    p.radius = size(p.radius);
                    p.spread = (p.spread * z).min(2.0);
                    p.size = size(p.size);
                }
            }
        }
        out
    }
}

/// Zoom a screen's dashboard accepts ([`Layout::scaled`]): 50 % to 200 %.
pub const ZOOM_RANGE: (f32, f32) = (0.5, 2.0);
/// Text size a screen's dashboard accepts on top of the zoom: 50 % to 250 %.
pub const TEXT_SCALE_RANGE: (f32, f32) = (0.5, 2.5);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_parse_and_print() {
        assert_eq!(Rgba8::from_hex("#ff8000"), Some(Rgba8::rgb(255, 128, 0)));
        assert_eq!(Rgba8::from_hex("ff800080").unwrap().a, 128);
        assert!(Rgba8::from_hex("#ff80").is_none());
        assert_eq!(Rgba8::rgb(1, 2, 3).to_hex(), "#010203");
        let c: Rgba8 = serde_json::from_str("\"#11223344\"").unwrap();
        assert_eq!(serde_json::to_string(&c).unwrap(), "\"#11223344\"");
        assert!(serde_json::from_str::<Rgba8>("\"red\"").is_err());
    }

    #[test]
    fn colour_ranges() {
        let stops = [
            Stop {
                pos: 0.0,
                color: Rgba8::rgb(0, 0, 0).into(),
            },
            Stop {
                pos: 1.0,
                color: Rgba8::rgb(200, 100, 0).into(),
            },
        ];
        assert_eq!(color_at(&stops, 0.5, Rgba8::WHITE), Rgba8::rgb(100, 50, 0));
        assert_eq!(color_at(&stops, -1.0, Rgba8::WHITE), Rgba8::rgb(0, 0, 0));
        assert_eq!(color_at(&stops, 2.0, Rgba8::WHITE), Rgba8::rgb(200, 100, 0));
        assert_eq!(color_at(&[], 0.5, Rgba8::WHITE), Rgba8::WHITE);
    }

    #[test]
    fn json_round_trip_with_defaults() {
        let json = r##"{ "name": "t", "elements": [
            { "type": "ring", "value": "cpu.temp", "center": [0.5, 0.5], "radius": 0.4, "thickness": 0.05 },
            { "type": "text", "text": "GPU {gpu.temp:1}°", "pos": [0.5, 0.8], "size": 0.06 },
            { "type": "bar", "value": "gpu.load", "rect": [0.1, 0.9, 0.8, 0.03] } ] }"##;
        let l: Layout = serde_json::from_str(json).unwrap();
        assert!(l.mask_round);
        assert_eq!(l.smoothing_ms, 250);
        let Element::Ring(r) = &l.elements[0] else { panic!() };
        assert_eq!((r.start_angle, r.sweep, r.max), (-135.0, 270.0, 100.0));
        assert_eq!(l.bindings(), vec!["cpu.temp", "gpu.temp", "gpu.load"]);
        let back: Layout = serde_json::from_value(serde_json::to_value(&l).unwrap()).unwrap();
        assert_eq!(back, l);
        assert!(l.validate().is_ok());
    }

    #[test]
    fn validation_and_lint() {
        let mut l: Layout = serde_json::from_str(
            r#"{ "elements": [ { "type": "ring", "value": "x", "center": [0.5, 0.5], "radius": 0.4, "thickness": 0.05 } ] }"#,
        )
        .unwrap();
        if let Element::Ring(r) = &mut l.elements[0] {
            r.radius = f32::NAN;
        }
        assert!(l.validate().unwrap_err().contains("element 0"));
        let l: Layout = serde_json::from_str(
            r#"{ "elements": [
                { "type": "bar", "value": "x", "rect": [0.02, 0.02, 0.3, 0.05] },
                { "type": "text", "text": "hi", "pos": [0.5, 0.5], "size": 0.05 },
                { "type": "bar", "value": "x", "rect": [0.9, 0.5, 0.3, 0.05] } ] }"#,
        )
        .unwrap();
        assert!(l.lint(480, 480, LcdShape::Rectangle).iter().any(|w| w.contains("element 2")));
        let round = l.lint(480, 480, LcdShape::Round);
        assert!(round.iter().any(|w| w.contains("element 0") && w.contains("round")));
        assert!(!round.iter().any(|w| w.contains("element 1")));
    }

    fn themed(json: &str) -> Layout {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn colours_name_theme_colours() {
        let c: Color = serde_json::from_str("\"accent\"").unwrap();
        assert_eq!(c, Color::Theme(Role::Accent));
        assert_eq!(serde_json::to_string(&c).unwrap(), "\"accent\"");
        let c: Color = serde_json::from_str("\"#102030\"").unwrap();
        assert_eq!(c, Color::Fixed(Rgba8::rgb(16, 32, 48)));
        let e = serde_json::from_str::<Color>("\"purple\"").unwrap_err().to_string();
        assert!(e.contains("theme colour"), "{e}");
        let c: Color = serde_json::from_str("\"label/25\"").unwrap();
        assert_eq!(c, Color::Faded(Role::Label, 25));
        assert_eq!(serde_json::to_string(&c).unwrap(), "\"label/25\"");
        assert_eq!(Color::Faded(Role::Text, 50).rgba(), Rgba8 { a: 128, ..Rgba8::WHITE });
        assert!(serde_json::from_str::<Color>("\"accent/101\"").is_err());
        assert!(serde_json::from_str::<Color>("\"accent/x\"").is_err());
        // Without a theme, a theme colour is the one Candela always drew.
        assert_eq!(Color::Theme(Role::Accent).rgba(), Rgba8::rgb(0x2f, 0xd1, 0xff));
        assert_eq!(Color::Theme(Role::Text).rgba(), Rgba8::WHITE);
    }

    #[test]
    fn without_a_theme_a_layout_resolves_to_what_it_always_drew() {
        let l = themed(
            r##"{ "elements": [
                { "type": "ring", "value": "x", "center": [0.5, 0.5], "radius": 0.4, "thickness": 0.05 },
                { "type": "value", "value": "x", "pos": [0.5, 0.5], "size": 0.2 },
                { "type": "bar", "value": "x", "rect": [0.1, 0.9, 0.8, 0.03] } ] }"##,
        );
        let r = l.resolved();
        let Element::Ring(ring) = &r.elements[0] else { panic!() };
        assert!(ring.colors.is_empty() && ring.round_caps, "the renderer's own accent, round caps");
        let Element::Value(v) = &r.elements[1] else { panic!() };
        assert_eq!(v.color, Color::Fixed(Rgba8::WHITE));
        assert_eq!(v.label_color, None, "the label stays a dimmer number colour");
        let Element::Bar(b) = &r.elements[2] else { panic!() };
        assert_eq!(b.rounding, 1.0);
        // Serialised back, unset colours read as the theme's text colour.
        let back: Layout = serde_json::from_value(serde_json::to_value(&l).unwrap()).unwrap();
        assert_eq!(back, l);
    }

    #[test]
    fn a_theme_colours_what_elements_leave_unset_or_name() {
        let l = themed(
            r##"{ "theme": { "accent": "#ff0000", "secondary": "#00ff00", "text": "#eeeeee",
                             "label": "#777777", "background": "#101010", "corners": "square" },
              "background": { "type": "solid", "color": "background" },
              "elements": [
                { "type": "ring", "value": "x", "center": [0.5, 0.5], "radius": 0.4, "thickness": 0.05, "gradient": true },
                { "type": "bar", "value": "x", "rect": [0.1, 0.9, 0.8, 0.03] },
                { "type": "value", "value": "x", "pos": [0.5, 0.5], "size": 0.2, "label": "CPU" },
                { "type": "text", "text": "GPU", "pos": [0.5, 0.2], "size": 0.05, "color": "label" },
                { "type": "text", "text": "own", "pos": [0.5, 0.3], "size": 0.05, "color": "#123456" },
                { "type": "rect", "rect": [0, 0, 1, 0.1], "fill": "accent", "corner": 0.04 },
                { "type": "bar", "value": "y", "rect": [0.1, 0.8, 0.8, 0.03],
                  "colors": [ { "pos": 0, "color": "#0000ff" } ] } ] }"##,
        );
        let r = l.resolved();
        let fixed = |hex: &str| Color::Fixed(Rgba8::from_hex(hex).unwrap());
        assert_eq!(r.background, Background::Solid { color: fixed("#101010") });
        let Element::Ring(ring) = &r.elements[0] else { panic!() };
        let colors: Vec<Color> = ring.colors.iter().map(|s| s.color).collect();
        assert_eq!(colors, vec![fixed("#ff0000"), fixed("#00ff00")], "a gradient from accent to secondary");
        assert!(!ring.round_caps, "square corners: flat ends");
        let Element::Bar(b) = &r.elements[1] else { panic!() };
        assert_eq!((b.colors.len(), b.colors[0].color, b.rounding), (1, fixed("#ff0000"), 0.0));
        let Element::Value(v) = &r.elements[2] else { panic!() };
        assert_eq!((v.color, v.label_color), (fixed("#eeeeee"), Some(fixed("#777777"))));
        let Element::Text(t) = &r.elements[3] else { panic!() };
        assert_eq!(t.color, fixed("#777777"));
        let Element::Text(t) = &r.elements[4] else { panic!() };
        assert_eq!(t.color, fixed("#123456"), "a colour of its own stays");
        let Element::Rect(rect) = &r.elements[5] else { panic!() };
        assert_eq!((rect.fill, rect.corner), (Some(fixed("#ff0000")), 0.0));
        let Element::Bar(b) = &r.elements[6] else { panic!() };
        assert_eq!(b.colors[0].color, fixed("#0000ff"));
        // Resolving is deterministic and idempotent.
        assert_eq!(r, l.resolved());
        assert_eq!(r.resolved(), r);
        // Theme colours keep their names in the saved layout.
        let saved = serde_json::to_value(&l).unwrap();
        assert_eq!(saved["elements"][3]["color"], "label");
        assert_eq!(saved["background"]["color"], "background");
    }

    #[test]
    fn soft_corners_round_less() {
        let l = themed(
            r#"{ "theme": { "corners": "soft" }, "elements": [
                { "type": "bar", "value": "x", "rect": [0.1, 0.9, 0.8, 0.03] },
                { "type": "rect", "rect": [0, 0, 1, 0.1], "corner": 0.04 } ] }"#,
        );
        let r = l.resolved();
        let Element::Bar(b) = &r.elements[0] else { panic!() };
        let Element::Rect(rect) = &r.elements[1] else { panic!() };
        assert_eq!((b.rounding, rect.corner), (0.35, 0.015));
        assert_eq!(l.theme.as_ref().unwrap().accent, Theme::default().accent, "unset theme colours are the default's");
    }

    #[test]
    fn groups_show_by_the_programs_running() {
        let l = themed(
            r#"{ "groups": [
                  { "name": "game", "when": "only", "programs": ["cs2.exe", "aces"] },
                  { "name": "desktop", "when": "except", "programs": ["cs2.exe"] },
                  { "name": "off", "hidden": true },
                  { "name": "always" } ],
                "elements": [
                  { "type": "text", "text": "a", "pos": [0.5, 0.1], "size": 0.05, "group": "game" },
                  { "type": "text", "text": "b", "pos": [0.5, 0.2], "size": 0.05, "group": "desktop" },
                  { "type": "text", "text": "c", "pos": [0.5, 0.3], "size": 0.05, "group": "off" },
                  { "type": "text", "text": "d", "pos": [0.5, 0.4], "size": 0.05, "group": "always" },
                  { "type": "text", "text": "e", "pos": [0.5, 0.5], "size": 0.05, "group": "nowhere" },
                  { "type": "text", "text": "f", "pos": [0.5, 0.6], "size": 0.05 } ] }"#,
        );
        let texts = |l: &Layout| -> String {
            l.elements
                .iter()
                .map(|e| match e {
                    Element::Text(t) => t.text.clone(),
                    _ => String::new(),
                })
                .collect()
        };
        let nothing = |_: &str| false;
        assert_eq!(texts(&l.shown(&nothing)), "bdef");
        let cs2 = |p: &str| p == "cs2.exe";
        assert_eq!(texts(&l.shown(&cs2)), "adef");
        let aces = |p: &str| p == "aces";
        assert_eq!(texts(&l.shown(&aces)), "abdef", "only one of a group's programs needs to run");
        assert_eq!(l.programs(), vec!["cs2.exe", "aces"], "the hidden and the always group name none");
        assert!(l.validate().is_ok());
        // Saved groups keep only what is set.
        let saved = serde_json::to_value(&l).unwrap();
        assert_eq!(saved["groups"][3], serde_json::json!({ "name": "always", "when": "always" }));
        assert_eq!(saved["elements"][0]["group"], "game");
        assert!(saved["elements"][5].get("group").is_none());
        // Layouts saved before groups and themes read as before.
        let old = themed(r#"{ "elements": [] }"#);
        assert!(old.groups.is_empty() && old.theme.is_none());
        assert!(serde_json::to_value(&old).unwrap().get("groups").is_none());
    }

    #[test]
    fn group_limits() {
        let mut l = themed(r#"{ "elements": [] }"#);
        l.groups = (0..=MAX_GROUPS)
            .map(|i| Group { name: format!("g{i}"), hidden: false, when: When::Always, programs: Vec::new() })
            .collect();
        assert!(l.validate().unwrap_err().contains("groups"));
        l.groups.truncate(1);
        l.groups[0].programs = vec!["x".repeat(MAX_TEXT + 1)];
        assert!(l.validate().is_err());
    }

    #[test]
    fn zoom_grows_everything_around_the_middle_and_text_on_top() {
        let l: Layout = serde_json::from_str(
            r#"{ "elements": [
                { "type": "ring", "value": "x", "center": [0.25, 0.5], "radius": 0.2, "thickness": 0.04 },
                { "type": "text", "text": "hi", "pos": [0.1, 0.9], "size": 0.05 },
                { "type": "bar", "value": "x", "rect": [0.1, 0.2, 0.8, 0.04] } ] }"#,
        )
        .unwrap();
        assert_eq!(l.scaled(1.0, 1.0), l);
        let z = l.scaled(1.2, 1.5);
        let Element::Ring(r) = &z.elements[0] else { panic!() };
        assert!((r.center[0] - 0.2).abs() < 1e-6 && r.center[1] == 0.5);
        assert!((r.radius - 0.24).abs() < 1e-6 && (r.thickness - 0.048).abs() < 1e-6);
        let Element::Text(t) = &z.elements[1] else { panic!() };
        assert!((t.pos[0] - 0.02).abs() < 1e-6 && (t.pos[1] - 0.98).abs() < 1e-6);
        assert!((t.size - 0.09).abs() < 1e-6, "zoom and text size multiply");
        let Element::Bar(b) = &z.elements[2] else { panic!() };
        assert!((b.rect[0] - 0.02).abs() < 1e-6 && (b.rect[2] - 0.96).abs() < 1e-6);
        assert!(z.validate().is_ok());
        // Out-of-range factors are clamped, broken ones ignored.
        assert_eq!(l.scaled(9.0, 1.0), l.scaled(2.0, 1.0));
        assert_eq!(l.scaled(f32::NAN, f32::INFINITY), l);
    }
}
