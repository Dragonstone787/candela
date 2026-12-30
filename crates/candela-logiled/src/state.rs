//! What the game has set, and what of it the service hears.
//!
//! Logitech's SDK lights two classes of devices apart: keyboards with a colour per
//! key, and everything else (one colour, or a few zones). The service takes a grid
//! per device kind, so:
//!
//! - the keyboard grid shows the keys the game has set. A key it hasn't shows the
//!   colour the game gave the other class, else black: the grid can't leave one key to
//!   the user's own lighting. Without any key set, it shows the other class's colour,
//!   the five zones of a zone keyboard as bands across it;
//! - the mouse, headset, mousepad and keypad show the colour of the other class, with
//!   the game's zones on it;
//! - the link grid, which lights everything else, shows that colour too, the four
//!   speaker corners in its last four cells. Without it the service takes the average
//!   of the other grids.

use std::time::Instant;

use crate::keys::{BITMAP_CELLS, CELLS, bitmap_cell};
use crate::send::Sender;
use crate::wire::{Device, EFFECT_CELL, EffectKind, KEYBOARD_COLS, KEYBOARD_ROWS, MOUSE_COLS, MOUSE_ROWS, Message};

pub(crate) type Rgb = [u8; 3];
const BLACK: Rgb = [0; 3];

/// The bits of the target mask.
pub(crate) const MONOCHROME: i32 = 1;
pub(crate) const ZONES: i32 = 2;
pub(crate) const PER_KEY: i32 = 4;
pub(crate) const ALL_CLASSES: i32 = MONOCHROME | ZONES | PER_KEY;
const PLAIN: i32 = MONOCHROME | ZONES;

/// Device types of the zone function.
const ZONE_KEYBOARD: i32 = 0;
const ZONE_MOUSE: i32 = 3;
const ZONE_MOUSEMAT: i32 = 4;
const ZONE_HEADSET: i32 = 8;
const ZONE_SPEAKER: i32 = 14;

/// Logitech's documentation gives no least interval; its own sample refuses less.
pub(crate) const MIN_INTERVAL_MS: i32 = 50;

/// The five zones of a zone keyboard, left to right, as columns of the keyboard grid:
/// the main block in three, the arrow block and the number pad (where exactly
/// Logitech cuts them is unverified).
const BANDS: [std::ops::Range<usize>; 5] = [0..6, 6..11, 11..15, 15..18, 18..KEYBOARD_COLS];
/// The mouse grid's logo.
const LOGO: usize = 7 * MOUSE_COLS + 3;

/// Everything a game sets. `None`: nothing set.
#[derive(Clone)]
struct Lighting {
    /// The devices without a colour per key.
    plain: Option<Rgb>,
    keyboard: [Option<Rgb>; 5],
    /// Body or wheel, logo.
    mouse: [Option<Rgb>; 2],
    /// Logo, strip.
    headset: [Option<Rgb>; 2],
    mousemat: Option<Rgb>,
    /// Front left, front right, rear left, rear right.
    speaker: [Option<Rgb>; 4],
    keys: [Option<Rgb>; CELLS],
}

impl Lighting {
    const NOTHING: Lighting = Lighting {
        plain: None,
        keyboard: [None; 5],
        mouse: [None; 2],
        headset: [None; 2],
        mousemat: None,
        speaker: [None; 4],
        keys: [None; CELLS],
    };

    /// What a device shows.
    fn grid(&self, device: Device) -> Option<Grid> {
        let plain = self.plain;
        let or_plain = |c: Option<Rgb>| c.or(plain).unwrap_or(BLACK);
        let whole = |c: Option<Rgb>| Some(Grid { rows: 1, cols: 1, cells: vec![c?] });
        let grid = |rows: usize, cols: usize, cells: Vec<Rgb>| Some(Grid { rows: rows as u8, cols: cols as u8, cells });
        match device {
            Device::Keyboard if self.has_keys() || any(&self.keyboard) => {
                let band = |i: usize| BANDS.iter().position(|b| b.contains(&(i % KEYBOARD_COLS)));
                let cell = |i: usize| or_plain(self.keys[i].or_else(|| self.keyboard[band(i)?]));
                grid(KEYBOARD_ROWS, KEYBOARD_COLS, (0..CELLS).map(cell).collect())
            }
            Device::Mouse if any(&self.mouse) => {
                let cell = |i: usize| or_plain(self.mouse[(i == LOGO) as usize]);
                grid(MOUSE_ROWS, MOUSE_COLS, (0..MOUSE_ROWS * MOUSE_COLS).map(cell).collect())
            }
            Device::Headset if any(&self.headset) => {
                grid(1, 5, (0..5).map(|i| or_plain(self.headset[(i > 0) as usize])).collect())
            }
            Device::Mousepad => whole(self.mousemat.or(plain)),
            Device::ChromaLink if any(&self.speaker) => {
                let main = plain.unwrap_or_else(|| average(self.speaker.iter().flatten()));
                grid(1, 5, std::iter::once(main).chain(self.speaker.iter().map(|c| or_plain(*c))).collect())
            }
            Device::Keyboard | Device::Mouse | Device::Headset | Device::Keypad | Device::ChromaLink => whole(plain),
        }
    }

    fn has_keys(&self) -> bool {
        any(&self.keys)
    }
}

fn any(colors: &[Option<Rgb>]) -> bool {
    colors.iter().any(Option::is_some)
}

fn average<'a>(colors: impl Iterator<Item = &'a Rgb>) -> Rgb {
    let (mut sum, mut n) = ([0u32; 3], 0);
    for c in colors {
        (0..3).for_each(|i| sum[i] += u32::from(c[i]));
        n += 1;
    }
    sum.map(|s| (s / n.max(1)) as u8)
}

/// What a device shows, as the service takes it.
#[derive(PartialEq)]
struct Grid {
    rows: u8,
    cols: u8,
    cells: Vec<Rgb>,
}

/// The SDK as the game sees it.
pub(crate) struct Sdk {
    /// Between an initialisation and a shutdown.
    ready: bool,
    /// Which classes of devices calls reach.
    mask: i32,
    now: Lighting,
    saved: Lighting,
    /// Single keys kept: whether, and what they showed.
    saved_keys: [Option<Option<Rgb>>; CELLS],
    /// Keys bitmaps leave alone.
    excluded: [bool; CELLS],
    /// What the service heard last, by device; the outer `None`: nothing yet.
    sent: [Option<Option<Grid>>; 6],
    sender: Sender,
}

impl Sdk {
    pub(crate) const fn new() -> Self {
        Sdk {
            ready: false,
            mask: ALL_CLASSES,
            now: Lighting::NOTHING,
            saved: Lighting::NOTHING,
            saved_keys: [None; CELLS],
            excluded: [false; CELLS],
            sent: [const { None }; 6],
            sender: Sender::new(),
        }
    }

    pub(crate) fn ready(&self) -> bool {
        self.ready
    }

    /// Starts afresh, whether or not it was started already. The name of a game that
    /// starts it twice stays the first one, as in Logitech's SDK.
    pub(crate) fn init(&mut self, title: &str, now: Instant) {
        self.reset();
        if self.ready {
            // The service forgets what was set.
            self.sender.bye();
            self.sender.hello_if_due(now);
        } else {
            self.ready = true;
            self.sender.init(title, now);
        }
    }

    pub(crate) fn shutdown(&mut self) {
        if self.ready {
            self.sender.bye();
        }
        self.reset();
        self.ready = false;
    }

    fn reset(&mut self) {
        self.mask = ALL_CLASSES;
        self.now = Lighting::NOTHING;
        self.saved = Lighting::NOTHING;
        self.saved_keys = [None; CELLS];
        self.excluded = [false; CELLS];
        self.sent = [const { None }; 6];
    }

    /// The old one stays for a mask that names no class, or an unknown one (unverified:
    /// what Logitech's lights then).
    pub(crate) fn set_mask(&mut self, mask: i32) {
        if mask != 0 && mask & !ALL_CLASSES == 0 {
            self.mask = mask;
        }
    }

    /// One colour for the targeted devices.
    pub(crate) fn set_all(&mut self, c: Rgb) {
        if self.mask & PLAIN != 0 {
            let keys = self.now.keys;
            self.now = Lighting { plain: Some(c), keys, ..Lighting::NOTHING };
        }
        if self.mask & PER_KEY != 0 {
            self.now.keys = [Some(c); CELLS];
        }
    }

    pub(crate) fn save(&mut self) {
        self.saved = self.now.clone();
    }

    /// Without anything saved: nothing set, so the user's own lighting shows.
    pub(crate) fn restore(&mut self) {
        self.now = self.saved.clone();
    }

    /// Whether the functions for single keys reach a device.
    pub(crate) fn per_key(&self) -> bool {
        self.mask & PER_KEY != 0
    }

    pub(crate) fn set_key(&mut self, cell: Option<usize>, c: Rgb) {
        if let Some(cell) = cell.filter(|_| self.per_key()) {
            self.now.keys[cell] = Some(c);
        }
    }

    pub(crate) fn save_key(&mut self, cell: usize) {
        self.saved_keys[cell] = Some(self.now.keys[cell]);
    }

    pub(crate) fn restore_key(&mut self, cell: usize) {
        if let Some(saved) = self.saved_keys[cell].filter(|_| self.per_key()) {
            self.now.keys[cell] = saved;
        }
    }

    /// The keys bitmaps leave alone from now on.
    pub(crate) fn exclude(&mut self, cells: impl Iterator<Item = usize>) {
        self.excluded = [false; CELLS];
        cells.for_each(|c| self.excluded[c] = true);
    }

    /// Logitech's bitmap: blue, green, red and alpha per cell. Alpha 0 leaves a key as
    /// it is, anything else scales its colour.
    pub(crate) fn set_bitmap(&mut self, bitmap: &[u8; BITMAP_CELLS * 4]) {
        if !self.per_key() {
            return;
        }
        for (cell, key) in self.now.keys.iter_mut().enumerate() {
            let Some(at) = bitmap_cell(cell).filter(|_| !self.excluded[cell]) else {
                continue;
            };
            let [b, g, r, a] = [0, 1, 2, 3].map(|i| u32::from(bitmap[at * 4 + i]));
            if a > 0 {
                *key = Some([r, g, b].map(|c| (c * a / 255) as u8));
            }
        }
    }

    /// One zone of one kind of device. Zones no device has do nothing.
    pub(crate) fn set_zone(&mut self, device_type: i32, zone: i32, c: Rgb) {
        if self.mask & ZONES == 0 {
            return;
        }
        let Ok(zone) = usize::try_from(zone) else {
            return;
        };
        let l = &mut self.now;
        let slot = match device_type {
            ZONE_KEYBOARD if zone == 0 => {
                l.keyboard = [Some(c); 5];
                return;
            }
            ZONE_KEYBOARD => l.keyboard.get_mut(zone - 1),
            ZONE_MOUSE => l.mouse.get_mut(zone),
            ZONE_HEADSET => l.headset.get_mut(zone),
            ZONE_MOUSEMAT if zone == 0 => Some(&mut l.mousemat),
            ZONE_SPEAKER => l.speaker.get_mut(zone),
            _ => None,
        };
        if let Some(slot) = slot {
            *slot = Some(c);
        }
    }

    /// Tells the service what changed, or everything when it may be a new one.
    pub(crate) fn publish(&mut self, now: Instant) {
        let all = self.sender.hello_if_due(now);
        for (device, sent) in Device::ALL.into_iter().zip(&mut self.sent) {
            let grid = self.now.grid(device);
            let news = match sent {
                None => grid.is_some(),
                Some(last) => all || *last != grid,
            };
            if !news {
                continue;
            }
            let (rows, cols, rgb) = grid.as_ref().map_or((0, 0, &[][..]), |g| (g.rows, g.cols, g.cells.as_flattened()));
            self.sender.send(&Message::Frame { device, rows, cols, rgb });
            *sent = Some(grid);
        }
    }

    /// An effect on the whole of every targeted device.
    pub(crate) fn effect_on_all(&mut self, e: &Effect, now: Instant) {
        self.sender.hello_if_due(now);
        for device in Device::ALL {
            // A keyboard whose keys the game hasn't set counts as one of the others.
            let targeted = match device {
                Device::Keyboard => self.per_key() || !self.now.has_keys(),
                _ => self.mask & PLAIN != 0,
            };
            if targeted {
                self.send_effect(device, 1, 1, e, &e.cell());
            }
        }
    }

    pub(crate) fn effect_on_key(&mut self, cell: usize, e: &Effect, now: Instant) {
        if !self.per_key() {
            return;
        }
        self.sender.hello_if_due(now);
        let mut cells = [0u8; CELLS * EFFECT_CELL];
        cells[cell * EFFECT_CELL..][..EFFECT_CELL].copy_from_slice(&e.cell());
        self.send_effect(Device::Keyboard, KEYBOARD_ROWS as u8, KEYBOARD_COLS as u8, e, &cells);
    }

    fn send_effect(&mut self, device: Device, rows: u8, cols: u8, e: &Effect, cells: &[u8]) {
        let Effect { kind, interval_ms, duration_ms, .. } = *e;
        self.sender.send(&Message::Effect { device, rows, cols, kind, interval_ms, duration_ms, cells });
    }

    pub(crate) fn stop_effects(&mut self) {
        self.sender.send(&Message::StopAll);
    }

    pub(crate) fn stop_effects_on_key(&mut self, cell: usize) {
        let mut cells = [0u8; CELLS];
        cells[cell] = 1;
        let (rows, cols) = (KEYBOARD_ROWS as u8, KEYBOARD_COLS as u8);
        self.sender.send(&Message::Stop { device: Device::Keyboard, rows, cols, cells: &cells });
    }
}

/// A timed effect, which the service plays.
///
/// Logitech documents the parameters but not the exact shapes; those here are
/// unverified: a flash is on for one interval and off for one, starting on; a pulse
/// fades from black to the colour and back in one interval; a key's looping pulse
/// runs from its start colour to its finish colour and back.
pub(crate) struct Effect {
    kind: EffectKind,
    from: Rgb,
    to: Rgb,
    interval_ms: u32,
    /// 0: until stopped.
    duration_ms: u32,
}

impl Effect {
    pub(crate) fn flash(c: Rgb, duration_ms: i32, interval_ms: i32) -> Self {
        Effect { kind: EffectKind::Flash, from: c, to: BLACK, interval_ms: interval(interval_ms), duration_ms: duration(duration_ms) }
    }

    pub(crate) fn pulse(c: Rgb, duration_ms: i32, interval_ms: i32) -> Self {
        // The service's interval is one way.
        let interval_ms = interval(interval_ms) / 2;
        Effect { kind: EffectKind::Pulse, from: BLACK, to: c, interval_ms, duration_ms: duration(duration_ms) }
    }

    pub(crate) fn key_pulse(from: Rgb, to: Rgb, duration_ms: i32, forever: bool) -> Self {
        let interval_ms = interval(duration_ms);
        if forever {
            return Effect { kind: EffectKind::Pulse, from, to, interval_ms, duration_ms: 0 };
        }
        Effect { kind: EffectKind::Fade, from, to, interval_ms, duration_ms: duration(duration_ms) }
    }

    fn cell(&self) -> [u8; EFFECT_CELL] {
        let ([r, g, b], [r2, g2, b2]) = (self.from, self.to);
        [1, r, g, b, r2, g2, b2]
    }
}

fn interval(ms: i32) -> u32 {
    ms.max(MIN_INTERVAL_MS) as u32
}

/// Negative counts as 0, until stopped (unverified).
fn duration(ms: i32) -> u32 {
    ms.max(0) as u32
}
