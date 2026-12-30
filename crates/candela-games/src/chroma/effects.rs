//! The timed effects games start through an SDK (flash, pulse, fade; see [`wire`]):
//! what each cell of an app's grids shows at a moment. The hub works them out for
//! the frame it is asked for, so nothing runs between frames.

use super::wire::{EFFECT_CELL, EffectKind};
use candela_core::{ChromaDevice, ChromaFrame, ChromaGrid, Rgb};
use std::time::{Duration, Instant};

/// How an effect moves, as its message gives it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Timing {
    pub kind: EffectKind,
    pub interval_ms: u32,
    /// 0: until stopped.
    pub duration_ms: u32,
}

/// One cell's effect.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Cell {
    kind: EffectKind,
    from: Rgb,
    to: Rgb,
    interval: Duration,
    started: Instant,
    until: Option<Instant>,
}

impl Cell {
    /// How far along its interval it is (1 at its end), and the interval's number.
    fn step(&self, now: Instant) -> (f32, u128) {
        let t = now.saturating_duration_since(self.started).as_nanos();
        let i = self.interval.as_nanos().max(1);
        ((t % i) as f32 / i as f32, t / i)
    }

    fn color(&self, now: Instant) -> Rgb {
        let (u, n) = self.step(now);
        match self.kind {
            EffectKind::Flash if n % 2 == 0 => self.from,
            EffectKind::Flash => self.to,
            EffectKind::Pulse if n % 2 == 0 => mix(self.from, self.to, u),
            EffectKind::Pulse => mix(self.to, self.from, u),
            EffectKind::Fade if n == 0 => mix(self.from, self.to, u),
            EffectKind::Fade => self.to,
        }
    }

    /// Whether it shows light, now or later (a flash's dark half counts as light).
    fn lit(&self, now: Instant) -> bool {
        let faded = self.kind == EffectKind::Fade && self.step(now).1 > 0;
        self.to != Rgb::BLACK || (self.from != Rgb::BLACK && !faded)
    }

    /// Whether an effect of `timing` between these colours arriving now is this one,
    /// sent again: it then goes on instead of starting over.
    fn repeats(&self, timing: Timing, from: Rgb, to: Rgb) -> bool {
        self.until.is_none()
            && timing.duration_ms == 0
            && self.kind == timing.kind
            && self.interval == interval(timing)
            && (self.kind != EffectKind::Fade || (self.from, self.to) == (from, to))
    }
}

fn interval(t: Timing) -> Duration {
    Duration::from_millis(t.interval_ms.max(1).into())
}

fn mix(a: Rgb, b: Rgb, u: f32) -> Rgb {
    let m = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * u).round() as u8;
    Rgb::new(m(a.r, b.r), m(a.g, b.g), m(a.b, b.b))
}

/// The effects running on an app's devices, a cell each at most: a new one takes its
/// cells over.
#[derive(Default)]
pub(super) struct Effects {
    /// By device; a device's cells are its full grid ([`ChromaDevice::size`]), row by
    /// row.
    devices: [Option<Box<[Option<Cell>]>>; 6],
}

/// Which cell of a `rows` × `cols` message holds cell `i` of `device`'s full grid.
/// The message has the full size or 1 × 1; a mousepad's 20 LEDs are spread over 15.
fn cell_of(device: ChromaDevice, (rows, cols): (u8, u8), i: usize) -> usize {
    let (full_rows, full_cols) = device.size();
    let full = full_rows as usize * full_cols as usize;
    i * (rows as usize * cols as usize) / full
}

impl Effects {
    pub fn is_empty(&self) -> bool {
        self.devices.iter().all(Option::is_none)
    }

    pub fn on(&self, device: ChromaDevice) -> bool {
        self.devices[device as usize].is_some()
    }

    pub fn lit(&self, now: Instant) -> bool {
        self.cells().any(|c| c.lit(now))
    }

    fn cells(&self) -> impl Iterator<Item = &Cell> {
        self.devices.iter().flatten().flat_map(|d| d.iter().flatten())
    }

    /// Starts an effect: `cells` as in [`wire::Message::Effect`](super::wire::Message).
    pub fn start(&mut self, device: ChromaDevice, size: (u8, u8), timing: Timing, cells: &[u8], now: Instant) {
        let part = |i: usize| -> Option<(Rgb, Rgb)> {
            match cells.chunks_exact(EFFECT_CELL).nth(cell_of(device, size, i))? {
                &[1, r, g, b, r2, g2, b2] => Some((Rgb::new(r, g, b), Rgb::new(r2, g2, b2))),
                _ => None,
            }
        };
        let (rows, cols) = device.size();
        let n = rows as usize * cols as usize;
        let slot = &mut self.devices[device as usize];
        let running = slot.get_or_insert_with(|| vec![None; n].into_boxed_slice());
        let started = (0..n)
            .filter_map(|i| Some((running[i]?, part(i)?)))
            .find(|(cell, (from, to))| cell.repeats(timing, *from, *to))
            .map_or(now, |(cell, _)| cell.started);
        let until = (timing.duration_ms > 0)
            .then(|| started.checked_add(Duration::from_millis(timing.duration_ms.into())))
            .flatten();
        for (i, cell) in running.iter_mut().enumerate() {
            if let Some((from, to)) = part(i) {
                *cell = Some(Cell { kind: timing.kind, from, to, interval: interval(timing), started, until });
            }
        }
        self.tidy();
    }

    /// Ends the effects of the cells marked 1.
    pub fn stop(&mut self, device: ChromaDevice, size: (u8, u8), cells: &[u8]) {
        for (i, cell) in self.devices[device as usize].iter_mut().flatten().enumerate() {
            if cells.get(cell_of(device, size, i)) == Some(&1) {
                *cell = None;
            }
        }
        self.tidy();
    }

    /// Ends the effects whose duration is over by `now`; returns when the last of
    /// them ended, if any did.
    pub fn end_finished(&mut self, now: Instant) -> Option<Instant> {
        let mut last = None;
        for cell in self.devices.iter_mut().flatten().flat_map(|d| d.iter_mut()) {
            if let Some(until) = cell.and_then(|c| c.until)
                && until <= now
            {
                last = last.max(Some(until));
                *cell = None;
            }
        }
        if last.is_some() {
            self.tidy();
        }
        last
    }

    /// Drops the devices without a running effect.
    fn tidy(&mut self) {
        for d in &mut self.devices {
            if d.as_ref().is_some_and(|cells| cells.iter().all(Option::is_none)) {
                *d = None;
            }
        }
    }

    /// Draws what the effects show at `now` over `frame`. Where a device has no grid
    /// beneath, its other cells are black.
    pub fn draw(&self, frame: &mut ChromaFrame, now: Instant) {
        for device in ChromaDevice::ALL {
            let Some(cells) = &self.devices[device as usize] else {
                continue;
            };
            let (rows, cols) = device.size();
            let below = frame.grid(device);
            let colors = cells
                .iter()
                .enumerate()
                .map(|(i, cell)| match (cell, below) {
                    (Some(cell), _) => cell.color(now),
                    (None, Some(g)) => g.cells()[cell_of(device, (g.rows(), g.cols()), i)],
                    (None, None) => Rgb::BLACK,
                })
                .collect();
            frame.set(device, Some(ChromaGrid::new(rows, cols, colors)));
        }
    }
}
