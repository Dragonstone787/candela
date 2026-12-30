//! The colours of a song's cover, for lighting in them (`candela_core::album`): up to
//! four hues that take up most of it, each as LEDs show it best.

use crate::themes::accent::for_leds;
use crate::themes::colour::{Rgba, from_oklch, oklch};
use candela_core::Rgb;

/// How many colours a cover gives at most.
const MOST: usize = 4;
/// The hue wheel in this many parts.
const PARTS: usize = 36;
/// Two colours of a cover are this many parts (30°) apart at least: red and orange, blue
/// and cyan are two.
const APART: usize = 3;
/// A hue counts from this share of the strongest one's weight on.
const SHARE: f64 = 0.12;
/// Pixels with less chroma than this (OKLCH) are grey: they have no hue.
const GREY: f64 = 0.045;
/// A cover with less colour than this (the mean of its pixels' weights) is black and
/// white: it lights in white.
const COLOURLESS: f64 = 0.004;

/// The colours of a picture (RGBA, any size: a small one does), the one there is most
/// of first; white for a black and white one, none for an empty one.
pub fn colours(rgba: &[u8]) -> Vec<Rgb> {
    // How much of each hue there is, and its lightness and chroma, weighted.
    let mut hues = [[0.0f64; 3]; PARTS];
    let mut seen = 0usize;
    for p in rgba.chunks_exact(4).filter(|p| p[3] > 127) {
        seen += 1;
        let [r, g, b] = [p[0], p[1], p[2]].map(|v| f64::from(v) / 255.0);
        let [l, c, h] = oklch(Rgba { r, g, b, a: 1.0 });
        if c < GREY {
            continue;
        }
        // Strong colours count for more than pale ones, and dark ones hardly.
        let weight = c * l;
        let part = &mut hues[((h / 360.0 * PARTS as f64) as usize).min(PARTS - 1)];
        part[0] += weight;
        part[1] += weight * l;
        part[2] += weight * c;
    }
    if seen == 0 {
        return Vec::new();
    }
    let around = |i: usize, f: &dyn Fn(&[f64; 3]) -> f64| -> f64 {
        [PARTS - 1, 0, 1].iter().map(|d| f(&hues[(i + d) % PARTS])).sum()
    };
    let weights: Vec<f64> = (0..PARTS).map(|i| around(i, &|h| h[0])).collect();
    if hues.iter().map(|h| h[0]).sum::<f64>() < COLOURLESS * seen as f64 {
        return vec![Rgb::WHITE];
    }
    let mut order: Vec<usize> = (0..PARTS).collect();
    order.sort_by(|&a, &b| weights[b].total_cmp(&weights[a]));
    let mut picked: Vec<usize> = Vec::new();
    for i in order {
        let apart = |&j: &usize| {
            let d = i.abs_diff(j);
            d.min(PARTS - d) >= APART
        };
        if picked.len() < MOST && weights[i] >= SHARE * weights[picked.first().copied().unwrap_or(i)] && picked.iter().all(apart) {
            picked.push(i);
        }
    }
    let colour = |&i: &usize| {
        let w = weights[i];
        let hue = [-1.0, 0.0, 1.0]
            .iter()
            .map(|d| (i as f64 + 0.5 + d) * hues[(i as i64 + *d as i64).rem_euclid(PARTS as i64) as usize][0])
            .sum::<f64>()
            / w;
        for_leds(from_oklch(
            around(i, &|h| h[1]) / w,
            around(i, &|h| h[2]) / w,
            (hue / PARTS as f64 * 360.0).rem_euclid(360.0),
        ))
    };
    picked.iter().map(colour).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A picture of `(colour, pixels)`.
    fn of(parts: &[([u8; 3], usize)]) -> Vec<u8> {
        parts.iter().flat_map(|&([r, g, b], n)| std::iter::repeat_n([r, g, b, 255], n)).flatten().collect()
    }

    /// The colour's hue in degrees, about.
    fn hue(c: Rgb) -> i64 {
        oklch(Rgba { r: f64::from(c.r) / 255.0, g: f64::from(c.g) / 255.0, b: f64::from(c.b) / 255.0, a: 1.0 })[2] as i64
    }

    #[test]
    fn the_colours_there_is_most_of_come_first_and_bright() {
        // A dark blue cover with an orange title and a speck of green.
        let c = colours(&of(&[([20, 40, 110], 9000), ([230, 120, 30], 1500), ([40, 200, 60], 20), ([15, 15, 15], 4000)]));
        assert_eq!(c.len(), 2, "{c:?}");
        assert!((255..285).contains(&hue(c[0])), "blue: {c:?}");
        assert!((40..75).contains(&hue(c[1])), "orange: {c:?}");
        for c in c {
            assert_eq!(c.r.max(c.g).max(c.b), 255, "as bright as an LED goes");
        }
    }

    #[test]
    fn black_and_white_lights_in_white_and_shades_are_one_colour() {
        assert_eq!(colours(&of(&[([240, 240, 240], 500), ([12, 12, 12], 700)])), [Rgb::WHITE]);
        assert_eq!(colours(&of(&[([90, 20, 20], 500), ([200, 40, 40], 300), ([250, 90, 90], 100)])).len(), 1);
        assert!(colours(&[]).is_empty());
        assert!(colours(&[255, 0, 0, 0]).is_empty(), "nothing to see");
    }

    #[test]
    fn a_red_at_the_start_of_the_wheel_is_one_colour() {
        // Reds on both sides of hue 0.
        let c = colours(&of(&[([220, 20, 90], 500), ([225, 20, 110], 500)]));
        assert_eq!(c.len(), 1, "{c:?}");
        assert!(hue(c[0]) < 25 || hue(c[0]) > 340, "{c:?} {}", hue(c[0]));
    }

    #[test]
    fn a_blend_gives_more_than_its_middle() {
        // Orange into purple: the most of it is the red between them.
        let blend: Vec<_> = (0..100)
            .map(|i| {
                let t = i as f32 / 99.0;
                ([(255.0, 120.0), (138.0, 28.0), (76.0, 92.0)].map(|(a, b): (f32, f32)| (a + (b - a) * t) as u8), 50 - i32::abs(i - 50) as usize / 2)
            })
            .collect();
        assert!(colours(&of(&blend)).len() >= 2, "{:?}", colours(&of(&blend)));
    }

    #[test]
    fn many_colours_are_four_at_most() {
        let all: Vec<_> = [[255, 0, 0], [255, 200, 0], [0, 200, 0], [0, 200, 255], [0, 0, 255], [255, 0, 255]].map(|c| (c, 400)).to_vec();
        assert_eq!(colours(&of(&all)).len(), MOST);
    }
}
