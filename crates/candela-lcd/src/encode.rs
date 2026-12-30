//! Frame encoders with per-device settings: baseline JPEG (pure-Rust `jpeg-encoder`)
//! and RGBA PNG (`miniz_oxide` for the deflate stream).

use crate::frame::Frame;
use candela_core::{DeviceError, DeviceResult};
use serde::{Deserialize, Serialize};

mod png_fit;
pub use png_fit::PngFitEncoder;

/// Chroma subsampling of a JPEG.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Subsampling {
    /// 4:2:0 (2×2 chroma blocks): smallest files, what LCD decoders expect.
    S420,
    /// 4:4:4: full chroma.
    S444,
}

/// How a device wants its JPEGs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JpegSettings {
    /// Preferred quality, 1..=100.
    pub quality: u8,
    pub subsampling: Subsampling,
    /// Number the components 1, 2, 3 (the JFIF convention) instead of the encoder's
    /// 0, 1, 2. Hardware decoders such as the STM32H7's in ASUS panels reject 0-based ids.
    pub jfif_component_ids: bool,
    /// Largest file the device accepts. When a frame is larger, the quality steps
    /// down through 80, 65, 50, 35, 20, 10 and 5 until it fits.
    pub max_bytes: Option<usize>,
}

/// Quality steps tried when a frame is too large.
const QUALITY_STEPS: [u8; 7] = [80, 65, 50, 35, 20, 10, 5];
/// Go back up a quality step only when the frame used less than a third of the budget.
const QUALITY_RAISE_HEADROOM: usize = 3;

/// Encodes one frame as baseline JPEG with a JFIF header, no restart markers and the
/// standard Huffman tables.
pub fn encode_jpeg(
    frame: &Frame,
    quality: u8,
    subsampling: Subsampling,
    jfif_component_ids: bool,
) -> DeviceResult<Vec<u8>> {
    let (w, h) = (frame.width(), frame.height());
    if w > u16::MAX as u32 || h > u16::MAX as u32 {
        return Err(DeviceError::Unsupported(format!("frame {w}x{h} too large for JPEG")));
    }
    let mut out = Vec::with_capacity((w * h / 4) as usize);
    let mut enc = jpeg_encoder::Encoder::new(&mut out, quality.clamp(1, 100));
    enc.set_sampling_factor(match subsampling {
        Subsampling::S420 => jpeg_encoder::SamplingFactor::F_2_2,
        Subsampling::S444 => jpeg_encoder::SamplingFactor::F_1_1,
    });
    enc.encode(frame.rgba(), w as u16, h as u16, jpeg_encoder::ColorType::Rgba)
        .map_err(|e| DeviceError::Protocol(format!("JPEG encoding failed: {e}")))?;
    if jfif_component_ids {
        renumber_components(&mut out)?;
    }
    Ok(out)
}

/// A JPEG encoder that remembers which quality fit the size limit last time, so
/// steady streams don't re-encode every frame several times. The quality ladder and
/// memo follow lian-li-linux's `encode_jpeg_to_fit` (MIT, see NOTICE).
#[derive(Clone, Debug)]
pub struct JpegEncoder {
    settings: JpegSettings,
    start_quality: u8,
}

impl JpegEncoder {
    pub fn new(settings: JpegSettings) -> Self {
        Self {
            start_quality: settings.quality,
            settings,
        }
    }

    pub fn settings(&self) -> &JpegSettings {
        &self.settings
    }

    /// The quality the next frame starts with.
    pub fn current_quality(&self) -> u8 {
        self.start_quality
    }

    fn ladder(&self) -> impl Iterator<Item = u8> + '_ {
        let preferred = self.settings.quality;
        std::iter::once(preferred).chain(QUALITY_STEPS.into_iter().filter(move |q| *q < preferred))
    }

    pub fn encode(&mut self, frame: &Frame) -> DeviceResult<Vec<u8>> {
        let s = self.settings;
        let Some(limit) = s.max_bytes else {
            return encode_jpeg(frame, s.quality, s.subsampling, s.jfif_component_ids);
        };
        let start = self.start_quality;
        let mut last = 0;
        let qualities: Vec<u8> = self.ladder().skip_while(|q| *q > start).collect();
        for q in qualities {
            let buf = encode_jpeg(frame, q, s.subsampling, s.jfif_component_ids)?;
            if buf.len() <= limit {
                self.start_quality = if buf.len().saturating_mul(QUALITY_RAISE_HEADROOM) > limit {
                    q
                } else {
                    self.ladder().take_while(|x| *x > q).last().unwrap_or(q)
                };
                return Ok(buf);
            }
            last = buf.len();
        }
        Err(DeviceError::Protocol(format!(
            "frame does not fit the device's {limit}-byte limit even at the lowest quality ({last} bytes)"
        )))
    }
}

/// Rewrites the component ids in the SOF0 frame header and the SOS scan header from
/// 0, 1, 2 to 1, 2, 3.
fn renumber_components(jpeg: &mut [u8]) -> DeviceResult<()> {
    let bad = |m: &str| DeviceError::Protocol(format!("unexpected JPEG structure: {m}"));
    if jpeg.len() < 4 || jpeg[0] != 0xFF || jpeg[1] != 0xD8 {
        return Err(bad("no SOI"));
    }
    let mut i = 2;
    let (mut sof, mut sos) = (false, false);
    while i + 4 <= jpeg.len() {
        if jpeg[i] != 0xFF {
            return Err(bad("marker expected"));
        }
        let marker = jpeg[i + 1];
        let len = u16::from_be_bytes([jpeg[i + 2], jpeg[i + 3]]) as usize;
        let seg = i + 4;
        if seg + len - 2 > jpeg.len() {
            return Err(bad("truncated segment"));
        }
        match marker {
            0xC0 => {
                let n = jpeg[seg + 5] as usize;
                for c in 0..n {
                    let at = seg + 6 + c * 3;
                    if jpeg[at] as usize != c {
                        return Err(bad("component ids are not 0-based"));
                    }
                    jpeg[at] = c as u8 + 1;
                }
                sof = true;
            }
            0xDA => {
                let n = jpeg[seg] as usize;
                for c in 0..n {
                    let at = seg + 1 + c * 2;
                    if jpeg[at] as usize != c {
                        return Err(bad("scan selectors are not 0-based"));
                    }
                    jpeg[at] = c as u8 + 1;
                }
                sos = true;
                break; // Entropy-coded data follows.
            }
            _ => {}
        }
        i = seg + len - 2;
    }
    if sof && sos {
        Ok(())
    } else {
        Err(bad("SOF0 or SOS missing"))
    }
}

/// What a JPEG file contains, for checks and diagnostics.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JpegInfo {
    pub width: u16,
    pub height: u16,
    /// SOF0: baseline sequential DCT.
    pub baseline: bool,
    /// An APP0 `JFIF` segment is present.
    pub jfif: bool,
    /// A DRI (restart interval) segment is present.
    pub restart_markers: bool,
    /// `(id, horizontal sampling, vertical sampling)` per component.
    pub components: Vec<(u8, u8, u8)>,
    /// Component selectors of the first scan.
    pub scan_components: Vec<u8>,
}

/// Parses the headers of a JPEG. Returns `None` if it is not a well-formed JPEG.
pub fn jpeg_info(jpeg: &[u8]) -> Option<JpegInfo> {
    if jpeg.len() < 4 || jpeg[..2] != [0xFF, 0xD8] || jpeg[jpeg.len() - 2..] != [0xFF, 0xD9] {
        return None;
    }
    let mut info = JpegInfo {
        width: 0,
        height: 0,
        baseline: false,
        jfif: false,
        restart_markers: false,
        components: Vec::new(),
        scan_components: Vec::new(),
    };
    let mut i = 2;
    let mut frame_seen = false;
    while i + 4 <= jpeg.len() {
        if jpeg[i] != 0xFF {
            return None;
        }
        let marker = jpeg[i + 1];
        let len = u16::from_be_bytes([jpeg[i + 2], jpeg[i + 3]]) as usize;
        let seg = jpeg.get(i + 4..i + 2 + len)?;
        match marker {
            0xE0 => info.jfif |= seg.starts_with(b"JFIF\0"),
            0xDD => info.restart_markers = true,
            0xC0..=0xCF if !matches!(marker, 0xC4 | 0xC8 | 0xCC) => {
                frame_seen = true;
                info.baseline = marker == 0xC0;
                info.height = u16::from_be_bytes([*seg.get(1)?, *seg.get(2)?]);
                info.width = u16::from_be_bytes([*seg.get(3)?, *seg.get(4)?]);
                let n = *seg.get(5)? as usize;
                for c in 0..n {
                    let at = 6 + c * 3;
                    let sampling = *seg.get(at + 1)?;
                    info.components.push((*seg.get(at)?, sampling >> 4, sampling & 0x0F));
                }
            }
            0xDA => {
                let n = *seg.first()? as usize;
                for c in 0..n {
                    info.scan_components.push(*seg.get(1 + c * 2)?);
                }
                return frame_seen.then_some(info);
            }
            _ => {}
        }
        i += 2 + len;
    }
    None
}

/// Encodes an RGBA frame as a PNG (colour type 6, 8 bits, no interlace). `level` is
/// the deflate level, 1 (fastest) to 9.
pub fn encode_png_rgba(frame: &Frame, level: u8) -> Vec<u8> {
    let (w, h) = (frame.width() as usize, frame.height() as usize);
    let mut raw = Vec::with_capacity(h * (w * 4 + 1));
    for row in frame.rgba().chunks_exact(w * 4) {
        raw.push(0); // Filter: none.
        raw.extend_from_slice(row);
    }
    let idat = miniz_oxide::deflate::compress_to_vec_zlib(&raw, level.clamp(1, 9));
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

fn png_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let start = out.len();
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let crc = crc32(&out[start..]);
    out.extend_from_slice(&crc.to_be_bytes());
}

/// CRC-32 (IEEE 802.3, reflected, as PNG uses).
pub fn crc32(data: &[u8]) -> u32 {
    const TABLE: [u32; 256] = {
        let mut t = [0u32; 256];
        let mut n = 0;
        while n < 256 {
            let mut c = n as u32;
            let mut k = 0;
            while k < 8 {
                c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
                k += 1;
            }
            t[n] = c;
            n += 1;
        }
        t
    };
    let mut c = 0xFFFF_FFFFu32;
    for &b in data {
        c = TABLE[((c ^ b as u32) & 0xFF) as usize] ^ (c >> 8);
    }
    c ^ 0xFFFF_FFFF
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gradient(w: u32, h: u32) -> Frame {
        let mut rgba = Vec::new();
        for y in 0..h {
            for x in 0..w {
                rgba.extend_from_slice(&[(x * 255 / w) as u8, (y * 255 / h) as u8, 128, 255]);
            }
        }
        Frame::from_rgba(w, h, rgba).unwrap()
    }

    fn noise(w: u32, h: u32) -> Frame {
        let mut s = 0x1234_5678u32;
        let mut rgba = Vec::new();
        for _ in 0..w * h {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            rgba.extend_from_slice(&[s as u8, (s >> 8) as u8, (s >> 16) as u8, 255]);
        }
        Frame::from_rgba(w, h, rgba).unwrap()
    }

    #[test]
    fn asus_style_jpeg_is_baseline_jfif_420_with_ids_1_2_3() {
        let f = gradient(720, 1280);
        let jpeg = encode_jpeg(&f, 90, Subsampling::S420, true).unwrap();
        let info = jpeg_info(&jpeg).unwrap();
        assert_eq!((info.width, info.height), (720, 1280));
        assert!(info.baseline && info.jfif && !info.restart_markers);
        assert_eq!(info.components, vec![(1, 2, 2), (2, 1, 1), (3, 1, 1)]);
        assert_eq!(info.scan_components, vec![1, 2, 3]);
        // A real decoder agrees about the size and colours.
        let mut d = jpeg_decoder::Decoder::new(&jpeg[..]);
        let px = d.decode().unwrap();
        let meta = d.info().unwrap();
        assert_eq!((meta.width, meta.height), (720, 1280));
        assert_eq!(meta.pixel_format, jpeg_decoder::PixelFormat::RGB24);
        let at = |x: usize, y: usize| &px[(y * 720 + x) * 3..][..3];
        let p = at(700, 640);
        assert!(p[0] > 230 && (115..140).contains(&p[1]), "{p:?}");
    }

    #[test]
    fn default_ids_are_zero_based_without_the_fix() {
        let jpeg = encode_jpeg(&gradient(32, 32), 85, Subsampling::S444, false).unwrap();
        let info = jpeg_info(&jpeg).unwrap();
        assert_eq!(info.components, vec![(0, 1, 1), (1, 1, 1), (2, 1, 1)]);
        assert_eq!(info.scan_components, vec![0, 1, 2]);
    }

    #[test]
    fn quality_steps_down_to_fit_and_remembers() {
        let f = noise(480, 480);
        let full = encode_jpeg(&f, 85, Subsampling::S420, false).unwrap().len();
        let mut enc = JpegEncoder::new(JpegSettings {
            quality: 85,
            subsampling: Subsampling::S420,
            jfif_component_ids: false,
            max_bytes: Some(full * 2 / 3),
        });
        let out = enc.encode(&f).unwrap();
        assert!(out.len() <= full * 2 / 3);
        assert!(enc.current_quality() < 85);
        // A small budget that nothing fits is an error, not an oversized frame.
        let mut tiny = JpegEncoder::new(JpegSettings {
            max_bytes: Some(1000),
            ..*enc.settings()
        });
        assert!(tiny.encode(&f).is_err());
        // Easy frames go back up to the preferred quality.
        let mut easy = JpegEncoder::new(*enc.settings());
        easy.start_quality = 50;
        easy.encode(&Frame::solid(480, 480, [10, 20, 30])).unwrap();
        assert_eq!(easy.current_quality(), 65);
    }

    #[test]
    fn png_round_trips() {
        let f = gradient(37, 11);
        let png = encode_png_rgba(&f, 1);
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        assert_eq!(&png[12..16], b"IHDR");
        assert_eq!(u32::from_be_bytes(png[16..20].try_into().unwrap()), 37);
        assert_eq!(u32::from_be_bytes(png[20..24].try_into().unwrap()), 11);
        assert_eq!(&png[24..29], &[8, 6, 0, 0, 0]);
        // IHDR CRC.
        assert_eq!(
            u32::from_be_bytes(png[29..33].try_into().unwrap()),
            crc32(&png[12..29])
        );
        let idat_len = u32::from_be_bytes(png[33..37].try_into().unwrap()) as usize;
        assert_eq!(&png[37..41], b"IDAT");
        let raw = miniz_oxide::inflate::decompress_to_vec_zlib(&png[41..41 + idat_len]).unwrap();
        assert_eq!(raw.len(), 11 * (37 * 4 + 1));
        assert_eq!(&raw[1..1 + 37 * 4], &f.rgba()[..37 * 4]);
        assert!(png.ends_with(&[0, 0, 0, 0, b'I', b'E', b'N', b'D', 0xAE, 0x42, 0x60, 0x82]));
    }

    #[test]
    fn crc32_check_value() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }
}
