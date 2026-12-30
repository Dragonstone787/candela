//! The pictures for a device's screens, in the format its package names.

use crate::manifest::{PictureFormat, Screen};
use candela_core::DeviceResult;
use candela_lcd::Frame;
use candela_lcd::encode::{JpegEncoder, JpegSettings, Subsampling};

const QUALITY: u8 = 85;

/// Encodes the pictures of one screen.
pub struct Encoder {
    turned: u16,
    format: PictureFormat,
    jpeg: JpegEncoder,
}

impl Encoder {
    pub fn new(s: &Screen) -> Self {
        let jpeg = JpegEncoder::new(JpegSettings {
            quality: s.quality.unwrap_or(QUALITY),
            subsampling: Subsampling::S420,
            jfif_component_ids: true,
            max_bytes: s.most_bytes.map(|n| n as usize),
        });
        Self { turned: s.turned, format: s.format, jpeg }
    }

    /// What the device gets for `frame`, which has the screen's size.
    pub fn encode(&mut self, frame: &Frame) -> DeviceResult<Vec<u8>> {
        let turned = (self.turned != 0).then(|| frame.rotated(self.turned));
        let frame = turned.as_ref().unwrap_or(frame);
        let two = |r: u8, g: u8, b: u8| (u16::from(r >> 3) << 11) | (u16::from(g >> 2) << 5) | u16::from(b >> 3);
        let pixels = frame.rgba().chunks_exact(4).map(|p| (p[0], p[1], p[2]));
        Ok(match self.format {
            PictureFormat::Jpeg => self.jpeg.encode(frame)?,
            PictureFormat::Rgb565 => pixels.flat_map(|(r, g, b)| two(r, g, b).to_le_bytes()).collect(),
            PictureFormat::Rgb565HighFirst => pixels.flat_map(|(r, g, b)| two(r, g, b).to_be_bytes()).collect(),
            PictureFormat::Rgb888 => pixels.flat_map(|(r, g, b)| [r, g, b]).collect(),
            PictureFormat::Bgr888 => pixels.flat_map(|(r, g, b)| [b, g, r]).collect(),
        })
    }
}
