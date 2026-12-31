//! What a source lights cell by cell: some keys, a zone of a mouse, a picture. The scene
//! shows wherever nothing is put.

use candela_core::chroma::razer_key;
use candela_core::{ChromaDevice, ChromaFrame, ChromaGrid, Rgb};
use std::time::{Duration, Instant};

/// Something with cells of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Surface {
    Device(ChromaDevice),
    /// The picture for fans, strips, memory and all else without a device kind.
    Rest,
}

impl Surface {
    pub fn size(self) -> (u8, u8) {
        match self {
            Surface::Device(d) => d.size(),
            Surface::Rest => ChromaFrame::REST_SIZE,
        }
    }

    /// Its cells, row by row.
    pub fn cells(self) -> impl Iterator<Item = Spot> {
        let (rows, cols) = self.size();
        (0..rows).flat_map(move |row| (0..cols).map(move |col| Spot { on: self, row, col }))
    }

    /// The cells of zone `zone` (from 0) when its lights are shared out over `of` zones:
    /// a mouse from front to back, all else from left to right.
    pub fn part(self, zone: u8, of: u8) -> impl Iterator<Item = Spot> {
        let of = of.max(zone.saturating_add(1));
        // A cell belongs to the zone it lies in; where there are more zones than cells,
        // each zone has the cell it lies in.
        let has = move |i: u8, n: u8| {
            if of <= n {
                u16::from(i) * u16::from(of) / u16::from(n) == u16::from(zone)
            } else {
                u16::from(zone) * u16::from(n) / u16::from(of) == u16::from(i)
            }
        };
        self.cells().filter(move |s| {
            let (rows, cols) = self.size();
            match self {
                Surface::Device(ChromaDevice::Mouse) => has(s.row, rows),
                _ => has(s.col, cols),
            }
        })
    }
}

/// One cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Spot {
    pub on: Surface,
    pub row: u8,
    pub col: u8,
}

impl Spot {
    /// A key, by the name [`razer_key`] knows it by.
    pub fn key(name: &str) -> Option<Spot> {
        let (row, col) = razer_key(name)?;
        Some(Spot { on: Surface::Device(ChromaDevice::Keyboard), row, col })
    }
}

/// The surfaces and the colours put on them so far.
#[derive(Clone, Default)]
pub(crate) struct Canvas {
    surfaces: Vec<(Surface, Vec<Option<Rgb>>)>,
}

impl Canvas {
    /// The last colour put on a cell counts.
    pub fn put(&mut self, spot: Spot, color: Rgb) {
        let (rows, cols) = spot.on.size();
        if spot.row >= rows || spot.col >= cols {
            return;
        }
        let i = usize::from(spot.row) * usize::from(cols) + usize::from(spot.col);
        let at = self.surfaces.iter().position(|(s, _)| *s == spot.on).unwrap_or_else(|| {
            self.surfaces.push((spot.on, vec![None; usize::from(rows) * usize::from(cols)]));
            self.surfaces.len() - 1
        });
        self.surfaces[at].1[i] = Some(color);
    }

    pub fn is_empty(&self) -> bool {
        self.surfaces.is_empty()
    }

    /// Whether any of it is light.
    pub fn lit(&self) -> bool {
        self.surfaces.iter().flat_map(|(_, c)| c).any(|c| c.is_some_and(|c| c != Rgb::BLACK))
    }

    /// Puts all of `other` on it, which is empty then.
    pub fn take(&mut self, other: &mut Canvas) {
        for (surface, colors) in std::mem::take(other).surfaces {
            for (spot, color) in surface.cells().zip(colors) {
                if let Some(color) = color {
                    self.put(spot, color);
                }
            }
        }
    }

    /// Lays it over `frame`.
    pub fn paint(&self, frame: &mut ChromaFrame) {
        for (surface, colors) in &self.surfaces {
            let surface = *surface;
            let (rows, cols) = surface.size();
            let below = match surface {
                Surface::Device(d) => frame.grid(d),
                Surface::Rest => frame.rest(),
            };
            let cells = colors.iter().enumerate().map(|(i, color)| {
                let (row, col) = (i / usize::from(cols), i % usize::from(cols));
                match (color, below) {
                    (Some(color), _) => (*color, u8::MAX),
                    (None, Some(g)) => (g.at(row, col), g.cover(row, col)),
                    (None, None) => (Rgb::BLACK, 0),
                }
            });
            let grid = ChromaGrid::over(rows, cols, cells);
            match surface {
                Surface::Device(d) => frame.set(d, Some(grid)),
                Surface::Rest => frame.set_rest(Some(grid)),
            }
        }
    }
}

/// How lights flash: on and off in turns, each this long.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Flash {
    pub half: Duration,
    /// Then they stay on.
    pub lasts: Option<Duration>,
}

impl Flash {
    /// The fastest Candela flashes: more than three times a second can cause seizures.
    const FASTEST: f64 = 3.0;

    /// So many times a second, until something else shows.
    pub fn each_second(times: f64) -> Flash {
        let half = Duration::try_from_secs_f64(0.5 / times.min(Self::FASTEST)).unwrap_or(Duration::MAX);
        Flash { half, lasts: None }
    }
}

/// Some lights in their colours, which may flash.
#[derive(Clone, Debug)]
pub(crate) struct Light {
    pub cells: Vec<(Spot, Rgb)>,
    pub since: Instant,
    pub flash: Option<Flash>,
}

impl Light {
    /// Whether it is in the dark half of a flash.
    fn is_off(&self, now: Instant) -> bool {
        self.flash.is_some_and(|f| {
            let t = now.saturating_duration_since(self.since);
            f.lasts.is_none_or(|lasts| t < lasts) && (t.as_nanos() / f.half.as_nanos().max(1)) % 2 == 1
        })
    }

    /// Whether any of it is light. The dark half of a flash counts as light.
    pub fn lit(&self) -> bool {
        self.cells.iter().any(|(_, c)| *c != Rgb::BLACK)
    }
}

/// Lays lights over `frame` as they are at `now`, the later ones over the earlier ones.
pub(crate) fn paint(lights: &[Light], frame: &mut ChromaFrame, now: Instant) {
    let mut canvas = Canvas::default();
    for light in lights {
        let off = light.is_off(now);
        for (spot, color) in &light.cells {
            canvas.put(*spot, if off { Rgb::BLACK } else { *color });
        }
    }
    canvas.paint(frame);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_not_put_shows_what_is_beneath() {
        const RED: Rgb = Rgb::new(255, 0, 0);
        const BLUE: Rgb = Rgb::new(0, 0, 255);
        let mut frame = ChromaFrame::new("game");
        frame.set(ChromaDevice::Headset, Some(ChromaGrid::fill(BLUE)));
        let mut canvas = Canvas::default();
        canvas.put(Spot::key("W").unwrap(), RED);
        canvas.put(Spot { on: Surface::Device(ChromaDevice::Headset), row: 0, col: 1 }, RED);
        canvas.put(Spot { on: Surface::Rest, row: 7, col: 7 }, RED);
        canvas.put(Spot { on: Surface::Rest, row: 8, col: 0 }, RED);
        canvas.paint(&mut frame);
        let keyboard = frame.grid(ChromaDevice::Keyboard).unwrap();
        assert_eq!((keyboard.at(2, 3), keyboard.cover(2, 3), keyboard.cover(2, 4)), (RED, 255, 0));
        let headset = frame.grid(ChromaDevice::Headset).unwrap();
        assert_eq!(headset.cells(), [BLUE, RED, BLUE, BLUE, BLUE]);
        assert_eq!(headset.cover(0, 0), 255);
        let rest = frame.rest().unwrap();
        assert_eq!((rest.at(7, 7), rest.cover(7, 7), rest.cover(0, 0)), (RED, 255, 0));
    }
}
