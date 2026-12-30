//! Point arithmetic for imported curves (description 6.2): duties changed with
//! the points added where the change bends the curve, curves reduced to
//! Candela's 8 points, and RPM targets turned into percent with a fan's
//! calibration. Every curve here is straight lines between points sorted by a
//! strictly rising input, flat outside them, as the other programs run theirs.

use super::super::curve::{MAX_POINTS, duty_at};

/// `[input, output]`.
pub type Pt = [f64; 2];

/// Inputs closer than this are one point.
const SAME_INPUT: f64 = 1e-9;

/// The output of the straight-line curve `points` at `t`.
pub fn at(points: &[Pt], t: f64) -> f64 {
    duty_at(points, t, false)
}

/// Whether the inputs rise strictly.
pub fn rising(points: &[Pt]) -> bool {
    points.windows(2).all(|w| w[1][0] > w[0][0])
}

/// `g` applied to every output of `points`, with a point added wherever a
/// segment crosses one of `levels` (the outputs where `g` bends), so that the
/// result is exactly `g` of the curve everywhere. Points added on a straight
/// stretch of the result are dropped again; the original points stay.
pub fn transform(points: &[Pt], levels: &[f64], g: impl Fn(f64) -> f64) -> Vec<Pt> {
    // (point, added)
    let mut out: Vec<(Pt, bool)> = Vec::new();
    for (i, p) in points.iter().enumerate() {
        out.push(([p[0], g(p[1])], false));
        let Some(next) = points.get(i + 1) else {
            break;
        };
        let (lo, hi) = (p[1].min(next[1]), p[1].max(next[1]));
        let mut cross: Vec<f64> = levels
            .iter()
            .filter(|&&l| l > lo && l < hi)
            .map(|&l| p[0] + (l - p[1]) / (next[1] - p[1]) * (next[0] - p[0]))
            .collect();
        cross.sort_by(f64::total_cmp);
        for t in cross {
            if t - out.last().map_or(f64::NEG_INFINITY, |o| o.0[0]) > SAME_INPUT && next[0] - t > SAME_INPUT {
                out.push(([t, g(at(points, t))], true));
            }
        }
    }
    // Added points on a straight line between their neighbours change nothing.
    let mut i = 1;
    while i + 1 < out.len() {
        let (a, b, c) = (out[i - 1].0, out[i].0, out[i + 1].0);
        let line = a[1] + (c[1] - a[1]) * (b[0] - a[0]) / (c[0] - a[0]);
        if out[i].1 && (line - b[1]).abs() < 1e-9 {
            out.remove(i);
        } else {
            i += 1;
        }
    }
    out.into_iter().map(|(p, _)| p).collect()
}

/// `points` with every output clamped to `lo`..=`hi`, crossing points added.
pub fn clamp(points: &[Pt], lo: f64, hi: f64) -> Vec<Pt> {
    transform(points, &[lo, hi], |d| d.clamp(lo, hi))
}

/// The largest vertical distance between two straight-line curves (it lies at
/// one of their points).
pub fn distance(a: &[Pt], b: &[Pt]) -> f64 {
    a.iter()
        .chain(b)
        .map(|p| (at(a, p[0]) - at(b, p[0])).abs())
        .fold(0.0, f64::max)
}

/// `points` reduced to at most [`MAX_POINTS`] (description 6.2, the reader's
/// choice): the first and last stay; the inner point whose removal adds the
/// least to the largest distance from the original goes, until 8 are left.
/// Returns the points and that largest distance.
pub fn reduce(points: &[Pt]) -> (Vec<Pt>, f64) {
    let mut cur = points.to_vec();
    let mut err = 0.0;
    while cur.len() > MAX_POINTS {
        let mut best: Option<(usize, f64)> = None;
        for i in 1..cur.len() - 1 {
            let mut cand = cur.clone();
            cand.remove(i);
            let e = distance(points, &cand);
            if best.is_none_or(|(_, b)| e < b) {
                best = Some((i, e));
            }
        }
        let (i, e) = best.expect("more than 8 points have inner ones");
        cur.remove(i);
        err = e;
    }
    (cur, err)
}

/// One `[percent, rpm]` pair of a FanControl calibration; `avoid` is the
/// "avoid this range" flag of version 267 and later.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Calib {
    pub percent: f64,
    pub rpm: f64,
    pub avoid: bool,
}

/// The pairs that count, sorted by percent.
fn usable(cal: &[Calib]) -> Vec<Calib> {
    let mut v: Vec<Calib> = cal.iter().copied().filter(|c| !c.avoid && c.percent.is_finite() && c.rpm.is_finite()).collect();
    v.sort_by(|a, b| a.percent.total_cmp(&b.percent));
    v
}

/// The percent that runs a fan at `rpm` by its calibration (description 6.2):
/// the first pair at or above the target, the straight line from the pair
/// before it, 100 above the highest. `None` without usable pairs.
pub fn rpm_to_percent(cal: &[Calib], rpm: f64) -> Option<f64> {
    let v = usable(cal);
    if v.is_empty() {
        return None;
    }
    let Some(k) = v.iter().position(|c| c.rpm >= rpm) else {
        return Some(100.0);
    };
    if k == 0 {
        return Some(v[0].percent);
    }
    let (a, b) = (v[k - 1], v[k]);
    if b.rpm == a.rpm {
        return Some(b.percent);
    }
    Some(a.percent + (b.percent - a.percent) * (rpm - a.rpm) / (b.rpm - a.rpm))
}

/// An RPM curve in percent by `cal`, point by point, with the largest
/// difference between it and the RPM curve converted exactly, looked at the
/// calibration's RPMs (between points the conversion isn't a straight line).
pub fn rpm_curve(points: &[Pt], cal: &[Calib]) -> Option<(Vec<Pt>, f64)> {
    let pct: Vec<Pt> = points
        .iter()
        .map(|p| rpm_to_percent(cal, p[1]).map(|d| [p[0], d]))
        .collect::<Option<_>>()?;
    let mut err: f64 = 0.0;
    for w in points.windows(2) {
        let (lo, hi) = (w[0][1].min(w[1][1]), w[0][1].max(w[1][1]));
        for c in usable(cal).iter().filter(|c| c.rpm > lo && c.rpm < hi) {
            let t = w[0][0] + (c.rpm - w[0][1]) / (w[1][1] - w[0][1]) * (w[1][0] - w[0][0]);
            let exact = rpm_to_percent(cal, c.rpm)?;
            err = err.max((exact - at(&pct, t)).abs());
        }
    }
    Some((pct, err))
}

/// `v` to two decimals.
pub fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_floor_adds_the_point_where_the_curve_crosses_it() {
        let c = [[30.0, 10.0], [70.0, 90.0]];
        assert_eq!(clamp(&c, 30.0, 100.0), vec![[30.0, 30.0], [40.0, 30.0], [70.0, 90.0]]);
        // Nothing crosses: nothing added.
        assert_eq!(clamp(&c, 0.0, 100.0), c.to_vec());
        // A maximum with a flat level, both ways.
        let m = transform(&[[30.0, 80.0], [70.0, 0.0]], &[40.0], |d| d.max(40.0));
        assert_eq!(m, vec![[30.0, 80.0], [50.0, 40.0], [70.0, 40.0]]);
    }

    #[test]
    fn reducing_keeps_the_ends_and_says_how_far_it_moved() {
        let straight: Vec<Pt> = (0..12).map(|i| [20.0 + 5.0 * f64::from(i), 2.0 * f64::from(i)]).collect();
        let (r, e) = reduce(&straight);
        assert_eq!(r.len(), 8);
        assert_eq!((r[0], r[7]), (straight[0], straight[11]));
        assert!(e < 1e-9, "points on a line go for free: {e}");
        let few = [[20.0, 0.0], [80.0, 100.0]];
        assert_eq!(reduce(&few), (few.to_vec(), 0.0));
    }

    #[test]
    fn rpm_becomes_percent_by_the_calibration() {
        // G5's calibration.
        let cal: Vec<Calib> = [(0, 716), (10, 717), (20, 722), (30, 758), (40, 939), (50, 1192), (60, 1408), (70, 1613), (80, 1798), (90, 1942), (100, 2030)]
            .iter()
            .map(|&(p, r)| Calib { percent: f64::from(p), rpm: f64::from(r), avoid: false })
            .collect();
        assert_eq!(rpm_to_percent(&cal, 700.0), Some(0.0), "below the first pair");
        assert_eq!(round2(rpm_to_percent(&cal, 1500.0).unwrap()), 64.49);
        assert_eq!(rpm_to_percent(&cal, 2500.0), Some(100.0));
        assert_eq!(rpm_to_percent(&[], 1000.0), None);
        let (pct, err) = rpm_curve(&[[40.0, 700.0], [80.0, 1500.0]], &cal).unwrap();
        assert_eq!(pct.iter().map(|p| [p[0], round2(p[1])]).collect::<Vec<_>>(), vec![[40.0, 0.0], [80.0, 64.49]]);
        assert!(err > 1.0, "the line through two converted points isn't the RPM line: {err}");
        // Avoided pairs don't count.
        let mut avoid = cal.clone();
        avoid[6].avoid = true;
        // 60/1408 avoided: 1300 rpm lies between 50/1192 and 70/1613.
        assert_eq!(rpm_to_percent(&avoid, 1300.0), Some(50.0 + 20.0 * (1300.0 - 1192.0) / (1613.0 - 1192.0)));
    }
}
