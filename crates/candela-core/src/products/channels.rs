//! What is plugged into a plain LED port: one shared setup for every controller
//! whose port just sends N colours down a wire (a motherboard's ARGB header, a
//! Lighting Node's or Commander PRO's channel, an OpenRGB zone that takes an LED
//! count, ...).
//!
//! Every such port carries the same signal, whoever made the fan or strip on it:
//! so any part that fits `argb` ([`Fit::Argb`], which takes in `corsair_rgb`) can
//! be put on any of them. Each controller keeps its own driver and protocol: the
//! setup only composes its zones, their names and the drawing out of the parts, and
//! sets each port's LED total through the driver's own resize, with the driver's
//! limits ([`Limits`]). Nothing else reaches the device.
//!
//! Per channel, in the order the data line runs through them: parts (a layout and
//! how many of it), or a run of LEDs nobody described (a strip from anywhere).
//!
//! ```json
//! { "channels": [
//!     { "devices": [ { "component": "corsair.rgb.ql120", "count": 3, "leds": 34 },
//!                    { "component": "generic.argb.fan120_8", "count": 2, "leds": 8,
//!                      "fan": "asus_aura_usb:0b05:19af:x/fan2" },
//!                    { "leds": 20 } ] },
//!     { "devices": [] } ] }
//! ```
//!
//! `leds` next to a component is its LED count when it was chosen: a layout that
//! goes missing (its file deleted) is then lit as a plain strip of that
//! many LEDs, so the parts after it on the channel keep their colours. `fan`
//! optionally names the fan header that spins the part (`<device id>/<fan channel
//! id>`): it is only shown with the part. A few parts can have more than one count
//! ([`super::parts::with_leds`]): there `leds` chooses.
//!
//! `turn` (0, 90, 180 or 270 degrees clockwise) and `mirror` (left to right, before
//! the turn) say how the part is mounted. They move its LEDs in the drawing and on
//! the canvas, never their order on the wire, and turning the row on the canvas
//! comes on top.
//!
//! A fan or strip Candela has no layout of is the universal part, described in the
//! entry itself ([`Universal`]):
//!
//! ```json
//! { "component": "generic.universal", "count": 2, "leds": 9, "turn": 90,
//!   "universal": { "kind": "fan", "size_mm": 120, "shape": "centre", "start_deg": 30, "clockwise": false } }
//! ```
//!
//! A version of Candela from before `turn`, `mirror` and `universal` reads past
//! them: it lights the same LEDs, the parts it doesn't know as plain strips.
//!
//! The setup's kind is [`SETUP_KIND`] (`led_channels`); a Lighting Node's or
//! Commander PRO's setup was [`LEGACY_KIND`] (`corsair_channels`) before, with the
//! same value, which is still read.

use super::chain::{Chain, ChainDevice, Naming, ROW_GAP, plain_strip, strip_of};
use super::component::{ComponentDef, ComponentKind, ComponentSet, ComponentSource, FORMAT, Fit, LedGroup, Shape};
use super::drawing::{HeaderItem, LedSpec, Model, ModelBuilder, ZoneSpec};
use super::parts::{FRAME_RADIUS, HUB_RADIUS};
use crate::ZoneInfo;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::Arc;

/// The setup's kind, written from now on.
pub const SETUP_KIND: &str = "led_channels";
/// What a Lighting Node's or Commander PRO's setup was called before; read alike.
pub const LEGACY_KIND: &str = "corsair_channels";
/// Most entries on one channel (iCUE allows six fans on an RGB Fan LED Hub; strips
/// chain on): a bound against nonsense.
pub const MAX_ENTRIES: usize = 16;
/// Most devices one entry repeats.
pub const MAX_COUNT: u8 = 12;
/// Where Candela's generic parts start their ids.
pub const GENERIC_PREFIX: &str = "generic.argb.";
/// The universal part's id in an entry ([`Universal`]).
pub const UNIVERSAL_ID: &str = "generic.universal";
/// The sizes a universal fan may have, in millimetres.
pub const UNIVERSAL_SIZES: [u16; 5] = [80, 92, 120, 140, 200];
/// The shortest and longest universal strip, in millimetres.
pub const MIN_LENGTH_MM: u16 = 20;
pub const MAX_LENGTH_MM: u16 = 5000;
/// The longest name of a universal part, in characters.
pub const MAX_NAME: usize = 60;
/// The longest id a part may have.
const MAX_ID: usize = 64;
/// Most channels a setup may have when its controller's aren't known.
pub const MAX_CHANNELS: usize = 64;
/// The longest `fan` reference.
const MAX_FAN_REF: usize = 200;

/// Whether `kind` is this setup (under its name now or before).
pub fn is_kind(kind: &str) -> bool {
    kind == SETUP_KIND || kind == LEGACY_KIND
}

fn one() -> u8 {
    1
}

fn is_false(b: &bool) -> bool {
    !b
}

fn is_zero(n: &u16) -> bool {
    *n == 0
}

fn yes() -> bool {
    true
}

/// What a universal part is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UniversalKind {
    #[default]
    Fan,
    Strip,
}

/// Where a universal fan's LEDs sit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RingShape {
    /// Round the hub.
    Centre,
    /// Round the frame.
    #[default]
    Frame,
    /// A third of them round the hub, then the rest round the frame.
    Both,
    /// Along the right and the left edge.
    Sides,
}

/// A fan or strip the user describes (the `universal` of an entry with the part
/// [`UNIVERSAL_ID`]; the LED count is the entry's `leds`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Universal {
    #[serde(default)]
    pub kind: UniversalKind,
    /// A fan's side ([`UNIVERSAL_SIZES`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size_mm: Option<u16>,
    /// A strip's length.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub length_mm: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shape: Option<RingShape>,
    /// Where a fan's first LED sits, in degrees clockwise from 12 o'clock.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub start_deg: u16,
    /// Which way a fan's LEDs run, seen from the lit side.
    #[serde(default = "yes")]
    pub clockwise: bool,
    /// What the user calls it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

impl Default for Universal {
    fn default() -> Self {
        Self {
            kind: UniversalKind::Fan,
            size_mm: None,
            length_mm: None,
            shape: None,
            start_deg: 0,
            clockwise: true,
            name: None,
        }
    }
}

/// A strip of `leds` LEDs as long as a common one (60 LEDs a metre).
fn usual_length(leds: u16) -> u16 {
    ((f32::from(leds) * super::chain::PLAIN_PITCH_MM).round() as u16).clamp(MIN_LENGTH_MM, MAX_LENGTH_MM)
}

impl Universal {
    /// Checks it and fills in what it leaves out; what doesn't belong to its kind
    /// goes.
    fn check(&mut self, leds: u16) -> Result<(), String> {
        if self.start_deg >= 360 {
            return Err("start_deg: from 0 to 359".into());
        }
        if let Some(name) = &self.name {
            let name = name.trim();
            if name.chars().count() > MAX_NAME {
                return Err(format!("a name has at most {MAX_NAME} characters"));
            }
            if name.chars().any(char::is_control) {
                return Err("a name can't contain control characters".into());
            }
            self.name = (!name.is_empty()).then(|| name.to_string());
        }
        match self.kind {
            UniversalKind::Fan => {
                let size = *self.size_mm.get_or_insert(120);
                if !UNIVERSAL_SIZES.contains(&size) {
                    return Err(format!("a universal fan of {size} mm: it is one of {UNIVERSAL_SIZES:?}"));
                }
                self.shape.get_or_insert_default();
                self.length_mm = None;
            }
            UniversalKind::Strip => {
                let length = *self.length_mm.get_or_insert_with(|| usual_length(leds));
                if !(MIN_LENGTH_MM..=MAX_LENGTH_MM).contains(&length) {
                    return Err(format!("a universal strip is from {MIN_LENGTH_MM} to {MAX_LENGTH_MM} mm long"));
                }
                (self.size_mm, self.shape) = (None, None);
                (self.start_deg, self.clockwise) = (0, true);
            }
        }
        Ok(())
    }

    /// Its layout with `leds` LEDs. Its id says what it is, so only like ones make a
    /// row.
    fn def(&self, leds: u16) -> ComponentDef {
        let slug: String = self.name.iter().flat_map(|n| n.chars()).map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' }).collect();
        match self.kind {
            UniversalKind::Fan => {
                let size = self.size_mm.unwrap_or(120);
                let shape = self.shape.unwrap_or_default();
                let mut def = generic_fan(u32::from(size), leds);
                def.id = format!("{UNIVERSAL_ID}.fan{size}_{leds}_{}{slug}", format!("{shape:?}").to_lowercase());
                def.groups = self.groups(f32::from(size), shape, leds);
                def.name = self.name.clone().unwrap_or(def.name);
                def
            }
            UniversalKind::Strip => {
                let length = self.length_mm.unwrap_or_else(|| usual_length(leds));
                let name = self.name.clone().unwrap_or_else(|| format!("LED strip {length} mm ({leds} LEDs)"));
                strip_of(&format!("{UNIVERSAL_ID}.strip{length}_{leds}{slug}"), &name, leds, f32::from(length))
            }
        }
    }

    fn groups(&self, s: f32, shape: RingShape, leds: u16) -> Vec<LedGroup> {
        let ring = |name: &str, count: u16, radius: f32| LedGroup {
            name: name.into(),
            shape: Shape::Ring {
                count,
                center: [s / 2.0, s / 2.0],
                radius: mm(radius * s),
                start_deg: f32::from(self.start_deg),
                clockwise: self.clockwise,
            },
            reverse: false,
            led_mm: 4.0,
        };
        let hub = ((f32::from(leds) / 3.0).round() as u16).max(1);
        match shape {
            RingShape::Centre => vec![ring("Hub ring", leds, HUB_RADIUS)],
            RingShape::Both if leds > hub => vec![ring("Hub ring", hub, HUB_RADIUS), ring("Ring", leds - hub, FRAME_RADIUS)],
            RingShape::Frame | RingShape::Both => vec![ring("Ring", leds, FRAME_RADIUS)],
            RingShape::Sides => vec![LedGroup {
                name: "Side".into(),
                shape: Shape::Points { points: self.sides(s, leds) },
                reverse: false,
                led_mm: 4.0,
            }],
        }
    }

    /// `leds` LEDs down the right edge and up the left one, from the one nearest to
    /// the start.
    fn sides(&self, s: f32, leds: u16) -> Vec<[f32; 2]> {
        let right = leds.div_ceil(2);
        let column = |n: u16, i: u16| if n > 1 { 0.12 + 0.76 * f32::from(i) / f32::from(n - 1) } else { 0.5 };
        let mut at: Vec<[f32; 2]> = (0..right).map(|i| [0.95, column(right, i)]).collect();
        at.extend((0..leds - right).map(|i| [0.05, 1.0 - column(leds - right, i)]));
        let away = |p: &[f32; 2]| {
            let deg = (p[0] - 0.5).atan2(0.5 - p[1]).to_degrees() - f32::from(self.start_deg);
            let d = deg.rem_euclid(360.0);
            d.min(360.0 - d)
        };
        // A little apart counts as as near: then the one further on.
        let first = (0..at.len()).fold(0, |best, i| if away(&at[i]) + 0.01 < away(&at[best]) { i } else { best });
        at.rotate_left(first);
        if !self.clockwise {
            at[1..].reverse();
        }
        at.into_iter().map(|p| p.map(|v| mm(v * s))).collect()
    }
}

/// One entry of a channel, in data-line order.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Entry {
    /// `count` parts of one layout, one after the other.
    Component {
        component: String,
        #[serde(default = "one")]
        count: u8,
        /// The layout's LED count when it was chosen (see the module docs).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        leds: Option<u16>,
        /// The fan header that spins it, `<device id>/<fan channel id>` (shown only).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fan: Option<String>,
        /// How it is mounted: turned clockwise by this many degrees (0, 90, 180 or
        /// 270), after `mirror`.
        #[serde(default, skip_serializing_if = "is_zero")]
        turn: u16,
        /// Mirrored left to right.
        #[serde(default, skip_serializing_if = "is_false")]
        mirror: bool,
        /// What a universal part is; only with the part [`UNIVERSAL_ID`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        universal: Option<Universal>,
    },
    /// LEDs nobody described (a strip from another maker): a plain strip.
    Leds {
        leds: u16,
        #[serde(default, skip_serializing_if = "is_zero")]
        turn: u16,
        #[serde(default, skip_serializing_if = "is_false")]
        mirror: bool,
    },
}

impl Entry {
    /// A plain run of `leds` LEDs.
    pub fn run(leds: u16) -> Self {
        Entry::Leds { leds, turn: 0, mirror: false }
    }

    /// The LEDs of one of its parts.
    fn each(&self, set: &ComponentSet) -> usize {
        match self {
            Entry::Component { component, leds, .. } if component == UNIVERSAL_ID => usize::from(leds.unwrap_or(0)),
            Entry::Component { component, leds, .. } => {
                registered(set, component, *leds).map_or_else(|| usize::from(leds.unwrap_or(0)), |d| d.led_count())
            }
            Entry::Leds { leds, .. } => usize::from(*leds),
        }
    }

    /// The layout of one of its parts as it is mounted; `plain` is the id of a run
    /// nobody described.
    fn def(&self, set: &ComponentSet, plain: &str) -> Option<Arc<ComponentDef>> {
        let (def, turn, mirror) = match self {
            Entry::Component { component, leds, turn, mirror, universal, .. } => {
                let def = if component == UNIVERSAL_ID {
                    leds.map(|n| Arc::new(universal.clone().unwrap_or_default().def(n)))
                } else {
                    resolve(set, component, *leds)
                };
                (def?, *turn, *mirror)
            }
            Entry::Leds { leds, turn, mirror } => (plain_strip(plain, &format!("LED strip ({leds} LEDs)"), *leds), *turn, *mirror),
        };
        Some(if turn == 0 && !mirror { def } else { Arc::new(def.turned(turn, mirror)) })
    }
}

/// One LED channel.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Channel {
    #[serde(default)]
    pub devices: Vec<Entry>,
    /// Frames that would ask the port for more than its rating are dimmed to it
    /// (only where the rating is known: [`ChannelLimit::rated_ma`]).
    #[serde(default, skip_serializing_if = "is_false")]
    pub keep_within: bool,
}

/// Every LED channel of one controller.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChannelsSetup {
    #[serde(default)]
    pub channels: Vec<Channel>,
}

/// What one channel takes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelLimit {
    /// Its name on the controller ("Channel 1", "ARGB_HEADER_1").
    pub name: String,
    /// Fewest LEDs the driver takes on it (0 for most; an empty channel is 0).
    #[serde(default)]
    pub min_leds: usize,
    /// Most LEDs on it.
    pub max_leds: usize,
    /// The device decides its size (read from it, never written): the parts must
    /// fit in `max_leds`, and LEDs left over stay a plain run.
    #[serde(default)]
    pub fixed: bool,
    /// The current the maker rates the port for, in mA, where the maker names one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rated_ma: Option<u32>,
}

/// What an LED takes at full white, as Candela estimates it (the count light
/// counts the same: [`crate::count_white`]).
pub const LED_MA: u32 = 50;

/// The current `colors` ask for at [`LED_MA`] an LED at full white, in mA.
pub fn frame_ma(colors: &[crate::Rgb]) -> f32 {
    let sum: u32 = colors.iter().map(|c| u32::from(c.r) + u32::from(c.g) + u32::from(c.b)).sum();
    sum as f32 * LED_MA as f32 / 765.0
}

/// `colors` dimmed so that they ask for no more than `rated_ma`; unchanged when
/// they don't. Returns whether they were dimmed.
pub fn keep_within(colors: &mut [crate::Rgb], rated_ma: u32) -> bool {
    let asks = frame_ma(colors);
    if asks <= rated_ma as f32 {
        return false;
    }
    let share = rated_ma as f32 / asks;
    let dim = |v: u8| (f32::from(v) * share).floor() as u8;
    for c in colors {
        *c = crate::Rgb::new(dim(c.r), dim(c.g), dim(c.b));
    }
    true
}

/// What a controller takes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Limits {
    pub channels: Vec<ChannelLimit>,
    /// Most LEDs on all channels together, where the controller has such a limit.
    pub total_leds: Option<usize>,
}

impl Limits {
    /// `channels` channels named "Channel 1" and on, `channel_leds` LEDs each.
    pub fn new(channels: usize, channel_leds: usize) -> Self {
        Self::named((1..=channels).map(|i| format!("Channel {i}")), channel_leds)
    }

    /// Channels with these names, `channel_leds` LEDs each.
    pub fn named(names: impl IntoIterator<Item = String>, channel_leds: usize) -> Self {
        Self {
            channels: names
                .into_iter()
                .map(|name| ChannelLimit {
                    name,
                    min_leds: 0,
                    max_leds: channel_leds,
                    fixed: false,
                    rated_ma: None,
                })
                .collect(),
            total_leds: None,
        }
    }

    /// The resizable zones of a device as its channels, with their own limits.
    /// Returns the limits and each channel's zone.
    pub fn of_zones(zones: &[ZoneInfo]) -> (Self, Vec<usize>) {
        let mut channels = Vec::new();
        let mut at = Vec::new();
        for (i, z) in zones.iter().enumerate() {
            if let Some([min, max]) = z.resizable {
                channels.push(ChannelLimit {
                    name: z.name.clone(),
                    min_leds: min,
                    max_leds: max,
                    fixed: false,
                    rated_ma: None,
                });
                at.push(i);
            }
        }
        (Self { channels, total_leds: None }, at)
    }

    /// With a limit on all channels together.
    pub fn with_total(mut self, total: Option<usize>) -> Self {
        self.total_leds = total;
        self
    }

    pub fn names(&self) -> Vec<String> {
        self.channels.iter().map(|c| c.name.clone()).collect()
    }

    fn name(&self, ci: usize) -> String {
        self.channels.get(ci).map_or_else(|| format!("Channel {}", ci + 1), |c| c.name.clone())
    }

    /// The limits an editor was given ([`ChannelsSetup::limits_value`]), read back:
    /// how a setup is checked for a device that isn't running. `None` when they
    /// don't say.
    pub fn from_value(v: &Value) -> Option<Self> {
        if let Some(list) = v.get("limits").and_then(Value::as_array) {
            let channels: Vec<ChannelLimit> = list.iter().filter_map(|c| serde_json::from_value(c.clone()).ok()).collect();
            if channels.len() != list.len() {
                return None;
            }
            let total_leds = v.get("total_leds").and_then(Value::as_u64).map(|n| n as usize);
            return Some(Self { channels, total_leds });
        }
        // An older controller's: names and one LED limit.
        let names = v.get("channels")?.as_array()?;
        let max = v.get("channel_leds")?.as_u64()? as usize;
        Some(Self::named(names.iter().map(|n| n.as_str().unwrap_or("Channel").to_string()), max))
    }
}

/// A layout, with `leds` LEDs if that is one of the counts it can have.
fn registered(set: &ComponentSet, id: &str, leds: Option<u16>) -> Option<Arc<ComponentDef>> {
    let r = set.get(id)?;
    let other = leds.filter(|&n| r.source == ComponentSource::BuiltIn && usize::from(n) != r.def.led_count());
    Some(other.and_then(|n| super::parts::with_leds(id, n)).unwrap_or_else(|| Arc::clone(&r.def)))
}

/// The LEDs of a layout, or what the entry remembers of a missing one.
fn resolve(set: &ComponentSet, id: &str, hint: Option<u16>) -> Option<Arc<ComponentDef>> {
    registered(set, id, hint)
        .or_else(|| hint.map(|n| plain_strip(id, &format!("Missing layout {id}"), n)))
}

impl ChannelsSetup {
    /// Each channel one plain run of `leds[i]` LEDs (nothing when 0): the setup of
    /// a controller set up only by LED counts.
    pub fn plain(leds: &[usize]) -> Self {
        Self {
            channels: leds
                .iter()
                .map(|&n| Channel {
                    devices: if n == 0 {
                        Vec::new()
                    } else {
                        vec![Entry::run(u16::try_from(n).unwrap_or(u16::MAX))]
                    },
                    keep_within: false,
                })
                .collect(),
        }
    }

    /// Reads a setup for a controller with `limits`: missing channels are empty,
    /// LED counts of layouts come from `set` (or from the entry, for a layout
    /// that is missing). Refuses what the controller can't take, saying by how
    /// much.
    pub fn parse(value: &Value, limits: &Limits, set: &ComponentSet) -> Result<Self, String> {
        let mut setup: ChannelsSetup =
            serde_json::from_value(value.clone()).map_err(|e| format!("not a channel setup: {e}"))?;
        let n = limits.channels.len();
        if setup.channels.len() > n {
            return Err(format!("{} channels: this controller has {n}", setup.channels.len()));
        }
        // An entry with a part that can't be read as one would pass as a plain run of
        // its LEDs.
        for (ci, ch) in setup.channels.iter().enumerate() {
            for (k, e) in ch.devices.iter().enumerate() {
                if matches!(e, Entry::Leds { .. }) && value["channels"][ci]["devices"][k].get("component").is_some() {
                    return Err(format!("not a channel setup: entry {} of {} is wrong (its part, count, turn or universal)", k + 1, limits.name(ci)));
                }
            }
        }
        setup.channels.resize_with(n, Channel::default);
        for (ci, ch) in setup.channels.iter_mut().enumerate() {
            let lim = &limits.channels[ci];
            let name = &lim.name;
            if ch.devices.len() > MAX_ENTRIES {
                return Err(format!("{name}: at most {MAX_ENTRIES} entries"));
            }
            for e in &mut ch.devices {
                let (Entry::Component { turn, .. } | Entry::Leds { turn, .. }) = e;
                if !matches!(*turn, 0 | 90 | 180 | 270) {
                    return Err(format!("{name}: turned by {turn} degrees: 0, 90, 180 or 270"));
                }
                match e {
                    Entry::Component { component, count, leds, fan, universal, .. } => {
                        if !(1..=MAX_COUNT).contains(count) {
                            return Err(format!("{name}: from 1 to {MAX_COUNT} of each part"));
                        }
                        if let Some(f) = fan {
                            let f2 = f.trim();
                            if f2.is_empty() {
                                *fan = None;
                            } else if f2.len() > MAX_FAN_REF || f2.chars().any(char::is_control) || !f2.contains('/') {
                                return Err(format!("{name}: the fan {f2:?} is not <device id>/<fan channel id>"));
                            } else {
                                *fan = Some(f2.to_string());
                            }
                        }
                        if component.len() > MAX_ID || component.chars().any(char::is_control) {
                            return Err(format!("{name}: a part's id has at most {MAX_ID} characters"));
                        }
                        if component == UNIVERSAL_ID {
                            let n = leds.unwrap_or(0);
                            if n == 0 {
                                return Err(format!("{name}: say how many LEDs the universal part has"));
                            }
                            if usize::from(n) > lim.max_leds {
                                return Err(format!("{name}: a universal part of {n} LEDs: the port takes {}", lim.max_leds));
                            }
                            universal.get_or_insert_default().check(n).map_err(|e| format!("{name}: {e}"))?;
                            continue;
                        }
                        *universal = None;
                        let def = registered(set, component, *leds);
                        match set.get(component) {
                            Some(r) => {
                                // A pump head fits no plain port, but a setup saved with one loads.
                                if !r.def.fits(Fit::Argb) && !r.def.fits(Fit::CorsairRgb) {
                                    return Err(format!(
                                        "{name}: {} isn't a plain ARGB part (its file doesn't list \"argb\" or \"corsair_rgb\" in fits)",
                                        r.def.name
                                    ));
                                }
                                *leds = Some(u16::try_from(def.map_or(0, |d| d.led_count())).unwrap_or(u16::MAX));
                            }
                            None if leds.is_some() => {}
                            None => return Err(format!("{name}: no layout {component}")),
                        }
                    }
                    Entry::Leds { leds, .. } => {
                        if usize::from(*leds) > lim.max_leds {
                            return Err(format!(
                                "{name}: a run of {leds} LEDs is {} over the {} it takes",
                                usize::from(*leds) - lim.max_leds,
                                lim.max_leds
                            ));
                        }
                    }
                }
            }
            // A plain run of no LEDs is nothing.
            ch.devices.retain(|e| !matches!(e, Entry::Leds { leds: 0, .. }));
            // Nothing to keep within where the rating isn't known.
            ch.keep_within &= lim.rated_ma.is_some();
            let used = channel_leds(ch, set);
            if used > lim.max_leds {
                return Err(if lim.fixed {
                    format!(
                        "{name} has {} LEDs (the controller says so; it can't be changed): these parts have {used}, {} too many",
                        lim.max_leds,
                        used - lim.max_leds
                    )
                } else {
                    format!(
                        "{name} has {used} LEDs: {} over the {} it takes",
                        used - lim.max_leds,
                        lim.max_leds
                    )
                });
            }
            if !lim.fixed && used < lim.min_leds {
                return Err(format!("{name} has {used} LEDs: it takes at least {}", lim.min_leds));
            }
        }
        if let Some(total) = limits.total_leds {
            let used: usize = setup.totals(limits, set).iter().sum();
            if used > total {
                return Err(format!(
                    "the channels have {used} LEDs together: {} over the {total} the controller takes",
                    used - total
                ));
            }
        }
        Ok(setup)
    }

    pub fn to_value(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }

    /// The LEDs of channel `ci` when it is one plain run of LEDs or nothing (not one
    /// that is turned or mirrored, which is drawn as a part).
    pub fn plain_leds(&self, ci: usize) -> Option<usize> {
        match self.channels.get(ci).map(|c| c.devices.as_slice()) {
            Some([]) | None => Some(0),
            Some([Entry::Leds { leds, turn: 0, mirror: false }]) => Some(usize::from(*leds)),
            Some(_) => None,
        }
    }

    /// LEDs of the parts on each channel.
    pub fn leds(&self, set: &ComponentSet) -> Vec<usize> {
        self.channels.iter().map(|c| channel_leds(c, set)).collect()
    }

    /// LEDs each channel is set to: its parts', or a fixed channel's own size.
    pub fn totals(&self, limits: &Limits, set: &ComponentSet) -> Vec<usize> {
        self.channels
            .iter()
            .enumerate()
            .map(|(ci, c)| match limits.channels.get(ci) {
                Some(l) if l.fixed => l.max_leds,
                _ => channel_leds(c, set),
            })
            .collect()
    }

    /// Whether channel `ci` is more than its controller's own zone: parts on it,
    /// or a fixed channel that isn't one run of all its LEDs.
    pub fn composes(&self, ci: usize, limits: &Limits) -> bool {
        match self.plain_leds(ci) {
            None => true,
            Some(n) => limits.channels.get(ci).is_some_and(|l| l.fixed && n != l.max_leds && n != 0),
        }
    }

    /// Whether any channel [composes](Self::composes).
    pub fn any_composed(&self, limits: &Limits) -> bool {
        (0..self.channels.len()).any(|ci| self.composes(ci, limits))
    }

    /// Every fan reference, with where it is.
    pub fn fans(&self) -> impl Iterator<Item = (usize, usize, &str)> {
        self.channels.iter().enumerate().flat_map(|(ci, c)| {
            c.devices.iter().enumerate().filter_map(move |(k, e)| match e {
                Entry::Component { fan: Some(f), .. } => Some((ci, k, f.as_str())),
                _ => None,
            })
        })
    }

    /// What looks wrong but is allowed: layouts that are missing.
    pub fn warnings(&self, limits: &Limits, set: &ComponentSet) -> Vec<String> {
        let mut out = Vec::new();
        for (ci, ch) in self.channels.iter().enumerate() {
            for e in &ch.devices {
                if let Entry::Component { component, leds, .. } = e
                    && component != UNIVERSAL_ID
                    && set.get(component).is_none()
                {
                    out.push(format!(
                        "{}: the layout {component} is missing (its file deleted?); it is lit as a plain strip of {} LEDs",
                        limits.name(ci),
                        leds.unwrap_or(0)
                    ));
                }
            }
        }
        out
    }

    /// [`ChannelsSetup::limits_value`] for this setup: with the parts on it that
    /// aren't offered any more (a pump head), so an editor can name them.
    pub fn editor_limits(&self, limits: &Limits, set: &ComponentSet) -> Value {
        let mut v = Self::limits_value(limits, set);
        let used: Vec<&str> = self
            .channels
            .iter()
            .flat_map(|c| &c.devices)
            .filter_map(|e| match e {
                Entry::Component { component, .. } => Some(component.as_str()),
                Entry::Leds { .. } => None,
            })
            .collect();
        if let Some(layouts) = v["layouts"].as_array_mut() {
            layouts.extend(set.iter().filter(|r| used.contains(&r.def.id.as_str()) && !r.def.fits(Fit::Argb)).map(|r| layout_value(&r.def)));
        }
        v
    }

    /// What an editor needs: the channels and what each takes, and the parts to
    /// choose from (every one that fits `argb`, best first).
    pub fn limits_value(limits: &Limits, set: &ComponentSet) -> Value {
        let layouts: Vec<Value> = set.all_for_argb(None).iter().map(|d| layout_value(d)).collect();
        json!({
            "channels": limits.names(),
            // The most any channel takes (what older editors read).
            "channel_leds": limits.channels.iter().map(|c| c.max_leds).max().unwrap_or(0),
            "limits": limits.channels,
            "total_leds": limits.total_leds,
            "max_entries": MAX_ENTRIES,
            "max_count": MAX_COUNT,
            "layouts": layouts,
        })
    }

    /// The parts of channel `ci` in data-line order as chain devices (port
    /// `ci + 1`): each part, a plain run, and on a fixed channel the LEDs the
    /// parts leave as a run of their own.
    fn devices_of(&self, ci: usize, limits: &Limits, set: &ComponentSet) -> Vec<ChainDevice> {
        let Some(ch) = self.channels.get(ci) else { return Vec::new() };
        let port = u8::try_from(ci + 1).ok();
        let label = limits.name(ci);
        let mut out = Vec::new();
        let mut position = 0;
        for (k, e) in ch.devices.iter().enumerate() {
            let count = match e {
                Entry::Component { count, .. } => usize::from(*count),
                Entry::Leds { .. } => 1,
            };
            let def = e.def(set, &format!("plain.channel{}.{}", ci + 1, k + 1));
            let Some(def) = def else { continue };
            for _ in 0..count {
                position += 1;
                out.push(ChainDevice::new(def.name.clone(), position, port, Arc::clone(&def)).on_channel(label.clone()));
            }
        }
        if let Some(l) = limits.channels.get(ci).filter(|l| l.fixed) {
            let rest = l.max_leds.saturating_sub(channel_leds(ch, set));
            if rest > 0 {
                let n = u16::try_from(rest).unwrap_or(u16::MAX);
                let def = plain_strip(&format!("plain.channel{}.rest", ci + 1), &format!("Rest of the channel ({n} LEDs)"), n);
                out.push(ChainDevice::new(def.name.clone(), position + 1, port, def).on_channel(label));
            }
        }
        out
    }

    /// Every channel's parts in data-line order, drawn as `product` (a controller
    /// that is all channels: a Lighting Node). A channel that is one plain run of
    /// LEDs (or nothing) keeps its zone named after the channel ("Channel 1");
    /// every other part is a zone of its own, "Channel 1 · 2 · QL120 RGB".
    pub fn chain(&self, product: &'static str, limits: &Limits, set: &ComponentSet) -> Chain {
        let mut devices = Vec::new();
        for ci in 0..self.channels.len() {
            let port = u8::try_from(ci + 1).ok();
            let label = limits.name(ci);
            if !self.composes(ci, limits) {
                let n = self.totals(limits, set)[ci];
                let def = plain_strip(&format!("plain.channel{}", ci + 1), "LED strip", u16::try_from(n).unwrap_or(u16::MAX));
                devices.push(ChainDevice::new("LED strip", 1, port, def).labelled(label));
                continue;
            }
            devices.extend(self.devices_of(ci, limits, set));
        }
        Chain::new(product, Naming::Channels, devices)
    }

    /// The zones and drawing of a controller whose own model is `base`, channel
    /// `ci` being its zone `channel_zones[ci]` (already set to the channel's LED
    /// total): every other zone stays as it is, and each channel that
    /// [composes](Self::composes) becomes a zone per part, drawn in rows below the
    /// controller's drawing ("ARGB_HEADER_1 · 2 · QL120 RGB"). Channels that are one
    /// run keep their zone, which no longer takes an LED count of its own (the
    /// setup sets it). The LEDs stay in the same order, so frames are unchanged.
    ///
    /// A motherboard stays as big as it is: the parts hang below it as items of
    /// their own ([`super::Drawing::headers`]), not as rows of the board.
    pub fn compose(&self, base: &Model, channel_zones: &[usize], limits: &Limits, set: &ComponentSet) -> Model {
        let composed: Vec<usize> = (0..channel_zones.len()).filter(|&ci| self.composes(ci, limits)).collect();
        let mut devices = Vec::new();
        // Chain devices of each composed channel, by channel.
        let mut of_channel: Vec<std::ops::Range<usize>> = vec![0..0; channel_zones.len()];
        for &ci in &composed {
            let list = self.devices_of(ci, limits, set);
            of_channel[ci] = devices.len()..devices.len() + list.len();
            devices.extend(list);
        }
        // Only its layout and names are used: the base's drawing shows the product.
        let chain = Chain::new("generic.controller", Naming::Channels, devices);
        let layout = chain.layout();
        let [bw, bh] = base.drawing.size_mm;
        let board = base.drawing.is_board();
        // Below the controller, or below the chains hanging on a board already.
        let hanging = base.drawing.zones.iter().enumerate().filter(|(zi, z)| {
            board && z.count > 0 && base.drawing.hangs(*zi) && !channel_zones.iter().enumerate().any(|(ci, z)| z == zi && composed.contains(&ci))
        });
        let dy = hanging.map(|(_, z)| z.rect_mm[1] + z.rect_mm[3]).fold(bh, f32::max) + ROW_GAP;
        let size = if board || composed.is_empty() || layout.empty {
            [bw, bh]
        } else {
            [bw.max(layout.size[0]), dy + layout.size[1]]
        };
        let mut b = ModelBuilder::new(&base.drawing.product.id, size);
        b.product_ref(base.drawing.product.clone(), base.drawing.exact);
        // How big the drawing was with the parts in the board's own box.
        let old = base.drawing.old_mm.unwrap_or([bw, bh]);
        b.old_mm(if board && !composed.is_empty() && !layout.empty {
            Some([bw.max(layout.size[0]), old[1] + ROW_GAP + layout.size[1]])
        } else {
            base.drawing.old_mm
        });
        if let Some(s) = &base.drawing.screen {
            b.screen(s.clone());
        }
        for s in &base.drawing.slots {
            b.slot(&s.kind, s.name.clone(), s.rect_mm);
        }
        // Where each zone of the base goes.
        let channel_of = |zi: usize| channel_zones.iter().position(|&z| z == zi);
        let mut new_index = Vec::with_capacity(base.zones.len());
        let mut next = 0;
        for zi in 0..base.zones.len() {
            new_index.push(next);
            next += match channel_of(zi) {
                Some(ci) if composed.contains(&ci) => of_channel[ci].len(),
                _ => 1,
            };
        }
        let replaced = |zi: usize| channel_of(zi).is_some_and(|ci| composed.contains(&ci));
        for p in &base.drawing.paths {
            match p.zone {
                None => {
                    b.path(p.role, p.lod, p.d.clone());
                }
                Some(z) if !replaced(usize::from(z)) => {
                    if let Some(&n) = new_index.get(usize::from(z)) {
                        b.zone_path(n, p.role, p.lod, p.d.clone());
                    }
                }
                Some(_) => {}
            }
        }
        // The rows each composed channel's parts make.
        let mut part_rows: Vec<(String, std::ops::Range<usize>)> = Vec::new();
        let mut headers: Vec<HeaderItem> = Vec::new();
        for (zi, info) in base.zones.iter().enumerate() {
            match channel_of(zi) {
                Some(ci) if composed.contains(&ci) => {
                    let range = of_channel[ci].clone();
                    let lit = layout.rows.iter().zip(&layout.drawn).filter(|(r, drawn)| **drawn && range.contains(&r.start)).count();
                    for (row, drawn) in layout.rows.iter().zip(&layout.drawn) {
                        if row.start >= range.start && row.end <= range.end {
                            let first = new_index[zi] + (row.start - range.start);
                            for i in row.clone() {
                                let [x, y] = layout.at[i];
                                chain.add_device(&mut b, i, [x, y + dy], *drawn);
                            }
                            if board && *drawn {
                                let header = limits.name(ci);
                                let name = chain.row_name(row);
                                // Several things on one header are told apart by their places on it.
                                let label = if lit > 1 {
                                    name.strip_prefix(&format!("{header} · ")).unwrap_or(&name).to_string()
                                } else {
                                    chain.devices[row.start].name.clone()
                                };
                                headers.push(HeaderItem {
                                    name,
                                    header,
                                    label,
                                    zone: u16::try_from(first).unwrap_or(u16::MAX),
                                    zones: u16::try_from(row.len()).unwrap_or(u16::MAX),
                                });
                            }
                            part_rows.push((chain.row_name(row), first..first + row.len()));
                        }
                    }
                }
                ci => {
                    let spec = copy_zone(base, zi, info, ci.is_none());
                    b.zone(spec);
                }
            }
        }
        if board {
            for g in &base.drawing.headers {
                let zi = usize::from(g.zone);
                if !replaced(zi) {
                    headers.push(HeaderItem {
                        zone: u16::try_from(new_index.get(zi).copied().unwrap_or(next)).unwrap_or(u16::MAX),
                        ..g.clone()
                    });
                }
            }
            headers.sort_by_key(|g| g.zone);
            // The same fans on two headers: each by its whole name.
            let labels: Vec<String> = headers.iter().map(|g| g.label.clone()).collect();
            for g in &mut headers {
                if labels.iter().filter(|l| **l == g.label).count() > 1 {
                    g.label = g.name.clone();
                }
            }
            for g in headers {
                b.header(g);
            }
            return b.build();
        }
        // Groups: the base's own, stretched over the parts that replaced a zone in
        // them; else the base's zones and each row of parts, each a piece of its own.
        let remap = |z: usize| new_index.get(z).copied().unwrap_or(next);
        if !base.drawing.groups.is_empty() {
            for g in &base.drawing.groups {
                let (a, e) = (usize::from(g.zone), usize::from(g.zone) + usize::from(g.zones));
                b.group(g.name.clone(), remap(a)..remap(e));
            }
        } else if !part_rows.is_empty() {
            let mut pieces: Vec<(String, std::ops::Range<usize>)> = Vec::new();
            let mut run: Option<std::ops::Range<usize>> = None;
            let mut runs = Vec::new();
            for (zi, &n) in new_index.iter().enumerate().take(base.zones.len()) {
                if replaced(zi) {
                    if let Some(r) = run.take() {
                        runs.push(r);
                    }
                } else {
                    run = Some(run.map_or(n..n + 1, |r| r.start..n + 1));
                }
            }
            runs.extend(run);
            let product = base.drawing.product.name.clone();
            let many = runs.len() > 1;
            for (k, r) in runs.into_iter().enumerate() {
                let name = if many { format!("{product} · {}", k + 1) } else { product.clone() };
                pieces.push((name, r));
            }
            pieces.extend(part_rows);
            pieces.sort_by_key(|(_, r)| r.start);
            if pieces.len() > 1 {
                for (name, r) in pieces {
                    b.group(name, r);
                }
            }
        }
        b.build()
    }
}

/// Zone `zi` of `base` as the builder takes it; a channel's zone no longer takes
/// an LED count of its own.
fn copy_zone(base: &Model, zi: usize, info: &ZoneInfo, keep_resizable: bool) -> ZoneSpec {
    let dz = &base.drawing.zones[zi];
    let leds = base.drawing.leds[dz.start..dz.start + dz.count]
        .iter()
        .map(|l| LedSpec {
            x: l.x,
            y: l.y,
            w: l.w,
            h: l.h,
            shape: l.shape,
            copies: l.copies.clone(),
        })
        .collect();
    let mut spec = ZoneSpec::new(dz.name.clone(), dz.rect_mm, leds).mount(dz.mount.as_deref()).names(info.led_names.clone());
    spec.product = dz.product.clone();
    if keep_resizable {
        spec.resizable = info.resizable;
    }
    spec
}

/// A layout as an editor's list has it.
fn layout_value(d: &ComponentDef) -> Value {
    json!({
        "id": d.id,
        "name": d.name,
        "vendor": d.vendor,
        "kind": d.kind,
        "leds": d.led_count(),
        "size_mm": d.size_mm,
        "generic": d.id.starts_with(GENERIC_PREFIX),
    })
}

/// LEDs of the parts on one channel.
fn channel_leds(ch: &Channel, set: &ComponentSet) -> usize {
    ch.devices
        .iter()
        .map(|e| match e {
            Entry::Component { count, .. } => e.each(set) * usize::from(*count),
            Entry::Leds { leds, .. } => usize::from(*leds),
        })
        .sum()
}

/// A device's own zones and drawing as the base of [`ChannelsSetup::compose`]: its
/// drawing when it has one that matches its zones, else the generic one made from
/// them.
pub fn base_model(kind: crate::DeviceKind, zones: &[ZoneInfo], drawing: Option<super::Drawing>) -> Model {
    let drawing = drawing
        .filter(|d| d.zones.len() == zones.len() && d.zones.iter().zip(zones).all(|(d, z)| d.count == z.led_count))
        .unwrap_or_else(|| super::generic::drawing(kind, zones));
    Model {
        zones: zones.to_vec(),
        drawing,
    }
}

/// The sizes of Candela's generic fans.
const GENERIC_SIZES: [u32; 2] = [120, 140];
/// The LED counts of Candela's generic fans: those a Commander CORE's fan port
/// has a type code for (8, 12, 16; so they are offered there too) and 24, for
/// denser rings. They describe no product: one ring round the frame, the first
/// LED at 12 o'clock, clockwise. Any other count is a plain run, or a component of
/// the user's own.
pub const GENERIC_FAN_LEDS: [u16; 4] = [8, 12, 16, 24];

/// Candela's generic ARGB parts (`generic.argb.fan120_8`, ...): fans drawn as one
/// ring of LEDs, which fit any plain port.
pub fn generic_parts() -> Vec<ComponentDef> {
    GENERIC_SIZES.iter().flat_map(|&size| GENERIC_FAN_LEDS.map(|leds| generic_fan(size, leds))).collect()
}

fn mm(v: f32) -> f32 {
    (v * 100.0).round() / 100.0
}

fn generic_fan(size: u32, leds: u16) -> ComponentDef {
    let s = size as f32;
    ComponentDef {
        format: FORMAT.to_string(),
        id: format!("{GENERIC_PREFIX}fan{size}_{leds}"),
        name: format!("ARGB fan {size} mm, {leds} LEDs"),
        vendor: "Generic".into(),
        kind: ComponentKind::Fan,
        size_mm: [s, s],
        groups: vec![LedGroup {
            name: "Ring".into(),
            shape: Shape::Ring {
                count: leds,
                center: [s / 2.0, s / 2.0],
                radius: mm(FRAME_RADIUS * s),
                start_deg: 0.0,
                clockwise: true,
            },
            reverse: false,
            led_mm: 4.0,
        }],
        fits: vec![Fit::Argb.text()],
        description: format!(
            "A plain ARGB fan with {leds} LEDs in one ring, for a fan Candela has no layout of. Where a real fan's first LED sits and which way its LEDs run differ from fan to fan: turn the part on the canvas, or copy this layout and change where the ring starts."
        ),
        author: "Candela".into(),
        version: 1,
        mount: None,
        copies: Vec::new(),
        upright: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::products::ProductModel;
    use crate::products::component::ComponentSource;
    use crate::products::testing::assert_consistent;
    use crate::{DeviceKind, ZoneLayout};

    fn fan(id: &str, leds: u16, fits: &[&str]) -> ComponentDef {
        let json = json!({
            "id": id, "name": id.to_uppercase(), "vendor": "Corsair", "size_mm": [120, 120],
            "groups": [{ "name": "Ring", "shape": "ring", "count": leds, "center": [60, 60], "radius": 50 }],
            "fits": fits,
        });
        ComponentDef::parse(&json.to_string()).unwrap()
    }

    fn set() -> ComponentSet {
        let mut s = ComponentSet::default();
        s.add(fan("t.ql", 34, &["corsair_rgb"]), ComponentSource::BuiltIn);
        s.add(fan("t.ll", 16, &["corsair_rgb"]), ComponentSource::BuiltIn);
        s.add(fan("t.link_only", 34, &["corsair_icue_link:1"]), ComponentSource::BuiltIn);
        s.add(fan("t.generic8", 8, &["argb"]), ComponentSource::BuiltIn);
        s.add(fan("t.wireless", 20, &["lianli_wireless:5"]), ComponentSource::BuiltIn);
        s
    }

    #[test]
    fn a_channel_of_fans_and_a_strip_makes_a_zone_per_device() {
        let limits = Limits::new(2, 204);
        let set = set();
        let v = json!({ "channels": [{ "devices": [{ "component": "t.ql", "count": 3 }, { "leds": 20 }] }] });
        let s = ChannelsSetup::parse(&v, &limits, &set).unwrap();
        assert_eq!(s.channels.len(), 2, "the missing channel is empty");
        assert_eq!(s.leds(&set), [3 * 34 + 20, 0]);
        assert_eq!(s.plain_leds(0), None);
        assert_eq!(s.plain_leds(1), Some(0));
        assert_eq!(s.to_value()["channels"][0]["devices"][0]["leds"], 34);
        let m = s.chain("t.node", &limits, &set).model();
        assert_consistent(&m);
        let zones: Vec<(&str, usize)> = m.zones.iter().map(|z| (z.name.as_str(), z.led_count)).collect();
        assert_eq!(
            zones,
            [
                ("Channel 1 · 1 · T.QL", 34),
                ("Channel 1 · 2 · T.QL", 34),
                ("Channel 1 · 3 · T.QL", 34),
                ("Channel 1 · 4 · LED strip (20 LEDs)", 20),
                ("Channel 2", 0),
            ]
        );
        let groups: Vec<&str> = m.drawing.groups.iter().map(|g| g.name.as_str()).collect();
        assert_eq!(groups, ["Channel 1 · T.QL · 1–3", "Channel 1 · LED strip (20 LEDs) · 4"]);
    }

    #[test]
    fn a_corsair_fan_a_generic_fan_and_a_plain_run_share_a_channel() {
        let limits = Limits::named(["ARGB_HEADER_1".to_string()], 120);
        let set = set();
        let v = json!({ "channels": [{ "devices": [
            { "component": "t.ll", "count": 2 },
            { "component": "t.generic8", "fan": " board/fan2 " },
            { "leds": 30 }
        ] }] });
        let s = ChannelsSetup::parse(&v, &limits, &set).unwrap();
        assert_eq!(s.leds(&set), [2 * 16 + 8 + 30]);
        assert_eq!(s.fans().collect::<Vec<_>>(), [(0, 1, "board/fan2")], "trimmed and kept");
        let m = s.chain("t.board", &limits, &set).model();
        assert_consistent(&m);
        let names: Vec<&str> = m.zones.iter().map(|z| z.name.as_str()).collect();
        assert_eq!(names, ["ARGB_HEADER_1 · 1 · T.LL", "ARGB_HEADER_1 · 2 · T.LL", "ARGB_HEADER_1 · 3 · T.GENERIC8", "ARGB_HEADER_1 · 4 · LED strip (30 LEDs)"]);
        // Parts made only for a LINK hub or a wireless controller aren't plain ARGB.
        for id in ["t.link_only", "t.wireless"] {
            let e = ChannelsSetup::parse(&json!({ "channels": [{ "devices": [{ "component": id }] }] }), &limits, &set).unwrap_err();
            assert!(e.contains("isn't a plain ARGB part"), "{e}");
        }
        let e = ChannelsSetup::parse(&json!({ "channels": [{ "devices": [{ "component": "t.ll", "fan": "nothing" }] }] }), &limits, &set).unwrap_err();
        assert!(e.contains("<device id>/<fan channel id>"), "{e}");
    }

    #[test]
    fn plain_channels_keep_their_names_and_counts() {
        let limits = Limits::new(2, 204);
        let set = set();
        let s = ChannelsSetup::plain(&[40, 0]);
        assert_eq!(s.plain_leds(0), Some(40));
        assert!(!s.any_composed(&limits));
        let m = s.chain("t.node", &limits, &set).model();
        assert_consistent(&m);
        let zones: Vec<(&str, usize)> = m.zones.iter().map(|z| (z.name.as_str(), z.led_count)).collect();
        assert_eq!(zones, [("Channel 1", 40), ("Channel 2", 0)]);
        let back = ChannelsSetup::parse(&json!({ "channels": [{ "devices": [{ "leds": 0 }] }] }), &limits, &set).unwrap();
        assert!(back.channels[0].devices.is_empty());
    }

    #[test]
    fn what_the_controller_cant_take_is_refused_by_how_much() {
        let limits = Limits::new(1, 204);
        let set = set();
        let bad = |v: Value, limits: &Limits, needle: &str| {
            let e = ChannelsSetup::parse(&v, limits, &set).unwrap_err();
            assert!(e.contains(needle), "{e:?} should mention {needle:?}");
        };
        bad(json!({ "channels": [{}, {}] }), &limits, "this controller has 1");
        bad(json!({ "channels": [{ "devices": [{ "component": "t.ql", "count": 7 }] }] }), &limits, "238 LEDs: 34 over the 204");
        bad(json!({ "channels": [{ "devices": [{ "component": "t.ql", "count": 0 }] }] }), &limits, "from 1 to");
        bad(json!({ "channels": [{ "devices": [{ "component": "t.nope" }] }] }), &limits, "no layout t.nope");
        bad(json!({ "channels": [{ "devices": [{ "leds": 300 }] }] }), &limits, "96 over the 204");
        bad(json!({ "channels": "x" }), &limits, "not a channel setup");
        bad(json!({ "channels": [{ "mode": "single", "direction": "clockwise" }] }), &limits, "not a channel setup");
        // A total over the channels.
        let total = Limits::new(2, 120).with_total(Some(150));
        bad(json!({ "channels": [{ "devices": [{ "leds": 100 }] }, { "devices": [{ "leds": 60 }] }] }), &total, "160 LEDs together: 10 over the 150");
        // A least count.
        let mut least = Limits::new(1, 100);
        least.channels[0].min_leds = 6;
        bad(json!({ "channels": [{ "devices": [{ "leds": 4 }] }] }), &least, "at least 6");
        // A fixed channel takes parts up to its size, no more.
        let mut fixed = Limits::new(1, 40);
        fixed.channels[0].fixed = true;
        bad(json!({ "channels": [{ "devices": [{ "component": "t.ll", "count": 3 }] }] }), &fixed, "48, 8 too many");
    }

    #[test]
    fn a_fixed_channel_keeps_its_size_and_shows_the_rest_as_a_run() {
        let mut limits = Limits::new(1, 40);
        limits.channels[0].fixed = true;
        let set = set();
        let s = ChannelsSetup::parse(&json!({ "channels": [{ "devices": [{ "component": "t.ll", "count": 2 }] }] }), &limits, &set).unwrap();
        assert_eq!(s.totals(&limits, &set), [40]);
        assert!(s.composes(0, &limits));
        let m = s.chain("t.razer", &limits, &set).model();
        assert_consistent(&m);
        assert_eq!(m.zones.iter().map(|z| z.led_count).collect::<Vec<_>>(), [16, 16, 8]);
        assert_eq!(m.zones[2].name, "Channel 1 · 3 · Rest of the channel (8 LEDs)");
        // All of it, or nothing set up, is the channel as the device has it.
        assert!(!ChannelsSetup::plain(&[40]).composes(0, &limits));
        assert!(!ChannelsSetup::plain(&[0]).composes(0, &limits));
    }

    #[test]
    fn a_missing_layout_is_lit_by_its_remembered_count() {
        let limits = Limits::new(1, 204);
        let set = set();
        let v = json!({ "channels": [{ "devices": [{ "component": "lib.gone", "count": 2, "leds": 9 }, { "component": "t.ll" }] }] });
        let s = ChannelsSetup::parse(&v, &limits, &set).unwrap();
        assert_eq!(s.leds(&set), [2 * 9 + 16]);
        assert_eq!(s.warnings(&limits, &set).len(), 1);
        let m = s.chain("t.node", &limits, &set).model();
        assert_consistent(&m);
        assert_eq!(m.zones.iter().map(|z| z.led_count).collect::<Vec<_>>(), [9, 9, 16]);
    }

    #[test]
    fn the_editor_gets_every_plain_part_and_its_limits_come_back() {
        let limits = Limits::named(["A".to_string(), "B".to_string()], 120).with_total(Some(200));
        let v = ChannelsSetup::limits_value(&limits, &set());
        assert_eq!(v["channels"], json!(["A", "B"]));
        assert_eq!(v["channel_leds"], 120);
        assert_eq!(v["total_leds"], 200);
        let ids: Vec<&str> = v["layouts"].as_array().unwrap().iter().map(|l| l["id"].as_str().unwrap()).collect();
        assert_eq!(ids, ["t.ql", "t.ll", "t.generic8"], "corsair_rgb parts are plain ARGB parts; LINK and wireless ones aren't");
        assert_eq!(Limits::from_value(&v), Some(limits));
        // An older controller's limits: names and one maximum.
        let old = json!({ "channels": ["Channel 1", "Channel 2"], "channel_leds": 204, "layouts": [] });
        assert_eq!(Limits::from_value(&old), Some(Limits::new(2, 204)));
        assert_eq!(Limits::from_value(&json!({})), None);
    }

    #[test]
    fn a_saved_corsair_channels_setup_still_reads_and_checks_against_real_limits() {
        // As a Commander PRO saved it before the setup was shared.
        let saved = json!({ "channels": [{ "devices": [{ "component": "corsair.rgb.ql120", "count": 2, "leds": 34 }, { "leds": 10 }] }, { "devices": [] }] });
        let limits = ChannelsSetup::limits_value(&Limits::new(2, 204), &crate::products::component::registry());
        let back = crate::products::check_setup(LEGACY_KIND, &saved, Some(&limits)).unwrap();
        assert_eq!(back, saved);
        assert_eq!(crate::products::check_setup(SETUP_KIND, &saved, Some(&limits)).unwrap(), saved);
        // A board with one 120-LED header: the same setup is refused.
        let small = ChannelsSetup::limits_value(&Limits::new(1, 60), &crate::products::component::registry());
        let e = crate::products::check_setup(SETUP_KIND, &saved, Some(&small)).unwrap_err();
        assert!(e.contains("this controller has 1"), "{e}");
        let one = json!({ "channels": [{ "devices": [{ "component": "corsair.rgb.ql120", "count": 2 }] }] });
        let e = crate::products::check_setup(SETUP_KIND, &one, Some(&small)).unwrap_err();
        assert!(e.contains("68 LEDs: 8 over the 60"), "{e}");
        // Without limits, only what doesn't depend on the device.
        assert!(crate::products::check_setup(SETUP_KIND, &one, None).is_ok());
        assert!(crate::products::check_setup(SETUP_KIND, &json!({ "channels": [{ "devices": [{ "component": "nope" }] }] }), None).is_err());
    }

    fn one(entry: Value) -> Value {
        json!({ "channels": [{ "devices": [entry] }] })
    }

    /// The LEDs of the drawing, to 0.1 mm.
    fn spots(v: &Value, max: usize) -> Vec<[i32; 2]> {
        let (limits, set) = (Limits::new(1, max), ComponentSet::with_builtins());
        let s = ChannelsSetup::parse(v, &limits, &set).unwrap_or_else(|e| panic!("{v}: {e}"));
        let m = s.chain("t.node", &limits, &set).model();
        assert_consistent(&m);
        m.drawing.leds.iter().map(|l| [(l.x * 10.0).round() as i32, (l.y * 10.0).round() as i32]).collect()
    }

    #[test]
    fn a_turned_or_mirrored_entry_moves_its_leds_and_nothing_else() {
        let (limits, set) = (Limits::new(1, 204), ComponentSet::with_builtins());
        let plain = one(json!({ "component": "corsair.rgb.ql120", "count": 2 }));
        let turned = one(json!({ "component": "corsair.rgb.ql120", "count": 2, "turn": 90, "mirror": true }));
        let (a, b) = (ChannelsSetup::parse(&plain, &limits, &set).unwrap(), ChannelsSetup::parse(&turned, &limits, &set).unwrap());
        assert_eq!((a.leds(&set), b.leds(&set)), (vec![68], vec![68]));
        assert!(a.to_value()["channels"][0]["devices"][0].get("turn").is_none(), "an old entry is saved as before");
        assert_eq!(b.to_value()["channels"][0]["devices"][0]["turn"], 90);
        let (ma, mb) = (a.chain("t.node", &limits, &set).model(), b.chain("t.node", &limits, &set).model());
        // Names, groups and the box stay, so a saved place on the canvas does too.
        let names = |m: &Model| m.zones.iter().map(|z| (z.name.clone(), z.led_count, z.led_names.clone())).collect::<Vec<_>>();
        assert_eq!(names(&ma), names(&mb));
        assert_eq!((&ma.drawing.size_mm, &ma.drawing.groups), (&mb.drawing.size_mm, &mb.drawing.groups));
        let (sa, sb) = (spots(&plain, 204), spots(&turned, 204));
        for (i, (a, b)) in sa.iter().zip(&sb).enumerate() {
            let x0 = if i < 34 { 0 } else { 1200 };
            // Mirrored, then a quarter turn clockwise: (x, y) → (120 − y, 120 − x).
            assert!((b[0] - x0 - (1200 - a[1])).abs() <= 1 && (b[1] - (1200 - (a[0] - x0))).abs() <= 1, "LED {i}: {a:?} {b:?}");
        }
        assert_eq!(spots(&one(json!({ "component": "corsair.rgb.ql120", "count": 2, "turn": 0, "mirror": false })), 204), sa);
        // A turned plain run is drawn as a part; the plain one stays the channel's own.
        let run = |e: Value| ChannelsSetup::parse(&one(e), &limits, &set).unwrap();
        assert!(!run(json!({ "leds": 20 })).composes(0, &limits));
        let upright = run(json!({ "leds": 20, "turn": 270 }));
        assert!(upright.composes(0, &limits));
        let m = upright.chain("t.node", &limits, &set).model();
        assert!(m.drawing.size_mm[1] > 300.0 && m.drawing.leds[0].y > m.drawing.leds[19].y, "its first LED is at the bottom");
        assert!(m.drawing.leds[0].h > m.drawing.leds[0].w);
    }

    #[test]
    fn a_universal_part_is_what_its_entry_says() {
        let fan = |leds: u16, more: Value| {
            let mut u = json!({ "kind": "fan" });
            u.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            one(json!({ "component": UNIVERSAL_ID, "leds": leds, "universal": u }))
        };
        // The frame shape is today's generic fan.
        assert_eq!(spots(&fan(16, json!({})), 120), spots(&one(json!({ "component": "generic.argb.fan120_16" })), 120));
        let from_9 = spots(&fan(4, json!({ "shape": "centre", "start_deg": 270, "clockwise": false })), 120);
        assert_eq!(from_9, [[396, 600], [600, 804], [804, 600], [600, 396]], "from 9 o'clock anticlockwise");
        assert_eq!(spots(&fan(9, json!({ "shape": "both", "size_mm": 200 })), 120).len(), 9);
        let sides = spots(&fan(5, json!({ "shape": "sides" })), 120);
        assert_eq!(sides, [[1140, 144], [1140, 600], [1140, 1056], [60, 1056], [60, 144]]);
        let sides = spots(&fan(5, json!({ "shape": "sides", "start_deg": 225, "clockwise": false })), 120);
        assert_eq!(sides, [[60, 1056], [1140, 1056], [1140, 600], [1140, 144], [60, 144]]);
        for shape in ["centre", "frame", "both", "sides"] {
            for leds in [1, 2, 3, 120] {
                assert_eq!(spots(&fan(leds, json!({ "shape": shape })), 120).len(), usize::from(leds));
            }
        }
        let strip = |leds: u16, u: Value| one(json!({ "component": UNIVERSAL_ID, "leds": leds, "universal": u }));
        assert_eq!(spots(&strip(3, json!({ "kind": "strip", "length_mm": 300 })), 120), [[500, 70], [1500, 70], [2500, 70]]);
        for (leds, length) in [(1, 5000), (120, 20), (3, 5000), (120, 5000)] {
            let (limits, set) = (Limits::new(1, 120), ComponentSet::with_builtins());
            let s = ChannelsSetup::parse(&strip(leds, json!({ "kind": "strip", "length_mm": length })), &limits, &set).unwrap();
            let m = s.chain("t.node", &limits, &set).model();
            assert_consistent(&m);
            assert!(m.drawing.size_mm.iter().all(|&v| v <= 1001.0), "{leds} on {length}: {:?}", m.drawing.size_mm);
        }

        // What is saved says it whole; what doesn't belong goes.
        let (limits, set) = (Limits::new(1, 120), ComponentSet::with_builtins());
        let v = strip(6, json!({ "kind": "strip", "size_mm": 7, "start_deg": 90, "name": " Desk " }));
        let s = ChannelsSetup::parse(&v, &limits, &set).unwrap();
        assert_eq!(
            s.to_value()["channels"][0]["devices"][0],
            json!({ "component": UNIVERSAL_ID, "count": 1, "leds": 6, "universal": { "kind": "strip", "length_mm": 100, "clockwise": true, "name": "Desk" } })
        );
        assert_eq!(ChannelsSetup::parse(&s.to_value(), &limits, &set).unwrap(), s);
        assert!(s.warnings(&limits, &set).is_empty());
        assert_eq!(s.chain("t.node", &limits, &set).model().zones[0].name, "Channel 1 · 1 · Desk");
        // Two like ones make a row, two unlike ones don't.
        let two = |a: u16, b: u16| {
            let e = |n: u16| json!({ "component": UNIVERSAL_ID, "leds": n });
            let v = json!({ "channels": [{ "devices": [e(a), e(b)] }] });
            ChannelsSetup::parse(&v, &limits, &set).unwrap().chain("t.node", &limits, &set).rows().len()
        };
        assert_eq!((two(9, 9), two(9, 10)), (1, 2));
    }

    #[test]
    fn hostile_entries_are_refused() {
        let (limits, set) = (Limits::new(2, 120), ComponentSet::with_builtins());
        let u = |leds: Value, u: Value| json!({ "component": UNIVERSAL_ID, "leds": leds, "universal": u });
        for (e, needle) in [
            (json!({ "component": "corsair.rgb.ql120", "turn": 45 }), "0, 90, 180 or 270"),
            (json!({ "leds": 5, "turn": 360 }), "0, 90, 180 or 270"),
            (json!({ "leds": 5, "turn": -90 }), "not a channel setup"),
            (json!({ "leds": 70000 }), "not a channel setup"),
            // It would read as a plain run of 8 LEDs.
            (json!({ "component": "corsair.rgb.ql120", "leds": 8, "count": 4000 }), "entry 1 of Channel 1 is wrong"),
            (json!({ "component": "x".repeat(65), "leds": 8 }), "at most 64"),
            (u(json!(null), json!({})), "how many LEDs"),
            (u(json!(0), json!({})), "how many LEDs"),
            (u(json!(121), json!({})), "the port takes 120"),
            (u(json!(8), json!({ "size_mm": 121 })), "121 mm"),
            (u(json!(8), json!({ "shape": "cube" })), "is wrong"),
            (u(json!(8), json!({ "start_deg": 360 })), "0 to 359"),
            (u(json!(8), json!({ "kind": "strip", "length_mm": 5001 })), "from 20 to 5000"),
            (u(json!(8), json!({ "kind": "strip", "length_mm": 0 })), "from 20 to 5000"),
            (u(json!(8), json!({ "name": "x".repeat(61) })), "at most 60"),
            (u(json!(8), json!({ "name": "a\u{0}b" })), "control"),
        ] {
            let e2 = ChannelsSetup::parse(&one(e.clone()), &limits, &set).unwrap_err();
            assert!(e2.contains(needle), "{e}: {e2:?} should mention {needle:?}");
        }
        let many = json!({ "channels": [{ "devices": vec![json!({ "leds": 1 }); MAX_ENTRIES + 1] }] });
        assert!(ChannelsSetup::parse(&many, &limits, &set).unwrap_err().contains("at most 16"));
        // Without the controller's limits.
        let v = json!({ "channels": vec![json!({}); MAX_CHANNELS + 1] });
        assert!(crate::products::check_setup(SETUP_KIND, &v, None).unwrap_err().contains("at most 64"));
    }

    #[test]
    fn a_count_that_can_be_chosen_is_and_any_other_is_the_layouts() {
        let (limits, set) = (Limits::new(1, 120), ComponentSet::with_builtins());
        let leds = |id: &str, n: Option<u16>| {
            let s = ChannelsSetup::parse(&one(json!({ "component": id, "count": 2, "leds": n })), &limits, &set).unwrap();
            assert_eq!(s.leds(&set)[0], 2 * usize::from(s.to_value()["channels"][0]["devices"][0]["leds"].as_u64().unwrap() as u16));
            s.leds(&set)[0]
        };
        assert_eq!((leds("lianli.al_120", None), leds("lianli.al_120", Some(12)), leds("lianli.al_120", Some(13))), (40, 24, 40));
        assert_eq!((leds("lianli.sl_inf_140", Some(12)), leds("lianli.sl_120", Some(12))), (24, 32));
        // At 12 the hub shows the first 8 too, and the sum of the port holds.
        let s = ChannelsSetup::parse(&one(json!({ "component": "lianli.sl_inf_120", "leds": 12, "turn": 90 })), &limits, &set).unwrap();
        let m = s.chain("t.node", &limits, &set).model();
        assert_consistent(&m);
        assert_eq!((m.drawing.leds.len(), m.drawing.leds[0].copies.len(), m.drawing.leds[11].copies.len()), (12, 2, 1));
    }

    #[test]
    fn a_saved_pump_head_loads_and_is_named_but_not_offered() {
        let (limits, set) = (Limits::new(1, 120), ComponentSet::with_builtins());
        let offered = |v: &Value| v["layouts"].as_array().unwrap().iter().any(|l| l["id"] == "corsair.rgb.elite_capellix_pump");
        let s = ChannelsSetup::parse(&one(json!({ "component": "corsair.rgb.elite_capellix_pump" })), &limits, &set).unwrap();
        assert_eq!(s.leds(&set), [29]);
        assert!(offered(&s.editor_limits(&limits, &set)));
        assert!(!offered(&ChannelsSetup::plain(&[8]).editor_limits(&limits, &set)));
    }

    /// An entry as Candela 0.2.0-beta.1 and older read it: what they don't know is
    /// passed over, and the port's LED count stays.
    #[test]
    fn an_older_candela_reads_the_new_entries_as_the_same_leds() {
        #[derive(Deserialize)]
        #[serde(untagged)]
        #[allow(dead_code)]
        enum Old {
            Component {
                component: String,
                #[serde(default = "super::one")]
                count: u8,
                #[serde(default)]
                leds: Option<u16>,
                #[serde(default)]
                fan: Option<String>,
            },
            Leds { leds: u16 },
        }
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct OldChannel {
            devices: Vec<Old>,
        }
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct OldSetup {
            channels: Vec<OldChannel>,
        }
        let (limits, set) = (Limits::new(1, 204), ComponentSet::with_builtins());
        let v = json!({ "channels": [{ "devices": [
            { "component": "corsair.rgb.ql120", "turn": 90, "mirror": true, "fan": "a/b" },
            { "component": "lianli.al_120", "count": 2, "leds": 12 },
            { "component": UNIVERSAL_ID, "count": 3, "leds": 9, "universal": { "kind": "fan", "shape": "both" } },
            { "leds": 10, "turn": 180 },
        ] }] });
        let s = ChannelsSetup::parse(&v, &limits, &set).unwrap();
        let old: OldSetup = serde_json::from_value(s.to_value()).unwrap();
        let read: usize = old.channels[0]
            .devices
            .iter()
            .map(|e| match e {
                Old::Component { count, leds, .. } => usize::from(*count) * usize::from(leds.expect("the count is always saved")),
                Old::Leds { leds } => usize::from(*leds),
            })
            .sum();
        assert_eq!(old.channels[0].devices.len(), 4);
        assert_eq!([read], s.leds(&set)[..]);
    }

    fn board() -> Model {
        // A board's own model: onboard LEDs, then two headers drawn as rails below it.
        let mut b = ModelBuilder::new("t.board", [300.0, 140.0]);
        b.slot("cpu", "AM5", [100.0, 40.0, 50.0, 50.0]);
        b.old_mm(Some([300.0, 184.0]));
        b.zone(ZoneSpec::new("Onboard LEDs", [10.0, 10.0, 100.0, 10.0], (0..3).map(|i| LedSpec::dot(20.0 + 30.0 * i as f32, 15.0, 3.0)).collect()));
        for (k, n) in [(0, 40), (1, 0)] {
            let y = 150.0 + 20.0 * k as f32;
            let z = b.zone(
                ZoneSpec::new(format!("ARGB_HEADER_{}", k + 1), [10.0, y, 280.0, 10.0], (0..n).map(|i| LedSpec::dot(12.0 + 6.0 * i as f32, y + 5.0, 3.0)).collect())
                    .resizable(0, 120),
            );
            b.zone_path(z, crate::products::PathRole::Outline, 1, "M0 0".into());
            if n > 0 {
                b.header(crate::products::asus::board::plain_header(&format!("ARGB_HEADER_{}", k + 1), z));
            }
        }
        b.build()
    }

    #[test]
    fn a_board_keeps_its_drawing_and_gets_its_parts_below_it() {
        let base = board();
        let (limits, at) = Limits::of_zones(&base.zones);
        assert_eq!(at, [1, 2]);
        assert_eq!(limits.names(), ["ARGB_HEADER_1", "ARGB_HEADER_2"]);
        let set = set();
        let s = ChannelsSetup::parse(&json!({ "channels": [{ "devices": [{ "component": "t.ll", "count": 2 }, { "leds": 8 }] }, { "devices": [{ "leds": 5 }] }] }), &limits, &set).unwrap();
        let totals = s.totals(&limits, &set);
        assert_eq!(totals, [40, 5]);
        // The base as the driver has it after its own resize.
        let mut zones = base.zones.clone();
        zones[2].led_count = 5;
        let base = base_model(DeviceKind::Motherboard, &zones, None);
        let m = s.compose(&base, &at, &limits, &set);
        assert_consistent(&m);
        let zones: Vec<(&str, usize, bool)> = m.zones.iter().map(|z| (z.name.as_str(), z.led_count, z.resizable.is_some())).collect();
        assert_eq!(
            zones,
            [
                ("Onboard LEDs", 3, false),
                ("ARGB_HEADER_1 · 1 · T.LL", 16, false),
                ("ARGB_HEADER_1 · 2 · T.LL", 16, false),
                ("ARGB_HEADER_1 · 3 · LED strip (8 LEDs)", 8, false),
                ("ARGB_HEADER_2", 5, false),
            ]
        );
        assert_eq!(m.zones.iter().map(|z| z.led_count).sum::<usize>(), 3 + 40 + 5, "the same LEDs in the same order");
        assert_eq!(m.drawing.size_mm, base.drawing.size_mm, "the board stays as big as it is");
        assert!(m.drawing.full_mm.unwrap()[1] > m.drawing.size_mm[1], "the parts are drawn below it");
        assert!((1..5).all(|z| m.drawing.hangs(z)) && !m.drawing.hangs(0));
        assert!(m.drawing.old_mm.unwrap()[1] > 305.0, "how big it was with them in its box");
        assert!(m.drawing.groups.is_empty(), "the board isn't one of its rows");
        let headers: Vec<(&str, &str, &str, u16, u16)> =
            m.drawing.headers.iter().map(|g| (g.name.as_str(), g.header.as_str(), g.label.as_str(), g.zone, g.zones)).collect();
        assert_eq!(
            headers,
            [
                ("ARGB_HEADER_1 · T.LL · 1–2", "ARGB_HEADER_1", "T.LL · 1–2", 1, 2),
                ("ARGB_HEADER_1 · LED strip (8 LEDs) · 3", "ARGB_HEADER_1", "LED strip (8 LEDs) · 3", 3, 1),
                ("ARGB_HEADER_2", "ARGB_HEADER_2", "ARGB_HEADER_2", 4, 1),
            ]
        );
        // With its own drawing, the board's paths stay and the composed header's go.
        let own = board();
        let mut own_zones = own.zones.clone();
        own_zones[2].led_count = 0;
        let own_base = base_model(DeviceKind::Motherboard, &own_zones, Some(own.drawing.clone()));
        let s2 = ChannelsSetup::parse(&json!({ "channels": [{ "devices": [{ "component": "t.generic8", "count": 5 }] }] }), &limits, &set).unwrap();
        let m2 = s2.compose(&own_base, &at, &limits, &set);
        assert_consistent(&m2);
        assert_eq!(m2.drawing.product.id, "t.board");
        // One kind of fan on the header: the item is named after it.
        assert_eq!(m2.drawing.headers.iter().map(|g| g.label.as_str()).collect::<Vec<_>>(), ["T.GENERIC8"]);
        assert!(m2.drawing.paths.iter().filter(|p| p.d == "M0 0").count() == 1, "the second header's rail stays, the first's goes");
        assert_eq!(m2.zones.last().unwrap().name, "ARGB_HEADER_2");
        // Nothing composed: the base as it is.
        let plain = ChannelsSetup::plain(&[40, 0]);
        let m3 = plain.compose(&own_base, &at, &limits, &set);
        assert_eq!(m3.zones.len(), 3);
        assert!(m3.drawing.groups.is_empty());
        assert_eq!(m3.zones[0].layout, own.zones[0].layout);
        let _ = ZoneLayout::Linear;
    }

    #[test]
    fn candelas_generic_fans_are_valid_and_plain() {
        let all = generic_parts();
        assert_eq!(all.len(), 8);
        for c in &all {
            c.validate().unwrap_or_else(|e| panic!("{}: {e}", c.id));
            assert!(c.fits(Fit::Argb) && !c.fits(Fit::CorsairRgb), "{}", c.id);
        }
        let set = ComponentSet::with_builtins();
        assert!(set.get("generic.argb.fan120_8").is_some() && set.get("generic.argb.fan140_24").is_some());
        // Corsair's own still come first where a Commander CORE's port asks by count.
        assert_eq!(set.all_for_corsair_rgb(Some(8))[0].id, "corsair.rgb.elite_8led_120");
    }
}
