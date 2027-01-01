//! Which lights a shape lights, and how much: worked out once for a track's lights
//! (each light's rectangle in keys, how long a key is in the picture), then for every
//! picture only for the lights near the shape.
//!
//! With `edge: whole` a light is on in full or off. A key counts as its real rectangle
//! ([`board`]), a light of a device without keys as one key's square or as its share of
//! the device, and it is on when the shape covers at least `cover` of it, counted on
//! eleven points along each key each way. A shape of about one key or less, and one that
//! covers no light enough, lights exactly one: the one it lies on most, in a gap the
//! nearest; further than a key from every light, none. Most lights are clearly inside
//! or outside by their distance to the shape's edge and need no points counted.

use super::board::{self, Rect};
use super::{Edge, Figure, KEYS_HIGH, Laid, Pose, count_inside};
use crate::Rgb;
use crate::animation::paint::Colors;
use crate::animation::{Cell, Fit, Lights, Load, Place};

/// Points along one key, each way, to tell how much of it a shape covers. An odd number:
/// where a shape's edge cuts two keys of a row, its other edge a whole number of keys on
/// cuts the last one at the same place, and the points of the two add up to eleven, so
/// exactly one of them has more than half. A square of three keys is so three keys
/// wide wherever it stands, not only where it is snapped.
const SAMPLES: f64 = 11.0;
/// The points lie this much up and to the left of where they would be, so that none
/// lies on the edge of a shape snapped to quarter keys, where it would be neither in nor
/// out. Less than half the room between two points: a key covered to its borders keeps
/// all of them.
const SHIFT: f64 = 0.02;
/// A shape further than this from every light (beyond its own half size) lights none.
const NEAR: f64 = 1.0;
/// Points along one key for the soft edge, and down a strip's share of the picture.
const SOFT_SAMPLES: f64 = 2.0;
const DOWN_SAMPLES: f64 = 4.0;
/// Keys on each side of a square the lights are sorted into, to find those near a shape.
const BUCKET: f64 = 2.0;
/// Points across and down a small device's picture, shared out among its lights.
const SHARE_GRID: usize = 12;
/// So many points of a share take as long to look at as one key, most of whose points
/// need no look of their own.
const SHARE_POINTS: f64 = 32.0;
/// A strip's light takes at most as long as this many keys: in a large shape most of its
/// height is far from an edge, and looked at once.
const MOST_KEYS: f64 = 5.0;
/// A device of at most this many lights, not in a line, shows the shape by shares.
const FEW: usize = 4;

/// A shape track laid over its lights, once.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stage {
    groups: Vec<Group>,
    /// How many lights the track has.
    lights: usize,
}

/// The lights of one picture: of one device, or of the whole desk.
#[derive(Clone, Debug, PartialEq)]
struct Group {
    /// One key, as a part of the picture each way.
    k: [f64; 2],
    feet: Vec<Foot>,
    origin: [f64; 2],
    across: usize,
    down: usize,
    /// The feet (by their number) whose bounds reach into each square.
    buckets: Vec<Vec<u32>>,
}

/// What a light stands for, in keys.
#[derive(Clone, Debug, PartialEq)]
struct Foot {
    /// The light's place among the track's lights.
    j: u32,
    kind: Kind,
    bounds: Rect,
    /// Its area in keys, to tell which light a shape lies on most.
    area: f64,
}

#[derive(Clone, Debug, PartialEq)]
enum Kind {
    /// A key: one rectangle, or two for a high Enter; a light's square.
    Rects(Vec<Rect>),
    /// A light of a strip: everything above and below it, between its neighbours.
    Column(f64, f64),
    /// A light of a small device: the points of the picture nearer to it than to the
    /// others, each standing for this many square keys.
    Points(Vec<[f64; 2]>, f64),
}

/// A light of the track, as the stage takes it: its place among the track's lights,
/// its number among all lights, where it is in the track's picture.
type Member = (u32, u32, Cell);

impl Stage {
    /// For a track whose lights are `cells` (as [`Lights::place`] gives them, by their
    /// number in `lights`), in a picture stretched as `fit` says.
    pub fn new(lights: &Lights, cells: &[(u32, Cell)], fit: Fit) -> Stage {
        let members: Vec<Member> = cells.iter().enumerate().map(|(j, (i, c))| (j as u32, *i, *c)).collect();
        let mut groups: Vec<Vec<Member>> = Vec::new();
        if fit == Fit::Canvas {
            groups.push(members);
        } else {
            let mut devices: Vec<&str> = Vec::new();
            for m in members {
                let device = lights.light(m.1).device;
                match devices.iter().position(|d| *d == device) {
                    Some(g) => groups[g].push(m),
                    None => {
                        devices.push(device);
                        groups.push(vec![m]);
                    }
                }
            }
        }
        Stage { groups: groups.iter().filter(|g| !g.is_empty()).map(|g| Group::new(lights, g, fit)).collect(), lights: cells.len() }
    }

    /// Draws `figure` `runs` runs after it began, giving `out` each light that shows
    /// something (by its place among the track's lights) with its colour and how much.
    /// `past(ms)` says how many runs it had been going `ms` before, for its trail, drawn
    /// from at most `most` earlier moments.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &self,
        figure: &Figure,
        colors: &Colors,
        softness: f64,
        runs: f64,
        past: &dyn Fn(f64) -> Option<f64>,
        most: usize,
        mut out: impl FnMut(u32, Rgb, f32),
    ) {
        let mut lit = vec![(0.0f64, Rgb::BLACK); self.lights];
        let now = figure.pose(runs, colors);
        self.moment(figure, &now, 1.0, softness, &mut lit);
        if figure.trail_ms > 0 {
            let trail = f64::from(figure.trail_ms);
            let samples = self.trail_samples(figure, &now, colors, past, trail).min(most);
            for n in 1..=samples {
                let age = trail * n as f64 / (samples + 1) as f64;
                let Some(then) = past(age) else { break };
                let pose = figure.pose(then, colors);
                let w = 1.0 - age / trail;
                self.moment(figure, &pose, w * w.sqrt(), softness, &mut lit);
            }
        }
        for (j, (cover, color)) in lit.into_iter().enumerate() {
            if cover > 0.0 {
                out(j as u32, color, cover as f32);
            }
        }
    }

    /// How many earlier moments the trail is drawn from: about one for each three
    /// quarters of a key the shape moved, grew or turned over the trail's time, at most 16.
    /// Moments further apart leave keys between them dark: a fast shape's trail with holes.
    fn trail_samples(&self, figure: &Figure, now: &Pose, colors: &Colors, past: &dyn Fn(f64) -> Option<f64>, trail: f64) -> usize {
        let k = self.groups.first().map_or([1.0 / KEYS_HIGH; 2], |g| g.k);
        let mut prev = *now;
        let mut change = 0.0;
        for i in 1..=16 {
            let Some(then) = past(trail * i as f64 / 16.0) else { break };
            let pose = figure.pose(then, colors);
            let (a, b) = (prev.middle(k), pose.middle(k));
            let (dx, dy) = (a[0] - b[0], a[1] - b[1]);
            let most = prev.half[0].max(prev.half[1]);
            change += (dx * dx + dy * dy).sqrt()
                + 2.0 * (prev.half[0] - pose.half[0]).abs()
                + 2.0 * (prev.half[1] - pose.half[1]).abs()
                + (prev.degrees - pose.degrees).abs() * (std::f64::consts::PI / 180.0) * most
                + 2.0 * (prev.opacity - pose.opacity).abs();
            prev = pose;
        }
        if change < 1e-9 { 0 } else { ((change / 0.75).ceil() as usize).clamp(1, 16) }
    }

    /// Lights what `pose` lights, `weight` as strong, where nothing brighter is.
    fn moment(&self, figure: &Figure, pose: &Pose, weight: f64, softness: f64, lit: &mut [(f64, Rgb)]) {
        let strength = pose.opacity * weight;
        if strength <= 0.0 {
            return;
        }
        // Whether it is about a key or less doesn't depend on the picture: once for all.
        let mut small = None;
        for g in &self.groups {
            let laid = figure.lay(pose, g.k);
            // A light as bright already gains nothing from this moment: in a trail most
            // of what an older moment lights a newer one lit more.
            let bright = |j: u32| lit[j as usize].0 >= strength;
            let shown: Vec<(u32, f64)> = match figure.edge {
                Edge::Whole => {
                    let small = *small.get_or_insert_with(|| laid.small());
                    g.whole(&laid, figure.cover, small, bright).into_iter().map(|j| (j, strength)).collect()
                }
                Edge::Soft => g.soft(&laid, softness.max(0.01), bright).into_iter().map(|(j, b)| (j, b * strength)).collect(),
            };
            for (j, v) in shown {
                let dst = &mut lit[j as usize];
                if v > dst.0 {
                    *dst = (v, pose.color);
                }
            }
        }
    }

    /// What drawing `figure` once takes at most (see [`crate::animation::Room`]): the
    /// lights near it at each of its keyframes, each as much as its form takes to measure
    /// at that size.
    pub fn load(&self, figure: &Figure) -> Load {
        let n = figure.keyframes.len();
        let mut most = 0u64;
        for a in 0..n {
            // The last one goes on into the first at the end of a round.
            for (reach, weight) in figure.sizes_between(a, (a + 1) % n) {
                let keys: f64 = self.groups.iter().map(|g| g.within(reach) as f64 * g.keys_each(reach)).sum();
                most = most.max((keys * weight).ceil() as u64);
            }
        }
        // Most of what an earlier moment lights is as bright already, and not measured.
        Load { plain: most, moment: if figure.trail_ms > 0 && n > 1 { most.div_ceil(3) } else { 0 } }
    }

    /// How long one key is in each group's picture, in the order of their first lights.
    pub fn measures(&self) -> Vec<[f64; 2]> {
        self.groups.iter().map(|g| g.k).collect()
    }
}

/// The slope of `(standard, seen)` pairs by least squares: how much of the picture one
/// key is. `None` with fewer than two different standard places.
fn slope(pairs: &[(f64, f64)]) -> Option<f64> {
    if pairs.len() < 2 {
        return None;
    }
    let n = pairs.len() as f64;
    let (mut ms, mut mp) = (0.0, 0.0);
    for (s, p) in pairs {
        ms += s;
        mp += p;
    }
    ms /= n;
    mp /= n;
    let (mut var, mut cov) = (0.0, 0.0);
    for (s, p) in pairs {
        var += (s - ms) * (s - ms);
        cov += (s - ms) * (p - mp);
    }
    if var < 1e-9 {
        return None;
    }
    let k = cov / var;
    (k > 1e-9).then_some(k)
}

fn distinct(v: impl Iterator<Item = f64>) -> usize {
    let mut v: Vec<f64> = v.collect();
    v.sort_by(f64::total_cmp);
    v.dedup();
    v.len()
}

/// The distance from `p` to the rectangle `r`, 0 inside.
fn to_rect(p: [f64; 2], r: &Rect) -> f64 {
    let dx = (r[0] - p[0]).max(0.0).max(p[0] - r[2]);
    let dy = (r[1] - p[1]).max(0.0).max(p[1] - r[3]);
    (dx * dx + dy * dy).sqrt()
}

fn overlaps(a: &Rect, b: &Rect) -> bool {
    a[0] <= b[2] && b[0] <= a[2] && a[1] <= b[3] && b[1] <= a[3]
}

impl Group {
    fn new(lights: &Lights, members: &[Member], fit: Fit) -> Group {
        let cell = |m: &Member| m.2;
        // A line: a strip, or a keyboard's single row in its area's picture.
        let line = members.len() > 1 && members.iter().all(|m| cell(m).x == cell(m).y);
        let keyed = |m: &&Member| lights.light(m.1).place == Place::Keys;
        let k = Self::measure(lights, members, fit, line);
        let iso = members.iter().any(|m| lights.light(m.1).key == Some("IntlBackslash"));
        let at = |m: &Member| {
            let c = cell(m);
            let y = if line && keyed(&m) { 0.5 } else { f64::from(c.y) };
            [f64::from(c.x) / k[0], y / k[1]]
        };
        let places: Vec<[f64; 2]> = members.iter().map(at).collect();
        let few = fit != Fit::Canvas && !members.iter().any(|m| keyed(&m));
        let mut feet = Vec::with_capacity(members.len());
        for (n, m) in members.iter().enumerate() {
            let light = lights.light(m.1);
            let [x, y] = places[n];
            let square = |w: f64| Kind::Rects(vec![[x - w / 2.0, y - 0.5, x + w / 2.0, y + 0.5]]);
            let kind = if light.place == Place::Keys {
                match light.key.and_then(|code| board::around_light(code, iso)) {
                    Some(rects) => Kind::Rects(rects.iter().map(|r| [x + r[0], y + r[1], x + r[2], y + r[3]]).collect()),
                    // A key with no standard place is as wide as the room beside it, up
                    // to one key; a light that is no key is one key's square.
                    None if light.key.is_some() => {
                        let room = (0..members.len())
                            .filter(|&o| o != n && (places[o][1] - y).abs() < 0.5)
                            .map(|o| (places[o][0] - x).abs())
                            .fold(f64::INFINITY, f64::min);
                        square(if room.is_finite() { room.clamp(0.5, 1.0) } else { 1.0 })
                    }
                    None => square(1.0),
                }
            } else if !few {
                square(1.0)
            } else if line {
                Self::column(members, n, k)
            } else if members.len() <= FEW {
                Self::share(&places, n, k)
            } else {
                square(1.0)
            };
            let (bounds, area) = match &kind {
                Kind::Rects(rects) => {
                    let mut b = rects[0];
                    let mut area = 0.0;
                    for r in rects {
                        b = [b[0].min(r[0]), b[1].min(r[1]), b[2].max(r[2]), b[3].max(r[3])];
                        area += (r[2] - r[0]) * (r[3] - r[1]);
                    }
                    (b, area)
                }
                Kind::Column(x0, x1) => ([*x0, f64::NEG_INFINITY, *x1, f64::INFINITY], x1 - x0),
                Kind::Points(points, each) => {
                    let mut b = [points[0][0], points[0][1], points[0][0], points[0][1]];
                    for p in points {
                        b = [b[0].min(p[0]), b[1].min(p[1]), b[2].max(p[0]), b[3].max(p[1])];
                    }
                    (b, points.len() as f64 * each)
                }
            };
            feet.push(Foot { j: m.0, kind, bounds, area });
        }
        let mut g = Group { k, feet, origin: [0.0, 0.0], across: 1, down: 1, buckets: Vec::new() };
        g.sort();
        g
    }

    /// How long one key is, as a part of the picture each way. On a keyboard the letters
    /// (else its keys with a standard place) say it; a strip's lights are one key apart;
    /// any other picture is 6.25 keys high.
    fn measure(lights: &Lights, members: &[Member], fit: Fit, line: bool) -> [f64; 2] {
        let by_keys = |members: &[&Member]| {
            let keyed: Vec<([f64; 2], Cell)> = members
                .iter()
                .filter(|m| lights.light(m.1).place == Place::Keys)
                .filter_map(|m| lights.light(m.1).key.and_then(|code| Some((board::middle(code)?, code, m.2))))
                .map(|(s, _, c)| (s, c))
                .collect();
            let letters: Vec<([f64; 2], Cell)> = members
                .iter()
                .filter(|m| lights.light(m.1).place == Place::Keys)
                .filter_map(|m| {
                    let code = lights.light(m.1).key?;
                    board::is_letter(code).then(|| Some((board::middle(code)?, m.2))).flatten()
                })
                .collect();
            let spread = |v: &[([f64; 2], Cell)], k: usize| distinct(v.iter().map(|(s, _)| s[k]));
            let chosen = if letters.len() >= 4 && spread(&letters, 0) >= 2 && spread(&letters, 1) >= 2 { letters } else { keyed };
            let kx = slope(&chosen.iter().map(|(s, c)| (s[0], f64::from(c.x))).collect::<Vec<_>>());
            let ky = slope(&chosen.iter().map(|(s, c)| (s[1], f64::from(c.y))).collect::<Vec<_>>());
            match (kx, ky) {
                (Some(x), Some(y)) if !line => Some([x, y]),
                (Some(x), _) => Some([x, x]),
                (None, Some(y)) => Some([y, y]),
                (None, None) => None,
            }
        };
        let all: Vec<&Member> = members.iter().collect();
        if fit == Fit::Canvas {
            // The first keyboard on the desk that says it.
            let mut devices: Vec<&str> = Vec::new();
            for m in members {
                let d = lights.light(m.1).device;
                if lights.light(m.1).place == Place::Keys && !devices.contains(&d) {
                    devices.push(d);
                }
            }
            for d in devices {
                let own: Vec<&Member> = members.iter().filter(|m| lights.light(m.1).device == d).collect();
                if let Some(k) = by_keys(&own) {
                    return k;
                }
            }
        } else if let Some(k) = by_keys(&all) {
            return k;
        }
        let few = !members.iter().any(|m| lights.light(m.1).place == Place::Keys);
        if fit != Fit::Canvas && line && few {
            let xs = distinct(members.iter().map(|m| f64::from(m.2.x)));
            let lo = members.iter().map(|m| f64::from(m.2.x)).fold(f64::INFINITY, f64::min);
            let hi = members.iter().map(|m| f64::from(m.2.x)).fold(f64::NEG_INFINITY, f64::max);
            let k = if xs >= 2 { (hi - lo) / (xs - 1) as f64 } else { 1.0 };
            return [k, k];
        }
        [1.0 / KEYS_HIGH, 1.0 / KEYS_HIGH]
    }

    /// A strip's light: all of the picture above and below it, between the middles to its
    /// neighbours along the line, the ends to the picture's border.
    fn column(members: &[Member], n: usize, k: [f64; 2]) -> Kind {
        let x = f64::from(members[n].2.x);
        let (mut lo, mut hi) = (0.0f64, 1.0f64);
        for (o, m) in members.iter().enumerate() {
            let v = f64::from(m.2.x);
            if v < x || (v == x && o < n) {
                lo = lo.max((v + x) / 2.0);
            } else if v > x || (v == x && o > n) {
                hi = hi.min((v + x) / 2.0);
            }
        }
        Kind::Column(lo / k[0], hi / k[0])
    }

    /// A small device's light: the points of its picture nearer to it than to the others.
    fn share(places: &[[f64; 2]], n: usize, k: [f64; 2]) -> Kind {
        let mut points = Vec::new();
        for r in 0..SHARE_GRID {
            for c in 0..SHARE_GRID {
                let p = [(c as f64 + 0.5) / SHARE_GRID as f64 / k[0], (r as f64 + 0.5) / SHARE_GRID as f64 / k[1]];
                let away = |q: [f64; 2]| (q[0] - p[0]) * (q[0] - p[0]) + (q[1] - p[1]) * (q[1] - p[1]);
                let mine = away(places[n]);
                let nearest = places.iter().enumerate().all(|(o, q)| {
                    let a = away(*q);
                    mine < a || (mine == a && n <= o)
                });
                if nearest {
                    points.push(p);
                }
            }
        }
        if points.is_empty() {
            points.push(places[n]);
        }
        let each = 1.0 / SHARE_GRID as f64 / k[0] * (1.0 / SHARE_GRID as f64 / k[1]);
        Kind::Points(points, each)
    }

    /// Sorts the feet into squares of [`BUCKET`] keys.
    fn sort(&mut self) {
        let finite = |v: f64| v.is_finite();
        let (mut x0, mut y0, mut x1, mut y1) = (f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
        for f in &self.feet {
            x0 = x0.min(f.bounds[0]);
            x1 = x1.max(f.bounds[2]);
            if finite(f.bounds[1]) {
                y0 = y0.min(f.bounds[1]);
                y1 = y1.max(f.bounds[3]);
            }
        }
        if !finite(y0) {
            (y0, y1) = (0.0, 1.0);
        }
        self.origin = [x0, y0];
        self.across = (((x1 - x0) / BUCKET).floor() as usize + 1).min(4096);
        self.down = (((y1 - y0) / BUCKET).floor() as usize + 1).min(4096);
        self.buckets = vec![Vec::new(); self.across * self.down];
        for (n, f) in self.feet.iter().enumerate() {
            let [c0, r0, c1, r1] = self.squares(&f.bounds);
            for r in r0..=r1 {
                for c in c0..=c1 {
                    self.buckets[r * self.across + c].push(n as u32);
                }
            }
        }
    }

    /// The squares a box reaches into: first and last column and row.
    fn squares(&self, b: &Rect) -> [usize; 4] {
        let at = |v: f64, o: f64, n: usize| {
            let i = ((v - o) / BUCKET).floor();
            if i.is_nan() || i < 0.0 { 0 } else { (i as usize).min(n - 1) }
        };
        [
            at(b[0], self.origin[0], self.across),
            at(b[1], self.origin[1], self.down),
            at(b[2], self.origin[0], self.across),
            at(b[3], self.origin[1], self.down),
        ]
    }

    /// How many of its lights something reaching `reach` keys from its middle each way can
    /// be near to, wherever it is: as if the lights lay evenly.
    fn within(&self, reach: f64) -> usize {
        // A light beyond the edge by half its own size is near, too.
        let side = (2.0 * reach + 1.0) / BUCKET;
        let part = |n: usize| (side / n as f64).min(1.0);
        let share = part(self.across) * part(self.down);
        ((self.feet.len() as f64 * share).ceil() as usize).clamp(1, self.feet.len().max(1))
    }

    /// As how many keys each of its lights counts beside a shape that reaches `reach` keys
    /// from its middle: one, but a strip's light is looked at from the shape's top to its
    /// bottom, and a small device's at every point of its share.
    fn keys_each(&self, reach: f64) -> f64 {
        let (mut keys, n) = (0.0, self.feet.len().max(1));
        for f in &self.feet {
            keys += match &f.kind {
                Kind::Rects(_) => 1.0,
                Kind::Column(x0, x1) => ((x1 - x0) * 2.0 * reach * DOWN_SAMPLES / SAMPLES).clamp(1.0, MOST_KEYS),
                Kind::Points(points, _) => (points.len() as f64 / SHARE_POINTS).max(1.0),
            };
        }
        keys / n as f64
    }

    /// The feet whose bounds meet `b`, by their number.
    fn near(&self, b: &Rect) -> Vec<u32> {
        let [c0, r0, c1, r1] = self.squares(b);
        let mut out: Vec<u32> = Vec::new();
        for r in r0..=r1 {
            for c in c0..=c1 {
                out.extend(self.buckets[r * self.across + c].iter().filter(|&&n| overlaps(&self.feet[n as usize].bounds, b)));
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    /// The lights `laid` lights in full, `small` when it is about a key or less. Those
    /// `bright` already may be left out where that changes nothing.
    fn whole(&self, laid: &Laid, cover: f64, small: bool, bright: impl Fn(u32) -> bool) -> Vec<u32> {
        let r = laid.reach;
        let [mx, my] = laid.middle;
        // A foot's points lie SHIFT up and left of it.
        let reach = [mx - r, my - r, mx + r + SHIFT, my + r + SHIFT];
        let mut on = Vec::new();
        let mut best: Option<(u32, f64)> = None;
        let mut left = Vec::new();
        let mut look = |n: u32, on: &mut Vec<u32>| {
            let foot = &self.feet[n as usize];
            let (inside, all) = foot.count(laid);
            if inside == 0 {
                return;
            }
            let share = inside as f64 / all as f64;
            let area = share * foot.area;
            // The largest share, and of equal ones the first light.
            if best.is_none_or(|(m, a)| area > a || (area == a && n < m)) {
                best = Some((n, area));
            }
            if !small && share >= cover {
                on.push(foot.j);
            }
        };
        for n in self.near(&reach) {
            // One that is lit enough stays so; but whether it would be decides whether
            // another one lights in its stead, so it is looked at when none other is.
            if !small && bright(self.feet[n as usize].j) {
                left.push(n);
            } else {
                look(n, &mut on);
            }
        }
        if on.is_empty() {
            for n in left {
                look(n, &mut on);
            }
        }
        if on.is_empty() {
            if let Some((n, _)) = best {
                on.push(self.feet[n as usize].j);
            } else if let Some(n) = self.nearest(laid) {
                on.push(self.feet[n as usize].j);
            }
        }
        on
    }

    /// The foot nearest to the shape's middle, if the shape is within a key of it.
    fn nearest(&self, laid: &Laid) -> Option<u32> {
        let [a, b] = laid.pose.half;
        let reach = NEAR + a.min(b);
        let [mx, my] = laid.middle;
        let mut best: Option<(u32, f64)> = None;
        for n in self.near(&[mx - reach, my - reach, mx + reach, my + reach]) {
            let d = to_rect(laid.middle, &self.feet[n as usize].bounds);
            if d <= reach && best.is_none_or(|(_, e)| d < e) {
                best = Some((n, d));
            }
        }
        best.map(|(n, _)| n)
    }

    /// How bright `laid` makes each light near it, with a soft edge `soft` keys wide,
    /// leaving out those `bright` already.
    fn soft(&self, laid: &Laid, soft: f64, bright: impl Fn(u32) -> bool) -> Vec<(u32, f64)> {
        let r = laid.reach + soft / 2.0;
        let [mx, my] = laid.middle;
        let mut out = Vec::new();
        for n in self.near(&[mx - r, my - r, mx + r, my + r]) {
            let foot = &self.feet[n as usize];
            if bright(foot.j) {
                continue;
            }
            let b = foot.brightness(laid, soft);
            if b > 0.0 {
                out.push((foot.j, b));
            }
        }
        out
    }
}

/// How much of a soft edge `soft` keys wide lights a place `d` keys from the edge.
fn ramp(d: f64, soft: f64) -> f64 {
    (0.5 - d / soft).clamp(0.0, 1.0)
}

impl Foot {
    /// How many of its points the shape covers, of how many.
    fn count(&self, laid: &Laid) -> (usize, usize) {
        match &self.kind {
            Kind::Rects(rects) => {
                let (mut inside, mut all) = (0, 0);
                for r in rects {
                    let (w, h) = (r[2] - r[0], r[3] - r[1]);
                    let nx = ((w * SAMPLES).round() as usize).max(1);
                    let ny = ((h * SAMPLES).round() as usize).max(1);
                    let (sx, sy) = (w / nx as f64, h / ny as f64);
                    inside += count_inside(&|x, y| laid.d(x, y), laid.steep, [r[0] - SHIFT, r[1] - SHIFT], [sx, sy], [0, nx], [0, ny]);
                    all += nx * ny;
                }
                (inside, all)
            }
            Kind::Column(x0, x1) => {
                let w = x1 - x0;
                let nx = ((w * SAMPLES).round() as usize).max(1);
                let sx = w / nx as f64;
                let (r, my) = (laid.reach, laid.middle[1]);
                let ny = ((2.0 * r * DOWN_SAMPLES).round() as usize).max(1);
                let sy = 2.0 * r / ny as f64;
                let ox = x0 - SHIFT;
                let inside = (0..nx).filter(|&i| any_down(laid, ox + (i as f64 + 0.5) * sx, my - r, sy, 0, ny)).count();
                (inside, nx)
            }
            Kind::Points(points, _) => (points.iter().filter(|p| laid.d(p[0], p[1]) < 0.0).count(), points.len()),
        }
    }

    /// How bright a soft edge `soft` keys wide makes it, 0 to 1.
    fn brightness(&self, laid: &Laid, soft: f64) -> f64 {
        match &self.kind {
            Kind::Rects(rects) => {
                let b = &self.bounds;
                let (cx, cy) = ((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0);
                let (ex, ey) = ((b[2] - b[0]) / 2.0, (b[3] - b[1]) / 2.0);
                let d = laid.d(cx, cy);
                let e = (ex * ex + ey * ey).sqrt() * laid.steep;
                if d - e >= soft / 2.0 {
                    return 0.0;
                }
                if d + e <= -soft / 2.0 {
                    return 1.0;
                }
                let (mut sum, mut all) = (0.0, 0usize);
                for r in rects {
                    let (w, h) = (r[2] - r[0], r[3] - r[1]);
                    let nx = (w.round().max(1.0) * SOFT_SAMPLES) as usize;
                    let ny = (h.round().max(1.0) * SOFT_SAMPLES) as usize;
                    for j in 0..ny {
                        for i in 0..nx {
                            let x = r[0] + (i as f64 + 0.5) * (w / nx as f64);
                            let y = r[1] + (j as f64 + 0.5) * (h / ny as f64);
                            sum += ramp(laid.d(x, y), soft);
                        }
                    }
                    all += nx * ny;
                }
                sum / all as f64
            }
            Kind::Column(x0, x1) => {
                let w = x1 - x0;
                let nx = (w.round().max(1.0) * SOFT_SAMPLES) as usize;
                let (r, my) = (laid.reach + soft / 2.0, laid.middle[1]);
                let ny = ((2.0 * r * DOWN_SAMPLES).round() as usize).max(1);
                let sy = 2.0 * r / ny as f64;
                let mut sum = 0.0;
                for i in 0..nx {
                    sum += brightest_down(laid, x0 + (i as f64 + 0.5) * (w / nx as f64), my - r, sy, 0, ny, soft);
                }
                sum / nx as f64
            }
            Kind::Points(points, _) => points.iter().map(|p| ramp(laid.d(p[0], p[1]), soft)).sum::<f64>() / points.len() as f64,
        }
    }
}

/// Whether any of the points `(x, top + (j + 0.5) × step)` lies inside.
fn any_down(laid: &Laid, x: f64, top: f64, step: f64, j0: usize, j1: usize) -> bool {
    let n = j1 - j0;
    let d = laid.d(x, top + (j0 + j1) as f64 * 0.5 * step);
    if n == 1 {
        return d < 0.0;
    }
    let e = (n - 1) as f64 * 0.5 * step * laid.steep;
    if d > e {
        return false;
    }
    if d < -e {
        return true;
    }
    let mid = j0 + n / 2;
    any_down(laid, x, top, step, j0, mid) || any_down(laid, x, top, step, mid, j1)
}

/// The brightest a soft edge makes any of those points.
fn brightest_down(laid: &Laid, x: f64, top: f64, step: f64, j0: usize, j1: usize, soft: f64) -> f64 {
    let n = j1 - j0;
    let d = laid.d(x, top + (j0 + j1) as f64 * 0.5 * step);
    if n == 1 {
        return ramp(d, soft);
    }
    let e = (n - 1) as f64 * 0.5 * step * laid.steep;
    if d - e >= soft / 2.0 {
        return 0.0;
    }
    if d + e <= -soft / 2.0 {
        return 1.0;
    }
    let mid = j0 + n / 2;
    let first = brightest_down(laid, x, top, step, j0, mid, soft);
    if first >= 1.0 {
        return first;
    }
    first.max(brightest_down(laid, x, top, step, mid, j1, soft))
}
