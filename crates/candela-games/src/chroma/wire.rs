//! The messages Candela's game libraries send to the service: UDP datagrams to
//! `127.0.0.1:`[`PORT`], one message each, fire and forget. Games load the libraries
//! in place of a maker's own ([`Library`]): `crates/candela-chroma` for Razer's
//! `RzChromaSDK64.dll`, `crates/candela-logiled` for Logitech's LED library and
//! `crates/candela-lightfx` for Alienware's `LightFX.dll`.
//!
//! This file has no dependencies beyond `std`: the libraries include it with
//! `#[path]`, so both sides share one definition. It also holds the conversions
//! from Razer's colour layouts that its library and the REST endpoint share.
//!
//! A datagram: the library's magic ([`Library::magic`], four bytes), the sender's
//! process id (`u32`, little-endian), a kind byte and the body:
//!
//! - `1` Hello: `u16` length + UTF-8 app title (empty when the game gave none),
//!   `u16` length + UTF-8 program file name (`game.exe`). Sent on `Init`/`InitSDK`
//!   and again every few seconds while frames flow, so a restarted service learns
//!   who is talking.
//! - `2` Bye: no body (`UnInit`).
//! - `3` Frame: device byte ([`Device`]), rows, columns, then rows × columns RGB
//!   triplets, row by row. 0 × 0: the app shows nothing on that device
//!   (`CHROMA_NONE`); 1 × 1: the whole device in one colour (`CHROMA_STATIC`);
//!   otherwise one of [`Device::sizes`].
//! - `4` Event: `u16` length + UTF-8 name (`SetEventName`).
//! - `5` Effect, a timed effect over what the frames show: device byte, rows,
//!   columns (as in a frame), kind byte ([`EffectKind`]), interval in ms (`u32`, at
//!   least 1), duration in ms (`u32`; 0: until stopped), then for each cell, row by
//!   row, [`EFFECT_CELL`] bytes: 1 if the cell takes part, else 0, and two RGB
//!   triplets, the effect's first and second colour there. The service plays it from
//!   the moment it arrives, so the libraries need no timers. It takes its cells over
//!   from an effect already running there; once its duration is over, the cells show
//!   the frame again. An effect without a duration that arrives again goes on where
//!   it is instead of starting over (a flash or pulse of the same interval, a fade
//!   between the same colours), so a library may repeat it.
//! - `6` Stop: device byte, rows, columns, then for each cell 1 to end the effect
//!   running there, else 0. 1 × 1 with a 1: every effect on the device.
//! - `7` Stop all: no body. Ends every effect of the app.

/// One of Candela's game libraries.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Library {
    /// For Razer's Chroma SDK.
    Razer,
    /// For Logitech's LED SDK.
    Logitech,
    /// For Alienware's LightFX.
    LightFx,
}

impl Library {
    pub const ALL: [Library; 3] = [Library::Razer, Library::Logitech, Library::LightFx];

    /// The first bytes of its messages, which tell the service what sent them: format
    /// 1 of each. Installed libraries of older versions keep theirs.
    pub const fn magic(self) -> [u8; 4] {
        match self {
            Library::Razer => MAGIC,
            Library::Logitech => *b"CdL1",
            Library::LightFx => *b"CdA1",
        }
    }

    /// The text the library's file carries, so the service and the uninstaller can
    /// tell Candela's copies from the maker's own file (they never touch files
    /// without it).
    pub const fn marker(self) -> &'static [u8] {
        match self {
            Library::Razer => MARKER,
            Library::Logitech => b"Candela LED library: sends Logitech LED SDK lighting to Candela\0",
            Library::LightFx => b"Candela LightFX library: sends Alienware LightFX lighting to Candela\0",
        }
    }
}

/// First bytes of every message of the Chroma library: Candela Chroma, format 1.
pub const MAGIC: [u8; 4] = *b"CdC1";
/// The service's UDP port on 127.0.0.1. Below Windows' dynamic port range (49152
/// and up), which Hyper-V and WSL reserve blocks of.
pub const PORT: u16 = 47235;
/// Largest message, in bytes (a keyboard effect is 9 + 12 + 924).
pub const MAX_MESSAGE: usize = 2048;
/// Longest title or program name sent, in bytes.
pub const MAX_NAME: usize = 255;
/// The text the Chroma library carries ([`Library::marker`]), so the service can tell its copies in the system
/// folder from Razer's `RzChromaSDK64.dll` (it never touches files without it).
pub const MARKER: &[u8] = b"Candela Chroma library: sends Razer Chroma SDK lighting to Candela\0";

/// A Razer `COLORREF`/`RZCOLOR` key-override flag (`CHROMA_CUSTOM_KEY`, `Key[][]`).
pub const KEY_FLAG: u32 = 0x0100_0000;

/// The device kinds of the Chroma SDK.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Device {
    Keyboard = 1,
    Mouse = 2,
    Headset = 3,
    Mousepad = 4,
    Keypad = 5,
    ChromaLink = 6,
}

impl Device {
    pub const ALL: [Device; 6] = [
        Device::Keyboard,
        Device::Mouse,
        Device::Headset,
        Device::Mousepad,
        Device::Keypad,
        Device::ChromaLink,
    ];

    pub fn from_u8(b: u8) -> Option<Self> {
        Self::ALL.into_iter().find(|d| *d as u8 == b)
    }

    /// The grid sizes (rows, columns) a full frame of this device has: keyboards
    /// 6 × 22, mice 9 × 7, headsets 5, mousepads 15 (or 20, `CHROMA_CUSTOM2`),
    /// keypads 4 × 5 and Chroma Link 5 LEDs.
    pub fn sizes(self) -> &'static [(u8, u8)] {
        match self {
            Device::Keyboard => &[(6, 22)],
            Device::Mouse => &[(9, 7)],
            Device::Headset => &[(1, 5)],
            Device::Mousepad => &[(1, 15), (1, 20)],
            Device::Keypad => &[(4, 5)],
            Device::ChromaLink => &[(1, 5)],
        }
    }

    /// Whether `rows` × `cols` is a valid frame size: none (0 × 0), one colour
    /// (1 × 1) or a full grid.
    pub fn accepts(self, rows: u8, cols: u8) -> bool {
        (rows, cols) == (0, 0) || (rows, cols) == (1, 1) || self.sizes().contains(&(rows, cols))
    }

    /// The name the REST API uses (`/chromasdk/keyboard`).
    pub fn rest_name(self) -> &'static str {
        match self {
            Device::Keyboard => "keyboard",
            Device::Mouse => "mouse",
            Device::Headset => "headset",
            Device::Mousepad => "mousepad",
            Device::Keypad => "keypad",
            Device::ChromaLink => "chromalink",
        }
    }

    pub fn from_rest_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|d| d.rest_name() == name)
    }
}

/// How a timed effect moves between its two colours.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum EffectKind {
    /// The first colour for one interval, the second for one interval, and again.
    Flash = 1,
    /// Fades from the first colour to the second in one interval and back in the
    /// next, and again.
    Pulse = 2,
    /// Fades from the first colour to the second in one interval, then stays there.
    Fade = 3,
}

impl EffectKind {
    pub const ALL: [EffectKind; 3] = [EffectKind::Flash, EffectKind::Pulse, EffectKind::Fade];

    pub fn from_u8(b: u8) -> Option<Self> {
        Self::ALL.into_iter().find(|k| *k as u8 == b)
    }
}

/// Bytes per cell of an effect: whether it takes part, and its two colours.
pub const EFFECT_CELL: usize = 7;

/// One message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Message<'a> {
    Hello { title: &'a str, exe: &'a str },
    Bye,
    /// `rgb` holds `rows * cols` triplets, row by row.
    Frame {
        device: Device,
        rows: u8,
        cols: u8,
        rgb: &'a [u8],
    },
    Event { name: &'a str },
    /// `cells` holds `rows * cols` cells of [`EFFECT_CELL`] bytes, row by row.
    Effect {
        device: Device,
        rows: u8,
        cols: u8,
        kind: EffectKind,
        interval_ms: u32,
        duration_ms: u32,
        cells: &'a [u8],
    },
    /// `cells` holds `rows * cols` bytes, 1 for the cells whose effect ends.
    Stop {
        device: Device,
        rows: u8,
        cols: u8,
        cells: &'a [u8],
    },
    StopAll,
}

/// Why a datagram was not a valid message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WireError {
    TooShort,
    TooLong,
    BadMagic,
    UnknownKind(u8),
    UnknownDevice(u8),
    BadSize { rows: u8, cols: u8 },
    BadLength,
    NotUtf8,
    /// An effect of an unknown kind.
    UnknownEffect(u8),
    /// An effect without an interval, or a cell marked neither 0 nor 1.
    BadEffect,
}

impl std::fmt::Display for WireError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            WireError::TooShort => write!(f, "too short"),
            WireError::TooLong => write!(f, "too long"),
            WireError::BadMagic => write!(f, "not a Candela game library's message"),
            WireError::UnknownKind(k) => write!(f, "unknown message kind {k}"),
            WireError::UnknownDevice(d) => write!(f, "unknown device {d}"),
            WireError::BadSize { rows, cols } => write!(f, "unexpected frame size {rows} x {cols}"),
            WireError::BadLength => write!(f, "length does not match the content"),
            WireError::NotUtf8 => write!(f, "text is not UTF-8"),
            WireError::UnknownEffect(k) => write!(f, "unknown effect kind {k}"),
            WireError::BadEffect => write!(f, "an effect without an interval, or with a damaged cell"),
        }
    }
}

const HELLO: u8 = 1;
const BYE: u8 = 2;
const FRAME: u8 = 3;
const EVENT: u8 = 4;
const EFFECT: u8 = 5;
const STOP: u8 = 6;
const STOP_ALL: u8 = 7;

/// `s` cut to at most `max` bytes on a character boundary.
pub fn clip(s: &str, max: usize) -> &str {
    if s.len() <= max {
        return s;
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

fn put_text(out: &mut Vec<u8>, s: &str) {
    let s = clip(s, MAX_NAME);
    out.extend_from_slice(&(s.len() as u16).to_le_bytes());
    out.extend_from_slice(s.as_bytes());
}

/// `bytes` cut or padded with zeros to `n`.
fn put_exactly(out: &mut Vec<u8>, bytes: &[u8], n: usize) {
    let end = out.len() + n;
    out.extend_from_slice(&bytes[..n.min(bytes.len())]);
    out.resize(end, 0);
}

/// Writes message `msg` of `library` in process `pid` to `out` (cleared first).
///
/// Frames and effects must have a size their device [accepts](Device::accepts) and
/// as many bytes as their cells need; anything else is cut or padded with black
/// (cells that take no part) so the message stays valid.
pub fn encode(library: Library, pid: u32, msg: &Message<'_>, out: &mut Vec<u8>) {
    let size = |device: &Device, rows: u8, cols: u8| if device.accepts(rows, cols) { (rows, cols) } else { (0, 0) };
    out.clear();
    out.extend_from_slice(&library.magic());
    out.extend_from_slice(&pid.to_le_bytes());
    match msg {
        Message::Hello { title, exe } => {
            out.push(HELLO);
            put_text(out, title);
            put_text(out, exe);
        }
        Message::Bye => out.push(BYE),
        Message::Frame { device, rows, cols, rgb } => {
            let (rows, cols) = size(device, *rows, *cols);
            out.push(FRAME);
            out.extend_from_slice(&[*device as u8, rows, cols]);
            put_exactly(out, rgb, rows as usize * cols as usize * 3);
        }
        Message::Event { name } => {
            out.push(EVENT);
            put_text(out, name);
        }
        Message::Effect { device, rows, cols, kind, interval_ms, duration_ms, cells } => {
            let (rows, cols) = size(device, *rows, *cols);
            out.push(EFFECT);
            out.extend_from_slice(&[*device as u8, rows, cols, *kind as u8]);
            out.extend_from_slice(&(*interval_ms).max(1).to_le_bytes());
            out.extend_from_slice(&duration_ms.to_le_bytes());
            let at = out.len();
            put_exactly(out, cells, rows as usize * cols as usize * EFFECT_CELL);
            for cell in out[at..].chunks_exact_mut(EFFECT_CELL) {
                cell[0] = (cell[0] != 0) as u8;
            }
        }
        Message::Stop { device, rows, cols, cells } => {
            let (rows, cols) = size(device, *rows, *cols);
            out.push(STOP);
            out.extend_from_slice(&[*device as u8, rows, cols]);
            let at = out.len();
            put_exactly(out, cells, rows as usize * cols as usize);
            for cell in &mut out[at..] {
                *cell = (*cell != 0) as u8;
            }
        }
        Message::StopAll => out.push(STOP_ALL),
    }
}

fn take_text<'a>(body: &'a [u8], at: &mut usize) -> Result<&'a str, WireError> {
    let len = body.get(*at..*at + 2).ok_or(WireError::BadLength)?;
    let len = u16::from_le_bytes([len[0], len[1]]) as usize;
    if len > MAX_NAME {
        return Err(WireError::BadLength);
    }
    let bytes = body.get(*at + 2..*at + 2 + len).ok_or(WireError::BadLength)?;
    *at += 2 + len;
    std::str::from_utf8(bytes).map_err(|_| WireError::NotUtf8)
}

/// The device and size a frame, an effect or a stop starts with, and what follows.
fn take_size(body: &[u8]) -> Result<(Device, u8, u8, &[u8]), WireError> {
    let [device, rows, cols, rest @ ..] = body else {
        return Err(WireError::TooShort);
    };
    let device = Device::from_u8(*device).ok_or(WireError::UnknownDevice(*device))?;
    if !device.accepts(*rows, *cols) {
        return Err(WireError::BadSize { rows: *rows, cols: *cols });
    }
    Ok((device, *rows, *cols, rest))
}

/// Reads one datagram: the library that sent it, its process id and the message.
/// Allocates nothing.
pub fn decode(data: &[u8]) -> Result<(Library, u32, Message<'_>), WireError> {
    if data.len() > MAX_MESSAGE {
        return Err(WireError::TooLong);
    }
    if data.len() < 9 {
        return Err(WireError::TooShort);
    }
    let library = Library::ALL
        .into_iter()
        .find(|l| data[..4] == l.magic())
        .ok_or(WireError::BadMagic)?;
    let pid = u32::from_le_bytes([data[4], data[5], data[6], data[7]]);
    let body = &data[9..];
    let msg = match data[8] {
        HELLO => {
            let mut at = 0;
            let title = take_text(body, &mut at)?;
            let exe = take_text(body, &mut at)?;
            if at != body.len() {
                return Err(WireError::BadLength);
            }
            Message::Hello { title, exe }
        }
        BYE => {
            if !body.is_empty() {
                return Err(WireError::BadLength);
            }
            Message::Bye
        }
        FRAME => {
            let (device, rows, cols, rgb) = take_size(body)?;
            if rgb.len() != rows as usize * cols as usize * 3 {
                return Err(WireError::BadLength);
            }
            Message::Frame { device, rows, cols, rgb }
        }
        EVENT => {
            let mut at = 0;
            let name = take_text(body, &mut at)?;
            if at != body.len() {
                return Err(WireError::BadLength);
            }
            Message::Event { name }
        }
        EFFECT => {
            let (device, rows, cols, rest) = take_size(body)?;
            let Some((&[kind, i0, i1, i2, i3, d0, d1, d2, d3], cells)) = rest.split_first_chunk::<9>() else {
                return Err(WireError::TooShort);
            };
            let kind = EffectKind::from_u8(kind).ok_or(WireError::UnknownEffect(kind))?;
            let interval_ms = u32::from_le_bytes([i0, i1, i2, i3]);
            let duration_ms = u32::from_le_bytes([d0, d1, d2, d3]);
            if cells.len() != rows as usize * cols as usize * EFFECT_CELL {
                return Err(WireError::BadLength);
            }
            if interval_ms == 0 || cells.chunks_exact(EFFECT_CELL).any(|c| c[0] > 1) {
                return Err(WireError::BadEffect);
            }
            Message::Effect { device, rows, cols, kind, interval_ms, duration_ms, cells }
        }
        STOP => {
            let (device, rows, cols, cells) = take_size(body)?;
            if cells.len() != rows as usize * cols as usize {
                return Err(WireError::BadLength);
            }
            if cells.iter().any(|c| *c > 1) {
                return Err(WireError::BadEffect);
            }
            Message::Stop { device, rows, cols, cells }
        }
        STOP_ALL => {
            if !body.is_empty() {
                return Err(WireError::BadLength);
            }
            Message::StopAll
        }
        k => return Err(WireError::UnknownKind(k)),
    };
    Ok((library, pid, msg))
}

/// A Razer colour (`0x00BBGGRR`, as Windows' `COLORREF`) as RGB.
pub fn colorref_rgb(c: u32) -> [u8; 3] {
    [c as u8, (c >> 8) as u8, (c >> 16) as u8]
}

/// Appends Razer colours as RGB triplets.
pub fn push_rgb(out: &mut Vec<u8>, colors: impl IntoIterator<Item = u32>) {
    for c in colors {
        out.extend_from_slice(&colorref_rgb(c));
    }
}

/// `CHROMA_CUSTOM_KEY`: where `key` carries [`KEY_FLAG`], its colour replaces the
/// grid's.
pub fn with_key(color: u32, key: u32) -> u32 {
    if key & KEY_FLAG != 0 { key & 0x00FF_FFFF } else { color }
}

/// Keyboard grid sizes: the 6 × 22 key grid and the extended 8 × 24 grid of
/// `CHROMA_CUSTOM2` (keyboards with LEDs beyond the keys).
pub const KEYBOARD_ROWS: usize = 6;
pub const KEYBOARD_COLS: usize = 22;
pub const EXTENDED_ROWS: usize = 8;
pub const EXTENDED_COLS: usize = 24;

/// The 6 × 22 key grid of a `CHROMA_CUSTOM2` keyboard effect: its extended
/// 8 × 24 grid with the key grid one cell in from the edge on each side
/// (row r, column c of the keys is r + 1, c + 1) [guess: Razer documents neither
/// the extended layout nor its relation to the keys], under the effect's key
/// overrides ([`KEY_FLAG`]).
pub fn keyboard_from_extended(colors: &[u32], keys: &[u32]) -> [u32; KEYBOARD_ROWS * KEYBOARD_COLS] {
    let mut out = [0u32; KEYBOARD_ROWS * KEYBOARD_COLS];
    for r in 0..KEYBOARD_ROWS {
        for c in 0..KEYBOARD_COLS {
            let ext = colors.get((r + 1) * EXTENDED_COLS + c + 1).copied().unwrap_or(0);
            let key = keys.get(r * KEYBOARD_COLS + c).copied().unwrap_or(0);
            out[r * KEYBOARD_COLS + c] = with_key(ext, key);
        }
    }
    out
}

/// Mouse grid size (`CHROMA_CUSTOM2`): 9 rows × 7 columns.
pub const MOUSE_ROWS: usize = 9;
pub const MOUSE_COLS: usize = 7;

/// Where an LED of the old mouse layout (`Mouse::RZLED`, the 30 colours of
/// `CHROMA_CUSTOM`) sits on the 9 × 7 grid: scroll wheel, logo, backlight and the
/// two side strips of seven, left (`SIDE_STRIP1..7`) then right [guess from the
/// order of the two layouts' names].
pub fn mouse_led_cell(led: usize) -> Option<(usize, usize)> {
    match led {
        1 => Some((2, 3)),
        2 => Some((7, 3)),
        3 => Some((4, 3)),
        4..=10 => Some((led - 3, 0)),
        11..=17 => Some((led - 10, 6)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round_trip(msg: Message<'_>) {
        let mut buf = Vec::new();
        for library in Library::ALL {
            encode(library, 4242, &msg, &mut buf);
            assert_eq!(decode(&buf), Ok((library, 4242, msg.clone())));
        }
    }

    #[test]
    fn messages_survive_the_trip() {
        round_trip(Message::Hello { title: "Game – ünïcode", exe: "game.exe" });
        round_trip(Message::Hello { title: "", exe: "" });
        round_trip(Message::Bye);
        round_trip(Message::Event { name: "Explosion" });
        let rgb: Vec<u8> = (0..6 * 22 * 3).map(|i| i as u8).collect();
        round_trip(Message::Frame { device: Device::Keyboard, rows: 6, cols: 22, rgb: &rgb });
        round_trip(Message::Frame { device: Device::Mouse, rows: 1, cols: 1, rgb: &[1, 2, 3] });
        round_trip(Message::Frame { device: Device::ChromaLink, rows: 0, cols: 0, rgb: &[] });
        round_trip(Message::Frame { device: Device::Mousepad, rows: 1, cols: 20, rgb: &[9; 60] });
        let cells: Vec<u8> = (0..6 * 22 * EFFECT_CELL).map(|i| if i % EFFECT_CELL == 0 { 1 } else { i as u8 }).collect();
        let effect = Message::Effect {
            device: Device::Keyboard,
            rows: 6,
            cols: 22,
            kind: EffectKind::Pulse,
            interval_ms: 300,
            duration_ms: 6000,
            cells: &cells,
        };
        let mut buf = Vec::new();
        encode(Library::Logitech, 1, &effect, &mut buf);
        assert!(buf.len() <= MAX_MESSAGE);
        round_trip(effect);
        round_trip(Message::Stop { device: Device::Headset, rows: 1, cols: 5, cells: &[1, 0, 0, 1, 1] });
        round_trip(Message::StopAll);
    }

    #[test]
    fn encoding_keeps_frames_valid() {
        let mut buf = Vec::new();
        // Wrong size: sent as "nothing".
        encode(Library::Razer, 1, &Message::Frame { device: Device::Mouse, rows: 6, cols: 22, rgb: &[0; 396] }, &mut buf);
        assert_eq!(decode(&buf).unwrap().2, Message::Frame { device: Device::Mouse, rows: 0, cols: 0, rgb: &[] });
        // Short colour data: padded with black.
        encode(Library::Razer, 1, &Message::Frame { device: Device::Headset, rows: 1, cols: 5, rgb: &[255; 6] }, &mut buf);
        let Message::Frame { rgb, .. } = decode(&buf).unwrap().2 else { panic!() };
        assert_eq!(rgb.len(), 15);
        assert_eq!(&rgb[..6], &[255; 6]);
        assert_eq!(&rgb[6..], &[0; 9]);
        // An effect's interval is at least 1 ms and its cells are marked 0 or 1.
        let odd = Message::Effect {
            device: Device::Mouse,
            rows: 1,
            cols: 1,
            kind: EffectKind::Fade,
            interval_ms: 0,
            duration_ms: 0,
            cells: &[7, 1, 2, 3],
        };
        encode(Library::LightFx, 1, &odd, &mut buf);
        let Message::Effect { interval_ms, cells, .. } = decode(&buf).unwrap().2 else { panic!() };
        assert_eq!((interval_ms, cells), (1, &[1, 1, 2, 3, 0, 0, 0][..]));
        // Long names are cut on a character boundary.
        let long = "é".repeat(200);
        encode(Library::Razer, 1, &Message::Hello { title: &long, exe: "x" }, &mut buf);
        let Message::Hello { title, .. } = decode(&buf).unwrap().2 else { panic!() };
        assert!(title.len() <= MAX_NAME && title.chars().all(|c| c == 'é'));
    }

    #[test]
    fn bad_datagrams_are_refused() {
        assert_eq!(decode(b"CdC1"), Err(WireError::TooShort));
        assert_eq!(decode(b"XXXX\0\0\0\0\x02"), Err(WireError::BadMagic));
        assert_eq!(decode(b"CdC1\0\0\0\0\x09"), Err(WireError::UnknownKind(9)));
        assert_eq!(decode(b"CdC1\0\0\0\0\x02x"), Err(WireError::BadLength));
        assert_eq!(decode(b"CdC1\0\0\0\0\x03\x07\x01\x01abc"), Err(WireError::UnknownDevice(7)));
        assert_eq!(decode(b"CdC1\0\0\0\0\x03\x01\x02\x02"), Err(WireError::BadSize { rows: 2, cols: 2 }));
        assert_eq!(decode(b"CdC1\0\0\0\0\x03\x01\x01\x01ab"), Err(WireError::BadLength));
        assert_eq!(decode(b"CdC1\0\0\0\0\x01\x05\x00ab"), Err(WireError::BadLength));
        assert_eq!(decode(b"CdC1\0\0\0\0\x04\x02\x00\xff\xfe"), Err(WireError::NotUtf8));
        let effect = |kind: u8, interval: u8, part: u8| {
            let mut d = b"CdL1\0\0\0\0\x05\x02\x01\x01".to_vec();
            d.extend_from_slice(&[kind, interval, 0, 0, 0, 0, 0, 0, 0, part, 1, 2, 3, 4, 5, 6]);
            d
        };
        assert!(decode(&effect(1, 1, 1)).is_ok());
        assert_eq!(decode(&effect(9, 1, 1)), Err(WireError::UnknownEffect(9)));
        assert_eq!(decode(&effect(1, 0, 1)), Err(WireError::BadEffect));
        assert_eq!(decode(&effect(1, 1, 2)), Err(WireError::BadEffect));
        assert_eq!(decode(&effect(1, 1, 1)[..20]), Err(WireError::TooShort));
        assert_eq!(decode(&effect(1, 1, 1)[..25]), Err(WireError::BadLength));
        assert_eq!(decode(b"CdA1\0\0\0\0\x06\x02\x01\x01\x02"), Err(WireError::BadEffect));
        assert_eq!(decode(b"CdA1\0\0\0\0\x06\x02\x01\x01"), Err(WireError::BadLength));
        assert_eq!(decode(b"CdA1\0\0\0\0\x07x"), Err(WireError::BadLength));
        assert_eq!(decode(&[0u8; MAX_MESSAGE + 1]), Err(WireError::TooLong));
    }

    #[test]
    fn libraries_are_told_apart() {
        for (i, a) in Library::ALL.iter().enumerate() {
            for b in &Library::ALL[..i] {
                assert_ne!(a.magic(), b.magic());
                assert!(!a.marker().windows(b.marker().len()).any(|w| w == b.marker()));
                assert!(!b.marker().windows(a.marker().len()).any(|w| w == a.marker()));
            }
        }
        // What libraries installed by older versions send and carry.
        assert_eq!(Library::Razer.magic(), *b"CdC1");
        assert_eq!(Library::Razer.marker(), b"Candela Chroma library: sends Razer Chroma SDK lighting to Candela\0");
    }

    #[test]
    fn razer_colours_convert() {
        assert_eq!(colorref_rgb(0x00FF_8040), [0x40, 0x80, 0xFF]);
        assert_eq!(with_key(0x0000_00FF, 0x0100_FF00), 0x0000_FF00);
        assert_eq!(with_key(0x0000_00FF, 0x0000_FF00), 0x0000_00FF);
        let mut colors = vec![0u32; EXTENDED_ROWS * EXTENDED_COLS];
        colors[EXTENDED_COLS + 1] = 0x11; // key row 0, column 0
        colors[6 * EXTENDED_COLS + 22] = 0x22; // key row 5, column 21
        colors[0] = 0x99; // the border, not a key
        let mut keys = vec![0u32; KEYBOARD_ROWS * KEYBOARD_COLS];
        keys[KEYBOARD_COLS + 2] = KEY_FLAG | 0x33; // row 1, column 2
        let grid = keyboard_from_extended(&colors, &keys);
        assert_eq!(grid[0], 0x11);
        assert_eq!(grid[5 * KEYBOARD_COLS + 21], 0x22);
        assert_eq!(grid[KEYBOARD_COLS + 2], 0x33);
        assert!(!grid.contains(&0x99));
        assert_eq!(mouse_led_cell(2), Some((7, 3)));
        assert_eq!(mouse_led_cell(4), Some((1, 0)));
        assert_eq!(mouse_led_cell(17), Some((7, 6)));
        assert_eq!(mouse_led_cell(0), None);
        assert_eq!(mouse_led_cell(18), None);
    }

    #[test]
    fn devices_have_rest_names() {
        for d in Device::ALL {
            assert_eq!(Device::from_rest_name(d.rest_name()), Some(d));
            assert_eq!(Device::from_u8(d as u8), Some(d));
            assert!(d.accepts(0, 0) && d.accepts(1, 1));
        }
        assert!(!Device::Keyboard.accepts(8, 24));
        assert!(Device::Mousepad.accepts(1, 20));
    }
}
