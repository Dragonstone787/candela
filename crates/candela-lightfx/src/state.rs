//! What the game has set, and what of it the service hears.
//!
//! LightFX places lights in a box around the user: three from left to right, three
//! from bottom to top, three from front to rear. The library offers one light in each
//! of the 27 cells, numbered as the bits of LightFX's location masks. Few setups have
//! lights in front and behind, or above and below, that Candela could tell apart, so
//! the service hears the three sides, each the average of its lit lights: across the
//! keyboard and the mousepad. Everything else shows the average of all lit lights.
//!
//! What a game sets shows with the next update only. The service plays the pulses and
//! morphs.

use std::time::Instant;

use crate::send::Sender;
use crate::wire::{Device, EFFECT_CELL, EffectKind, KEYBOARD_COLS, KEYBOARD_ROWS, Message};

pub(crate) type Rgb = [u8; 3];
/// Red, green, blue, brightness.
pub(crate) type Color = [u8; 4];

/// One in each cell of the box.
pub(crate) const LIGHTS: usize = 27;

/// The tempo's unit is unverified; it is taken for the milliseconds a morph takes, or
/// a pulse one way. LightFX clamps it to what a device can do.
pub(crate) const DEFAULT_TEMPO_MS: i32 = 200;
const TEMPO_MS: std::ops::RangeInclusive<i32> = 50..=5000;

/// The keyboard's and the mousepad's cells across, and where their sides end.
const KEYBOARD_SIDES: [usize; 3] = [7, 15, KEYBOARD_COLS];
const MOUSEPAD_SIDES: [usize; 3] = [5, 10, 15];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Action {
    /// From the first colour to the second, then stays there (unverified: the
    /// documentation has only the word).
    Morph,
    /// From the first colour to black and back, until it is set again (unverified, as
    /// the morph).
    Pulse,
    Color,
}

impl Action {
    pub(crate) fn from_u32(n: u32) -> Option<Self> {
        Some(match n {
            1 => Action::Morph,
            2 => Action::Pulse,
            3 => Action::Color,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Light {
    action: Action,
    first: Color,
    second: Color,
    tempo_ms: u32,
}

const OFF: Color = [0; 4];
const DARK: Light = Light { action: Action::Color, first: OFF, second: OFF, tempo_ms: DEFAULT_TEMPO_MS as u32 };

/// A colour at its brightness.
fn rgb([r, g, b, brightness]: Color) -> Rgb {
    [r, g, b].map(|c| (u32::from(c) * u32::from(brightness) / 255) as u8)
}

impl Light {
    /// What it shows as two colours: only a morph uses the second.
    fn colors(&self) -> (Rgb, Rgb) {
        match self.action {
            Action::Morph => (rgb(self.first), rgb(self.second)),
            Action::Pulse | Action::Color => (rgb(self.first), [0; 3]),
        }
    }
}

/// What several lights show together.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Look {
    action: Action,
    first: Rgb,
    second: Rgb,
    tempo_ms: u32,
}

impl Look {
    /// The average of the lights that show any light and do what most of them do;
    /// the others would only dim it.
    fn of(lights: impl Iterator<Item = Light> + Clone) -> Look {
        let lit = lights.filter(|l| l.colors() != ([0; 3], [0; 3]));
        let count = |a: Action| lit.clone().filter(|l| l.action == a).count();
        let action = [Action::Color, Action::Pulse, Action::Morph]
            .into_iter()
            .max_by_key(|a| count(*a))
            .filter(|a| count(*a) > 0)
            .unwrap_or(Action::Color);
        let (mut sums, mut n, mut tempo_ms) = ([[0u32; 3]; 2], 0, None);
        for l in lit.filter(|l| l.action == action) {
            let (a, b) = l.colors();
            for i in 0..3 {
                sums[0][i] += u32::from(a[i]);
                sums[1][i] += u32::from(b[i]);
            }
            n += 1;
            tempo_ms.get_or_insert(l.tempo_ms);
        }
        let [first, second] = sums.map(|s| s.map(|c| (c / n.max(1)) as u8));
        // A plain colour has no tempo to compare.
        let tempo_ms = tempo_ms.filter(|_| action != Action::Color).unwrap_or(1);
        Look { action, first, second, tempo_ms }
    }

    fn effect(&self) -> Option<EffectKind> {
        match self.action {
            Action::Morph => Some(EffectKind::Fade),
            Action::Pulse => Some(EffectKind::Pulse),
            Action::Color => None,
        }
    }
}

/// The looks of the left, middle and right side, and of the whole.
type Looks = ([Look; 3], Look);

/// The system as the game sees it.
pub(crate) struct System {
    /// Between an initialisation and a release.
    pub ready: bool,
    lights: [Light; LIGHTS],
    tempo_ms: u32,
    /// What the service heard last.
    shown: Option<Looks>,
    /// Whether it heard of effects, by device.
    effects: [bool; 6],
    sender: Sender,
}

impl System {
    pub(crate) const fn new() -> Self {
        System {
            ready: false,
            lights: [DARK; LIGHTS],
            tempo_ms: DEFAULT_TEMPO_MS as u32,
            shown: None,
            effects: [false; 6],
            sender: Sender::new(),
        }
    }

    /// Starts it; nothing changes when it is started already.
    pub(crate) fn initialize(&mut self, now: Instant) {
        if !self.ready {
            self.ready = true;
            self.sender.init("", now);
        }
    }

    pub(crate) fn release(&mut self) {
        if self.ready {
            self.sender.bye();
        }
        *self = System { sender: std::mem::replace(&mut self.sender, Sender::new()), ..System::new() };
    }

    /// Turns every light off, with the next update.
    pub(crate) fn reset(&mut self) {
        self.lights = [DARK; LIGHTS];
    }

    pub(crate) fn set_tempo(&mut self, tempo: i32) {
        self.tempo_ms = tempo.clamp(*TEMPO_MS.start(), *TEMPO_MS.end()) as u32;
    }

    /// Sets the lights whose bit is in `mask`, with the next update.
    pub(crate) fn set(&mut self, mask: u32, action: Action, first: Color, second: Color) {
        let tempo_ms = self.tempo_ms;
        for (_, light) in self.lights.iter_mut().enumerate().filter(|(i, _)| mask & (1 << i) != 0) {
            *light = Light { action, first, second, tempo_ms };
        }
    }

    pub(crate) fn color(&self, light: usize) -> Color {
        self.lights[light].first
    }

    /// Shows what was set. The service hears it when it is news, and again now and
    /// then, as it may have started since.
    pub(crate) fn update(&mut self, now: Instant) {
        let side = |s: usize| Look::of(self.lights.into_iter().skip(s).step_by(3));
        let looks = ([side(0), side(1), side(2)], Look::of(self.lights.into_iter()));
        if !self.sender.hello_if_due(now) && self.shown == Some(looks) {
            return;
        }
        self.shown = Some(looks);
        let (sides, whole) = looks;
        for device in Device::ALL {
            match device {
                Device::Keyboard => self.send(device, KEYBOARD_ROWS, &sides, &KEYBOARD_SIDES),
                Device::Mousepad => self.send(device, 1, &sides, &MOUSEPAD_SIDES),
                _ => self.send(device, 1, &[whole], &[1]),
            }
        }
    }

    /// Sends one device's lighting: `looks` side by side, each up to its column in
    /// `ends`.
    fn send(&mut self, device: Device, rows: usize, looks: &[Look], ends: &[usize]) {
        let cols = ends.last().copied().unwrap_or(0);
        let look = |i: usize| looks[ends.iter().take_while(|end| i % cols >= **end).count()];
        let cells = || (0..rows * cols).map(look);
        let (rows, cols) = (rows as u8, cols as u8);
        let rgb: Vec<u8> = cells().flat_map(|l| l.first).collect();
        self.sender.send(&Message::Frame { device, rows, cols, rgb: &rgb });

        // The effects that ended, then the running ones, one message for each kind and
        // tempo; the service goes on with those it already plays.
        let animated = looks.iter().any(|l| l.effect().is_some());
        if self.effects[device as usize - 1] {
            let ended: Vec<u8> = cells().map(|l| l.effect().is_none() as u8).collect();
            if ended.contains(&1) {
                self.sender.send(&Message::Stop { device, rows, cols, cells: &ended });
            }
        }
        self.effects[device as usize - 1] = animated;
        for (i, l) in looks.iter().enumerate() {
            let Some(kind) = l.effect() else {
                continue;
            };
            let same = |o: &Look| (o.action, o.tempo_ms) == (l.action, l.tempo_ms);
            if looks[..i].iter().any(same) {
                continue;
            }
            let effect: Vec<u8> = cells()
                .flat_map(|c| {
                    let ([r, g, b], [r2, g2, b2]) = (c.first, c.second);
                    if same(&c) { [1, r, g, b, r2, g2, b2] } else { [0; EFFECT_CELL] }
                })
                .collect();
            let interval_ms = l.tempo_ms;
            self.sender.send(&Message::Effect { device, rows, cols, kind, interval_ms, duration_ms: 0, cells: &effect });
        }
    }
}
