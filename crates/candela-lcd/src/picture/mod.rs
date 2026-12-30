//! Pictures for dashboards: still pictures and animated GIFs.
//!
//! - [`decode`] reads a PNG, JPEG or GIF within [`Limits`], so no file can make
//!   Candela use more memory than it allows. Animated GIFs are put together frame
//!   by frame as browsers show them, and photos are turned the way the camera held
//!   them.
//! - [`encode`] writes a picture as the file Candela keeps: a PNG, JPEG or GIF it
//!   encoded itself, never the bytes that were uploaded.
//! - [`Picture`] is what the [`Renderer`](crate::render::Renderer) draws: one frame,
//!   or an animation that loops at its own timing.
//!
//! Videos are not supported. Decoding H.264, VP9 or AV1 needs a large decoder
//! library or a helper process (ffmpeg), and Candela stays small. An animation is
//! only a list of frames with how long each shows ([`Picture::animation`]), so a
//! video decoder could feed the renderer the same way later.

mod decode;
mod encode;
mod quantize;
mod scale;

pub use decode::{Format, decode, sniff};
pub use encode::{Encoded, encode};

use serde::Serialize;
use std::borrow::Cow;
use std::time::Duration;

/// The name a dashboard uses for the cover of the song playing.
pub const ALBUM_ART: &str = "media.art";

/// What Candela reads and keeps.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Limits {
    /// The largest file read, in bytes.
    pub max_bytes: usize,
    /// The widest or tallest picture read.
    pub max_side: u32,
    /// The most pixels in a still picture read.
    pub max_pixels: u64,
    /// The most pixels in an animated GIF's frames.
    pub max_gif_pixels: u64,
    /// The most frames in an animation.
    pub max_frames: usize,
    /// Still pictures are kept at most this wide or tall.
    pub still_side: u32,
    /// Animations are kept at most this wide or tall...
    pub animation_side: u32,
    /// ...and with at most this many pixels in all their frames together. In
    /// memory each pixel takes a byte.
    pub animation_pixels: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_bytes: 16 << 20,
            max_side: 10_000,
            max_pixels: 32_000_000,
            max_gif_pixels: 2048 * 2048,
            max_frames: 1000,
            still_side: 2560,
            animation_side: 800,
            animation_pixels: 32 << 20,
        }
    }
}

/// Why a picture can't be used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PictureError {
    /// Not a PNG, JPEG or GIF.
    Unsupported,
    /// Bigger than the [`Limits`] allow; says by how much, in words.
    TooLarge(String),
    /// Damaged, or not what it claims to be.
    Invalid(String),
}

impl std::fmt::Display for PictureError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unsupported => write!(f, "not a PNG, JPEG or GIF picture"),
            Self::TooLarge(why) => write!(f, "the picture is too large: {why}"),
            Self::Invalid(why) => write!(f, "the picture can't be read: {why}"),
        }
    }
}

impl std::error::Error for PictureError {}

/// How long a GIF frame shows: its delay, or 100 ms when it says 0 or 10 ms, as
/// browsers do (such GIFs were made for them).
pub fn gif_delay(centiseconds: u16) -> Duration {
    if centiseconds <= 1 {
        Duration::from_millis(100)
    } else {
        Duration::from_millis(u64::from(centiseconds) * 10)
    }
}

/// One frame's pixels.
#[derive(Clone)]
pub(crate) enum Pixels {
    /// RGBA, straight alpha.
    Rgba(Vec<u8>),
    /// Indices into a palette of RGBA colours (straight alpha): a byte a pixel.
    Indexed { palette: Vec<[u8; 4]>, indices: Vec<u8> },
}

impl Pixels {
    fn memory(&self) -> usize {
        match self {
            Self::Rgba(p) => p.len(),
            Self::Indexed { palette, indices } => palette.len() * 4 + indices.len(),
        }
    }

    fn rgba(&self) -> Cow<'_, [u8]> {
        match self {
            Self::Rgba(p) => Cow::Borrowed(p),
            Self::Indexed { palette, indices } => {
                Cow::Owned(indices.iter().flat_map(|&i| palette.get(i as usize).copied().unwrap_or_default()).collect())
            }
        }
    }
}

/// A decoded picture: one still frame or an animation.
#[derive(Clone)]
pub struct Picture {
    width: u32,
    height: u32,
    frames: Vec<Pixels>,
    /// When each frame ends, counted from the start of the animation.
    ends: Vec<Duration>,
}

impl std::fmt::Debug for Picture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Picture({}x{}, {} frames)", self.width, self.height, self.frames.len())
    }
}

impl Picture {
    /// A still picture from RGBA pixels with straight alpha. `None` if the length
    /// doesn't match the size.
    pub fn still(width: u32, height: u32, rgba: Vec<u8>) -> Option<Self> {
        let ok = width > 0 && height > 0 && rgba.len() as u64 == u64::from(width) * u64::from(height) * 4;
        ok.then(|| Self::from_parts(width, height, vec![(Pixels::Rgba(rgba), Duration::ZERO)]))
    }

    /// A still picture from a frame (frames are opaque).
    pub fn from_frame(frame: &crate::Frame) -> Self {
        let mut rgba = frame.rgba().to_vec();
        for px in rgba.chunks_exact_mut(4) {
            px[3] = 255;
        }
        Self::from_parts(frame.width(), frame.height(), vec![(Pixels::Rgba(rgba), Duration::ZERO)])
    }

    /// An animation from frames of RGBA pixels (straight alpha) and how long each
    /// shows (at least 10 ms). `None` without frames or if a frame's length doesn't
    /// match the size.
    pub fn animation(width: u32, height: u32, frames: Vec<(Vec<u8>, Duration)>) -> Option<Self> {
        let len = u64::from(width) * u64::from(height) * 4;
        if frames.is_empty() || len == 0 || frames.iter().any(|f| f.0.len() as u64 != len) {
            return None;
        }
        let frames = frames
            .into_iter()
            .map(|(p, d)| (Pixels::Rgba(p), d.max(Duration::from_millis(10))))
            .collect();
        Some(Self::from_parts(width, height, frames))
    }

    pub(crate) fn from_parts(width: u32, height: u32, frames: Vec<(Pixels, Duration)>) -> Self {
        let mut end = Duration::ZERO;
        let mut ends = Vec::with_capacity(frames.len());
        let mut pixels = Vec::with_capacity(frames.len());
        for (p, d) in frames {
            end += d;
            ends.push(end);
            pixels.push(p);
        }
        Self {
            width,
            height,
            frames: pixels,
            ends,
        }
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn frame_count(&self) -> usize {
        self.frames.len()
    }

    /// Whether it has more than one frame.
    pub fn is_animated(&self) -> bool {
        self.frames.len() > 1
    }

    /// How long one loop of the animation takes (zero for a still picture).
    pub fn duration(&self) -> Duration {
        if self.is_animated() {
            self.ends.last().copied().unwrap_or_default()
        } else {
            Duration::ZERO
        }
    }

    /// How long frame `i` shows.
    pub fn delay(&self, i: usize) -> Duration {
        let start = if i == 0 { Duration::ZERO } else { self.ends[i - 1] };
        self.ends.get(i).map_or(Duration::ZERO, |e| e.saturating_sub(start))
    }

    /// The bytes its pixels take in memory.
    pub fn memory(&self) -> usize {
        self.frames.iter().map(Pixels::memory).sum()
    }

    /// Whether any pixel is not fully opaque.
    pub fn has_alpha(&self) -> bool {
        self.frames.iter().any(|f| match f {
            Pixels::Rgba(p) => p.chunks_exact(4).any(|px| px[3] < 255),
            Pixels::Indexed { palette, indices } => {
                let clear: Vec<u8> = (0..palette.len()).filter(|&i| palette[i][3] < 255).map(|i| i as u8).collect();
                !clear.is_empty() && indices.iter().any(|i| clear.contains(i))
            }
        })
    }

    /// Where `t` falls in the loop.
    fn position(&self, t: Duration) -> Duration {
        let total = self.duration().as_nanos();
        if total == 0 {
            return Duration::ZERO;
        }
        let pos = t.as_nanos() % total;
        Duration::from_nanos(pos as u64)
    }

    /// The frame shown `t` after the animation started (it loops).
    pub fn frame_at(&self, t: Duration) -> usize {
        if !self.is_animated() {
            return 0;
        }
        let pos = self.position(t);
        self.ends.partition_point(|e| *e <= pos).min(self.frames.len() - 1)
    }

    /// When after `t` the next frame shows; `None` for a still picture.
    pub fn next_change(&self, t: Duration) -> Option<Duration> {
        if !self.is_animated() {
            return None;
        }
        let pos = self.position(t);
        let end = self.ends[self.frame_at(t)];
        Some(t + end.saturating_sub(pos))
    }

    /// Frame `i` as RGBA with straight alpha.
    pub fn frame_rgba(&self, i: usize) -> Cow<'_, [u8]> {
        self.frames[i.min(self.frames.len() - 1)].rgba()
    }

    /// Frame `i` as a palette of at most 256 RGBA colours and an index a pixel
    /// (colours are picked when there are more).
    pub(crate) fn frame_indexed(&self, i: usize) -> (Cow<'_, [[u8; 4]]>, Cow<'_, [u8]>) {
        match &self.frames[i.min(self.frames.len() - 1)] {
            Pixels::Indexed { palette, indices } => (Cow::Borrowed(palette), Cow::Borrowed(indices)),
            Pixels::Rgba(p) => {
                let (palette, indices) = quantize::index(p);
                (Cow::Owned(palette), Cow::Owned(indices))
            }
        }
    }

    /// Writes frame `i` into `out` as premultiplied RGBA, what tiny-skia draws.
    pub(crate) fn write_premultiplied(&self, i: usize, out: &mut [u8]) {
        let pre = |c: [u8; 4]| -> [u8; 4] {
            let a = u16::from(c[3]);
            let m = |v: u8| ((u16::from(v) * a + 127) / 255) as u8;
            [m(c[0]), m(c[1]), m(c[2]), c[3]]
        };
        match &self.frames[i.min(self.frames.len() - 1)] {
            Pixels::Rgba(p) => {
                for (o, px) in out.chunks_exact_mut(4).zip(p.chunks_exact(4)) {
                    o.copy_from_slice(&pre([px[0], px[1], px[2], px[3]]));
                }
            }
            Pixels::Indexed { palette, indices } => {
                let palette: Vec<[u8; 4]> = palette.iter().map(|&c| pre(c)).collect();
                for (o, &i) in out.chunks_exact_mut(4).zip(indices) {
                    o.copy_from_slice(&palette.get(i as usize).copied().unwrap_or_default());
                }
            }
        }
    }

    /// The picture scaled to `width`×`height` by area averaging; clear pixels don't
    /// darken the edges. The frames of a scaled animation are kept as RGBA.
    pub fn resized(&self, width: u32, height: u32) -> Picture {
        let (width, height) = (width.max(1), height.max(1));
        if (width, height) == (self.width, self.height) {
            return self.clone();
        }
        let frames = (0..self.frames.len())
            .map(|i| {
                let src = self.frame_rgba(i);
                let px = scale::resize(&src, 4, self.width, self.height, width, height);
                (Pixels::Rgba(px), self.delay(i))
            })
            .collect();
        Self::from_parts(width, height, frames)
    }

    /// Scaled down (never up), keeping its shape, so it fits in `max_w`×`max_h`.
    pub fn fit_within(&self, max_w: u32, max_h: u32) -> Picture {
        let (w, h) = fit_size(self.width, self.height, max_w, max_h);
        self.resized(w, h)
    }
}

/// `w`×`h` scaled down (never up), keeping its shape, so it fits in
/// `max_w`×`max_h`; at least a pixel on each side.
pub fn fit_size(w: u32, h: u32, max_w: u32, max_h: u32) -> (u32, u32) {
    if w <= max_w && h <= max_h {
        return (w, h);
    }
    let s = (f64::from(max_w) / f64::from(w)).min(f64::from(max_h) / f64::from(h));
    let side = |v: u32| ((f64::from(v) * s).round() as u32).max(1);
    (side(w).min(max_w.max(1)), side(h).min(max_h.max(1)))
}

#[cfg(test)]
mod tests;
