//! What Thermalright's picture screens share, whether they hang on HID
//! ([`super::thermalright_hid_lcd`]) or on raw USB: how a picture is turned,
//! mirrored and made into pixels or a JPEG for a [`Panel`], the twenty-byte message
//! header, and the checks on what may go out. The Turing USB screens
//! ([`super::turing_usb_lcd`]) and the screens of [`super::picture_screen`] turn
//! their pictures and check them here too.
//!
//! Written from `docs/protocols/thermalright.md`; untested on real hardware.
//!
//! The screens are mounted in all directions, so each [`Panel`] has the turn its
//! pictures need before they are sent, and the user's rotation comes on top of it
//! (section 2.4). All turning happens here: the screens' own rotation command is one
//! of those Candela must never send (section 11).

use crate::encode::{JpegEncoder, JpegSettings, Subsampling, jpeg_info};
use super::rgb565::rgb565_at;
use crate::frame::{Fit, Frame};
use candela_core::{DeviceError, DeviceOption, DeviceResult};

/// The first four bytes of a twenty-byte header, and of the answers to one.
pub const MAGIC: [u8; 4] = [0xDA, 0xDB, 0xDC, 0xDD];
/// Bytes in front of the payload in the messages that start with [`MAGIC`].
pub const HEADER_LEN: usize = 20;
/// The two commands in byte 12. The numbers from 3 up are a stored logo, a firmware
/// update, the screen's own rotation and backlight: never sent.
pub const CMD_HELLO: u8 = 1;
pub const CMD_PICTURE: u8 = 2;

/// The screens ignore a JPEG of 450,000 bytes or more.
pub const JPEG_LIMIT: usize = 449_999;
/// The wide Trofeo Vision screens decode large pictures too slowly.
pub const JPEG_LIMIT_WIDE: usize = 230_000;
/// The quality pictures start at; it goes down until they fit.
const JPEG_QUALITY: u8 = 95;

/// How a screen takes its pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pixels {
    /// Baseline JPEG, 4:2:0, of at most `limit` bytes.
    Jpeg {
        limit: usize,
    },
    Rgb565Le,
    Rgb565Be,
    /// Blue in the upper five bits, low byte first.
    Bgr565Le,
    /// Three bytes: blue, green, red.
    Bgr888,
}

impl Pixels {
    /// Bytes of one raw pixel.
    fn bytes(self) -> usize {
        if self == Pixels::Bgr888 { 3 } else { 2 }
    }

    /// Adds the raw pixel `[r, g, b]` at (`x`, `y`) of the picture to `out`.
    fn put(self, [r, g, b]: [u8; 3], (x, y): (usize, usize), out: &mut Vec<u8>) {
        match self {
            Pixels::Rgb565Be => out.extend(rgb565_at([r, g, b], x, y).to_be_bytes()),
            Pixels::Bgr565Le => out.extend(rgb565_at([b, g, r], x, y).to_le_bytes()),
            Pixels::Bgr888 => out.extend([b, g, r]),
            Pixels::Rgb565Le | Pixels::Jpeg { .. } => out.extend(rgb565_at([r, g, b], x, y).to_le_bytes()),
        }
    }
}

/// One screen: its size, its pixels and how its pictures are turned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Panel {
    /// The product, as Thermalright's own program names it.
    pub name: &'static str,
    /// The size as the screen is looked at.
    pub width: u32,
    pub height: u32,
    pub pixels: Pixels,
    /// Degrees clockwise every picture is turned before it is sent.
    pub turn: u16,
    /// Black pixels on each side of every row that is sent (raw pixels only).
    pub margin: usize,
    /// The sources disagree on whether its pictures are mirrored, so the user can
    /// choose (section 14, question 6).
    pub may_mirror: bool,
    /// Its units may differ in which of red and blue comes first, so the user can
    /// swap them (raw pixels with blue on top only).
    pub may_swap: bool,
}

impl Panel {
    pub const fn new(name: &'static str, size: (u32, u32), pixels: Pixels, turn: u16) -> Self {
        Self {
            name,
            width: size.0,
            height: size.1,
            pixels,
            turn,
            margin: 0,
            may_mirror: false,
            may_swap: false,
        }
    }

    /// The size of the picture as it is sent, after its turn.
    pub fn sent_size(&self) -> (u32, u32) {
        if self.turn % 180 == 90 {
            (self.height, self.width)
        } else {
            (self.width, self.height)
        }
    }

    /// Bytes of a picture in raw pixels.
    fn raw_len(&self) -> usize {
        let (w, h) = self.sent_size();
        (w as usize + 2 * self.margin) * h as usize * self.pixels.bytes()
    }

    /// Whether `payload` is a picture for this screen: exactly its pixels, or a
    /// baseline JPEG of its size within its limit.
    pub fn check_payload(&self, payload: &[u8]) -> Result<(), String> {
        let Pixels::Jpeg { limit } = self.pixels else {
            return if payload.len() == self.raw_len() {
                Ok(())
            } else {
                Err(format!(
                    "{} pixel bytes, the screen takes {}",
                    payload.len(),
                    self.raw_len()
                ))
            };
        };
        if payload.len() > limit {
            return Err(format!("a JPEG of {} bytes, over {limit}", payload.len()));
        }
        let info = jpeg_info(payload).ok_or("not a JPEG")?;
        let size = (u32::from(info.width), u32::from(info.height));
        if size != self.sent_size() || !info.baseline {
            return Err(format!("a JPEG of {}×{} for this screen", size.0, size.1));
        }
        Ok(())
    }
}

/// The twenty-byte header of a picture. For raw pixels the maker's program always
/// writes 240 and 320, whatever the real size; for a JPEG `size` is written.
pub fn picture_header(pixels: Pixels, size: (u32, u32), len: usize) -> [u8; HEADER_LEN] {
    let (format, w, h) = match pixels {
        Pixels::Jpeg { .. } => (0, size.0 as u16, size.1 as u16),
        _ => (1, 240, 320),
    };
    let mut head = [0; HEADER_LEN];
    head[..4].copy_from_slice(&MAGIC);
    head[4] = 2;
    head[6] = format;
    head[8..10].copy_from_slice(&w.to_le_bytes());
    head[10..12].copy_from_slice(&h.to_le_bytes());
    head[12] = CMD_PICTURE;
    head[16..20].copy_from_slice(&(len as u32).to_le_bytes());
    head
}

/// The pixels of `frame` row by row, each row between two `margin`s of black.
fn raw_pixels(frame: &Frame, pixels: Pixels, margin: usize) -> Vec<u8> {
    let (w, h) = (frame.width() as usize, frame.height() as usize);
    let mut out = Vec::with_capacity((w + 2 * margin) * h * pixels.bytes());
    let black = vec![0; margin * pixels.bytes()];
    for (y, row) in frame.rgba().chunks_exact(w * 4).enumerate() {
        out.extend_from_slice(&black);
        for (x, p) in row.chunks_exact(4).enumerate() {
            pixels.put([p[0], p[1], p[2]], (margin + x, y), &mut out);
        }
        out.extend_from_slice(&black);
    }
    out
}

/// `frame` with left and right swapped.
fn mirrored(frame: &Frame) -> Frame {
    let row_bytes = frame.width() as usize * 4;
    let rgba = frame
        .rgba()
        .chunks_exact(row_bytes)
        .flat_map(|row| row.chunks_exact(4).rev().flatten().copied())
        .collect();
    Frame::from_rgba(frame.width(), frame.height(), rgba).expect("the same number of pixels")
}

const TURNS: [&str; 4] = ["0", "90", "180", "270"];

/// Turns dashboard frames into the pictures of one [`Panel`], as the user has it
/// mounted.
pub struct Painter {
    pub panel: Panel,
    rotation: u16,
    mirror: bool,
    /// Red and blue go out swapped.
    swap: bool,
    /// Percent; for screens whose own backlight Candela leaves alone.
    brightness: u8,
    jpeg: JpegEncoder,
}

impl Painter {
    pub fn new(panel: Panel) -> Self {
        let max_bytes = match panel.pixels {
            Pixels::Jpeg { limit } => Some(limit),
            _ => None,
        };
        Self {
            panel,
            rotation: 0,
            mirror: false,
            swap: false,
            brightness: 100,
            jpeg: JpegEncoder::new(JpegSettings {
                quality: JPEG_QUALITY,
                subsampling: Subsampling::S420,
                jfif_component_ids: true,
                max_bytes,
            }),
        }
    }

    /// With JPEGs that start at `quality`.
    pub fn with_quality(mut self, quality: u8) -> Self {
        self.jpeg = JpegEncoder::new(JpegSettings {
            quality,
            ..*self.jpeg.settings()
        });
        self
    }

    /// Dims the pictures themselves; returns whether that changes them.
    pub fn set_brightness(&mut self, percent: u8) -> bool {
        let before = std::mem::replace(&mut self.brightness, percent.min(100));
        before != self.brightness
    }

    /// The size frames are drawn at: the panel's, on its side after a quarter turn.
    pub fn size(&self) -> (u32, u32) {
        let (w, h) = (self.panel.width, self.panel.height);
        if self.rotation % 180 == 90 {
            (h, w)
        } else {
            (w, h)
        }
    }

    /// `frame` at the size and turned the way the screen takes it.
    pub fn turned(&self, frame: &Frame) -> Frame {
        let (w, h) = self.size();
        let picture = frame
            .resized(w, h, Fit::Cover)
            .rotated((self.rotation + self.panel.turn) % 360);
        if self.mirror {
            mirrored(&picture)
        } else {
            picture
        }
    }

    /// The payload that shows `frame`.
    pub fn payload(&mut self, frame: &Frame) -> DeviceResult<Vec<u8>> {
        let mut picture = self.turned(frame);
        if self.brightness < 100 {
            picture = picture.dimmed(self.brightness);
        }
        match self.panel.pixels {
            Pixels::Jpeg { .. } => self.jpeg.encode(&picture),
            Pixels::Bgr565Le if self.swap => {
                Ok(raw_pixels(&picture, Pixels::Rgb565Le, self.panel.margin))
            }
            pixels => Ok(raw_pixels(&picture, pixels, self.panel.margin)),
        }
    }

    pub fn options(&self) -> Vec<DeviceOption> {
        let mut out = vec![DeviceOption::choice(
            "rotation",
            "Rotation",
            "Turns the picture (degrees clockwise), for a screen mounted another way round.",
            &TURNS,
            &self.rotation.to_string(),
            "0",
        )];
        if self.panel.may_mirror {
            out.push(DeviceOption::boolean(
                "mirror",
                "Mirror",
                "Swaps left and right, should the picture show mirrored.",
                self.mirror,
                false,
            ));
        }
        if self.panel.may_swap {
            out.push(DeviceOption::boolean(
                "swap_red_blue",
                "Swap red and blue",
                "For a screen that shows red as blue.",
                self.swap,
                false,
            ));
        }
        out
    }

    /// Changes one of [`Self::options`]; returns whether that changes the picture.
    pub fn set_option(&mut self, key: &str, value: &serde_json::Value) -> DeviceResult<bool> {
        let opt = self
            .options()
            .into_iter()
            .find(|o| o.key == key)
            .ok_or_else(|| DeviceError::Unsupported(format!("no option {key}")))?;
        let v = opt.check(value)?;
        let before = (self.rotation, self.mirror, self.swap);
        match key {
            "rotation" => {
                self.rotation = v.as_str().and_then(|s| s.parse().ok()).unwrap_or(0);
            }
            "mirror" => self.mirror = v.as_bool().unwrap_or(false),
            _ => self.swap = v.as_bool().unwrap_or(false),
        }
        Ok(before != (self.rotation, self.mirror, self.swap))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const LE: Pixels = Pixels::Rgb565Le;

    #[test]
    fn headers_match_the_description() {
        // Golden packets 7, 8 and 9.
        let hex = |s: &str| -> Vec<u8> {
            s.split_whitespace()
                .map(|b| u8::from_str_radix(b, 16).unwrap())
                .collect()
        };
        assert_eq!(
            picture_header(Pixels::Jpeg { limit: JPEG_LIMIT }, (360, 360), 1000).to_vec(),
            hex("DA DB DC DD 02 00 00 00 68 01 68 01 02 00 00 00 E8 03 00 00")
        );
        assert_eq!(
            picture_header(LE, (240, 320), 153_600).to_vec(),
            hex("DA DB DC DD 02 00 01 00 F0 00 40 01 02 00 00 00 00 58 02 00")
        );
        assert_eq!(
            picture_header(Pixels::Rgb565Be, (320, 320), 204_800).to_vec(),
            hex("DA DB DC DD 02 00 01 00 F0 00 40 01 02 00 00 00 00 20 03 00")
        );
    }

    #[test]
    fn a_quarter_turn_sends_columns_from_the_bottom_up() {
        let (r, g, b, w, k) = (
            [255, 0, 0],
            [0, 255, 0],
            [0, 0, 255],
            [255, 255, 255],
            [0, 0, 0],
        );
        // 3 wide, 2 high: red, green, blue over white, black, red.
        let f = Frame::from_rgb(3, 2, &[r, g, b, w, k, r].concat()).unwrap();
        let mut p = Painter::new(Panel::new("t", (3, 2), LE, 90));
        assert_eq!(
            p.payload(&f).unwrap(),
            [
                0xFF, 0xFF, 0x00, 0xF8, 0, 0, 0xE0, 0x07, 0x00, 0xF8, 0x1F, 0x00
            ],
            "the left column first, from its bottom; no pixel is dropped"
        );
        let mut p = Painter::new(Panel::new("t", (3, 2), Pixels::Rgb565Be, 0));
        assert_eq!(p.payload(&f).unwrap()[..4], [0xF8, 0x00, 0x07, 0xE0]);
        // Margins: black on both sides of each row.
        let mut p = Painter::new(Panel {
            margin: 2,
            ..Panel::new("t", (3, 2), LE, 0)
        });
        let out = p.payload(&f).unwrap();
        assert_eq!(out.len(), 7 * 2 * 2);
        assert!(p.panel.check_payload(&out).is_ok());
        assert_eq!(out[..6], [0, 0, 0, 0, 0x00, 0xF8]);
        assert_eq!(out[10..18], [0; 8]);
    }

    #[test]
    fn rotation_and_mirror_come_on_top_of_the_panels_turn() {
        let mut rgba = Frame::solid(4, 2, [0, 0, 0]).into_rgba();
        rgba[..3].copy_from_slice(&[255, 255, 255]);
        let corner = Frame::from_rgba(4, 2, rgba).unwrap();
        let lit = |out: &[u8]| out.chunks(2).position(|p| p == [0xFF, 0xFF]).unwrap();
        let mut p = Painter::new(Panel {
            may_mirror: true,
            ..Panel::new("t", (4, 2), LE, 180)
        });
        assert_eq!(lit(&p.payload(&corner).unwrap()), 7);
        assert!(p.set_option("rotation", &json!("180")).unwrap());
        assert_eq!(lit(&p.payload(&corner).unwrap()), 0);
        assert!(p.set_option("mirror", &json!(true)).unwrap());
        assert_eq!(lit(&p.payload(&corner).unwrap()), 3);
        assert!(!p.set_option("mirror", &json!(true)).unwrap(), "no change");
        // A quarter turn is drawn on its side and sent at the panel's size.
        p.set_option("rotation", &json!("90")).unwrap();
        assert_eq!(p.size(), (2, 4));
        let out = p.payload(&Frame::solid(2, 4, [1, 2, 3])).unwrap();
        assert!(p.panel.check_payload(&out).is_ok());
        assert!(p.set_option("rotation", &json!("45")).is_err());
        let mut plain = Painter::new(Panel::new("t", (4, 2), LE, 0));
        assert!(plain.set_option("mirror", &json!(true)).is_err());
        assert_eq!(plain.options().len(), 1);
    }

    #[test]
    fn sixteen_bit_pixels_are_dithered_by_their_place() {
        // A dark grey between two steps: cut off, red and blue would both fall to 16.
        let grey = Frame::solid(8, 8, [20, 20, 20]);
        let out = Painter::new(Panel::new("t", (8, 8), LE, 0)).payload(&grey).unwrap();
        let reds: Vec<u16> = out
            .chunks(2)
            .map(|p| u16::from_le_bytes([p[0], p[1]]) >> 11)
            .collect();
        assert_eq!(reds.iter().filter(|&&r| r == 3).count(), 32, "{reds:?}");
        assert_eq!(reds.iter().filter(|&&r| r == 2).count(), 32);
    }

    #[test]
    fn blue_first_pixels_swap_and_brightness() {
        let red = Frame::solid(2, 2, [255, 0, 0]);
        let mut p = Painter::new(Panel {
            may_swap: true,
            ..Panel::new("t", (2, 2), Pixels::Bgr565Le, 0)
        });
        assert_eq!(p.payload(&red).unwrap(), [0x1F, 0].repeat(4));
        assert!(p.set_option("swap_red_blue", &json!(true)).unwrap());
        assert_eq!(p.payload(&red).unwrap(), [0, 0xF8].repeat(4));
        let mut p = Painter::new(Panel::new("t", (2, 2), Pixels::Bgr888, 0));
        assert!(p.set_option("swap_red_blue", &json!(true)).is_err());
        assert_eq!(p.payload(&red).unwrap(), [0, 0, 255].repeat(4));
        assert!(p.panel.check_payload(&[0; 12]).is_ok());
        assert!(p.panel.check_payload(&[0; 8]).is_err());
        assert!(p.set_brightness(50));
        assert!(!p.set_brightness(50));
        assert_eq!(p.payload(&red).unwrap(), [0, 0, 188].repeat(4));
        assert!(p.set_brightness(0));
        assert_eq!(p.payload(&red).unwrap(), [0; 12]);
    }

    #[test]
    fn payloads_of_another_size_are_refused() {
        let raw = Panel::new("t", (4, 2), LE, 90);
        assert!(raw.check_payload(&[0; 16]).is_ok());
        assert!(raw.check_payload(&[0; 15]).is_err());
        let limit = 5_000;
        let mut jpeg = Painter::new(Panel::new("t", (64, 32), Pixels::Jpeg { limit }, 90));
        let good = jpeg.payload(&Frame::solid(64, 32, [9, 80, 200])).unwrap();
        let info = jpeg_info(&good).unwrap();
        assert_eq!((info.width, info.height), (32, 64));
        assert_eq!(info.components[0], (1, 2, 2), "4:2:0");
        assert!(jpeg.panel.check_payload(&good).is_ok());
        let other = Panel::new("t", (32, 32), Pixels::Jpeg { limit }, 0);
        assert!(other.check_payload(&good).is_err());
        let small = Panel::new("t", (64, 32), Pixels::Jpeg { limit: 100 }, 90);
        assert!(small.check_payload(&good).is_err(), "over the limit");
        assert!(jpeg.panel.check_payload(&[0; 40]).is_err());
    }
}
