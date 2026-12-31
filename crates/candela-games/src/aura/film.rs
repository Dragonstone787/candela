//! A moving picture a game brings for an event of its own: a GIF, already read and made
//! as small as the devices it shows on.

use crate::chroma::canvas::Surface;
use crate::gamesense::picture;
use candela_core::{ChromaDevice, ChromaFrame, ChromaGrid, Rgb};
use std::time::Duration;

/// A picture's pixels, row by row, each with how much it covers (0 to 255).
pub type Pixels = Vec<(Rgb, u8)>;

/// One picture of it.
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub lasts: Duration,
    pub pixels: Pixels,
}

/// The pictures one after the other, all of the same size.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reel {
    pub pictures: Vec<Picture>,
}

impl Reel {
    fn lasts(&self) -> Duration {
        self.pictures.iter().map(|p| p.lasts).sum()
    }

    /// The picture at `t`, over again after the last one.
    fn at(&self, t: Duration) -> Option<&Pixels> {
        let whole = self.lasts().as_nanos().max(1);
        let mut left = t.as_nanos() % whole;
        for p in &self.pictures {
            if left < p.lasts.as_nanos() {
                return Some(&p.pixels);
            }
            left -= p.lasts.as_nanos();
        }
        self.pictures.last().map(|p| &p.pixels)
    }
}

/// What an event of a game's own shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Film {
    /// [`Film::KEYS`] pixels, for keyboards.
    pub keys: Reel,
    /// [`Film::REST`] pixels, for all else.
    pub rest: Reel,
}

impl Film {
    /// Columns and rows.
    pub const KEYS: (u32, u32) = (22, 6);
    pub const REST: (u32, u32) = (8, 8);

    pub fn lasts(&self) -> Duration {
        self.keys.lasts().max(self.rest.lasts())
    }

    /// Whether any of it is light.
    pub fn lit(&self) -> bool {
        [&self.keys, &self.rest].iter().flat_map(|r| &r.pictures).flat_map(|p| &p.pixels).any(|(c, cover)| *c != Rgb::BLACK && *cover > 0)
    }

    /// Lays its picture at `t` over `frame`.
    pub fn draw(&self, frame: &mut ChromaFrame, t: Duration) {
        if let Some(pixels) = self.keys.at(t) {
            // Seen as SteelSeries' pictures of a keyboard are: a cell for each key's width.
            let cells = picture().map(|(_, i)| pixels.get(i).copied().unwrap_or((Rgb::BLACK, 0)));
            lay(frame, Surface::Device(ChromaDevice::Keyboard), cells.collect());
        }
        let Some(pixels) = self.rest.at(t) else {
            return;
        };
        for on in [ChromaDevice::Mouse, ChromaDevice::Mousepad, ChromaDevice::Headset].map(Surface::Device).into_iter().chain([Surface::Rest]) {
            let (rows, cols) = on.size();
            let at = |i: u8, n: u8| (2 * usize::from(i) + 1) * 8 / (2 * usize::from(n));
            let cells = on.cells().map(|s| pixels.get(at(s.row, rows) * 8 + at(s.col, cols)).copied().unwrap_or((Rgb::BLACK, 0)));
            lay(frame, on, cells.collect());
        }
    }
}

/// Lays cells over what a surface shows, by how much each covers.
fn lay(frame: &mut ChromaFrame, on: Surface, cells: Pixels) {
    let (rows, cols) = on.size();
    let below = match on {
        Surface::Device(d) => frame.grid(d),
        Surface::Rest => frame.rest(),
    };
    let cells = cells.into_iter().zip(on.cells()).map(|((color, cover), s)| {
        let (row, col) = (usize::from(s.row), usize::from(s.col));
        let (under, there) = below.map_or((Rgb::BLACK, 0), |g| (g.at(row, col), g.cover(row, col)));
        let (over, there) = (f32::from(cover) / 255.0, f32::from(there) / 255.0);
        let both = over + there * (1.0 - over);
        let color = if both > 0.0 { crate::corsair::blend(under, color, over / both) } else { Rgb::BLACK };
        (color, (both * 255.0).round() as u8)
    });
    let grid = ChromaGrid::over(rows, cols, cells);
    match on {
        Surface::Device(d) => frame.set(d, Some(grid)),
        Surface::Rest => frame.set_rest(Some(grid)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_runs_again_and_lets_the_loop_through() {
        const RED: Rgb = Rgb::new(255, 0, 0);
        const BLUE: Rgb = Rgb::new(0, 0, 255);
        let ms = Duration::from_millis;
        let still = |c: Rgb, cover: u8, n: usize| Picture { lasts: ms(100), pixels: vec![(c, cover); n] };
        let film = Film {
            keys: Reel { pictures: vec![still(RED, 255, 132), still(BLUE, 0, 132)] },
            rest: Reel { pictures: vec![still(BLUE, 255, 64)] },
        };
        assert_eq!(film.lasts(), ms(200));
        assert!(film.lit());
        let key = |t: Duration| {
            let mut frame = ChromaFrame::new("game");
            frame.set(ChromaDevice::Keyboard, Some(ChromaGrid::fill(Rgb::new(9, 9, 9))));
            film.draw(&mut frame, t);
            assert_eq!(frame.rest().unwrap().at(7, 7), BLUE);
            assert_eq!(frame.grid(ChromaDevice::Headset).unwrap().at(0, 4), BLUE);
            frame.grid(ChromaDevice::Keyboard).unwrap().at(3, 3)
        };
        assert_eq!([key(ms(0)), key(ms(150)), key(ms(250))], [RED, Rgb::new(9, 9, 9), RED]);
        // Nothing to show.
        let mut frame = ChromaFrame::new("game");
        Film::default().draw(&mut frame, ms(5));
        assert!(frame.is_empty() && !Film::default().lit());
    }
}
