//! Small pieces the motions share: colours mixed in 8-bit sRGB, as the lights take them,
//! numbers that look like chance and always come out the same, and shapes in time.
//! `web/js/lib/animation.js` has the same pieces; both must stay alike to the bit where
//! they can (the shared fixture checks them).

use crate::Rgb;
use std::f32::consts::TAU;

pub const fn rgb(r: u8, g: u8, b: u8) -> Rgb {
    Rgb { r, g, b }
}

pub const WHITE: Rgb = rgb(255, 255, 255);
pub const BLACK: Rgb = rgb(0, 0, 0);

/// `a` to `b`, `k` of the way.
pub fn blend(a: Rgb, b: Rgb, k: f32) -> Rgb {
    let k = k.clamp(0.0, 1.0);
    let m = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * k).round() as u8;
    rgb(m(a.r, b.r), m(a.g, b.g), m(a.b, b.b))
}

pub fn scaled(c: Rgb, k: f32) -> Rgb {
    blend(BLACK, c, k)
}

/// A number from 0 to 1 that looks like chance and is always the same for `n`.
pub fn noise(n: u32) -> f32 {
    let mut h = n.wrapping_mul(0x9E37_79B9) ^ 0x5bd1_e995;
    h ^= h >> 15;
    h = h.wrapping_mul(0x85EB_CA6B);
    h ^= h >> 13;
    (h & 0xffff) as f32 / 65535.0
}

/// A light's own brightness, 0 to 1, going softly from one to the next about `pace`
/// times a second.
pub fn grain(seed: u32, t: f32, pace: f32) -> f32 {
    let at = t * pace + noise(seed ^ 0x51) * 8.0;
    let (step, k) = (at.floor(), at.fract());
    let one = |step: f32| noise(seed.wrapping_mul(31).wrapping_add((step as u32).wrapping_mul(131)));
    let k = k * k * (3.0 - 2.0 * k);
    one(step) * (1.0 - k) + one(step + 1.0) * k
}

/// Comes until `there`, stays until `goes` and is over at `over`, 0 to 1.
pub fn held(t: f32, there: f32, goes: f32, over: f32) -> f32 {
    (t / there).min(1.0) * (1.0 - (t - goes) / (over - goes)).clamp(0.0, 1.0)
}

/// How much there is `t` seconds after the first beat began of the one at `at`.
pub fn beat(t: f32, at: f32) -> f32 {
    ((1.0 - ((t % 1.2) - at).abs() / 0.24) * 1.7).clamp(0.0, 1.0)
}

/// Unsteady for a moment, then all there.
pub fn flicker(t: f32) -> f32 {
    if t < 0.75 { 0.35 + 0.35 * (TAU * t * 2.0).sin().abs() } else { 1.0 }
}

/// The last light: dark, white, and slowly down to grey.
pub fn dying(t: f32) -> Rgb {
    let k = if t < 0.6 { 0.0 } else { ((t - 0.6) / 0.3).min(1.0) - 0.62 * ((t - 1.3) / 1.6).clamp(0.0, 1.0) };
    scaled(WHITE, k)
}

/// White, then its colour: something struck there.
pub fn struck(c: Rgb, t: f32) -> Rgb {
    blend(WHITE, c, (t - 0.15) / 0.25)
}

/// How much of a band of half width `half` there is `away` from its middle: all of it
/// in its hard core, less and less over the soft part at its edge (`softness` of the
/// half width, 0 to 1).
pub fn band(away: f32, half: f32, softness: f32) -> f32 {
    let soft = half * softness;
    if soft <= 1e-4 {
        return if away <= half { 1.0 } else { 0.0 };
    }
    ((half - away) / soft).clamp(0.0, 1.0)
}

/// 0 at the ends of a turn, 1 in its middle, in a straight line.
pub fn triangle(k: f32) -> f32 {
    1.0 - (2.0 * k.rem_euclid(1.0) - 1.0).abs()
}

/// A number cut to the whole numbers below it, the way Rust's `as u32` does: nothing
/// below 0, and not a number gives 0.
pub fn whole(k: f32) -> u32 {
    k as u32
}

/// The colours a motion draws with: at least one, and at least as many as it uses (the
/// last one goes on where fewer were given).
#[derive(Clone, Copy, Debug)]
pub struct Colors<'a>(pub &'a [Rgb]);

impl Colors<'_> {
    /// How many there are: never fewer than one.
    pub fn count(&self) -> usize {
        self.0.len().max(1)
    }

    /// The `i`th, or the last one where there are fewer.
    pub fn get(&self, i: usize) -> Rgb {
        self.0.get(i.min(self.0.len().saturating_sub(1))).copied().unwrap_or(BLACK)
    }

    pub fn last(&self) -> Rgb {
        self.0.last().copied().unwrap_or(BLACK)
    }

    /// The colour `k` of the way (0 to 1) through all of them.
    pub fn mix(&self, k: f32) -> Rgb {
        let n = self.count();
        if n == 1 {
            return self.get(0);
        }
        let k = k.clamp(0.0, 1.0) * (n - 1) as f32;
        let i = (k as usize).min(n - 2);
        blend(self.get(i), self.get(i + 1), k - i as f32)
    }

    /// The colour `k` of the way through all of them and back to the first, over and
    /// over.
    pub fn turn(&self, k: f32) -> Rgb {
        let n = self.count();
        let k = k.rem_euclid(1.0) * n as f32;
        let i = (k as usize).min(n - 1);
        blend(self.get(i), self.get((i + 1) % n), k - i as f32)
    }
}
