//! Writing pictures as the files Candela keeps.

use super::{Format, Picture, PictureError};
use std::borrow::Cow;

/// A picture encoded for keeping.
#[derive(Clone, Debug)]
pub struct Encoded {
    pub format: Format,
    pub bytes: Vec<u8>,
}

/// Encodes `picture` as the file Candela keeps: an animation as a GIF that loops,
/// a still picture as a JPEG when it came from one and has no clear parts (a
/// photo), otherwise as a PNG.
pub fn encode(picture: &Picture, source: Format) -> Result<Encoded, PictureError> {
    let (format, bytes) = if picture.is_animated() {
        (Format::Gif, gif(picture)?)
    } else if source == Format::Jpeg && !picture.has_alpha() {
        (Format::Jpeg, jpeg(picture)?)
    } else {
        (Format::Png, png(picture)?)
    };
    Ok(Encoded { format, bytes })
}

fn failed(e: impl std::fmt::Display) -> PictureError {
    PictureError::Invalid(format!("encoding failed: {e}"))
}

fn jpeg(p: &Picture) -> Result<Vec<u8>, PictureError> {
    let frame = crate::Frame::from_rgba(p.width(), p.height(), p.frame_rgba(0).into_owned())
        .ok_or_else(|| failed("size"))?;
    crate::encode::encode_jpeg(&frame, 90, crate::encode::Subsampling::S420, false).map_err(failed)
}

fn png(p: &Picture) -> Result<Vec<u8>, PictureError> {
    let rgba = p.frame_rgba(0);
    let alpha = p.has_alpha();
    let data: Cow<[u8]> = if alpha {
        rgba
    } else {
        Cow::Owned(rgba.chunks_exact(4).flat_map(|c| [c[0], c[1], c[2]]).collect())
    };
    let mut out = Vec::new();
    let mut e = png::Encoder::new(&mut out, p.width(), p.height());
    e.set_color(if alpha { png::ColorType::Rgba } else { png::ColorType::Rgb });
    e.set_depth(png::BitDepth::Eight);
    e.set_compression(png::Compression::Balanced);
    let mut w = e.write_header().map_err(failed)?;
    w.write_image_data(&data).map_err(failed)?;
    w.finish().map_err(failed)?;
    Ok(out)
}

fn gif(p: &Picture) -> Result<Vec<u8>, PictureError> {
    let side = |v: u32| u16::try_from(v).map_err(|_| PictureError::TooLarge(format!("{v} pixels on a side")));
    let (w, h) = (side(p.width())?, side(p.height())?);
    let mut out = Vec::new();
    {
        let mut e = gif::Encoder::new(&mut out, w, h, &[]).map_err(failed)?;
        e.set_repeat(gif::Repeat::Infinite).map_err(failed)?;
        for i in 0..p.frame_count() {
            let (palette, indices) = p.frame_indexed(i);
            // Hundredths of a second; at least 2, since browsers (and Candela)
            // show 0 and 1 as 100 ms.
            let delay = ((p.delay(i).as_millis() + 5) / 10).clamp(2, u128::from(u16::MAX)) as u16;
            let frame = gif::Frame {
                width: w,
                height: h,
                delay,
                // Every frame is whole: clear before the next one, so clear parts
                // don't show the frame before.
                dispose: gif::DisposalMethod::Background,
                transparent: palette.iter().position(|c| c[3] < 128).map(|i| i as u8),
                palette: Some(palette.iter().flat_map(|c| [c[0], c[1], c[2]]).collect()),
                buffer: Cow::Borrowed(&indices),
                ..gif::Frame::default()
            };
            e.write_frame(&frame).map_err(failed)?;
        }
    }
    Ok(out)
}
