//! The forms a shape can take, each as its distance to the edge: negative inside, in
//! keys. Any form turns into any other by mixing the two distances, so a circle becomes
//! a heart without a jump. Every form fills the box it is given exactly: a circle of
//! 3 × 3 keys is three keys wide and high.
//!
//! The drawn forms (`keys` and `drawing`) are read once into a grid of distances whose
//! lines lie on their cells' edges, so that their edge is exactly where the cells end.
//! All of it is worked out in 64 bits, the same way in `web/js/lib/shape-draw.js`, so
//! that both decide the same key on or off.

use super::board;
use serde::{Deserialize, Serialize};

/// Which form a keyframe has.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Form {
    Circle,
    Square,
    /// Pointing up, as a warning sign.
    Triangle,
    Diamond,
    /// Five points.
    Star,
    Heart,
    /// A plus, its arms a third of its size thick.
    Cross,
    /// Pointing right.
    Arrow,
    /// Keys of a keyboard by their names, as they sit on a full-size one.
    Keys,
    /// Cells the user drew.
    Drawing,
}

impl Form {
    pub const ALL: [Form; 10] =
        [Form::Circle, Form::Square, Form::Triangle, Form::Diamond, Form::Star, Form::Heart, Form::Cross, Form::Arrow, Form::Keys, Form::Drawing];

    pub fn id(self) -> &'static str {
        ["circle", "square", "triangle", "diamond", "star", "heart", "cross", "arrow", "keys", "drawing"][self as usize]
    }
}

/// How much faster than one key per key a distance read from a grid may change: its
/// mixed corners lean a little, and outside the grid the distance to it is added.
pub const GRID_STEEP: f64 = 2.5;

const TRIANGLE: &[[f64; 2]] = &[[0.0, -1.0], [1.0, 1.0], [-1.0, 1.0]];
const DIAMOND: &[[f64; 2]] = &[[0.0, -1.0], [1.0, 0.0], [0.0, 1.0], [-1.0, 0.0]];
const ARROW: &[[f64; 2]] = &[[-1.0, -0.36], [0.1, -0.36], [0.1, -1.0], [1.0, 0.0], [0.1, 1.0], [0.1, 0.36], [-1.0, 0.36]];
/// A star whose inner points lie halfway in, stretched to fill its box.
const STAR: &[[f64; 2]] = &[
    [0.0, -1.0],
    [0.309017, -0.341641],
    [1.0, -0.236068],
    [0.5, 0.276393],
    [0.618034, 1.0],
    [0.0, 0.658359],
    [-0.618034, 1.0],
    [-0.5, 0.276393],
    [-1.0, -0.236068],
    [-0.309017, -0.341641],
];
/// Half the width and height of the heart in its own measure: two round lobes of
/// 0.354 on a point.
const HEART_HALF: [f64; 2] = [0.6035533905932737, 0.5517766952966369];
const HEART_LOBE: f64 = 0.3535533905932738;
/// How much of its box the heart fills: (1/2 + π/8) / (4 × 0.604 × 0.552).
pub const HEART_AREA: f64 = 0.6701407832362886;
/// How thick a cross's arms are, of its size.
const CROSS_ARM: f64 = 1.0 / 3.0;

/// A form ready to be measured: its distance anywhere, worked out once where it can be.
#[derive(Clone, Debug, PartialEq)]
pub enum Distance {
    Circle,
    Square,
    Triangle,
    Diamond,
    Star,
    Heart,
    Cross,
    Arrow,
    Grid(Grid),
    /// Keys none of which has a place, or a drawing without a cell: a point that is
    /// never there.
    Nothing,
}

impl Distance {
    /// The form of a keyframe, with its keys or cells.
    pub fn of(form: Form, keys: Option<&[String]>, cells: Option<&[String]>) -> Self {
        match form {
            Form::Circle => Distance::Circle,
            Form::Square => Distance::Square,
            Form::Triangle => Distance::Triangle,
            Form::Diamond => Distance::Diamond,
            Form::Star => Distance::Star,
            Form::Heart => Distance::Heart,
            Form::Cross => Distance::Cross,
            Form::Arrow => Distance::Arrow,
            Form::Keys => Grid::of_keys(keys.unwrap_or_default()).map_or(Distance::Nothing, Distance::Grid),
            Form::Drawing => Grid::of_cells(cells.unwrap_or_default()).map_or(Distance::Nothing, Distance::Grid),
        }
    }

    /// How much faster than one key per key its distance may change: 1 for the forms
    /// worked out exactly.
    pub fn steep(&self) -> f64 {
        if matches!(self, Distance::Grid(_)) { GRID_STEEP } else { 1.0 }
    }

    /// What looking up its distance once takes, in lights a plain motion draws (see
    /// [`crate::animation::Room`]), as measured: a polygon looks at each of its sides.
    pub fn cost(&self) -> f64 {
        match self {
            Distance::Circle | Distance::Square | Distance::Nothing => 0.25,
            Distance::Heart | Distance::Cross => 0.4,
            Distance::Triangle | Distance::Diamond => 0.55,
            Distance::Arrow => 0.95,
            Distance::Star => 1.1,
            Distance::Grid(_) => 0.5,
        }
    }

    /// How often it is looked up to measure one light, stretched over a box of `a` × `b`
    /// keys on either side of its middle: the nearer the form's edges are to the light,
    /// the more of its points are counted one by one. Few for the forms known exactly,
    /// whose edges most lights are far from; a drawing's edges may be everywhere.
    pub fn looks(&self, a: f64, b: f64) -> f64 {
        /// Every point of a key, and the blocks they are first looked at in.
        const ALL: f64 = 242.0;
        let Distance::Grid(g) = self else { return 16.0 };
        let keys = 1.0 / (g.half[0] / a).max(g.half[1] / b);
        // A block is counted whole once its edge is nearer to its middle than the form's.
        let at = |near: &f64| (1.0 + (GRID_STEEP / (near * keys).max(1e-6)).powi(2)).min(ALL);
        (30.0 + g.near.iter().map(at).sum::<f64>() / g.near.len() as f64).min(ALL)
    }

    /// Whether it is read from a grid, where a shape's area can't be told from its box.
    pub fn is_drawn(&self) -> bool {
        matches!(self, Distance::Grid(_) | Distance::Nothing)
    }

    /// The distance in keys from `(u, v)` (keys from the middle, not turned) to the edge
    /// of the form stretched over a box of `a` × `b` keys on either side of its middle.
    pub fn at(&self, u: f64, v: f64, a: f64, b: f64) -> f64 {
        match self {
            Distance::Square => rect(u, v, a, b),
            Distance::Cross => rect(u, v, a, b * CROSS_ARM).min(rect(u, v, a * CROSS_ARM, b)),
            Distance::Circle => natural(u, v, a, b, [1.0, 1.0], |p, q| (p * p + q * q).sqrt() - 1.0),
            Distance::Triangle => natural(u, v, a, b, [1.0, 1.0], |p, q| polygon(TRIANGLE, p, q)),
            Distance::Diamond => natural(u, v, a, b, [1.0, 1.0], |p, q| polygon(DIAMOND, p, q)),
            Distance::Star => natural(u, v, a, b, [1.0, 1.0], |p, q| polygon(STAR, p, q)),
            Distance::Arrow => natural(u, v, a, b, [1.0, 1.0], |p, q| polygon(ARROW, p, q)),
            Distance::Heart => natural(u, v, a, b, HEART_HALF, heart),
            Distance::Grid(g) => natural(u, v, a, b, g.half, |p, q| g.at(p, q)),
            Distance::Nothing => natural(u, v, a, b, [1.0, 1.0], |p, q| (p * p + q * q).sqrt() + 1.0),
        }
    }
}

/// A form given in its own measure, `half` wide and high on either side of its middle,
/// stretched over `a` × `b` keys: measured in its own measure there, and brought back to
/// keys by the stronger of the two stretches, so that it never says more than is true.
fn natural(u: f64, v: f64, a: f64, b: f64, half: [f64; 2], d: impl Fn(f64, f64) -> f64) -> f64 {
    let sx = half[0] / a;
    let sy = half[1] / b;
    d(u * sx, v * sy) / sx.max(sy)
}

/// The distance to the edge of a box `a` × `b` on either side of its middle.
pub fn rect(x: f64, y: f64, a: f64, b: f64) -> f64 {
    let dx = x.abs() - a;
    let dy = y.abs() - b;
    let ox = dx.max(0.0);
    let oy = dy.max(0.0);
    (ox * ox + oy * oy).sqrt() + dx.max(dy).min(0.0)
}

/// The distance to the edge of a polygon, negative inside.
fn polygon(points: &[[f64; 2]], x: f64, y: f64) -> f64 {
    let mut d = f64::INFINITY;
    let mut inside = false;
    let mut j = points.len() - 1;
    for i in 0..points.len() {
        let [ax, ay] = points[i];
        let [bx, by] = points[j];
        let (ex, ey) = (bx - ax, by - ay);
        let (wx, wy) = (x - ax, y - ay);
        let h = ((wx * ex + wy * ey) / (ex * ex + ey * ey)).clamp(0.0, 1.0);
        let (dx, dy) = (wx - ex * h, wy - ey * h);
        d = d.min(dx * dx + dy * dy);
        if (ay > y) != (by > y) && x < ex * (y - ay) / ey + ax {
            inside = !inside;
        }
        j = i;
    }
    if inside { -d.sqrt() } else { d.sqrt() }
}

/// A heart: two round lobes above a point, its middle at 0 and y going down.
fn heart(p: f64, q: f64) -> f64 {
    let x = p.abs();
    let y = HEART_HALF[1] - q;
    if x + y > 1.0 {
        let (dx, dy) = (x - 0.25, y - 0.75);
        return (dx * dx + dy * dy).sqrt() - HEART_LOBE;
    }
    let a = x * x + (y - 1.0) * (y - 1.0);
    let m = 0.5 * (x + y).max(0.0);
    let b = (x - m) * (x - m) + (y - m) * (y - m);
    let d = a.min(b).sqrt();
    if x - y > 0.0 { d } else { -d }
}

/// A form drawn in cells, read into distances at points on a grid whose lines include
/// every edge of the cells.
#[derive(Clone, Debug, PartialEq)]
pub struct Grid {
    /// Half its width and height in its own measure.
    pub half: [f64; 2],
    /// How far two points of the grid are apart, in its own measure.
    step: f64,
    /// Points across and down.
    nx: usize,
    ny: usize,
    d: Vec<f64>,
    /// How much of its box it fills.
    fill: f64,
    /// How far places in it are from its edges, in or out, in its own measure: sixteen of
    /// them, evenly from the nearest to the furthest.
    near: [f64; 16],
}

/// A key's quarter: every standard key's edge lies on one.
const QUARTER: f64 = 0.25;

impl Grid {
    /// The keys `names` as they sit on a full-size keyboard (the European one when one
    /// of them is the key left of Z), in quarters of a key; `None` when none has a place.
    pub fn of_keys(names: &[String]) -> Option<Grid> {
        let iso = names.iter().any(|n| n == "IntlBackslash");
        let rects: Vec<board::Rect> = names.iter().filter_map(|n| board::place(n, iso)).flatten().collect();
        let first = rects.first()?;
        let mut b = *first;
        for r in &rects {
            b = [b[0].min(r[0]), b[1].min(r[1]), b[2].max(r[2]), b[3].max(r[3])];
        }
        let cw = ((b[2] - b[0]) / QUARTER).round() as usize;
        let ch = ((b[3] - b[1]) / QUARTER).round() as usize;
        let filled: Vec<bool> = (0..cw * ch)
            .map(|i| {
                let x = b[0] + ((i % cw) as f64 + 0.5) * QUARTER;
                let y = b[1] + ((i / cw) as f64 + 0.5) * QUARTER;
                rects.iter().any(|r| r[0] < x && x < r[2] && r[1] < y && y < r[3])
            })
            .collect();
        Some(Grid::new(cw, ch, &filled, QUARTER, 1))
    }

    /// Cells drawn as rows of `.` and `1`; `None` without a `1`.
    pub fn of_cells(rows: &[String]) -> Option<Grid> {
        let ch = rows.len();
        let cw = rows.iter().map(|r| r.chars().count()).max().unwrap_or(0);
        let mut filled = vec![false; cw * ch];
        for (r, row) in rows.iter().enumerate() {
            for (c, ch) in row.chars().enumerate() {
                filled[r * cw + c] = ch == '1';
            }
        }
        filled.iter().any(|f| *f).then(|| Grid::new(cw, ch, &filled, 1.0, 2))
    }

    /// The distances of `cw` × `ch` cells of `cell` each, of which `filled` are the
    /// form, at `split` points along each cell's edge.
    fn new(cw: usize, ch: usize, filled: &[bool], cell: f64, split: usize) -> Grid {
        let on = |c: isize, r: isize| c >= 0 && r >= 0 && (c as usize) < cw && (r as usize) < ch && filled[r as usize * cw + c as usize];
        // The form's edges, in cells: where a cell of it meets one that isn't. By the row
        // of their cell, so that a point looks at the rows near it first.
        let mut rows: Vec<Vec<[f64; 4]>> = vec![Vec::new(); ch];
        for r in 0..ch as isize {
            let edges = &mut rows[r as usize];
            for c in 0..cw as isize {
                if !on(c, r) {
                    continue;
                }
                let (x, y) = (c as f64, r as f64);
                if !on(c - 1, r) {
                    edges.push([x, y, x, y + 1.0]);
                }
                if !on(c + 1, r) {
                    edges.push([x + 1.0, y, x + 1.0, y + 1.0]);
                }
                if !on(c, r - 1) {
                    edges.push([x, y, x + 1.0, y]);
                }
                if !on(c, r + 1) {
                    edges.push([x, y + 1.0, x + 1.0, y + 1.0]);
                }
            }
        }
        let (nx, ny) = (cw * split + 1, ch * split + 1);
        let s = split as isize;
        let mut d = vec![0.0; nx * ny];
        for gy in 0..ny as isize {
            for gx in 0..nx as isize {
                let (px, py) = (gx as f64 / split as f64, gy as f64 / split as f64);
                let mut near = f64::INFINITY;
                let mut look = |r: usize| {
                    // No edge of this row is nearer than the row itself.
                    let away = py - py.clamp(r as f64, r as f64 + 1.0);
                    if away * away >= near {
                        return false;
                    }
                    for &[x0, y0, x1, y1] in &rows[r] {
                        let dx = px - px.clamp(x0, x1);
                        let dy = py - py.clamp(y0, y1);
                        near = near.min(dx * dx + dy * dy);
                    }
                    true
                };
                let own = (py as usize).min(ch - 1);
                let _ = (0..=own).rev().all(&mut look);
                let _ = (own + 1..ch).all(&mut look);
                // Inside when every cell the point touches is part of the form.
                let around = |g: isize| if g % s == 0 { (g / s - 1, g / s) } else { (g / s, g / s) };
                let ((c0, c1), (r0, r1)) = (around(gx), around(gy));
                let inside = on(c0, r0) && on(c1, r0) && on(c0, r1) && on(c1, r1);
                let away = near.sqrt() * cell;
                d[gy as usize * nx + gx as usize] = if inside { -away } else { away };
            }
        }
        let fill = filled.iter().filter(|f| **f).count() as f64 / (cw * ch).max(1) as f64;
        // In the middle between its points, as on an edge itself hardly any light is.
        let between = |i: usize, j: usize| (d[j * nx + i] + d[j * nx + i + 1] + d[(j + 1) * nx + i] + d[(j + 1) * nx + i + 1]) / 4.0;
        let mut away: Vec<f64> = (0..ny - 1).flat_map(|j| (0..nx - 1).map(move |i| (i, j))).map(|(i, j)| between(i, j).abs()).collect();
        away.sort_unstable_by(f64::total_cmp);
        let near = std::array::from_fn(|i| away[(2 * i + 1) * away.len() / 32]);
        Grid { half: [cw as f64 * cell / 2.0, ch as f64 * cell / 2.0], step: cell / split as f64, nx, ny, d, fill, near }
    }

    /// How much of its box it fills.
    pub fn fill(&self) -> f64 {
        self.fill
    }

    /// The distance at `(p, q)` from its middle, in its own measure: mixed from the four
    /// points around it, and from outside its box the distance to the box added.
    pub fn at(&self, p: f64, q: f64) -> f64 {
        let gx = (p + self.half[0]) / self.step;
        let gy = (q + self.half[1]) / self.step;
        let (mx, my) = ((self.nx - 1) as f64, (self.ny - 1) as f64);
        let (cx, cy) = (gx.clamp(0.0, mx), gy.clamp(0.0, my));
        let (ox, oy) = ((gx - cx) * self.step, (gy - cy) * self.step);
        let i = (cx.floor() as usize).min(self.nx - 2);
        let j = (cy.floor() as usize).min(self.ny - 2);
        let (fx, fy) = (cx - i as f64, cy - j as f64);
        let at = |i: usize, j: usize| self.d[j * self.nx + i];
        let top = at(i, j) + (at(i + 1, j) - at(i, j)) * fx;
        let bottom = at(i, j + 1) + (at(i + 1, j + 1) - at(i, j + 1)) * fx;
        top + (bottom - top) * fy + (ox * ox + oy * oy).sqrt()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The distance to the nearest edge of `rows`, looking at every edge.
    fn to_edge(rows: &[&str], x: f64, y: f64) -> f64 {
        let on = |c: isize, r: isize| r >= 0 && c >= 0 && rows.get(r as usize).and_then(|l| l.as_bytes().get(c as usize)) == Some(&b'1');
        let mut near = f64::INFINITY;
        for r in 0..rows.len() as isize {
            for c in 0..rows[0].len() as isize {
                let (l, t) = (c as f64, r as f64);
                let sides = [(-1, 0, [l, t, l, t + 1.0]), (1, 0, [l + 1.0, t, l + 1.0, t + 1.0]), (0, -1, [l, t, l + 1.0, t]), (0, 1, [l, t + 1.0, l + 1.0, t + 1.0])];
                for (dc, dr, [x0, y0, x1, y1]) in sides {
                    if on(c, r) && !on(c + dc, r + dr) {
                        let (dx, dy) = (x - x.clamp(x0, x1), y - y.clamp(y0, y1));
                        near = near.min(dx * dx + dy * dy);
                    }
                }
            }
        }
        near.sqrt()
    }

    #[test]
    fn a_drawings_distances_are_those_to_its_nearest_edge() {
        let drawings: [&[&str]; 4] = [
            &["1"],
            &["1......", ".......", ".......", "......1", "......."],
            &["1.1.1", ".1.1.", "1.1.1"],
            &[".......", ".11111.", ".1...1.", ".1...1.", ".11111.", "......."],
        ];
        for rows in drawings {
            let given: Vec<String> = rows.iter().map(|r| r.to_string()).collect();
            let g = Grid::of_cells(&given).unwrap();
            assert_eq!((g.nx, g.ny), (rows[0].len() * 2 + 1, rows.len() * 2 + 1));
            for (i, d) in g.d.iter().enumerate() {
                let (x, y) = ((i % g.nx) as f64 / 2.0, (i / g.nx) as f64 / 2.0);
                assert_eq!(d.abs(), to_edge(rows, x, y), "{rows:?} at {x}, {y}");
            }
        }
    }
}
