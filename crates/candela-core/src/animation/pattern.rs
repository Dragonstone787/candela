//! Patterns the user draws: frames of cells in a track's colours, shown one after the
//! other and moved as a whole. A frame is a list of rows, each a string: `.` is nothing,
//! `1` to `8` a colour of the track by its number.
//!
//! The frames are read once into small numbers and shared between clones of a track
//! ([`Frames`]); drawing then only looks cells up. What depends on the track as a whole
//! (how often it flashes in a run) and on the lights (which part of the picture a light
//! of a small device stands for) is worked out once, when the track is laid over its
//! lights ([`super::Placed`]), never for a picture. `web/js/lib/animation.js` draws the
//! same.
//!
//! Places are counted in the pattern's cells, so that turning and growing keep a circle
//! drawn on 24 × 6 round on a keyboard, whose keys are about as wide as high.

use super::paint::Colors;
use super::{FLASH_MS, Shape};
use crate::Rgb;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::f32::consts::TAU;
use std::sync::Arc;

pub const MAX_FRAMES: usize = 32;
pub const MAX_COLUMNS: usize = 48;
pub const MAX_ROWS: usize = 24;
/// Cells in all frames together.
pub const MAX_CELLS: usize = 12_288;

/// The order the frames come in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Order {
    /// 1 2 3 1 2 3.
    #[default]
    Round,
    /// 1 2 3 2 1 2 3.
    Back,
}

/// How the picture moves as a whole, one way for each run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Move {
    #[default]
    None,
    /// Along the track's angle: by one picture, or in and out again without `repeat`.
    Slide,
    /// There and back along the angle, a quarter of the picture in all.
    Sway,
    /// Once round the origin.
    Turn,
    /// From nothing to its size, from the origin.
    Grow,
    /// From its size to nothing.
    Shrink,
    /// A little larger and smaller round the origin.
    Beat,
    /// Its strength up and down.
    Breathe,
}

impl Move {
    /// Whether it begins anew with each run instead of going on: a picture that grows
    /// starts from nothing again.
    pub fn starts_again(self) -> bool {
        matches!(self, Move::Grow | Move::Shrink)
    }
}

fn is_round(v: &Order) -> bool {
    *v == Order::Round
}
fn is_still(v: &Move) -> bool {
    *v == Move::None
}
fn is_zero(v: &f32) -> bool {
    *v == 0.0
}
fn is_false(v: &bool) -> bool {
    !*v
}

/// A pattern: its frames and how they are shown.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pattern {
    pub frames: Frames,
    #[serde(default, skip_serializing_if = "is_round")]
    pub order: Order,
    /// How much of a frame's time goes into the change to the next one, 0 to 1.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub fade: f32,
    #[serde(default, rename = "move", skip_serializing_if = "is_still")]
    pub moves: Move,
    /// The picture goes on beside itself on all sides.
    #[serde(default, skip_serializing_if = "is_false")]
    pub repeat: bool,
}

/// The frames as they were given, and read into numbers once: shared between clones.
#[derive(Clone)]
pub struct Frames(Arc<Read>);

struct Read {
    given: Vec<Vec<String>>,
    width: usize,
    height: usize,
    /// Frame after frame, row after row: 0 nothing, 1 to 8 a colour. Empty when the
    /// frames can't be drawn (too large, or no frame at all).
    cells: Box<[u8]>,
}

impl Frames {
    /// Frames from their rows, as the JSON has them.
    pub fn new(given: Vec<Vec<String>>) -> Self {
        let height = given.first().map_or(0, Vec::len);
        let width = given.first().and_then(|f| f.first()).map_or(0, |r| r.chars().count());
        let fits = !given.is_empty()
            && given.len() <= MAX_FRAMES
            && (1..=MAX_COLUMNS).contains(&width)
            && (1..=MAX_ROWS).contains(&height)
            && width * height * given.len() <= MAX_CELLS;
        let mut cells = Vec::new();
        if fits {
            cells = vec![0u8; width * height * given.len()];
            for (f, frame) in given.iter().enumerate() {
                for (r, row) in frame.iter().take(height).enumerate() {
                    for (c, ch) in row.chars().take(width).enumerate() {
                        cells[(f * height + r) * width + c] = cell_of(ch).unwrap_or(0);
                    }
                }
            }
        }
        Frames(Arc::new(Read { given, width, height, cells: cells.into_boxed_slice() }))
    }

    /// How many frames there are.
    pub fn len(&self) -> usize {
        self.0.given.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.given.is_empty()
    }

    /// Columns and rows of a frame.
    pub fn size(&self) -> (usize, usize) {
        (self.0.width, self.0.height)
    }

    /// The rows of each frame, as given.
    pub fn given(&self) -> &[Vec<String>] {
        &self.0.given
    }

    /// Whether they were read and can be drawn.
    fn drawable(&self) -> bool {
        !self.0.cells.is_empty()
    }

    /// The cell of frame `f` at column `c`, row `r`: 0 for nothing.
    fn cell(&self, f: usize, c: usize, r: usize) -> u8 {
        let Read { width, height, cells, .. } = &*self.0;
        cells[(f * height + r) * width + c]
    }

    fn validate(&self) -> Result<(), String> {
        let given = &self.0.given;
        if given.is_empty() || given.len() > MAX_FRAMES {
            return Err(format!("a pattern has 1 to {MAX_FRAMES} frames, this one {}", given.len()));
        }
        let (width, height) = self.size();
        if !(1..=MAX_ROWS).contains(&height) {
            return Err(format!("a frame has 1 to {MAX_ROWS} rows, the first {height}"));
        }
        if !(1..=MAX_COLUMNS).contains(&width) {
            return Err(format!("a frame has 1 to {MAX_COLUMNS} columns, the first {width}"));
        }
        for (f, frame) in given.iter().enumerate() {
            if frame.len() != height {
                return Err(format!("frame {} has {} rows, the first {height}", f + 1, frame.len()));
            }
            for (r, row) in frame.iter().enumerate() {
                let n = row.chars().count();
                if n != width {
                    return Err(format!("frame {}, row {} has {n} columns, the first {width}", f + 1, r + 1));
                }
                if let Some(ch) = row.chars().find(|ch| cell_of(*ch).is_none()) {
                    return Err(format!("frame {}, row {} has {ch:?}: a cell is . or 1 to 8", f + 1, r + 1));
                }
            }
        }
        let cells = width * height * given.len();
        if cells > MAX_CELLS {
            return Err(format!("its frames have {cells} cells together, at most {MAX_CELLS}"));
        }
        Ok(())
    }
}

/// A cell's number from its letter: `.` nothing, `1` to `8` a colour.
fn cell_of(ch: char) -> Option<u8> {
    match ch {
        '.' => Some(0),
        '1'..='8' => Some(ch as u8 - b'0'),
        _ => None,
    }
}

impl PartialEq for Frames {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0) || self.0.given == other.0.given
    }
}

impl std::fmt::Debug for Frames {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (w, h) = self.size();
        write!(f, "Frames({} of {w} × {h})", self.len())
    }
}

impl Serialize for Frames {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        self.0.given.serialize(s)
    }
}

impl<'de> Deserialize<'de> for Frames {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(Frames::new(Vec::<Vec<String>>::deserialize(d)?))
    }
}

/// Where a pattern is at one moment: which frames show, and how the picture is moved.
/// Worked out once for a track for each picture, then used for every light.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Moment {
    /// The frame that shows, the one that comes next and how much of that one.
    a: usize,
    b: usize,
    k: f32,
    /// How far the picture is moved, in cells.
    shift: [f32; 2],
    /// The sine and cosine of how far it is turned, clockwise.
    turn: Option<(f32, f32)>,
    /// How large it is.
    scale: f32,
    /// Its strength.
    strength: f32,
}

impl Pattern {
    pub fn validate(&self) -> Result<(), String> {
        self.frames.validate()?;
        if !(self.fade.is_finite() && (0.0..=1.0).contains(&self.fade)) {
            return Err(format!("its fade must be 0 to 1, not {}", self.fade));
        }
        Ok(())
    }

    /// Whether it never changes: one frame that doesn't move.
    pub fn still(&self) -> bool {
        self.frames.len() <= 1 && self.moves == Move::None
    }

    /// Where it is `runs` runs after it began (a run shows all frames once).
    pub fn moment(&self, runs: f32, shape: &Shape) -> Moment {
        let n = self.frames.len().max(1);
        let (w, h) = self.frames.size();
        let (w, h) = (w as f32, h as f32);
        // Each frame for the same time, whatever the order.
        let step = runs * n as f32;
        let at = step.floor();
        let within = step - at;
        let (a, b) = match self.order {
            Order::Back if n > 1 => {
                let m = 2 * n - 2;
                let j = (at.rem_euclid(m as f32) as usize) % m;
                let back = |j: usize| if j < n { j } else { m - j };
                (back(j), back((j + 1) % m))
            }
            _ => {
                let j = (at.rem_euclid(n as f32) as usize) % n;
                (j, (j + 1) % n)
            }
        };
        let fade = if self.fade.is_finite() { self.fade.clamp(0.0, 1.0) } else { 0.0 };
        let k = if fade <= 0.0 { 0.0 } else { ((within - (1.0 - fade)) / fade).clamp(0.0, 1.0) };
        let p = runs.rem_euclid(1.0);
        let wave = (TAU * p).sin();
        let mut m = Moment { a, b, k, shift: [0.0, 0.0], turn: None, scale: 1.0, strength: 1.0 };
        // Straight ways exactly, so that a picture sliding down doesn't creep sideways.
        let snap = |v: f32| if v.abs() < 1e-6 { 0.0 } else { v };
        let (sin, cos) = shape.angle.to_radians().sin_cos();
        let (sin, cos) = (snap(sin), snap(cos));
        // One picture along the way, in cells.
        let along = w * cos.abs() + h * sin.abs();
        match self.moves {
            Move::None => {}
            Move::Slide if self.repeat => {
                let by = runs * along;
                m.shift = [(by * cos).rem_euclid(w), (by * sin).rem_euclid(h)];
            }
            Move::Slide => {
                // From where it has just gone out of sight on one side to where it goes
                // out of sight on the other: what shows of the picture, along the way.
                let (lo, hi) = self.window(shape);
                let over = |x0: f32, x1: f32, y0: f32, y1: f32| {
                    let v = [x0 * cos + y0 * sin, x1 * cos + y0 * sin, x0 * cos + y1 * sin, x1 * cos + y1 * sin];
                    (v[0].min(v[1]).min(v[2]).min(v[3]), v[0].max(v[1]).max(v[2]).max(v[3]))
                };
                let (seen0, seen1) = over(lo[0], hi[0], lo[1], hi[1]);
                let (pic0, pic1) = over(0.0, w, 0.0, h);
                let from = seen0 - pic1;
                let by = from + (seen1 - pic0 - from) * p;
                m.shift = [by * cos, by * sin];
            }
            Move::Sway => {
                let by = along / 8.0 * wave;
                m.shift = [by * cos, by * sin];
            }
            Move::Turn => m.turn = Some((TAU * p).sin_cos()),
            Move::Grow => m.scale = p,
            Move::Shrink => m.scale = 1.0 - p,
            Move::Beat => m.scale = 1.0 + 0.15 * wave,
            Move::Breathe => {
                let k = 0.5 - 0.5 * (TAU * p).cos();
                m.strength = k * k * (3.0 - 2.0 * k);
            }
        }
        m
    }

    /// What of the pattern's cells shows over the track's picture from 0 to 1 when it
    /// rests: its top left and bottom right corners, in cells.
    fn window(&self, shape: &Shape) -> ([f32; 2], [f32; 2]) {
        let (w, h) = self.frames.size();
        let at = |v: f32, o: f32, n: usize| ((v - o) / shape.size + o) * n as f32;
        let [ox, oy] = shape.origin;
        ([at(0.0, ox, w), at(0.0, oy, h)], [at(1.0, ox, w), at(1.0, oy, h)])
    }

    /// A point of the track's picture (0 to 1 each way) in the pattern's cells, as it
    /// rests.
    pub fn cells_at(&self, shape: &Shape, x: f32, y: f32) -> [f32; 2] {
        let (w, h) = self.frames.size();
        let [ox, oy] = shape.origin;
        [((x - ox) / shape.size + ox) * w as f32, ((y - oy) / shape.size + oy) * h as f32]
    }

    /// The colour, times its cover, and the cover at a place of the picture given in
    /// the pattern's cells as it rests, at `m`.
    pub fn at_cells(&self, m: &Moment, colors: &Colors, shape: &Shape, q: f32, r: f32) -> ([f32; 3], f32) {
        if !self.frames.drawable() || m.strength <= 0.0 || m.scale < 1e-3 {
            return ([0.0; 3], 0.0);
        }
        let (w, h) = self.frames.size();
        let (cq, cr) = (shape.origin[0] * w as f32, shape.origin[1] * h as f32);
        let (mut q, mut r) = (q - m.shift[0], r - m.shift[1]);
        if let Some((sin, cos)) = m.turn {
            let (dq, dr) = (q - cq, r - cr);
            (q, r) = (cq + dq * cos + dr * sin, cr - dq * sin + dr * cos);
        }
        if m.scale != 1.0 {
            (q, r) = (cq + (q - cq) / m.scale, cr + (r - cr) / m.scale);
        }
        let (mut color, mut cover) = self.sample(m.a, colors, shape.softness, q, r);
        if m.k > 0.0 {
            let (c2, a2) = self.sample(m.b, colors, shape.softness, q, r);
            for (c, c2) in color.iter_mut().zip(c2) {
                *c = *c * (1.0 - m.k) + c2 * m.k;
            }
            cover = cover * (1.0 - m.k) + a2 * m.k;
        }
        (color.map(|c| c * m.strength), cover * m.strength)
    }

    /// The colour and cover at a point of the track's picture (0 to 1 each way) at `m`.
    pub fn at(&self, m: &Moment, colors: &Colors, shape: &Shape, x: f32, y: f32) -> (Rgb, f32) {
        let [q, r] = self.cells_at(shape, x, y);
        let (color, cover) = self.at_cells(m, colors, shape, q, r);
        unmix(color, cover)
    }

    /// What a light standing for several points of the picture shows: their lit cells
    /// mixed, with the cover of the fullest.
    pub fn over(&self, m: &Moment, colors: &Colors, shape: &Shape, points: &[[f32; 2]]) -> (Rgb, f32) {
        let (mut sum, mut weight, mut most) = ([0.0f32; 3], 0.0f32, 0.0f32);
        for &[x, y] in points {
            let [q, r] = self.cells_at(shape, x, y);
            let (c, a) = self.at_cells(m, colors, shape, q, r);
            for (s, c) in sum.iter_mut().zip(c) {
                *s += c;
            }
            weight += a;
            most = most.max(a);
        }
        if weight <= 0.0 {
            return (Rgb::BLACK, 0.0);
        }
        (unmix(sum.map(|s| s / weight), 1.0).0, most.min(1.0))
    }

    /// Frame `f` at `q`, `r` (in cells): hard cells, or mixed with the neighbours toward
    /// their middles as `softness` says. The colour comes times its cover.
    fn sample(&self, f: usize, colors: &Colors, softness: f32, q: f32, r: f32) -> ([f32; 3], f32) {
        let (c0, r0) = (q.floor(), r.floor());
        let one = |c: f32, r: f32| -> ([f32; 3], f32) {
            let Some((c, r)) = self.inside(c, r) else { return ([0.0; 3], 0.0) };
            match self.frames.cell(f, c, r) {
                0 => ([0.0; 3], 0.0),
                v => {
                    let rgb = colors.get(usize::from(v) - 1);
                    ([f32::from(rgb.r), f32::from(rgb.g), f32::from(rgb.b)], 1.0)
                }
            }
        };
        if softness <= 0.0 {
            return one(c0, r0);
        }
        // How much of the neighbour on the near side: nothing in the hard middle, half of
        // it on the border between the two.
        let near = |v: f32, at: f32| {
            let off = v - at - 0.5;
            let w = ((off.abs() - 0.5 + softness / 2.0) / softness).clamp(0.0, 0.5);
            (if off < 0.0 { at - 1.0 } else { at + 1.0 }, w)
        };
        let ((c1, wc), (r1, wr)) = (near(q, c0), near(r, r0));
        let mut color = [0.0f32; 3];
        let mut cover = 0.0f32;
        for (c, r, k) in [(c0, r0, (1.0 - wc) * (1.0 - wr)), (c1, r0, wc * (1.0 - wr)), (c0, r1, (1.0 - wc) * wr), (c1, r1, wc * wr)] {
            if k <= 0.0 {
                continue;
            }
            let (v, a) = one(c, r);
            for (s, v) in color.iter_mut().zip(v) {
                *s += v * k;
            }
            cover += a * k;
        }
        (color, cover)
    }

    /// The cell at column `c`, row `r` (whole numbers), going round with `repeat`;
    /// `None` outside the picture.
    fn inside(&self, c: f32, r: f32) -> Option<(usize, usize)> {
        let (w, h) = self.frames.size();
        let (wf, hf) = (w as f32, h as f32);
        let (c, r) = if self.repeat { (c.rem_euclid(wf), r.rem_euclid(hf)) } else { (c, r) };
        ((0.0..wf).contains(&c) && (0.0..hf).contains(&r)).then(|| ((c as usize).min(w - 1), (r as usize).min(h - 1)))
    }

    /// How often at least a quarter of the pattern's cells go from dark to bright (a
    /// tenth of full luminance or more) in one run, whatever frames, movement and
    /// colours do: each such time the run must last another 334 ms. Sampled over a run,
    /// once for a track.
    pub fn flashes(&self, colors: &Colors, shape: &Shape) -> u32 {
        if !self.frames.drawable() || self.still() {
            return 0;
        }
        let (w, h) = self.frames.size();
        let n = self.frames.len();
        // Enough steps to see every frame come and go, and a moving cell pass each place.
        let (wf, hf) = (w as f32, h as f32);
        let travel = match self.moves {
            Move::Slide => 2.0 * (wf + hf),
            Move::Turn => TAU * (wf * wf + hf * hf).sqrt() / 2.0,
            Move::Sway => (wf + hf) / 4.0,
            _ => 0.0,
        };
        let steps = ((4 * n) as f32).max(2.0 * travel).clamp(32.0, 256.0) as usize;
        let cells = w * h;
        let lum: Vec<Vec<bool>> = (0..steps)
            .map(|j| {
                let m = self.moment(j as f32 / steps as f32, shape);
                (0..cells)
                    .map(|i| {
                        let (q, r) = ((i % w) as f32 + 0.5, (i / w) as f32 + 0.5);
                        let (c, a) = self.at_cells(&m, colors, shape, q, r);
                        let (rgb, cover) = unmix(c, a);
                        luminance(rgb) * cover.min(1.0) >= 0.1
                    })
                    .collect()
            })
            .collect();
        // A change that fades over several steps counts once.
        let fade = if self.fade.is_finite() { self.fade.clamp(0.0, 1.0) } else { 0.0 };
        let window = 1 + (fade * steps as f32 / n as f32).ceil() as usize;
        let rose: Vec<Vec<bool>> =
            (0..steps).map(|j| (0..cells).map(|i| lum[j][i] && !lum[(j + steps - 1) % steps][i]).collect()).collect();
        let flash: Vec<bool> = (0..steps)
            .map(|j| {
                let up = (0..cells).filter(|&i| (0..window.min(steps)).any(|b| rose[(j + steps - b) % steps][i])).count();
                up * 4 >= cells
            })
            .collect();
        let begins = (0..steps).filter(|&j| flash[j] && !flash[(j + steps - 1) % steps]).count();
        if begins == 0 && flash[0] { (steps / window) as u32 } else { begins as u32 }
    }

    /// The shortest a run may last for its flashes, in ms.
    pub fn shortest_run_ms(&self, colors: &Colors, shape: &Shape) -> f64 {
        f64::from(self.flashes(colors, shape)) * FLASH_MS
    }
}

/// A colour times its cover back to the colour, as the lights take it.
fn unmix(color: [f32; 3], cover: f32) -> (Rgb, f32) {
    if cover <= 0.0 {
        return (Rgb::BLACK, 0.0);
    }
    let c = color.map(|v| (v / cover).clamp(0.0, 255.0).round() as u8);
    (Rgb::new(c[0], c[1], c[2]), cover.min(1.0))
}

/// Light as the eye takes it, 0 to 1.
fn luminance(c: Rgb) -> f32 {
    let lin = |v: u8| {
        let v = f32::from(v) / 255.0;
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * lin(c.r) + 0.7152 * lin(c.g) + 0.0722 * lin(c.b)
}

/// What a light of a device without keys stands for in a pattern: the points of the
/// track's picture it shows mixed, worked out once for the lights a track takes. A
/// device whose lights lie in a line shows along it what each column of the picture
/// has; one with four lights or fewer each light's share of the picture; the others
/// (a fan's ring) the picture where their lights are.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shares {
    /// For each light of the track, in order, where its points are in `points`; an
    /// empty range for a light that shows its own place.
    of: Vec<(u32, u32)>,
    points: Vec<[f32; 2]>,
}

/// Lights of a device at most this many, in no line, each stand for a share.
const FEW: usize = 4;

impl Shares {
    /// For a pattern track's lights, given as their device (by number) and their place
    /// in the track's picture, with whether they belong to a device without keys.
    pub fn new(pattern: &Pattern, shape: &Shape, lights: &[(usize, [f32; 2], bool)]) -> Option<Self> {
        if !lights.iter().any(|l| l.2) {
            return None;
        }
        let (w, h) = pattern.frames.size();
        // Points as dense as the pattern's cells where it shows over the picture.
        let grid = |n: usize, most: usize| ((n.max(1) as f32 / shape.size).ceil() as usize).clamp(1, most);
        let (gw, gh) = (grid(w, 2 * MAX_COLUMNS), grid(h, 2 * MAX_ROWS));
        let at = |i: usize, n: usize| (i as f32 + 0.5) / n as f32;
        let mut of = vec![(0u32, 0u32); lights.len()];
        let mut points = Vec::new();
        let mut devices: Vec<usize> = lights.iter().filter(|l| l.2).map(|l| l.0).collect();
        devices.sort_unstable();
        devices.dedup();
        for d in devices {
            let members: Vec<usize> = (0..lights.len()).filter(|&i| lights[i].0 == d && lights[i].2).collect();
            let line = members.iter().all(|&i| lights[i].1[0] == lights[i].1[1]);
            if !line && members.len() > FEW {
                continue;
            }
            for (k, &i) in members.iter().enumerate() {
                let start = points.len() as u32;
                if line {
                    // Between the middles to its neighbours along the line, all rows;
                    // at least the column it lies in.
                    let x = lights[i].1[0];
                    let mut lo = 0.0f32;
                    let mut hi = 1.0f32;
                    for &j in &members {
                        let o = lights[j].1[0];
                        if o < x || (o == x && j < i) {
                            lo = lo.max((o + x) / 2.0);
                        } else if o > x || (o == x && j > i) {
                            hi = hi.min((o + x) / 2.0);
                        }
                    }
                    let mut columns: Vec<usize> = (0..gw).filter(|&c| (lo..hi).contains(&at(c, gw))).collect();
                    if columns.is_empty() {
                        columns.push(((x * gw as f32) as usize).min(gw - 1));
                    }
                    for c in columns {
                        points.extend((0..gh).map(|r| [at(c, gw), at(r, gh)]));
                    }
                } else {
                    // The points nearer to it than to the device's other lights.
                    let [x, y] = lights[i].1;
                    for r in 0..gh {
                        for c in 0..gw {
                            let p = [at(c, gw), at(r, gh)];
                            let away = |l: [f32; 2]| (l[0] - p[0]).powi(2) + (l[1] - p[1]).powi(2);
                            let mine = away([x, y]);
                            let nearest = members.iter().enumerate().all(|(kk, &j)| {
                                let o = away(lights[j].1);
                                mine < o || (mine == o && k <= kk)
                            });
                            if nearest {
                                points.push(p);
                            }
                        }
                    }
                    if points.len() as u32 == start {
                        points.push([x, y]);
                    }
                }
                of[i] = (start, points.len() as u32);
            }
        }
        Some(Shares { of, points })
    }

    /// How many points all its lights stand for.
    pub fn points(&self) -> usize {
        self.points.len()
    }

    /// The points light `i` of the track stands for; `None` for one that shows its place.
    pub fn of(&self, i: usize) -> Option<&[[f32; 2]]> {
        let (a, b) = *self.of.get(i)?;
        (b > a).then(|| &self.points[a as usize..b as usize])
    }
}

#[cfg(test)]
mod tests;
