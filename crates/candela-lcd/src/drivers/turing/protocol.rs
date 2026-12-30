//! The serial protocols of Turing Smart Screens and the screens that share them,
//! written from their documented behaviour and a recorded session (see
//! `docs/research/turing-smart-screens.md`). Everything here builds bytes; the
//! driver sends them.
//!
//! - Revision A (Turing Smart Screen 3.5″): 6-byte commands with packed 10-bit
//!   coordinates; pictures as RGB565, little-endian.
//! - Revision B (XuanFang 3.5″): 10-byte commands framed by the command byte;
//!   pictures as RGB565, big-endian.
//! - Revision C (Turing Smart Screen 5″, 8.8″, 2.1″): commands in 250-byte blocks;
//!   pictures as runs of changed pixels, blue first.

/// The serial speed every revision is opened with. Over USB it is nominal.
pub const BAUD: u32 = 115_200;

/// A 16-bit RGB565 colour.
pub fn rgb565(r: u8, g: u8, b: u8) -> u16 {
    (u16::from(r & 0xf8) << 8) | (u16::from(g & 0xfc) << 3) | u16::from(b >> 3)
}

/// A brightness in percent as 0 (off) to 255 (brightest).
pub fn level(percent: u8) -> u8 {
    (u32::from(percent.min(100)) * 255 / 100) as u8
}

/// Revision A: the Turing Smart Screen 3.5″ (USB35INCHIPS).
pub mod rev_a {
    pub const RESET: u8 = 0x65;
    pub const CLEAR: u8 = 0x66;
    pub const SCREEN_OFF: u8 = 0x6c;
    pub const SCREEN_ON: u8 = 0x6d;
    pub const SET_BRIGHTNESS: u8 = 0x6e;
    pub const SET_ORIENTATION: u8 = 0x79;
    pub const DISPLAY_BITMAP: u8 = 0xc5;

    /// A command: a box as its left, top, right and bottom, 10 bits each in one
    /// 40-bit number sent high byte first, then the command's byte.
    pub fn command(cmd: u8, left: u16, top: u16, right: u16, bottom: u16) -> [u8; 6] {
        let bits = [left, top, right, bottom]
            .into_iter()
            .fold(0u64, |bits, n| bits << 10 | u64::from(n & 0x3ff));
        let mut out = [0; 6];
        out[..5].copy_from_slice(&bits.to_be_bytes()[3..]);
        out[5] = cmd;
        out
    }

    /// The backlight: the level goes in `x`, 0 brightest and 255 dark.
    pub fn brightness(percent: u8) -> [u8; 6] {
        let dark = 255 * (100 - u16::from(percent.min(100))) / 100;
        command(SET_BRIGHTNESS, dark, 0, 0, 0)
    }

    /// Which way up the panel draws: 0 portrait, 1 portrait upside down, 2
    /// landscape, 3 landscape upside down; `width` and `height` as drawn.
    pub fn orientation(turn: u8, width: u16, height: u16) -> [u8; 16] {
        let mut out = [0u8; 16];
        out[5] = SET_ORIENTATION;
        out[6] = 100 + turn;
        out[7..9].copy_from_slice(&width.to_be_bytes());
        out[9..11].copy_from_slice(&height.to_be_bytes());
        out
    }

    /// Starts a picture of `w`×`h` pixels at (`x`, `y`); RGB565 little-endian
    /// pixels follow, row by row.
    pub fn bitmap(x: u16, y: u16, w: u16, h: u16) -> [u8; 6] {
        command(DISPLAY_BITMAP, x, y, x + w - 1, y + h - 1)
    }
}

/// Revision B: the XuanFang 3.5″ (serial number 2017-2-25), and its "flagship"
/// model with a lit back.
pub mod rev_b {
    pub const HELLO: u8 = 0xca;
    pub const SET_ORIENTATION: u8 = 0xcb;
    pub const DISPLAY_BITMAP: u8 = 0xcc;
    pub const SET_BRIGHTNESS: u8 = 0xce;

    /// What the screen said it is in its answer to HELLO.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Model {
        /// Has the lit back.
        pub flagship: bool,
        /// Brightness 0 to 255; otherwise only on and off.
        pub dimmable: bool,
    }

    /// `[cmd][8 bytes][cmd]`.
    pub fn command(cmd: u8, payload: &[u8]) -> [u8; 10] {
        let mut out = [0u8; 10];
        out[0] = cmd;
        let n = payload.len().min(8);
        out[1..1 + n].copy_from_slice(&payload[..n]);
        out[9] = cmd;
        out
    }

    pub fn hello() -> [u8; 10] {
        command(HELLO, b"HELLO")
    }

    /// The model from the answer to [`hello`], or `None` when it isn't one.
    pub fn parse_hello(reply: &[u8]) -> Option<Model> {
        if reply.len() < 10 || reply[0] != HELLO || reply[9] != HELLO || &reply[1..6] != b"HELLO" || reply[6] != 0x0a {
            return None;
        }
        match reply[7] {
            0x01 => Some(Model { flagship: false, dimmable: false }),
            0x02 => Some(Model { flagship: true, dimmable: false }),
            0x11 => Some(Model { flagship: false, dimmable: true }),
            0x12 => Some(Model { flagship: true, dimmable: true }),
            _ => None,
        }
    }

    pub fn orientation(landscape: bool) -> [u8; 10] {
        command(SET_ORIENTATION, &[u8::from(landscape)])
    }

    /// Starts a picture of `w`×`h` pixels at (`x`, `y`); RGB565 big-endian pixels
    /// follow, row by row.
    pub fn bitmap(x: u16, y: u16, w: u16, h: u16) -> [u8; 10] {
        let mut p = [0u8; 8];
        for (i, v) in [x, y, x + w - 1, y + h - 1].into_iter().enumerate() {
            p[i * 2..i * 2 + 2].copy_from_slice(&v.to_be_bytes());
        }
        command(DISPLAY_BITMAP, &p)
    }

    /// The backlight: 0 to 255 on dimmable models, otherwise on (0) or off (1).
    pub fn brightness(model: Model, percent: u8) -> [u8; 10] {
        let v = if model.dimmable { super::level(percent) } else { u8::from(percent == 0) };
        command(SET_BRIGHTNESS, &[v])
    }
}

/// Revision C: the Turing Smart Screen 5″, 8.8″ and 2.1″.
pub mod rev_c {
    /// Every message goes in blocks of this size: 249 bytes and a zero.
    pub const BLOCK: usize = 250;
    const MAGIC: [u8; 2] = [0xef, 0x69];
    pub const HELLO: u8 = 0x01;
    pub const STOP_VIDEO: u8 = 0x79;
    pub const STOP_MEDIA: u8 = 0x96;
    pub const SET_BRIGHTNESS: u8 = 0x7b;
    pub const PRE_UPDATE: u8 = 0x86;
    pub const UPDATE: u8 = 0xcc;
    pub const QUERY_STATUS: u8 = 0xcf;

    /// A message in 250-byte blocks: 249 bytes of it and a zero each, the last
    /// one filled up with zeros.
    pub fn frame(message: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(message.len().div_ceil(BLOCK - 1).max(1) * BLOCK);
        for chunk in message.chunks(BLOCK - 1) {
            out.extend_from_slice(chunk);
            out.resize(out.len() + (BLOCK - chunk.len()), 0);
        }
        if out.is_empty() {
            out.resize(BLOCK, 0);
        }
        out
    }

    /// A short command: `cmd EF 69 00 00 00 01 00 00 00` and its arguments.
    pub fn command(cmd: u8, args: &[u8]) -> Vec<u8> {
        let mut m = vec![cmd, MAGIC[0], MAGIC[1], 0, 0, 0, 1, 0, 0, 0];
        m.extend_from_slice(args);
        frame(&m)
    }

    pub fn hello() -> Vec<u8> {
        command(HELLO, &[0xc5, 0xd3])
    }

    pub fn brightness(percent: u8) -> Vec<u8> {
        command(SET_BRIGHTNESS, &[super::level(percent)])
    }

    /// A model of revision C, from its answer to HELLO.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Model {
        /// The panel's own raster.
        pub width: u32,
        pub height: u32,
        pub round: bool,
        /// Firmware number; 89 and later take four bytes a pixel.
        pub rom: Option<u32>,
        pub name: &'static str,
    }

    impl Model {
        /// Bytes a pixel takes in an update: blue, green, red (and a fourth byte
        /// from firmware 89 on, except on the round screens).
        pub fn pixel_bytes(&self) -> usize {
            if self.rom.is_some_and(|rom| rom >= 89) && !self.round { 4 } else { 3 }
        }
    }

    /// The model from the answer to [`hello`], such as `chs_5inch.dev1_rom1.87`.
    pub fn parse_hello(reply: &[u8]) -> Option<Model> {
        let text = String::from_utf8_lossy(reply);
        let text = text.trim_end_matches('\0').trim();
        let rest = text.strip_prefix("chs_")?;
        let kind = rest.split('.').next()?;
        // The firmware's number is after the last dot.
        let rom = text.rsplit_once('.').and_then(|(_, number)| number.parse().ok());
        let (width, height, round, name) = match kind {
            "5inch" => (800, 480, false, "Turing Smart Screen 5″"),
            "88inch" => (480, 1920, false, "Turing Smart Screen 8.8″"),
            "21inch" => (480, 480, true, "Turing Smart Screen 2.1″"),
            _ => return None,
        };
        Some(Model { width, height, round, rom, name })
    }

    /// One update: the pixels of each run, `(first pixel's index, pixels)`, with
    /// the index counted row by row across the panel's raster. A run of one
    /// pixel is marked by the top bit of its index. `seq` counts the updates.
    pub fn update(runs: &[(u32, &[u8])], pixel_bytes: usize, seq: u32) -> Vec<u8> {
        let mut body = Vec::new();
        for (pos, pixels) in runs {
            let n = pixels.len() / pixel_bytes;
            if n == 0 {
                continue;
            }
            if n == 1 {
                body.extend_from_slice(&(pos | 0x80_0000).to_be_bytes()[1..]);
            } else {
                body.extend_from_slice(&pos.to_be_bytes()[1..]);
                body.extend_from_slice(&(n as u16).to_be_bytes());
            }
            body.extend_from_slice(&pixels[..n * pixel_bytes]);
        }
        body.extend_from_slice(&MAGIC);
        let mut m = Vec::with_capacity(14 + body.len());
        m.extend_from_slice(&[UPDATE, MAGIC[0], MAGIC[1]]);
        // The bytes that follow the message's first block, as the screen reads
        // them after the header.
        let total = 14 + body.len();
        m.extend_from_slice(&(total.saturating_sub(BLOCK - 1) as u32).to_be_bytes());
        m.extend_from_slice(&[0, 0, 0]);
        m.extend_from_slice(&seq.to_be_bytes());
        m.extend_from_slice(&body);
        frame(&m)
    }

    /// Whether the answer to [`QUERY_STATUS`] asks for the last update again
    /// (`needReSend:1|renderCnt:…`).
    pub fn wants_resend(reply: &[u8]) -> bool {
        String::from_utf8_lossy(reply).contains("needReSend:1")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(s: &str) -> Vec<u8> {
        s.split_whitespace().map(|b| u8::from_str_radix(b, 16).unwrap()).collect()
    }

    #[test]
    fn revision_a_commands_match_the_documented_bytes() {
        assert_eq!(rev_a::brightness(25).to_vec(), hex("2F C0 00 00 00 6E"), "25 % is level 191");
        assert_eq!(rev_a::brightness(0).to_vec(), hex("3F C0 00 00 00 6E"), "off is level 255");
        assert_eq!(rev_a::brightness(100).to_vec(), hex("00 00 00 00 00 6E"));
        assert_eq!(rev_a::orientation(0, 320, 480).to_vec(), hex("00 00 00 00 00 79 64 01 40 01 E0 00 00 00 00 00"));
        assert_eq!(rev_a::orientation(2, 480, 320).to_vec(), hex("00 00 00 00 00 79 66 01 E0 01 40 00 00 00 00 00"));
        assert_eq!(rev_a::orientation(3, 480, 320)[6], 0x67);
        assert_eq!(rev_a::bitmap(0, 0, 320, 480).to_vec(), hex("00 00 04 FD DF C5"));
        assert_eq!(rev_a::bitmap(0, 0, 480, 320).to_vec(), hex("00 00 07 7D 3F C5"));
        assert_eq!(rev_a::bitmap(10, 20, 100, 200).to_vec(), hex("02 81 41 B4 DB C5"));
        assert_eq!(rev_a::command(rev_a::SCREEN_OFF, 0, 0, 0, 0), [0, 0, 0, 0, 0, 0x6c]);
        // Red, little-endian on revision A, big-endian on B.
        assert_eq!(rgb565(255, 0, 0).to_le_bytes(), [0x00, 0xf8]);
        assert_eq!(rgb565(255, 0, 0).to_be_bytes(), [0xf8, 0x00]);
        assert_eq!(rgb565(0, 255, 0), 0x07e0);
        assert_eq!(rgb565(0, 0, 255), 0x001f);
        assert_eq!(rgb565(255, 255, 255), 0xffff);
    }

    #[test]
    fn revision_b_commands_match_the_documented_bytes() {
        assert_eq!(rev_b::hello().to_vec(), hex("CA 48 45 4C 4C 4F 00 00 00 CA"));
        assert_eq!(rev_b::orientation(false).to_vec(), hex("CB 00 00 00 00 00 00 00 00 CB"));
        assert_eq!(rev_b::orientation(true).to_vec(), hex("CB 01 00 00 00 00 00 00 00 CB"));
        assert_eq!(rev_b::bitmap(0, 0, 320, 480).to_vec(), hex("CC 00 00 00 00 01 3F 01 DF CC"));
        assert_eq!(rev_b::bitmap(0, 0, 480, 320).to_vec(), hex("CC 00 00 00 00 01 DF 01 3F CC"));
        assert_eq!(rev_b::bitmap(10, 20, 100, 200).to_vec(), hex("CC 00 0A 00 14 00 6D 00 DB CC"));
        let plain = rev_b::parse_hello(&hex("CA 48 45 4C 4C 4F 0A 01 00 CA")).unwrap();
        assert_eq!(plain, rev_b::Model { flagship: false, dimmable: false });
        assert_eq!(rev_b::parse_hello(&hex("CA 48 45 4C 4C 4F 0A 12 00 CA")), Some(rev_b::Model { flagship: true, dimmable: true }));
        assert_eq!(rev_b::parse_hello(&hex("CA 48 45 4C 4C 4F 0A 33 00 CA")), None);
        assert_eq!(rev_b::parse_hello(b"chs_5inch"), None);
        // On and off only: any brightness is on (0), none is off (1).
        assert_eq!(rev_b::brightness(plain, 25).to_vec(), hex("CE 00 00 00 00 00 00 00 00 CE"));
        assert_eq!(rev_b::brightness(plain, 0).to_vec(), hex("CE 01 00 00 00 00 00 00 00 CE"));
        let dimmable = rev_b::Model { flagship: false, dimmable: true };
        assert_eq!(rev_b::brightness(dimmable, 25).to_vec(), hex("CE 3F 00 00 00 00 00 00 00 CE"));
    }

    #[test]
    fn revision_c_messages_come_in_blocks() {
        let hello = rev_c::hello();
        assert_eq!(hello.len(), 250);
        assert_eq!(hello[..12].to_vec(), hex("01 EF 69 00 00 00 01 00 00 00 C5 D3"));
        assert!(hello[12..].iter().all(|&b| b == 0));
        assert_eq!(rev_c::brightness(25)[..11].to_vec(), hex("7B EF 69 00 00 00 01 00 00 00 3F"));
        // A whole 5″ picture as four bytes a pixel: 6169 blocks.
        assert_eq!(rev_c::frame(&vec![1u8; 800 * 480 * 4]).len(), 1_542_250);
        let framed = rev_c::frame(&[7u8; 300]);
        assert_eq!(framed.len(), 500);
        assert_eq!((framed[248], framed[249], framed[250]), (7, 0, 7), "a zero after every 249 bytes");

        let m = rev_c::parse_hello(b"chs_5inch.dev1_rom1.87\0").unwrap();
        assert_eq!((m.width, m.height, m.round, m.rom, m.pixel_bytes()), (800, 480, false, Some(87), 3));
        let m = rev_c::parse_hello(b"chs_88inch.dev1_rom1.92").unwrap();
        assert_eq!((m.width, m.height, m.pixel_bytes()), (480, 1920, 4));
        let m = rev_c::parse_hello(b"chs_21inch.dev1_rom1.95").unwrap();
        assert_eq!((m.round, m.pixel_bytes()), (true, 3), "the round screen keeps three bytes");
        let odd = rev_c::parse_hello(b"chs_5inch.dev1_romx").unwrap();
        assert_eq!((odd.rom, odd.pixel_bytes()), (None, 3), "a number it doesn't give: as the older ones");
        assert_eq!(rev_c::parse_hello(b"chs_99inch.dev1_rom1.87"), None);
        assert_eq!(rev_c::parse_hello(b"garbage"), None);
        assert!(rev_c::wants_resend(b"needReSend:1|renderCnt:4"));
        assert!(!rev_c::wants_resend(b"needReSend:0|renderCnt:4"));
    }

    #[test]
    fn revision_c_updates_are_runs_of_pixels() {
        // 100×200 red pixels at (10, 20) on the 5″ panel: one run a row.
        let red = [0x00, 0x00, 0xff].repeat(100);
        let runs: Vec<(u32, &[u8])> = (0..200).map(|r| ((20 + r) * 800 + 10, &red[..])).collect();
        let framed = rev_c::update(&runs, 3, 0);
        let data: Vec<u8> = framed.chunks(250).flat_map(|b| b[..249].to_vec()).collect();
        assert!(framed.chunks(250).all(|b| b[249] == 0));
        let total = 14 + 200 * (5 + 300) + 2;
        assert_eq!(data[..3].to_vec(), hex("CC EF 69"));
        assert_eq!(u32::from_be_bytes(data[3..7].try_into().unwrap()) as usize, total - 249);
        assert_eq!(data[7..14].to_vec(), hex("00 00 00 00 00 00 00"), "then the update's number");
        assert_eq!(data[14..19].to_vec(), hex("00 3E 8A 00 64"), "index 16010, 100 pixels");
        assert_eq!(data[19..22].to_vec(), hex("00 00 FF"), "red, blue first");
        assert_eq!(data[total - 2..total].to_vec(), hex("EF 69"));
        assert_eq!(framed.len(), total.div_ceil(249) * 250);
        // Short runs: three white pixels, and one alone.
        let white = [0xffu8; 9];
        let m = rev_c::update(&[(16030, &white[..]), (16030, &white[..3])], 3, 7);
        assert_eq!(m[13], 7);
        assert_eq!(m[14..28].to_vec(), hex("00 3E 9E 00 03 FF FF FF FF FF FF FF FF FF"));
        assert_eq!(m[28..34].to_vec(), hex("80 3E 9E FF FF FF"));
        assert_eq!(m[34..36].to_vec(), hex("EF 69"));
    }
}
