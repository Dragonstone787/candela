//! Colours for panels that take 16 bits a pixel (five bits of red, six of green, five
//! of blue). Cutting the low bits off turns a dark gradient into broad stripes and
//! tints a grey, so each pixel is dithered by its place on the panel: an 8×8 ordered
//! pattern adds less than one step before the cut. The pattern depends on nothing but
//! the place, so a still picture stays the same from frame to frame and the serial
//! panels' partial updates still find what changed. A colour whose low bits are
//! already zero comes out exactly as it was cut before.

/// The 8×8 ordered (Bayer) pattern, 0 to 63.
const BAYER: [[u8; 8]; 8] = [
    [0, 32, 8, 40, 2, 34, 10, 42],
    [48, 16, 56, 24, 50, 18, 58, 26],
    [12, 44, 4, 36, 14, 46, 6, 38],
    [60, 28, 52, 20, 62, 30, 54, 22],
    [3, 35, 11, 43, 1, 33, 9, 41],
    [51, 19, 59, 27, 49, 17, 57, 25],
    [15, 47, 7, 39, 13, 45, 5, 37],
    [63, 31, 55, 23, 61, 29, 53, 21],
];

/// `v` cut to its upper `8 - drop` bits after adding `d` (less than one step).
fn cut(v: u8, d: u16, drop: u32) -> u16 {
    ((u16::from(v) + d) >> drop).min((1 << (8 - drop)) - 1)
}

/// The colour `[r, g, b]` as RGB565 at pixel (`x`, `y`) of the panel; the last step
/// after turning and dimming.
pub fn rgb565_at([r, g, b]: [u8; 3], x: usize, y: usize) -> u16 {
    let t = u16::from(BAYER[y & 7][x & 7]);
    // Steps of 8 for red and blue, of 4 for green.
    let (d5, d6) = (t >> 3, t >> 4);
    (cut(r, d5, 3) << 11) | (cut(g, d6, 2) << 5) | cut(b, d5, 3)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the panels showed before: the low bits cut off.
    fn cut_off([r, g, b]: [u8; 3]) -> u16 {
        (u16::from(r >> 3) << 11) | (u16::from(g >> 2) << 5) | u16::from(b >> 3)
    }

    #[test]
    fn colours_without_low_bits_and_the_extremes_stay_exact() {
        for c in [[0, 0, 0], [255, 255, 255], [255, 0, 0], [0, 252, 0], [8, 16, 248], [0x40, 0x80, 0xc0]] {
            for (x, y) in [(0, 0), (3, 5), (7, 7), (100, 37)] {
                assert_eq!(rgb565_at(c, x, y), cut_off(c), "{c:?} at {x},{y}");
            }
        }
    }

    #[test]
    fn a_dark_level_keeps_its_brightness_on_average_and_its_grey() {
        // 20 lies between 16 and 24 for red and blue, at 20 for green: cut off it
        // would show as 16 and 20, a green tint.
        let (mut r, mut g, mut b) = (0.0, 0.0, 0.0);
        for y in 0..8 {
            for x in 0..8 {
                let v = rgb565_at([20, 20, 20], x, y);
                r += f64::from(v >> 11) * 8.0;
                g += f64::from((v >> 5) & 63) * 4.0;
                b += f64::from(v & 31) * 8.0;
            }
        }
        let (r, g, b) = (r / 64.0, g / 64.0, b / 64.0);
        assert!((r - 20.0).abs() < 0.6 && (g - 20.0).abs() < 0.6 && (b - 20.0).abs() < 0.6, "{r} {g} {b}");
    }

    #[test]
    fn the_pattern_depends_only_on_the_place() {
        let c = [37, 91, 150];
        assert_eq!(rgb565_at(c, 2, 3), rgb565_at(c, 10, 11));
        assert_ne!(rgb565_at(c, 0, 0), rgb565_at(c, 0, 7));
    }
}
