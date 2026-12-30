//! The pictures of the lighting over the canvas, one for each part of it that
//! live clients show: two windows with the Lighting page at different zoom
//! levels each get the part they show, not the other's.
//!
//! Each connection asks for its own part ([`CanvasWatch::watch`]); the render
//! loop draws one picture for each different part ([`Pictures::draw`]) and every
//! connection takes the pictures meant for it ([`CanvasWatch::is_for`]). At most
//! [`MAX_VIEWS`] pictures are drawn: past that, the last covers all the parts left,
//! so many open windows cost no more than three. A connection that closes or stops
//! watching takes its part with it.

use super::{CANVAS_BUDGET, CANVAS_CELLS, CANVAS_CELLS_MAX, CANVAS_CELLS_MIN, CanvasSent, grid_size};
use crate::state::{CanvasWatch, lock};
use candela_core::engine::CanvasPicture;
use candela_core::{Engine, SignalBus};
use std::collections::BTreeMap;
use std::sync::atomic::Ordering;
use std::time::Instant;

/// At most this many pictures of the canvas are drawn at once.
pub const MAX_VIEWS: usize = 3;

/// The whole canvas: left, top, right, bottom.
const WHOLE: [f32; 4] = [0.0, 0.0, 1.0, 1.0];

/// The pictures to draw for the connections' views: each view once, the oldest
/// connection's first, at most [`MAX_VIEWS`]. Past that the last covers the
/// views left over (it is the smallest part of the canvas that holds them all).
struct Plan {
    views: Vec<[f32; 4]>,
    /// The first this many are drawn as asked; connections with other views get
    /// the last picture.
    exact: usize,
}

impl Plan {
    fn of(views: &BTreeMap<u64, [f32; 4]>) -> Self {
        let mut distinct: Vec<[f32; 4]> = Vec::new();
        for v in views.values() {
            if !distinct.contains(v) {
                distinct.push(*v);
            }
        }
        if distinct.len() <= MAX_VIEWS {
            let exact = distinct.len();
            return Self {
                views: distinct,
                exact,
            };
        }
        let rest = distinct.split_off(MAX_VIEWS - 1);
        let all = rest.iter().fold(rest[0], |[l, t, r, b], v| {
            [l.min(v[0]), t.min(v[1]), r.max(v[2]), b.max(v[3])]
        });
        distinct.push(all);
        Self {
            views: distinct,
            exact: MAX_VIEWS - 1,
        }
    }

    /// The view of the picture a connection showing `view` gets.
    fn picture_for(&self, view: [f32; 4]) -> Option<[f32; 4]> {
        if self.views[..self.exact].contains(&view) {
            Some(view)
        } else {
            self.views.last().copied()
        }
    }
}

/// The part of the canvas a picture message shows (see [`CanvasSent::frame`]).
fn view_of(picture: &[u8]) -> Option<[f32; 4]> {
    let bytes = picture.get(5..21)?;
    let mut view = [0.0; 4];
    for (v, b) in view.iter_mut().zip(bytes.chunks_exact(4)) {
        *v = f32::from_le_bytes(b.try_into().ok()?);
    }
    Some(view)
}

impl CanvasWatch {
    /// Connection `id` shows `view` of the canvas (`None`: all of it): it starts
    /// watching, or its view moved. A picture comes at once.
    pub fn watch(&self, id: u64, view: Option<[f32; 4]>) {
        let mut views = lock(&self.views);
        views.insert(id, view.unwrap_or(WHOLE));
        self.clients.store(views.len(), Ordering::Relaxed);
        self.asks.fetch_add(1, Ordering::Relaxed);
    }

    /// Connection `id` is another computer's: it gets pictures of its own, with the
    /// layers that copy the screen black. Said before it watches.
    pub fn elsewhere(&self, id: u64) {
        lock(&self.away).insert(id);
    }

    /// Connection `id` stops watching (it asked to, or it closed).
    pub fn unwatch(&self, id: u64) {
        let mut views = lock(&self.views);
        views.remove(&id);
        self.clients.store(views.len(), Ordering::Relaxed);
    }

    /// Connection `id` closed.
    pub fn closed(&self, id: u64) {
        self.unwatch(id);
        lock(&self.away).remove(&id);
    }

    /// The views of this PC's connections, or (`away`) of the others'.
    fn of(&self, away: bool) -> BTreeMap<u64, [f32; 4]> {
        let others = lock(&self.away);
        lock(&self.views).iter().filter(|(id, _)| others.contains(id) == away).map(|(id, v)| (*id, *v)).collect()
    }

    /// The parts of the canvas to draw pictures of now for this PC's pages (see
    /// [`MAX_VIEWS`]).
    #[cfg(test)]
    pub fn views(&self) -> Vec<[f32; 4]> {
        Plan::of(&self.of(false)).views
    }

    /// The pictures to draw now: this PC's views, then other computers' (`true`),
    /// each at most [`MAX_VIEWS`]. Nothing for nobody.
    pub fn pictures(&self) -> Vec<([f32; 4], bool)> {
        let mut out = Vec::new();
        for away in [false, true] {
            let views = self.of(away);
            if !views.is_empty() {
                out.extend(Plan::of(&views).views.into_iter().map(|v| (v, away)));
            }
        }
        out
    }

    /// Whether `picture` (a message of [`Pictures::draw`], drawn for other
    /// computers if `away`) is for connection `id`.
    pub fn is_for(&self, id: u64, away: bool, picture: &[u8]) -> bool {
        if lock(&self.away).contains(&id) != away {
            return false;
        }
        let views = self.of(away);
        let Some(&view) = views.get(&id) else {
            return false;
        };
        view_of(picture).is_some_and(|v| Plan::of(&views).picture_for(view) == Some(v))
    }
}

/// The pictures being drawn, one for each view of [`CanvasWatch::views`]: the
/// first keeps its grid in the engine, the others in a [`CanvasPicture`] each.
#[derive(Default)]
pub(super) struct Pictures {
    /// When the next pictures may go out.
    pub next: Option<Instant>,
    /// Someone watched: the engine keeps a grid to free when nobody does.
    pub watched: bool,
    drawn: Vec<(CanvasSent, CanvasPicture)>,
    /// Cells across the longer side of each picture (0 before the first).
    cells: f32,
}

impl Pictures {
    /// Draws a picture of each of `views` at time `t`; returns the messages that
    /// should go out (a still picture goes once, see [`CanvasSent::frame`]).
    pub fn draw(
        &mut self,
        engine: &mut Engine,
        views: &[([f32; 4], bool)],
        asks: u64,
        t: f64,
        signals: &SignalBus,
        now: Instant,
    ) -> Vec<(bool, Vec<u8>)> {
        // The pictures of views nobody shows any more go.
        self.drawn.resize_with(views.len(), Default::default);
        if self.cells == 0.0 {
            self.cells = CANVAS_CELLS;
        }
        let cells = self.cells;
        let started = Instant::now();
        let mut out = Vec::new();
        for (i, (&(view, away), (sent, picture))) in views.iter().zip(&mut self.drawn).enumerate() {
            let (cols, rows) = grid_size(view, cells);
            let colors = if away {
                engine.render_grid_in_without_screen(picture, view, cols, rows, t, signals)
            } else if i == 0 {
                engine.render_grid(view, cols, rows, t, signals)
            } else {
                engine.render_grid_in(picture, view, cols, rows, t, signals)
            };
            out.extend(sent.frame(view, cols, rows, colors, asks, now).map(|p| (away, p)));
            self.next = sent.next;
            self.watched = true;
        }
        self.cells = next_cells(cells, started.elapsed());
        out
    }
}

/// The cells for the next pictures, after these took `took`: coarser past the
/// budget, finer under half of it (in steps of 8, so a picture that costs about
/// the same keeps its grid instead of placing its points anew each time).
fn next_cells(cells: f32, took: std::time::Duration) -> f32 {
    let step = |c: f32| ((c / 8.0).round() * 8.0).clamp(CANVAS_CELLS_MIN, CANVAS_CELLS_MAX);
    if took > CANVAS_BUDGET {
        step((cells * 0.85).min(cells - 8.0))
    } else if took * 2 < CANVAS_BUDGET {
        step((cells * 1.15).max(cells + 8.0))
    } else {
        cells
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn watch() -> CanvasWatch {
        CanvasWatch::default()
    }

    const LEFT: [f32; 4] = [0.0, 0.0, 0.5, 1.0];
    const RIGHT: [f32; 4] = [0.5, 0.0, 1.0, 1.0];

    /// A picture message of `view`, as [`CanvasSent::frame`] makes them.
    fn picture(view: [f32; 4]) -> Vec<u8> {
        CanvasSent::default()
            .frame(view, 1, 1, &[candela_core::Color::BLACK], 0, Instant::now())
            .unwrap()
    }

    #[test]
    fn each_connection_gets_the_picture_of_its_own_view() {
        let w = watch();
        w.watch(1, Some(LEFT));
        w.watch(2, Some(RIGHT));
        w.watch(3, Some(LEFT));
        assert_eq!(w.views(), vec![LEFT, RIGHT], "the same view is drawn once");
        assert_eq!(w.clients.load(Ordering::Relaxed), 3);
        assert!(w.is_for(1, false, &picture(LEFT)) && !w.is_for(1, false, &picture(RIGHT)));
        assert!(w.is_for(2, false, &picture(RIGHT)) && !w.is_for(2, false, &picture(LEFT)));
        assert!(w.is_for(3, false, &picture(LEFT)));
        assert!(!w.is_for(4, false, &picture(LEFT)), "not watching");
        assert!(!w.is_for(1, false, &[2, 1, 0]), "not a picture");
        // One moves its view; one closes: its view goes.
        w.watch(1, None);
        w.unwatch(2);
        assert_eq!(w.views(), vec![WHOLE, LEFT]);
        assert!(w.is_for(1, false, &picture(WHOLE)));
        assert!(!w.is_for(2, false, &picture(RIGHT)));
        assert_eq!(w.clients.load(Ordering::Relaxed), 2);
    }

    #[test]
    fn other_computers_get_pictures_of_their_own() {
        let w = watch();
        w.watch(1, None);
        assert_eq!(w.pictures(), vec![(WHOLE, false)], "only this PC's: no other picture is drawn");
        w.elsewhere(2);
        w.watch(2, None);
        assert_eq!(w.pictures(), vec![(WHOLE, false), (WHOLE, true)]);
        assert!(w.is_for(1, false, &picture(WHOLE)) && !w.is_for(1, true, &picture(WHOLE)));
        assert!(w.is_for(2, true, &picture(WHOLE)) && !w.is_for(2, false, &picture(WHOLE)), "never this PC's picture");
        w.closed(2);
        assert_eq!(w.pictures(), vec![(WHOLE, false)]);
        assert!(lock(&w.away).is_empty());
    }

    #[test]
    fn many_views_cost_three_pictures_at_most() {
        let w = watch();
        let strip = |i: usize| [i as f32 * 0.1, 0.2, i as f32 * 0.1 + 0.1, 0.4];
        for i in 0..6 {
            w.watch(i as u64, Some(strip(i)));
        }
        let views = w.views();
        assert_eq!(views.len(), MAX_VIEWS);
        assert_eq!(views[..2], [strip(0), strip(1)]);
        // The third covers the rest.
        let rest = [0.2, 0.2, 0.6, 0.4];
        for (a, b) in views[2].iter().zip(rest) {
            assert!((a - b).abs() < 1e-6, "{views:?}");
        }
        assert!(w.is_for(0, false, &picture(strip(0))));
        for i in 2..6 {
            assert!(w.is_for(i, false, &picture(views[2])), "{i}");
            assert!(!w.is_for(i, false, &picture(strip(i as usize))), "{i}");
        }
        // Fewer again: each its own.
        for i in 3..6 {
            w.unwatch(i);
        }
        assert_eq!(w.views(), vec![strip(0), strip(1), strip(2)]);
    }

    #[test]
    fn the_pictures_follow_the_views_and_go_with_them() {
        let mut engine = Engine::new();
        let scene: candela_core::SceneSpec = serde_json::from_value(serde_json::json!({ "layers": [{ "name": "ramp",
            "effect": { "type": "gradient", "palette": [ { "pos": 0, "color": "#ff0000" }, { "pos": 1, "color": "#0000ff" } ] } }] }))
        .unwrap();
        engine.set_scene(scene).unwrap();
        let bus = SignalBus::new();
        let mut pictures = Pictures::default();
        let now = Instant::now();
        let out: Vec<Vec<u8>> = pictures.draw(&mut engine, &[(LEFT, false), (RIGHT, false)], 1, 1.0, &bus, now).into_iter().map(|(_, p)| p).collect();
        let views: Vec<_> = out.iter().map(|p| view_of(p).unwrap()).collect();
        assert_eq!(views, vec![LEFT, RIGHT]);
        // The left half is redder, the right half bluer.
        let red_and_blue = |p: &[u8]| {
            p[21..].chunks_exact(3).fold((0u64, 0u64), |(r, b), c| {
                (r + u64::from(c[0]), b + u64::from(c[2]))
            })
        };
        let ((r0, b0), (r1, b1)) = (red_and_blue(&out[0]), red_and_blue(&out[1]));
        assert!(r0 > b0 && b1 > r1, "left {r0}/{b0}, right {r1}/{b1}");
        assert!(pictures.watched && pictures.next.is_some());
        // Unchanged: nothing goes out again (at the same grid: a cheap picture
        // gets finer, and a finer one goes out). The right one closed: only the left.
        pictures.cells = CANVAS_CELLS;
        assert!(
            pictures
                .draw(&mut engine, &[(LEFT, false), (RIGHT, false)], 1, 1.0, &bus, now)
                .is_empty()
        );
        assert_eq!(
            pictures.draw(&mut engine, &[(LEFT, false)], 2, 1.0, &bus, now).len(),
            1
        );
        assert_eq!(pictures.drawn.len(), 1);
    }

    #[test]
    fn the_picture_gets_finer_while_cheap_and_coarser_when_costly() {
        use std::time::Duration;
        let cheap = Duration::from_micros(200);
        let costly = CANVAS_BUDGET * 2;
        let mut c = CANVAS_CELLS;
        for _ in 0..30 {
            c = next_cells(c, cheap);
        }
        assert_eq!(c, CANVAS_CELLS_MAX, "a cheap effect ends at the finest picture");
        for _ in 0..30 {
            c = next_cells(c, costly);
        }
        assert_eq!(c, CANVAS_CELLS_MIN, "a costly one at the coarsest");
        // About the budget: kept.
        assert_eq!(next_cells(128.0, CANVAS_BUDGET * 3 / 4), 128.0);
        assert_eq!(next_cells(128.0, cheap) % 8.0, 0.0);
    }
}
