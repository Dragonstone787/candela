//! The OSD's text block: one row per group (`FPS`, `GPU`, `CPU`, a signal), a
//! column of labels, then the values in columns, like a small table.
//!
//! - Numbers use tabular digits and are right-aligned in a width reserved for
//!   their widest expected value (each [`Cell::widest`]), so the block keeps its
//!   size and the digits stay put while values change four times a second.
//! - A column is as wide as its widest number plus its widest unit, so the third
//!   value of every row starts at the same place.
//! - A row can hold a note instead of values (why there is no frame rate), a line
//!   of text (a song's title), a text over several lines (a notification's), a bar
//!   (the volume) or a small graph (frame times).
//! - Every text has its own [`Ink`]: colour, size and weight. The service works
//!   them out from the user's text style, each item's own and its rules; a row is
//!   as tall as its largest text.
//! - A block can have a [`Cover`] at its left (a song's cover): a square as tall
//!   as its rows, the rows moved right to make room.
//! - A block can also be one line ([`Block::line`]): its rows side by side on one
//!   baseline, each as wide as its own widest values.
//!
//! Everything is in pixels at `scale` (Windows' display scaling times the user's
//! size), rounded to whole pixels so glyphs land the same way every time.

use crate::render::{LABEL, UNIT, VALUE};
use std::sync::Arc;

/// A colour, straight RGB.
pub type Rgb = [u8; 3];

/// How one text is drawn: its colour, its size in pixels at scale 1, and bold
/// (drawn twice, a hair apart: the font has one weight).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ink {
    pub color: Rgb,
    pub size: f32,
    pub bold: bool,
}

impl Ink {
    /// Labels and notes.
    pub const LABEL: Ink = Ink {
        color: LABEL,
        size: SMALL_SIZE,
        bold: false,
    };
    /// Numbers.
    pub const VALUE: Ink = Ink {
        color: VALUE,
        size: VALUE_SIZE,
        bold: false,
    };
    /// Units.
    pub const UNIT: Ink = Ink {
        color: UNIT,
        size: SMALL_SIZE,
        bold: false,
    };

    /// The size, kept drawable.
    fn px(&self, scale: f32) -> f32 {
        let size = if self.size.is_finite() {
            self.size.clamp(MIN_SIZE, MAX_SIZE)
        } else {
            VALUE_SIZE
        };
        size * scale
    }
}

/// One value: the number as text, its unit, and a sample of the widest number
/// expected (`"888"`), whose width is reserved.
#[derive(Clone, Debug, PartialEq)]
pub struct Cell {
    pub value: String,
    pub unit: String,
    pub widest: String,
    pub value_ink: Ink,
    pub unit_ink: Ink,
}

impl Cell {
    /// A cell in the standard inks.
    pub fn new(
        value: impl Into<String>,
        unit: impl Into<String>,
        widest: impl Into<String>,
    ) -> Self {
        Self {
            value: value.into(),
            unit: unit.into(),
            widest: widest.into(),
            value_ink: Ink::VALUE,
            unit_ink: Ink::UNIT,
        }
    }

    /// The same cell in other inks.
    pub fn inked(mut self, value: Ink, unit: Ink) -> Self {
        self.value_ink = value;
        self.unit_ink = unit;
        self
    }
}

/// What a row shows after its label.
#[derive(Clone, Debug, PartialEq)]
pub enum Content {
    Cells(Vec<Cell>),
    /// A short text in place of values, in the label's ink.
    Note(String),
    /// A line of text in an ink of its own (a song's title).
    Text { text: String, ink: Ink },
    /// A text over several lines, each at most `width` pixels (at scale 1) wide and
    /// at most `lines` of them; the last ends in an ellipsis when there is more. The
    /// row's label isn't shown.
    Paragraph { text: String, ink: Ink, width: f32, lines: u8 },
    /// A bar filled to `fraction` (0..=1) in the ink's colour, across the whole
    /// block (the volume); the row's label isn't shown.
    Bar { fraction: f32, ink: Ink },
    /// A small graph across the whole block (frame times, oldest first): each
    /// point's height as a part of the graph's (0..=1), NaN where there is none;
    /// the row's label isn't shown.
    Graph { heights: Vec<f32>, ink: Ink },
}

impl Content {
    /// Whether the row's label is drawn beside it.
    fn has_label(&self) -> bool {
        !matches!(self, Self::Paragraph { .. } | Self::Bar { .. } | Self::Graph { .. })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub label: String,
    /// A label this one takes turns with ("Volume" and "Muted"): there is room for
    /// either, so nothing moves when they change places. Empty for none.
    pub other_label: String,
    pub label_ink: Ink,
    pub content: Content,
}

impl Row {
    /// A row with its label in the standard ink.
    pub fn new(label: impl Into<String>, content: Content) -> Self {
        Self {
            label: label.into(),
            other_label: String::new(),
            label_ink: Ink::LABEL,
            content,
        }
    }

    /// A row of values.
    pub fn cells(label: impl Into<String>, cells: Vec<Cell>) -> Self {
        Self::new(label, Content::Cells(cells))
    }

    /// How wide the label is, or the one it takes turns with.
    fn label_width(&self, m: &impl Measure, s: f32) -> f32 {
        let width = |label| wide(m, label, self.label_ink.px(s), false, self.label_ink.bold);
        width(&self.label).max(width(&self.other_label))
    }
}

/// What the OSD shows, top to bottom.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Block {
    pub rows: Vec<Row>,
    /// A picture at the left of the rows, as tall as they are.
    pub cover: Option<Cover>,
    /// The rows side by side instead, in one line (rows of values, notes, short
    /// texts and graphs; a block with anything else, or a cover, stays a table).
    pub line: bool,
}

impl Block {
    /// Whether it is drawn as one line.
    fn is_line(&self) -> bool {
        self.line
            && self.cover.is_none()
            && self
                .rows
                .iter()
                .all(|r| !matches!(r.content, Content::Paragraph { .. } | Content::Bar { .. }))
    }
}

/// A square picture beside a block's rows, with rounded corners: a song's cover.
#[derive(Clone, Debug)]
pub enum Cover {
    /// A picture, drawn to fill the square (a wider or taller one cut to its
    /// middle).
    Picture(Arc<CoverPicture>),
    /// A neutral square in its place (the page's preview, where nothing plays or
    /// nothing has a cover).
    Sample,
}

/// The same picture (the same `Arc`) or both samples: the overlay draws a block
/// again only when it changed, so pixels aren't compared every tick.
impl PartialEq for Cover {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Picture(a), Self::Picture(b)) => Arc::ptr_eq(a, b),
            (Self::Sample, Self::Sample) => true,
            _ => false,
        }
    }
}

/// A cover's pixels: straight RGBA, row by row.
pub struct CoverPicture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl CoverPicture {
    /// `None` unless the pixels fill the size.
    pub fn new(width: u32, height: u32, rgba: Vec<u8>) -> Option<Self> {
        let ok = width > 0 && height > 0 && rgba.len() as u64 == u64::from(width) * u64::from(height) * 4;
        ok.then_some(Self { width, height, rgba })
    }
}

impl std::fmt::Debug for CoverPicture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "CoverPicture({}x{})", self.width, self.height)
    }
}

/// Text measurement, from the font that will draw it.
pub trait Measure {
    /// Width of `text` at `size` pixels; with `tabular`, every digit is as wide
    /// as the widest.
    fn width(&self, text: &str, size: f32, tabular: bool) -> f32;
    /// Height of capitals and digits at `size` pixels.
    fn cap_height(&self, size: f32) -> f32;
}

impl Measure for candela_lcd::render::text::Font {
    fn width(&self, text: &str, size: f32, tabular: bool) -> f32 {
        self.measure(text, size, tabular)
    }
    fn cap_height(&self, size: f32) -> f32 {
        candela_lcd::render::text::Font::cap_height(self, size)
    }
}

/// Size of the numbers at scale 1 (96 dpi, 100 %), in pixels.
pub const VALUE_SIZE: f32 = 17.0;
/// Size of labels, units and notes at scale 1.
pub const SMALL_SIZE: f32 = 12.0;
/// Text sizes the service allows, at scale 1.
pub const MIN_SIZE: f32 = 8.0;
pub const MAX_SIZE: f32 = 48.0;
/// Row pitch, in number sizes.
const PITCH: f32 = 1.32;
/// Line pitch within a paragraph, in its text's size.
const LINE_PITCH: f32 = 1.28;
/// A row of labels or notes only is as tall as one of numbers in the standard
/// sizes.
const SMALL_TO_ROW: f32 = VALUE_SIZE / SMALL_SIZE;
/// Space around the text on the plate, and without it (room for the outline).
pub const PAD_PLATE: f32 = 8.0;
pub const PAD_BARE: f32 = 2.0;
/// Between the labels and the first column, between columns, between a number
/// and its unit.
const LABEL_GAP: f32 = 10.0;
const CELL_GAP: f32 = 12.0;
const UNIT_GAP: f32 = 2.5;
/// A bar's thickness, its row's height and its least length, at scale 1.
const BAR_THICK: f32 = 4.0;
const BAR_ROW: f32 = 12.0;
const BAR_MIN: f32 = 140.0;
/// How far apart bold text is drawn twice, in sizes.
pub const BOLD_SHIFT: f32 = 0.035;
/// A graph's height and its row's, at scale 1 (its least length is a bar's).
const GRAPH_HEIGHT: f32 = 24.0;
const GRAPH_ROW: f32 = 32.0;
/// In a block of one line: between a label and its values, between two rows, and
/// a graph's length.
const LINE_LABEL_GAP: f32 = 6.0;
const LINE_GAP: f32 = 18.0;
const LINE_GRAPH: f32 = 96.0;
/// Between a cover and the rows, and the cover's corner radius, at scale 1.
const COVER_GAP: f32 = 10.0;
const COVER_RADIUS: f32 = 4.0;

/// How a text is drawn (what its outline looks like without the plate).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Label,
    Value,
    Unit,
    Note,
}

/// One text, placed: `x` is its left edge, or its right edge when `right`.
#[derive(Clone, Debug, PartialEq)]
pub struct Text {
    pub text: String,
    pub x: f32,
    pub baseline: f32,
    pub size: f32,
    pub right: bool,
    pub tabular: bool,
    pub tone: Tone,
    pub color: Rgb,
    pub bold: bool,
}

/// A bar, placed (pixels).
#[derive(Clone, Debug, PartialEq)]
pub struct Bar {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub fraction: f32,
    pub color: Rgb,
}

/// A graph, placed (pixels): its points spread evenly from its left edge to
/// its right one.
#[derive(Clone, Debug, PartialEq)]
pub struct Graph {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    /// Each point's height as a part of the graph's (0..=1); NaN: none.
    pub heights: Vec<f32>,
    pub color: Rgb,
}

/// A cover, placed (pixels): a square at (`x`, `y`).
#[derive(Clone, Debug, PartialEq)]
pub struct PlacedCover {
    pub x: f32,
    pub y: f32,
    pub side: f32,
    pub radius: f32,
    pub cover: Cover,
}

/// A block laid out: its size in whole pixels and every text in it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Laid {
    pub width: u32,
    pub height: u32,
    /// The scale it was laid out at.
    pub scale: f32,
    pub texts: Vec<Text>,
    pub bars: Vec<Bar>,
    pub graphs: Vec<Graph>,
    pub cover: Option<PlacedCover>,
}

/// Width of a text, a little more when bold.
fn wide(m: &impl Measure, text: &str, size: f32, tabular: bool, bold: bool) -> f32 {
    let w = m.width(text, size, tabular);
    if bold && w > 0.0 {
        w + size * BOLD_SHIFT
    } else {
        w
    }
}

/// Breaks `text` into at most `lines` lines no wider than `width` pixels at `size`:
/// at its own line breaks and between words, within a word only where that is
/// wider than a line. What doesn't fit is cut, the last line then ending in an
/// ellipsis.
fn wrap(m: &impl Measure, text: &str, size: f32, bold: bool, width: f32, lines: usize) -> Vec<String> {
    let fits = |s: &str| wide(m, s, size, false, bold) <= width;
    let mut out: Vec<String> = Vec::new();
    for paragraph in text.lines().filter(|l| !l.trim().is_empty()) {
        let mut line = String::new();
        // (Not at a no-break space: a number stays with its unit.)
        for word in paragraph.split(|c: char| c.is_whitespace() && c != '\u{a0}').filter(|w| !w.is_empty()) {
            let longer = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
            if fits(&longer) {
                line = longer;
                continue;
            }
            if !line.is_empty() {
                out.push(std::mem::take(&mut line));
            }
            // A word wider than a line goes over as many as it needs.
            for c in word.chars() {
                line.push(c);
                if line.chars().count() > 1 && !fits(&line) {
                    line.pop();
                    out.push(std::mem::take(&mut line));
                    line.push(c);
                }
            }
        }
        out.push(line);
        if out.len() > lines {
            break;
        }
    }
    if out.len() > lines {
        out.truncate(lines);
        if let Some(last) = out.last_mut() {
            while !last.is_empty() && !fits(&format!("{}…", last.trim_end())) {
                last.pop();
            }
            *last = format!("{}…", last.trim_end());
        }
    }
    out
}

/// Lays `block` out at `scale`, with the padding of the plate (`plate`) or the
/// thinner one of bare text.
pub fn lay_out(block: &Block, m: &impl Measure, scale: f32, plate: bool) -> Laid {
    lay_out_padded(block, m, scale, if plate { PAD_PLATE } else { PAD_BARE })
}

/// Lays `block` out at `scale` with `padding` pixels (at scale 1) around it.
pub fn lay_out_padded(block: &Block, m: &impl Measure, scale: f32, padding: f32) -> Laid {
    let s = if scale.is_finite() {
        scale.clamp(0.25, 8.0)
    } else {
        1.0
    };
    let padding = if padding.is_finite() { padding.clamp(0.0, 64.0) } else { PAD_PLATE };
    let pad = (padding * s).round();
    if block.is_line() {
        return lay_out_line(block, m, s, pad);
    }

    // The lines of each paragraph.
    let paragraphs: Vec<Vec<String>> = block
        .rows
        .iter()
        .map(|row| match &row.content {
            Content::Paragraph { text, ink, width, lines } => {
                let width = if width.is_finite() { width.max(1.0) } else { 1.0 };
                wrap(m, text, ink.px(s), ink.bold, width * s, usize::from(*lines).max(1))
            }
            _ => Vec::new(),
        })
        .collect();
    // Each row's height, from its largest text (a bar's is fixed).
    let pitches: Vec<f32> = block
        .rows
        .iter()
        .zip(&paragraphs)
        .map(|(row, lines)| {
            let label = row.label_ink.px(s) * SMALL_TO_ROW;
            let size = match &row.content {
                Content::Cells(cells) => cells
                    .iter()
                    .map(|c| c.value_ink.px(s))
                    .fold(label, f32::max),
                Content::Note(_) => label,
                Content::Text { ink, .. } => {
                    let own = ink.px(s);
                    if row.label.is_empty() {
                        own
                    } else {
                        own.max(label)
                    }
                }
                Content::Paragraph { ink, .. } => {
                    return (ink.px(s) * LINE_PITCH).round() * lines.len() as f32;
                }
                Content::Bar { .. } => return (BAR_ROW * s).round(),
                Content::Graph { .. } => return (GRAPH_ROW * s).round(),
            };
            (size * PITCH).round()
        })
        .collect();
    // A cover as tall as the rows, and the rows moved right of it.
    let rows_h: f32 = pitches.iter().sum();
    let cover_side = if block.cover.is_some() { rows_h.round().max(1.0) } else { 0.0 };
    let left = if cover_side > 0.0 { pad + cover_side + (COVER_GAP * s).round() } else { pad };

    let label_w = block
        .rows
        .iter()
        .filter(|r| r.content.has_label())
        .map(|r| r.label_width(m, s))
        .fold(0.0, f32::max);
    let columns = block
        .rows
        .iter()
        .filter_map(|r| match &r.content {
            Content::Cells(c) => Some(c.len()),
            _ => None,
        })
        .max()
        .unwrap_or(0);
    let mut number_w = vec![0.0f32; columns];
    let mut unit_w = vec![0.0f32; columns];
    // The widest note or line of text, and whether there is a bar.
    let mut line_w = 0.0f32;
    let mut bars = false;
    for (row, lines) in block.rows.iter().zip(&paragraphs) {
        match &row.content {
            Content::Cells(cells) => {
                for (j, c) in cells.iter().enumerate() {
                    let (size, bold) = (c.value_ink.px(s), c.value_ink.bold);
                    let w = wide(m, &c.widest, size, true, bold)
                        .max(wide(m, &c.value, size, true, bold));
                    number_w[j] = number_w[j].max(w);
                    if !c.unit.is_empty() {
                        let u = wide(m, &c.unit, c.unit_ink.px(s), false, c.unit_ink.bold);
                        unit_w[j] = unit_w[j].max(u);
                    }
                }
            }
            Content::Note(n) => {
                line_w = line_w.max(wide(m, n, row.label_ink.px(s), false, row.label_ink.bold));
            }
            Content::Text { text, ink } => {
                line_w = line_w.max(wide(m, text, ink.px(s), false, ink.bold));
            }
            Content::Paragraph { ink, .. } => {
                let widest = lines.iter().map(|l| wide(m, l, ink.px(s), false, ink.bold));
                line_w = widest.fold(line_w, f32::max);
            }
            Content::Bar { .. } => bars = true,
            // A graph wants the least length of a bar too.
            Content::Graph { .. } => bars = true,
        }
    }

    let x0 = left + label_w + if label_w > 0.0 { LABEL_GAP * s } else { 0.0 };
    let unit_gap = UNIT_GAP * s;
    // Left edge of each column; the units' place within it.
    let mut column_x = Vec::with_capacity(columns);
    let mut x = x0;
    for j in 0..columns {
        column_x.push(x);
        let unit = if unit_w[j] > 0.0 {
            unit_gap + unit_w[j]
        } else {
            0.0
        };
        x += number_w[j] + unit + CELL_GAP * s;
    }
    let table_end = if columns > 0 { x - CELL_GAP * s } else { x0 };
    let mut content_end = table_end.max(x0 + line_w);
    if bars {
        content_end = content_end.max(left + BAR_MIN * s);
    }
    let width = (content_end + pad).ceil().max(1.0);

    let height = (2.0 * pad + pitches.iter().sum::<f32>()).ceil().max(1.0);

    let mut texts = Vec::new();
    let mut placed_bars = Vec::new();
    let mut graphs = Vec::new();
    let mut top = pad;
    for ((row, lines), pitch) in block.rows.iter().zip(&paragraphs).zip(&pitches) {
        let pitch = *pitch;
        // The baseline centres the row's largest capitals.
        let biggest = match &row.content {
            Content::Cells(cells) => cells
                .iter()
                .map(|c| c.value_ink.px(s))
                .fold(row.label_ink.px(s), f32::max),
            Content::Text { ink, .. } => ink.px(s).max(row.label_ink.px(s)),
            _ => row.label_ink.px(s).max(VALUE_SIZE * s),
        };
        let baseline = (top + (pitch + m.cap_height(biggest)) / 2.0).round();
        let text = |text: &str, x: f32, ink: &Ink, right: bool, tabular: bool, tone: Tone| Text {
            text: text.to_string(),
            x: x.round(),
            baseline,
            size: ink.px(s),
            right,
            tabular,
            tone,
            color: ink.color,
            bold: ink.bold,
        };
        if !row.label.is_empty() && row.content.has_label() {
            texts.push(text(&row.label, left, &row.label_ink, false, false, Tone::Label));
        }
        match &row.content {
            Content::Cells(cells) => {
                for (j, c) in cells.iter().enumerate() {
                    let number_end = column_x[j] + number_w[j];
                    texts.push(text(
                        &c.value,
                        number_end,
                        &c.value_ink,
                        true,
                        true,
                        Tone::Value,
                    ));
                    if !c.unit.is_empty() {
                        texts.push(text(
                            &c.unit,
                            number_end + unit_gap,
                            &c.unit_ink,
                            false,
                            false,
                            Tone::Unit,
                        ));
                    }
                }
            }
            Content::Note(n) => texts.push(text(n, x0, &row.label_ink, false, false, Tone::Note)),
            Content::Text { text: t, ink } => {
                texts.push(text(t, x0, ink, false, false, Tone::Value));
            }
            Content::Paragraph { ink, .. } => {
                let line_pitch = (ink.px(s) * LINE_PITCH).round();
                for (i, line) in lines.iter().enumerate() {
                    let line_top = top + line_pitch * i as f32;
                    texts.push(Text {
                        baseline: (line_top + (line_pitch + m.cap_height(ink.px(s))) / 2.0).round(),
                        ..text(line, x0, ink, false, false, Tone::Value)
                    });
                }
            }
            Content::Bar { fraction, ink } => {
                let h = (BAR_THICK * s).round().max(1.0);
                // Across the whole block, under the label too.
                placed_bars.push(Bar {
                    x: left,
                    y: (top + (pitch - h) / 2.0).round(),
                    width: (content_end - left).round().max(1.0),
                    height: h,
                    fraction: if fraction.is_finite() {
                        fraction.clamp(0.0, 1.0)
                    } else {
                        0.0
                    },
                    color: ink.color,
                });
            }
            Content::Graph { heights, ink } => {
                let h = (GRAPH_HEIGHT * s).round().max(2.0);
                graphs.push(Graph {
                    x: left,
                    y: (top + (pitch - h) / 2.0).round(),
                    width: (content_end - left).round().max(1.0),
                    height: h,
                    heights: heights
                        .iter()
                        .map(|v| if v.is_nan() { f32::NAN } else { v.clamp(0.0, 1.0) })
                        .collect(),
                    color: ink.color,
                });
            }
        }
        top += pitch;
    }
    Laid {
        width: width as u32,
        height: height as u32,
        scale: s,
        texts,
        bars: placed_bars,
        graphs,
        cover: block.cover.clone().filter(|_| cover_side > 0.0).map(|cover| PlacedCover {
            x: pad,
            y: pad,
            side: cover_side,
            radius: (COVER_RADIUS * s).round().min(cover_side / 2.0),
            cover,
        }),
    }
}

/// Lays a block of one line out: its rows side by side on one baseline, as tall as
/// the largest text. Every number keeps the width of its widest value free, so what
/// comes after it stays put. `s` and `pad` are checked already.
fn lay_out_line(block: &Block, m: &impl Measure, s: f32, pad: f32) -> Laid {
    // The largest text says how tall the line is, and where its baseline sits.
    let biggest = block
        .rows
        .iter()
        .map(|row| match &row.content {
            Content::Cells(cells) => cells.iter().map(|c| c.value_ink.px(s)).fold(row.label_ink.px(s) * SMALL_TO_ROW, f32::max),
            Content::Text { ink, .. } => ink.px(s),
            Content::Graph { .. } => 0.0,
            _ => row.label_ink.px(s) * SMALL_TO_ROW,
        })
        .fold(0.0, f32::max);
    // (Only graphs: as tall as a graph's row.)
    let pitch = if biggest > 0.0 { (biggest * PITCH).round() } else { (GRAPH_ROW * s).round() };
    let baseline = (pad + (pitch + m.cap_height(biggest)) / 2.0).round();

    let mut laid = Laid { scale: s, ..Laid::default() };
    let mut x = pad;
    let mut end = pad;
    let unit_gap = UNIT_GAP * s;
    for row in &block.rows {
        let mut put = |text: &str, x: f32, ink: &Ink, right: bool, tone: Tone| {
            laid.texts.push(Text {
                text: text.to_string(),
                x: x.round(),
                baseline,
                size: ink.px(s),
                right,
                tabular: right,
                tone,
                color: ink.color,
                bold: ink.bold,
            });
        };
        let measure = |text: &str, ink: &Ink, tabular: bool| wide(m, text, ink.px(s), tabular, ink.bold);
        if !row.label.is_empty() && row.content.has_label() {
            put(&row.label, x, &row.label_ink, false, Tone::Label);
            x += row.label_width(m, s) + LINE_LABEL_GAP * s;
        }
        match &row.content {
            Content::Cells(cells) => {
                for (j, c) in cells.iter().enumerate() {
                    if j > 0 {
                        x += CELL_GAP * s;
                    }
                    x += measure(&c.widest, &c.value_ink, true).max(measure(&c.value, &c.value_ink, true));
                    put(&c.value, x, &c.value_ink, true, Tone::Value);
                    if !c.unit.is_empty() {
                        x += unit_gap;
                        put(&c.unit, x, &c.unit_ink, false, Tone::Unit);
                        x += measure(&c.unit, &c.unit_ink, false);
                    }
                }
            }
            Content::Note(n) => {
                put(n, x, &row.label_ink, false, Tone::Note);
                x += measure(n, &row.label_ink, false);
            }
            Content::Text { text, ink } => {
                put(text, x, ink, false, Tone::Value);
                x += measure(text, ink, false);
            }
            Content::Graph { heights, ink } => {
                let h = (GRAPH_HEIGHT * s).round().min(pitch).max(2.0);
                let width = (LINE_GRAPH * s).round().max(1.0);
                laid.graphs.push(Graph {
                    x: x.round(),
                    y: (pad + (pitch - h) / 2.0).round(),
                    width,
                    height: h,
                    heights: heights
                        .iter()
                        .map(|v| if v.is_nan() { f32::NAN } else { v.clamp(0.0, 1.0) })
                        .collect(),
                    color: ink.color,
                });
                x += width;
            }
            // Such a block is a table ([`Block::is_line`]).
            Content::Paragraph { .. } | Content::Bar { .. } => {}
        }
        end = x;
        x += LINE_GAP * s;
    }
    laid.width = (end + pad).ceil().max(1.0) as u32;
    laid.height = (2.0 * pad + pitch).ceil().max(1.0) as u32;
    laid
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Every character half as wide as the size; digits too, tabular or not.
    pub(crate) struct Mono;

    impl Measure for Mono {
        fn width(&self, text: &str, size: f32, _tabular: bool) -> f32 {
            text.chars().count() as f32 * size * 0.5
        }
        fn cap_height(&self, size: f32) -> f32 {
            size * 0.7
        }
    }

    fn cells(label: &str, cells: &[(&str, &str, &str)]) -> Row {
        Row::cells(
            label,
            cells
                .iter()
                .map(|(v, u, w)| Cell::new(*v, *u, *w))
                .collect(),
        )
    }

    fn sample() -> Block {
        Block {
            rows: vec![
                cells("FPS", &[("144", "", "888"), ("6.9", "ms", "88.8")]),
                cells(
                    "GPU",
                    &[
                        ("62", "°C", "88"),
                        ("98", "%", "100"),
                        ("1950", "MHz", "8888"),
                    ],
                ),
                cells("RAM", &[("12.3", "GB", "88.8")]),
            ],
            ..Block::default()
        }
    }

    fn find<'a>(laid: &'a Laid, text: &str) -> &'a Text {
        laid.texts
            .iter()
            .find(|t| t.text == text)
            .unwrap_or_else(|| panic!("{text} not laid out"))
    }

    #[test]
    fn labels_line_up_and_columns_align_across_rows() {
        let laid = lay_out(&sample(), &Mono, 1.0, true);
        // Labels at the padding, values right-aligned at one edge per column.
        for label in ["FPS", "GPU", "RAM"] {
            let t = find(&laid, label);
            assert_eq!((t.x, t.tone, t.right), (8.0, Tone::Label, false));
        }
        let fps = find(&laid, "144");
        let temp = find(&laid, "62");
        let ram = find(&laid, "12.3");
        assert!(fps.right && fps.tabular && fps.tone == Tone::Value);
        assert_eq!(fps.x, temp.x, "first column ends at one place");
        assert_eq!(temp.x, ram.x);
        let frame_time = find(&laid, "6.9");
        let load = find(&laid, "98");
        assert_eq!(frame_time.x, load.x, "second column too");
        assert!(load.x > temp.x);
        // Units sit after their number, small.
        let ms = find(&laid, "ms");
        assert_eq!((ms.tone, ms.right), (Tone::Unit, false));
        assert!(ms.x > frame_time.x && ms.size < frame_time.size);
        // Rows go down; texts of a row share a baseline.
        assert!(find(&laid, "GPU").baseline > find(&laid, "FPS").baseline);
        assert_eq!(find(&laid, "GPU").baseline, temp.baseline);
        assert_eq!(find(&laid, "MHz").baseline, temp.baseline);
    }

    #[test]
    fn the_block_keeps_its_size_while_values_change() {
        let a = lay_out(&sample(), &Mono, 1.0, true);
        let mut changed = sample();
        if let Content::Cells(c) = &mut changed.rows[1].content {
            c[0].value = "7".into();
            c[2].value = "--".into();
        }
        let b = lay_out(&changed, &Mono, 1.0, true);
        assert_eq!((a.width, a.height), (b.width, b.height));
        // A value wider than its reserved width makes room instead of overlapping.
        if let Content::Cells(c) = &mut changed.rows[1].content {
            c[2].value = "12345".into();
        }
        let c = lay_out(&changed, &Mono, 1.0, true);
        assert!(c.width > a.width);
        assert!(find(&c, "12345").x - Mono.width("12345", 17.0, true) >= find(&c, "98").x);
    }

    #[test]
    fn everything_scales_and_bare_text_has_a_thinner_border() {
        let one = lay_out(&sample(), &Mono, 1.0, true);
        let two = lay_out(&sample(), &Mono, 2.0, true);
        assert!(
            (two.width as f32 / one.width as f32 - 2.0).abs() < 0.05,
            "{} {}",
            one.width,
            two.width
        );
        assert!((two.height as f32 / one.height as f32 - 2.0).abs() < 0.05);
        assert_eq!(find(&two, "144").size, 34.0);
        assert_eq!(two.scale, 2.0);
        let bare = lay_out(&sample(), &Mono, 1.0, false);
        assert_eq!(
            one.width - bare.width,
            12,
            "8 px of plate padding against 2 on each side"
        );
        assert_eq!(find(&bare, "FPS").x, 2.0);
        // Nonsense scales fall back to something drawable.
        assert_eq!(lay_out(&sample(), &Mono, f32::NAN, true), one);
        assert!(lay_out(&sample(), &Mono, 0.0, true).width > 0);
    }

    #[test]
    fn a_note_row_takes_the_place_of_values() {
        let mut block = sample();
        let text = "needs RivaTuner Statistics Server or admin rights";
        block.rows[0].content = Content::Note(text.into());
        let laid = lay_out(&block, &Mono, 1.0, true);
        let note = find(&laid, text);
        assert_eq!(note.tone, Tone::Note);
        // The first column is as wide as RAM's "88.8".
        assert_eq!(
            note.x,
            find(&laid, "62").x - Mono.width("88.8", 17.0, true),
            "starts where the columns do"
        );
        // The note is wider than the table here, so it sets the width.
        let end = note.x + Mono.width(&note.text, 12.0, false);
        assert_eq!(laid.width as f32, (end + 8.0).ceil());
    }

    #[test]
    fn rows_without_a_label_or_values_still_lay_out() {
        let block = Block {
            rows: vec![cells("", &[("1", "", "8")]), cells("Speed", &[])],
            ..Block::default()
        };
        let laid = lay_out(&block, &Mono, 1.0, true);
        assert_eq!(laid.texts.len(), 2, "the value and the label");
        assert!(laid.width > 0 && laid.height > 0);
        let empty = lay_out(&Block::default(), &Mono, 1.0, true);
        assert_eq!((empty.width, empty.height), (16, 16));
        assert!(empty.texts.is_empty());
    }

    #[test]
    fn inks_carry_colour_size_and_weight_and_rows_grow_with_their_text() {
        let red = Ink {
            color: [255, 0, 0],
            ..Ink::VALUE
        };
        let big = Ink {
            size: 34.0,
            bold: true,
            ..Ink::VALUE
        };
        let mut block = sample();
        if let Content::Cells(c) = &mut block.rows[1].content {
            c[0] = c[0].clone().inked(red, Ink::UNIT);
        }
        let plain = lay_out(&block, &Mono, 1.0, true);
        let t = find(&plain, "62");
        assert_eq!((t.color, t.bold), ([255, 0, 0], false));
        assert_eq!(find(&plain, "98").color, VALUE);
        assert_eq!(find(&plain, "GPU").color, LABEL);
        if let Content::Cells(c) = &mut block.rows[2].content {
            c[0].value_ink = big;
        }
        let grown = lay_out(&block, &Mono, 1.0, true);
        let ram = find(&grown, "12.3");
        assert!(ram.bold && ram.size == 34.0);
        assert!(grown.height > plain.height, "the row is taller");
        assert!(grown.width > plain.width, "the column is wider");
        // Rows above keep their place.
        assert_eq!(find(&grown, "FPS").baseline, find(&plain, "FPS").baseline);
        // Sizes outside what the service allows are kept drawable.
        if let Content::Cells(c) = &mut block.rows[2].content {
            c[0].value_ink.size = 1000.0;
        }
        assert_eq!(find(&lay_out(&block, &Mono, 1.0, true), "12.3").size, MAX_SIZE);
    }

    #[test]
    fn lines_of_text_and_bars() {
        let title = Ink {
            size: 15.0,
            ..Ink::VALUE
        };
        let block = Block {
            rows: vec![
                Row::new(
                    "",
                    Content::Text {
                        text: "A song with a long title".into(),
                        ink: title,
                    },
                ),
                Row::new("", Content::Note("Its artist".into())),
                Row::cells("Volume", vec![Cell::new("45", "%", "100")]),
                Row::new(
                    "ignored",
                    Content::Bar {
                        fraction: 0.45,
                        ink: Ink::VALUE,
                    },
                ),
            ],
            ..Block::default()
        };
        let laid = lay_out(&block, &Mono, 1.0, true);
        let t = find(&laid, "A song with a long title");
        // After the labels' column (8 px padding, "Volume", 10 px gap), like values.
        assert_eq!((t.tone, t.size, t.x), (Tone::Value, 15.0, 54.0));
        assert!(laid.texts.iter().all(|t| t.text != "ignored"), "a bar has no label");
        assert_eq!(laid.bars.len(), 1);
        let bar = &laid.bars[0];
        assert_eq!(bar.fraction, 0.45);
        assert_eq!(bar.height, 4.0);
        assert!(bar.width >= 140.0 - 1.0);
        assert!(bar.y > find(&laid, "45").baseline, "below the number");
        assert!((bar.x + bar.width) as u32 <= laid.width);
        // Nonsense fractions are kept in range.
        let mut odd = block.clone();
        odd.rows.push(Row::new(
            "ignored too",
            Content::Graph {
                heights: vec![0.5, f32::NAN, 7.0, -1.0, f32::INFINITY],
                ink: Ink::VALUE,
            },
        ));
        let graph = &lay_out(&odd, &Mono, 1.0, true).graphs[0];
        assert_eq!(graph.heights[0], 0.5);
        assert!(graph.heights[1].is_nan(), "none stays none");
        assert_eq!(&graph.heights[2..], &[1.0, 0.0, 1.0]);
        odd.rows[3].content = Content::Bar {
            fraction: f32::NAN,
            ink: Ink::VALUE,
        };
        assert_eq!(lay_out(&odd, &Mono, 1.0, true).bars[0].fraction, 0.0);
    }

    #[test]
    fn a_cover_is_a_square_as_tall_as_the_rows_left_of_them() {
        let song = |cover: Option<Cover>| Block {
            rows: vec![
                Row::new(
                    "",
                    Content::Text {
                        text: "A song".into(),
                        ink: Ink::VALUE,
                    },
                ),
                Row::new("", Content::Note("Its artist".into())),
            ],
            cover,
            line: false,
        };
        let plain = lay_out(&song(None), &Mono, 1.0, true);
        assert!(plain.cover.is_none());
        let pixels = Arc::new(CoverPicture::new(2, 2, vec![255; 16]).unwrap());
        let laid = lay_out(&song(Some(Cover::Picture(Arc::clone(&pixels)))), &Mono, 1.0, true);
        let c = laid.cover.as_ref().unwrap();
        // As tall as the two rows, at the padding, with rounded corners.
        assert_eq!((c.x, c.y), (8.0, 8.0));
        assert_eq!(c.side, (plain.height - 16) as f32);
        assert_eq!(c.radius, 4.0);
        assert_eq!(laid.height, plain.height, "the block is as tall as without it");
        // The texts move right by the cover and its gap; the block widens as much.
        let shift = c.side + 10.0;
        assert_eq!(find(&laid, "A song").x, find(&plain, "A song").x + shift);
        assert_eq!(find(&laid, "Its artist").x, find(&plain, "Its artist").x + shift);
        assert_eq!(laid.width as f32, plain.width as f32 + shift);
        // The same picture is the same cover; another one, or a sample, isn't.
        assert_eq!(Cover::Picture(Arc::clone(&pixels)), Cover::Picture(Arc::clone(&pixels)));
        let copy = Arc::new(CoverPicture::new(2, 2, vec![255; 16]).unwrap());
        assert_ne!(Cover::Picture(pixels), Cover::Picture(copy));
        assert_eq!(Cover::Sample, Cover::Sample);
        // It scales with the rest; a sample takes the same room.
        let two = lay_out(&song(Some(Cover::Sample)), &Mono, 2.0, false);
        let c2 = two.cover.unwrap();
        assert_eq!((c2.x, c2.radius, c2.cover), (4.0, 8.0, Cover::Sample));
        assert_eq!(c2.side, two.height as f32 - 8.0);
        // Pixels that don't fill the size are no picture.
        assert!(CoverPicture::new(2, 2, vec![0; 15]).is_none());
        assert!(CoverPicture::new(0, 2, Vec::new()).is_none());
    }

    fn paragraph(text: &str, width: f32, lines: u8) -> Block {
        let ink = Ink { size: 10.0, ..Ink::VALUE };
        let content = Content::Paragraph { text: text.into(), ink, width, lines };
        Block { rows: vec![Row::new("not shown", content)], ..Block::default() }
    }

    fn lines_of(b: &Block, scale: f32) -> Vec<String> {
        lay_out(b, &Mono, scale, false).texts.into_iter().map(|t| t.text).collect()
    }

    #[test]
    fn a_paragraph_breaks_between_words() {
        // 5 px a character at this size: 20 of them fit into 100 px.
        let text = "Are you coming online tonight? We need a fourth player.";
        let want = ["Are you coming", "online tonight? We", "need a fourth", "player."];
        assert_eq!(lines_of(&paragraph(text, 100.0, 6), 1.0), want);
        assert_eq!(lines_of(&paragraph(text, 100.0, 6), 2.0), want, "the width scales too");
        // Its own line breaks count; empty lines don't.
        assert_eq!(lines_of(&paragraph("Lunch\n\n  at noon \n", 100.0, 6), 1.0), ["Lunch", "at noon"]);
        // More than the lines there are: cut, with an ellipsis that fits as well.
        assert_eq!(lines_of(&paragraph(text, 100.0, 2), 1.0), ["Are you coming", "online tonight? We…"]);
        assert_eq!(lines_of(&paragraph("one two three four five", 70.0, 1), 1.0), ["one two three…"]);
        assert_eq!(lines_of(&paragraph("exactly twenty chars then more", 100.0, 1), 1.0), ["exactly twenty char…"]);
        assert_eq!(lines_of(&paragraph("one\ntwo\nthree", 100.0, 2), 1.0), ["one", "two…"]);
        // A word wider than a line is broken where the line ends.
        let link = "see https://example.org/a/very/long/link now";
        assert_eq!(lines_of(&paragraph(link, 100.0, 4), 1.0), ["see", "https://example.org/", "a/very/long/link now"]);
        // A no-break space holds a number and its unit together.
        assert_eq!(lines_of(&paragraph("above 90\u{a0}°C for 5\u{a0}s", 45.0, 6), 1.0), ["above", "90\u{a0}°C for", "5\u{a0}s"]);
        // Nothing, or no width at all: still something drawable.
        assert!(lines_of(&paragraph(" \n ", 100.0, 3), 1.0).is_empty());
        assert_eq!(lines_of(&paragraph("abc", f32::NAN, 9), 1.0), ["a", "b", "c"]);
        assert_eq!(lines_of(&paragraph("abc", 0.0, 0), 1.0), ["…"]);
    }

    #[test]
    fn a_paragraph_is_as_tall_as_its_lines() {
        let text = "Are you coming online tonight? We need a fourth player.";
        let one = lay_out(&paragraph("Are you coming", 100.0, 4), &Mono, 1.0, false);
        let four = lay_out(&paragraph(text, 100.0, 4), &Mono, 1.0, false);
        // 13 px a line, and the border.
        assert_eq!((one.height, four.height), (13 + 4, 4 * 13 + 4));
        assert_eq!(four.width, 18 * 5 + 4, "as wide as its longest line");
        let baselines: Vec<f32> = four.texts.iter().map(|t| t.baseline).collect();
        assert!(baselines.windows(2).all(|w| w[1] - w[0] == 13.0), "{baselines:?}");
        assert!(four.texts.iter().all(|t| t.x == 2.0 && !t.right));
        // Between other rows it takes its own room only.
        let mut block = paragraph(text, 100.0, 4);
        let head = Row::new("", Content::Text { text: "Chat".into(), ink: Ink::LABEL });
        block.rows.insert(0, head);
        let laid = lay_out(&block, &Mono, 1.0, false);
        assert!(find(&laid, "Chat").baseline < find(&laid, "Are you coming").baseline);
        assert_eq!(find(&laid, "Chat").x, find(&laid, "Are you coming").x);
    }

    #[test]
    fn a_graph_spans_the_block_under_the_values() {
        let mut block = sample();
        let graph = |heights: Vec<f32>| {
            Row::new(
                "not shown",
                Content::Graph {
                    heights,
                    ink: Ink {
                        color: [1, 2, 3],
                        ..Ink::VALUE
                    },
                },
            )
        };
        block.rows.insert(1, graph(vec![0.5; 120]));
        let laid = lay_out(&block, &Mono, 1.0, true);
        assert!(laid.texts.iter().all(|t| t.text != "not shown"), "a graph has no label");
        assert_eq!(laid.graphs.len(), 1);
        let g = &laid.graphs[0];
        assert_eq!((g.x, g.height, g.color), (8.0, 24.0, [1, 2, 3]));
        assert_eq!(g.heights.len(), 120);
        // Across the whole block, as wide as the widest row.
        assert_eq!(g.x + g.width, laid.width as f32 - 8.0);
        // Between the FPS row and the GPU row, which moves down by its height.
        let plain = lay_out(&sample(), &Mono, 1.0, true);
        assert!(g.y > find(&laid, "144").baseline && g.y + g.height < find(&laid, "62").baseline);
        assert_eq!(laid.height, plain.height + 32);
        assert_eq!(laid.width, plain.width);
        // The labels' column doesn't count a graph's label.
        assert_eq!(find(&laid, "62").x, find(&plain, "62").x);
        // Alone it is a bar's least length, and it scales.
        let alone = Block {
            rows: vec![graph(Vec::new())],
            ..Block::default()
        };
        let one = lay_out(&alone, &Mono, 1.0, false);
        assert!(one.graphs[0].width >= 140.0 - 1.0);
        let two = lay_out(&alone, &Mono, 2.0, false);
        assert_eq!(two.graphs[0].height, 48.0);
        assert_eq!(two.height, 2 * 4 + 64);
    }

    #[test]
    fn a_line_puts_the_rows_side_by_side_on_one_baseline() {
        let line = Block { line: true, ..sample() };
        let laid = lay_out(&line, &Mono, 1.0, true);
        let table = lay_out(&sample(), &Mono, 1.0, true);
        // One row's height, in the rows' order from left to right.
        assert_eq!(laid.height, table.height - 2 * 22);
        assert!(laid.width > table.width);
        let baseline = find(&laid, "FPS").baseline;
        assert!(laid.texts.iter().all(|t| t.baseline == baseline), "{:?}", laid.texts);
        let order = ["FPS", "144", "6.9", "GPU", "62", "98", "1950", "RAM", "12.3"].map(|t| find(&laid, t).x);
        assert!(order.windows(2).all(|w| w[0] < w[1]), "{order:?}");
        // A shorter value moves nothing after it, nor the block's end.
        let mut calm = line.clone();
        let Content::Cells(c) = &mut calm.rows[0].content else { panic!("cells") };
        c[0].value = "9".into();
        let calm = lay_out(&calm, &Mono, 1.0, true);
        assert_eq!((calm.width, find(&calm, "GPU").x), (laid.width, find(&laid, "GPU").x));
        // The last unit ends at the padding.
        let gb = find(&laid, "GB");
        assert!((gb.x + 12.0 + 8.0 - laid.width as f32).abs() <= 1.0, "{} of {}", gb.x, laid.width);
        // Twice the scale, twice the size (to a pixel's rounding).
        let two = lay_out(&line, &Mono, 2.0, true);
        assert!(two.width.abs_diff(2 * laid.width) <= 2 && two.height.abs_diff(2 * laid.height) <= 2);
    }

    #[test]
    fn a_line_holds_notes_and_graphs_and_nothing_taller() {
        let mut block = Block { line: true, ..sample() };
        block.rows[0].content = Content::Note("no frame rate".into());
        block.rows.insert(1, Row::new("", Content::Graph { heights: vec![0.5, 2.0, f32::NAN], ink: Ink::VALUE }));
        let laid = lay_out(&block, &Mono, 1.0, true);
        let g = &laid.graphs[0];
        let note = find(&laid, "no frame rate");
        assert!(note.x < g.x && g.x + g.width < find(&laid, "GPU").x);
        assert!(g.y >= 8.0 && g.y + g.height <= laid.height as f32 - 8.0);
        assert!(g.heights[1] == 1.0 && g.heights[2].is_nan());
        // A graph alone, and nothing at all.
        let alone = Block { rows: vec![block.rows[1].clone()], line: true, ..Block::default() };
        let laid = lay_out(&alone, &Mono, 1.0, false);
        assert_eq!((laid.width, laid.height), (96 + 4, 32 + 4));
        let none = lay_out(&Block { line: true, ..Block::default() }, &Mono, 1.0, false);
        assert!(none.texts.is_empty() && none.width >= 1 && none.height >= 1);
        // With a cover, a bar or a text over several lines the block stays a table.
        let song = Block { cover: Some(Cover::Sample), line: true, ..sample() };
        assert_eq!(lay_out(&song, &Mono, 1.0, true), lay_out(&Block { line: false, ..song.clone() }, &Mono, 1.0, true));
        let mut bar = Block { line: true, ..sample() };
        bar.rows.push(Row::new("", Content::Bar { fraction: 0.5, ink: Ink::VALUE }));
        assert_eq!(lay_out(&bar, &Mono, 1.0, true), lay_out(&Block { line: false, ..bar.clone() }, &Mono, 1.0, true));
    }
}
