//! Draws a laid-out block into a picture with per-pixel alpha: premultiplied RGBA
//! from tiny-skia, turned into the premultiplied BGRA a 32-bit DIB for
//! `UpdateLayeredWindow` holds.
//!
//! The standard look follows the website's dark theme ("Line & light"): light
//! numbers, grey labels and units, in the LCD dashboards' font; the user's text
//! style can colour and size each text (see [`crate::layout::Ink`]). Behind them
//! either a quiet dark plate with small rounded corners, or, without the plate, a
//! thin dark outline that keeps the text readable over a bright sky. No glow. A
//! frame-time graph is a thin line in its colour over a faint area, on a faint
//! baseline. A cover is the picture in a square with rounded corners (cut to its
//! middle when it isn't square); its sample a quiet grey square with a ring.

use crate::layout::{BOLD_SHIFT, Cover, CoverPicture, Graph, Laid, PlacedCover, Text, Tone};
use candela_lcd::render::text::{Align, Font};
use tiny_skia::{
    FillRule, FilterQuality, LineCap, LineJoin, Paint, Path, PathBuilder, Pattern, Pixmap, Rect,
    SpreadMode, Stroke, Transform,
};

/// The plate: the website's darkest graphite, at 78 % (straight RGBA).
pub const PLATE: [u8; 4] = [17, 18, 20, 200];
/// Numbers, labels and units (the website's text colours).
pub const VALUE: [u8; 3] = [236, 236, 238];
pub const LABEL: [u8; 3] = [163, 166, 173];
pub const UNIT: [u8; 3] = [139, 142, 149];
/// The standard labels and units without a full plate behind them: near white,
/// as grey ones turn into smudges over a bright game.
pub const BARE_LABEL: [u8; 3] = [222, 224, 228];
pub const BARE_UNIT: [u8; 3] = [206, 209, 214];
/// The edge of bare text: black at this alpha around numbers, and a full one
/// around the small labels and units, which need it most.
pub const OUTLINE_ALPHA: u8 = 210;
const OUTLINE_ALPHA_SMALL: u8 = 255;
/// The edge of bars and graph lines, and the lighter one of covers and a
/// graph's baseline.
const SHAPE_EDGE: u8 = 150;
const SHAPE_EDGE_LIGHT: u8 = 110;
/// Corner radius of the plate at scale 1.
const RADIUS: f32 = 6.0;
/// The unfilled part of a bar: its colour at this alpha.
const TRACK_ALPHA: u8 = 60;
/// The area under a graph's line: its colour at this alpha.
const GRAPH_FILL_ALPHA: u8 = 40;
/// A graph's line width at scale 1.
const GRAPH_LINE: f32 = 1.5;
/// A cover's sample: a quiet grey, and its ring a little lighter.
pub const SAMPLE_COVER: [u8; 3] = [72, 76, 84];
const SAMPLE_RING: [u8; 3] = [112, 117, 126];

fn paint(rgb: [u8; 3], alpha: u8) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color_rgba8(rgb[0], rgb[1], rgb[2], alpha);
    p.anti_alias = true;
    p
}

fn rounded_rect(w: f32, h: f32, r: f32) -> Option<Path> {
    rounded_rect_at(0.0, 0.0, w, h, r)
}

fn rounded_rect_at(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<Path> {
    let path = rounded_rect_origin(w, h, r)?;
    if x == 0.0 && y == 0.0 {
        return Some(path);
    }
    path.transform(Transform::from_translate(x, y))
}

fn rounded_rect_origin(w: f32, h: f32, r: f32) -> Option<Path> {
    // `max`: a picture of no size (or a NaN) has no room for corners, and `clamp`
    // would panic with its upper end below 0.
    let r = r.clamp(0.0, (w.min(h) / 2.0).max(0.0));
    if r < 0.5 {
        return Rect::from_xywh(0.0, 0.0, w, h).map(PathBuilder::from_rect);
    }
    // Quarter circles as cubic Béziers.
    let k = r * 0.552_284_8;
    let mut pb = PathBuilder::new();
    pb.move_to(r, 0.0);
    pb.line_to(w - r, 0.0);
    pb.cubic_to(w - r + k, 0.0, w, r - k, w, r);
    pb.line_to(w, h - r);
    pb.cubic_to(w, h - r + k, w - r + k, h, w - r, h);
    pb.line_to(r, h);
    pb.cubic_to(r - k, h, 0.0, h - r + k, 0.0, h - r);
    pb.line_to(0.0, r);
    pb.cubic_to(0.0, r - k, r - k, 0.0, r, 0.0);
    pb.close();
    pb.finish()
}

/// Draws one text with `p`, `dx`/`dy` pixels off its place (twice, a hair apart,
/// when bold).
fn draw_text(pm: &mut Pixmap, font: &mut Font, t: &Text, dx: f32, dy: f32, p: &Paint) {
    let align = if t.right { Align::Right } else { Align::Left };
    font.draw(pm, &t.text, t.x + dx, t.baseline + dy, t.size, align, t.tabular, p);
    if t.bold {
        let shift = (t.size * BOLD_SHIFT).max(0.5);
        // Right-aligned text grows to the left, so its right edge stays put.
        let shift = if t.right { -shift } else { shift };
        font.draw(pm, &t.text, t.x + dx + shift, t.baseline + dy, t.size, align, t.tabular, p);
    }
}

fn fill_rect(pm: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, p: &Paint) {
    if let Some(r) = Rect::from_xywh(x, y, w, h) {
        pm.fill_rect(r, p, Transform::identity(), None);
    }
}

/// A graph's points in pixels, in runs between the missing ones.
fn graph_runs(g: &Graph) -> Vec<Vec<(f32, f32)>> {
    let n = g.heights.len();
    let step = if n > 1 { g.width / (n - 1) as f32 } else { 0.0 };
    let mut runs = Vec::new();
    let mut run = Vec::new();
    for (i, &h) in g.heights.iter().enumerate() {
        if h.is_nan() {
            if !run.is_empty() {
                runs.push(std::mem::take(&mut run));
            }
            continue;
        }
        let x = if n > 1 { g.x + step * i as f32 } else { g.x + g.width / 2.0 };
        run.push((x, g.y + g.height * (1.0 - h.clamp(0.0, 1.0))));
    }
    if !run.is_empty() {
        runs.push(run);
    }
    runs
}

/// The line through a graph's points and the area under it.
fn graph_paths(g: &Graph) -> (Option<Path>, Option<Path>) {
    let bottom = g.y + g.height;
    let (mut line, mut area) = (PathBuilder::new(), PathBuilder::new());
    for run in graph_runs(g) {
        let (x0, y0) = run[0];
        line.move_to(x0, y0);
        area.move_to(x0, bottom);
        area.line_to(x0, y0);
        for &(x, y) in &run[1..] {
            line.line_to(x, y);
            area.line_to(x, y);
        }
        if run.len() == 1 {
            // A point on its own still shows.
            line.line_to(x0 + 1.0, y0);
        }
        area.line_to(run[run.len() - 1].0, bottom);
        area.close();
    }
    (line.finish(), area.finish())
}

fn stroke(width: f32) -> Stroke {
    Stroke {
        width,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Stroke::default()
    }
}

/// A cover's picture as a `side`×`side` premultiplied pixmap: cut to the
/// middle square, then scaled by area averaging (sharper than the pattern's own
/// filter when made much smaller).
fn cover_pixmap(p: &CoverPicture, side: u32) -> Option<Pixmap> {
    let sq = p.width.min(p.height);
    let (x0, y0) = ((p.width - sq) / 2, (p.height - sq) / 2);
    let mut square = Vec::with_capacity((sq * sq * 4) as usize);
    for y in y0..y0 + sq {
        let start = ((y * p.width + x0) * 4) as usize;
        square.extend_from_slice(p.rgba.get(start..start + (sq * 4) as usize)?);
    }
    let picture = candela_lcd::picture::Picture::still(sq, sq, square)?.resized(side, side);
    let rgba = picture.frame_rgba(0);
    let mut pm = Pixmap::new(side, side)?;
    for (dst, src) in pm.data_mut().chunks_exact_mut(4).zip(rgba.chunks_exact(4)) {
        let a = u16::from(src[3]);
        let m = |v: u8| ((u16::from(v) * a + 127) / 255) as u8;
        dst.copy_from_slice(&[m(src[0]), m(src[1]), m(src[2]), src[3]]);
    }
    Some(pm)
}

/// Draws a cover in its rounded square: the picture, or the sample.
fn draw_cover(pm: &mut Pixmap, c: &PlacedCover, s: f32) {
    let Some(square) = rounded_rect_at(c.x, c.y, c.side, c.side, c.radius) else {
        return;
    };
    match &c.cover {
        Cover::Picture(p) => {
            let Some(pic) = cover_pixmap(p, c.side.round().max(1.0) as u32) else {
                return;
            };
            let paint = Paint {
                shader: Pattern::new(
                    pic.as_ref(),
                    SpreadMode::Pad,
                    FilterQuality::Nearest,
                    1.0,
                    Transform::from_translate(c.x, c.y),
                ),
                anti_alias: true,
                ..Paint::default()
            };
            pm.fill_path(&square, &paint, FillRule::Winding, Transform::identity(), None);
        }
        Cover::Sample => {
            pm.fill_path(&square, &paint(SAMPLE_COVER, 255), FillRule::Winding, Transform::identity(), None);
            let mid = (c.x + c.side / 2.0, c.y + c.side / 2.0);
            if let Some(ring) = PathBuilder::from_circle(mid.0, mid.1, c.side * 0.3) {
                let width = (1.5 * s).max(1.0);
                pm.stroke_path(&ring, &paint(SAMPLE_RING, 255), &stroke(width), Transform::identity(), None);
            }
            if let Some(dot) = PathBuilder::from_circle(mid.0, mid.1, (c.side * 0.07).max(1.0)) {
                pm.fill_path(&dot, &paint(SAMPLE_RING, 255), FillRule::Winding, Transform::identity(), None);
            }
        }
    }
}

/// What edges text gets so it reads over a bright game.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Edge {
    /// None (on a plate it needs none).
    #[default]
    None,
    /// A thin dark line all around.
    Outline,
    /// A dark copy a pixel down and right.
    Shadow,
}

/// What is behind a layer's text and around it: the plate (its colour, alpha,
/// corners, padding and border) and the text's edge. A plate with alpha 0 is no
/// plate.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Backdrop {
    /// Straight RGBA.
    pub fill: [u8; 4],
    /// Corner radius, padding and border width, in pixels at scale 1.
    pub radius: f32,
    pub padding: f32,
    pub border: [u8; 4],
    pub border_width: f32,
    pub edge: Edge,
    /// The alpha of a plate that is drawn behind the text by somebody else (a
    /// group's plate around its layers), or 0.
    pub behind: u8,
}

impl Default for Backdrop {
    /// The standard plate.
    fn default() -> Self {
        Self::plate()
    }
}

impl Backdrop {
    /// The standard dark plate with small rounded corners.
    pub const fn plate() -> Self {
        Self {
            fill: PLATE,
            radius: RADIUS,
            padding: crate::layout::PAD_PLATE,
            border: [0, 0, 0, 0],
            border_width: 0.0,
            edge: Edge::None,
            behind: 0,
        }
    }

    /// Bare text with a thin dark outline.
    pub const fn bare() -> Self {
        Self {
            fill: [0, 0, 0, 0],
            radius: 0.0,
            padding: crate::layout::PAD_BARE,
            border: [0, 0, 0, 0],
            border_width: 0.0,
            edge: Edge::Outline,
            behind: 0,
        }
    }

    /// The standard plate, or bare text (the `plate` switch of earlier versions).
    pub const fn of(plate: bool) -> Self {
        if plate { Self::plate() } else { Self::bare() }
    }

    /// Whether a plate is drawn.
    pub fn has_plate(&self) -> bool {
        self.fill[3] > 0
    }

    /// Whether a border is drawn.
    pub fn has_border(&self) -> bool {
        self.border[3] > 0 && self.border_width > 0.0
    }

    /// The same text edge without the plate and border (a layer in a group with
    /// one plate behind all), with `padding`.
    pub fn without_plate(&self, padding: f32) -> Self {
        Self {
            fill: [0, 0, 0, 0],
            border: [0, 0, 0, 0],
            border_width: 0.0,
            padding,
            behind: self.fill[3].max(self.behind),
            ..*self
        }
    }

    /// Whether the text has less than the standard plate behind it, so that the
    /// standard grey labels and units are drawn near white.
    pub fn light_text(&self) -> bool {
        self.fill[3].max(self.behind) < PLATE[3]
    }

    /// The colour `t` is drawn in: its own, but the standard grey of labels and
    /// units near white when [`Self::light_text`].
    pub fn text_color(&self, t: &Text) -> [u8; 3] {
        if !self.light_text() {
            return t.color;
        }
        match t.color {
            LABEL => BARE_LABEL,
            UNIT => BARE_UNIT,
            c => c,
        }
    }
}

/// The alpha of the dark edge around `t`: full around small text, a little less
/// around numbers, and the numbers' for every shadow.
fn edge_alpha(t: &Text, edge: Edge) -> u8 {
    if t.tone == Tone::Value || edge == Edge::Shadow { OUTLINE_ALPHA } else { OUTLINE_ALPHA_SMALL }
}

/// The picture of `laid`, on the plate when `plate`; `None` only if the size is
/// absurd.
pub fn render(laid: &Laid, font: &mut Font, plate: bool) -> Option<Pixmap> {
    render_with(laid, font, &Backdrop::of(plate))
}

/// Draws the plate (and its border) of `backdrop` over the whole of `pm`, at
/// scale `s`.
pub fn draw_plate(pm: &mut Pixmap, backdrop: &Backdrop, s: f32) {
    let (w, h) = (pm.width() as f32, pm.height() as f32);
    let radius = backdrop.radius.max(0.0) * s;
    if backdrop.has_plate() {
        let [r, g, b, a] = backdrop.fill;
        if let Some(path) = rounded_rect(w, h, radius) {
            pm.fill_path(&path, &paint([r, g, b], a), FillRule::Winding, Transform::identity(), None);
        }
    }
    if backdrop.has_border() {
        let [r, g, b, a] = backdrop.border;
        let width = (backdrop.border_width * s).max(1.0);
        let half = width / 2.0;
        if let Some(path) = rounded_rect_at(half, half, w - width, h - width, (radius - half).max(0.0)) {
            let line = Stroke { width, ..Stroke::default() };
            pm.stroke_path(&path, &paint([r, g, b], a), &line, Transform::identity(), None);
        }
    }
}

/// The picture of `laid` with `backdrop` behind it; `None` only if the size is
/// absurd.
pub fn render_with(laid: &Laid, font: &mut Font, backdrop: &Backdrop) -> Option<Pixmap> {
    let mut pm = Pixmap::new(laid.width.max(1), laid.height.max(1))?;
    let s = laid.scale;
    draw_plate(&mut pm, backdrop, s);
    // One pixel (more when scaled up) of dark edge: on every side of the text, or
    // down and to the right of it as a shadow.
    let o = s.round().max(1.0);
    let offsets: &[(f32, f32)] = match backdrop.edge {
        Edge::None => &[],
        Edge::Outline => &[(-o, 0.0), (o, 0.0), (0.0, -o), (0.0, o)],
        Edge::Shadow => &[(o, o)],
    };
    if !offsets.is_empty() {
        let strong = paint([0, 0, 0], SHAPE_EDGE);
        let light = paint([0, 0, 0], SHAPE_EDGE_LIGHT);
        let shadow = backdrop.edge == Edge::Shadow;
        for t in &laid.texts {
            let outline = paint([0, 0, 0], edge_alpha(t, backdrop.edge));
            for &(dx, dy) in offsets {
                draw_text(&mut pm, font, t, dx, dy, &outline);
            }
        }
        let (sx, sy, grow) = if shadow { (o, o, 0.0) } else { (-o, -o, 2.0 * o) };
        for b in &laid.bars {
            fill_rect(&mut pm, b.x + sx, b.y + sy, b.width + grow, b.height + grow, &strong);
        }
        if let Some(c) = &laid.cover
            && let Some(edge) = rounded_rect_at(c.x + sx, c.y + sy, c.side + grow, c.side + grow, c.radius + grow / 2.0)
        {
            pm.fill_path(&edge, &light, FillRule::Winding, Transform::identity(), None);
        }
        for g in &laid.graphs {
            let line = (GRAPH_LINE * s).max(1.0);
            fill_rect(&mut pm, g.x + sx, g.y + g.height - line + sy, g.width + grow, line + grow, &light);
            if let (Some(path), _) = graph_paths(g) {
                let (path, width) = if shadow {
                    (path.transform(Transform::from_translate(o, o)), line)
                } else {
                    (Some(path), line + 2.0 * o)
                };
                if let Some(path) = path {
                    pm.stroke_path(&path, &strong, &stroke(width), Transform::identity(), None);
                }
            }
        }
    }
    if let Some(c) = &laid.cover {
        draw_cover(&mut pm, c, s);
    }
    for b in &laid.bars {
        fill_rect(&mut pm, b.x, b.y, b.width, b.height, &paint(b.color, TRACK_ALPHA));
        let filled = (b.width * b.fraction).round();
        if filled > 0.0 {
            fill_rect(&mut pm, b.x, b.y, filled, b.height, &paint(b.color, 255));
        }
    }
    for g in &laid.graphs {
        let line = (GRAPH_LINE * s).max(1.0);
        fill_rect(&mut pm, g.x, g.y + g.height - line, g.width, line, &paint(g.color, TRACK_ALPHA));
        let (path, area) = graph_paths(g);
        if let Some(area) = area {
            let fill = paint(g.color, GRAPH_FILL_ALPHA);
            pm.fill_path(&area, &fill, FillRule::Winding, Transform::identity(), None);
        }
        if let Some(path) = path {
            pm.stroke_path(&path, &paint(g.color, 255), &stroke(line), Transform::identity(), None);
        }
    }
    for t in &laid.texts {
        draw_text(&mut pm, font, t, 0.0, 0.0, &paint(backdrop.text_color(t), 255));
    }
    Some(pm)
}

/// The picture as straight (not premultiplied) RGBA, for a PNG.
pub fn straight_rgba(pm: &Pixmap) -> Vec<u8> {
    let mut out = Vec::with_capacity(pm.data().len());
    for px in pm.pixels() {
        let c = px.demultiply();
        out.extend_from_slice(&[c.red(), c.green(), c.blue(), c.alpha()]);
    }
    out
}

/// Copies premultiplied RGBA pixels into `out` as premultiplied BGRA (a 32-bit
/// top-down DIB). Copies as many whole pixels as both hold.
pub fn copy_bgra(rgba: &[u8], out: &mut [u8]) {
    for (src, dst) in rgba.chunks_exact(4).zip(out.chunks_exact_mut(4)) {
        dst[0] = src[2];
        dst[1] = src[1];
        dst[2] = src[0];
        dst[3] = src[3];
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::{Block, Cell, Content, Ink, Row, lay_out};
    use std::sync::Arc;

    fn block() -> Block {
        Block {
            rows: vec![
                Row::cells(
                    "FPS",
                    vec![Cell::new("144", "", "888"), Cell::new("6.9", "ms", "88.8")],
                ),
                Row::cells(
                    "GPU",
                    vec![Cell::new("62", "°C", "88"), Cell::new("98", "%", "100")],
                ),
            ],
            ..Block::default()
        }
    }

    fn draw(plate: bool) -> (Laid, Pixmap) {
        let mut font = Font::embedded();
        let laid = lay_out(&block(), &font, 1.0, plate);
        let pm = render(&laid, &mut font, plate).unwrap();
        (laid, pm)
    }

    #[test]
    fn the_picture_is_premultiplied_and_has_the_laid_out_size() {
        for plate in [true, false] {
            let (laid, pm) = draw(plate);
            assert_eq!((pm.width(), pm.height()), (laid.width, laid.height));
            for px in pm.pixels() {
                assert!(
                    px.red() <= px.alpha() && px.green() <= px.alpha() && px.blue() <= px.alpha()
                );
            }
        }
    }

    #[test]
    fn the_plate_is_dark_with_rounded_corners_and_light_text() {
        let (laid, pm) = draw(true);
        let px = |x: u32, y: u32| pm.pixel(x, y).unwrap();
        // The very corner is outside the rounding.
        assert!(px(0, 0).alpha() < 40, "corner alpha {}", px(0, 0).alpha());
        // Away from text the plate shows: its alpha, dark.
        let edge = px(laid.width / 2, 1);
        assert_eq!(edge.alpha(), PLATE[3]);
        assert!(edge.red() < 20);
        // Somewhere the numbers are drawn nearly white and opaque.
        let bright = pm
            .pixels()
            .iter()
            .filter(|p| p.alpha() == 255 && p.red() > 200)
            .count();
        assert!(bright > 20, "{bright} bright pixels");
    }

    #[test]
    fn bare_text_is_transparent_around_and_outlined() {
        let (laid, pm) = draw(false);
        let clear = pm.pixels().iter().filter(|p| p.alpha() == 0).count();
        let total = (laid.width * laid.height) as usize;
        assert!(clear > total / 2, "mostly see-through: {clear} of {total}");
        // The outline: dark pixels that are not see-through.
        let dark = pm
            .pixels()
            .iter()
            .filter(|p| p.alpha() > 100 && p.red() < 40)
            .count();
        assert!(dark > 20, "{dark} outline pixels");
        let bright = pm
            .pixels()
            .iter()
            .filter(|p| p.alpha() == 255 && p.red() > 200)
            .count();
        assert!(bright > 20);
    }

    #[test]
    fn a_graph_is_a_line_over_a_faint_area_with_gaps_where_points_are_missing() {
        let mut font = Font::embedded();
        let green = Ink {
            color: [20, 200, 20],
            ..Ink::VALUE
        };
        // The left half at half height, nothing on the right.
        let mut heights = vec![0.5f32; 60];
        heights.extend([f32::NAN; 60]);
        let block = Block {
            rows: vec![Row::new("", Content::Graph { heights, ink: green })],
            ..Block::default()
        };
        for plate in [true, false] {
            let laid = lay_out(&block, &font, 1.0, plate);
            let pm = render(&laid, &mut font, plate).unwrap();
            let g = &laid.graphs[0];
            let px = |x: f32, y: f32| pm.pixel(x as u32, y as u32).unwrap();
            let x = g.x + g.width * 0.25;
            let mid = g.y + g.height / 2.0;
            // The line, opaque, at half height.
            let on = (-1..=1).map(|d| px(x, mid + d as f32)).max_by_key(|p| p.green()).unwrap();
            assert!(on.green() > 150 && on.alpha() > 200, "{on:?}");
            // Under it the faint area, above it none of the graph's colour.
            let under = px(x, g.y + g.height * 0.8);
            assert!(under.green() > under.red() + 15, "{under:?}");
            let above = px(x, g.y + g.height * 0.2);
            assert!(above.green() <= above.red() + 5, "{above:?}");
            // Where points are missing: only the faint baseline.
            let gap = px(g.x + g.width * 0.75, mid);
            assert!(gap.green() <= gap.red() + 5, "{gap:?}");
            let base = px(g.x + g.width * 0.75, g.y + g.height - 1.0);
            assert!(base.green() > base.red() && base.alpha() < 255, "{base:?}");
        }
    }

    #[test]
    fn a_cover_is_drawn_in_its_rounded_square_and_a_sample_is_grey() {
        let mut font = Font::embedded();
        // A wide picture: red on the left third, green in the middle, blue on the right.
        let (w, h) = (90u32, 30u32);
        let mut rgba = Vec::new();
        for _ in 0..h {
            for x in 0..w {
                rgba.extend_from_slice(match x / 30 {
                    0 => &[255, 0, 0, 255],
                    1 => &[0, 255, 0, 255],
                    _ => &[0, 0, 255, 255],
                });
            }
        }
        let picture = Arc::new(CoverPicture::new(w, h, rgba).unwrap());
        let song = |cover| Block {
            rows: vec![
                Row::new("", Content::Text { text: "Song".into(), ink: Ink::VALUE }),
                Row::new("", Content::Note("Artist".into())),
            ],
            cover: Some(cover),
            line: false,
        };
        for plate in [true, false] {
            let laid = lay_out(&song(Cover::Picture(Arc::clone(&picture))), &font, 1.0, plate);
            let pm = render(&laid, &mut font, plate).unwrap();
            let c = laid.cover.as_ref().unwrap();
            let px = |x: f32, y: f32| pm.pixel(x as u32, y as u32).unwrap();
            // Cut to its middle: green fills the square.
            let mid = px(c.x + c.side / 2.0, c.y + c.side / 2.0);
            assert!(mid.green() > 240 && mid.red() < 10 && mid.blue() < 10, "{mid:?}");
            let near_left = px(c.x + 2.0, c.y + c.side / 2.0);
            assert!(near_left.green() > 200, "no red from the cut part: {near_left:?}");
            // The very corner is outside the rounding.
            let corner = px(c.x, c.y);
            assert!(corner.green() < 150, "rounded: {corner:?}");
        }
        let laid = lay_out(&song(Cover::Sample), &font, 1.0, true);
        let pm = render(&laid, &mut font, true).unwrap();
        let c = laid.cover.as_ref().unwrap();
        let edge = pm.pixel((c.x + 3.0) as u32, (c.y + c.side / 2.0) as u32).unwrap();
        assert_eq!((edge.red(), edge.green(), edge.blue(), edge.alpha()), (SAMPLE_COVER[0], SAMPLE_COVER[1], SAMPLE_COVER[2], 255));
    }

    /// The relative luminance of a colour (sRGB).
    fn luminance(c: [f32; 3]) -> f32 {
        let lin = |v: f32| {
            let v = v / 255.0;
            if v <= 0.040_45 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * lin(c[0]) + 0.7152 * lin(c[1]) + 0.0722 * lin(c[2])
    }

    fn contrast(a: [f32; 3], b: [f32; 3]) -> f32 {
        let (la, lb) = (luminance(a), luminance(b));
        (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
    }

    /// `top` at `alpha` over `under`.
    fn over(top: [u8; 3], alpha: u8, under: [f32; 3]) -> [f32; 3] {
        let a = f32::from(alpha) / 255.0;
        [0, 1, 2].map(|i| f32::from(top[i]) * a + under[i] * (1.0 - a))
    }

    #[test]
    fn bare_text_and_glass_read_over_white_black_and_grey() {
        let font = Font::embedded();
        // Glass as the page offers it.
        let glass = Backdrop {
            fill: [11, 13, 18, 179],
            radius: 10.0,
            padding: 10.0,
            border: [255, 255, 255, 255],
            border_width: 1.0,
            edge: Edge::Shadow,
            behind: 0,
        };
        let mut block = block();
        block.rows.push(Row::new("", Content::Note("Artist".into())));
        for backdrop in [Backdrop::bare(), glass] {
            let laid = crate::layout::lay_out_padded(&block, &font, 1.0, backdrop.padding);
            for bg in [[255.0; 3], [0.0; 3], [128.0; 3]] {
                // What is right around the text: the plate over the game, or the
                // text's dark edge.
                for t in &laid.texts {
                    let around = if backdrop.has_plate() {
                        over([backdrop.fill[0], backdrop.fill[1], backdrop.fill[2]], backdrop.fill[3], bg)
                    } else {
                        over([0, 0, 0], edge_alpha(t, backdrop.edge), bg)
                    };
                    let ink = backdrop.text_color(t).map(f32::from);
                    let c = contrast(ink, around);
                    assert!(c >= 3.0, "{:?} over {bg:?} on {:?}: {c:.2}", t.text, backdrop.edge);
                }
            }
        }
        // A colour of the user's own stays as it is.
        let laid = lay_out(&block, &font, 1.0, false);
        let own = Text { color: [200, 30, 30], ..laid.texts[0].clone() };
        assert_eq!(Backdrop::bare().text_color(&own), [200, 30, 30]);
        // On the dark plate and inside a group's dark plate the grey stays.
        let label = laid.texts.iter().find(|t| t.tone == Tone::Label).unwrap();
        assert_eq!(Backdrop::plate().text_color(label), LABEL);
        assert_eq!(Backdrop::plate().without_plate(0.0).text_color(label), LABEL);
        assert_eq!(Backdrop::bare().text_color(label), BARE_LABEL);
    }

    #[test]
    fn corners_of_a_plate_without_room_never_panic() {
        assert!(rounded_rect_origin(-4.0, 10.0, 6.0).is_none_or(|p| p.bounds().width() >= 0.0));
        let _ = rounded_rect_origin(f32::NAN, 10.0, 6.0);
        let _ = rounded_rect_origin(10.0, 10.0, f32::NAN);
    }

    #[test]
    fn bgra_swaps_red_and_blue() {
        let rgba = [10, 20, 30, 40, 1, 2, 3, 4];
        let mut out = [0u8; 8];
        copy_bgra(&rgba, &mut out);
        assert_eq!(out, [30, 20, 10, 40, 3, 2, 1, 4]);
        // A shorter target gets the pixels that fit.
        let mut short = [0u8; 4];
        copy_bgra(&rgba, &mut short);
        assert_eq!(short, [30, 20, 10, 40]);
    }

    #[test]
    fn colours_bold_and_bars_reach_the_picture() {
        let mut font = Font::embedded();
        let red = Ink {
            color: [230, 20, 20],
            bold: true,
            ..Ink::VALUE
        };
        let block = Block {
            rows: vec![
                Row::cells("", vec![Cell::new("1234", "", "8888").inked(red, Ink::UNIT)]),
                Row::new(
                    "",
                    Content::Bar {
                        fraction: 0.5,
                        ink: Ink {
                            color: [20, 200, 20],
                            ..Ink::VALUE
                        },
                    },
                ),
            ],
            ..Block::default()
        };
        let laid = lay_out(&block, &font, 1.0, true);
        let pm = render(&laid, &mut font, true).unwrap();
        let reds = pm
            .pixels()
            .iter()
            .filter(|p| p.alpha() == 255 && p.red() > 200 && p.green() < 60)
            .count();
        assert!(reds > 20, "{reds} red pixels");
        // The bar: filled on the left half, a faint track on the right.
        let bar = &laid.bars[0];
        let y = (bar.y + bar.height / 2.0) as u32;
        let left = pm.pixel((bar.x + bar.width * 0.2) as u32, y).unwrap();
        let right = pm.pixel((bar.x + bar.width * 0.8) as u32, y).unwrap();
        assert!(left.green() > 150 && left.alpha() == 255, "{left:?}");
        assert!(right.green() < left.green(), "{right:?}");
        // Straight RGBA for a PNG: the plate's own alpha, colours not darkened.
        let rgba = straight_rgba(&pm);
        assert_eq!(rgba.len(), (laid.width * laid.height * 4) as usize);
        let i = ((y * laid.width + (bar.x + bar.width * 0.2) as u32) * 4) as usize;
        assert!(rgba[i + 1] > 150 && rgba[i + 3] == 255);
    }

    #[test]
    fn a_backdrop_has_its_colour_border_and_text_edge() {
        let mut font = Font::embedded();
        let red = Backdrop { fill: [200, 0, 0, 255], border: [0, 0, 255, 255], border_width: 2.0, radius: 0.0, ..Backdrop::plate() };
        let laid = crate::layout::lay_out_padded(&block(), &font, 1.0, red.padding);
        let pm = render_with(&laid, &mut font, &red).unwrap();
        let px = |x: u32, y: u32| pm.pixel(x, y).unwrap();
        assert_eq!((px(0, 0).blue(), px(0, 0).alpha()), (255, 255), "the border at the very edge");
        let inside = px(4, laid.height / 2);
        assert_eq!((inside.red(), inside.alpha()), (200, 255), "the plate inside it");
        // Bare text with a shadow: dark pixels only right of and below the text.
        let shadow = Backdrop { edge: Edge::Shadow, ..Backdrop::bare() };
        let laid = crate::layout::lay_out_padded(&block(), &font, 1.0, shadow.padding);
        let with = render_with(&laid, &mut font, &shadow).unwrap();
        let without = render_with(&laid, &mut font, &Backdrop { edge: Edge::None, ..shadow }).unwrap();
        let alpha = |pm: &Pixmap| pm.pixels().iter().map(|p| u32::from(p.alpha())).sum::<u32>();
        assert!(alpha(&with) > alpha(&without));
        assert!(!Backdrop::bare().has_plate() && Backdrop::plate().has_plate());
    }
}
