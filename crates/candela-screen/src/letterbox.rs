//! Letterbox and pillarbox detection with hysteresis.
//!
//! Bars are the black rows above and below a wide movie (letterbox) or the black
//! columns beside a 4:3 picture (pillarbox). Edge LEDs should follow the picture,
//! not the bars. Dark scenes look like bars, subtitles and channel logos sit inside
//! the bars and players fade their controls in and out, so:
//! - a line counts as bar when it is dark across most of its width
//!   ([`DARK_SHARE`]), so a small bright region (a logo, a short subtitle) doesn't
//!   break it; rows also count when their outer quarters are dark, measured
//!   between the pillars (a 16:9 picture on a 32:9 monitor has dark quarters);
//! - pillars may be as wide as what a 4:3 picture leaves on the monitor;
//! - a bar is kept while its rows stay dark at their outer sixteenths: subtitle
//!   lines, centred and up to seven eighths of the width, sit inside the bottom
//!   bar without shrinking it (picture filling the bar reaches the edges);
//! - new or growing bars need both sides to agree and must stay for
//!   [`GROW_AFTER`] seconds without the old state showing up in between;
//! - bars are dropped after [`SHRINK_AFTER`] seconds once picture appears where
//!   they were;
//! - all-black and nearly all-dark frames carry no information and change nothing.

use candela_core::{CellRect, ScreenFrame};

/// A cell is dark below this level (linear light, about 9/255 in sRGB).
pub(crate) const BAR_LEVEL: f32 = 0.0025;
/// A line (row or column) whose cells are at least this share dark counts as bar:
/// a bright region covering at most a quarter of it is ignored.
pub(crate) const DARK_SHARE: f32 = 0.75;
/// Bars cover at most this fraction of the picture on each side (pillars more on a
/// wide monitor); more means the frame is mostly dark and the measurement is ignored.
const MAX_BAR: f32 = 0.3;
/// Opposite bars may differ by this many cells and still count as a pair.
const TOLERANCE: u16 = 1;
/// A bar edge inside a cell leaves that cell partly black. The line next to the
/// bar belongs to it when it is darker than this times the line after it.
const PARTIAL: f32 = 0.75;
/// Seconds new or growing bars must persist before the picture area shrinks.
pub(crate) const GROW_AFTER: f64 = 2.0;
/// Seconds picture must persist inside the bars before the picture area widens.
pub(crate) const SHRINK_AFTER: f64 = 0.5;

/// Bar sizes in cells: top and bottom, or left and right.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Bars {
    a: u16,
    b: u16,
}

/// Whether two bar sizes count as the same. A bar of one line and none don't: on
/// the 18 rows of a 32:9 monitor one row is a whole bar.
fn same(x: u16, y: u16) -> bool {
    x.abs_diff(y) <= TOLERANCE && (x == 0) == (y == 0)
}

impl Bars {
    fn near(self, o: Bars) -> bool {
        same(self.a, o.a) && same(self.b, o.b)
    }

    fn grows_from(self, o: Bars) -> bool {
        let grows = |x: u16, y: u16| x > y + TOLERANCE || (y == 0 && x > 0);
        grows(self.a, o.a) || grows(self.b, o.b)
    }
}

/// Hysteresis for one direction.
#[derive(Debug, Default)]
struct Axis {
    current: Bars,
    /// A different measurement and when it was first seen.
    candidate: Option<(Bars, f64)>,
}

impl Axis {
    /// Takes a measurement at `t`: `grow` counts the lines that can start or grow a
    /// bar, `keep` (at least as many) those that keep a bar there is. `None` means
    /// the frame says nothing (all dark, or bars too big to be bars).
    fn update(&mut self, grow: Option<Bars>, keep: Option<Bars>, t: f64) {
        let Some(grow) = grow else { return };
        let keep = keep.unwrap_or(Bars {
            a: u16::MAX,
            b: u16::MAX,
        });
        // Each side grows by `grow`, shrinks only where even `keep` finds picture,
        // and otherwise stays as it is.
        let side = |grow: u16, keep: u16, current: u16| {
            if grow > current {
                grow
            } else if keep < current {
                keep
            } else {
                current
            }
        };
        let seen = Bars {
            a: side(grow.a, keep.a, self.current.a),
            b: side(grow.b, keep.b, self.current.b),
        };
        // Bars appear in pairs. A one-sided measurement (a dark HUD at the bottom
        // of a game) can only shrink the current bars, where picture showed up.
        let seen = if same(seen.a, seen.b) {
            seen
        } else {
            Bars {
                a: seen.a.min(self.current.a),
                b: seen.b.min(self.current.b),
            }
        };
        if seen.near(self.current) {
            self.candidate = None;
            return;
        }
        match self.candidate {
            Some((candidate, since)) if seen.near(candidate) => {
                let wait = if seen.grows_from(self.current) {
                    GROW_AFTER
                } else {
                    SHRINK_AFTER
                };
                if t - since >= wait {
                    self.current = seen;
                    self.candidate = None;
                }
            }
            _ => self.candidate = Some((seen, t)),
        }
    }
}

fn max3(p: &[f32; 3]) -> f32 {
    p[0].max(p[1]).max(p[2])
}

/// Whether at least [`DARK_SHARE`] of `cells` are dark.
fn mostly_dark<'a>(cells: impl Iterator<Item = &'a [f32; 3]>) -> bool {
    let (mut dark, mut all) = (0usize, 0usize);
    for c in cells {
        all += 1;
        dark += usize::from(max3(c) < BAR_LEVEL);
    }
    dark as f32 >= DARK_SHARE * all as f32
}

/// Bar lines at both ends, at most `max` each, or `None` when the measurement means
/// nothing. `level` is a line's mean brightness.
fn bars(
    len: usize,
    max: usize,
    dark: impl Fn(usize) -> bool,
    level: impl Fn(usize) -> f32,
) -> Option<Bars> {
    let a = (0..len).take_while(|&i| dark(i)).count();
    if a == len {
        return None;
    }
    let b = (0..len).rev().take_while(|&i| dark(i)).count();
    let a = if a > 0 && a + 1 < len && level(a) < PARTIAL * level(a + 1) {
        a + 1
    } else {
        a
    };
    let b = if b > 0 && b + 1 < len && level(len - 1 - b) < PARTIAL * level(len - 2 - b) {
        b + 1
    } else {
        b
    };
    (a <= max && b <= max).then_some(Bars {
        a: a as u16,
        b: b as u16,
    })
}

/// Tracks the picture area of a stream of frames.
#[derive(Debug, Default)]
pub(crate) struct LetterboxDetector {
    size: (u16, u16),
    rows: Axis,
    cols: Axis,
}

impl LetterboxDetector {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Feeds a new picture taken at `t` seconds; returns the picture area.
    pub(crate) fn update(&mut self, frame: &ScreenFrame, t: f64) -> CellRect {
        let size = (frame.width(), frame.height());
        if size != self.size {
            *self = Self {
                size,
                ..Self::default()
            };
        }
        if !frame.is_black() {
            let (w, h) = (usize::from(size.0), usize::from(size.1));
            let px = frame.pixels();
            let share = |n: usize| (n as f32 * MAX_BAR) as usize;
            let column = move |x: usize| (0..h).map(move |y| &px[y * w + x]);
            let bar_col = |x: usize| mostly_dark(column(x));
            let col_level = |x: usize| column(x).map(max3).sum::<f32>();
            // What a 4:3 picture leaves on this monitor, and a cell.
            let pillar = (w.saturating_sub(h * 4 / 3) / 2 + 1).max(share(w));
            let cols = bars(w, pillar, bar_col, col_level);
            self.cols.update(cols, cols, t);
            // Rows are measured inside the picture's columns: a 16:9 picture on a
            // 32:9 monitor has dark outer quarters in every row.
            let left = usize::from(self.cols.current.a);
            let right = w.saturating_sub(usize::from(self.cols.current.b));
            if right > left {
                let wide = right - left;
                let row = |y: usize| &px[y * w + left..y * w + right];
                // The outer `n` cells at each end of a row of the picture.
                let ends = |y: usize, n: usize| {
                    let r = row(y);
                    r[..n].iter().chain(&r[wide - n..])
                };
                let (quarter, sixteenth) = ((wide / 4).max(1), (wide / 16).max(1));
                let ends_dark = |y: usize, n: usize| ends(y, n).all(|c| max3(c) < BAR_LEVEL);
                // A bar row: dark across most of its width, or at both outer quarters.
                let bar_row = |y: usize| ends_dark(y, quarter) || mostly_dark(row(y).iter());
                // Subtitles in a bar leave its rows dark at the outer sixteenths.
                let keeps_row = |y: usize| bar_row(y) || ends_dark(y, sixteenth);
                let row_level = |y: usize| ends(y, quarter).map(max3).sum::<f32>();
                self.rows.update(
                    bars(h, share(h), bar_row, row_level),
                    bars(h, share(h), keeps_row, row_level),
                    t,
                );
            }
        }
        self.content()
    }

    pub(crate) fn content(&self) -> CellRect {
        let (w, h) = self.size;
        CellRect::new(
            self.cols.current.a,
            self.rows.current.a,
            w.saturating_sub(self.cols.current.b),
            h.saturating_sub(self.rows.current.b),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: u16 = 64;
    const H: u16 = 36;

    /// A 64 x 36 frame: `bars` rows top and bottom and `pillars` columns each side
    /// black, the rest a mid grey; `extra` can paint cells on top.
    fn frame(bars: u16, pillars: u16, extra: impl Fn(u16, u16) -> Option<[f32; 3]>) -> ScreenFrame {
        let mut px = Vec::new();
        for y in 0..H {
            for x in 0..W {
                let bar = y < bars || y >= H - bars || x < pillars || x >= W - pillars;
                px.push(extra(x, y).unwrap_or(if bar { [0.0; 3] } else { [0.3; 3] }));
            }
        }
        ScreenFrame::new(0, 0, W, H, px)
    }

    fn plain(bars: u16, pillars: u16) -> ScreenFrame {
        frame(bars, pillars, |_, _| None)
    }

    /// Runs `frames` (cycled) at 30 fps for `secs` seconds starting at `start`.
    fn run(d: &mut LetterboxDetector, frames: &[&ScreenFrame], start: f64, secs: f64) -> f64 {
        let n = (secs * 30.0).round() as usize;
        for i in 0..n {
            d.update(frames[i % frames.len()], start + i as f64 / 30.0);
        }
        start + n as f64 / 30.0
    }

    #[test]
    fn letterbox_appears_after_it_persists() {
        let mut d = LetterboxDetector::new();
        let full = CellRect::new(0, 0, W, H);
        let t = run(&mut d, &[&plain(0, 0)], 0.0, 1.0);
        assert_eq!(d.content(), full);
        let movie = plain(5, 0);
        let t = run(&mut d, &[&movie], t, GROW_AFTER - 0.2);
        assert_eq!(d.content(), full, "not yet");
        run(&mut d, &[&movie], t, 0.4);
        assert_eq!(d.content(), CellRect::new(0, 5, W, H - 5));
    }

    #[test]
    fn flickering_bars_are_never_adopted() {
        let mut d = LetterboxDetector::new();
        let (movie, full) = (plain(5, 0), plain(0, 0));
        run(&mut d, &[&movie, &full], 0.0, 10.0);
        assert_eq!(d.content(), CellRect::new(0, 0, W, H));
        // Bars every third frame are just as unstable.
        run(&mut d, &[&movie, &movie, &full], 10.0, 10.0);
        assert_eq!(d.content(), CellRect::new(0, 0, W, H));
    }

    #[test]
    fn bars_vanish_quickly_when_picture_fills_them() {
        let mut d = LetterboxDetector::new();
        let t = run(&mut d, &[&plain(5, 0)], 0.0, 3.0);
        assert_eq!(d.content().y0, 5);
        let t = run(&mut d, &[&plain(0, 0)], t, SHRINK_AFTER - 0.2);
        assert_eq!(d.content().y0, 5, "a short flash doesn't drop the bars");
        run(&mut d, &[&plain(0, 0)], t, 0.4);
        assert_eq!(d.content(), CellRect::new(0, 0, W, H));
    }

    #[test]
    fn black_and_mostly_dark_frames_change_nothing() {
        let mut d = LetterboxDetector::new();
        let t = run(&mut d, &[&plain(5, 0)], 0.0, 3.0);
        let black = frame(0, 0, |_, _| Some([0.0; 3]));
        let t = run(&mut d, &[&black], t, 5.0);
        assert_eq!(d.content().y0, 5);
        // A dark frame with a small logo: bars would be huge, so it's ignored.
        let logo = frame(0, 0, |x, y| {
            Some(if (30..34).contains(&x) && (16..20).contains(&y) {
                [1.0; 3]
            } else {
                [0.0; 3]
            })
        });
        run(&mut d, &[&logo], t, 5.0);
        assert_eq!(d.content().y0, 5);
    }

    #[test]
    fn subtitles_in_the_bottom_bar_keep_the_bars() {
        let mut d = LetterboxDetector::new();
        let t = run(&mut d, &[&plain(5, 0)], 0.0, 3.0);
        let subtitled = frame(5, 0, |x, y| {
            ((20..44).contains(&x) && y == H - 3).then_some([1.0; 3])
        });
        run(&mut d, &[&subtitled, &plain(5, 0)], t, 6.0);
        assert_eq!(d.content(), CellRect::new(0, 5, W, H - 5));
    }

    /// Bright subtitle cells on rows `lines` across columns `x0..x1`.
    fn subtitled(lines: &[u16], x0: u16, x1: u16) -> ScreenFrame {
        frame(5, 0, |x, y| {
            ((x0..x1).contains(&x) && lines.contains(&y)).then_some([0.6; 3])
        })
    }

    #[test]
    fn long_subtitle_lines_in_the_bottom_bar_keep_the_bars() {
        let mut d = LetterboxDetector::new();
        let t = run(&mut d, &[&plain(5, 0)], 0.0, 3.0);
        let movie = CellRect::new(0, 5, W, H - 5);
        assert_eq!(d.content(), movie);
        // Two lines 44 of 64 cells wide (into the outer quarters), then one 52 wide,
        // each for 4 s, as subtitles come and go.
        let two_lines = subtitled(&[H - 4, H - 2], 10, 54);
        let one_line = subtitled(&[H - 3], 6, 58);
        let t = run(&mut d, &[&two_lines], t, 4.0);
        assert_eq!(d.content(), movie, "two long lines");
        let t = run(&mut d, &[&plain(5, 0)], t, 0.3);
        run(&mut d, &[&one_line], t, 4.0);
        assert_eq!(d.content(), movie, "a line 81 % wide");
    }

    #[test]
    fn a_logo_in_a_bar_corner_doesnt_hide_the_bar() {
        // A channel logo in the top bar's right corner, from the start.
        let logo =
            |x: u16, y: u16| ((58..62).contains(&x) && (1..4).contains(&y)).then_some([0.8; 3]);
        let mut d = LetterboxDetector::new();
        let t = run(&mut d, &[&plain(0, 0)], 0.0, 1.0);
        run(&mut d, &[&frame(5, 0, logo)], t, GROW_AFTER + 0.5);
        assert_eq!(d.content(), CellRect::new(0, 5, W, H - 5));
        // The same in a pillarbox bar.
        let pillar_logo =
            |x: u16, y: u16| ((1..4).contains(&x) && (2..6).contains(&y)).then_some([0.8; 3]);
        let mut d = LetterboxDetector::new();
        run(&mut d, &[&frame(0, 8, pillar_logo)], 0.0, GROW_AFTER + 0.5);
        assert_eq!(d.content(), CellRect::new(8, 0, W - 8, H));
    }

    #[test]
    fn a_movie_starting_with_subtitles_still_gets_its_bars() {
        let mut d = LetterboxDetector::new();
        let lines = subtitled(&[H - 3], 10, 54);
        // Subtitles most of the time, with gaps of a few seconds.
        let mut t = 0.0;
        for _ in 0..3 {
            t = run(&mut d, &[&lines], t, 3.0);
            t = run(&mut d, &[&plain(5, 0)], t, 2.5);
        }
        assert_eq!(d.content(), CellRect::new(0, 5, W, H - 5));
    }

    #[test]
    fn scattered_light_never_becomes_bars() {
        // A night scene: the top and bottom rows have a light in every third cell.
        let night = frame(0, 0, |x, y| {
            let edge = !(6..H - 6).contains(&y);
            edge.then_some(if x % 3 == 0 { [0.3; 3] } else { [0.0; 3] })
        });
        let mut d = LetterboxDetector::new();
        run(&mut d, &[&night], 0.0, 10.0);
        assert_eq!(d.content(), CellRect::new(0, 0, W, H));
    }

    #[test]
    fn one_sided_dark_areas_never_become_bars() {
        // A game with a dark HUD strip at the bottom.
        let mut d = LetterboxDetector::new();
        let hud = frame(0, 0, |_, y| (y >= H - 3).then_some([0.0; 3]));
        run(&mut d, &[&hud], 0.0, 5.0);
        assert_eq!(d.content(), CellRect::new(0, 0, W, H));
        // After a movie, it only shrinks the bars where picture showed up.
        let t = run(&mut d, &[&plain(5, 0)], 5.0, 3.0);
        assert_eq!(d.content().y0, 5);
        run(&mut d, &[&hud], t, 1.0);
        assert_eq!(d.content(), CellRect::new(0, 0, W, H - 3));
    }

    #[test]
    fn short_dark_scenes_inside_a_movie_keep_the_bars() {
        let mut d = LetterboxDetector::new();
        let t = run(&mut d, &[&plain(5, 0)], 0.0, 3.0);
        // The picture's top and bottom rows go dark for a second.
        let t = run(&mut d, &[&plain(8, 0)], t, 1.0);
        assert_eq!(d.content().y0, 5);
        run(&mut d, &[&plain(5, 0)], t, 1.0);
        assert_eq!(d.content(), CellRect::new(0, 5, W, H - 5));
    }

    #[test]
    fn pillarbox_and_windowbox() {
        let mut d = LetterboxDetector::new();
        let t = run(&mut d, &[&plain(0, 8)], 0.0, 3.0);
        assert_eq!(d.content(), CellRect::new(8, 0, W - 8, H));
        run(&mut d, &[&plain(4, 8)], t, 3.0);
        assert_eq!(d.content(), CellRect::new(8, 4, W - 8, H - 4));
    }

    #[test]
    fn half_covered_cells_belong_to_the_bar() {
        // The bar edge falls in the middle of row 4 (and of row 31).
        let mut d = LetterboxDetector::new();
        let movie = frame(4, 0, |_, y| (y == 4 || y == H - 5).then_some([0.15; 3]));
        run(&mut d, &[&movie], 0.0, 3.0);
        assert_eq!(d.content(), CellRect::new(0, 5, W, H - 5));
    }

    /// A frame of the 64 x 18 grid of a 32:9 monitor: `bars` rows top and bottom
    /// and `pillars` columns each side black, the rest a mid grey.
    fn wide(bars: u16, pillars: u16) -> ScreenFrame {
        let (w, h) = (64, 18);
        let px = (0..h)
            .flat_map(|y| (0..w).map(move |x| (x, y)))
            .map(|(x, y)| {
                let bar = y < bars || y >= h - bars || x < pillars || x >= w - pillars;
                if bar { [0.0; 3] } else { [0.3; 3] }
            })
            .collect();
        ScreenFrame::new(0, 0, w, h, px)
    }

    #[test]
    fn a_film_inside_a_16_9_picture_on_32_9_gets_its_bars_above_and_below() {
        for bars in [2, 1] {
            let mut d = LetterboxDetector::new();
            run(&mut d, &[&wide(bars, 16)], 0.0, 2.0 * GROW_AFTER + 1.0);
            assert_eq!(d.content(), CellRect::new(16, bars, 48, 18 - bars), "bars of {bars}");
        }
    }

    #[test]
    fn a_4_3_picture_on_32_9_gets_its_pillars() {
        let mut d = LetterboxDetector::new();
        run(&mut d, &[&wide(0, 20)], 0.0, GROW_AFTER + 0.5);
        assert_eq!(d.content(), CellRect::new(20, 0, 44, 18));
    }

    #[test]
    fn pictures_on_32_9_that_fill_their_shape() {
        for (bars, pillars, area) in [
            (0, 0, CellRect::new(0, 0, 64, 18)),
            (0, 16, CellRect::new(16, 0, 48, 18)),
            (2, 0, CellRect::new(0, 2, 64, 16)),
        ] {
            let mut d = LetterboxDetector::new();
            run(&mut d, &[&wide(bars, pillars)], 0.0, 2.0 * GROW_AFTER + 1.0);
            assert_eq!(d.content(), area, "bars {bars}, pillars {pillars}");
        }
        // One dark row at the bottom alone is no bar.
        let px = (0..64 * 18).map(|i| if i >= 64 * 17 { [0.0; 3] } else { [0.3; 3] });
        let hud = ScreenFrame::new(0, 0, 64, 18, px.collect());
        let mut d = LetterboxDetector::new();
        run(&mut d, &[&hud], 0.0, 5.0);
        assert_eq!(d.content(), CellRect::new(0, 0, 64, 18));
    }

    #[test]
    fn a_new_grid_size_starts_over() {
        let mut d = LetterboxDetector::new();
        run(&mut d, &[&plain(5, 0)], 0.0, 3.0);
        let other = ScreenFrame::new(0, 0, 32, 18, vec![[0.3; 3]; 32 * 18]);
        assert_eq!(d.update(&other, 4.0), CellRect::new(0, 0, 32, 18));
    }
}
