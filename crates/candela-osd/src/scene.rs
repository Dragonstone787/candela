//! What one overlay window shows: one layer, or a group's layers stacked one
//! under (or beside) the other, each drawn as it would be on its own and put
//! together into one picture.
//!
//! A group is placed like a layer (a point of a monitor and a distance); its
//! members follow one another in their order, `gap` pixels apart, lined up at
//! the start, the middle or the end of the other axis. A member is a layer or a
//! group inside the group ([`Member::group`], one level deep in the settings,
//! any depth here): that one is laid out the same way with its own stack and
//! takes the room of its whole picture. A member that shows nothing now isn't
//! in the scene at all, so the rest close up. A group can have one plate behind
//! all its members ([`Stack::backdrop`]); then nothing inside it draws a plate
//! of its own, only text edges. With `fill`, every member takes the whole
//! width of a column (the height of a row), so the plates of the members line
//! up; what they show keeps the group's alignment inside.
//!
//! Plain code, tested everywhere: the overlay's thread draws the scene at its
//! monitor's scale, the service draws it for the page's preview.

use crate::layout::{Block, Laid, Measure, lay_out_padded};
use crate::render::{Backdrop, draw_plate, render_with};
use candela_lcd::render::text::Font;
use tiny_skia::{Pixmap, PixmapPaint, Transform};

/// Which way a group's layers follow one another.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Direction {
    /// Each under the one before.
    #[default]
    Down,
    /// Each above the one before (the first at the bottom).
    Up,
    /// Each right of the one before.
    Right,
    /// Each left of the one before (the first at the right).
    Left,
}

impl Direction {
    fn vertical(self) -> bool {
        matches!(self, Direction::Down | Direction::Up)
    }
}

/// Where layers of different sizes line up across a group.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Align {
    /// Left (a column) or top (a row).
    #[default]
    Start,
    Middle,
    /// Right or bottom.
    End,
}

/// How a group puts its members together.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stack {
    pub direction: Direction,
    /// Between two members, in pixels at scale 1.
    pub gap: f32,
    pub align: Align,
    /// Every member as wide as the widest (a row: as tall as the tallest), its
    /// plate too; an inner group passes the room on to its members.
    pub fill: bool,
    /// One plate behind all the members (nothing inside draws a plate of its
    /// own); `None`: each member has its own.
    pub backdrop: Option<Backdrop>,
}

impl Stack {
    /// Whether it draws a plate (or a border) around all its members.
    fn draws(&self) -> bool {
        self.backdrop.is_some_and(|b| b.has_plate() || b.has_border())
    }
}

/// One member of a scene: a layer (its block and backdrop) or a group inside
/// the group (`group`), with its size on top of the scene's and its opacity.
#[derive(Clone, Debug, PartialEq)]
pub struct Member {
    /// The layer's id or the inner group's key, to find its place in the picture.
    pub key: String,
    pub block: Block,
    pub scale: f32,
    /// 0..=1.
    pub opacity: f32,
    pub backdrop: Backdrop,
    /// A group inside the group: its members and stack (then `block` and
    /// `backdrop` aren't used).
    pub group: Option<Scene>,
}

impl Member {
    /// A layer.
    pub fn layer(key: impl Into<String>, block: Block, scale: f32, opacity: f32, backdrop: Backdrop) -> Self {
        Self { key: key.into(), block, scale, opacity, backdrop, group: None }
    }

    /// A group inside the group.
    pub fn group(key: impl Into<String>, scene: Scene, scale: f32, opacity: f32) -> Self {
        Self {
            key: key.into(),
            block: Block::default(),
            scale,
            opacity,
            backdrop: Backdrop::bare(),
            group: Some(scene),
        }
    }
}

/// What one window shows: one member on its own, or a group's.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scene {
    pub members: Vec<Member>,
    pub stack: Stack,
}

impl Scene {
    /// One layer on its own (its opacity is the window's).
    pub fn single(key: impl Into<String>, block: Block, backdrop: Backdrop) -> Self {
        Self {
            members: vec![Member::layer(key, block, 1.0, 1.0, backdrop)],
            stack: Stack::default(),
        }
    }
}

/// Where a member landed in the picture, in pixels.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    pub key: String,
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// A member laid out: a layer's block (in a box of `width` × `height`, larger
/// than the block when the group fills), or an inner group's scene.
#[derive(Clone, Debug, PartialEq)]
enum Piece {
    Block { laid: Laid, width: u32, height: u32 },
    Group(SceneLayout),
}

impl Piece {
    fn size(&self) -> (u32, u32) {
        match self {
            Piece::Block { width, height, .. } => (*width, *height),
            Piece::Group(g) => (g.width, g.height),
        }
    }
}

/// A scene laid out: its size, and each member's layout and place.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SceneLayout {
    pub width: u32,
    pub height: u32,
    pub scale: f32,
    /// Every member's place, an inner group's followed by its members'.
    pub parts: Vec<Part>,
    /// Each member's layout and top-left corner, in order.
    pieces: Vec<(Piece, u32, u32)>,
    /// It draws the plate around all its members.
    plate: bool,
    /// Its members draw no plates (this scene's, or one around it, is behind them).
    inside: bool,
    align: Align,
    vertical: bool,
}

/// A layer's own backdrop, or only its text edge on a plate around it (with no
/// padding of its own: the plate's is around them all).
fn member_backdrop(m: &Member, inside: bool, behind: u8) -> Backdrop {
    if inside { Backdrop { behind, ..m.backdrop.without_plate(0.0) } } else { m.backdrop }
}

fn finite(v: f32, lo: f32, hi: f32, or: f32) -> f32 {
    if v.is_finite() { v.clamp(lo, hi) } else { or }
}

/// Lays `scene` out at `scale` (the monitor's scaling times the window's size).
pub fn lay_out_scene(scene: &Scene, m: &impl Measure, scale: f32) -> SceneLayout {
    lay_out_in(scene, m, finite(scale, 0.25, 8.0, 1.0), false, (0, 0))
}

/// Lays `scene` out at `s`, at least `min` (width, height) big; `inside` a
/// plate drawn around it.
fn lay_out_in(scene: &Scene, m: &impl Measure, s: f32, inside: bool, min: (u32, u32)) -> SceneLayout {
    let stack = &scene.stack;
    let plate = !inside && stack.draws();
    let inner = inside || plate;
    let vertical = stack.direction.vertical();
    let outer = match &stack.backdrop {
        Some(b) if plate => (finite(b.padding, 0.0, 64.0, 8.0) * s).round() as u32,
        _ => 0,
    };
    let room = (min.0.saturating_sub(2 * outer), min.1.saturating_sub(2 * outer));
    let (along_min, across_min) = if vertical { (room.1, room.0) } else { (room.0, room.1) };
    // Each member laid out with room across it (none at first; with `fill`, all of it).
    let lay = |across: u32| -> Vec<Piece> {
        scene
            .members
            .iter()
            .map(|mem| {
                let ms = s * finite(mem.scale, 0.25, 4.0, 1.0);
                let want = if vertical { (across, 0) } else { (0, across) };
                match &mem.group {
                    Some(g) => Piece::Group(lay_out_in(g, m, ms, inner, want)),
                    None => {
                        let laid = lay_out_padded(&mem.block, m, ms, member_backdrop(mem, inner, 0).padding);
                        let (width, height) = (laid.width.max(want.0), laid.height.max(want.1));
                        Piece::Block { laid, width, height }
                    }
                }
            })
            .collect()
    };
    let cross = |p: &[Piece]| p.iter().map(|x| { let (w, h) = x.size(); if vertical { w } else { h } }).max().unwrap_or(0);
    let mut pieces = lay(0);
    let mut across = cross(&pieces).max(across_min);
    if stack.fill && !pieces.is_empty() {
        pieces = lay(across);
        across = cross(&pieces).max(across);
    }
    let gap = (finite(stack.gap, 0.0, 200.0, 0.0) * s).round() as u32;
    let sizes: Vec<(u32, u32)> = pieces.iter().map(Piece::size).collect();
    // Along the stack.
    let along: u32 = (sizes.iter().map(|&(w, h)| if vertical { h } else { w }).sum::<u32>()
        + gap * sizes.len().saturating_sub(1) as u32)
        .max(along_min);
    let (inner_w, inner_h) = if vertical { (across, along) } else { (along, across) };
    let (width, height) = ((inner_w + 2 * outer).max(1), (inner_h + 2 * outer).max(1));
    let backwards = matches!(stack.direction, Direction::Up | Direction::Left);
    let mut at = 0u32;
    let mut parts = Vec::with_capacity(pieces.len());
    let mut placed = Vec::with_capacity(pieces.len());
    for ((mem, piece), &(w, h)) in scene.members.iter().zip(pieces).zip(&sizes) {
        let (len, thick) = if vertical { (h, w) } else { (w, h) };
        let cross = match stack.align {
            Align::Start => 0,
            Align::Middle => (across - thick) / 2,
            Align::End => across - thick,
        };
        let pos = if backwards { along - at - len } else { at };
        at += len + gap;
        let (x, y) = if vertical { (cross, pos) } else { (pos, cross) };
        let (x, y) = (x + outer, y + outer);
        parts.push(Part { key: mem.key.clone(), x, y, width: w, height: h });
        if let Piece::Group(g) = &piece {
            parts.extend(g.parts.iter().map(|p| Part { x: p.x + x, y: p.y + y, ..p.clone() }));
        }
        placed.push((piece, x, y));
    }
    SceneLayout {
        width,
        height,
        scale: s,
        parts,
        pieces: placed,
        plate,
        inside: inner,
        align: stack.align,
        vertical,
    }
}

/// The picture of a laid-out scene; `None` when it has nothing or the size is
/// absurd.
pub fn render_scene(scene: &Scene, laid: &SceneLayout, font: &mut Font) -> Option<Pixmap> {
    render_in(scene, laid, font, 0)
}

/// [`render_scene`] inside a plate of alpha `behind` drawn around it (0: none).
fn render_in(scene: &Scene, laid: &SceneLayout, font: &mut Font, behind: u8) -> Option<Pixmap> {
    if scene.members.is_empty() {
        return None;
    }
    let mut pm = Pixmap::new(laid.width, laid.height)?;
    let mut behind = behind;
    if laid.plate
        && let Some(b) = &scene.stack.backdrop
    {
        draw_plate(&mut pm, b, laid.scale);
        behind = behind.max(b.fill[3]);
    }
    for (mem, (piece, x, y)) in scene.members.iter().zip(&laid.pieces) {
        let picture = match (piece, &mem.group) {
            (Piece::Group(g), Some(inner)) => render_in(inner, g, font, behind),
            (Piece::Block { laid: l, width, height }, _) if (*width, *height) != (l.width, l.height) => {
                filled(l, *width, *height, &member_backdrop(mem, laid.inside, behind), laid, font)
            }
            (Piece::Block { laid: l, .. }, _) => render_with(l, font, &member_backdrop(mem, laid.inside, behind)),
            _ => None,
        };
        let Some(picture) = picture else {
            continue;
        };
        let paint = PixmapPaint {
            opacity: finite(mem.opacity, 0.0, 1.0, 1.0),
            ..PixmapPaint::default()
        };
        pm.draw_pixmap(*x as i32, *y as i32, picture.as_ref(), &paint, Transform::identity(), None);
    }
    Some(pm)
}

/// A block in a box larger than itself: the plate over the whole box, the text
/// where the group's alignment puts it.
fn filled(l: &Laid, width: u32, height: u32, b: &Backdrop, laid: &SceneLayout, font: &mut Font) -> Option<Pixmap> {
    let mut pm = Pixmap::new(width.max(1), height.max(1))?;
    draw_plate(&mut pm, b, l.scale);
    let text = render_with(l, font, &b.without_plate(b.padding))?;
    let free = if laid.vertical { width - l.width } else { height - l.height };
    let at = match laid.align {
        Align::Start => 0,
        Align::Middle => free / 2,
        Align::End => free,
    } as i32;
    let (x, y) = if laid.vertical { (at, 0) } else { (0, at) };
    pm.draw_pixmap(x, y, text.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
    Some(pm)
}

/// Lays out and draws `scene` at `scale`.
pub fn draw_scene(scene: &Scene, font: &mut Font, scale: f32) -> Option<(SceneLayout, Pixmap)> {
    let laid = lay_out_scene(scene, font, scale);
    let pm = render_scene(scene, &laid, font)?;
    Some((laid, pm))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::tests::Mono;
    use crate::layout::{Cell, Row};

    fn block(rows: usize) -> Block {
        Block {
            rows: (0..rows)
                .map(|i| Row::cells(format!("R{i}"), vec![Cell::new("60", "°C", "88")]))
                .collect(),
            ..Block::default()
        }
    }

    fn member(key: &str, rows: usize) -> Member {
        Member::layer(key, block(rows), 1.0, 1.0, Backdrop::plate())
    }

    fn scene(direction: Direction, align: Align, gap: f32) -> Scene {
        Scene {
            members: vec![member("a", 1), member("b", 3)],
            stack: Stack { direction, gap, align, fill: false, backdrop: None },
        }
    }

    #[test]
    fn a_column_puts_each_layer_under_the_one_before() {
        let l = lay_out_scene(&scene(Direction::Down, Align::Start, 6.0), &Mono, 1.0);
        let (a, b) = (&l.parts[0], &l.parts[1]);
        assert_eq!((a.x, a.y), (0, 0));
        assert_eq!(b.y, a.height + 6);
        assert_eq!(l.height, a.height + 6 + b.height);
        assert_eq!(l.width, a.width.max(b.width));
    }

    #[test]
    fn up_and_left_start_at_the_far_end() {
        let l = lay_out_scene(&scene(Direction::Up, Align::Start, 4.0), &Mono, 1.0);
        let (a, b) = (&l.parts[0], &l.parts[1]);
        assert_eq!(a.y + a.height, l.height, "the first at the bottom");
        assert_eq!(b.y, 0);
        let l = lay_out_scene(&scene(Direction::Left, Align::Start, 4.0), &Mono, 1.0);
        let (a, b) = (&l.parts[0], &l.parts[1]);
        assert_eq!(a.x + a.width, l.width, "the first at the right");
        assert_eq!(b.x, 0);
        assert_eq!(l.width, a.width + 4 + b.width);
    }

    #[test]
    fn layers_line_up_across() {
        let narrow = Scene {
            members: vec![
                Member { block: Block { rows: vec![Row::cells("X", vec![Cell::new("1", "", "8")])], ..Block::default() }, ..member("a", 1) },
                Member { block: Block { rows: vec![Row::cells("A long label", vec![Cell::new("1000", "MHz", "8888")])], ..Block::default() }, ..member("b", 1) },
            ],
            stack: Stack::default(),
        };
        for (align, want) in [(Align::Start, 0), (Align::End, 1), (Align::Middle, 2)] {
            let mut s = narrow.clone();
            s.stack.align = align;
            let l = lay_out_scene(&s, &Mono, 1.0);
            let (a, b) = (&l.parts[0], &l.parts[1]);
            assert!(a.width < b.width);
            let free = b.width - a.width;
            let expected = [0, free, free / 2][want];
            assert_eq!(a.x, expected, "{align:?}");
        }
    }

    #[test]
    fn a_group_plate_goes_around_all_and_the_layers_lose_theirs() {
        let mut s = scene(Direction::Down, Align::Start, 0.0);
        let alone = lay_out_scene(&s, &Mono, 1.0);
        s.stack.backdrop = Some(Backdrop { padding: 10.0, ..Backdrop::plate() });
        let shared = lay_out_scene(&s, &Mono, 1.0);
        assert_eq!((shared.parts[0].x, shared.parts[0].y), (10, 10));
        // Each layer lost its own 8 px of padding on each side; the group has 10.
        let inner: u32 = alone.parts.iter().map(|p| p.height).sum::<u32>() - 2 * 2 * 8;
        assert_eq!(shared.height, inner + 2 * 10);
    }

    #[test]
    fn it_scales_and_draws() {
        let s = scene(Direction::Down, Align::Middle, 4.0);
        let one = lay_out_scene(&s, &Mono, 1.0);
        let two = lay_out_scene(&s, &Mono, 2.0);
        let ratio = two.height as f32 / one.height as f32;
        assert!((ratio - 2.0).abs() < 0.15, "{} against {}", two.height, one.height);
        let mut font = Font::embedded();
        let (laid, pm) = draw_scene(&s, &mut font, 1.0).unwrap();
        assert_eq!((pm.width(), pm.height()), (laid.width, laid.height));
        assert!(pm.pixels().iter().any(|p| p.alpha() > 0));
        assert!(draw_scene(&Scene::default(), &mut font, 1.0).is_none());
    }

    #[test]
    fn a_member_is_drawn_at_its_opacity() {
        let mut font = Font::embedded();
        let mut s = Scene::single("a", block(1), Backdrop::plate());
        let (_, full) = draw_scene(&s, &mut font, 1.0).unwrap();
        s.members[0].opacity = 0.5;
        let (_, half) = draw_scene(&s, &mut font, 1.0).unwrap();
        let mid = |pm: &Pixmap| pm.pixel(pm.width() / 2, 1).unwrap().alpha();
        assert!(mid(&half) < mid(&full));
    }

    #[test]
    fn an_inner_group_takes_the_room_of_its_picture_and_the_same_gap() {
        // A column: a layer, a group of two layers, a layer; 6 px between all of them.
        let inner = Scene { members: vec![member("b", 1), member("c", 2)], stack: Stack { gap: 6.0, ..Stack::default() } };
        let s = Scene {
            members: vec![member("a", 1), Member::group("group:g", inner.clone(), 1.0, 1.0), member("d", 1)],
            stack: Stack { gap: 6.0, ..Stack::default() },
        };
        let l = lay_out_scene(&s, &Mono, 1.0);
        let keys: Vec<&str> = l.parts.iter().map(|p| p.key.as_str()).collect();
        assert_eq!(keys, ["a", "group:g", "b", "c", "d"], "an inner group's part, then its members'");
        let part = |k: &str| l.parts.iter().find(|p| p.key == k).unwrap().clone();
        let (a, g, b, c, d) = (part("a"), part("group:g"), part("b"), part("c"), part("d"));
        assert_eq!(g.y, a.height + 6);
        assert_eq!((b.x, b.y), (g.x, g.y), "its first member at its corner");
        assert_eq!(c.y, b.y + b.height + 6, "the same gap inside");
        assert_eq!(g.height, b.height + 6 + c.height);
        assert_eq!(d.y, g.y + g.height + 6);
        assert_eq!(l.height, d.y + d.height);
        // Flat, the same layers land in the same places.
        let flat = Scene { members: vec![member("a", 1), member("b", 1), member("c", 2), member("d", 1)], stack: s.stack };
        let f = lay_out_scene(&flat, &Mono, 1.0);
        assert_eq!(f.height, l.height);
        assert_eq!(f.parts[2].y, c.y);
    }

    #[test]
    fn inside_a_plate_around_all_no_inner_group_or_layer_draws_one() {
        let mut inner = Scene { members: vec![member("b", 1)], stack: Stack::default() };
        inner.stack.backdrop = Some(Backdrop { padding: 12.0, ..Backdrop::plate() });
        let mut s = Scene { members: vec![member("a", 1), Member::group("group:g", inner, 1.0, 1.0)], stack: Stack::default() };
        // No plate around all: the inner group has its own (12 px around its layer, which keeps none).
        let alone = lay_out_scene(&s, &Mono, 1.0);
        let g = alone.parts.iter().find(|p| p.key == "group:g").unwrap();
        let b = alone.parts.iter().find(|p| p.key == "b").unwrap();
        assert_eq!((b.x - g.x, b.y - g.y), (12, 12));
        // A plate around all: the inner group's isn't drawn, nor its padding.
        s.stack.backdrop = Some(Backdrop { padding: 10.0, ..Backdrop::plate() });
        let shared = lay_out_scene(&s, &Mono, 1.0);
        let g = shared.parts.iter().find(|p| p.key == "group:g").unwrap();
        let b = shared.parts.iter().find(|p| p.key == "b").unwrap();
        assert_eq!((b.x, b.y), (g.x, g.y));
        assert_eq!(g.x, 10);
        let mut font = Font::embedded();
        let (laid, pm) = draw_scene(&s, &mut font, 1.0).unwrap();
        assert_eq!((pm.width(), pm.height()), (laid.width, laid.height));
    }

    #[test]
    fn with_fill_every_member_is_as_wide_as_the_widest_and_an_inner_group_passes_it_on() {
        let narrow = Member { block: Block { rows: vec![Row::cells("X", vec![Cell::new("1", "", "8")])], ..Block::default() }, ..member("a", 1) };
        let wide = Member { block: Block { rows: vec![Row::cells("A long label", vec![Cell::new("1000", "MHz", "8888")])], ..Block::default() }, ..member("b", 1) };
        let mut inner = Scene { members: vec![Member { key: "c".into(), ..narrow.clone() }], stack: Stack { fill: true, ..Stack::default() } };
        inner.stack.backdrop = Some(Backdrop { padding: 4.0, ..Backdrop::plate() });
        let mut s = Scene {
            members: vec![narrow.clone(), wide.clone(), Member::group("group:g", inner, 1.0, 1.0)],
            stack: Stack { gap: 6.0, align: Align::End, ..Stack::default() },
        };
        let ragged = lay_out_scene(&s, &Mono, 1.0);
        let w = |l: &SceneLayout, k: &str| l.parts.iter().find(|p| p.key == k).unwrap().clone();
        assert!(w(&ragged, "a").width < w(&ragged, "b").width);
        s.stack.fill = true;
        let even = lay_out_scene(&s, &Mono, 1.0);
        let (a, b, g, c) = (w(&even, "a"), w(&even, "b"), w(&even, "group:g"), w(&even, "c"));
        assert_eq!((a.width, g.width), (b.width, b.width), "every plate as wide as the widest");
        assert_eq!((a.x, g.x), (b.x, b.x));
        assert_eq!(c.width, g.width - 8, "the inner group's member fills it, inside its padding");
        assert_eq!(even.width, ragged.width);
        // A row: as tall as the tallest.
        s.stack.direction = Direction::Right;
        let row = lay_out_scene(&s, &Mono, 1.0);
        let h: Vec<u32> = row.parts.iter().filter(|p| p.key != "c").map(|p| p.height).collect();
        assert!(h.iter().all(|&x| x == row.height), "{h:?}");
        // Drawn: the narrow layer's plate reaches the left edge, its text kept to the right (End).
        s.stack.direction = Direction::Down;
        let mut font = Font::embedded();
        let (laid, pm) = draw_scene(&s, &mut font, 1.0).unwrap();
        let a = w(&laid, "a");
        assert!(pm.pixel(a.x + 1, a.y + a.height / 2).unwrap().alpha() > 0, "the plate fills the box");
    }
}
