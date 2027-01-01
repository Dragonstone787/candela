//! Shapes with keyframes: a form (a circle, a heart, some keys …) somewhere on the
//! keyboard at one moment and somewhere else, larger or another form at the next;
//! Candela makes the transition along a curve the keyframe it leaves describes. One
//! track is one shape.
//!
//! Places are in the track's picture (0 to 1), sizes in keys: a key is as long as two
//! letter keys are apart on that keyboard, and where there is no keyboard the picture's
//! height divided by 6.25. With `edge: whole` a light is on in full or off: a key counts
//! as its real rectangle and is on when the shape covers enough of it, and a shape of
//! about one key lights exactly the one key it lies on most ([`cover`]).
//!
//! The keyframes are read once and shared between clones of a track, with the forms'
//! distances worked out ([`forms`]); what depends on the lights (each light's
//! rectangle, the key measure) is worked out when the track is laid over them, and how
//! often the shape flashes once for the track. `web/js/lib/shape-draw.js` draws the same.

pub mod board;
pub mod cover;
pub mod forms;

pub use cover::Stage;
pub use forms::{Distance, Form};

use super::FLASH_MS;
use super::paint::Colors;
use crate::Rgb;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::sync::{Arc, Mutex, PoisonError};

pub const MAX_KEYFRAMES: usize = 32;
/// Smallest and largest width or height, in keys.
pub const MIN_KEYS: f64 = 0.25;
pub const MAX_KEYS: f64 = 40.0;
/// The thickest outline, in keys.
pub const MAX_LINE: f64 = 20.0;
/// How far a path may be bent aside, in keys.
pub const MAX_BEND: f64 = 40.0;
pub const MAX_TRAIL_MS: u32 = 3000;
/// Most keys in the form `keys`; most rows and columns of a drawing.
pub const MAX_FORM_KEYS: usize = 128;
pub const MAX_ROWS: usize = 24;
pub const MAX_COLUMNS: usize = 48;
/// How high a picture without a keyboard is, in keys.
pub const KEYS_HIGH: f64 = 6.25;

/// How a light shows the shape.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Edge {
    /// On in full or off.
    #[default]
    Whole,
    /// As bright as the shape's edge says, the track's softness keys wide.
    Soft,
}

/// What happens after the last keyframe.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum End {
    /// It rests until the run is over, then starts from the first keyframe again.
    #[default]
    Again,
    /// It goes on into the first keyframe, so that a loop has no jump.
    Round,
    /// There and back within one run.
    Back,
}

/// How a transition goes from its keyframe to the next.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ease {
    /// A cubic Bézier: x from 0 to 1, y from −1 to 2 (beyond 0 and 1 it swings over).
    Curve([f64; 4]),
    /// Stays, then jumps.
    Hold,
    /// Comes with a few bounces.
    Bounce,
}

/// The ease a keyframe has when it gives none: soft at both ends.
pub const SOFT: [f64; 4] = [0.4, 0.0, 0.2, 1.0];

impl Default for Ease {
    fn default() -> Self {
        Ease::Curve(SOFT)
    }
}

impl Ease {
    fn is_default(&self) -> bool {
        *self == Ease::default()
    }

    /// How far along the way it is `s` of the transition's time into it (0 to 1).
    pub fn at(self, s: f64) -> f64 {
        if s >= 1.0 {
            return 1.0;
        }
        if s <= 0.0 || s.is_nan() {
            return 0.0;
        }
        match self {
            Ease::Hold => 0.0,
            Ease::Bounce => bounce(s),
            Ease::Curve([x1, y1, x2, y2]) => {
                let (x1, x2) = (x1.clamp(0.0, 1.0), x2.clamp(0.0, 1.0));
                let (mut lo, mut hi) = (0.0, 1.0);
                for _ in 0..40 {
                    let mid = (lo + hi) / 2.0;
                    if cubic(x1, x2, mid) < s {
                        lo = mid;
                    } else {
                        hi = mid;
                    }
                }
                cubic(y1, y2, (lo + hi) / 2.0)
            }
        }
    }
}

/// One coordinate of a cubic Bézier from 0 to 1 through `p1` and `p2`, at `t`.
fn cubic(p1: f64, p2: f64, t: f64) -> f64 {
    let u = 1.0 - t;
    3.0 * u * u * t * p1 + 3.0 * u * t * t * p2 + t * t * t
}

/// A ball dropped on the floor: three bounces, each smaller.
fn bounce(s: f64) -> f64 {
    const N: f64 = 7.5625;
    const D: f64 = 2.75;
    if s < 1.0 / D {
        N * s * s
    } else if s < 2.0 / D {
        let s = s - 1.5 / D;
        N * s * s + 0.75
    } else if s < 2.5 / D {
        let s = s - 2.25 / D;
        N * s * s + 0.9375
    } else {
        let s = s - 2.625 / D;
        N * s * s + 0.984375
    }
}

impl Serialize for Ease {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Ease::Curve(c) => c.serialize(s),
            Ease::Hold => s.serialize_str("hold"),
            Ease::Bounce => s.serialize_str("bounce"),
        }
    }
}

impl<'de> Deserialize<'de> for Ease {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Given {
            Curve([f64; 4]),
            Word(String),
        }
        match Given::deserialize(d) {
            Ok(Given::Curve(c)) => Ok(Ease::Curve(c)),
            Ok(Given::Word(w)) if w == "hold" => Ok(Ease::Hold),
            Ok(Given::Word(w)) if w == "bounce" => Ok(Ease::Bounce),
            _ => Err(serde::de::Error::custom("an ease is four numbers, \"hold\" or \"bounce\"")),
        }
    }
}

fn is_zero(v: &f64) -> bool {
    *v == 0.0
}
fn is_one(v: &f64) -> bool {
    *v == 1.0
}
fn one() -> f64 {
    1.0
}
fn first_color() -> u8 {
    1
}
fn is_first_color(v: &u8) -> bool {
    *v == 1
}
fn is_straight(v: &[f64; 2]) -> bool {
    *v == [0.0, 0.0]
}
fn half() -> f64 {
    0.5
}
fn is_half(v: &f64) -> bool {
    *v == 0.5
}
fn is_zero_ms(v: &u32) -> bool {
    *v == 0
}
fn is_whole(v: &Edge) -> bool {
    *v == Edge::Whole
}
fn is_again(v: &End) -> bool {
    *v == End::Again
}

/// The shape at one moment of a run, and how it goes on to the next keyframe.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Keyframe {
    /// When within one run, 0 to 1.
    pub at: f64,
    pub form: Form,
    /// The keys of the form `keys`, as areas name them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keys: Option<Vec<String>>,
    /// The cells of the form `drawing`: rows of `.` and `1`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cells: Option<Vec<String>>,
    /// Its middle in the track's picture, −0.5 to 1.5 (so that it can come in from outside).
    pub x: f64,
    pub y: f64,
    /// Its width and height in keys.
    pub w: f64,
    pub h: f64,
    /// Degrees, clockwise.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub turn: f64,
    /// 0 filled, else an outline that many keys thick, inwards.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub line: f64,
    /// Which of the track's colours, 1 to 8.
    #[serde(default = "first_color", skip_serializing_if = "is_first_color")]
    pub color: u8,
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub opacity: f64,
    /// How the transition to the next keyframe goes.
    #[serde(default, skip_serializing_if = "Ease::is_default")]
    pub ease: Ease,
    /// How far the middle of the path to the next keyframe is pulled aside, in keys.
    #[serde(default, skip_serializing_if = "is_straight")]
    pub bend: [f64; 2],
}

/// A shape track's shape: its keyframes and how it lights the keys.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Figure {
    pub keyframes: Keyframes,
    #[serde(default, skip_serializing_if = "is_whole")]
    pub edge: Edge,
    /// How much of a key the shape must cover to light it, 0.2 to 0.8 (with `whole`).
    #[serde(default = "half", skip_serializing_if = "is_half")]
    pub cover: f64,
    /// What the shape leaves goes dark over this long.
    #[serde(default, skip_serializing_if = "is_zero_ms")]
    pub trail_ms: u32,
    #[serde(default, skip_serializing_if = "is_again")]
    pub end: End,
}

/// The keyframes as they were given, with their forms' distances worked out once:
/// shared between clones.
#[derive(Clone)]
pub struct Keyframes(Arc<Read>);

struct Read {
    given: Vec<Keyframe>,
    forms: Vec<Distance>,
    /// For each keyframe, the first one with the same form, keys and cells.
    same: Vec<usize>,
    /// For each form, how much of its box it fills.
    fill: Vec<f64>,
    /// The shortest runs worked out last ([`Figure::shortest_run_ms`]), with what for.
    runs: Mutex<Vec<(RunKey, f64)>>,
}

/// What the shortest run of a shape depends on besides its keyframes.
#[derive(Clone, PartialEq)]
struct RunKey {
    colors: Vec<Rgb>,
    softness: u64,
    run_ms: u64,
    trail_ms: u32,
    edge: Edge,
    end: End,
}

/// Most of them kept with the keyframes: a shape is used in one track, or in a few
/// copies of it.
const RUNS_KEPT: usize = 4;

impl Keyframes {
    pub fn new(given: Vec<Keyframe>) -> Self {
        let forms: Vec<Distance> = given.iter().map(|k| Distance::of(k.form, k.keys.as_deref(), k.cells.as_deref())).collect();
        // By what was given, not by the distances, as JavaScript tells them apart.
        let alike = |a: &Keyframe, b: &Keyframe| a.form == b.form && a.keys == b.keys && a.cells == b.cells;
        let same = (0..given.len()).map(|i| (0..=i).find(|&j| alike(&given[j], &given[i])).unwrap_or(i)).collect();
        let fill = forms.iter().map(fill_of).collect();
        Keyframes(Arc::new(Read { given, forms, same, fill, runs: Mutex::default() }))
    }

    pub fn given(&self) -> &[Keyframe] {
        &self.0.given
    }

    pub fn len(&self) -> usize {
        self.0.given.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.given.is_empty()
    }
}

impl PartialEq for Keyframes {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0) || self.0.given == other.0.given
    }
}

impl std::fmt::Debug for Keyframes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(&self.0.given).finish()
    }
}

impl Serialize for Keyframes {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        self.0.given.serialize(s)
    }
}

impl<'de> Deserialize<'de> for Keyframes {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(Keyframes::new(Vec::<Keyframe>::deserialize(d)?))
    }
}

/// How much of its box a form fills, where that is known without looking.
fn fill_of(d: &Distance) -> f64 {
    match d {
        Distance::Circle => std::f64::consts::FRAC_PI_4,
        Distance::Square => 1.0,
        Distance::Triangle | Distance::Diamond => 0.5,
        Distance::Cross => 5.0 / 9.0,
        // The star's and the arrow's polygons; the heart is a square on its corner with
        // a half disc on each upper side.
        Distance::Star => 0.427050987422,
        Distance::Arrow => 0.423,
        Distance::Heart => forms::HEART_AREA,
        Distance::Grid(g) => g.fill(),
        Distance::Nothing => 0.0,
    }
}

impl Figure {
    /// A shape of these keyframes, with everything else as it comes.
    pub fn new(keyframes: Vec<Keyframe>) -> Self {
        Figure { keyframes: Keyframes::new(keyframes), edge: Edge::Whole, cover: 0.5, trail_ms: 0, end: End::Again }
    }

    pub fn validate(&self) -> Result<(), String> {
        let given = self.keyframes.given();
        if given.is_empty() || given.len() > MAX_KEYFRAMES {
            return Err(format!("a shape has 1 to {MAX_KEYFRAMES} keyframes, this one {}", given.len()));
        }
        for (i, k) in given.iter().enumerate() {
            validate_keyframe(k).map_err(|e| format!("keyframe {}: {e}", i + 1))?;
            if i > 0 && k.at < given[i - 1].at {
                return Err(format!("keyframe {} comes before keyframe {i}", i + 1));
            }
        }
        if !(self.cover.is_finite() && (0.2..=0.8).contains(&self.cover)) {
            return Err(format!("how much of a key it must cover is 0.2 to 0.8, not {}", self.cover));
        }
        if self.trail_ms > MAX_TRAIL_MS {
            return Err(format!("its trail is {} ms, at most {MAX_TRAIL_MS}", self.trail_ms));
        }
        Ok(())
    }

    /// Whether it never changes: one keyframe.
    pub fn still(&self) -> bool {
        self.keyframes.len() <= 1
    }
}

fn validate_keyframe(k: &Keyframe) -> Result<(), String> {
    let within = |v: f64, lo: f64, hi: f64, what: &str| {
        if v.is_finite() && (lo..=hi).contains(&v) { Ok(()) } else { Err(format!("{what} must be {lo} to {hi}, not {v}")) }
    };
    within(k.at, 0.0, 1.0, "its moment")?;
    within(k.x, -0.5, 1.5, "its place")?;
    within(k.y, -0.5, 1.5, "its place")?;
    within(k.w, MIN_KEYS, MAX_KEYS, "its width in keys")?;
    within(k.h, MIN_KEYS, MAX_KEYS, "its height in keys")?;
    within(k.turn, -3600.0, 3600.0, "its turn")?;
    within(k.line, 0.0, MAX_LINE, "its line in keys")?;
    within(k.opacity, 0.0, 1.0, "its strength")?;
    if !(1..=8).contains(&k.color) {
        return Err(format!("its colour is one of the track's, 1 to 8, not {}", k.color));
    }
    if let Ease::Curve([x1, y1, x2, y2]) = k.ease {
        within(x1, 0.0, 1.0, "its curve's x")?;
        within(x2, 0.0, 1.0, "its curve's x")?;
        within(y1, -1.0, 2.0, "its curve's y")?;
        within(y2, -1.0, 2.0, "its curve's y")?;
    }
    within(k.bend[0], -MAX_BEND, MAX_BEND, "its bend in keys")?;
    within(k.bend[1], -MAX_BEND, MAX_BEND, "its bend in keys")?;
    match (k.form, &k.keys, &k.cells) {
        (Form::Keys, Some(keys), None) => {
            if keys.is_empty() || keys.len() > MAX_FORM_KEYS {
                return Err(format!("the form keys has 1 to {MAX_FORM_KEYS} keys, this one {}", keys.len()));
            }
            if let Some(bad) = keys.iter().find(|n| !crate::keys::places().any(|p| p == n.as_str())) {
                return Err(format!("{bad:?} is no key"));
            }
            if !keys.iter().any(|n| board::place(n, false).is_some()) {
                return Err("none of its keys has a place on a keyboard".into());
            }
            Ok(())
        }
        (Form::Keys, None, _) => Err("the form keys needs its keys".into()),
        (Form::Drawing, None, Some(rows)) => {
            if rows.is_empty() || rows.len() > MAX_ROWS {
                return Err(format!("a drawing has 1 to {MAX_ROWS} rows, this one {}", rows.len()));
            }
            let width = rows[0].chars().count();
            if !(1..=MAX_COLUMNS).contains(&width) {
                return Err(format!("a drawing has 1 to {MAX_COLUMNS} columns, the first row {width}"));
            }
            for (r, row) in rows.iter().enumerate() {
                let n = row.chars().count();
                if n != width {
                    return Err(format!("row {} of its drawing has {n} columns, the first {width}", r + 1));
                }
                if let Some(ch) = row.chars().find(|c| *c != '.' && *c != '1') {
                    return Err(format!("row {} of its drawing has {ch:?}: a cell is . or 1", r + 1));
                }
            }
            Ok(())
        }
        (Form::Drawing, _, None) => Err("the form drawing needs its cells".into()),
        (_, Some(_), _) => Err("only the form keys has keys".into()),
        (_, _, Some(_)) => Err("only the form drawing has cells".into()),
        _ => Ok(()),
    }
}

/// Where a shape is at one moment, and what it is like: the two keyframes it is between
/// and how far from the first to the second.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    /// The keyframe it leaves and the one it goes to; the same while it rests.
    pub a: usize,
    pub b: usize,
    /// How far along the way, swinging over beyond 0 and 1 where the curve does.
    pub m: f64,
    /// The same within 0 and 1, for colour, strength and form.
    pub c: f64,
    /// Where the two keyframes are in the picture, and how far the path is bent, in keys.
    from: [f64; 2],
    to: [f64; 2],
    bend: [f64; 2],
    /// Half its width and height, in keys.
    pub half: [f64; 2],
    /// How far it is turned clockwise: sine and cosine.
    pub turn: (f64, f64),
    /// In degrees, for the editor.
    pub degrees: f64,
    /// The outline of each of its two forms, 0 for filled.
    pub lines: [f64; 2],
    pub color: Rgb,
    pub opacity: f64,
}

impl Pose {
    /// Its middle in a picture where one key is `k` of the picture each way, in keys.
    pub fn middle(&self, k: [f64; 2]) -> [f64; 2] {
        let a = [self.from[0] / k[0], self.from[1] / k[1]];
        let b = [self.to[0] / k[0], self.to[1] / k[1]];
        let m = self.m;
        let (p, q, r) = ((1.0 - m) * (1.0 - m), 2.0 * m * (1.0 - m), m * m);
        let at = |i: usize| {
            let control = (a[i] + b[i]) / 2.0 + 2.0 * self.bend[i];
            p * a[i] + q * control + r * b[i]
        };
        [at(0), at(1)]
    }

    /// Its middle in the picture, 0 to 1 each way, with `k` as [`Pose::middle`] has it.
    pub fn place(&self, k: [f64; 2]) -> [f64; 2] {
        let [x, y] = self.middle(k);
        [x * k[0], y * k[1]]
    }
}

/// Sine and cosine of `degrees` clockwise, exact for quarter turns. Worked out with
/// nothing but adding and multiplying, so that JavaScript, whose sine may differ from
/// this one in the last bit, gets the very same numbers.
pub fn turn_of(degrees: f64) -> (f64, f64) {
    let mut r = degrees % 360.0;
    if r < 0.0 {
        r += 360.0;
    }
    let quarter = (r / 90.0).floor().min(3.0);
    let mut within = r - quarter * 90.0;
    // The nearer of the quarter's two ends, at most 45 degrees away.
    let flipped = within > 45.0;
    if flipped {
        within = 90.0 - within;
    }
    let x = within * (std::f64::consts::PI / 180.0);
    let x2 = x * x;
    // Taylor's series to the 17th power, from the inside out: at 45 degrees the next
    // term is below 1e-17.
    let (mut sin_x, mut cos_x) = (1.0, 1.0);
    for k in (1..=8).rev() {
        let k = f64::from(k);
        sin_x = 1.0 - x2 / ((2.0 * k) * (2.0 * k + 1.0)) * sin_x;
        cos_x = 1.0 - x2 / ((2.0 * k - 1.0) * (2.0 * k)) * cos_x;
    }
    sin_x *= x;
    let (s, c) = if flipped { (cos_x, sin_x) } else { (sin_x, cos_x) };
    match quarter as u8 {
        0 => (s, c),
        1 => (c, -s),
        2 => (-s, -c),
        _ => (-c, s),
    }
}

/// An sRGB byte as light, 0 to 1.
fn linear(v: u8) -> f64 {
    let v = f64::from(v) / 255.0;
    if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

/// Light, 0 to 1, as an sRGB byte.
fn srgb(v: f64) -> u8 {
    let v = v.clamp(0.0, 1.0);
    let s = if v <= 0.0031308 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 };
    (s * 255.0).round().clamp(0.0, 255.0) as u8
}

/// `a` to `b`, `k` of the way, mixed as light mixes.
fn mix_light(a: Rgb, b: Rgb, k: f64) -> Rgb {
    if k <= 0.0 {
        return a;
    }
    if k >= 1.0 {
        return b;
    }
    let m = |a: u8, b: u8| srgb(linear(a) + (linear(b) - linear(a)) * k);
    Rgb::new(m(a.r, b.r), m(a.g, b.g), m(a.b, b.b))
}

/// Light as the eye takes it, 0 to 1.
pub fn luminance(c: Rgb) -> f64 {
    0.2126 * linear(c.r) + 0.7152 * linear(c.g) + 0.0722 * linear(c.b)
}

/// A shape laid into one picture: where its middle is there, ready to say how far any
/// place is from its edge.
pub struct Laid<'a> {
    pub pose: &'a Pose,
    forms: [&'a Distance; 2],
    same: bool,
    fill: f64,
    /// Its middle, in keys.
    pub middle: [f64; 2],
    /// How much faster than one key per key its distance may change.
    pub steep: f64,
    /// How far from its middle it reaches at most, in keys.
    pub reach: f64,
}

impl<'a> Laid<'a> {
    /// The distance in keys from `(x, y)` (in keys) to its edge, negative inside.
    pub fn d(&self, x: f64, y: f64) -> f64 {
        let (dx, dy) = (x - self.middle[0], y - self.middle[1]);
        let (s, c) = self.pose.turn;
        self.local(dx * c + dy * s, dy * c - dx * s)
    }

    /// The same from a place already turned with the shape, from its middle.
    fn local(&self, u: f64, v: f64) -> f64 {
        let [a, b] = self.pose.half;
        let one = |n: usize| {
            let d = self.forms[n].at(u, v, a, b);
            let line = self.pose.lines[n];
            if line > 0.0 { d.max(-d - line) } else { d }
        };
        let k = self.pose.c;
        if k <= 0.0 {
            one(0)
        } else if k >= 1.0 {
            one(1)
        } else {
            let (da, db) = (one(0), one(1));
            da + (db - da) * k
        }
    }

    /// Whether it is about one key or less: an area of 1.3 keys at most. Known from its
    /// box and form when it can be, else counted on 16 × 16 points of its box.
    pub fn small(&self) -> bool {
        const SMALL: f64 = 1.3;
        let [a, b] = self.pose.half;
        let filled = self.fill * 4.0 * a * b;
        let outline = self.pose.lines[0] > 0.0 || self.pose.lines[1] > 0.0;
        if self.same && self.pose.lines[0] == self.pose.lines[1] {
            if filled <= SMALL {
                return true;
            }
            if !outline {
                return false;
            }
        }
        let step = [2.0 * a / 16.0, 2.0 * b / 16.0];
        let inside = count_inside(&|u, v| self.local(u, v), self.steep, [-a, -b], step, [0, 16], [0, 16]);
        inside as f64 / 256.0 * 4.0 * a * b <= SMALL
    }
}

/// How many of the points `from + ((i, j) + 0.5) × step`, for `i` and `j` in their
/// ranges, lie inside the distance `d`, which changes at most `steep` keys per key: a
/// block at a time where its middle is clearly in or out, the same count as point by point.
pub fn count_inside(d: &impl Fn(f64, f64) -> f64, steep: f64, from: [f64; 2], step: [f64; 2], i: [usize; 2], j: [usize; 2]) -> usize {
    let (ni, nj) = (i[1] - i[0], j[1] - j[0]);
    let cx = from[0] + (i[0] + i[1]) as f64 * 0.5 * step[0];
    let cy = from[1] + (j[0] + j[1]) as f64 * 0.5 * step[1];
    let at = d(cx, cy);
    if ni == 1 && nj == 1 {
        return usize::from(at < 0.0);
    }
    let ex = (ni - 1) as f64 * 0.5 * step[0];
    let ey = (nj - 1) as f64 * 0.5 * step[1];
    let r = (ex * ex + ey * ey).sqrt() * steep;
    if at > r {
        return 0;
    }
    if at < -r {
        return ni * nj;
    }
    if ni >= nj {
        let mid = i[0] + ni / 2;
        count_inside(d, steep, from, step, [i[0], mid], j) + count_inside(d, steep, from, step, [mid, i[1]], j)
    } else {
        let mid = j[0] + nj / 2;
        count_inside(d, steep, from, step, i, [j[0], mid]) + count_inside(d, steep, from, step, i, [mid, j[1]])
    }
}

impl Figure {
    /// Where it is `runs` runs after it began (a run plays all its keyframes once), in
    /// the track's colours.
    pub fn pose(&self, runs: f64, colors: &Colors) -> Pose {
        let p = if runs.is_finite() { runs - runs.floor() } else { 0.0 };
        let (a, b, m) = match self.end {
            End::Again => self.between(p),
            End::Back => self.between(if p < 0.5 { 2.0 * p } else { 2.0 - 2.0 * p }),
            End::Round => self.round(p),
        };
        self.pose_of(a, b, m, colors)
    }

    /// The keyframes around `k` of a run and how far from the first to the second.
    fn between(&self, k: f64) -> (usize, usize, f64) {
        let kf = self.keyframes.given();
        let n = kf.len();
        if n <= 1 || k <= kf[0].at {
            return (0, 0, 0.0);
        }
        for i in 1..n {
            if k <= kf[i].at {
                let span = kf[i].at - kf[i - 1].at;
                let s = if span > 0.0 { (k - kf[i - 1].at) / span } else { 1.0 };
                return (i - 1, i, kf[i - 1].ease.at(s));
            }
        }
        (n - 1, n - 1, 0.0)
    }

    /// The same when the last keyframe goes on into the first.
    fn round(&self, k: f64) -> (usize, usize, f64) {
        let kf = self.keyframes.given();
        let n = kf.len();
        if n <= 1 {
            return (0, 0, 0.0);
        }
        let (first, last) = (kf[0].at, kf[n - 1].at);
        let span = 1.0 - last + first;
        let wrap = |s: f64| (n - 1, 0, kf[n - 1].ease.at(s));
        if k < first {
            return if span > 0.0 { wrap((k + 1.0 - last) / span) } else { (0, 0, 0.0) };
        }
        if k > last {
            return wrap(if span > 0.0 { (k - last) / span } else { 1.0 });
        }
        self.between(k)
    }

    fn pose_of(&self, a: usize, b: usize, m: f64, colors: &Colors) -> Pose {
        let kf = self.keyframes.given();
        let (ka, kb) = (&kf[a], &kf[b]);
        let c = m.clamp(0.0, 1.0);
        let lerp = |x: f64, y: f64, k: f64| x + (y - x) * k;
        let w = lerp(ka.w, kb.w, m).max(MIN_KEYS);
        let h = lerp(ka.h, kb.h, m).max(MIN_KEYS);
        let degrees = lerp(ka.turn, kb.turn, m);
        let color = |k: &Keyframe| colors.get(usize::from(k.color.max(1)) - 1);
        Pose {
            a,
            b,
            m,
            c,
            from: [ka.x, ka.y],
            to: [kb.x, kb.y],
            bend: if a == b { [0.0, 0.0] } else { ka.bend },
            half: [w / 2.0, h / 2.0],
            turn: turn_of(degrees),
            degrees,
            lines: [ka.line, kb.line],
            color: mix_light(color(ka), color(kb), c),
            opacity: lerp(ka.opacity, kb.opacity, c).clamp(0.0, 1.0),
        }
    }

    /// The colour and cover at a point of a picture 6.25 keys high (0 to 1 each way),
    /// `runs` runs after it began: for a picture of the desk, where there are no lights'
    /// rectangles.
    pub fn at_point(&self, runs: f64, colors: &Colors, softness: f64, x: f64, y: f64) -> (Rgb, f32) {
        let pose = self.pose(runs, colors);
        let k = [1.0 / KEYS_HIGH, 1.0 / KEYS_HIGH];
        let d = self.lay(&pose, k).d(x / k[0], y / k[1]);
        let cover = match self.edge {
            Edge::Whole => f64::from(u8::from(d < 0.0)),
            Edge::Soft => (0.5 - d / softness.max(0.01)).clamp(0.0, 1.0),
        };
        (pose.color, (cover * pose.opacity) as f32)
    }

    /// At the beginning and the end of the way from keyframe `a` to `b`: how far from its
    /// middle it reaches, in keys, and what measuring one light takes then (see
    /// [`crate::animation::Room`]).
    fn sizes_between(&self, a: usize, b: usize) -> [(f64, f64); 2] {
        let read = &*self.keyframes.0;
        let (ka, kb) = (&read.given[a], &read.given[b]);
        // A curve that swings over goes up to as far again beyond the larger one.
        let swings = matches!(ka.ease, Ease::Curve([_, y1, _, y2]) if !(0.0..=1.0).contains(&y1) || !(0.0..=1.0).contains(&y2));
        let beyond = |p: f64, q: f64| if swings { (p - q).abs() } else { 0.0 };
        let (fa, fb) = (&read.forms[a], &read.forms[b]);
        let same = read.same[a] == read.same[b];
        // Between two forms both are looked up each time.
        let cost = if same { fa.cost() } else { fa.cost() + fb.cost() };
        [ka, kb].map(|k| {
            let (w, h) = (k.w / 2.0, k.h / 2.0);
            let looks = (fa.looks(w, h) + fb.looks(w, h)) / 2.0;
            let (w, h) = (w + beyond(ka.w, kb.w), h + beyond(ka.h, kb.h));
            ((w * w + h * h).sqrt(), cost * looks)
        })
    }

    /// The pose laid into a picture where one key is `k` of it each way.
    pub fn lay<'a>(&'a self, pose: &'a Pose, k: [f64; 2]) -> Laid<'a> {
        let read = &*self.keyframes.0;
        let forms = [&read.forms[pose.a], &read.forms[pose.b]];
        let steep = match pose.c {
            c if c <= 0.0 => forms[0].steep(),
            c if c >= 1.0 => forms[1].steep(),
            _ => forms[0].steep().max(forms[1].steep()),
        };
        let [a, b] = pose.half;
        let same = read.same[pose.a] == read.same[pose.b];
        let fill = if pose.c >= 1.0 { read.fill[pose.b] } else { read.fill[pose.a] };
        Laid { pose, forms, same, fill, middle: pose.middle(k), steep, reach: (a * a + b * b).sqrt() }
    }

    /// How often at least a quarter of a picture without a keyboard (6.25 keys high)
    /// goes from dark to bright (a tenth of full luminance or more) in one run, the
    /// trail included as `trail` of a run: each such time the run must last another
    /// 334 ms. Sampled over a run, once for a track.
    pub fn flashes(&self, colors: &Colors, softness: f64, trail: f64) -> u32 {
        if self.still() { 0 } else { Sampled::new(self, colors, softness).flashes(trail) }
    }

    /// The shortest a run may last for its flashes, in ms, when a run would last
    /// `run_ms` as the track gives it. A trail keeps lights bright for longer when the
    /// run is short, so it is counted at the longest the run may come to. Worked out once
    /// and kept with the keyframes: the lights are laid again whenever a device comes.
    pub fn shortest_run_ms(&self, colors: &Colors, softness: f64, run_ms: f64) -> f64 {
        if self.still() {
            return 0.0;
        }
        let key = RunKey {
            colors: colors.0.to_vec(),
            softness: softness.to_bits(),
            run_ms: run_ms.to_bits(),
            trail_ms: self.trail_ms,
            edge: self.edge,
            end: self.end,
        };
        let kept = || self.keyframes.0.runs.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, ms)) = kept().iter().find(|(k, _)| *k == key) {
            return *ms;
        }
        let sampled = Sampled::new(self, colors, softness);
        let first = sampled.flashes(0.0);
        let ms = if self.trail_ms == 0 || first == 0 {
            f64::from(first) * FLASH_MS
        } else {
            let longest = run_ms.max(f64::from(first) * FLASH_MS).max(1.0);
            f64::from(sampled.flashes(f64::from(self.trail_ms) / longest)) * FLASH_MS
        };
        let mut kept = kept();
        if kept.len() >= RUNS_KEPT {
            kept.remove(0);
        }
        kept.push((key, ms));
        ms
    }
}

/// How bright a shape makes each place of a picture 6.25 keys high at moments spread
/// evenly over one run, to count how often it flashes.
struct Sampled {
    /// For each moment, each place's light, 0 to 1.
    light: Vec<Vec<f64>>,
}

impl Sampled {
    const ACROSS: usize = 25;
    const CELLS: usize = Self::ACROSS * Self::ACROSS;
    /// A place this bright counts as lit.
    const LIT: f64 = 0.1;

    fn new(figure: &Figure, colors: &Colors, softness: f64) -> Self {
        let steps = (8 * figure.keyframes.len()).clamp(64, 256);
        let k = [1.0 / KEYS_HIGH, 1.0 / KEYS_HIGH];
        let soft = softness.max(0.01);
        let light = (0..steps)
            .map(|j| {
                let pose = figure.pose(j as f64 / steps as f64, colors);
                let laid = figure.lay(&pose, k);
                let strength = luminance(pose.color) * pose.opacity;
                (0..Self::CELLS)
                    .map(|i| {
                        let x = ((i % Self::ACROSS) as f64 + 0.5) / Self::ACROSS as f64 / k[0];
                        let y = ((i / Self::ACROSS) as f64 + 0.5) / Self::ACROSS as f64 / k[1];
                        let d = laid.d(x, y);
                        let cover = match figure.edge {
                            Edge::Whole => f64::from(u8::from(d < 0.0)),
                            Edge::Soft => (0.5 - d / soft).clamp(0.0, 1.0),
                        };
                        strength * cover
                    })
                    .collect()
            })
            .collect();
        Sampled { light }
    }

    /// See [`Figure::flashes`].
    fn flashes(&self, trail: f64) -> u32 {
        let (light, steps) = (&self.light, self.light.len());
        // With a trail, what the shape left stays bright for a while: how much of its
        // light is left each moment later.
        let back = (trail * steps as f64).ceil().min(steps as f64) as usize;
        let left: Vec<f64> = (1..=back)
            .map(|b| b as f64 / steps as f64 / trail)
            .take_while(|age| *age < 1.0)
            .map(|age| (1.0 - age) * (1.0 - age).sqrt())
            .collect();
        let mut lit = vec![false; steps * Self::CELLS];
        for i in 0..Self::CELLS {
            // Twice round: what was lit late in a run is still bright early in the next.
            let mut until = 0;
            for t in 0..2 * steps {
                let now = light[t % steps][i];
                if now >= Self::LIT {
                    until = until.max(t + 1 + left.partition_point(|w| now * w >= Self::LIT));
                }
                if t < until {
                    lit[t % steps * Self::CELLS + i] = true;
                }
            }
        }
        let flash: Vec<bool> = (0..steps)
            .map(|j| {
                let (now, before) = (j * Self::CELLS, (j + steps - 1) % steps * Self::CELLS);
                let up = (0..Self::CELLS).filter(|&i| lit[now + i] && !lit[before + i]).count();
                up * 4 >= Self::CELLS
            })
            .collect();
        let begins = (0..steps).filter(|&j| flash[j] && !flash[(j + steps - 1) % steps]).count();
        if begins == 0 && flash[0] { steps as u32 } else { begins as u32 }
    }
}

#[cfg(test)]
mod tests;
