//! The OSD's settings (`osd` in the configuration file): layers, the text style
//! every item inherits, where it shows, and the checks `PUT /api/osd` makes.
//!
//! Files of earlier versions had one OSD (`position`, `offset`, `metrics`,
//! `only_in_games`, `games`, ...); they load as one metrics layer with those
//! settings, plus the now-playing and volume layers, off, and the notifications
//! layer. "Only while a game runs" becomes "only over fullscreen windows", with its
//! extra games allowed.

use super::block::find_def;
use candela_osd::{Anchor, Hotkey};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};

/// Limits for what the website sends.
pub(crate) const MAX_LAYERS: usize = 16;
pub(crate) const MAX_GROUPS: usize = 16;
pub(crate) const MAX_METRICS: usize = 32;
pub(crate) const MAX_PROGRAMS: usize = 64;
pub(crate) const MAX_RULES: usize = 8;
const MAX_LABEL: usize = 32;
const MAX_NAME: usize = 32;
const MAX_ID: usize = 32;
const MAX_UNIT: usize = 16;
const MAX_SIGNAL: usize = 128;
const MAX_PROCESS: usize = 64;
const MAX_MONITOR: usize = 256;
pub(crate) const MAX_OFFSET: i32 = 4000;
/// How long an on-change layer shows: default for the now-playing layer, the volume
/// layer and a notification, least and most, in seconds.
const NOW_PLAYING_S: u32 = 6;
const VOLUME_S: u32 = 2;
const NOTIFICATIONS_S: u32 = 8;
const MIN_SECONDS: u32 = 1;
pub(super) const MAX_SECONDS: u32 = 30;
/// How often it is drawn while it shows: default, least and most, in ms.
const REFRESH_MS: u32 = 250;
pub(crate) const MIN_REFRESH_MS: u32 = 250;
pub(crate) const MAX_REFRESH_MS: u32 = 1000;
/// A group's gap, a backdrop's corner radius, padding and border, in pixels at 100 %.
pub(crate) const MAX_GAP: f32 = 64.0;
const MAX_RADIUS: f32 = 24.0;
const MAX_PADDING: f32 = 32.0;
const MAX_BORDER: f32 = 4.0;
/// Text sizes, in pixels at 100 % (the overlay's own limits).
const MIN_SIZE: f32 = candela_osd::layout::MIN_SIZE;
const MAX_SIZE: f32 = candela_osd::layout::MAX_SIZE;

fn d_hotkey() -> String {
    "Ctrl+Shift+O".into()
}

/// The metrics a new OSD shows.
pub(crate) fn d_metrics() -> Vec<MetricSpec> {
    [
        "fps",
        "frame_time",
        "gpu_temp",
        "gpu_load",
        "cpu_temp",
        "cpu_load",
        "ram_used",
    ]
    .into_iter()
    .map(|id| MetricSpec::Builtin(id.into()))
    .collect()
}

/// Settings → On-screen display.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct OsdConfig {
    /// Show the OSD (Windows). Off: no window and no thread.
    pub enabled: bool,
    /// The show/hide key, like `"Ctrl+Shift+O"`; `""` for none.
    pub hotkey: String,
    /// Over which windows it shows (see [`ShowOn`]).
    pub show_on: ShowOn,
    /// Programs (file names, `.exe` optional) it always shows over.
    pub allow: Vec<String>,
    /// Programs it never shows over; stronger than `allow`.
    pub block: Vec<String>,
    /// The text style every item inherits.
    pub style: TextStyle,
    /// Groups of layers: placed together, one after the other, over the programs
    /// they name.
    pub groups: Vec<GroupConfig>,
    /// The layers, bottom first.
    pub layers: Vec<LayerConfig>,
    /// Measure the frame rate for lighting and screens too (the signals
    /// `game.fps` and `game.frame_time`), also while the OSD doesn't show it.
    pub fps_signals: bool,
    /// How often it is drawn while it shows, 250 to 1000 ms in steps of 250.
    pub refresh_ms: u32,
    /// Alerts of a grave kind (a fan or pump stopped, a part critically hot, too much
    /// current in a power pin, a countdown) show over the game also while the OSD is
    /// off or hidden, in a window of their own (`notifications::alerts_apart`).
    pub grave_alerts: bool,
}

impl OsdConfig {
    fn monitors(&mut self) -> impl Iterator<Item = &mut String> {
        self.layers.iter_mut().map(|l| &mut l.monitor).chain(self.groups.iter_mut().map(|g| &mut g.monitor))
    }

    /// Whether a monitor is named by its number (`\\.\DISPLAY2`).
    pub fn has_numbered_monitor(&self) -> bool {
        let numbered = |m: &str| m.starts_with(r"\\.\");
        self.layers.iter().any(|l| numbered(&l.monitor)) || self.groups.iter().any(|g| numbered(&g.monitor))
    }

    /// Names the monitors with a number by their lasting id, where `names` has
    /// them; whether anything changed.
    pub fn use_lasting_monitors(&mut self, names: &[candela_displays::Name]) -> bool {
        let mut changed = false;
        for m in self.monitors() {
            if let Some(n) = names.iter().find(|n| n.device.eq_ignore_ascii_case(m) && n.id() != m.as_str()) {
                *m = n.id().to_string();
                changed = true;
            }
        }
        changed
    }
}

impl Default for OsdConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            hotkey: d_hotkey(),
            show_on: ShowOn::All,
            allow: Vec::new(),
            block: Vec::new(),
            style: TextStyle::default(),
            groups: Vec::new(),
            layers: default_layers(LayerConfig::metrics("main", "Performance")),
            fps_signals: false,
            refresh_ms: REFRESH_MS,
            grave_alerts: true,
        }
    }
}

/// Over which windows the OSD shows (besides `allow`, and never over `block`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShowOn {
    /// Whatever is in front.
    #[default]
    All,
    /// Only over a window that fills its monitor (fullscreen or borderless).
    Fullscreen,
    /// Only over the programs in `allow`.
    Listed,
}

/// The text style: colours as `#rrggbb`, sizes in pixels at 100 %.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TextStyle {
    pub label_color: String,
    pub value_color: String,
    pub unit_color: String,
    pub label_size: f32,
    pub value_size: f32,
    pub bold: bool,
}

/// `#rrggbb` of a colour.
pub(crate) fn hex(c: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

/// The colour of `#rrggbb` (or `#rgb`).
pub(crate) fn parse_hex(text: &str) -> Option<[u8; 3]> {
    let t = text.trim().strip_prefix('#')?;
    let digits: Vec<u8> = t
        .chars()
        .map(|c| c.to_digit(16).map(|d| d as u8))
        .collect::<Option<_>>()?;
    match digits.as_slice() {
        [r, g, b] => Some([r * 17, g * 17, b * 17]),
        [r1, r2, g1, g2, b1, b2] => Some([r1 * 16 + r2, g1 * 16 + g2, b1 * 16 + b2]),
        _ => None,
    }
}

impl Default for TextStyle {
    fn default() -> Self {
        use candela_osd::render::{LABEL, UNIT, VALUE};
        Self {
            label_color: hex(LABEL),
            value_color: hex(VALUE),
            unit_color: hex(UNIT),
            label_size: candela_osd::layout::SMALL_SIZE,
            value_size: candela_osd::layout::VALUE_SIZE,
            bold: false,
        }
    }
}

/// What an item (or one of its rules) changes of the text style; unset fields
/// are linked to the text style.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ItemStyle {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label_color: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value_color: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unit_color: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label_size: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value_size: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bold: Option<bool>,
}

impl ItemStyle {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// A comparison of a rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Op {
    #[serde(rename = ">")]
    Above,
    #[serde(rename = ">=")]
    AtLeast,
    #[serde(rename = "<")]
    Below,
    #[serde(rename = "<=")]
    AtMost,
    #[serde(rename = "=")]
    Equal,
    #[serde(rename = "!=")]
    NotEqual,
}

impl Op {
    pub fn holds(self, v: f64, than: f64) -> bool {
        match self {
            Op::Above => v > than,
            Op::AtLeast => v >= than,
            Op::Below => v < than,
            Op::AtMost => v <= than,
            // Values come as f32 from the bus: close enough is equal.
            Op::Equal => (v - than).abs() < 1e-6 * than.abs().max(1.0),
            Op::NotEqual => (v - than).abs() >= 1e-6 * than.abs().max(1.0),
        }
    }
}

/// "While the value is above 1000, the value is red": a comparison with the
/// item's value and the colours (and weight) it gives while it holds. The first
/// rule of an item that holds wins.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    pub op: Op,
    pub value: f64,
    #[serde(default)]
    pub style: ItemStyle,
}

/// One entry of a metrics layer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum MetricSpec {
    /// A built-in metric by id (see `block::DEFS`), in the linked style.
    Builtin(String),
    /// A built-in metric or a signal, with its own label, style or rules.
    Item(ItemSpec),
    /// An entry this version can't read (a newer one wrote it): kept, not shown.
    Other(Value),
}

/// A built-in metric (`metric`) or any signal by name (`signal`), with what it
/// changes.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ItemSpec {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metric: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signal: Option<String>,
    /// The row's label (a built-in metric with a label starts a row of its own,
    /// which the next ones of its group join); the signal's name when unset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// After the number (signals); from the signal catalog when unset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    /// Decimal places (0 to 3, signals); about three digits when unset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decimals: Option<u8>,
    #[serde(default, skip_serializing_if = "ItemStyle::is_empty")]
    pub style: ItemStyle,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rules: Vec<Rule>,
}

/// What a layer shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LayerKind {
    /// The user's list of metrics and signals.
    #[default]
    Metrics,
    /// The song or video playing (title and artist, from the media session).
    NowPlaying,
    /// The system volume, when it changes.
    Volume,
    /// Candela's alerts and, if wanted, Windows' notifications.
    Notifications,
    /// A kind a newer version wrote: kept, not shown.
    #[serde(other)]
    Unknown,
}

/// Which of Windows' notifications a notifications layer shows. What they say is
/// private, so none unless the user wants them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FromWindows {
    #[default]
    None,
    /// Those Windows doesn't put on the screen itself: over a full-screen game, or
    /// with Do Not Disturb on.
    HeldBack,
    All,
}

/// When a layer shows (while the OSD does).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LayerShow {
    /// All the time (now playing: while something plays; notifications: after
    /// `seconds`, an alert's name stays while it lasts).
    #[default]
    Always,
    /// For `seconds` after a change (a new song, the volume turned, an alert).
    OnChange,
}

/// Over which programs a group or a layer shows (while the OSD shows at all).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum When {
    /// A layer: as its group says; a layer on its own: always.
    #[default]
    Group,
    /// Over every program.
    Always,
    /// Over a window that fills its monitor, and over a program Candela knows as a
    /// game (`game_hold::game_programs`, `programs::plays_installed`) in a window too.
    Games,
    /// Only over the programs listed.
    Only,
    /// Over every program but those listed.
    Except,
}

/// What is behind a layer's (or a whole group's) text.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Background {
    /// A plate behind the text.
    pub plate: bool,
    /// The plate's colour, `#rrggbb`, and its opacity, 0 to 1.
    pub color: String,
    pub opacity: f32,
    /// Corner radius and the space around the text, in pixels at 100 %.
    pub radius: f32,
    pub padding: f32,
    /// A line around the plate: its colour and width (0: none), in pixels.
    pub border_color: String,
    pub border_width: f32,
    /// The text's edge: `none`, `outline` or `shadow`.
    pub edge: EdgeKind,
}

/// A text edge, as the settings name it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EdgeKind {
    #[default]
    None,
    Outline,
    Shadow,
}

impl Default for Background {
    /// The standard plate.
    fn default() -> Self {
        Self::of(candela_osd::Backdrop::plate())
    }
}

impl Background {
    /// Bare text with a thin dark outline (the plate switched off).
    pub fn bare() -> Self {
        Self::of(candela_osd::Backdrop::bare())
    }

    fn of(b: candela_osd::Backdrop) -> Self {
        let p = candela_osd::Backdrop::plate();
        Self {
            plate: b.has_plate(),
            color: hex([p.fill[0], p.fill[1], p.fill[2]]),
            opacity: (f32::from(p.fill[3]) / 255.0 * 1000.0).round() / 1000.0,
            radius: p.radius,
            padding: b.padding,
            border_color: "#ffffff".into(),
            border_width: 0.0,
            edge: match b.edge {
                candela_osd::Edge::None => EdgeKind::None,
                candela_osd::Edge::Outline => EdgeKind::Outline,
                candela_osd::Edge::Shadow => EdgeKind::Shadow,
            },
        }
    }

    /// What the overlay draws.
    pub fn backdrop(&self) -> candela_osd::Backdrop {
        let rgb = parse_hex(&self.color).unwrap_or([17, 18, 20]);
        let alpha = |on: bool, v: f32| if on { (v.clamp(0.0, 1.0) * 255.0).round() as u8 } else { 0 };
        let border = parse_hex(&self.border_color).unwrap_or([255, 255, 255]);
        candela_osd::Backdrop {
            fill: [rgb[0], rgb[1], rgb[2], alpha(self.plate, self.opacity)],
            radius: self.radius,
            padding: self.padding,
            border: if self.border_width > 0.0 { [border[0], border[1], border[2], 255] } else { [0; 4] },
            border_width: self.border_width,
            edge: match self.edge {
                EdgeKind::None => candela_osd::Edge::None,
                EdgeKind::Outline => candela_osd::Edge::Outline,
                EdgeKind::Shadow => candela_osd::Edge::Shadow,
            },
            behind: 0,
        }
    }
}

/// Which way a group's layers follow one another.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StackDirection {
    #[default]
    Down,
    Up,
    Right,
    Left,
}

/// Where a group's layers line up across it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StackAlign {
    #[default]
    Start,
    Middle,
    End,
}

/// Whether a layer or a sub-group takes something from its group or has its own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Follow {
    /// The group's (a sub-group's: its main group's).
    Group,
    /// Its own.
    #[default]
    Own,
}

/// Where a group's background goes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Plates {
    /// One plate behind everything in it (nothing inside draws its own).
    #[default]
    Shared,
    /// One per item: each layer and each sub-group following the group's
    /// background has it.
    Each,
}

/// A group: layers (and, in a main group, sub-groups) placed together, each
/// after the one before (under it, above it or beside it), shown over the
/// programs it names unless a layer says otherwise.
///
/// A sub-group (`parent` set, one level only) is placed by its main group, at
/// the place of its first layer among the main group's; it takes the main
/// group's arrangement and background unless it has its own (`arrange_from`,
/// `background_from`), and its programs unless it names its own.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GroupConfig {
    /// Stable, unique among groups: letters, digits, `-` and `_`.
    pub id: String,
    pub name: String,
    /// Off: none of its layers (and sub-groups) shows.
    pub enabled: bool,
    /// The main group it is in, by id; `""`: a main group.
    pub parent: String,
    /// A main group's place (a sub-group's are kept, not used).
    pub anchor: Anchor,
    pub offset: [i32; 2],
    pub monitor: String,
    /// Size of all its layers, on top of theirs, 0.5 to 3.
    pub scale: f32,
    /// 0.2 to 1, the whole group.
    pub opacity: f32,
    /// A sub-group: the main group's direction, gap and alignment, or its own.
    pub arrange_from: Follow,
    pub direction: StackDirection,
    /// Between two items, in pixels at 100 %.
    pub gap: f32,
    pub align: StackAlign,
    /// Every item as wide as the widest (side by side: as tall as the tallest),
    /// so plates for each item line up. Files of earlier versions: off.
    pub fill: bool,
    /// A sub-group: the main group's background (one plate around it, or none
    /// inside the main group's plate around all), or its own.
    pub background_from: Follow,
    /// The style its layers (and sub-groups) following it take.
    pub background: Background,
    /// One plate behind everything, or one per item.
    pub plates: Plates,
    /// Over which programs its layers show (`group`: a sub-group as its main
    /// group; a main group reads it as `always`).
    pub when: When,
    pub programs: Vec<String>,
}

impl Default for GroupConfig {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            enabled: true,
            parent: String::new(),
            anchor: Anchor::TopLeft,
            offset: [16, 16],
            monitor: "foreground".into(),
            scale: 1.0,
            opacity: 1.0,
            arrange_from: Follow::Group,
            direction: StackDirection::Down,
            gap: 6.0,
            align: StackAlign::Start,
            fill: false,
            background_from: Follow::Group,
            background: Background { plate: false, ..Background::default() },
            plates: Plates::Shared,
            when: When::Always,
            programs: Vec::new(),
        }
    }
}

/// How a group draws, its main group's taken where it follows it.
#[derive(Clone, Debug, PartialEq)]
pub struct GroupLook {
    pub direction: StackDirection,
    pub gap: f32,
    pub align: StackAlign,
    pub fill: bool,
    /// The background its layers following it take.
    pub background: Background,
    /// One plate around all of it (when the background has a plate or a border).
    pub shared: bool,
}

impl GroupLook {
    /// How the overlay puts its items together.
    pub fn stack(&self) -> candela_osd::Stack {
        use candela_osd::{Align, Direction};
        candela_osd::Stack {
            direction: match self.direction {
                StackDirection::Down => Direction::Down,
                StackDirection::Up => Direction::Up,
                StackDirection::Right => Direction::Right,
                StackDirection::Left => Direction::Left,
            },
            gap: self.gap,
            align: match self.align {
                StackAlign::Start => Align::Start,
                StackAlign::Middle => Align::Middle,
                StackAlign::End => Align::End,
            },
            fill: self.fill,
            backdrop: (self.shared && (self.background.plate || self.background.border_width > 0.0))
                .then(|| self.background.backdrop()),
        }
    }
}

impl OsdConfig {
    /// The group `id`.
    pub fn group(&self, id: &str) -> Option<&GroupConfig> {
        if id.is_empty() {
            return None;
        }
        self.groups.iter().find(|g| g.id == id)
    }

    /// The main group `g` is in: `None` for a main group. A parent there isn't,
    /// itself, or one in a group of its own (a file edited by hand) makes `g`
    /// a main group.
    pub fn parent_of(&self, g: &GroupConfig) -> Option<&GroupConfig> {
        self.group(&g.parent).filter(|p| p.id != g.id && p.parent.is_empty())
    }

    /// How `g` draws: a sub-group with its main group's arrangement and
    /// background where it follows them.
    pub fn look_of(&self, g: &GroupConfig) -> GroupLook {
        let own = GroupLook {
            direction: g.direction,
            gap: g.gap,
            align: g.align,
            fill: g.fill,
            background: g.background.clone(),
            shared: g.plates == Plates::Shared,
        };
        let Some(p) = self.parent_of(g) else {
            return own;
        };
        let mut look = own;
        if g.arrange_from == Follow::Group {
            (look.direction, look.gap, look.align, look.fill) = (p.direction, p.gap, p.align, p.fill);
        }
        if g.background_from == Follow::Group {
            // One item of the main group: one plate around it in the main
            // group's style (inside the main group's plate around all, none).
            look.background = p.background.clone();
            look.shared = true;
        }
        look
    }

    /// The backdrop of `layer`: its group's background where it follows it,
    /// else its own.
    pub fn backdrop_of(&self, layer: &LayerConfig) -> candela_osd::Backdrop {
        match self.group(&layer.group) {
            Some(g) if layer.background_from == Follow::Group => self.look_of(g).background.backdrop(),
            _ => layer.background.backdrop(),
        }
    }
}

/// One layer: a block of its own, placed on its own or in a group.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(from = "LayerFile")]
pub struct LayerConfig {
    /// Stable, unique: letters, digits, `-` and `_`.
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub kind: LayerKind,
    /// The point of the monitor it is placed by.
    pub anchor: Anchor,
    /// From that point (inwards from a corner or an edge; from the middle,
    /// negative is left or up), in pixels at 100 % display scaling.
    pub offset: [i32; 2],
    /// `"foreground"` (the monitor of the window in front), `"primary"`, or a
    /// monitor's `id` from `GET /api/osd`.
    pub monitor: String,
    /// Size on top of Windows' display scaling, 0.5 to 3.
    pub scale: f32,
    /// 0.2 to 1.
    pub opacity: f32,
    /// In a group: its group's background, or its own (`background`). Files
    /// of earlier versions have none: their layers keep their own.
    pub background_from: Follow,
    /// The plate behind the text and the text's edge.
    pub background: Background,
    /// Now playing: the song's cover left of the title and artist, when it has
    /// one.
    pub cover: bool,
    /// What a metrics layer shows, in order.
    pub metrics: Vec<MetricSpec>,
    /// Metrics: its rows side by side in one line, not one under the other.
    pub line: bool,
    /// Notifications: Candela's alerts (those that notify).
    pub alerts: bool,
    /// Notifications: Windows' own.
    pub windows: FromWindows,
    /// What one of those that Windows doesn't show sounds like (Windows is silent
    /// then, so Candela plays it, Windows' own sound too: `sounds.rs`), or `none`, and
    /// its volume in percent.
    pub sound: String,
    pub sound_volume: u8,
    pub show: LayerShow,
    /// How long an on-change layer, or a notification, shows: 1 to 30 s.
    pub seconds: u32,
    /// The group it is in (its place, monitor and programs are the group's), by
    /// id; `""`: on its own.
    pub group: String,
    /// Over which programs it shows.
    pub when: When,
    pub programs: Vec<String>,
}

impl Default for LayerConfig {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            enabled: true,
            kind: LayerKind::Metrics,
            anchor: Anchor::TopLeft,
            offset: [16, 16],
            monitor: "foreground".into(),
            scale: 1.0,
            opacity: 1.0,
            background_from: Follow::Own,
            background: Background::default(),
            cover: true,
            metrics: Vec::new(),
            line: false,
            alerts: true,
            windows: FromWindows::None,
            sound: crate::sounds::NONE.into(),
            sound_volume: crate::sounds::VOLUME,
            show: LayerShow::Always,
            seconds: NOW_PLAYING_S,
            group: String::new(),
            when: When::Group,
            programs: Vec::new(),
        }
    }
}

/// A layer as any version wrote it: earlier ones had `plate` (on or off) where
/// today's have `background`.
#[derive(Deserialize)]
#[serde(default)]
struct LayerFile {
    id: String,
    name: String,
    enabled: bool,
    kind: LayerKind,
    anchor: Anchor,
    offset: [i32; 2],
    monitor: String,
    scale: f32,
    opacity: f32,
    plate: Option<bool>,
    background_from: Follow,
    background: Option<Background>,
    cover: bool,
    metrics: Vec<MetricSpec>,
    line: bool,
    alerts: bool,
    windows: FromWindows,
    #[serde(deserialize_with = "crate::sounds::setting")]
    sound: String,
    sound_volume: u8,
    show: LayerShow,
    seconds: u32,
    group: String,
    when: When,
    programs: Vec<String>,
}

impl Default for LayerFile {
    fn default() -> Self {
        let d = LayerConfig::default();
        Self {
            id: d.id,
            name: d.name,
            enabled: d.enabled,
            kind: d.kind,
            anchor: d.anchor,
            offset: d.offset,
            monitor: d.monitor,
            scale: d.scale,
            opacity: d.opacity,
            plate: None,
            background_from: d.background_from,
            background: None,
            cover: d.cover,
            metrics: d.metrics,
            line: d.line,
            alerts: d.alerts,
            windows: d.windows,
            sound: d.sound,
            sound_volume: d.sound_volume,
            show: d.show,
            seconds: d.seconds,
            group: d.group,
            when: d.when,
            programs: d.programs,
        }
    }
}

impl From<LayerFile> for LayerConfig {
    fn from(f: LayerFile) -> Self {
        let background = match (f.background, f.plate) {
            (Some(b), _) => b,
            (None, Some(false)) => Background::bare(),
            (None, _) => Background::default(),
        };
        Self {
            id: f.id,
            name: f.name,
            enabled: f.enabled,
            kind: f.kind,
            anchor: f.anchor,
            offset: f.offset,
            monitor: f.monitor,
            scale: f.scale,
            opacity: f.opacity,
            background_from: f.background_from,
            background,
            cover: f.cover,
            metrics: f.metrics,
            line: f.line,
            alerts: f.alerts,
            windows: f.windows,
            sound: f.sound,
            sound_volume: f.sound_volume,
            show: f.show,
            seconds: f.seconds,
            group: f.group,
            when: f.when,
            programs: f.programs,
        }
    }
}

impl LayerConfig {
    /// A metrics layer with the standard list.
    pub fn metrics(id: &str, name: &str) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            metrics: d_metrics(),
            ..Self::default()
        }
    }

    /// The now-playing layer, off: bottom left, for a few seconds per song.
    pub fn now_playing() -> Self {
        Self {
            id: "now_playing".into(),
            name: "Now playing".into(),
            enabled: false,
            kind: LayerKind::NowPlaying,
            anchor: Anchor::BottomLeft,
            offset: [16, 64],
            show: LayerShow::OnChange,
            seconds: NOW_PLAYING_S,
            ..Self::default()
        }
    }

    /// The volume layer, off: low in the middle, for two seconds per change.
    pub fn volume() -> Self {
        Self {
            id: "volume".into(),
            name: "Volume".into(),
            enabled: false,
            kind: LayerKind::Volume,
            anchor: Anchor::Bottom,
            offset: [0, 96],
            show: LayerShow::OnChange,
            seconds: VOLUME_S,
            ..Self::default()
        }
    }

    /// The notifications layer, on: top right, Candela's alerts only.
    pub fn notifications() -> Self {
        Self {
            id: "notifications".into(),
            name: "Notifications".into(),
            kind: LayerKind::Notifications,
            anchor: Anchor::TopRight,
            seconds: NOTIFICATIONS_S,
            ..Self::default()
        }
    }
}

/// `main`, the two optional layers and the notifications, not over `main`.
fn default_layers(main: LayerConfig) -> Vec<LayerConfig> {
    let mut notifications = LayerConfig::notifications();
    (notifications.anchor, notifications.offset) = free_corner(&[main.anchor]);
    vec![main, LayerConfig::now_playing(), LayerConfig::volume(), notifications]
}

/// Where a layer goes that comes after the others: the top right corner, or the first
/// after it that isn't `taken`. At the bottom above the taskbar; bottom right last,
/// where Windows shows its own notifications. The page places new layers and groups
/// the same way (`freeCorner` in `web/js/lib/osd.js`).
fn free_corner(taken: &[Anchor]) -> (Anchor, [i32; 2]) {
    let corners = [
        (Anchor::TopRight, [16, 16]),
        (Anchor::TopLeft, [16, 16]),
        (Anchor::BottomLeft, [16, 64]),
        (Anchor::BottomRight, [16, 64]),
    ];
    corners.into_iter().find(|(corner, _)| !taken.contains(corner)).unwrap_or(corners[0])
}

/// Format 3 to 4 of the configuration: the notifications layer came to the default
/// ones, so a file that has layers gets it once, if there is room and none like it.
pub fn migrate(mut file: Value) -> Value {
    if let Some(layers) = file.pointer_mut("/osd/layers").and_then(Value::as_array_mut)
        && layers.len() < MAX_LAYERS
        && !layers.iter().any(|l| l["kind"] == "notifications")
    {
        let mut new = LayerConfig::notifications();
        let taken = |id: &str| layers.iter().any(|l| l["id"] == id);
        let ids = (2..).map(|n| format!("notifications_{n}"));
        new.id = std::iter::once(new.id.clone()).chain(ids).find(|id| !taken(id)).unwrap_or_default();
        layers.extend(serde_json::to_value(new).ok());
    }
    file
}

/// Format 5 to 6: 0.2.0-beta.2 put the notifications layer top right whatever was there,
/// so its messages lay over a group's values. Where nobody has moved it since, it goes
/// to a free corner.
pub fn uncover(mut file: Value) -> Value {
    /// The items of a list that can be read.
    fn items<T: serde::de::DeserializeOwned>(list: &Value) -> Vec<T> {
        list.as_array().into_iter().flatten().filter_map(|v| T::deserialize(v).ok()).collect()
    }
    let osd = OsdConfig {
        groups: items(&file["osd"]["groups"]),
        layers: items(&file["osd"]["layers"]),
        ..OsdConfig::default()
    };
    let new = LayerConfig::notifications();
    let place = |l: &LayerConfig| (l.kind, l.anchor, l.offset, l.monitor.clone());
    let alone = |l: &&LayerConfig| osd.group(&l.group).is_none();
    let Some(own) = osd.layers.iter().filter(alone).find(|l| place(l) == place(&new)) else {
        return file;
    };
    // What is on: each main group, and each layer in no group.
    let groups = osd.groups.iter().filter(|g| g.enabled && osd.parent_of(g).is_none()).map(|g| g.anchor);
    let layers = osd.layers.iter().filter(alone).filter(|l| l.enabled && l.id != own.id);
    let taken: Vec<_> = groups.chain(layers.map(|l| l.anchor)).collect();
    let (anchor, offset) = free_corner(&taken);
    if let Some(layers) = file.pointer_mut("/osd/layers").and_then(Value::as_array_mut)
        && let Some(l) = layers.iter_mut().find(|l| l["id"] == own.id.as_str())
    {
        l["anchor"] = serde_json::json!(anchor);
        l["offset"] = serde_json::json!(offset);
    }
    file
}

/// The file's `osd` as written by any version: today's fields, and the single
/// OSD's of earlier ones.
#[derive(Deserialize)]
#[serde(default)]
struct OsdFile {
    enabled: bool,
    hotkey: String,
    show_on: Option<ShowOn>,
    allow: Vec<String>,
    block: Vec<String>,
    style: TextStyle,
    groups: Vec<GroupConfig>,
    layers: Option<Vec<LayerConfig>>,
    fps_signals: bool,
    refresh_ms: u32,
    grave_alerts: bool,
    // Earlier versions'.
    position: Option<Anchor>,
    offset: Option<[i32; 2]>,
    scale: Option<f32>,
    opacity: Option<f32>,
    monitor: Option<String>,
    plate: Option<bool>,
    metrics: Option<Vec<MetricSpec>>,
    only_in_games: bool,
    games: Vec<String>,
}

impl Default for OsdFile {
    fn default() -> Self {
        let d = OsdConfig::default();
        Self {
            enabled: d.enabled,
            hotkey: d.hotkey,
            show_on: None,
            allow: Vec::new(),
            block: Vec::new(),
            style: d.style,
            groups: d.groups,
            layers: None,
            fps_signals: d.fps_signals,
            refresh_ms: d.refresh_ms,
            grave_alerts: d.grave_alerts,
            position: None,
            offset: None,
            scale: None,
            opacity: None,
            monitor: None,
            plate: None,
            metrics: None,
            only_in_games: false,
            games: Vec::new(),
        }
    }
}

impl From<OsdFile> for OsdConfig {
    fn from(f: OsdFile) -> Self {
        let layers = f.layers.unwrap_or_else(|| {
            let d = LayerConfig::metrics("main", "Performance");
            default_layers(LayerConfig {
                anchor: f.position.unwrap_or(d.anchor),
                offset: f.offset.unwrap_or(d.offset),
                scale: f.scale.unwrap_or(d.scale),
                opacity: f.opacity.unwrap_or(d.opacity),
                monitor: f.monitor.clone().unwrap_or(d.monitor.clone()),
                background: if f.plate == Some(false) { Background::bare() } else { d.background.clone() },
                metrics: f.metrics.clone().unwrap_or(d.metrics.clone()),
                ..d
            })
        });
        let (show_on, allow) = match f.show_on {
            Some(s) => (s, f.allow),
            None if f.only_in_games => {
                let mut allow = f.allow;
                allow.extend(f.games);
                (ShowOn::Fullscreen, allow)
            }
            None => (ShowOn::All, f.allow),
        };
        Self {
            enabled: f.enabled,
            hotkey: f.hotkey,
            show_on,
            allow,
            block: f.block,
            style: f.style,
            groups: f.groups,
            layers,
            fps_signals: f.fps_signals,
            refresh_ms: refresh(f.refresh_ms),
            grave_alerts: f.grave_alerts,
        }
    }
}

impl<'de> Deserialize<'de> for OsdConfig {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        OsdFile::deserialize(d).map(Self::from)
    }
}

/* ───────────────────────── Checks ───────────────────────── */

/// The fields `PUT /api/osd` takes.
const FIELDS: &[&str] = &[
    "enabled",
    "hotkey",
    "show_on",
    "allow",
    "block",
    "style",
    "groups",
    "layers",
    "fps_signals",
    "refresh_ms",
    "grave_alerts",
];

fn trimmed(s: &str, max: usize, what: &str) -> Result<String, String> {
    let t = s.trim();
    if t.chars().count() > max {
        return Err(format!("{what} must be at most {max} characters"));
    }
    Ok(t.to_string())
}

fn opt_text(v: &Option<String>, max: usize, what: &str) -> Result<Option<String>, String> {
    match v {
        Some(t) => Ok(Some(trimmed(t, max, what)?).filter(|t| !t.is_empty())),
        None => Ok(None),
    }
}

fn color(text: &str, what: &str) -> Result<String, String> {
    parse_hex(text)
        .map(hex)
        .ok_or_else(|| format!("{what} must be a colour like #ff4040, not {text:?}"))
}

fn size(v: f32, what: &str) -> Result<f32, String> {
    if v.is_finite() && (MIN_SIZE..=MAX_SIZE).contains(&v) {
        Ok((v * 2.0).round() / 2.0)
    } else {
        Err(format!("{what} must be {MIN_SIZE} to {MAX_SIZE} pixels"))
    }
}

fn check_style(s: &TextStyle) -> Result<TextStyle, String> {
    Ok(TextStyle {
        label_color: color(&s.label_color, "the label colour")?,
        value_color: color(&s.value_color, "the value colour")?,
        unit_color: color(&s.unit_color, "the unit colour")?,
        label_size: size(s.label_size, "the label size")?,
        value_size: size(s.value_size, "the value size")?,
        bold: s.bold,
    })
}

/// An item's (`sizes`) or a rule's style, tidied.
fn check_item_style(s: &ItemStyle, sizes: bool) -> Result<ItemStyle, String> {
    let col = |v: &Option<String>, what: &str| v.as_deref().map(|c| color(c, what)).transpose();
    let sz = |v: Option<f32>, what: &str| -> Result<Option<f32>, String> {
        match v {
            Some(_) if !sizes => Err("a rule changes colours and weight, not sizes".into()),
            Some(v) => size(v, what).map(Some),
            None => Ok(None),
        }
    };
    Ok(ItemStyle {
        label_color: col(&s.label_color, "the label colour")?,
        value_color: col(&s.value_color, "the value colour")?,
        unit_color: col(&s.unit_color, "the unit colour")?,
        label_size: sz(s.label_size, "the label size")?,
        value_size: sz(s.value_size, "the value size")?,
        bold: s.bold,
    })
}

/// Checks one list entry and writes it the way it is stored: a built-in metric
/// without anything of its own as its plain id.
fn check_metric(i: usize, m: &MetricSpec) -> Result<MetricSpec, String> {
    let at = |e: String| format!("metrics[{i}]: {e}");
    let builtin = |id: &str| match find_def(id.trim()) {
        Some(d) => Ok(d.id.to_string()),
        None => {
            let known: Vec<&str> = super::block::DEFS.iter().map(|d| d.id).collect();
            Err(at(format!("{id:?} is not one of {}", known.join(", "))))
        }
    };
    match m {
        MetricSpec::Builtin(id) => Ok(MetricSpec::Builtin(builtin(id)?)),
        MetricSpec::Item(s) => {
            let (metric, signal) = match (&s.metric, &s.signal) {
                (Some(id), None) => (Some(builtin(id)?), None),
                (None, Some(name)) => {
                    let name = trimmed(name, MAX_SIGNAL, "signal").map_err(at)?;
                    if name.is_empty() {
                        return Err(at("the signal name is empty".into()));
                    }
                    (None, Some(name))
                }
                _ => return Err(at("give either \"metric\" or \"signal\"".into())),
            };
            if s.rules.len() > MAX_RULES {
                return Err(at(format!("at most {MAX_RULES} rules")));
            }
            let rules = s
                .rules
                .iter()
                .enumerate()
                .map(|(j, r)| {
                    if !r.value.is_finite() {
                        return Err(format!("rules[{j}]: the value must be a number"));
                    }
                    Ok(Rule {
                        op: r.op,
                        value: r.value,
                        style: check_item_style(&r.style, false)
                            .map_err(|e| format!("rules[{j}]: {e}"))?,
                    })
                })
                .collect::<Result<Vec<_>, _>>()
                .map_err(at)?;
            let item = ItemSpec {
                metric,
                signal,
                label: opt_text(&s.label, MAX_LABEL, "label").map_err(at)?,
                unit: opt_text(&s.unit, MAX_UNIT, "unit").map_err(at)?,
                decimals: match s.decimals {
                    Some(d) if d > 3 => return Err(at("decimals must be 0 to 3".into())),
                    d => d,
                },
                style: check_item_style(&s.style, true).map_err(at)?,
                rules,
            };
            // Nothing of its own: the plain id, as earlier versions wrote it.
            if let Some(id) = &item.metric
                && item.label.is_none()
                && item.style.is_empty()
                && item.rules.is_empty()
            {
                return Ok(MetricSpec::Builtin(id.clone()));
            }
            Ok(MetricSpec::Item(item))
        }
        MetricSpec::Other(v) => Err(at(format!(
            "{v} is neither a metric id nor {{\"metric\" or \"signal\", \"label\", \"unit\", \"decimals\", \"style\", \"rules\"}}"
        ))),
    }
}

/// An id: letters, digits, `-` and `_`, up to 32 characters.
fn check_id(id: &str) -> Result<String, String> {
    let id = trimmed(id, MAX_ID, "the id")?;
    if id.is_empty()
        || !id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(format!("the id {id:?} must be letters, digits, - and _"));
    }
    Ok(id)
}

/// A number kept in `lo..=hi`, `or` when it isn't one.
fn clamped(v: f32, lo: f32, hi: f32, or: f32) -> f32 {
    if v.is_finite() { v.clamp(lo, hi) } else { or }
}

fn check_background(b: &Background) -> Result<Background, String> {
    Ok(Background {
        plate: b.plate,
        color: color(&b.color, "background: the colour")?,
        opacity: (clamped(b.opacity, 0.0, 1.0, 0.784) * 1000.0).round() / 1000.0,
        radius: clamped(b.radius, 0.0, MAX_RADIUS, 6.0).round(),
        padding: clamped(b.padding, 0.0, MAX_PADDING, 8.0).round(),
        border_color: color(&b.border_color, "background: the border colour")?,
        border_width: (clamped(b.border_width, 0.0, MAX_BORDER, 0.0) * 2.0).round() / 2.0,
        edge: b.edge,
    })
}

fn check_monitor(m: &str) -> Result<String, String> {
    let m = trimmed(m, MAX_MONITOR, "monitor")?;
    Ok(if m.is_empty() { "foreground".into() } else { m })
}

/// A sound's id; that it is there is for whoever plays it.
fn check_sound(s: &str) -> Result<String, String> {
    let s = trimmed(s, crate::sounds::MAX_ID, "the sound")?;
    Ok(if s.is_empty() { crate::sounds::NONE.into() } else { s })
}

fn check_group(i: usize, g: &GroupConfig) -> Result<GroupConfig, String> {
    let at = |e: String| format!("groups[{i}]: {e}");
    Ok(GroupConfig {
        id: check_id(&g.id).map_err(at)?,
        name: trimmed(&g.name, MAX_NAME, "the name").map_err(at)?,
        enabled: g.enabled,
        parent: g.parent.trim().to_string(),
        anchor: g.anchor,
        offset: g.offset.map(|v| v.clamp(-MAX_OFFSET, MAX_OFFSET)),
        monitor: check_monitor(&g.monitor).map_err(at)?,
        scale: clamped(g.scale, 0.5, 3.0, 1.0),
        opacity: clamped(g.opacity, 0.2, 1.0, 1.0),
        arrange_from: g.arrange_from,
        direction: g.direction,
        gap: clamped(g.gap, 0.0, MAX_GAP, 6.0).round(),
        align: g.align,
        fill: g.fill,
        background_from: g.background_from,
        background: check_background(&g.background).map_err(at)?,
        plates: g.plates,
        // A main group has no group to follow (a sub-group's `group` is its main group's).
        when: if g.when == When::Group && g.parent.trim().is_empty() { When::Always } else { g.when },
        programs: programs(&g.programs, "programs").map_err(at)?,
    })
}

fn check_layer(i: usize, l: &LayerConfig) -> Result<LayerConfig, String> {
    let at = |e: String| format!("layers[{i}]: {e}");
    let id = check_id(&l.id).map_err(at)?;
    if l.kind == LayerKind::Unknown {
        return Err(at("kind must be metrics, now_playing, volume or notifications".into()));
    }
    let name = trimmed(&l.name, MAX_NAME, "the name").map_err(at)?;
    let monitor = check_monitor(&l.monitor).map_err(at)?;
    if l.metrics.len() > MAX_METRICS {
        return Err(at(format!("at most {MAX_METRICS} metrics")));
    }
    let metrics = l
        .metrics
        .iter()
        .enumerate()
        .map(|(j, m)| check_metric(j, m))
        .collect::<Result<_, _>>()
        .map_err(at)?;
    let finite = |v: f32, lo: f32, hi: f32| if v.is_finite() { v.clamp(lo, hi) } else { 1.0 };
    Ok(LayerConfig {
        id,
        name,
        enabled: l.enabled,
        kind: l.kind,
        anchor: l.anchor,
        offset: l.offset.map(|v| v.clamp(-MAX_OFFSET, MAX_OFFSET)),
        monitor,
        scale: finite(l.scale, 0.5, 3.0),
        opacity: finite(l.opacity, 0.2, 1.0),
        background_from: l.background_from,
        background: check_background(&l.background).map_err(at)?,
        cover: l.cover,
        metrics,
        line: l.line,
        alerts: l.alerts,
        windows: l.windows,
        sound: check_sound(&l.sound).map_err(at)?,
        sound_volume: l.sound_volume.clamp(1, 100),
        show: l.show,
        seconds: l.seconds.clamp(MIN_SECONDS, MAX_SECONDS),
        group: l.group.trim().to_string(),
        when: l.when,
        programs: programs(&l.programs, "programs").map_err(at)?,
    })
}

/// A program list tidied: trimmed, without blanks and repeats (in any case).
fn programs(list: &[String], what: &str) -> Result<Vec<String>, String> {
    if list.len() > MAX_PROGRAMS {
        return Err(format!("at most {MAX_PROGRAMS} programs in {what}"));
    }
    let mut out: Vec<String> = Vec::new();
    for p in list {
        let p = trimmed(p, MAX_PROCESS, "a program's name")?;
        if p.contains(['\\', '/']) {
            return Err(format!(
                "{p:?} looks like a path; use just the program's file name, such as \"cs2.exe\""
            ));
        }
        if !p.is_empty() && !out.iter().any(|x| same_program(x, &p)) {
            out.push(p);
        }
    }
    Ok(out)
}

/// Whether two program names are the same program: in any case, `.exe` optional.
pub(crate) fn same_program(a: &str, b: &str) -> bool {
    let bare = |s: &str| {
        let s = s.trim().to_ascii_lowercase();
        s.strip_suffix(".exe").map(str::to_string).unwrap_or(s)
    };
    let (a, b) = (bare(a), bare(b));
    !a.is_empty() && a == b
}

/// A refresh period kept to 250 to 1000 ms, in steps of 250.
pub(crate) fn refresh(ms: u32) -> u32 {
    (ms.clamp(MIN_REFRESH_MS, MAX_REFRESH_MS) + 125) / 250 * 250
}

/// `current` with the fields of `body` replaced (`null` restores a default),
/// checked and tidied: the hotkey written canonically, numbers kept in range.
pub(crate) fn patched(current: &OsdConfig, body: Map<String, Value>) -> Result<OsdConfig, String> {
    let mut merged = match serde_json::to_value(current) {
        Ok(Value::Object(m)) => m,
        _ => Map::new(),
    };
    for (key, value) in body {
        if !FIELDS.contains(&key.as_str()) {
            return Err(format!("unknown setting {key:?}"));
        }
        if value.is_null() {
            merged.remove(&key);
        } else {
            merged.insert(key, value);
        }
    }
    // Strictly today's fields (the file's older ones aren't taken here).
    let mut c = OsdConfig::default();
    let take = |key: &str| merged.get(key).cloned();
    let field = |e: serde_json::Error, key: &str| format!("{key}: {e}");
    if let Some(v) = take("enabled") {
        c.enabled = serde_json::from_value(v).map_err(|e| field(e, "enabled"))?;
    }
    if let Some(v) = take("hotkey") {
        c.hotkey = serde_json::from_value(v).map_err(|e| field(e, "hotkey"))?;
    }
    if let Some(v) = take("show_on") {
        c.show_on = serde_json::from_value(v).map_err(|e| field(e, "show_on"))?;
    }
    if let Some(v) = take("allow") {
        c.allow = serde_json::from_value(v).map_err(|e| field(e, "allow"))?;
    }
    if let Some(v) = take("block") {
        c.block = serde_json::from_value(v).map_err(|e| field(e, "block"))?;
    }
    if let Some(v) = take("style") {
        c.style = serde_json::from_value(v).map_err(|e| field(e, "style"))?;
    }
    if let Some(v) = take("groups") {
        c.groups = serde_json::from_value(v).map_err(|e| field(e, "groups"))?;
    }
    if let Some(v) = take("layers") {
        c.layers = serde_json::from_value(v).map_err(|e| field(e, "layers"))?;
    }
    if let Some(v) = take("fps_signals") {
        c.fps_signals = serde_json::from_value(v).map_err(|e| field(e, "fps_signals"))?;
    }
    if let Some(v) = take("refresh_ms") {
        c.refresh_ms = serde_json::from_value(v).map_err(|e| field(e, "refresh_ms"))?;
    }
    if let Some(v) = take("grave_alerts") {
        c.grave_alerts = serde_json::from_value(v).map_err(|e| field(e, "grave_alerts"))?;
    }
    c.hotkey = Hotkey::parse(&c.hotkey)
        .map_err(|e| format!("hotkey: {e}"))?
        .map(|k| k.to_string())
        .unwrap_or_default();
    c.allow = programs(&c.allow, "allow")?;
    c.block = programs(&c.block, "block")?;
    c.style = check_style(&c.style).map_err(|e| format!("style: {e}"))?;
    if c.layers.len() > MAX_LAYERS {
        return Err(format!("at most {MAX_LAYERS} layers"));
    }
    c.layers = c
        .layers
        .iter()
        .enumerate()
        .map(|(i, l)| check_layer(i, l))
        .collect::<Result<_, _>>()?;
    for (i, l) in c.layers.iter().enumerate() {
        if c.layers[..i].iter().any(|o| o.id == l.id) {
            return Err(format!("layers[{i}]: the id {:?} is used twice", l.id));
        }
    }
    if c.groups.len() > MAX_GROUPS {
        return Err(format!("at most {MAX_GROUPS} groups"));
    }
    c.groups = c
        .groups
        .iter()
        .enumerate()
        .map(|(i, g)| check_group(i, g))
        .collect::<Result<_, _>>()?;
    for (i, g) in c.groups.iter().enumerate() {
        if c.groups[..i].iter().any(|o| o.id == g.id) {
            return Err(format!("groups[{i}]: the id {:?} is used twice", g.id));
        }
    }
    // One level: a main group holds layers and sub-groups, a sub-group only layers.
    for (i, g) in c.groups.iter().enumerate() {
        if g.parent.is_empty() {
            continue;
        }
        let Some(p) = c.groups.iter().find(|p| p.id == g.parent) else {
            return Err(format!("groups[{i}]: there is no group {:?}", g.parent));
        };
        if p.id == g.id {
            return Err(format!("groups[{i}]: a group can't be in itself"));
        }
        if !p.parent.is_empty() {
            return Err(format!(
                "groups[{i}]: {:?} is in a group itself; groups go one level deep",
                p.id
            ));
        }
    }
    for (i, l) in c.layers.iter().enumerate() {
        if !l.group.is_empty() && !c.groups.iter().any(|g| g.id == l.group) {
            return Err(format!("layers[{i}]: there is no group {:?}", l.group));
        }
    }
    c.refresh_ms = refresh(c.refresh_ms);
    Ok(c)
}
