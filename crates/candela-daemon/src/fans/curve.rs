//! Fan curves: duty (percent) as a function of temperature (°C), through 2 to 8
//! points sorted by temperature.
//!
//! - **Straight** (`smooth: false`): straight lines between the points.
//! - **Smooth** (`smooth: true`): a monotone cubic through the points, exactly the
//!   curve d3's `curveMonotoneX` draws (Steffen 1990, "A simple method for monotonic
//!   interpolation in one dimension"), so a web page drawing it with d3 shows what
//!   the fans do. It never overshoots: between two points the duty stays between
//!   their duties, and where the points rise the curve rises. With two points it is
//!   the straight line.
//!
//! Below the first point the duty is the first point's, above the last the last's.

/// Fewest and most points in a curve.
pub const MIN_POINTS: usize = 2;
pub const MAX_POINTS: usize = 8;

/// The duty at temperature `t` on the curve through `points` (at least one, sorted
/// by strictly increasing temperature). An unknown temperature gives full speed.
pub fn duty_at(points: &[[f64; 2]], t: f64, smooth: bool) -> f64 {
    let n = points.len();
    if n == 0 || t.is_nan() {
        return 100.0;
    }
    if t <= points[0][0] {
        return points[0][1];
    }
    if t >= points[n - 1][0] {
        return points[n - 1][1];
    }
    // The segment holding t: points[k].x <= t < points[k + 1].x.
    let k = points.windows(2).position(|w| t < w[1][0]).unwrap_or(n - 2);
    let ([x0, y0], [x1, y1]) = (points[k], points[k + 1]);
    let h = x1 - x0;
    let u = (t - x0) / h;
    if !smooth || n < 3 {
        return y0 + (y1 - y0) * u;
    }
    let m = tangents(points);
    // Cubic Hermite with tangents m[k], m[k + 1] (d3 draws it as the Bézier with
    // control points one third along each tangent, which is the same curve).
    let (u2, u3) = (u * u, u * u * u);
    let h00 = 2.0 * u3 - 3.0 * u2 + 1.0;
    let h10 = u3 - 2.0 * u2 + u;
    let h01 = -2.0 * u3 + 3.0 * u2;
    let h11 = u3 - u2;
    h00 * y0 + h10 * h * m[k] + h01 * y1 + h11 * h * m[k + 1]
}

/// d3's sign: zero counts as positive.
fn sign(x: f64) -> f64 {
    if x < 0.0 { -1.0 } else { 1.0 }
}

/// The tangent at each point, as d3's `curveMonotoneX` computes them: Steffen's
/// slopes inside (zero at a peak or a flat), one-sided slopes at the ends.
fn tangents(p: &[[f64; 2]]) -> Vec<f64> {
    let n = p.len();
    let h: Vec<f64> = p.windows(2).map(|w| w[1][0] - w[0][0]).collect();
    let s: Vec<f64> = p
        .windows(2)
        .zip(&h)
        .map(|(w, h)| (w[1][1] - w[0][1]) / h)
        .collect();
    let mut m = vec![0.0; n];
    for k in 1..n - 1 {
        let (s0, s1, h0, h1) = (s[k - 1], s[k], h[k - 1], h[k]);
        let p = (s0 * h1 + s1 * h0) / (h0 + h1);
        let v = (sign(s0) + sign(s1)) * s0.abs().min(s1.abs()).min(0.5 * p.abs());
        m[k] = if v.is_finite() { v } else { 0.0 };
    }
    m[0] = (3.0 * s[0] - m[1]) / 2.0;
    m[n - 1] = (3.0 * s[n - 2] - m[n - 2]) / 2.0;
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    const BALANCED: [[f64; 2]; 4] = [[40.0, 35.0], [60.0, 45.0], [75.0, 70.0], [85.0, 100.0]];

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn passes_through_its_points_and_is_flat_beyond_them() {
        for smooth in [false, true] {
            for [t, d] in BALANCED {
                assert!(
                    close(duty_at(&BALANCED, t, smooth), d),
                    "{t} °C, smooth {smooth}"
                );
            }
            assert_eq!(duty_at(&BALANCED, 20.0, smooth), 35.0);
            assert_eq!(duty_at(&BALANCED, 99.0, smooth), 100.0);
        }
        assert_eq!(
            duty_at(&BALANCED, f64::NAN, true),
            100.0,
            "unknown means full speed"
        );
        assert_eq!(duty_at(&[], 50.0, true), 100.0);
        assert_eq!(duty_at(&[[50.0, 42.0]], 10.0, true), 42.0);
    }

    #[test]
    fn straight_lines_between_points() {
        assert!(close(duty_at(&BALANCED, 50.0, false), 40.0));
        assert!(close(duty_at(&BALANCED, 80.0, false), 85.0));
        // Two points: smooth is the same straight line (as in d3).
        let two = [[30.0, 20.0], [70.0, 100.0]];
        assert!(close(duty_at(&two, 40.0, true), 40.0));
        assert!(close(duty_at(&two, 40.0, false), 40.0));
    }

    #[test]
    fn smooth_is_monotone_and_never_overshoots() {
        let mut last = 0.0;
        let mut t = 30.0;
        while t <= 90.0 {
            let d = duty_at(&BALANCED, t, true);
            assert!(d >= last - 1e-9, "falls at {t}: {d} < {last}");
            assert!((35.0..=100.0).contains(&d), "{d} at {t}");
            last = d;
            t += 0.25;
        }
        // A peak: flat tangent there, no bulge above it, nothing below the valleys.
        let peak = [[30.0, 20.0], [50.0, 80.0], [70.0, 20.0]];
        for i in 0..=80 {
            let d = duty_at(&peak, 30.0 + f64::from(i) * 0.5, true);
            assert!((20.0..=80.0).contains(&d), "{d}");
        }
    }

    #[test]
    fn matches_d3_curve_monotone_x() {
        // d3: tangents 1.5, 0, -1.5 for (0,0) (1,1) (2,0); halfway along the first
        // segment the Hermite cubic gives 0.125 * 1.5 + 0.5 * 1 = 0.6875.
        let p = [[0.0, 0.0], [1.0, 1.0], [2.0, 0.0]];
        assert_eq!(tangents(&p), vec![1.5, 0.0, -1.5]);
        assert!(close(duty_at(&p, 0.5, true), 0.6875));
        assert!(close(duty_at(&p, 1.5, true), 0.6875));
        // Steffen's interior slope: min(|s0|, |s1|, |p| / 2) times two with the sign.
        let q = [[0.0, 0.0], [1.0, 1.0], [3.0, 5.0]];
        let m = tangents(&q);
        // s = [1, 2], p = (1 * 2 + 2 * 1) / 3 = 4/3: min(1, 2, 2/3) * 2 = 4/3.
        assert!(close(m[1], 4.0 / 3.0));
        assert!(close(m[0], (3.0 - 4.0 / 3.0) / 2.0));
        assert!(close(m[2], (6.0 - 4.0 / 3.0) / 2.0));
    }
}
