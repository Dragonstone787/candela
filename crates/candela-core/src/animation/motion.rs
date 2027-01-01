//! How a track moves. Each motion draws one light at a time from where the light is in
//! the picture ([`Cell`]), the motion's own time and the track's colours and shape.
//!
//! The first ones are those Candela made for the names games send through Corsair's,
//! SteelSeries' and ASUS' SDKs; they still draw those looks, to the bit, when a track
//! leaves its shape fields at their defaults. The others came with the animation editor.
//! Time is in the motion's own seconds ([`MotionInfo::seconds`] for one run): the track
//! stretches or squeezes it to fit.

use super::paint::{BLACK, Colors, WHITE, band, beat, blend, dying, flicker, grain, held, noise, rgb, scaled, struck, triangle, whole};
use super::{Cell, Figure, Pattern, Place};
use crate::Rgb;
use serde::{Deserialize, Serialize};
use std::f32::consts::TAU;

/// How a track moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Motion {
    /// One colour everywhere.
    Still,
    /// The sky: its four colours from top to bottom.
    Sky,
    /// A landscape: the same with every light a shade of its own that slowly changes.
    Land,
    /// The ground under the sky: the lower rows only, the first colours most often.
    Ground,
    /// Water below: the lower half, moving faster.
    Shore,
    /// Clouds that pass, nothing between them.
    Clouds,
    /// The sky with clouds that pass.
    Flight,
    /// Every light its own shade from the first colour (dark) to the last (bright).
    Grain,
    /// The same, wilder: static, sparks.
    Noise,
    /// Drops or flakes going down.
    Fall,
    /// Flames from below.
    Flames,
    /// Grows from the middle until all of it is lit, and goes the same way.
    Pulse,
    /// Comes fast, goes a little slower.
    Flash,
    /// The two ends light up and go fast, like the recoil of a shot.
    Recoil,
    /// A few lights, then all of them for a moment.
    Lightning,
    /// Stays, a little stronger and weaker in turns.
    Glow,
    /// From white to its colour, over and over: "press this".
    Hint,
    /// All of it, fast, again and again.
    Alarm,
    /// The first two colours run across from the left, in turns.
    Turns,
    /// From the middle outwards.
    Ring,
    /// White hot, then cooling down light by light.
    Burst,
    /// All rows, then only those in the middle, for a moment.
    Bar,
    /// Crosses: up, down, left or right.
    Up,
    Down,
    Left,
    Right,
    /// Fills from below and goes again.
    Rise,
    /// Fills from below, stays and glitters.
    Fill,
    /// A short wave, then a slow one that fills and stays.
    Finish,
    /// The border comes, stays a moment and goes.
    Edges,
    /// The border, like a slow pulse.
    Throb,
    /// The border, all the time.
    Border,
    /// White first, then its colour: the two sides, the middle, three claws, and an X
    /// drawn one stroke after the other. A second colour lies behind the claws, and as a
    /// band behind the X.
    Sides,
    Middle,
    Claws,
    Cross,
    /// A slash across the keys that fades.
    Slash,
    /// Stains that fade one after the other.
    Splatter,
    /// A round spot of light.
    Beam,
    /// An arc, like the sign games show over somebody who sees the player.
    Arc,
    /// The two middle rows.
    Band,
    /// Single lights twinkle, in all its colours.
    Sparkle,
    /// A heart that beats: its outline, then all of it, and a rest.
    Heart,
    /// A cross like the one on a first-aid kit, that stays a moment.
    Aid,
    /// A bar that turns around the middle.
    Spin,
    /// Hardly awake: two dull colours in slow turns.
    Faint,
    /// A red border around a white flash that dies away to grey.
    Dead,
    /// Goes over to one colour and stays there.
    FadeTo,
    /// A landscape seen from the side: its four colours from left to right.
    Span,
    /// Its four colours from the middle outwards.
    Halo,
    /// The border in the first colour, the others inside.
    Frame,
    /// Its four colours in broad stripes that pass from left to right.
    Drift,
    /// All of it goes through the four colours, once, and stays at the last; where that
    /// one is black it is over then.
    Course,
    /// The same over and over, softly.
    Cycle,
    /// A flag, a field in the first colour and stripes in the next two, that turns to the
    /// last colour and dies down.
    Flag,
    /// Grows from the middle and goes, and leaves white sparks behind.
    Stars,
    /// Grows from the middle, then columns of it light up here and there.
    Pillars,
    /// Paper in the first colour that burns away from below.
    Burn,
    /// A band that crosses once, its colours along the way.
    Wave,
    /// Its colours along the way, still.
    Gradient,
    /// Its colours along the way, moving on and coming round again.
    Rainbow,
    /// A comet: a bright head with a tail, round and round.
    Chase,
    /// A band going back and forth.
    Scanner,
    /// Stripes of its colours, moving along the way.
    Stripes,
    /// Fills along the way and stays.
    Wipe,
    /// Full, then empties along the way.
    Drain,
    /// A ring that closes in on the middle.
    RingIn,
    /// All of it, breathing in and out; each breath in the next colour.
    Breathe,
    /// On and off; each time in the next colour.
    Blink,
    /// Two beats and a rest.
    Heartbeat,
    /// Wedges that turn around the middle, one for each colour.
    Wheel,
    /// Flakes that drift down; a second colour is the sky behind them.
    Snow,
    /// Light through water, moving on the ground.
    Water,
    /// Curtains of light that wave slowly.
    Aurora,
    /// Lights pop up here and there in its colours and fade.
    Confetti,
    /// Columns of falling light with bright heads.
    Matrix,
    /// A board of squares that swap their colours.
    Checker,
    /// A picture the user draws, in frames that come in turn, moved as a whole
    /// ([`super::Pattern`]).
    Pattern,
    /// A shape that goes from keyframe to keyframe, moved, grown, turned or made into
    /// another ([`super::Figure`]).
    Shape,
}

use Motion::*;

impl Motion {
    /// Every motion, in the order the editor offers them.
    pub const ALL: &[Motion] = &[
        Still, Gradient, Flash, Breathe, Blink, Heartbeat, Alarm, Glow, Faint, FadeTo, Course, Cycle, Hint, Wave,
        Wipe, Drain, Chase, Scanner, Stripes, Rainbow, Up, Down, Left, Right, Rise, Fill, Finish, Burn, Drift, Turns,
        Span, Pattern, Shape, Pulse, Ring, RingIn, Burst, Beam, Halo, Wheel, Spin, Heart, Aid, Arc, Cross, Claws, Slash, Sides, Middle,
        Band, Bar, Border, Edges, Throb, Frame, Flag, Recoil, Checker, Splatter, Dead, Sky, Land, Ground, Shore, Clouds,
        Flight, Fall, Snow, Flames, Water, Aurora, Lightning, Grain, Noise, Sparkle, Confetti, Matrix, Stars, Pillars,
    ];

    /// Its id, as in the JSON.
    pub fn id(self) -> &'static str {
        ID[self as usize]
    }

    /// Whether it plays once and is over, whatever it is shown for: as a look of a state
    /// it doesn't go round again either. (The others may still end, as a pulse does.)
    pub fn happens_once(self) -> bool {
        matches!(
            self,
            Flash | Recoil | Lightning | Ring | Burst | Up | Down | Left | Right | Bar | Rise | Edges | Slash | Splatter | Aid | Stars | Pillars
        )
    }

    /// Whether it covers all of the area all the time: what lies at the very bottom then
    /// shows in full.
    pub fn fills(self) -> bool {
        matches!(
            self,
            Still | Sky | Flight | Land | Grain | Noise | FadeTo | Span | Halo | Frame | Drift | Course | Cycle | Flag | Burn
                | Gradient | Rainbow | Stripes | Water | Checker
        )
    }

    pub fn info(self) -> MotionInfo {
        INFO[self as usize]
    }
}

/// The ids in the order of [`Motion`]'s variants, for [`Motion::id`].
const ID: &[&str] = &[
    "still", "sky", "land", "ground", "shore", "clouds", "flight", "grain", "noise", "fall", "flames", "pulse", "flash",
    "recoil", "lightning", "glow", "hint", "alarm", "turns", "ring", "burst", "bar", "up", "down", "left", "right",
    "rise", "fill", "finish", "edges", "throb", "border", "sides", "middle", "claws", "cross", "slash", "splatter",
    "beam", "arc", "band", "sparkle", "heart", "aid", "spin", "faint", "dead", "fade_to", "span", "halo", "frame",
    "drift", "course", "cycle", "flag", "stars", "pillars", "burn", "wave", "gradient", "rainbow", "chase", "scanner",
    "stripes", "wipe", "drain", "ring_in", "breathe", "blink", "heartbeat", "wheel", "snow", "water", "aurora",
    "confetti", "matrix", "checker", "pattern", "shape",
];

/// What a motion is like, for the editor and for the drawing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MotionInfo {
    /// Where the editor lists it: `whole`, `moving`, `shapes`, `nature` or `texture`.
    pub group: &'static str,
    /// Which of a track's fields beyond the usual it looks at: `angle`, `size`,
    /// `softness`, `origin`, `pattern` for the one that draws what the user drew and
    /// `shape` for the one with keyframes.
    pub uses: &'static [&'static str],
    /// Its colours when a track gives none; as many as it is made for.
    pub colors: &'static [Rgb],
    /// Its size and softness when a track gives none (only those it uses count).
    pub size: f32,
    pub softness: f32,
    /// How long one run takes at its own pace.
    pub seconds: f32,
    /// It goes on instead of happening once: run again, it carries on where it was,
    /// and more runs make it faster.
    pub goes_on: bool,
    /// The shortest time from one flash of it to the next, in its own seconds: how much
    /// faster it may run before it flashes more than three times a second. `None`: it
    /// doesn't flash as a whole.
    pub flashes: Option<f32>,
    /// From this many of its own seconds on it doesn't change any more.
    pub settles: Option<f32>,
}

const ANGLE: &[&str] = &["angle"];
const NONE: &[&str] = &[];
const ORIGIN: &[&str] = &["origin"];
const SIZE: &[&str] = &["size"];

const RED: Rgb = rgb(255, 0, 0);
const DARK_RED: Rgb = rgb(80, 0, 0);
const ORANGE: Rgb = rgb(255, 65, 0);
const YELLOW: Rgb = rgb(255, 180, 0);
const GOLD: Rgb = rgb(255, 150, 10);
const GREEN: Rgb = rgb(0, 255, 0);
const BLUE: Rgb = rgb(0, 110, 255);
const CYAN: Rgb = rgb(0, 255, 255);

const fn i(group: &'static str, uses: &'static [&'static str], colors: &'static [Rgb], seconds: f32, goes_on: bool) -> MotionInfo {
    MotionInfo { group, uses, colors, size: 0.3, softness: 0.5, seconds, goes_on, flashes: None, settles: None }
}

/// One that happens once: each run is a flash.
const fn once(group: &'static str, uses: &'static [&'static str], colors: &'static [Rgb], seconds: f32) -> MotionInfo {
    MotionInfo { flashes: Some(seconds), ..i(group, uses, colors, seconds, false) }
}

/// What each motion is like, in the order of [`Motion`]'s variants.
const INFO: &[MotionInfo] = &[
    // Still
    MotionInfo { settles: Some(0.0), ..i("whole", NONE, &[rgb(255, 120, 20)], 3.0, true) },
    // Sky
    i("nature", ANGLE, &[rgb(0, 175, 255), rgb(40, 180, 255), rgb(95, 200, 255), rgb(135, 220, 255)], 3.0, true),
    // Land
    i("nature", ANGLE, &[rgb(60, 105, 140), rgb(95, 145, 90), rgb(120, 175, 35), rgb(110, 155, 20)], 3.0, true),
    // Ground
    i("nature", ANGLE, &[rgb(8, 30, 5), rgb(35, 75, 15), rgb(70, 120, 20), rgb(105, 155, 25)], 3.0, true),
    // Shore
    i("nature", ANGLE, &[rgb(8, 20, 55), rgb(20, 65, 140), rgb(35, 95, 180), rgb(75, 145, 215)], 3.0, true),
    // Clouds
    i("nature", NONE, &[rgb(200, 205, 210)], 3.0, true),
    // Flight
    i("nature", NONE, &[rgb(5, 90, 150), rgb(25, 115, 180), rgb(60, 145, 205), rgb(100, 175, 225)], 3.0, true),
    // Grain
    i("texture", NONE, &[rgb(0, 30, 60), rgb(0, 60, 105), rgb(25, 60, 130), rgb(60, 45, 150)], 3.0, true),
    // Noise
    i("texture", NONE, &[rgb(20, 20, 20), rgb(60, 60, 60), rgb(110, 110, 110), rgb(190, 190, 190)], 2.0, true),
    // Fall
    MotionInfo { flashes: Some(0.67), ..i("nature", ANGLE, &[rgb(5, 7, 9), rgb(48, 54, 60), rgb(85, 112, 125), rgb(140, 168, 225)], 3.0, true) },
    // Flames
    i("nature", ANGLE, &[rgb(10, 4, 0), rgb(120, 48, 0), rgb(215, 95, 5), rgb(255, 155, 35)], 2.0, true),
    // Pulse
    MotionInfo { softness: 0.3, ..once("shapes", &["origin", "softness"], &[ORANGE], 2.0) },
    // Flash
    once("whole", NONE, &[WHITE], 0.95),
    // Recoil
    once("shapes", ANGLE, &[RED], 0.7),
    // Lightning
    MotionInfo { size: 0.18, ..once("nature", SIZE, &[WHITE], 2.0) },
    // Glow
    MotionInfo { flashes: Some(2.6), ..i("whole", NONE, &[ORANGE, RED], 2.0, true) },
    // Hint
    MotionInfo { flashes: Some(1.3), ..i("whole", NONE, &[YELLOW], 1.3, true) },
    // Alarm
    MotionInfo { flashes: Some(0.8), ..i("whole", NONE, &[RED], 0.8, true) },
    // Turns
    MotionInfo { flashes: Some(0.52), ..i("moving", ANGLE, &[RED, rgb(0, 0, 255)], 2.0, true) },
    // Ring
    MotionInfo { size: 0.2, softness: 1.0, ..once("shapes", &["origin", "size", "softness"], &[CYAN, BLUE], 0.95) },
    // Burst
    once("shapes", ORIGIN, &[WHITE, rgb(255, 205, 30), rgb(235, 80, 0), rgb(130, 12, 0)], 2.4),
    // Bar
    once("shapes", ANGLE, &[RED], 2.0),
    // Up
    once("moving", ANGLE, &[CYAN, BLUE], 1.15),
    // Down
    once("moving", ANGLE, &[CYAN, BLUE], 1.15),
    // Left
    once("moving", ANGLE, &[GREEN], 1.15),
    // Right
    once("moving", ANGLE, &[GREEN], 1.15),
    // Rise
    once("moving", ANGLE, &[GOLD], 3.1),
    // Fill
    i("moving", ANGLE, &[rgb(0, 90, 255), WHITE], 3.5, true),
    // Finish
    MotionInfo { settles: Some(3.0), ..i("moving", ANGLE, &[rgb(0, 230, 0)], 3.5, true) },
    // Edges
    once("shapes", NONE, &[RED], 3.1),
    // Throb
    MotionInfo { flashes: Some(2.0), ..i("shapes", NONE, &[RED], 2.0, true) },
    // Border
    MotionInfo { settles: Some(0.0), ..i("shapes", NONE, &[WHITE], 2.0, true) },
    // Sides
    MotionInfo { settles: Some(0.4), ..i("shapes", NONE, &[RED], 1.5, true) },
    // Middle
    MotionInfo { settles: Some(0.4), ..i("shapes", NONE, &[RED], 1.5, true) },
    // Claws
    MotionInfo { settles: Some(0.4), ..i("shapes", NONE, &[RED], 1.5, true) },
    // Cross
    MotionInfo { settles: Some(0.85), ..i("shapes", NONE, &[RED], 1.5, true) },
    // Slash
    MotionInfo { size: 0.13, ..once("shapes", SIZE, &[rgb(216, 0, 0), rgb(86, 0, 0)], 2.7) },
    // Splatter
    MotionInfo { size: 0.55, ..once("shapes", SIZE, &[rgb(230, 0, 0), rgb(120, 0, 0)], 3.1) },
    // Beam
    MotionInfo { size: 0.25, ..i("shapes", &["origin", "size", "softness"], &[WHITE], 2.0, true) },
    // Arc
    MotionInfo { settles: Some(0.75), ..i("shapes", ORIGIN, &[WHITE], 2.0, true) },
    // Band
    MotionInfo { size: 0.34, settles: Some(0.0), ..i("shapes", &["angle", "size"], &[rgb(255, 215, 0)], 2.0, true) },
    // Sparkle
    i("texture", NONE, &[WHITE, GOLD, RED, BLUE], 1.8, true),
    // Heart
    MotionInfo { flashes: Some(0.5), ..i("shapes", ORIGIN, &[RED, DARK_RED], 1.8, true) },
    // Aid
    once("shapes", ORIGIN, &[GREEN], 2.7),
    // Spin
    MotionInfo { flashes: Some(1.2), ..i("shapes", ORIGIN, &[WHITE], 2.7, true) },
    // Faint
    MotionInfo { flashes: Some(2.4), ..i("whole", NONE, &[rgb(76, 58, 56), rgb(72, 21, 7)], 3.0, true) },
    // Dead
    MotionInfo { settles: Some(2.9), ..i("shapes", NONE, &[WHITE, rgb(155, 24, 24)], 3.5, true) },
    // FadeTo
    MotionInfo { settles: Some(0.8), ..i("whole", NONE, &[rgb(0, 60, 255)], 3.0, true) },
    // Span
    i("moving", ANGLE, &[rgb(70, 60, 160), rgb(170, 60, 130), rgb(240, 90, 50), rgb(255, 150, 40)], 3.0, true),
    // Halo
    i("shapes", ORIGIN, &[rgb(255, 200, 120), rgb(240, 90, 30), rgb(120, 20, 60), rgb(20, 0, 40)], 3.0, true),
    // Frame
    i("shapes", NONE, &[WHITE, rgb(0, 30, 60), rgb(0, 60, 105), rgb(60, 45, 150)], 3.0, true),
    // Drift
    MotionInfo { flashes: Some(1.1), ..i("moving", ANGLE, &[rgb(255, 0, 90), rgb(255, 140, 0), rgb(0, 200, 160), rgb(80, 0, 255)], 3.0, true) },
    // Course
    MotionInfo { settles: Some(2.3), ..i("whole", NONE, &[rgb(255, 0, 0), rgb(255, 150, 0), rgb(0, 200, 80), rgb(0, 80, 255)], 3.0, true) },
    // Cycle
    MotionInfo { flashes: Some(1.2), ..i("whole", NONE, &[rgb(255, 0, 0), rgb(255, 150, 0), rgb(0, 200, 80), rgb(0, 80, 255)], 3.0, true) },
    // Flag
    i("shapes", NONE, &[rgb(0, 40, 150), WHITE, RED, BLACK], 3.0, false),
    // Stars
    once("shapes", ORIGIN, &[ORANGE, WHITE], 2.4),
    // Pillars
    once("shapes", NONE, &[WHITE], 2.4),
    // Burn
    i("moving", ANGLE, &[rgb(245, 235, 215), rgb(255, 150, 40), rgb(120, 30, 0), BLACK], 3.0, false),
    // Wave
    MotionInfo { size: 0.25, softness: 1.0, ..once("moving", &["angle", "size", "softness"], &[rgb(255, 34, 0), rgb(255, 170, 0)], 1.0) },
    // Gradient
    MotionInfo { settles: Some(0.0), ..i("whole", ANGLE, &[rgb(255, 0, 90), rgb(80, 0, 255)], 3.0, true) },
    // Rainbow
    MotionInfo { flashes: Some(1.0),
        size: 1.0,
        ..i("moving", &["angle", "size"], &[RED, rgb(255, 200, 0), GREEN, CYAN, rgb(0, 40, 255), rgb(220, 0, 255)], 3.0, true)
    },
    // Chase
    MotionInfo { flashes: Some(1.5), ..i("moving", &["angle", "size", "softness"], &[WHITE, rgb(0, 140, 255)], 1.5, true) },
    // Scanner
    MotionInfo { flashes: Some(1.0), size: 0.18, softness: 0.7, ..i("moving", &["angle", "size", "softness"], &[RED], 2.0, true) },
    // Stripes
    MotionInfo { flashes: Some(2.0), size: 0.25, softness: 0.3, ..i("moving", &["angle", "size", "softness"], &[rgb(255, 200, 0), rgb(20, 8, 0)], 2.0, true) },
    // Wipe
    MotionInfo { softness: 0.3, ..once("moving", &["angle", "softness"], &[rgb(0, 200, 255), rgb(0, 60, 255)], 1.0) },
    // Drain
    MotionInfo { softness: 0.3, ..once("moving", &["angle", "softness"], &[rgb(255, 40, 0), rgb(255, 160, 0)], 1.0) },
    // RingIn
    MotionInfo { size: 0.15, softness: 1.0, ..once("shapes", &["origin", "size", "softness"], &[rgb(170, 0, 255)], 0.95) },
    // Breathe
    MotionInfo { flashes: Some(3.0), ..i("whole", NONE, &[rgb(0, 120, 255)], 3.0, true) },
    // Blink
    MotionInfo { softness: 0.2, flashes: Some(1.0), ..i("whole", &["softness"], &[RED], 1.0, true) },
    // Heartbeat
    MotionInfo { flashes: Some(0.35), ..i("whole", NONE, &[rgb(255, 0, 30)], 1.2, true) },
    // Wheel
    MotionInfo { flashes: Some(1.0), size: 0.25, softness: 0.4, ..i("shapes", &["angle", "origin", "size", "softness"], &[rgb(255, 90, 0)], 2.0, true) },
    // Snow
    i("nature", &["angle", "size"], &[rgb(235, 240, 255)], 4.0, true),
    // Water
    MotionInfo { size: 0.5, ..i("nature", &["angle", "size"], &[rgb(0, 20, 60), rgb(0, 90, 170), rgb(120, 220, 255)], 4.0, true) },
    // Aurora
    MotionInfo { size: 0.6, ..i("nature", &["angle", "size"], &[rgb(0, 255, 120), rgb(0, 180, 200), rgb(140, 40, 255)], 6.0, true) },
    // Confetti
    i("texture", SIZE, &[rgb(255, 40, 80), rgb(255, 200, 0), rgb(0, 220, 120), rgb(0, 140, 255), rgb(200, 60, 255)], 2.0, true),
    // Matrix
    MotionInfo { size: 0.5, ..i("texture", &["angle", "size"], &[rgb(180, 255, 180), rgb(0, 170, 40)], 2.0, true) },
    // Checker
    MotionInfo { size: 0.25, flashes: Some(1.0), ..i("shapes", &["angle", "size", "softness"], &[rgb(255, 0, 80), rgb(0, 60, 255)], 2.0, true) },
    // Pattern: a run shows all its frames once; how fast it may run, its frames say.
    MotionInfo {
        size: 1.0,
        softness: 0.0,
        ..i("shapes", &["pattern", "angle", "size", "softness", "origin"], &[rgb(255, 42, 109), rgb(255, 233, 208)], 1.0, true)
    },
    // Shape: a run plays its keyframes once; how fast it may run, they say. Its softness is
    // the edge of `soft`, in keys.
    MotionInfo { size: 1.0, softness: 0.5, ..i("shapes", &["shape", "softness"], &[rgb(47, 123, 255), rgb(255, 42, 109)], 1.0, true) },
];

/// A track's shape fields, filled in from the motion's where the track gives none.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    /// Degrees the motion's way is turned by, clockwise.
    pub angle: f32,
    pub size: f32,
    pub softness: f32,
    /// Where its middle is, 0 to 1; `[0.5, 0.5]` leaves the motion's own.
    pub origin: [f32; 2],
}

impl Shape {
    /// The motion's own.
    pub fn of(motion: Motion) -> Shape {
        let info = motion.info();
        Shape { angle: 0.0, size: info.size, softness: info.softness, origin: [0.5, 0.5] }
    }
}

/// The cell as a motion whose way is turned by `angle` degrees sees it: along its way
/// from 0 to 1 (`x`), and across it (`y`), so that the whole picture stays in 0 to 1.
pub fn turned(cell: Cell, angle: f32) -> Cell {
    if angle == 0.0 || !angle.is_finite() {
        return cell;
    }
    let (s, c) = angle.to_radians().sin_cos();
    let along = cell.x * c + cell.y * s;
    let across = cell.y * c - cell.x * s;
    let span = |a: f32, b: f32, c: f32, d: f32| (a.min(b).min(c).min(d), a.max(b).max(c).max(d));
    let (a0, a1) = span(0.0, c, s, c + s);
    let (b0, b1) = span(0.0, -s, c, c - s);
    Cell { x: (along - a0) / (a1 - a0).max(1e-6), y: (across - b0) / (b1 - b0).max(1e-6), ..cell }
}

/// A motion with its colours and shape, ready to draw lights.
#[derive(Clone, Copy, Debug)]
pub struct Pen<'a> {
    pub motion: Motion,
    pub colors: Colors<'a>,
    pub shape: Shape,
    seconds: f32,
    /// Whether it has a middle to move, and a way to turn.
    moves: bool,
    turns: bool,
    /// What a pattern draws.
    pattern: Option<&'a Pattern>,
    /// The shape a shape track moves.
    figure: Option<&'a Figure>,
}

impl<'a> Pen<'a> {
    pub fn new(motion: Motion, colors: Colors<'a>, shape: Shape) -> Self {
        let info = motion.info();
        // A pattern turns and moves its picture itself, in its cells, and a shape its
        // keyframes; a wheel turns itself.
        let pattern = matches!(motion, Motion::Pattern | Motion::Shape);
        let turns = info.uses.contains(&"angle") && motion != Wheel && !pattern && shape.angle != 0.0;
        let moves = info.uses.contains(&"origin") && !pattern && shape.origin != [0.5, 0.5];
        Pen { motion, colors, shape, seconds: info.seconds, moves, turns, pattern: None, figure: None }
    }

    /// The same drawing `pattern`, for the motion that draws one.
    pub fn with_pattern(self, pattern: Option<&'a Pattern>) -> Self {
        Pen { pattern, ..self }
    }

    /// The same moving `figure`, for the motion with keyframes.
    pub fn with_figure(self, figure: Option<&'a Figure>) -> Self {
        Pen { figure, ..self }
    }

    /// The colour and how much it covers (0 to 1) at `cell`, `t` of the motion's own
    /// seconds after it began, `u` of the way through a run that happens once.
    pub fn draw(&self, cell: Cell, t: f32, u: f32) -> (Rgb, f32) {
        let mut cell = cell;
        if self.moves {
            cell.x -= self.shape.origin[0] - 0.5;
            cell.y -= self.shape.origin[1] - 0.5;
        }
        if self.turns {
            cell = turned(cell, self.shape.angle);
        }
        let few = if cell.place == Place::Keys { None } else { few(self, cell, t, u) };
        few.unwrap_or_else(|| picture(self, cell, t, u))
    }
}

/// The same for a fan, a strip or a mouse, where the shapes that need a keyboard would
/// be lost: they come and go as a whole there, and signs that only point at keys don't
/// show. `None` for what looks the same either way.
fn few(pen: &Pen, cell: Cell, t: f32, u: f32) -> Option<(Rgb, f32)> {
    let (motion, colors, seconds) = (pen.motion, pen.colors, pen.seconds);
    let (main, other) = (colors.get(0), colors.get(1));
    Some(match motion {
        Hint | Border | Band | Clouds => (main, 0.0),
        Beam => (main, 0.25),
        Throb => picture(pen, Cell { edge: true, ..cell }, t, u),
        Edges => (main, held(t, 0.35, 1.2, 2.2)),
        Burst => (colors.mix((t - 0.15) / 2.1 + noise(cell.seed) * 0.2), held(t, 0.2, 1.7, seconds)),
        Arc => (main, flicker(t) * (0.95 + 0.05 * (TAU * t * 0.5).sin())),
        Middle | Claws | Cross => (struck(main, t), 1.0),
        Slash => (main, held(t, 0.3, 0.6, 1.7)),
        Splatter => (blend(main, other, u), (1.0 - u).powi(2) * (t * 5.0).min(1.0)),
        Aid => (main, held(t, 0.35, 1.4, seconds)),
        Heart => (blend(other, main, beat(t, 0.15).max(0.7 * beat(t, 0.65))), 0.85),
        Ring => (blend(other, main, u), (1.0 - u).powi(2)),
        Bar | Pulse | Stars | Pillars => (main, held(t, 0.35, 1.1, 1.9)),
        Recoil => (main, (1.0 - u) * (t * 12.0).min(1.0)),
        Flight => (colors.mix(((cell.y - 0.08) / 0.84).clamp(0.0, 1.0)), 1.0),
        Fill => (main, ((t - 0.5) / 1.4).clamp(0.0, 1.0)),
        Dead => (dying(t), 1.0),
        _ => return None,
    })
}

fn picture(pen: &Pen, cell: Cell, t: f32, u: f32) -> (Rgb, f32) {
    let (motion, colors, shape, seconds) = (pen.motion, pen.colors, &pen.shape, pen.seconds);
    let Cell { x, y, edge, seed, .. } = cell;
    let (main, other) = (colors.get(0), colors.get(1));
    let own = noise(seed);
    // A broad wave: all of it is lit for a moment before it leaves where it came from.
    let crossing = |at: f32| {
        let comes = ((t - at * 0.25) / 0.25).clamp(0.0, 1.0);
        comes * (1.0 - (t - 0.5 - at * 0.3) / 0.3).clamp(0.0, 1.0)
    };
    // From the top row to the bottom one.
    let down = ((y - 0.08) / 0.84).clamp(0.0, 1.0);
    match motion {
        Still => (main, 1.0),
        FadeTo => (main, (t / 0.8).min(1.0)),
        Sky => (colors.mix(down), 1.0),
        Land => {
            let g = grain(seed, t, 0.5);
            (scaled(colors.mix(down + (own - 0.5) * 0.55), 0.6 + 0.6 * g), 1.0)
        }
        Ground => {
            let g = grain(seed, t, 0.3);
            let there = y > HORIZON + (own - 0.5) * 0.35;
            (colors.mix(g * g * 1.1), if there { 1.0 } else { 0.0 })
        }
        Shore => (colors.mix(grain(seed, t, 1.0)), if y > 0.5 { 1.0 } else { 0.0 }),
        Clouds => {
            let a = (TAU * (x * 1.3 - t * 0.28)).sin() * (TAU * (y * 0.6 + x * 0.4 + t * 0.11)).cos();
            (main, ((a - 0.55) * 2.2).clamp(0.0, 0.8))
        }
        Flight => {
            let white = [rgb(235, 240, 245)];
            let (white, cloud) = picture(&Pen::new(Clouds, Colors(&white), *shape), cell, t, u);
            (blend(colors.mix(down), blend(colors.mix(1.0), white, 0.8), cloud), 1.0)
        }
        Grain => (colors.mix(grain(seed, t, 1.1)), 1.0),
        Noise => (colors.mix(grain(seed, t, 3.0)), 1.0),
        Fall => {
            // Each column at its own speed; a drop is one light with a fading tail.
            let column = seed % 97;
            let way = t * (3.0 + 2.5 * noise(column)) - y * 6.0 + noise(column + 40) * 60.0;
            let drop = noise(column.wrapping_mul(57).wrapping_add(whole(way.floor().max(0.0))));
            let bright = (0.05 + drop * (0.85 + 0.6 * (1.0 - way.fract()))).min(1.0);
            (colors.mix(bright), 0.55 + 0.45 * bright)
        }
        Flames => {
            let heat = (grain(seed, t, 1.7) * 0.75 + y * 0.45).clamp(0.0, 1.0);
            (colors.mix(heat), (0.35 + heat).min(1.0))
        }
        Pulse => {
            let d = (((x - 0.5) * 1.1).powi(2) + ((y - 0.5) * 0.4).powi(2)).sqrt();
            let ramp = (0.15 * (shape.softness / 0.3)).max(0.005);
            let edge = |at: f32| ((t - at - d * 0.9) / ramp).clamp(0.0, 1.0);
            (main, edge(0.05) * (1.0 - edge(1.0)))
        }
        Recoil => {
            let end = (((x - 0.5).abs() - 0.12) / 0.3).clamp(0.0, 1.0);
            (main, end * (1.0 - u) * (t * 12.0).min(1.0))
        }
        Flash => (main, (if u < 0.45 { u / 0.4 } else { (1.0 - u) / 0.5 }).min(1.0)),
        Lightning => {
            // A few lights first, then the whole sky.
            let bolt = if own > 1.0 - shape.size { held(t, 0.35, 0.9, 1.8) } else { 0.0 };
            let sky = held(t - 0.4, 0.3, 0.7, 1.6).max(0.0) * (0.4 + 0.5 * noise(seed + 21));
            (main, bolt.max(sky))
        }
        Glow => (blend(other, main, 0.65 + 0.35 * (TAU * t / 2.6).sin()), 0.8),
        Hint => (blend(WHITE, main, ((t % 1.3) / 0.6).min(1.0)), 1.0),
        Alarm => {
            let at = t % 0.8;
            (main, if at < 0.12 { at / 0.12 } else { (1.0 - (at - 0.12) / 0.45).max(0.0) })
        }
        Turns => {
            let turn = t / 0.52;
            let cover = (1.5 - (turn.fract() - 0.18 - x * 0.45).abs() * 5.0).clamp(0.0, 1.0);
            (if whole(turn).is_multiple_of(2) { main } else { other }, cover)
        }
        Ring => {
            let d = ((x - 0.5).powi(2) + ((y - 0.5) * 0.6).powi(2)).sqrt();
            let cover = band((d - u * 0.75).abs(), shape.size, shape.softness) * (1.0 - u * u);
            (blend(other, main, u), cover)
        }
        Burst => {
            let d = ((x - 0.4).powi(2) + ((y - 0.5) * 0.4).powi(2)).sqrt();
            let since = u - d * 0.12;
            let heat = 0.92 - since * 1.1 + (own - 0.5) * 0.9;
            (colors.mix(1.0 - heat), if since < 0.0 { 0.0 } else { (heat * 3.0).clamp(0.0, 1.0) })
        }
        Bar => {
            let half = 0.6 - 0.25 * ((t - 0.2) / 0.4).clamp(0.0, 1.0) - 0.12 * ((t - 0.7) / 0.5).clamp(0.0, 1.0);
            let between = ((half - (y - 0.5).abs()) * 5.0 + 0.5).clamp(0.0, 1.0);
            (main, 0.85 * between * held(t, 0.6, 0.9, 2.0))
        }
        Up => (blend(main, other, 1.0 - y), crossing(1.0 - y)),
        Down => (blend(main, other, y), crossing(y)),
        Left => (main, crossing(1.0 - x)),
        Right => (main, crossing(x)),
        Rise => {
            let comes = ((t - (1.0 - y) * 0.3) / 0.25).clamp(0.0, 1.0);
            (colors.mix(x), comes * ((seconds - t) / 1.0).clamp(0.0, 1.0))
        }
        Fill => {
            let comes = ((t - 0.5 - (1.0 - y) * 0.9) / 0.25).clamp(0.0, 1.0);
            let glitter = ((grain(seed, t, 1.4) - 0.8) * 6.0).clamp(0.0, 1.0);
            (blend(main, other, if t > 1.8 { glitter } else { 0.0 }), comes)
        }
        Finish => {
            let first = 0.35 * (1.0 - (1.0 - y - (t * 3.0 - 0.4)).abs() / 0.5).max(0.0);
            let then = ((t - 1.1 - (1.0 - y) * 0.5) / 1.4).clamp(0.0, 1.0);
            (scaled(main, first.max(then)), 1.0)
        }
        Edges => {
            let k = (t / 0.3).min((seconds - t) / 0.8).clamp(0.0, 1.0);
            (main, if edge { k } else { 0.0 })
        }
        Throb => {
            let at = t % 2.0;
            let k = if at < 0.25 { at / 0.25 } else { (1.0 - (at - 0.25) / 1.3).max(0.0) };
            (main, if edge { k } else { 0.0 })
        }
        Border => (main, if edge { 1.0 } else { 0.0 }),
        Sides => (struck(main, t), if !(0.18..0.8).contains(&x) { 1.0 } else { 0.0 }),
        Middle => {
            let there = (0.1..0.62).contains(&x) && (0.33..0.84).contains(&y);
            (struck(main, t), if there { 1.0 } else { 0.0 })
        }
        Claws => {
            let across = (x * 22.0 + y * 7.0 - 6.0) / 4.5;
            let there = (0.0..3.0).contains(&across) && across.fract() < 0.5;
            let behind = other != main && !there;
            (if behind { other } else { struck(main, t) }, if there || behind { 1.0 } else { 0.0 })
        }
        Cross => {
            let stroke = |k: f32| ((x - 0.34) * 1.7 * k - (y - 0.5)).abs() < 0.12;
            let (first, second) = (stroke(-1.0), stroke(1.0) && t > 0.45);
            let band = other != main && !first && !second && (0.33..0.67).contains(&y);
            let color = if band { other } else { struck(main, if second { t - 0.45 } else { t }) };
            (color, if first || second || band { 1.0 } else { 0.0 })
        }
        Slash => {
            let away = (x + y * 0.45 - 0.55).abs();
            let k = shape.size / 0.13;
            let color = if away < 0.13 * k { blend(WHITE, main, (t - 0.1) / 0.35) } else { other };
            let cover = if away < 0.3 * k { held(t, 0.17, 0.9, seconds) } else { 0.0 };
            (color, cover)
        }
        Splatter => {
            let goes = 0.7 + noise(seed + 3) * 1.3;
            let cover = held(t, 0.25, goes, goes + 1.1);
            (blend(other, main, noise(seed + 9)), if own > 1.0 - shape.size { cover } else { 0.0 })
        }
        Beam => {
            let k = shape.size / 0.25;
            let d = (((x - 0.46) / (0.25 * k)).powi(2) + ((y - 0.5) / (0.62 * k)).powi(2)).sqrt();
            let soft = (shape.softness / 0.5).max(0.01);
            (main, ((1.25 - d) * 1.6 / soft).clamp(0.0, 1.0))
        }
        Arc => {
            let d = (((x - 0.37) / 0.3).powi(2) + ((y - 0.8) / 0.56).powi(2)).sqrt();
            let there = y < 0.8 && (0.68..1.15).contains(&d);
            (main, if there { flicker(t) * (0.95 + 0.05 * (TAU * t * 0.5).sin()) } else { 0.0 })
        }
        Band => {
            let half = shape.size / 2.0;
            (main, if (0.5 - half..0.5 + half).contains(&y) { 1.0 } else { 0.0 })
        }
        Sparkle => {
            let twinkle = (TAU * (t * 0.9 + own)).sin().max(0.0).powi(3);
            let n = colors.count() as f32;
            let color = colors.get((noise(seed + 7) * (n - 0.01)) as usize);
            (color, twinkle)
        }
        Heart => {
            // From two arches down to a point.
            let away = (x - 0.3).abs() - 0.19 * (1.0 - (y - 0.25).max(0.0) / 0.72);
            let arch = y > 0.17 || (0.05..0.16).contains(&(x - 0.3).abs());
            let cover = match away {
                _ if !arch || away > 0.02 => 0.0,
                a if a > -0.06 => beat(t, 0.15).max(beat(t, 0.65)),
                _ => beat(t, 0.65),
            };
            (main, cover)
        }
        Aid => {
            let cover = held(t, 0.35, 1.6, seconds);
            let there = (y - 0.5).abs() < 0.17 || (x - 0.47).abs() < 0.046;
            if there { (main, cover) } else { (scaled(WHITE, 0.3), cover * (1.0 - t / 1.3).max(0.0)) }
        }
        Spin => {
            // In lights, since a fan is as wide as it is high and a keyboard isn't.
            let (middle, wide, high) = if cell.place == Place::Keys { (0.34, 22.0, 6.0) } else { (0.5, 8.0, 8.0) };
            let (dx, dy) = ((x - middle) * wide, (y - 0.5) * high);
            let (sin, cos) = (t * 2.6).sin_cos();
            let (away, along) = ((dx * sin - dy * cos).abs(), (dx * cos + dy * sin).abs());
            (main, if along < 4.6 { (1.7 - away).clamp(0.0, 1.0) } else { 0.0 })
        }
        Faint => {
            let turn = 0.5 - 0.5 * (TAU * t / 2.4).cos();
            (scaled(blend(other, main, turn), 0.35 + 0.65 * grain(seed, t, 0.8)), 1.0)
        }
        Span => {
            let g = grain(seed, t, 0.5);
            (scaled(colors.mix(x + (own - 0.5) * 0.4), 0.6 + 0.6 * g), 1.0)
        }
        Halo => {
            let d = (((x - 0.4) / 0.5).powi(2) + ((y - 0.5) / 0.9).powi(2)).sqrt();
            (scaled(colors.mix(d + (own - 0.5) * 0.3), 0.7 + 0.45 * grain(seed, t, 0.7)), 1.0)
        }
        Frame if edge => (main, 1.0),
        Frame => {
            // The others inside, the last one going on.
            let mut inner = [BLACK; 9];
            let n = colors.count();
            for (i, c) in inner.iter_mut().enumerate().take(n) {
                *c = colors.get(i + 1);
            }
            (Colors(&inner[..n]).mix(grain(seed, t, 0.8)), 1.0)
        }
        Drift => (colors.turn(x + y * 0.12 - t * 0.22), 1.0),
        Flag => {
            let stripe = if whole(y * 6.0).is_multiple_of(2) { other } else { colors.get(2) };
            let flag = if x < 0.38 && y < 0.6 { main } else { stripe };
            let after = scaled(colors.last(), (0.3 + 0.9 * grain(seed, t, 1.2)).min(1.0) * (1.0 - (t - 1.3) / 1.7).clamp(0.0, 1.0));
            (blend(flag, after, (t - 0.75 - (1.0 - x) * 0.5) / 0.25), (1.0 - (t - 2.6) / 0.4).clamp(0.0, 1.0))
        }
        Stars | Pillars => {
            let (color, disc) = picture(&Pen::new(Pulse, colors, Shape::of(Pulse)), cell, t * 1.2, u);
            let (there, white) = if motion == Stars {
                let twinkle = 0.5 + 0.5 * (TAU * (t * 0.8 + noise(seed + 5))).sin();
                (if own > 0.66 { twinkle * held(t - 0.3, 0.3, 1.3, 2.1) } else { 0.0 }, true)
            } else {
                let column = whole(x * 22.0) / 3;
                let lit = ((TAU * (t * 0.6 + noise(column + 11))).sin() * 2.0 - 0.6).clamp(0.0, 1.0);
                (lit * held(t - 0.5, 0.2, 1.0, 1.9), own > 0.82)
            };
            let there = there.max(0.0);
            (blend(color, if white { WHITE } else { other }, there), disc.max(there))
        }
        Burn => {
            let burnt = (y - 1.2 + (t - 0.2) * 0.55 + (own - 0.5) * 0.35) * 3.0;
            (colors.mix(burnt), (1.0 - (t - 2.5) / 0.4).clamp(0.0, 1.0))
        }
        Course => {
            let over = colors.last() == BLACK;
            (colors.mix(t / 2.2), if over { (1.0 - (t - 1.9) / 0.4).clamp(0.0, 1.0) } else { 1.0 })
        }
        Cycle => (colors.turn(t / 4.8), 1.0),
        Dead if edge => (scaled(other, 0.3 + 0.7 * own), (t * 3.0).min(1.0)),
        Dead => (dying(t), 1.0),
        Wave => {
            let half = shape.size / 2.0;
            let middle = -half + u * (1.0 + 2.0 * half);
            (colors.mix(x), band((x - middle).abs(), half, shape.softness))
        }
        Gradient => (colors.mix(x), 1.0),
        Rainbow => (colors.turn(x / shape.size.max(0.02) - t / seconds), 1.0),
        Chase => {
            // The head goes round a loop as long as the way and its tail, so that the
            // tail leaves before the head comes again.
            let tail = shape.size.max(0.02);
            let head = (t / seconds).rem_euclid(1.0) * (1.0 + tail);
            let behind = head - x;
            let ahead = (shape.softness * 0.06).max(1e-3);
            let cover = if behind >= 0.0 {
                (1.0 - behind / tail).clamp(0.0, 1.0).powi(2)
            } else {
                (1.0 + behind / ahead).clamp(0.0, 1.0)
            };
            (blend(main, other, behind / tail), cover)
        }
        Scanner => {
            let half = shape.size / 2.0;
            let middle = half + (0.5 - 0.5 * (TAU * t / seconds).cos()) * (1.0 - 2.0 * half);
            let away = (x - middle).abs();
            (blend(main, other, away / half.max(1e-3)), band(away, half, shape.softness))
        }
        Stripes => {
            let k = triangle(x / shape.size.max(0.02) - t / seconds);
            let soft = shape.softness.max(0.01);
            (blend(main, other, ((k - 0.5) / soft + 0.5).clamp(0.0, 1.0)), 1.0)
        }
        Wipe => {
            // Fills over the first seven tenths of a run, then stays.
            let soft = (shape.softness * 0.3).max(1e-3);
            let front = (u / 0.7).min(1.0) * (1.0 + soft);
            (colors.mix(x), ((front - x) / soft).clamp(0.0, 1.0))
        }
        Drain => {
            // Full for the first three tenths, then empties from the far end.
            let soft = (shape.softness * 0.3).max(1e-3);
            let front = (1.0 - ((u - 0.3) / 0.7).clamp(0.0, 1.0)) * (1.0 + soft);
            (colors.mix(x), ((front - x) / soft).clamp(0.0, 1.0))
        }
        RingIn => {
            let d = ((x - 0.5).powi(2) + ((y - 0.5) * 0.6).powi(2)).sqrt();
            let radius = 0.85 - u * (0.85 + shape.size);
            let comes = (u / 0.15).min(1.0);
            (main, band((d - radius).abs(), shape.size, shape.softness) * comes)
        }
        Breathe => {
            let k = 0.5 - 0.5 * (TAU * t / seconds).cos();
            (colors.get(whole(t / seconds) as usize % colors.count()), k * k * (3.0 - 2.0 * k))
        }
        Blink => {
            let at = (t / seconds).rem_euclid(1.0);
            let soft = shape.softness * 0.25;
            let on = if at >= 0.5 {
                0.0
            } else if soft <= 1e-3 {
                1.0
            } else {
                (at.min(0.5 - at) / soft).clamp(0.0, 1.0)
            };
            (colors.get(whole(t / seconds) as usize % colors.count()), on)
        }
        Heartbeat => {
            let at = t % seconds;
            let bump = |since: f32| if since < 0.0 { 0.0 } else if since < 0.05 { since / 0.05 } else { (1.0 - (since - 0.05) / 0.25).max(0.0) };
            (main, bump(at).max(0.75 * bump(at - 0.35)))
        }
        Wheel => {
            let (dx, dy) = (x - 0.5, y - 0.5);
            let n = colors.count();
            let around = dy.atan2(dx) / TAU - t / seconds - shape.angle / 360.0;
            let k = (around * n as f32).rem_euclid(1.0);
            let i = whole((around * n as f32).floor().rem_euclid(n as f32)) as usize % n;
            let half = shape.size.clamp(0.02, 1.0) / 2.0;
            (colors.get(i), band((k - half).abs(), half, shape.softness))
        }
        Snow => {
            let column = whole(x * 24.0);
            let fall = y * 2.0 - t / seconds * (0.8 + 0.6 * noise(column + 3)) - noise(column) * 7.0;
            let flake = fall.rem_euclid(1.0);
            let near = (shape.size * 0.4).max(0.02);
            let cover = if flake < near { 1.0 - flake / near } else { 0.0 };
            let lit = cover * (0.6 + 0.4 * noise(column * 7 + whole(fall.floor().rem_euclid(64.0))));
            if colors.0.len() > 1 { (blend(other, main, lit), 1.0) } else { (main, lit) }
        }
        Water => {
            let k = 1.0 / shape.size.max(0.02);
            let w = t / seconds * TAU;
            let a = (TAU * x * 1.7 * k + w).sin() + (TAU * y * 1.1 * k - w * 0.7).sin() + (TAU * (x + y) * 0.9 * k + w * 0.5).sin();
            let v = (a / 3.0 * 0.5 + 0.5).clamp(0.0, 1.0);
            (colors.mix(v * v * (3.0 - 2.0 * v)), 1.0)
        }
        Aurora => {
            let k = 1.0 / shape.size.max(0.02);
            let w = t / seconds;
            let sway = 0.3 * (TAU * (x * 0.5 * k + w)).sin();
            let curtain = 0.5 + 0.5 * (TAU * (x * 0.8 * k + sway - w * 0.5)).sin();
            let height = (1.1 - y * 1.3 + 0.35 * curtain).clamp(0.0, 1.0);
            (colors.mix(0.5 + 0.5 * (TAU * (x * 0.6 * k + w * 0.4)).sin()), (curtain * height).clamp(0.0, 1.0))
        }
        Confetti => {
            let period = seconds * (0.6 + 0.8 * noise(seed + 1));
            let run = t / period + noise(seed + 2);
            let at = run.rem_euclid(1.0);
            let lasts = shape.size.clamp(0.02, 1.0);
            let n = colors.count() as f32;
            let color = colors.get((noise(seed.wrapping_add(whole(run.floor().max(0.0)).wrapping_mul(13))) * (n - 0.01)) as usize);
            (color, if at < lasts { (1.0 - at / lasts).powi(2) } else { 0.0 })
        }
        Matrix => {
            let column = whole(x * 24.0);
            let head = t / seconds * (0.7 + 0.6 * noise(column + 5)) + noise(column + 9) * 5.0;
            let behind = (head - y * 0.9).rem_euclid(1.5);
            let tail = shape.size.clamp(0.02, 1.5);
            let cover = if behind < tail { (1.0 - behind / tail).powf(1.5) } else { 0.0 };
            (blend(main, other, behind / (tail * 0.25).max(1e-3)), cover)
        }
        // Drawn light by light here; laid over lights, it is drawn with the pattern's
        // own moment for all of them and shares for small devices (`Animation::draw_placed`).
        Pattern => match pen.pattern {
            Some(p) => p.at(&p.moment(t / seconds, shape), &colors, shape, x, y),
            None => (main, 0.0),
        },
        // Drawn point by point here, in a picture 6.25 keys high; laid over lights, each
        // light is a rectangle of its own (`Animation::draw_placed`).
        Shape => match pen.figure {
            Some(f) => f.at_point(f64::from(t / seconds), &colors, f64::from(shape.softness), f64::from(x), f64::from(y)),
            None => (main, 0.0),
        },
        Checker => {
            let size = shape.size.max(0.02);
            let odd = (whole(x / size) + whole(y / size)).is_multiple_of(2);
            let k = triangle(t / seconds);
            let soft = shape.softness.max(0.01);
            let k = ((k - 0.5) / soft + 0.5).clamp(0.0, 1.0);
            (if odd { blend(main, other, k) } else { blend(other, main, k) }, 1.0)
        }
    }
}

/// How many lines of keys the lower part of a picture leaves to the sky.
const HORIZON: f32 = 0.34;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_motion_is_listed_once_with_its_id() {
        assert_eq!((Motion::ALL.len(), INFO.len()), (ID.len(), ID.len()));
        for m in Motion::ALL {
            assert_eq!(Motion::ALL.iter().filter(|x| *x == m).count(), 1, "{m:?}");
            let back: Motion = serde_json::from_value(serde_json::json!(m.id())).unwrap();
            assert_eq!(back, *m);
        }
        assert_eq!(FadeTo.id(), "fade_to");
        assert_eq!(RingIn.id(), "ring_in");
    }

    #[test]
    fn every_motion_has_colours_and_a_time() {
        for m in Motion::ALL {
            let info = m.info();
            assert!(!info.colors.is_empty() && info.colors.len() <= 8, "{m:?}");
            assert!(info.seconds > 0.0, "{m:?}");
            assert!(info.uses.iter().all(|u| ["angle", "size", "softness", "origin", "pattern", "shape"].contains(u)), "{m:?}");
            if m.happens_once() {
                assert!(!info.goes_on, "{m:?}");
            }
        }
    }

    #[test]
    fn a_turned_way_keeps_the_picture_in_its_box() {
        let cell = |x, y| Cell { x, y, edge: false, place: Place::Keys, seed: 0 };
        let quarter = turned(cell(0.2, 0.9), 90.0);
        assert!((quarter.x - 0.9).abs() < 1e-5 && (quarter.y - 0.8).abs() < 1e-5, "{quarter:?}");
        for angle in [30.0, 45.0, 135.0, 200.0, -60.0] {
            for (x, y) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0), (0.5, 0.5)] {
                let c = turned(cell(x, y), angle);
                assert!((-1e-4..=1.0001).contains(&c.x) && (-1e-4..=1.0001).contains(&c.y), "{angle} {c:?}");
            }
        }
    }
}
