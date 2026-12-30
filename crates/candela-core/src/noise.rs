//! Small, dependency-free noise and random helpers for effects.

fn hash3(x: i32, y: i32, z: i32) -> u32 {
    let mut h = (x as u32).wrapping_mul(0x8da6_b343)
        ^ (y as u32).wrapping_mul(0xd816_3841)
        ^ (z as u32).wrapping_mul(0xcb1a_b31f);
    h ^= h >> 13;
    h = h.wrapping_mul(0x5bd1_e995);
    h ^= h >> 15;
    h
}

/// A number from 0 up to 1 (not 1 itself) that belongs to these three: the same each time.
pub(crate) fn random3(x: i32, y: i32, z: i32) -> f32 {
    (hash3(x, y, z) >> 8) as f32 / 16_777_216.0
}

const GRADIENTS: [[f32; 3]; 12] = [
    [1.0, 1.0, 0.0],
    [-1.0, 1.0, 0.0],
    [1.0, -1.0, 0.0],
    [-1.0, -1.0, 0.0],
    [1.0, 0.0, 1.0],
    [-1.0, 0.0, 1.0],
    [1.0, 0.0, -1.0],
    [-1.0, 0.0, -1.0],
    [0.0, 1.0, 1.0],
    [0.0, -1.0, 1.0],
    [0.0, 1.0, -1.0],
    [0.0, -1.0, -1.0],
];

fn grad(h: u32, x: f32, y: f32, z: f32) -> f32 {
    let g = GRADIENTS[(h % 12) as usize];
    g[0] * x + g[1] * y + g[2] * z
}

fn fade(t: f32) -> f32 {
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Perlin-style gradient noise, roughly in -1..=1, smooth in all three axes.
pub fn noise3(x: f32, y: f32, z: f32) -> f32 {
    let (fx, fy, fz) = (x.floor(), y.floor(), z.floor());
    cell_noise([fx as i32, fy as i32, fz as i32], [x - fx, y - fy, z - fz])
}

/// [`noise3`] at coordinates too large for an `f32` to place precisely, such as an
/// effect's time after days of running: an `f32` near 250 000 moves in steps of
/// 1/64, coarser than a frame. Each coordinate is split into its lattice cell and
/// the offset inside it while still in `f64`. The lattice repeats every 2^32
/// cells (the hash works modulo 2^32), so cells wrap around instead of saturating.
/// For coordinates an `f32` holds exactly it gives what [`noise3`] gives.
pub fn noise3_f64(x: f64, y: f64, z: f64) -> f32 {
    let split = |v: f64| {
        let f = v.floor();
        ((f as i64) as i32, (v - f) as f32)
    };
    let ((xi, xf), (yi, yf), (zi, zf)) = (split(x), split(y), split(z));
    cell_noise([xi, yi, zi], [xf, yf, zf])
}

/// The noise in lattice cell `[xi, yi, zi]` at offset `[xf, yf, zf]` (each 0..1).
fn cell_noise([xi, yi, zi]: [i32; 3], [xf, yf, zf]: [f32; 3]) -> f32 {
    let (u, v, w) = (fade(xf), fade(yf), fade(zf));
    let c = |dx: i32, dy: i32, dz: i32| {
        grad(
            hash3(xi.wrapping_add(dx), yi.wrapping_add(dy), zi.wrapping_add(dz)),
            xf - dx as f32,
            yf - dy as f32,
            zf - dz as f32,
        )
    };
    let x00 = lerp(c(0, 0, 0), c(1, 0, 0), u);
    let x10 = lerp(c(0, 1, 0), c(1, 1, 0), u);
    let x01 = lerp(c(0, 0, 1), c(1, 0, 1), u);
    let x11 = lerp(c(0, 1, 1), c(1, 1, 1), u);
    lerp(lerp(x00, x10, v), lerp(x01, x11, v), w).clamp(-1.0, 1.0)
}

/// Fractal noise: `octaves` layers of [`noise3`], normalised to roughly -1..=1.
pub fn fbm3(x: f32, y: f32, z: f32, octaves: u32) -> f32 {
    let mut sum = 0.0;
    let mut amp = 0.5;
    let mut freq = 1.0;
    let mut norm = 0.0;
    for _ in 0..octaves.max(1) {
        sum += amp * noise3(x * freq, y * freq, z * freq);
        norm += amp;
        amp *= 0.5;
        freq *= 2.0;
    }
    sum / norm
}

/// [`fbm3`] with [`noise3_f64`]: for coordinates that grow with time.
pub fn fbm3_f64(x: f64, y: f64, z: f64, octaves: u32) -> f32 {
    let mut sum = 0.0;
    let mut amp = 0.5;
    let mut freq = 1.0;
    let mut norm = 0.0;
    for _ in 0..octaves.max(1) {
        sum += amp * noise3_f64(x * freq, y * freq, z * freq);
        norm += amp;
        amp *= 0.5;
        freq *= 2.0;
    }
    sum / norm
}

/// xorshift64* pseudo-random generator. Fast and good enough for visuals.
#[derive(Clone, Debug)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(seed.max(1))
    }

    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    /// Uniform in 0..1.
    pub fn next_f32(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 / (1u64 << 24) as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noise_is_bounded_and_continuous() {
        let mut prev = noise3(0.0, 0.0, 1.3);
        for i in 1..2000 {
            let x = i as f32 * 0.01;
            let n = noise3(x, x * 0.7, 1.3);
            assert!((-1.0..=1.0).contains(&n));
            assert!((n - prev).abs() < 0.1, "jump at {x}");
            prev = n;
        }
    }

    #[test]
    fn the_f64_noise_agrees_and_stays_precise() {
        for i in 0..500 {
            let (x, y, z) = (i as f32 * 0.37 - 40.0, i as f32 * 0.11, i as f32 * 1.7 - 300.0);
            assert_eq!(noise3_f64(x.into(), y.into(), z.into()), noise3(x, y, z));
            assert_eq!(fbm3_f64(x.into(), y.into(), z.into(), 3), fbm3(x, y, z, 3));
        }
        // Far out, small steps still move the noise smoothly: an f32 there could
        // only take steps of 1/16.
        let far = 1.0e6 + 0.3;
        let steps: Vec<f32> = (0..20).map(|k| noise3_f64(0.4, 0.6, far + k as f64 * 0.01)).collect();
        assert!(steps.windows(2).all(|w| w[0] != w[1] && (w[0] - w[1]).abs() < 0.05), "{steps:?}");
        // Cells wrap around instead of saturating, where the lattice repeats.
        let wrap = 4_294_967_296.0;
        assert_eq!(noise3_f64(0.25, 0.5, 7.75 + wrap), noise3_f64(0.25, 0.5, 7.75));
    }

    #[test]
    fn rng_is_uniform_enough() {
        let mut r = Rng::new(42);
        let mut buckets = [0u32; 10];
        for _ in 0..100_000 {
            let v = r.next_f32();
            assert!((0.0..1.0).contains(&v));
            buckets[(v * 10.0) as usize] += 1;
        }
        for b in buckets {
            assert!((9_000..11_000).contains(&b), "{buckets:?}");
        }
    }
}
