//! Game lighting: what a game shows through a lighting SDK Candela stands in for
//! ([`LightingSdk`]: Razer's Chroma SDK and other makers'), mapped onto the user's
//! devices. Every source's lighting arrives in the shape of Razer's:
//!
//! A Chroma app lights device *kinds*, not devices: a 6 × 22 keyboard grid, a 9 × 7
//! mouse grid, 5 headset LEDs, 15 or 20 mousepad LEDs, a 4 × 5 keypad and 5 "Chroma
//! Link" LEDs for everything else. The service collects the current grids of the app
//! in charge into a [`ChromaFrame`] (see `candela-games`' `chroma` module) and hands
//! it to the engine with [`Engine::set_chroma`](crate::Engine::set_chroma), which
//! draws it over the scene on every device that takes game effects:
//!
//! - keyboards: each key from its cell of the keyboard grid, found by the key's name
//!   ([`razer_key`]) or else by where it sits on the keyboard;
//! - mice: by position on the mouse grid (a one-LED mouse shows the logo);
//! - headsets and mousepads: their LEDs along the app's LEDs;
//! - everything else (fans, RAM, the board, the GPU, strips): the app's ambient
//!   colour ([`ChromaFrame::ambient`]): Chroma Link's first LED, which Razer meant as
//!   the main colour, or else the average of what the app lights. Lighting Candela draws
//!   itself for a game has more to show there: a small picture ([`ChromaFrame::rest`])
//!   that each fan, strip or module shows whole, each LED the cell it sits at.
//!
//! A device kind the app doesn't light shows the ambient colour too, and with no
//! ambient colour the scene shows through. An app may also light only part of a device
//! ([`ChromaGrid::over`]): the scene shows everywhere else.

use crate::color::{Color, Rgb};
use crate::device::{DeviceKind, ZoneInfo};
use crate::layout::LedPoint;
use serde::{Deserialize, Serialize};

/// A maker's lighting SDK that Candela stands in for, so games that support it light
/// the user's devices.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LightingSdk {
    /// Razer's Chroma SDK.
    #[default]
    Razer,
    /// Corsair's CUE/iCUE SDK.
    Corsair,
    /// Logitech's LED Illumination SDK.
    Logitech,
    /// Alienware's LightFX.
    #[serde(rename = "lightfx")]
    LightFx,
    /// SteelSeries' GameSense.
    #[serde(rename = "steelseries")]
    SteelSeries,
    /// ASUS' Aura Ready Game SDK.
    Asus,
}

impl LightingSdk {
    /// Every source, in the order one wins over the next by default.
    pub const ALL: [LightingSdk; 6] = [
        LightingSdk::Razer,
        LightingSdk::Corsair,
        LightingSdk::Logitech,
        LightingSdk::SteelSeries,
        LightingSdk::Asus,
        LightingSdk::LightFx,
    ];

    /// Its id in the settings and the API.
    pub fn id(self) -> &'static str {
        match self {
            LightingSdk::Razer => "razer",
            LightingSdk::Corsair => "corsair",
            LightingSdk::Logitech => "logitech",
            LightingSdk::LightFx => "lightfx",
            LightingSdk::SteelSeries => "steelseries",
            LightingSdk::Asus => "asus",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.id() == id)
    }

    /// What lights a device while a game of this source does, in a few words for the
    /// user.
    pub(crate) fn lights_it(self) -> &'static str {
        match self {
            LightingSdk::Razer => "a Razer Chroma game lights it",
            LightingSdk::Corsair => "a Corsair iCUE game lights it",
            LightingSdk::Logitech => "a Logitech LED game lights it",
            LightingSdk::LightFx => "an Alienware LightFX game lights it",
            LightingSdk::SteelSeries => "a SteelSeries GameSense game lights it",
            LightingSdk::Asus => "an ASUS Aura game lights it",
        }
    }
}

/// A device kind of the Chroma SDK.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ChromaDevice {
    Keyboard,
    Mouse,
    Headset,
    Mousepad,
    Keypad,
    ChromaLink,
}

impl ChromaDevice {
    pub const ALL: [ChromaDevice; 6] = [
        ChromaDevice::Keyboard,
        ChromaDevice::Mouse,
        ChromaDevice::Headset,
        ChromaDevice::Mousepad,
        ChromaDevice::Keypad,
        ChromaDevice::ChromaLink,
    ];

    fn index(self) -> usize {
        self as usize
    }

    /// The full grid size (rows, columns); mousepads also come with 20 LEDs.
    pub fn size(self) -> (u8, u8) {
        match self {
            ChromaDevice::Keyboard => (6, 22),
            ChromaDevice::Mouse => (9, 7),
            ChromaDevice::Headset => (1, 5),
            ChromaDevice::Mousepad => (1, 15),
            ChromaDevice::Keypad => (4, 5),
            ChromaDevice::ChromaLink => (1, 5),
        }
    }
}

/// What an app shows on one device kind: colours row by row. A 1 × 1 grid is one
/// colour for the whole device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChromaGrid {
    rows: u8,
    cols: u8,
    cells: Vec<Rgb>,
    /// How much of the scene each cell covers, 0 to 255; empty when all cover all of it.
    covers: Vec<u8>,
}

impl ChromaGrid {
    /// A grid; `cells` is cut or padded with black to `rows * cols`. An empty size
    /// becomes 1 × 1 black.
    pub fn new(rows: u8, cols: u8, mut cells: Vec<Rgb>) -> Self {
        let (rows, cols) = if rows == 0 || cols == 0 { (1, 1) } else { (rows, cols) };
        cells.resize(rows as usize * cols as usize, Rgb::BLACK);
        Self { rows, cols, cells, covers: Vec::new() }
    }

    /// A grid that lies over the scene: each cell with how much of the scene it covers,
    /// 0 (only the scene shows) to 255 (only the colour). Missing cells cover nothing.
    pub fn over(rows: u8, cols: u8, cells: impl IntoIterator<Item = (Rgb, u8)>) -> Self {
        let (cells, mut covers): (Vec<Rgb>, Vec<u8>) = cells.into_iter().unzip();
        let mut grid = Self::new(rows, cols, cells);
        covers.resize(grid.cells.len(), 0);
        if covers.iter().any(|c| *c != u8::MAX) {
            grid.covers = covers;
        }
        grid
    }

    /// One colour for the whole device.
    pub fn fill(color: Rgb) -> Self {
        Self::new(1, 1, vec![color])
    }

    pub fn rows(&self) -> u8 {
        self.rows
    }

    pub fn cols(&self) -> u8 {
        self.cols
    }

    pub fn cells(&self) -> &[Rgb] {
        &self.cells
    }

    /// The colour at `row`, `col` of a grid of the device's full size: a 1 × 1 grid
    /// has its colour everywhere; outside the grid is black.
    pub fn at(&self, row: usize, col: usize) -> Rgb {
        if self.cells.len() == 1 {
            return self.cells[0];
        }
        if row >= self.rows as usize || col >= self.cols as usize {
            return Rgb::BLACK;
        }
        self.cells[row * self.cols as usize + col]
    }

    /// How much of the scene the cell at `row`, `col` covers, 0 to 255. Outside the grid
    /// all of it, as [`Self::at`] is black there.
    pub fn cover(&self, row: usize, col: usize) -> u8 {
        let i = if self.cells.len() == 1 { 0 } else { row * self.cols as usize + col };
        let outside = self.cells.len() > 1 && (row >= self.rows as usize || col >= self.cols as usize);
        if outside { u8::MAX } else { self.cover_of(i) }
    }

    fn cover_of(&self, i: usize) -> u8 {
        self.covers.get(i).copied().unwrap_or(u8::MAX)
    }

    /// The colour a fraction `u` (0..=1) along the grid's cells.
    pub fn along(&self, u: f32) -> Rgb {
        self.cells[self.index_along(u)]
    }

    fn index_along(&self, u: f32) -> usize {
        let n = self.cells.len();
        ((u.clamp(0.0, 1.0) * n as f32) as usize).min(n - 1)
    }

    /// Whether it shows no light: every cell is black or leaves the scene as it is.
    pub fn is_dark(&self) -> bool {
        self.cells.iter().enumerate().all(|(i, c)| *c == Rgb::BLACK || self.cover_of(i) == 0)
    }
}

/// A grid's colour and how much of the scene it covers, 0 to 1; `None` for nothing.
fn covering(color: Rgb, cover: u8) -> Option<(Rgb, f32)> {
    (cover > 0).then(|| (color, f32::from(cover) / 255.0))
}

/// The lighting of one Chroma app: a grid per device kind it lights.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChromaFrame {
    /// The app's name, for logs and the status page.
    pub app: String,
    /// The SDK the app uses.
    pub source: LightingSdk,
    grids: [Option<ChromaGrid>; 6],
    rest: Option<ChromaGrid>,
}

impl ChromaFrame {
    pub fn new(app: impl Into<String>) -> Self {
        Self {
            app: app.into(),
            source: LightingSdk::default(),
            grids: Default::default(),
            rest: None,
        }
    }

    /// Sets (or with `None` clears) what the app shows on `device`.
    pub fn set(&mut self, device: ChromaDevice, grid: Option<ChromaGrid>) {
        self.grids[device.index()] = grid;
    }

    pub fn grid(&self, device: ChromaDevice) -> Option<&ChromaGrid> {
        self.grids[device.index()].as_ref()
    }

    /// The rows and columns of [`Self::rest`].
    pub const REST_SIZE: (u8, u8) = (8, 8);

    /// Sets (or with `None` clears) the picture for the devices without a Chroma kind of
    /// their own, [`Self::REST_SIZE`] cells.
    pub fn set_rest(&mut self, grid: Option<ChromaGrid>) {
        self.rest = grid;
    }

    /// What each zone of a device without a Chroma kind of its own shows, if it is more
    /// than the ambient colour.
    pub fn rest(&self) -> Option<&ChromaGrid> {
        self.rest.as_ref()
    }

    /// Whether the app shows only black (or nothing).
    pub fn is_dark(&self) -> bool {
        self.grids.iter().flatten().chain(&self.rest).all(ChromaGrid::is_dark)
    }

    /// The device kinds the app lights.
    pub fn devices(&self) -> Vec<ChromaDevice> {
        ChromaDevice::ALL.into_iter().filter(|d| self.grid(*d).is_some()).collect()
    }

    /// Whether the app lights nothing.
    pub fn is_empty(&self) -> bool {
        self.rest.is_none() && self.grids.iter().all(Option::is_none)
    }

    /// The colour for devices without a Chroma kind of their own (fans, RAM, the
    /// board): Chroma Link's first LED (Razer's "main colour"), else the average of
    /// the lit cells of what the app shows, brighter cells counting more (so a dark
    /// keyboard with a few red keys gives red, not near-black); black when it all is
    /// dark. `None` when the app lights nothing.
    pub fn ambient(&self) -> Option<Rgb> {
        if let Some(link) = self.grid(ChromaDevice::ChromaLink) {
            return (link.cover(0, 0) > 0).then(|| link.at(0, 0));
        }
        let mut sum = [0.0f32; 3];
        let mut weight = 0.0f32;
        let mut any = false;
        for d in [
            ChromaDevice::Keyboard,
            ChromaDevice::Mouse,
            ChromaDevice::Mousepad,
            ChromaDevice::Headset,
            ChromaDevice::Keypad,
        ] {
            let Some(grid) = self.grid(d) else {
                continue;
            };
            for (i, &c) in grid.cells().iter().enumerate() {
                let cover = grid.cover_of(i);
                if cover == 0 {
                    continue;
                }
                any = true;
                let lin = Color::from_rgb8(c);
                let w = lin.luminance() * f32::from(cover) / 255.0;
                sum[0] += lin.r * w;
                sum[1] += lin.g * w;
                sum[2] += lin.b * w;
                weight += w;
            }
        }
        if !any {
            return None;
        }
        if weight <= 1e-6 {
            return Some(Rgb::BLACK);
        }
        Some(Color::rgb(sum[0] / weight, sum[1] / weight, sum[2] / weight).to_rgb8())
    }
}

/// Where an LED takes its Chroma colour from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ChromaSource {
    /// Not lit by Chroma apps (its device takes no game effects).
    Off,
    /// The app's ambient colour, or this cell of the picture it has for such devices.
    Ambient { row: u8, col: u8 },
    /// A cell of a device kind's grid.
    Cell { device: ChromaDevice, row: u8, col: u8 },
    /// A fraction along a device kind's LEDs (headsets, mousepads).
    Along { device: ChromaDevice, u: f32 },
}

impl ChromaSource {
    /// The colour for this LED in `frame` (`ambient` is `frame.ambient()`) and how much
    /// of the scene it covers (0 to 1), or `None` to leave the LED to the scene.
    pub fn color(self, frame: &ChromaFrame, ambient: Option<Rgb>) -> Option<(Rgb, f32)> {
        let ambient = ambient.map(|c| (c, 1.0));
        let cell = |g: &ChromaGrid, row: u8, col: u8| {
            let (row, col) = (row as usize, col as usize);
            covering(g.at(row, col), g.cover(row, col))
        };
        match self {
            ChromaSource::Off => None,
            ChromaSource::Ambient { row, col } => frame.rest().map_or(ambient, |g| cell(g, row, col)),
            ChromaSource::Cell { device, row, col } => frame.grid(device).map_or(ambient, |g| cell(g, row, col)),
            ChromaSource::Along { device, u } => frame.grid(device).map_or(ambient, |g| {
                let i = g.index_along(u);
                covering(g.cells[i], g.cover_of(i))
            }),
        }
    }
}

/// One device as the mapping needs it.
pub struct ChromaTarget<'a> {
    pub kind: DeviceKind,
    pub zones: &'a [ZoneInfo],
    /// Takes game effects (the device's "Game effects" switch).
    pub enabled: bool,
    /// Its LEDs in its own space (see [`crate::layout::device_space_points`]).
    pub leds: &'a [LedPoint],
}

/// Where each LED of each device takes its Chroma colour from, in LED order.
pub fn chroma_map(targets: &[ChromaTarget<'_>]) -> Vec<ChromaSource> {
    let mut out = Vec::new();
    for t in targets {
        let start = out.len();
        out.extend(device_map(t));
        debug_assert_eq!(out.len() - start, t.leds.len());
    }
    out
}

/// The Chroma sources of one device's LEDs, as [`chroma_map`] for one device.
fn device_map(t: &ChromaTarget<'_>) -> Vec<ChromaSource> {
    let n = t.leds.len();
    if !t.enabled {
        return vec![ChromaSource::Off; n];
    }
    let bounds = Bounds::of(t.leds);
    let name = |p: &LedPoint| {
        t.zones
            .get(p.zone as usize)
            .and_then(|z| z.led_names.get(p.index as usize))
            .map(String::as_str)
    };
    let grid = |device: ChromaDevice, p: &LedPoint, first_col: u8| {
        let (rows, cols) = device.size();
        let (x, y) = bounds.unit(p);
        let row = ((y * rows as f32) as u8).min(rows - 1);
        let span = cols - first_col;
        let col = first_col + ((x * span as f32) as u8).min(span - 1);
        ChromaSource::Cell { device, row, col }
    };
    match t.kind {
        DeviceKind::Keyboard => t
            .leds
            .iter()
            .map(|p| match name(p).and_then(razer_key) {
                Some((row, col)) => ChromaSource::Cell {
                    device: ChromaDevice::Keyboard,
                    row,
                    col,
                },
                // Column 0 holds macro keys most keyboards lack: start at 1.
                None => grid(ChromaDevice::Keyboard, p, 1),
            })
            .collect(),
        DeviceKind::Mouse => t
            .leds
            .iter()
            .map(|p| {
                let named = name(p).map(normalize).and_then(|s| match s.as_str() {
                    "logo" => Some((7, 3)),
                    "scrollwheel" | "wheel" | "scroll" => Some((2, 3)),
                    "backlight" => Some((4, 3)),
                    _ => None,
                });
                match named {
                    Some((row, col)) => ChromaSource::Cell {
                        device: ChromaDevice::Mouse,
                        row,
                        col,
                    },
                    // A single LED is (nearly always) the logo.
                    None if n == 1 => ChromaSource::Cell {
                        device: ChromaDevice::Mouse,
                        row: 7,
                        col: 3,
                    },
                    None => grid(ChromaDevice::Mouse, p, 0),
                }
            })
            .collect(),
        DeviceKind::Headset | DeviceKind::Mousepad => {
            let device = if t.kind == DeviceKind::Headset {
                ChromaDevice::Headset
            } else {
                ChromaDevice::Mousepad
            };
            (0..n)
                .map(|i| ChromaSource::Along {
                    device,
                    u: if n <= 1 { 0.0 } else { i as f32 / (n - 1) as f32 },
                })
                .collect()
        }
        _ => rest_map(t.leds),
    }
}

/// The cells of [`ChromaFrame::rest`] for the LEDs of a fan, a strip, a memory module:
/// each zone shows the whole picture. LEDs in a line show it from corner to corner, so
/// what changes from top to bottom or from side to side does so along the line.
fn rest_map(leds: &[LedPoint]) -> Vec<ChromaSource> {
    let (rows, cols) = ChromaFrame::REST_SIZE;
    let mut zones: Vec<(u16, Bounds)> = Vec::new();
    for p in leds {
        if !zones.iter().any(|(z, _)| *z == p.zone) {
            let own: Vec<LedPoint> = leds.iter().filter(|q| q.zone == p.zone).copied().collect();
            zones.push((p.zone, Bounds::of(&own)));
        }
    }
    leds.iter()
        .map(|p| {
            let (x, y) = zones.iter().find(|(z, _)| *z == p.zone).map_or((0.5, 0.5), |(_, b)| {
                let (x, y) = b.unit(p);
                if b.h < b.w * 0.05 {
                    (x, x)
                } else if b.w < b.h * 0.05 {
                    (y, y)
                } else {
                    (x, y)
                }
            });
            ChromaSource::Ambient {
                row: (y * f32::from(rows)) as u8,
                col: (x * f32::from(cols)) as u8,
            }
        })
        .collect()
}

/// The box around a device's LEDs, to place them on a grid.
struct Bounds {
    x0: f32,
    y0: f32,
    w: f32,
    h: f32,
}

impl Bounds {
    fn of(leds: &[LedPoint]) -> Self {
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for p in leds {
            x0 = x0.min(p.x);
            y0 = y0.min(p.y);
            x1 = x1.max(p.x);
            y1 = y1.max(p.y);
        }
        if leds.is_empty() {
            return Self { x0: 0.0, y0: 0.0, w: 1.0, h: 1.0 };
        }
        Self {
            x0,
            y0,
            w: x1 - x0,
            h: y1 - y0,
        }
    }

    /// The LED's position in the box, 0..=1 (0.5 along a side the LEDs don't span).
    fn unit(&self, p: &LedPoint) -> (f32, f32) {
        // Slightly inside the far edge, so the last row and column get LEDs too.
        let f = |v: f32, lo: f32, span: f32| {
            if span < 1e-6 { 0.5 } else { ((v - lo) / span).clamp(0.0, 1.0) * 0.9999 }
        };
        (f(p.x, self.x0, self.w), f(p.y, self.y0, self.h))
    }
}

/// A key name in the form the table uses: lower case, without spaces and without
/// OpenRGB's `Key: ` prefix; number pad keys start with `kp`.
pub(crate) fn normalize(name: &str) -> String {
    let mut s = name.trim().to_lowercase();
    if let Some(rest) = s.strip_prefix("key:") {
        s = rest.to_string();
    }
    for long in ["number pad", "numpad", "keypad"] {
        s = s.replace(long, "kp");
    }
    s.retain(|c| !c.is_whitespace());
    s
}

/// The cell (row, column) of a key on Razer's 6 × 22 keyboard grid, from the key's
/// name as Candela's keyboard drawings (`"Left Shift"`, `"KP 7"`) or OpenRGB
/// (`"Key: Number Pad 7"`) give it. Positions follow Razer's key table (row in the
/// high byte of each `RZKEY` value, column in the low byte). Keys Razer's grid lacks
/// take the nearest free cell: Right Win the Menu key's, and the four keys above a
/// number pad row 0's last four cells.
pub fn razer_key(name: &str) -> Option<(u8, u8)> {
    let s = normalize(name);
    let s = s.as_str();
    let letter = |row: u8, keys: &str, first: u8| {
        keys.find(s).filter(|_| s.len() == 1).map(|i| (row, first + i as u8))
    };
    if let Some(cell) = letter(2, "qwertyuiop", 2)
        .or_else(|| letter(3, "asdfghjkl", 2))
        .or_else(|| letter(4, "zxcvbnm", 3))
        .or_else(|| letter(1, "123456789", 2))
    {
        return Some(cell);
    }
    if let Some(n) = s.strip_prefix('f').and_then(|d| d.parse::<u8>().ok()) {
        return match n {
            1..=12 => Some((0, n + 2)),
            13..=16 => Some((0, n + 5)),
            _ => None,
        };
    }
    if let Some(d) = s.strip_prefix("kp").and_then(|d| d.parse::<u8>().ok()) {
        return match d {
            0 => Some((5, 19)),
            1..=3 => Some((4, 17 + d)),
            4..=6 => Some((3, 14 + d)),
            7..=9 => Some((2, 11 + d)),
            _ => None,
        };
    }
    Some(match s {
        "esc" | "escape" => (0, 1),
        "print" | "printscreen" | "prtsc" | "prtscn" | "prtscr" => (0, 15),
        "scrolllock" | "scroll" | "scrlk" | "cortana" => (0, 16),
        "pause" | "pause/break" | "break" | "rgbmod+" => (0, 17),
        "logo" => (0, 20),
        "`" | "~" | "grave" | "backtick" | "tilde" => (1, 1),
        "0" => (1, 11),
        "-" | "minus" => (1, 12),
        "=" | "equals" | "equal" => (1, 13),
        "backspace" | "bksp" => (1, 14),
        "insert" | "ins" => (1, 15),
        "home" => (1, 16),
        "pageup" | "pgup" => (1, 17),
        "numlock" | "numlk" => (1, 18),
        "kp/" | "kpdivide" | "kpslash" => (1, 19),
        "kp*" | "kpmultiply" | "kpasterisk" => (1, 20),
        "kp-" | "kpminus" | "kpsubtract" => (1, 21),
        "tab" => (2, 1),
        "[" | "leftbracket" => (2, 12),
        "]" | "rightbracket" => (2, 13),
        "\\" | "\\(ansi)" | "backslash" => (2, 14),
        "delete" | "del" => (2, 15),
        "end" => (2, 16),
        "pagedown" | "pgdn" => (2, 17),
        "kp+" | "kpplus" | "kpadd" => (2, 21),
        "capslock" | "caps" => (3, 1),
        ";" | "semicolon" => (3, 11),
        "'" | "quote" | "apostrophe" => (3, 12),
        "#" | "#(iso)" | "iso#" => (3, 13),
        "enter" | "return" | "enter(iso)" => (3, 14),
        "leftshift" | "lshift" | "shift" => (4, 1),
        "\\(iso)" | "iso\\" => (4, 2),
        "," | "comma" => (4, 10),
        "." | "period" | "dot" => (4, 11),
        "/" | "slash" => (4, 12),
        "rightshift" | "rshift" => (4, 14),
        "up" | "uparrow" => (4, 16),
        "kpenter" => (4, 21),
        "leftctrl" | "lctrl" | "leftcontrol" | "ctrl" | "control" => (5, 1),
        "leftwin" | "lwin" | "leftwindows" | "win" | "windows" | "leftsuper" | "super" => (5, 2),
        "leftalt" | "lalt" | "alt" => (5, 3),
        "space" | "spacebar" => (5, 7),
        "rightalt" | "ralt" | "altgr" => (5, 11),
        "fn" | "fn(mo)" | "rightfn" => (5, 12),
        "menu" | "rightmenu" | "application" | "app" | "rightwin" | "rwin" | "rightwindows" => (5, 13),
        "rightctrl" | "rctrl" | "rightcontrol" => (5, 14),
        "left" | "leftarrow" => (5, 15),
        "down" | "downarrow" => (5, 16),
        "right" | "rightarrow" => (5, 17),
        "kp." | "kpdecimal" | "kpdel" | "kpperiod" => (5, 20),
        _ => return None,
    })
}

/// How the engine blends Chroma lighting in and out: it fades in over a quarter
/// second when an app starts lighting and out over 0.6 s when it stops, so a game
/// starting or quitting doesn't snap every LED.
#[derive(Debug, Default)]
pub(crate) struct ChromaLayer {
    frame: Option<std::sync::Arc<ChromaFrame>>,
    /// The frame drawn last, kept while fading out.
    shown: Option<std::sync::Arc<ChromaFrame>>,
    mix: f32,
    pub(crate) map: Vec<ChromaSource>,
}

impl ChromaLayer {
    const FADE_IN_S: f32 = 0.25;
    const FADE_OUT_S: f32 = 0.6;

    pub(crate) fn set_frame(&mut self, frame: Option<std::sync::Arc<ChromaFrame>>) {
        self.frame = frame.filter(|f| !f.is_empty());
    }

    pub(crate) fn frame(&self) -> Option<&std::sync::Arc<ChromaFrame>> {
        self.frame.as_ref()
    }

    /// Draws the current (or fading) frame over `canvas` (every LED, in engine
    /// order).
    pub(crate) fn draw(&mut self, dt: f32, canvas: &mut [Color]) {
        if let Some(f) = &self.frame {
            self.shown = Some(f.clone());
            self.mix = (self.mix + dt / Self::FADE_IN_S).min(1.0);
        } else {
            self.mix = (self.mix - dt / Self::FADE_OUT_S).max(0.0);
            if self.mix <= 0.0 {
                self.shown = None;
            }
        }
        let Some(frame) = &self.shown else {
            return;
        };
        if self.mix <= 0.0 {
            return;
        }
        let ambient = frame.ambient();
        for (dst, src) in canvas.iter_mut().zip(&self.map) {
            if let Some((c, cover)) = src.color(frame, ambient) {
                *dst = dst.lerp(Color::from_rgb8(c), self.mix * cover);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::device::ZoneLayout;
    use crate::layout::device_space_points;

    fn zone(names: &[&str]) -> ZoneInfo {
        let mut z = ZoneInfo::new("Keys", names.len(), ZoneLayout::Linear);
        z.led_names = names.iter().map(|s| s.to_string()).collect();
        z
    }

    #[test]
    fn sources_have_ids() {
        for s in LightingSdk::ALL {
            assert_eq!(LightingSdk::from_id(s.id()), Some(s));
            assert_eq!(serde_json::to_value(s).unwrap(), s.id());
            assert_eq!(serde_json::from_value::<LightingSdk>(s.id().into()).unwrap(), s);
        }
        assert_eq!(LightingSdk::from_id("nope"), None);
        assert_eq!(ChromaFrame::new("game").source, LightingSdk::Razer);
    }

    #[test]
    fn key_names_find_their_cells() {
        // Candela's Keychron names.
        for (name, cell) in [
            ("Esc", (0, 1)),
            ("F1", (0, 3)),
            ("F12", (0, 14)),
            ("F13", (0, 18)),
            ("`", (1, 1)),
            ("1", (1, 2)),
            ("0", (1, 11)),
            ("Backspace", (1, 14)),
            ("KP /", (1, 19)),
            ("Q", (2, 2)),
            ("P", (2, 11)),
            ("\\", (2, 14)),
            ("KP 7", (2, 18)),
            ("KP +", (2, 21)),
            ("Caps Lock", (3, 1)),
            ("W", (2, 3)),
            ("A", (3, 2)),
            ("S", (3, 3)),
            ("D", (3, 4)),
            ("L", (3, 10)),
            ("Enter", (3, 14)),
            ("KP 5", (3, 19)),
            ("Left Shift", (4, 1)),
            ("\\ (ISO)", (4, 2)),
            ("#", (3, 13)),
            ("Z", (4, 3)),
            ("M", (4, 9)),
            ("Up", (4, 16)),
            ("KP 1", (4, 18)),
            ("KP Enter", (4, 21)),
            ("Left Ctrl", (5, 1)),
            ("Space", (5, 7)),
            ("Fn (MO)", (5, 12)),
            ("Right Win", (5, 13)),
            ("Right", (5, 17)),
            ("KP 0", (5, 19)),
            ("KP .", (5, 20)),
            ("Print", (0, 15)),
            // OpenRGB's names.
            ("Key: Escape", (0, 1)),
            ("Key: Number Pad 7", (2, 18)),
            ("Key: Number Pad Enter", (4, 21)),
            ("Key: Left Control", (5, 1)),
            ("Key: Left Windows", (5, 2)),
            ("Key: Up Arrow", (4, 16)),
            ("Key: \\ (ANSI)", (2, 14)),
            ("Key: Page Down", (2, 17)),
            ("Key: Print Screen", (0, 15)),
        ] {
            assert_eq!(razer_key(name), Some(cell), "{name}");
        }
        for name in ["Knob", "Hub ring 1", "F17", "KP 10", "", "ab"] {
            assert_eq!(razer_key(name), None, "{name}");
        }
    }

    #[test]
    fn grids_read_cells_and_fill() {
        let g = ChromaGrid::new(2, 2, vec![Rgb::new(1, 0, 0), Rgb::new(2, 0, 0), Rgb::new(3, 0, 0)]);
        assert_eq!(g.at(1, 0), Rgb::new(3, 0, 0));
        assert_eq!(g.at(1, 1), Rgb::BLACK, "padded");
        assert_eq!(g.at(5, 5), Rgb::BLACK);
        let f = ChromaGrid::fill(Rgb::new(9, 9, 9));
        assert_eq!(f.at(4, 17), Rgb::new(9, 9, 9));
        assert_eq!(f.along(0.7), Rgb::new(9, 9, 9));
        let strip = ChromaGrid::new(1, 4, (0..4).map(|i| Rgb::new(i, 0, 0)).collect());
        assert_eq!(strip.along(0.0), Rgb::new(0, 0, 0));
        assert_eq!(strip.along(1.0), Rgb::new(3, 0, 0));
        assert_eq!(ChromaGrid::new(0, 5, vec![]).cells().len(), 1);
    }

    #[test]
    fn ambient_prefers_chroma_link_then_lit_cells() {
        let mut f = ChromaFrame::new("game");
        assert_eq!(f.ambient(), None);
        // A dark keyboard with a few red keys: red, not near-black.
        let mut cells = vec![Rgb::BLACK; 132];
        cells[3 * 22 + 2] = Rgb::new(255, 0, 0);
        cells[3 * 22 + 3] = Rgb::new(255, 0, 0);
        f.set(ChromaDevice::Keyboard, Some(ChromaGrid::new(6, 22, cells)));
        assert_eq!(f.ambient(), Some(Rgb::new(255, 0, 0)));
        f.set(ChromaDevice::Mouse, Some(ChromaGrid::fill(Rgb::BLACK)));
        assert_eq!(f.ambient(), Some(Rgb::new(255, 0, 0)), "dark cells don't dilute it");
        f.set(ChromaDevice::ChromaLink, Some(ChromaGrid::new(1, 5, vec![Rgb::new(0, 0, 200)])));
        assert_eq!(f.ambient(), Some(Rgb::new(0, 0, 200)));
        let mut dark = ChromaFrame::new("dark");
        dark.set(ChromaDevice::Keyboard, Some(ChromaGrid::fill(Rgb::BLACK)));
        assert_eq!(dark.ambient(), Some(Rgb::BLACK));
        assert_eq!(dark.devices(), vec![ChromaDevice::Keyboard]);
    }

    fn target<'a>(kind: DeviceKind, zones: &'a [ZoneInfo], leds: &'a [LedPoint]) -> ChromaTarget<'a> {
        ChromaTarget {
            kind,
            zones,
            enabled: true,
            leds,
        }
    }

    const REST: ChromaSource = ChromaSource::Ambient { row: 2, col: 5 };

    /// A fan and a strip each show the whole picture for the rest, a lone LED its middle.
    #[test]
    fn the_rest_shows_a_picture_per_zone() {
        let zones = [
            ZoneInfo::new("Ring", 24, ZoneLayout::Ring),
            ZoneInfo::new("Strip", 8, ZoneLayout::Linear),
            ZoneInfo::new("Logo", 1, ZoneLayout::Single),
        ];
        let leds = device_space_points(0, &zones);
        let map = chroma_map(&[target(DeviceKind::Fan, &zones, &leds)]);
        let cells: Vec<(u8, u8)> = map
            .iter()
            .map(|s| match s {
                ChromaSource::Ambient { row, col } => (*row, *col),
                other => panic!("{other:?}"),
            })
            .collect();
        for edge in [|c: &(u8, u8)| c.0 == 0, |c: &(u8, u8)| c.0 == 7, |c: &(u8, u8)| c.1 == 0, |c: &(u8, u8)| c.1 == 7] {
            assert!(cells[..24].iter().any(edge), "{:?}", &cells[..24]);
        }
        assert_eq!(cells[24..32], [0, 1, 2, 3, 4, 5, 6, 7].map(|i| (i, i)), "corner to corner");
        assert_eq!(cells[32], (4, 4));

        let mut f = ChromaFrame::new("game");
        assert!(f.is_empty() && f.is_dark());
        let at = |row: usize, col: usize| Rgb::new(row as u8, col as u8, 9);
        f.set_rest(Some(ChromaGrid::new(8, 8, (0..64).map(|i| at(i / 8, i % 8)).collect())));
        assert!(!f.is_empty() && !f.is_dark());
        assert_eq!(REST.color(&f, Some(Rgb::new(200, 0, 0))), Some((at(2, 5), 1.0)));
        f.set_rest(None);
        assert_eq!(REST.color(&f, Some(Rgb::new(200, 0, 0))), Some((Rgb::new(200, 0, 0), 1.0)));
    }

    #[test]
    fn devices_map_by_kind() {
        let kb_zones = [zone(&["W", "Mystery", "Esc"])];
        let kb_leds = device_space_points(0, &kb_zones);
        let fan_zones = [ZoneInfo::new("Ring", 4, ZoneLayout::Ring)];
        let fan_leds = device_space_points(1, &fan_zones);
        let mouse_zones = [ZoneInfo::new("Logo", 1, ZoneLayout::Single)];
        let mouse_leds = device_space_points(2, &mouse_zones);
        let pad_zones = [ZoneInfo::new("Edge", 3, ZoneLayout::Linear)];
        let pad_leds = device_space_points(3, &pad_zones);
        let mut off = target(DeviceKind::Memory, &fan_zones, &fan_leds);
        off.enabled = false;
        let map = chroma_map(&[
            target(DeviceKind::Keyboard, &kb_zones, &kb_leds),
            target(DeviceKind::Fan, &fan_zones, &fan_leds),
            target(DeviceKind::Mouse, &mouse_zones, &mouse_leds),
            target(DeviceKind::Mousepad, &pad_zones, &pad_leds),
            off,
        ]);
        assert_eq!(map.len(), 3 + 4 + 1 + 3 + 4);
        let kb = |row, col| ChromaSource::Cell { device: ChromaDevice::Keyboard, row, col };
        assert_eq!(map[0], kb(2, 3));
        assert_eq!(map[2], kb(0, 1));
        // The unnamed key in the middle of a one-row keyboard: by position.
        assert!(matches!(map[1], ChromaSource::Cell { device: ChromaDevice::Keyboard, row: 3, col: 11 }), "{:?}", map[1]);
        assert!(map[3..7].iter().all(|s| matches!(s, ChromaSource::Ambient { .. })));
        assert_eq!(map[7], ChromaSource::Cell { device: ChromaDevice::Mouse, row: 7, col: 3 });
        assert_eq!(map[8], ChromaSource::Along { device: ChromaDevice::Mousepad, u: 0.0 });
        assert_eq!(map[10], ChromaSource::Along { device: ChromaDevice::Mousepad, u: 1.0 });
        assert!(map[11..].iter().all(|s| *s == ChromaSource::Off));
    }

    #[test]
    fn sources_fall_back_to_ambient() {
        let mut f = ChromaFrame::new("game");
        let mut cells = vec![Rgb::BLACK; 132];
        cells[2 * 22 + 3] = Rgb::new(0, 255, 0);
        f.set(ChromaDevice::Keyboard, Some(ChromaGrid::new(6, 22, cells)));
        let ambient = f.ambient();
        let w = ChromaSource::Cell { device: ChromaDevice::Keyboard, row: 2, col: 3 };
        assert_eq!(w.color(&f, ambient), Some((Rgb::new(0, 255, 0), 1.0)));
        let esc = ChromaSource::Cell { device: ChromaDevice::Keyboard, row: 0, col: 1 };
        assert_eq!(esc.color(&f, ambient), Some((Rgb::BLACK, 1.0)), "the game's dark key stays dark");
        let mouse = ChromaSource::Cell { device: ChromaDevice::Mouse, row: 7, col: 3 };
        assert_eq!(mouse.color(&f, ambient), Some((Rgb::new(0, 255, 0), 1.0)), "no mouse lighting: ambient");
        assert_eq!(REST.color(&f, ambient), Some((Rgb::new(0, 255, 0), 1.0)));
        assert_eq!(ChromaSource::Off.color(&f, ambient), None);
        let empty = ChromaFrame::new("none");
        assert_eq!(REST.color(&empty, empty.ambient()), None, "the scene shows");
    }

    /// An app that lights only some keys leaves the others to the scene, and what covers
    /// half of it mixes with it.
    #[test]
    fn a_grid_can_lie_over_the_scene() {
        const RED: Rgb = Rgb::new(255, 0, 0);
        let part = ChromaGrid::over(1, 4, [(RED, 255), (RED, 51), (Rgb::BLACK, 255)]);
        assert_eq!([0, 1, 2, 3].map(|i| part.cover(0, i)), [255, 51, 255, 0]);
        assert_eq!(part.cover(0, 9), 255, "outside it is black, as ever");
        assert!(!part.is_dark());
        assert!(ChromaGrid::over(1, 2, [(RED, 0), (Rgb::BLACK, 255)]).is_dark());
        // Covering everything it is a plain grid.
        assert_eq!(ChromaGrid::over(1, 2, [(RED, 255); 2]), ChromaGrid::new(1, 2, vec![RED; 2]));

        let mut f = ChromaFrame::new("game");
        f.set(ChromaDevice::Mousepad, Some(part));
        assert_eq!(f.ambient(), Some(RED), "what it leaves alone doesn't count");
        let along = |u| ChromaSource::Along { device: ChromaDevice::Mousepad, u }.color(&f, f.ambient());
        assert_eq!([along(0.0), along(0.3), along(0.6), along(1.0)], [Some((RED, 1.0)), Some((RED, 0.2)), Some((Rgb::BLACK, 1.0)), None]);
        f.set(ChromaDevice::Mousepad, Some(ChromaGrid::over(1, 1, [(RED, 0)])));
        assert_eq!(f.ambient(), None);

        let mut f = ChromaFrame::new("game");
        f.set(ChromaDevice::Mousepad, Some(ChromaGrid::over(1, 2, [(RED, 51), (RED, 0)])));
        let map = [0.0, 1.0].map(|u| ChromaSource::Along { device: ChromaDevice::Mousepad, u }).to_vec();
        let mut layer = ChromaLayer { map, ..Default::default() };
        layer.set_frame(Some(std::sync::Arc::new(f)));
        let scene = Color::from_rgb8(Rgb::new(0, 0, 255));
        let mut canvas = vec![scene; 2];
        layer.draw(1.0, &mut canvas);
        assert_eq!(canvas[1], scene);
        assert!((canvas[0].r - 0.2).abs() < 0.01 && (canvas[0].b - 0.8).abs() < 0.01, "{:?}", canvas[0]);
    }

    #[test]
    fn the_layer_fades_in_and_out() {
        let mut layer = ChromaLayer {
            map: vec![REST; 2],
            ..Default::default()
        };
        let mut f = ChromaFrame::new("game");
        f.set(ChromaDevice::ChromaLink, Some(ChromaGrid::fill(Rgb::WHITE)));
        let mut canvas = vec![Color::BLACK; 2];
        layer.set_frame(Some(std::sync::Arc::new(f)));
        layer.draw(0.125, &mut canvas);
        assert!((canvas[0].r - 0.5).abs() < 0.01, "half way after half the fade-in: {:?}", canvas[0]);
        for _ in 0..4 {
            canvas.fill(Color::BLACK);
            layer.draw(0.1, &mut canvas);
        }
        assert!((canvas[0].r - 1.0).abs() < 1e-4);
        layer.set_frame(None);
        canvas.fill(Color::BLACK);
        layer.draw(0.3, &mut canvas);
        assert!((canvas[0].r - 0.5).abs() < 0.01, "fading out: {:?}", canvas[0]);
        for _ in 0..5 {
            canvas.fill(Color::BLACK);
            layer.draw(0.1, &mut canvas);
        }
        assert_eq!(canvas[0], Color::BLACK);
        // An app that lights nothing counts as none.
        layer.set_frame(Some(std::sync::Arc::new(ChromaFrame::new("idle"))));
        assert!(layer.frame().is_none());
    }
}
