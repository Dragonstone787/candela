//! Turns raw captured images into small [`ScreenFrame`]s: decode to linear light,
//! undo display rotation, average down to the grid, tone map HDR, find black bars.

use crate::letterbox::LetterboxDetector;
use crate::tonemap::{ToneMap, f16_to_f32, srgb_lut, srgb10_lut};
use candela_core::ScreenFrame;
use std::sync::Arc;

/// How the desktop image sits inside the captured surface. DXGI hands out
/// surfaces in the display's unrotated scan-out orientation; for a monitor turned
/// to portrait the desktop is rotated within it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) enum Rotation {
    #[default]
    Identity,
    /// `DXGI_MODE_ROTATION_ROTATE90` (Windows "Portrait").
    Rotate90,
    /// `DXGI_MODE_ROTATION_ROTATE180` ("Landscape (flipped)").
    Rotate180,
    /// `DXGI_MODE_ROTATION_ROTATE270` ("Portrait (flipped)").
    Rotate270,
}

impl Rotation {
    /// Desktop size for a surface of `w` x `h`.
    pub(crate) fn desktop_size(self, w: usize, h: usize) -> (usize, usize) {
        match self {
            Rotation::Identity | Rotation::Rotate180 => (w, h),
            Rotation::Rotate90 | Rotation::Rotate270 => (h, w),
        }
    }

    /// The surface pixel that shows desktop pixel `(x, y)`; `dw` x `dh` is the
    /// desktop size.
    pub(crate) fn source(self, x: usize, y: usize, dw: usize, dh: usize) -> (usize, usize) {
        match self {
            Rotation::Identity => (x, y),
            Rotation::Rotate90 => (y, dw - 1 - x),
            Rotation::Rotate180 => (dw - 1 - x, dh - 1 - y),
            Rotation::Rotate270 => (dh - 1 - y, x),
        }
    }
}

/// Pixel data of a captured image, rows tightly packed.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum RawPixels {
    /// 8-bit BGRA, sRGB-encoded (SDR desktops).
    Bgra8(Vec<u8>),
    /// 10-bit RGB and 2-bit alpha in one word each, red in the low bits,
    /// sRGB-encoded (a fullscreen game's 10-bit picture on an SDR monitor).
    #[cfg_attr(not(windows), allow(dead_code))]
    Rgb10a2(Vec<u32>),
    /// Half-float RGBA, linear scRGB where 1.0 is 80 nits (HDR desktops).
    Rgba16f(Vec<u16>),
}

/// An image as a capture backend delivers it: already small (a GPU mip level,
/// roughly 64 to 128 pixels wide), but still in the capture's format.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct RawFrame {
    pub width: u32,
    pub height: u32,
    pub pixels: RawPixels,
    pub rotation: Rotation,
    /// scRGB value of the display's SDR white level (HDR only).
    pub sdr_white: f32,
}

/// The grid size for a `w` x `h` picture: `long` cells on the long side, the short
/// side by aspect ratio, never larger than the picture itself.
pub(crate) fn grid_size(w: usize, h: usize, long: u16) -> (u16, u16) {
    let (w, h) = (w.max(1), h.max(1));
    let long = usize::from(long.max(1));
    let (gw, gh) = if w >= h {
        let gw = long.min(w);
        (gw, ((h * gw + w / 2) / w).clamp(1, h))
    } else {
        let gh = long.min(h);
        (((w * gh + h / 2) / h).clamp(1, w), gh)
    };
    (gw as u16, gh as u16)
}

/// The smallest mip level of a `w` x `h` texture that still has at least `target`
/// pixels on its long side (level 0 if the texture is that small already).
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn mip_level(w: u32, h: u32, target: u32) -> u32 {
    let long = w.max(h);
    let mut level = 0;
    while level < 16 && (long >> (level + 1)) >= target.max(1) {
        level += 1;
    }
    level
}

/// For each of `dst` output cells, the first source index and the weights of the
/// source cells it covers (area-weighted box filter, weights sum to 1).
fn box_weights(src: usize, dst: usize) -> Vec<(usize, Vec<f32>)> {
    let scale = src as f64 / dst as f64;
    (0..dst)
        .map(|j| {
            let (a, b) = (j as f64 * scale, (j + 1) as f64 * scale);
            let first = a.floor() as usize;
            let last = (b.ceil() as usize).min(src);
            let weights = (first..last)
                .map(|i| ((b.min((i + 1) as f64) - a.max(i as f64)) / scale) as f32)
                .collect();
            (first, weights)
        })
        .collect()
}

/// Area-weighted downscale of a `sw` x `sh` image to `dw` x `dh` (both smaller or
/// equal), separable: rows first, then columns.
fn downscale(src: &[[f32; 3]], sw: usize, sh: usize, dw: usize, dh: usize) -> Vec<[f32; 3]> {
    let wx = box_weights(sw, dw);
    let wy = box_weights(sh, dh);
    let mut rows = vec![[0.0f32; 3]; dw * sh];
    for y in 0..sh {
        let line = &src[y * sw..(y + 1) * sw];
        for (x, (first, weights)) in wx.iter().enumerate() {
            let mut acc = [0.0f32; 3];
            for (p, w) in line[*first..].iter().zip(weights) {
                for c in 0..3 {
                    acc[c] += p[c] * w;
                }
            }
            rows[y * dw + x] = acc;
        }
    }
    let mut out = vec![[0.0f32; 3]; dw * dh];
    for (y, (first, weights)) in wy.iter().enumerate() {
        for (k, w) in weights.iter().enumerate() {
            let line = &rows[(first + k) * dw..(first + k + 1) * dw];
            for (o, p) in out[y * dw..(y + 1) * dw].iter_mut().zip(line) {
                for c in 0..3 {
                    o[c] += p[c] * w;
                }
            }
        }
    }
    out
}

/// Builds [`ScreenFrame`]s for one monitor; keeps the letterbox state between
/// frames.
pub(crate) struct Processor {
    screen: u32,
    /// The monitors connected when the capture session opened (their ids).
    monitors: Option<Arc<[String]>>,
    seq: u64,
    long_side: u16,
    letterbox: LetterboxDetector,
}

impl Processor {
    pub(crate) fn new(screen: u32, long_side: u16) -> Self {
        Self {
            screen,
            monitors: None,
            seq: 0,
            long_side,
            letterbox: LetterboxDetector::new(),
        }
    }

    /// Frames from now on show monitor `screen` of `monitors`. Another monitor
    /// starts the letterbox detection over.
    pub(crate) fn set_monitor(&mut self, screen: u32, monitors: Option<Arc<[String]>>) {
        let id =
            |m: &Option<Arc<[String]>>, i: u32| m.as_ref().and_then(|m| m.get(i as usize).cloned());
        if screen != self.screen || id(&monitors, screen) != id(&self.monitors, self.screen) {
            self.letterbox = LetterboxDetector::new();
        }
        self.screen = screen;
        self.monitors = monitors;
    }

    /// Converts one captured image taken at `t` seconds (any monotonic clock).
    pub(crate) fn process(&mut self, raw: &RawFrame, t: f64) -> ScreenFrame {
        let (sw, sh) = (raw.width.max(1) as usize, raw.height.max(1) as usize);
        let n = sw * sh;
        // Decode to linear light. HDR stays in scRGB until after averaging.
        let mut linear: Vec<[f32; 3]> = match &raw.pixels {
            RawPixels::Bgra8(bytes) => {
                let lut = srgb_lut();
                bytes
                    .chunks_exact(4)
                    .take(n)
                    .map(|p| [lut[p[2] as usize], lut[p[1] as usize], lut[p[0] as usize]])
                    .collect()
            }
            RawPixels::Rgb10a2(words) => {
                let lut = srgb10_lut();
                let channel = |w: u32, shift: u32| lut[((w >> shift) & 0x3ff) as usize];
                words
                    .iter()
                    .take(n)
                    .map(|&w| [channel(w, 0), channel(w, 10), channel(w, 20)])
                    .collect()
            }
            RawPixels::Rgba16f(halves) => halves
                .chunks_exact(4)
                .take(n)
                .map(|p| [f16_to_f32(p[0]), f16_to_f32(p[1]), f16_to_f32(p[2])])
                .map(|c| c.map(|v| if v.is_finite() { v.max(0.0) } else { 0.0 }))
                .collect(),
        };
        linear.resize(n, [0.0; 3]);

        let (dw, dh) = raw.rotation.desktop_size(sw, sh);
        if raw.rotation != Rotation::Identity {
            let mut turned = Vec::with_capacity(n);
            for y in 0..dh {
                for x in 0..dw {
                    let (sx, sy) = raw.rotation.source(x, y, dw, dh);
                    turned.push(linear[sy * sw + sx]);
                }
            }
            linear = turned;
        }

        let (gw, gh) = grid_size(dw, dh, self.long_side);
        let mut cells = if (usize::from(gw), usize::from(gh)) == (dw, dh) {
            linear
        } else {
            downscale(&linear, dw, dh, usize::from(gw), usize::from(gh))
        };
        if let RawPixels::Rgba16f(_) = raw.pixels {
            let tone = ToneMap::new(raw.sdr_white);
            for c in &mut cells {
                *c = tone.apply(*c);
            }
        }

        self.seq += 1;
        let mut frame = ScreenFrame::new(self.screen, self.seq, gw, gh, cells);
        if let Some(ids) = &self.monitors {
            frame = frame.with_monitors(Arc::clone(ids));
        }
        let content = self.letterbox.update(&frame, t);
        frame.with_content(content)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tonemap::f32_to_f16;
    use candela_core::CellRect;

    fn bgra(w: u32, h: u32, f: impl Fn(u32, u32) -> [u8; 3]) -> RawFrame {
        let mut bytes = Vec::new();
        for y in 0..h {
            for x in 0..w {
                let [r, g, b] = f(x, y);
                bytes.extend_from_slice(&[b, g, r, 255]);
            }
        }
        RawFrame {
            width: w,
            height: h,
            pixels: RawPixels::Bgra8(bytes),
            rotation: Rotation::Identity,
            sdr_white: 1.0,
        }
    }

    #[test]
    fn grid_and_mip_sizes() {
        assert_eq!(grid_size(3840, 2160, 64), (64, 36));
        assert_eq!(grid_size(120, 67, 64), (64, 36));
        assert_eq!(grid_size(3440, 1440, 64), (64, 27));
        assert_eq!(grid_size(1080, 1920, 64), (36, 64));
        assert_eq!(grid_size(40, 10, 64), (40, 10), "never upscales");
        assert_eq!(grid_size(0, 0, 64), (1, 1));
        assert_eq!(mip_level(3840, 2160, 64), 5, "120 x 67");
        assert_eq!(mip_level(2560, 1440, 64), 5, "80 x 45");
        assert_eq!(mip_level(1920, 1080, 64), 4, "120 x 67");
        assert_eq!(mip_level(1080, 1920, 64), 4);
        assert_eq!(mip_level(64, 36, 64), 0);
        assert_eq!(mip_level(100, 50, 64), 0);
    }

    #[test]
    fn rotations_map_the_desktop_corners() {
        // A 4 x 2 surface; the desktop's top-left corner must come from:
        let (sw, sh) = (4, 2);
        for (rot, top_left, top_right) in [
            (Rotation::Identity, (0, 0), (3, 0)),
            (Rotation::Rotate90, (0, 1), (0, 0)),
            (Rotation::Rotate180, (3, 1), (0, 1)),
            (Rotation::Rotate270, (3, 0), (3, 1)),
        ] {
            let (dw, dh) = rot.desktop_size(sw, sh);
            assert_eq!(rot.source(0, 0, dw, dh), top_left, "{rot:?}");
            assert_eq!(rot.source(dw - 1, 0, dw, dh), top_right, "{rot:?}");
            // Every surface pixel is used exactly once.
            let mut seen = vec![false; sw * sh];
            for y in 0..dh {
                for x in 0..dw {
                    let (sx, sy) = rot.source(x, y, dw, dh);
                    assert!(!std::mem::replace(&mut seen[sy * sw + sx], true));
                }
            }
        }
    }

    #[test]
    fn rotated_capture_shows_the_desktop_upright() {
        // Portrait desktop 2 x 4 (top half red, bottom half blue) inside a 4 x 2
        // surface as DXGI delivers it for ROTATE90.
        let mut raw = bgra(4, 2, |x, _| if x < 2 { [255, 0, 0] } else { [0, 0, 255] });
        raw.rotation = Rotation::Rotate90;
        let f = Processor::new(0, 64).process(&raw, 0.0);
        assert_eq!((f.width(), f.height()), (2, 4));
        assert_eq!(f.pixel(0, 0), [1.0, 0.0, 0.0]);
        assert_eq!(f.pixel(1, 3), [0.0, 0.0, 1.0]);
    }

    #[test]
    fn downscale_averages_in_linear_light() {
        // Black and white columns average to linear 0.5 (sRGB ~188), not sRGB 128.
        let raw = bgra(128, 72, |x, _| if x % 2 == 0 { [0; 3] } else { [255; 3] });
        let f = Processor::new(3, 64).process(&raw, 0.0);
        assert_eq!((f.width(), f.height(), f.screen()), (64, 36, 3));
        for p in f.pixels() {
            assert!((p[0] - 0.5).abs() < 1e-4, "{p:?}");
        }
        // Weights cover every source cell once.
        for (src, dst) in [(120, 64), (67, 36), (10, 3), (64, 64)] {
            let total: f32 = box_weights(src, dst).iter().flat_map(|(_, w)| w).sum();
            assert!((total - dst as f32).abs() < 1e-3, "{src} -> {dst}: {total}");
        }
    }

    #[test]
    fn hdr_frames_are_tone_mapped() {
        // scRGB with SDR white at 2.5 (200 nits): a 1000-nit white highlight on the
        // left half, SDR white on the right.
        let (w, h) = (16u32, 8u32);
        let mut halves = Vec::new();
        for _ in 0..h {
            for x in 0..w {
                let v = if x < 8 { 12.5 } else { 2.5 };
                halves.extend([v, v, v, 1.0].map(f32_to_f16));
            }
        }
        let raw = RawFrame {
            width: w,
            height: h,
            pixels: RawPixels::Rgba16f(halves),
            rotation: Rotation::Identity,
            sdr_white: 2.5,
        };
        let f = Processor::new(0, 64).process(&raw, 0.0);
        let (hi, white) = (f.pixel(0, 0)[0], f.pixel(15, 0)[0]);
        assert!(hi <= 1.0 && hi > 0.99, "highlight rolls off below 1: {hi}");
        assert!(
            white > 0.9 && white < hi,
            "SDR white stays near white: {white}"
        );
    }

    #[test]
    fn frames_get_sequence_numbers_and_bars() {
        let mut p = Processor::new(0, 64);
        let movie = bgra(128, 72, |_, y| {
            if !(9..63).contains(&y) {
                [0; 3]
            } else {
                [200, 100, 50]
            }
        });
        let mut last = None;
        for i in 0..90 {
            last = Some(p.process(&movie, i as f64 / 30.0));
        }
        let f = last.unwrap();
        assert_eq!(f.seq(), 90);
        // 9 of 72 rows are 4.5 of 36 cells: the half-dark cell rows count as bar.
        assert_eq!(f.content(), CellRect::new(0, 5, 64, 31));
        assert!(!f.is_black());
        let black = p.process(&bgra(128, 72, |_, _| [0; 3]), 4.0);
        assert!(black.is_black());
        assert_eq!(
            black.content(),
            CellRect::new(0, 5, 64, 31),
            "kept through black"
        );
    }

    #[test]
    fn frames_name_their_monitor_and_another_monitor_starts_the_bars_over() {
        let mut p = Processor::new(0, 64);
        let ids: Arc<[String]> = ["a", "b"].map(String::from).to_vec().into();
        p.set_monitor(1, Some(Arc::clone(&ids)));
        let movie = bgra(128, 72, |_, y| {
            if (9..63).contains(&y) {
                [200, 100, 50]
            } else {
                [0; 3]
            }
        });
        let mut f = p.process(&movie, 0.0);
        for i in 1..90 {
            f = p.process(&movie, i as f64 / 30.0);
        }
        assert_eq!((f.screen(), f.monitor_id()), (1, Some("b")));
        assert_eq!(f.content().y0, 5, "bars found");
        // The same monitor again (a reopened capture) keeps them.
        p.set_monitor(1, Some(Arc::clone(&ids)));
        assert_eq!(p.process(&movie, 3.1).content().y0, 5);
        // Another monitor starts over.
        p.set_monitor(0, Some(ids));
        let f = p.process(&movie, 3.2);
        assert_eq!((f.monitor_id(), f.content().y0), (Some("a"), 0));
    }

    #[test]
    fn ten_bit_pictures_decode_like_eight_bit_ones() {
        // Each 10-bit value is the 8-bit one times 1023 / 255, so both decode
        // to the same linear light.
        let rgb = [(255u32, 128u32, 0u32), (0, 64, 200), (17, 17, 17)];
        let words = rgb
            .iter()
            .map(|&(r, g, b)| {
                let ten = |v: u32| v * 1023 / 255;
                ten(r) | (ten(g) << 10) | (ten(b) << 20) | (3 << 30)
            })
            .collect();
        let ten = RawFrame {
            width: 3,
            height: 1,
            pixels: RawPixels::Rgb10a2(words),
            rotation: Rotation::Identity,
            sdr_white: 1.0,
        };
        let eight = bgra(3, 1, |x, _| {
            let (r, g, b) = rgb[x as usize];
            [r as u8, g as u8, b as u8]
        });
        let (a, b) = (
            Processor::new(0, 64).process(&ten, 0.0),
            Processor::new(0, 64).process(&eight, 0.0),
        );
        for x in 0..3 {
            let (p, q) = (a.pixel(x, 0), b.pixel(x, 0));
            for c in 0..3 {
                assert!((p[c] - q[c]).abs() < 2e-3, "{x}: {p:?} vs {q:?}");
            }
        }
        assert_eq!(a.pixel(0, 0)[0], 1.0, "full red");
        assert_eq!(a.pixel(0, 0)[2], 0.0, "no blue");
    }

    #[test]
    fn short_buffers_are_padded() {
        let raw = RawFrame {
            width: 4,
            height: 4,
            pixels: RawPixels::Bgra8(vec![255; 8]),
            rotation: Rotation::Identity,
            sdr_white: 1.0,
        };
        let f = Processor::new(0, 64).process(&raw, 0.0);
        assert_eq!(f.pixel(1, 0), [1.0; 3]);
        assert_eq!(f.pixel(3, 3), [0.0; 3]);
    }
}
