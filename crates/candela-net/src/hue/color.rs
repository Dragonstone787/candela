//! Colours for Hue lights set over CLIP v2 (those outside the entertainment area):
//! RGB to CIE xy and a brightness, kept inside the triangle of colours the light's
//! gamut can show.
//!
//! Ported from Hyperion.ng (<https://github.com/hyperion-project/hyperion.ng>,
//! commit 6155c37e5c, MIT, see `mod.rs` for the licence):
//! `libsrc/leddevice/dev_net/LedDevicePhilipsHue.cpp` (`CiColor::rgbToCiColor`,
//! `isPointInLampsReach`, `getClosestPointToPoint`, `getDistanceBetweenTwoPoints`
//! and the gamut triangles in `PhilipsHueLight`'s constructor), with Hyperion's
//! default "candy gamma" (the sRGB curve) always on.

use candela_core::Rgb;
use serde::{Deserialize, Serialize};

/// The triangle of colours a light can show, as the bridge names it
/// (`color.gamut_type`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Gamut {
    A,
    B,
    C,
    /// Anything else ("other", or none given): the whole xy square's lower half,
    /// as Hyperion has it.
    #[default]
    #[serde(other)]
    Other,
}

impl Gamut {
    pub fn from_type(t: &str) -> Self {
        match t.trim() {
            "A" => Gamut::A,
            "B" => Gamut::B,
            "C" => Gamut::C,
            _ => Gamut::Other,
        }
    }

    /// Red, green and blue corners in CIE xy.
    fn corners(self) -> [[f64; 2]; 3] {
        match self {
            Gamut::A => [[0.704, 0.296], [0.2151, 0.7106], [0.138, 0.08]],
            Gamut::B => [[0.675, 0.322], [0.409, 0.518], [0.167, 0.04]],
            Gamut::C => [[0.6915, 0.3083], [0.17, 0.7], [0.1532, 0.0475]],
            Gamut::Other => [[1.0, 0.0], [0.0, 1.0], [0.0, 0.0]],
        }
    }
}

/// A colour as a Hue light takes it: CIE x and y, and brightness 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Xy {
    pub x: f64,
    pub y: f64,
    pub bri: f64,
}

impl Xy {
    pub const BLACK: Xy = Xy {
        x: 0.0,
        y: 0.0,
        bri: 0.0,
    };
}

/// `rgb` as CIE xy and brightness, inside `gamut`.
pub fn to_xy(rgb: Rgb, gamut: Gamut) -> Xy {
    let [red, green, blue] = [rgb.r, rgb.g, rgb.b].map(|c| f64::from(c) / 255.0);
    if red + green + blue <= 0.0 {
        return Xy::BLACK;
    }
    // The sRGB curve ("candy gamma").
    let linear = |c: f64| {
        if c > 0.04045 {
            ((c + 0.055) / (1.0 + 0.055)).powf(2.4)
        } else {
            c / 12.92
        }
    };
    let (r, g, b) = (linear(red), linear(green), linear(blue));
    let big_x = r * 0.664511 + g * 0.154324 + b * 0.162028;
    let big_y = r * 0.283881 + g * 0.668433 + b * 0.047685;
    let big_z = r * 0.000088 + g * 0.072310 + b * 0.986039;
    let sum = big_x + big_y + big_z;
    let finite = |v: f64| if v.is_nan() { 0.0 } else { v };
    let mut xy = Xy {
        x: finite(big_x / sum),
        y: finite(big_y / sum),
        // Brightness as HSV's value, after the curve.
        bri: finite(r.max(g).max(b)),
    };
    let [red_c, green_c, blue_c] = gamut.corners();
    if !in_reach([xy.x, xy.y], gamut) {
        // The nearest colour on the triangle's edges.
        let p = [xy.x, xy.y];
        let candidates = [
            closest_on(red_c, green_c, p),
            closest_on(blue_c, red_c, p),
            closest_on(green_c, blue_c, p),
        ];
        let mut best = candidates[0];
        for c in &candidates[1..] {
            if distance(p, *c) < distance(p, best) {
                best = *c;
            }
        }
        xy.x = best[0];
        xy.y = best[1];
    }
    xy
}

fn cross(a: [f64; 2], b: [f64; 2]) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}

/// Whether `p` lies inside the gamut's triangle.
fn in_reach(p: [f64; 2], gamut: Gamut) -> bool {
    let [r, g, b] = gamut.corners();
    let v1 = [g[0] - r[0], g[1] - r[1]];
    let v2 = [b[0] - r[0], b[1] - r[1]];
    let q = [p[0] - r[0], p[1] - r[1]];
    let s = cross(q, v2) / cross(v1, v2);
    let t = cross(v1, q) / cross(v1, v2);
    s >= 0.0 && t >= 0.0 && s + t <= 1.0
}

/// The point on the line from `a` to `b` nearest to `p`.
fn closest_on(a: [f64; 2], b: [f64; 2], p: [f64; 2]) -> [f64; 2] {
    let ap = [p[0] - a[0], p[1] - a[1]];
    let ab = [b[0] - a[0], b[1] - a[1]];
    let ab2 = ab[0] * ab[0] + ab[1] * ab[1];
    let t = ((ap[0] * ab[0] + ap[1] * ab[1]) / ab2).clamp(0.0, 1.0);
    [a[0] + ab[0] * t, a[1] + ab[1] * t]
}

fn distance(a: [f64; 2], b: [f64; 2]) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-4
    }

    #[test]
    fn white_and_black() {
        let w = to_xy(Rgb::WHITE, Gamut::C);
        // The sum of each row of the matrix, normalised: about D65's white.
        assert!(near(w.x, 0.3227) && near(w.y, 0.3290), "{w:?}");
        assert!(near(w.bri, 1.0));
        assert_eq!(to_xy(Rgb::BLACK, Gamut::C), Xy::BLACK);
    }

    #[test]
    fn colours_out_of_reach_move_onto_the_triangle() {
        // Inside gamut "other" (the whole lower triangle) pure red stays where the
        // matrix puts it.
        let raw = to_xy(Rgb::new(255, 0, 0), Gamut::Other);
        assert!(near(raw.x, 0.664511 / (0.664511 + 0.283881 + 0.000088)));
        // That is outside gamut B, whose red corner is (0.675, 0.322): there it
        // moves onto the triangle's edge, at the same brightness.
        assert!(!in_reach([raw.x, raw.y], Gamut::B));
        let red = to_xy(Rgb::new(255, 0, 0), Gamut::B);
        assert!(near(red.bri, 1.0));
        let [r, g, b] = Gamut::B.corners();
        let on_edge = [
            closest_on(r, g, [red.x, red.y]),
            closest_on(b, r, [red.x, red.y]),
        ]
        .iter()
        .any(|c| distance(*c, [red.x, red.y]) < 1e-9);
        assert!(on_edge && !near(red.x, raw.x), "{red:?}");
    }

    #[test]
    fn gamut_types_are_read_as_the_bridge_names_them() {
        assert_eq!(Gamut::from_type("C"), Gamut::C);
        assert_eq!(Gamut::from_type("other"), Gamut::Other);
        assert_eq!(
            serde_json::from_str::<Gamut>("\"whatever\"").unwrap(),
            Gamut::Other
        );
    }

    proptest! {
        #[test]
        fn every_colour_lands_inside_its_gamut(r: u8, g: u8, b: u8, which in 0usize..4) {
            let gamut = [Gamut::A, Gamut::B, Gamut::C, Gamut::Other][which];
            let xy = to_xy(Rgb::new(r, g, b), gamut);
            prop_assert!(xy.x.is_finite() && xy.y.is_finite() && xy.bri.is_finite());
            prop_assert!((0.0..=1.0).contains(&xy.bri));
            if (r, g, b) != (0, 0, 0) {
                // On or inside the triangle, give or take rounding.
                let [rc, gc, bc] = gamut.corners();
                let inside = in_reach([xy.x, xy.y], gamut)
                    || [closest_on(rc, gc, [xy.x, xy.y]), closest_on(bc, rc, [xy.x, xy.y]), closest_on(gc, bc, [xy.x, xy.y])]
                        .iter()
                        .any(|c| distance(*c, [xy.x, xy.y]) < 1e-9);
                prop_assert!(inside, "{xy:?}");
            }
        }
    }
}
