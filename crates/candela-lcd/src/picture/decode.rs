//! Reading PNG, JPEG and GIF files within [`Limits`].

use super::{Limits, Picture, PictureError, Pixels, fit_size, gif_delay, quantize, scale};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::io::Cursor;
use std::num::NonZeroU64;
use std::time::Duration;

/// The kinds of picture files Candela reads and keeps.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    Png,
    Jpeg,
    Gif,
}

impl Format {
    /// The file name extension Candela keeps it under.
    pub fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpg",
            Self::Gif => "gif",
        }
    }

    /// Its media type, for HTTP.
    pub fn mime(self) -> &'static str {
        match self {
            Self::Png => "image/png",
            Self::Jpeg => "image/jpeg",
            Self::Gif => "image/gif",
        }
    }
}

/// The kind of a picture file, from its first bytes.
pub fn sniff(bytes: &[u8]) -> Option<Format> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some(Format::Png)
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some(Format::Jpeg)
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some(Format::Gif)
    } else {
        None
    }
}

/// Reads a PNG, JPEG or GIF, scaled down to what `limits` keeps: still pictures
/// to [`Limits::still_side`], animations to [`Limits::animation_side`] and within
/// [`Limits::animation_pixels`]. Files over the limits are refused before their
/// pixels are decoded.
pub fn decode(bytes: &[u8], limits: &Limits) -> Result<Picture, PictureError> {
    if bytes.len() > limits.max_bytes {
        return Err(PictureError::TooLarge(format!(
            "{}, at most {}",
            megabytes(bytes.len()),
            megabytes(limits.max_bytes)
        )));
    }
    let format = sniff(bytes).ok_or(PictureError::Unsupported)?;
    // The decoders check what they read, but a damaged file must never take the
    // service down.
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match format {
        Format::Png => png(bytes, limits),
        Format::Jpeg => jpeg(bytes, limits),
        Format::Gif => gif(bytes, limits),
    }))
    .unwrap_or_else(|_| Err(PictureError::Invalid("the decoder failed".into())))
}

fn megabytes(n: usize) -> String {
    let mb = n as f64 / f64::from(1 << 20);
    if mb.fract() == 0.0 { format!("{mb} MB") } else { format!("{mb:.1} MB") }
}

/// Refuses sizes over the limits.
fn check(w: u32, h: u32, max_pixels: u64, limits: &Limits) -> Result<(), PictureError> {
    if w == 0 || h == 0 {
        return Err(PictureError::Invalid("it has no pixels".into()));
    }
    if w.max(h) > limits.max_side {
        return Err(PictureError::TooLarge(format!("{w}×{h} pixels, at most {} on a side", limits.max_side)));
    }
    if u64::from(w) * u64::from(h) > max_pixels {
        let m = max_pixels as f64 / 1e6;
        let m = if m.fract() < 0.05 { format!("{m:.0}") } else { format!("{m:.1}") };
        return Err(PictureError::TooLarge(format!("{w}×{h} pixels, at most {m} million")));
    }
    Ok(())
}

/// A still picture from pixels of `channels` bytes each, scaled down to `side`
/// and turned the way EXIF `orientation` says (1 is as stored).
fn still(data: &[u8], channels: usize, w: u32, h: u32, side: u32, orientation: u16) -> Picture {
    let (tw, th) = fit_size(w, h, side, side);
    let rgba = if (tw, th) == (w, h) {
        scale::to_rgba(data, channels)
    } else {
        scale::resize(data, channels, w, h, tw, th)
    };
    let (rgba, tw, th) = orient(rgba, tw, th, orientation);
    Picture::from_parts(tw, th, vec![(Pixels::Rgba(rgba), Duration::ZERO)])
}

fn png(bytes: &[u8], limits: &Limits) -> Result<Picture, PictureError> {
    let bad = |e: png::DecodingError| match e {
        png::DecodingError::LimitsExceeded => PictureError::TooLarge("it needs too much memory".into()),
        e => PictureError::Invalid(e.to_string()),
    };
    let mut d = png::Decoder::new(Cursor::new(bytes));
    d.set_transformations(png::Transformations::normalize_to_color8());
    d.set_ignore_text_chunk(true);
    d.set_ignore_iccp_chunk(true);
    let info = d.read_header_info().map_err(bad)?;
    check(info.width, info.height, limits.max_pixels, limits)?;
    let mut reader = d.read_info().map_err(bad)?;
    let size = reader
        .output_buffer_size()
        .ok_or_else(|| PictureError::TooLarge("it needs too much memory".into()))?;
    let mut buf = vec![0u8; size];
    let out = reader.next_frame(&mut buf).map_err(bad)?;
    let channels = match out.color_type {
        png::ColorType::Grayscale => 1,
        png::ColorType::GrayscaleAlpha => 2,
        png::ColorType::Rgb => 3,
        png::ColorType::Rgba => 4,
        png::ColorType::Indexed => return Err(PictureError::Invalid("unexpected palette".into())),
    };
    let row = out.width as usize * channels;
    if out.bit_depth != png::BitDepth::Eight || out.line_size != row || buf.len() < row * out.height as usize {
        return Err(PictureError::Invalid("unexpected pixel layout".into()));
    }
    Ok(still(&buf, channels, out.width, out.height, limits.still_side, 1))
}

fn jpeg(bytes: &[u8], limits: &Limits) -> Result<Picture, PictureError> {
    let bad = |e: jpeg_decoder::Error| PictureError::Invalid(e.to_string());
    let mut d = jpeg_decoder::Decoder::new(bytes);
    d.read_info().map_err(bad)?;
    let info = d.info().ok_or_else(|| PictureError::Invalid("no picture in the file".into()))?;
    let (w, h) = (u32::from(info.width), u32::from(info.height));
    check(w, h, limits.max_pixels, limits)?;
    // Decode at the smallest of an eighth, a quarter, a half or the full size that
    // still covers the size kept: big photos then take a fraction of the memory.
    let (tw, th) = fit_size(w, h, limits.still_side, limits.still_side);
    if (tw, th) != (w, h) {
        let side = |v: u32| u16::try_from(v).unwrap_or(u16::MAX);
        d.scale(side(tw), side(th)).map_err(bad)?;
    }
    d.set_max_decoding_buffer_size(usize::try_from(limits.max_pixels * 4).unwrap_or(usize::MAX));
    let data = d.decode().map_err(bad)?;
    let info = d.info().ok_or_else(|| PictureError::Invalid("no picture in the file".into()))?;
    let (dw, dh) = (u32::from(info.width), u32::from(info.height));
    let orientation = d.exif_data().map_or(1, exif_orientation);
    let (data, channels): (Cow<[u8]>, usize) = match info.pixel_format {
        jpeg_decoder::PixelFormat::L8 => (Cow::Borrowed(&data), 1),
        jpeg_decoder::PixelFormat::L16 => (
            Cow::Owned(data.chunks_exact(2).map(|p| (u16::from_ne_bytes([p[0], p[1]]) >> 8) as u8).collect()),
            1,
        ),
        jpeg_decoder::PixelFormat::RGB24 => (Cow::Borrowed(&data), 3),
        jpeg_decoder::PixelFormat::CMYK32 => (Cow::Owned(cmyk_to_rgb(&data)), 3),
    };
    if data.len() < dw as usize * dh as usize * channels {
        return Err(PictureError::Invalid("the picture is cut short".into()));
    }
    Ok(still(&data, channels, dw, dh, limits.still_side, orientation))
}

/// CMYK as the JPEG decoder gives it (not inverted) to RGB.
fn cmyk_to_rgb(cmyk: &[u8]) -> Vec<u8> {
    cmyk.chunks_exact(4)
        .flat_map(|p| {
            let k = 255 - u16::from(p[3]);
            let ink = |c: u8| ((255 - u16::from(c)) * k / 255) as u8;
            [ink(p[0]), ink(p[1]), ink(p[2])]
        })
        .collect()
}

/// The orientation tag (1 to 8) of EXIF data that starts at its TIFF header; 1
/// (as stored) when there is none.
pub(super) fn exif_orientation(tiff: &[u8]) -> u16 {
    let le = match tiff.get(0..2) {
        Some(b"II") => true,
        Some(b"MM") => false,
        _ => return 1,
    };
    let u16_at = |o: usize| {
        tiff.get(o..o + 2)
            .map(|b| if le { u16::from_le_bytes([b[0], b[1]]) } else { u16::from_be_bytes([b[0], b[1]]) })
    };
    let u32_at = |o: usize| {
        tiff.get(o..o + 4).map(|b| {
            let b = [b[0], b[1], b[2], b[3]];
            if le { u32::from_le_bytes(b) } else { u32::from_be_bytes(b) }
        })
    };
    let Some(ifd) = u32_at(4).map(|o| o as usize) else {
        return 1;
    };
    let Some(count) = u16_at(ifd) else {
        return 1;
    };
    for i in 0..count as usize {
        let entry = ifd + 2 + i * 12;
        if u16_at(entry) == Some(0x0112) {
            return u16_at(entry + 8).filter(|o| (1..=8).contains(o)).unwrap_or(1);
        }
    }
    1
}

/// Turns RGBA pixels the way EXIF `orientation` says: 2 to 8 mirror and rotate,
/// anything else leaves them as they are.
pub(super) fn orient(rgba: Vec<u8>, w: u32, h: u32, orientation: u16) -> (Vec<u8>, u32, u32) {
    if !(2..=8).contains(&orientation) {
        return (rgba, w, h);
    }
    let (wu, hu) = (w as usize, h as usize);
    let (nw, nh) = if orientation >= 5 { (hu, wu) } else { (wu, hu) };
    let mut out = vec![0u8; rgba.len()];
    for y in 0..nh {
        for x in 0..nw {
            let (sx, sy) = match orientation {
                2 => (wu - 1 - x, y),
                3 => (wu - 1 - x, hu - 1 - y),
                4 => (x, hu - 1 - y),
                5 => (y, x),
                6 => (y, hu - 1 - x),
                7 => (wu - 1 - y, hu - 1 - x),
                _ => (wu - 1 - y, x),
            };
            let (s, d) = ((sy * wu + sx) * 4, (y * nw + x) * 4);
            out[d..d + 4].copy_from_slice(&rgba[s..s + 4]);
        }
    }
    (out, nw as u32, nh as u32)
}

fn gif(bytes: &[u8], limits: &Limits) -> Result<Picture, PictureError> {
    let bad = |e: gif::DecodingError| match e {
        gif::DecodingError::MemoryLimit | gif::DecodingError::OutOfMemory => {
            PictureError::TooLarge("it needs too much memory".into())
        }
        e => PictureError::Invalid(e.to_string()),
    };
    let options = || {
        let mut o = gif::DecodeOptions::new();
        o.set_color_output(gif::ColorOutput::RGBA);
        if let Some(n) = NonZeroU64::new(limits.max_gif_pixels.saturating_mul(4)) {
            o.set_memory_limit(gif::MemoryLimit::Bytes(n));
        }
        o
    };
    // First the size and the number of frames, without decoding them.
    let mut counting = options();
    counting.skip_frame_decoding(true);
    let mut d = counting.read_info(Cursor::new(bytes)).map_err(bad)?;
    let (w, h) = (u32::from(d.width()), u32::from(d.height()));
    check(w, h, limits.max_gif_pixels, limits)?;
    let mut frames = 0usize;
    while d.read_next_frame().map_err(bad)?.is_some() {
        frames += 1;
        if frames > limits.max_frames {
            return Err(PictureError::TooLarge(format!("more than {} frames", limits.max_frames)));
        }
    }
    if frames == 0 {
        return Err(PictureError::Invalid("it has no frames".into()));
    }
    // The size kept: within the side, and all frames together within the budget.
    let side = if frames == 1 { limits.still_side } else { limits.animation_side };
    let (mut tw, mut th) = fit_size(w, h, side, side);
    let total = frames as u64 * u64::from(tw) * u64::from(th);
    if frames > 1 && total > limits.animation_pixels {
        let s = (limits.animation_pixels as f64 / total as f64).sqrt();
        tw = ((f64::from(tw) * s).floor() as u32).max(1);
        th = ((f64::from(th) * s).floor() as u32).max(1);
    }
    // Then each frame drawn over the ones before, as browsers show them.
    let mut d = options().read_info(Cursor::new(bytes)).map_err(bad)?;
    let (wu, hu) = (w as usize, h as usize);
    let mut canvas = vec![0u8; wu * hu * 4];
    let mut out: Vec<(Pixels, Duration)> = Vec::with_capacity(frames);
    while out.len() < frames
        && let Some(f) = d.read_next_frame().map_err(bad)?
    {
        let saved = (f.dispose == gif::DisposalMethod::Previous).then(|| canvas.clone());
        let (left, top, fw, fh) = (f.left as usize, f.top as usize, f.width as usize, f.height as usize);
        for y in 0..fh.min(hu.saturating_sub(top)) {
            for x in 0..fw.min(wu.saturating_sub(left)) {
                let s = (y * fw + x) * 4;
                let Some(px) = f.buffer.get(s..s + 4) else {
                    break;
                };
                if px[3] != 0 {
                    let o = ((top + y) * wu + left + x) * 4;
                    canvas[o..o + 4].copy_from_slice(px);
                }
            }
        }
        let pixels = if (tw, th) == (w, h) {
            canvas.clone()
        } else {
            scale::resize(&canvas, 4, w, h, tw, th)
        };
        let pixels = if frames == 1 {
            Pixels::Rgba(pixels)
        } else {
            let (palette, indices) = quantize::index(&pixels);
            Pixels::Indexed { palette, indices }
        };
        out.push((pixels, gif_delay(f.delay)));
        match f.dispose {
            gif::DisposalMethod::Background => {
                for y in top.min(hu)..(top + fh).min(hu) {
                    let row = y * wu;
                    canvas[(row + left.min(wu)) * 4..(row + (left + fw).min(wu)) * 4].fill(0);
                }
            }
            gif::DisposalMethod::Previous => {
                if let Some(s) = saved {
                    canvas = s;
                }
            }
            _ => {}
        }
    }
    if out.is_empty() {
        return Err(PictureError::Invalid("it has no frames".into()));
    }
    Ok(Picture::from_parts(tw, th, out))
}

