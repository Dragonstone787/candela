//! A small builder for SVG path data in millimetres, for product drawings.

/// Formats a coordinate with at most two decimals (0.01 mm), without trailing zeros.
pub fn num(v: f32) -> String {
    let r = (f64::from(v) * 100.0).round() / 100.0;
    let r = if r == 0.0 { 0.0 } else { r }; // no "-0"
    let mut s = format!("{r:.2}");
    while s.ends_with('0') {
        s.pop();
    }
    if s.ends_with('.') {
        s.pop();
    }
    s
}

/// SVG path data (`d`), built command by command. Coordinates are absolute.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Path {
    d: String,
}

impl Path {
    pub fn new() -> Self {
        Self::default()
    }

    fn cmd(mut self, c: char, values: &[f32]) -> Self {
        if !self.d.is_empty() {
            self.d.push(' ');
        }
        self.d.push(c);
        for (i, v) in values.iter().enumerate() {
            if i > 0 {
                self.d.push(' ');
            }
            self.d.push_str(&num(*v));
        }
        self
    }

    /// Move to `(x, y)`.
    pub fn m(self, x: f32, y: f32) -> Self {
        self.cmd('M', &[x, y])
    }

    /// Line to `(x, y)`.
    pub fn l(self, x: f32, y: f32) -> Self {
        self.cmd('L', &[x, y])
    }

    /// Circular arc of radius `r` to `(x, y)`.
    pub fn a(self, r: f32, large: bool, sweep: bool, x: f32, y: f32) -> Self {
        let flag = |b: bool| if b { 1.0 } else { 0.0 };
        self.cmd('A', &[r, r, 0.0, flag(large), flag(sweep), x, y])
    }

    /// Cubic Bézier to `(x, y)` with control points `c1` and `c2`.
    pub fn c(self, c1: [f32; 2], c2: [f32; 2], x: f32, y: f32) -> Self {
        self.cmd('C', &[c1[0], c1[1], c2[0], c2[1], x, y])
    }

    /// Close the subpath.
    pub fn z(self) -> Self {
        self.cmd('Z', &[])
    }

    /// A rectangle.
    pub fn rect(self, x: f32, y: f32, w: f32, h: f32) -> Self {
        self.m(x, y).l(x + w, y).l(x + w, y + h).l(x, y + h).z()
    }

    /// A rectangle with corners rounded to radius `r` (clamped to fit).
    pub fn round_rect(self, x: f32, y: f32, w: f32, h: f32, r: f32) -> Self {
        let r = r.min(w / 2.0).min(h / 2.0).max(0.0);
        if r <= 0.0 {
            return self.rect(x, y, w, h);
        }
        self.m(x + r, y)
            .l(x + w - r, y)
            .a(r, false, true, x + w, y + r)
            .l(x + w, y + h - r)
            .a(r, false, true, x + w - r, y + h)
            .l(x + r, y + h)
            .a(r, false, true, x, y + h - r)
            .l(x, y + r)
            .a(r, false, true, x + r, y)
            .z()
    }

    /// A circle, drawn clockwise.
    pub fn circle(self, cx: f32, cy: f32, r: f32) -> Self {
        self.m(cx + r, cy)
            .a(r, true, true, cx - r, cy)
            .a(r, true, true, cx + r, cy)
            .z()
    }

    /// A circle drawn anticlockwise (a hole inside a clockwise outline).
    pub fn circle_ccw(self, cx: f32, cy: f32, r: f32) -> Self {
        self.m(cx + r, cy)
            .a(r, true, false, cx - r, cy)
            .a(r, true, false, cx + r, cy)
            .z()
    }

    /// An annulus between radii `inner` and `outer` (fills with either fill rule).
    pub fn ring(self, cx: f32, cy: f32, outer: f32, inner: f32) -> Self {
        self.circle(cx, cy, outer).circle_ccw(cx, cy, inner)
    }

    /// A closed polygon.
    pub fn polygon(self, points: &[[f32; 2]]) -> Self {
        self.polyline(points).z()
    }

    /// An open polyline.
    pub fn polyline(self, points: &[[f32; 2]]) -> Self {
        let mut p = self;
        for (i, [x, y]) in points.iter().enumerate() {
            p = if i == 0 { p.m(*x, *y) } else { p.l(*x, *y) };
        }
        p
    }

    /// A line segment.
    pub fn line(self, a: [f32; 2], b: [f32; 2]) -> Self {
        self.m(a[0], a[1]).l(b[0], b[1])
    }

    pub fn is_empty(&self) -> bool {
        self.d.is_empty()
    }

    /// The path data.
    pub fn build(self) -> String {
        self.d
    }
}

/// Path data `d` (as [`Path`] writes it: `M`, `L`, `A`, `C` and `Z`, absolute)
/// stretched `kx` across and `ky` down. An arc's radii stretch with it (exact when
/// `kx == ky`, close enough for the round corners of a drawing otherwise); its
/// flags stay. Anything else is left as it is.
pub fn scale(d: &str, kx: f32, ky: f32) -> String {
    transform(d, kx, ky, 0.0, 0.0)
}

/// Path data `d` moved by `dx` and `dy`.
pub fn shift(d: &str, dx: f32, dy: f32) -> String {
    transform(d, 1.0, 1.0, dx, dy)
}

/// Path data stretched as [`scale`] does, its points then moved by `dx` and `dy`.
fn transform(d: &str, kx: f32, ky: f32, dx: f32, dy: f32) -> String {
    let mut out = String::with_capacity(d.len());
    let mut cmd = ' ';
    // The position of each number since the last command letter.
    let mut at = 0usize;
    for tok in d.split_whitespace() {
        let mut rest = tok;
        if let Some(c) = rest.chars().next().filter(char::is_ascii_alphabetic) {
            cmd = c;
            at = 0;
            rest = &rest[c.len_utf8()..];
            if !out.is_empty() {
                out.push(' ');
            }
            out.push(c);
            if rest.is_empty() {
                continue;
            }
        } else {
            out.push(' ');
        }
        let Ok(v) = rest.parse::<f32>() else {
            out.push_str(rest);
            continue;
        };
        let (k, move_by) = match cmd {
            // rx ry rotation large sweep x y
            'A' => match at % 7 {
                0 => (kx, 0.0),
                1 => (ky, 0.0),
                5 => (kx, dx),
                6 => (ky, dy),
                _ => (1.0, 0.0),
            },
            'M' | 'L' | 'C' => {
                if at.is_multiple_of(2) {
                    (kx, dx)
                } else {
                    (ky, dy)
                }
            }
            _ => (1.0, 0.0),
        };
        out.push_str(&num(v * k + move_by));
        at += 1;
    }
    out
}

/// The outline of a polyline drawn `width` wide, with mitred joins and square-cut
/// ends: the left side forward, then the right side back.
pub fn thick_polyline(points: &[[f32; 2]], width: f32) -> Vec<[f32; 2]> {
    let n = points.len();
    if n < 2 {
        return Vec::new();
    }
    let hw = width / 2.0;
    let unit = |a: [f32; 2], b: [f32; 2]| {
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let len = (dx * dx + dy * dy).sqrt().max(1e-6);
        [dx / len, dy / len]
    };
    // Left-hand normal of a direction (y grows downwards, so this points "up" for a
    // left-to-right segment).
    let normal = |d: [f32; 2]| [d[1], -d[0]];
    let offset = |i: usize| -> [f32; 2] {
        let n_in = if i > 0 { Some(normal(unit(points[i - 1], points[i]))) } else { None };
        let n_out = if i + 1 < n { Some(normal(unit(points[i], points[i + 1]))) } else { None };
        match (n_in, n_out) {
            (Some(a), Some(b)) => {
                let m = [a[0] + b[0], a[1] + b[1]];
                let len = (m[0] * m[0] + m[1] * m[1]).sqrt().max(1e-6);
                let m = [m[0] / len, m[1] / len];
                let cos = (m[0] * a[0] + m[1] * a[1]).max(0.25);
                [m[0] * hw / cos, m[1] * hw / cos]
            }
            (Some(a), None) | (None, Some(a)) => [a[0] * hw, a[1] * hw],
            (None, None) => [0.0, 0.0],
        }
    };
    let offsets: Vec<[f32; 2]> = (0..n).map(offset).collect();
    let mut out = Vec::with_capacity(2 * n);
    for (p, o) in points.iter().zip(&offsets) {
        out.push([p[0] + o[0], p[1] + o[1]]);
    }
    for (p, o) in points.iter().zip(&offsets).rev() {
        out.push([p[0] - o[0], p[1] - o[1]]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_have_at_most_two_decimals() {
        assert_eq!(num(1.0), "1");
        assert_eq!(num(12.5), "12.5");
        assert_eq!(num(0.125), "0.13");
        assert_eq!(num(-0.001), "0");
        assert_eq!(num(122.1), "122.1");
        assert_eq!(num(-3.456), "-3.46");
    }

    #[test]
    fn paths_are_svg_path_data() {
        assert_eq!(Path::new().rect(1.0, 2.0, 3.0, 4.0).build(), "M1 2 L4 2 L4 6 L1 6 Z");
        let c = Path::new().circle(10.0, 10.0, 5.0).build();
        assert_eq!(c, "M15 10 A5 5 0 1 1 5 10 A5 5 0 1 1 15 10 Z");
        let rr = Path::new().round_rect(0.0, 0.0, 10.0, 4.0, 1.0).build();
        assert!(rr.starts_with("M1 0 L9 0 A1 1 0 0 1 10 1"), "{rr}");
        assert!(Path::new().is_empty());
        assert_eq!(Path::new().line([0.0, 0.0], [1.0, 1.0]).build(), "M0 0 L1 1");
    }

    #[test]
    fn paths_stretch_with_their_arcs_flags_kept() {
        let d = Path::new().round_rect(0.0, 0.0, 10.0, 4.0, 1.0).build();
        let s = scale(&d, 2.0, 0.5);
        assert!(s.starts_with("M2 0 L18 0 A2 0.5 0 0 1 20 0.5"), "{s}");
        assert_eq!(scale("M1 2 L4 2 C1 1 2 2 3 3 Z", 2.0, 3.0), "M2 6 L8 6 C2 3 4 6 6 9 Z");
        assert_eq!(scale(&d, 1.0, 1.0), d);
    }

    #[test]
    fn thick_polylines_mitre_their_joins() {
        let out = thick_polyline(&[[0.0, 10.0], [10.0, 10.0], [10.0, 20.0]], 2.0);
        assert_eq!(out.len(), 6);
        // Left side of a left-to-right then downward run: above, then right.
        assert_eq!(out[0], [0.0, 9.0]);
        assert!((out[1][0] - 11.0).abs() < 1e-4 && (out[1][1] - 9.0).abs() < 1e-4, "{:?}", out[1]);
        assert_eq!(out[2], [11.0, 20.0]);
        assert_eq!(out[3], [9.0, 20.0]);
        assert!((out[4][0] - 9.0).abs() < 1e-4 && (out[4][1] - 11.0).abs() < 1e-4, "{:?}", out[4]);
        assert!(thick_polyline(&[[0.0, 0.0]], 2.0).is_empty());
    }
}
