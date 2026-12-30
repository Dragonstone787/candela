//! PNG frames for screens that take at most so many bytes, such as the Lian Li OLED
//! Curve (1 MiB for 1080×2288). A frame goes out lossless when it fits, first plain and
//! fast, then with a PNG filter per row (gradients shrink to a tenth). Otherwise it is
//! simplified until it fits: pixels in 2×2 blocks with 64, then 32 levels per colour
//! channel, and at last 4×4 blocks. A photo at that size never fits losslessly but
//! does in 2×2 blocks; even pure noise fits at the last step (about 560 KB).
//!
//! Every step writes the same kind of file as [`super::encode_png_rgba`] (the first
//! step the very same bytes): RGBA, 8 bits per channel, no interlace. Only the pixels
//! and the row filters differ.

use super::png_chunk;
use crate::frame::Frame;
use candela_core::{DeviceError, DeviceResult};

/// One way of writing a frame. The steps go from lossless to coarsest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Step {
    /// Side of the square pixel blocks; 1 keeps every pixel.
    block: usize,
    /// Bits kept per colour channel; 8 keeps all.
    bits: u8,
    /// A PNG filter per row (smaller for pictures and gradients, slower).
    filters: bool,
    /// Deflate level, 1 (fastest) to 9.
    level: u8,
}

#[rustfmt::skip]
const STEPS: [Step; 5] = [
    Step { block: 1, bits: 8, filters: false, level: 1 },
    Step { block: 1, bits: 8, filters: true, level: 2 },
    Step { block: 2, bits: 6, filters: true, level: 3 },
    Step { block: 2, bits: 5, filters: true, level: 3 },
    Step { block: 4, bits: 6, filters: true, level: 3 },
];

/// After a step had to fall back, this many frames go by before the step above is
/// tried again: a steady picture isn't encoded twice per frame.
const RETRY_ABOVE_AFTER: u32 = 20;
/// The step above is tried only when a frame used at most a third of the limit.
const RAISE_HEADROOM: usize = 3;

/// A PNG encoder with a size limit. It remembers which step fit last time, so a
/// steady stream doesn't encode every frame several times.
#[derive(Clone, Debug)]
pub struct PngFitEncoder {
    limit: usize,
    start: usize,
    try_above: bool,
    cooldown: u32,
}

impl PngFitEncoder {
    /// An encoder for files of at most `limit` bytes.
    pub fn new(limit: usize) -> Self {
        Self {
            limit,
            start: 0,
            try_above: false,
            cooldown: 0,
        }
    }

    /// The step the last frame used: 0 is lossless, higher is coarser.
    pub fn step(&self) -> usize {
        self.start
    }

    /// Whether the last frame kept every pixel as it was.
    pub fn lossless(&self) -> bool {
        let s = STEPS[self.start];
        s.block == 1 && s.bits == 8
    }

    /// Encodes a frame as a PNG of at most the limit, losing as little as it can.
    pub fn encode(&mut self, frame: &Frame) -> DeviceResult<Vec<u8>> {
        let first = if self.try_above {
            self.start.saturating_sub(1)
        } else {
            self.start
        };
        self.try_above = false;
        let mut last = 0;
        for (i, step) in STEPS.iter().enumerate().skip(first) {
            let png = encode_step(frame, step);
            if png.len() > self.limit {
                last = png.len();
                continue;
            }
            if i > first {
                self.cooldown = RETRY_ABOVE_AFTER;
            } else if self.cooldown > 0 {
                self.cooldown -= 1;
            } else if i > 0 && png.len().saturating_mul(RAISE_HEADROOM) <= self.limit {
                self.try_above = true;
            }
            self.start = i;
            return Ok(png);
        }
        Err(DeviceError::Protocol(format!(
            "frame does not fit the screen's {}-byte limit even simplified ({last} bytes)",
            self.limit
        )))
    }
}

fn encode_step(frame: &Frame, step: &Step) -> Vec<u8> {
    #[cfg(test)]
    tests::ENCODES.with(|n| n.set(n.get() + 1));
    let (w, h) = (frame.width() as usize, frame.height() as usize);
    let simplified;
    let mut rgba = frame.rgba();
    if step.block > 1 || step.bits < 8 {
        simplified = simplify(rgba, w, h, step.block, step.bits);
        rgba = &simplified;
    }
    let raw = if step.filters {
        filter_rows(rgba, w, h)
    } else {
        let mut raw = Vec::with_capacity(h * (w * 4 + 1));
        for row in rgba.chunks_exact(w * 4) {
            raw.push(0); // Filter: none.
            raw.extend_from_slice(row);
        }
        raw
    };
    let idat = miniz_oxide::deflate::compress_to_vec_zlib(&raw, step.level.clamp(1, 9));
    let mut out = Vec::with_capacity(idat.len() + 64);
    out.extend_from_slice(b"\x89PNG\r\n\x1a\n");
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&(w as u32).to_be_bytes());
    ihdr.extend_from_slice(&(h as u32).to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    png_chunk(&mut out, b"IHDR", &ihdr);
    png_chunk(&mut out, b"IDAT", &idat);
    png_chunk(&mut out, b"IEND", &[]);
    out
}

/// Averages `block`×`block` squares into one colour each and keeps `bits` bits of
/// each colour channel (alpha keeps all of its bits).
fn simplify(rgba: &[u8], w: usize, h: usize, block: usize, bits: u8) -> Vec<u8> {
    let levels = (1u32 << bits) - 1;
    let lut: [u8; 256] = std::array::from_fn(|v| {
        let q = (v as u32 * levels + 127) / 255;
        ((q * 255 + levels / 2) / levels) as u8
    });
    let mut out = vec![0u8; rgba.len()];
    for by in (0..h).step_by(block) {
        let bh = block.min(h - by);
        for bx in (0..w).step_by(block) {
            let bw = block.min(w - bx);
            let mut sum = [0u32; 4];
            for y in by..by + bh {
                for px in rgba[(y * w + bx) * 4..][..bw * 4].chunks_exact(4) {
                    for c in 0..4 {
                        sum[c] += px[c] as u32;
                    }
                }
            }
            let n = (bw * bh) as u32;
            let avg = sum.map(|s| ((s + n / 2) / n) as u8);
            let px = [
                lut[avg[0] as usize],
                lut[avg[1] as usize],
                lut[avg[2] as usize],
                avg[3],
            ];
            for y in by..by + bh {
                for dst in out[(y * w + bx) * 4..][..bw * 4].chunks_exact_mut(4) {
                    dst.copy_from_slice(&px);
                }
            }
        }
    }
    out
}

/// The PNG filter bytes of an RGBA image: for each row the filter whose output has
/// the smallest sum of absolute values (libpng's rule).
fn filter_rows(rgba: &[u8], w: usize, h: usize) -> Vec<u8> {
    const BPP: usize = 4;
    let stride = w * BPP;
    let zero = vec![0u8; stride];
    let mut out = Vec::with_capacity(h * (stride + 1));
    let mut cand = vec![vec![0u8; stride]; 5];
    let cost = |r: &[u8]| -> u64 { r.iter().map(|&b| (b as i8).unsigned_abs() as u64).sum() };
    for y in 0..h {
        let row = &rgba[y * stride..][..stride];
        let up = if y > 0 {
            &rgba[(y - 1) * stride..][..stride]
        } else {
            &zero[..]
        };
        for i in 0..stride {
            let a = if i >= BPP { row[i - BPP] } else { 0 };
            let b = up[i];
            let c = if i >= BPP { up[i - BPP] } else { 0 };
            let x = row[i];
            cand[0][i] = x;
            cand[1][i] = x.wrapping_sub(a);
            cand[2][i] = x.wrapping_sub(b);
            cand[3][i] = x.wrapping_sub(((a as u16 + b as u16) / 2) as u8);
            cand[4][i] = x.wrapping_sub(paeth(a, b, c));
        }
        let best = (0..5).min_by_key(|&f| cost(&cand[f])).unwrap_or(0);
        out.push(best as u8);
        out.extend_from_slice(&cand[best]);
    }
    out
}

fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let p = a as i16 + b as i16 - c as i16;
    let (pa, pb, pc) = (
        (p - a as i16).abs(),
        (p - b as i16).abs(),
        (p - c as i16).abs(),
    );
    if pa <= pb && pa <= pc {
        a
    } else if pb <= pc {
        b
    } else {
        c
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::encode::encode_png_rgba;

    thread_local! {
        /// Steps encoded on this thread.
        pub(super) static ENCODES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    /// Decodes our own PNGs (one IDAT, RGBA 8-bit) back to RGBA.
    fn decode(png: &[u8]) -> (u32, u32, Vec<u8>) {
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        let w = u32::from_be_bytes(png[16..20].try_into().unwrap());
        let h = u32::from_be_bytes(png[20..24].try_into().unwrap());
        assert_eq!(&png[24..29], &[8, 6, 0, 0, 0], "RGBA, 8 bits, no interlace");
        let len = u32::from_be_bytes(png[33..37].try_into().unwrap()) as usize;
        assert_eq!(&png[37..41], b"IDAT");
        let raw = miniz_oxide::inflate::decompress_to_vec_zlib(&png[41..41 + len]).unwrap();
        let stride = w as usize * 4;
        assert_eq!(raw.len(), h as usize * (stride + 1));
        let mut out: Vec<u8> = Vec::with_capacity(h as usize * stride);
        for (y, line) in raw.chunks_exact(stride + 1).enumerate() {
            let start = y * stride;
            for i in 0..stride {
                let a = if i >= 4 { out[start + i - 4] } else { 0 };
                let b = if y > 0 { out[start - stride + i] } else { 0 };
                let c = if i >= 4 && y > 0 {
                    out[start - stride + i - 4]
                } else {
                    0
                };
                let pred = match line[0] {
                    0 => 0,
                    1 => a,
                    2 => b,
                    3 => ((a as u16 + b as u16) / 2) as u8,
                    4 => paeth(a, b, c),
                    f => panic!("filter {f}"),
                };
                out.push(line[1 + i].wrapping_add(pred));
            }
        }
        (w, h, out)
    }

    fn noise(w: u32, h: u32) -> Frame {
        let mut s = 0x9E37_79B9u32;
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        for _ in 0..w * h {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            rgba.extend_from_slice(&[s as u8, (s >> 8) as u8, (s >> 16) as u8, 255]);
        }
        Frame::from_rgba(w, h, rgba).unwrap()
    }

    #[test]
    fn every_step_decodes_to_the_picture_or_close_to_it() {
        let f = noise(67, 41); // Not a multiple of the block sizes.
        for step in &STEPS {
            let (w, h, px) = decode(&encode_step(&f, step));
            assert_eq!((w, h), (67, 41));
            if step.block == 1 && step.bits == 8 {
                assert_eq!(px, f.rgba(), "{step:?} is lossless");
            }
            // Each block is one colour, at most `bits` bits deep.
            let at = |x: usize, y: usize| &px[(y * 67 + x) * 4..][..4];
            for y in 0..41 {
                for x in 0..67 {
                    let (bx, by) = (x - x % step.block, y - y % step.block);
                    assert_eq!(at(x, y), at(bx, by), "{step:?} at {x},{y}");
                }
            }
            let levels: std::collections::BTreeSet<u8> = px.iter().copied().collect();
            assert!(
                levels.len() <= 1 << step.bits,
                "{step:?}: {} levels",
                levels.len()
            );
        }
        // Simplified colours stay close: a solid colour keeps its value within one level.
        let solid = Frame::solid(8, 8, [200, 100, 7]);
        let (_, _, px) = decode(&encode_step(&solid, &STEPS[STEPS.len() - 1]));
        for (got, want) in px[..3].iter().zip([200u8, 100, 7]) {
            assert!(got.abs_diff(want) <= 4, "{got} vs {want}");
        }
        assert_eq!(px[3], 255);
    }

    #[test]
    fn noise_fits_at_the_last_step() {
        // A sixteenth of the OLED Curve's frame and of its 1 MiB limit (the driver's
        // tests send a full-size one).
        let f = noise(270, 572);
        assert!(encode_png_rgba(&f, 1).len() > 65_536);
        let mut enc = PngFitEncoder::new(65_536);
        let png = enc.encode(&f).unwrap();
        assert!(
            png.len() <= 65_536 / 10 * 6,
            "with room to spare: {}",
            png.len()
        );
        assert_eq!(enc.step(), STEPS.len() - 1);
        assert_eq!(decode(&png).0, 270);
    }

    #[test]
    fn simple_frames_stay_lossless_and_the_encoder_climbs_back() {
        // A sixteenth of the OLED Curve's frame and of its limit.
        let mut enc = PngFitEncoder::new(65_536);
        let plain = Frame::solid(270, 572, [5, 10, 200]);
        assert_eq!(enc.encode(&plain).unwrap(), encode_png_rgba(&plain, 1));
        assert_eq!(enc.step(), 0);
        enc.encode(&noise(270, 572)).unwrap();
        assert_eq!(enc.step(), STEPS.len() - 1);
        // A plain frame again: after the wait it goes up one step per frame.
        let mut frames = 0;
        while enc.step() > 0 {
            enc.encode(&plain).unwrap();
            frames += 1;
            assert!(
                frames <= RETRY_ABOVE_AFTER as usize + STEPS.len(),
                "stuck at {}",
                enc.step()
            );
        }
        assert!(frames > RETRY_ABOVE_AFTER as usize, "{frames}");
        assert_eq!(enc.encode(&plain).unwrap(), encode_png_rgba(&plain, 1));
    }

    #[test]
    fn a_picture_that_needs_simplifying_is_encoded_about_once_per_frame() {
        let f = noise(108, 228);
        let s2 = encode_step(&f, &STEPS[2]).len();
        // Lossless doesn't fit; 2×2 blocks fit in a third of the limit, so the step
        // above is tried now and then.
        let limit = 3 * s2 + s2 / 4;
        assert!(encode_step(&f, &STEPS[1]).len() > limit);
        let mut enc = PngFitEncoder::new(limit);
        ENCODES.with(|n| n.set(0));
        enc.encode(&f).unwrap();
        assert_eq!((enc.step(), ENCODES.with(|n| n.get())), (2, 3));
        ENCODES.with(|n| n.set(0));
        for _ in 0..60 {
            assert!(enc.encode(&f).unwrap().len() <= limit);
            assert_eq!(enc.step(), 2);
        }
        let n = ENCODES.with(|n| n.get());
        assert!(
            n > 60 && n <= 60 + 60 / RETRY_ABOVE_AFTER as usize,
            "{n} encodes"
        );
    }

    #[test]
    fn a_limit_nothing_fits_is_an_error() {
        let mut enc = PngFitEncoder::new(100);
        assert!(enc.encode(&noise(64, 64)).is_err());
    }
}
