//! Frames: the images the host sends to LCD screens.

use candela_core::color::{linear_to_srgb, srgb_to_linear};
use serde::{Deserialize, Serialize};

/// An image in 8-bit RGBA, row by row, top row first. Alpha is ignored: screens are
/// opaque. RGBA rather than RGB because that is what the renderer produces, and
/// both encoders take it directly.
#[derive(Clone, PartialEq, Eq)]
pub struct Frame {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

impl std::fmt::Debug for Frame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Frame({}x{})", self.width, self.height)
    }
}

/// How an image is fitted into a frame of another size.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fit {
    /// Fill the frame, cropping the overflow (centred).
    #[default]
    Cover,
    /// Show the whole image, with black bars.
    Contain,
    /// Stretch to the frame size, ignoring the aspect ratio.
    Stretch,
}

impl Frame {
    /// A frame filled with one colour.
    pub fn solid(width: u32, height: u32, rgb: [u8; 3]) -> Self {
        let mut rgba = Vec::with_capacity(width as usize * height as usize * 4);
        for _ in 0..width as usize * height as usize {
            rgba.extend_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
        }
        Self {
            width,
            height,
            rgba,
        }
    }

    /// Wraps RGBA pixels. Returns `None` if the length does not match the size.
    pub fn from_rgba(width: u32, height: u32, rgba: Vec<u8>) -> Option<Self> {
        (rgba.len() == width as usize * height as usize * 4 && width > 0 && height > 0).then_some(
            Self {
                width,
                height,
                rgba,
            },
        )
    }

    /// Converts RGB pixels. Returns `None` if the length does not match the size.
    pub fn from_rgb(width: u32, height: u32, rgb: &[u8]) -> Option<Self> {
        if rgb.len() != width as usize * height as usize * 3 || width == 0 || height == 0 {
            return None;
        }
        let mut rgba = Vec::with_capacity(rgb.len() / 3 * 4);
        for px in rgb.chunks_exact(3) {
            rgba.extend_from_slice(&[px[0], px[1], px[2], 255]);
        }
        Some(Self {
            width,
            height,
            rgba,
        })
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    /// The RGBA bytes.
    pub fn rgba(&self) -> &[u8] {
        &self.rgba
    }

    pub fn into_rgba(self) -> Vec<u8> {
        self.rgba
    }

    /// The colour at `(x, y)` as `[r, g, b]`.
    pub fn pixel(&self, x: u32, y: u32) -> Option<[u8; 3]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let i = (y as usize * self.width as usize + x as usize) * 4;
        Some([self.rgba[i], self.rgba[i + 1], self.rgba[i + 2]])
    }

    /// Rotates clockwise by `degrees` (0, 90, 180 or 270; other values are rounded
    /// down to a quarter turn).
    pub fn rotated(&self, degrees: u16) -> Frame {
        let quarter = (degrees / 90) % 4;
        if quarter == 0 {
            return self.clone();
        }
        let (w, h) = (self.width as usize, self.height as usize);
        let (nw, nh) = if quarter == 2 { (w, h) } else { (h, w) };
        let mut out = vec![0u8; self.rgba.len()];
        for y in 0..h {
            for x in 0..w {
                let (nx, ny) = match quarter {
                    1 => (h - 1 - y, x),
                    2 => (w - 1 - x, h - 1 - y),
                    _ => (y, w - 1 - x),
                };
                let src = (y * w + x) * 4;
                let dst = (ny * nw + nx) * 4;
                out[dst..dst + 4].copy_from_slice(&self.rgba[src..src + 4]);
            }
        }
        Frame {
            width: nw as u32,
            height: nh as u32,
            rgba: out,
        }
    }

    /// Moved `dx` pixels right and `dy` down, the edge it leaves filled with the
    /// pixels at that edge (against burn-in: a few pixels, which nobody sees).
    pub fn moved(&self, dx: i32, dy: i32) -> Frame {
        if (dx, dy) == (0, 0) {
            return self.clone();
        }
        let (w, h) = (self.width as i64, self.height as i64);
        let mut rgba = vec![0u8; self.rgba.len()];
        for y in 0..h {
            let sy = (y - i64::from(dy)).clamp(0, h - 1);
            for x in 0..w {
                let sx = (x - i64::from(dx)).clamp(0, w - 1);
                let (src, dst) = (((sy * w + sx) * 4) as usize, ((y * w + x) * 4) as usize);
                rgba[dst..dst + 4].copy_from_slice(&self.rgba[src..src + 4]);
            }
        }
        Frame {
            width: self.width,
            height: self.height,
            rgba,
        }
    }

    /// At `percent` of its brightness, as a backlight dims: every pixel's light
    /// scaled (in linear light, not in sRGB values, which would darken mid tones
    /// more than bright ones). 0 is black, 100 or more unchanged. For screens whose
    /// backlight Candela leaves alone.
    pub fn dimmed(&self, percent: u8) -> Frame {
        let percent = percent.min(100);
        if percent == 100 {
            return self.clone();
        }
        let scale = f32::from(percent) / 100.0;
        let table: [u8; 256] = std::array::from_fn(|v| {
            let light = srgb_to_linear(v as f32 / 255.0) * scale;
            (linear_to_srgb(light) * 255.0).round().clamp(0.0, 255.0) as u8
        });
        let mut rgba = self.rgba.clone();
        for px in rgba.chunks_exact_mut(4) {
            for c in &mut px[..3] {
                *c = table[usize::from(*c)];
            }
        }
        Frame {
            width: self.width,
            height: self.height,
            rgba,
        }
    }

    /// Scales to `width`×`height` with area averaging (sharp when shrinking, smooth
    /// when enlarging).
    pub fn resized(&self, width: u32, height: u32, fit: Fit) -> Frame {
        let (sw, sh) = (self.width as f64, self.height as f64);
        let (tw, th) = (width as f64, height as f64);
        if self.width == width && self.height == height {
            return self.clone();
        }
        match fit {
            Fit::Stretch => self.resample(0.0, 0.0, sw, sh, width, height),
            Fit::Cover => {
                let scale = (tw / sw).max(th / sh);
                let (cw, ch) = (tw / scale, th / scale);
                self.resample((sw - cw) / 2.0, (sh - ch) / 2.0, cw, ch, width, height)
            }
            Fit::Contain => {
                let scale = (tw / sw).min(th / sh);
                let fw = ((sw * scale).round() as u32).clamp(1, width);
                let fh = ((sh * scale).round() as u32).clamp(1, height);
                let inner = self.resample(0.0, 0.0, sw, sh, fw, fh);
                let mut out = Frame::solid(width, height, [0, 0, 0]);
                let (ox, oy) = ((width - fw) / 2, (height - fh) / 2);
                for y in 0..fh {
                    let src = (y * fw) as usize * 4;
                    let dst = (((oy + y) * width + ox) as usize) * 4;
                    out.rgba[dst..dst + fw as usize * 4]
                        .copy_from_slice(&inner.rgba[src..src + fw as usize * 4]);
                }
                out
            }
        }
    }

    /// Resamples the source rectangle `(x0, y0, cw, ch)` to `width`×`height`,
    /// separably: rows first, then columns.
    fn resample(&self, x0: f64, y0: f64, cw: f64, ch: f64, width: u32, height: u32) -> Frame {
        let xs = weights(x0, cw, self.width, width);
        let ys = weights(y0, ch, self.height, height);
        let sw = self.width as usize;
        // Horizontal pass: every source row to `width` columns, kept as f32 RGB.
        let mut tmp = vec![0f32; self.height as usize * width as usize * 3];
        for y in 0..self.height as usize {
            let row = &self.rgba[y * sw * 4..(y + 1) * sw * 4];
            for (x, taps) in xs.iter().enumerate() {
                let mut acc = [0f32; 3];
                for &(sx, w) in taps {
                    let p = &row[sx * 4..sx * 4 + 3];
                    acc[0] += p[0] as f32 * w;
                    acc[1] += p[1] as f32 * w;
                    acc[2] += p[2] as f32 * w;
                }
                tmp[(y * width as usize + x) * 3..][..3].copy_from_slice(&acc);
            }
        }
        let mut out = vec![0u8; width as usize * height as usize * 4];
        for (y, taps) in ys.iter().enumerate() {
            for x in 0..width as usize {
                let mut acc = [0f32; 3];
                for &(sy, w) in taps {
                    let p = &tmp[(sy * width as usize + x) * 3..][..3];
                    acc[0] += p[0] * w;
                    acc[1] += p[1] * w;
                    acc[2] += p[2] * w;
                }
                let o = (y * width as usize + x) * 4;
                out[o] = acc[0].round().clamp(0.0, 255.0) as u8;
                out[o + 1] = acc[1].round().clamp(0.0, 255.0) as u8;
                out[o + 2] = acc[2].round().clamp(0.0, 255.0) as u8;
                out[o + 3] = 255;
            }
        }
        Frame {
            width,
            height,
            rgba: out,
        }
    }
}

/// Filter taps `(source index, weight)` for each of `n` output samples covering the
/// source span `start..start + len` of a line `src_len` long. A triangle filter whose
/// support grows with the reduction ratio, so shrinking averages every source pixel.
pub(crate) fn weights(start: f64, len: f64, src_len: u32, n: u32) -> Vec<Vec<(usize, f32)>> {
    let scale = len / n as f64;
    let support = scale.max(1.0);
    (0..n)
        .map(|i| {
            let center = start + (i as f64 + 0.5) * scale - 0.5;
            let lo = (center - support).floor().max(0.0) as i64;
            let hi = (center + support).ceil().min(src_len as f64 - 1.0) as i64;
            let mut taps: Vec<(usize, f32)> = (lo..=hi)
                .filter_map(|s| {
                    let w = 1.0 - ((s as f64 - center) / support).abs();
                    (w > 0.0).then_some((s as usize, w as f32))
                })
                .collect();
            if taps.is_empty() {
                let s = center.round().clamp(0.0, src_len as f64 - 1.0) as usize;
                taps.push((s, 1.0));
            }
            let sum: f32 = taps.iter().map(|t| t.1).sum();
            for t in &mut taps {
                t.1 /= sum;
            }
            taps
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_moved_frame_keeps_its_size_and_fills_the_edge_it_leaves() {
        let f = quadrants(8, 6);
        let m = f.moved(2, -1);
        assert_eq!((m.width(), m.height()), (8, 6));
        // What was at (1, 3) is now at (3, 2).
        assert_eq!(m.pixel(3, 2), f.pixel(1, 3));
        // The left edge repeats the first column, the bottom the last row.
        assert_eq!(m.pixel(0, 0), f.pixel(0, 1));
        assert_eq!(m.pixel(7, 5), f.pixel(5, 5));
        assert!(f.moved(0, 0) == f);
    }

    fn quadrants(w: u32, h: u32) -> Frame {
        let mut rgba = Vec::new();
        for y in 0..h {
            for x in 0..w {
                let c = match (x < w / 2, y < h / 2) {
                    (true, true) => [255, 0, 0],
                    (false, true) => [0, 255, 0],
                    (true, false) => [0, 0, 255],
                    (false, false) => [255, 255, 255],
                };
                rgba.extend_from_slice(&[c[0], c[1], c[2], 255]);
            }
        }
        Frame::from_rgba(w, h, rgba).unwrap()
    }

    #[test]
    fn constructors_check_sizes() {
        assert!(Frame::from_rgba(2, 2, vec![0; 15]).is_none());
        assert!(Frame::from_rgb(2, 2, &[0; 12]).is_some());
        assert_eq!(Frame::solid(3, 2, [1, 2, 3]).pixel(2, 1), Some([1, 2, 3]));
        assert_eq!(Frame::solid(3, 2, [1, 2, 3]).pixel(3, 1), None);
    }

    #[test]
    fn rotation_moves_corners_clockwise() {
        let f = quadrants(4, 2);
        let r = f.rotated(90);
        assert_eq!((r.width(), r.height()), (2, 4));
        // Top-left red moves to the top-right.
        assert_eq!(r.pixel(1, 0), Some([255, 0, 0]));
        assert_eq!(r.pixel(0, 0), Some([0, 0, 255]));
        let r2 = f.rotated(180);
        assert_eq!(r2.pixel(3, 1), Some([255, 0, 0]));
        let r3 = f.rotated(270);
        assert_eq!(r3.pixel(0, 3), Some([255, 0, 0]));
        assert_eq!(f.rotated(360), f);
    }

    #[test]
    fn dimming_scales_the_light_and_keeps_the_rest() {
        let f = quadrants(4, 4);
        assert_eq!(f.dimmed(100), f);
        assert_eq!(f.dimmed(150), f);
        let black = f.dimmed(0);
        assert!((0..4).all(|y| (0..4).all(|x| black.pixel(x, y) == Some([0, 0, 0]))));
        assert!(black.rgba().chunks_exact(4).all(|px| px[3] == 255));
        // Half the light of white is sRGB 188, not 128.
        let half = Frame::solid(2, 2, [255, 255, 255]).dimmed(50);
        assert_eq!(half.pixel(1, 1), Some([188, 188, 188]));
        assert_eq!((half.width(), half.height()), (2, 2));
        // Red stays red, only darker.
        assert_eq!(f.dimmed(50).pixel(0, 0), Some([188, 0, 0]));
        // Darker with every step down.
        let grey = Frame::solid(1, 1, [200, 200, 200]);
        let steps: Vec<u8> = [100, 80, 60, 40, 20, 0]
            .iter()
            .map(|&p| grey.dimmed(p).pixel(0, 0).unwrap()[0])
            .collect();
        assert!(steps.windows(2).all(|w| w[0] > w[1]), "{steps:?}");
    }

    #[test]
    fn resize_keeps_regions_and_fits() {
        let f = quadrants(64, 64);
        let s = f.resized(16, 16, Fit::Stretch);
        assert_eq!(s.pixel(2, 2), Some([255, 0, 0]));
        assert_eq!(s.pixel(13, 13), Some([255, 255, 255]));
        // Cover into a tall frame crops the sides: the centre column splits colours.
        let c = f.resized(8, 16, Fit::Cover);
        assert_eq!(c.pixel(1, 2), Some([255, 0, 0]));
        assert_eq!(c.pixel(6, 2), Some([0, 255, 0]));
        // Contain into a tall frame adds black bars above and below.
        let k = f.resized(8, 16, Fit::Contain);
        assert_eq!(k.pixel(4, 0), Some([0, 0, 0]));
        assert_eq!(k.pixel(1, 5), Some([255, 0, 0]));
        // Enlarging works too.
        let up = quadrants(4, 4).resized(40, 40, Fit::Stretch);
        assert_eq!(up.pixel(2, 2), Some([255, 0, 0]));
        assert_eq!(up.pixel(37, 37), Some([255, 255, 255]));
    }
}
