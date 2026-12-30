//! Text: glyph outlines from `ttf-parser`, filled by `tiny-skia`, so text gets the
//! same anti-aliasing as everything else and needs no second rasteriser.
//!
//! The embedded font is Barlow SemiBold (SIL Open Font License 1.1, Copyright 2017
//! The Barlow Project Authors; see `assets/Barlow-OFL.txt`). Letters it lacks come
//! from the fonts the PC has (`fallback.rs`); one no font has is drawn as an empty
//! box. Hebrew and Arabic are put in the order they are read (right to left);
//! Arabic letters are not joined, each shows in its own form.
//!
//! The board screens and the on-screen display both draw their text with this.

use super::fallback;
use std::borrow::Cow;
use std::collections::HashMap;
use tiny_skia::{FillRule, LineJoin, Paint, Path, PathBuilder, Pixmap, Rect, Stroke, Transform};

/// The embedded font file.
pub static FONT_DATA: &[u8] = include_bytes!("../../assets/Barlow-SemiBold.ttf");

/// Horizontal anchor of a text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Align {
    Left,
    #[default]
    Center,
    Right,
}

/// How text is drawn from the one embedded font: as it is, heavier, narrower or
/// slanted. A layout's theme picks it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FontStyle {
    #[default]
    Regular,
    /// Each glyph traced with a thin outline of its own colour.
    Bold,
    /// 86 % of the width.
    Condensed,
    /// Slanted by about 11°.
    Italic,
}

impl FontStyle {
    /// How wide text is drawn, relative to the font.
    pub(crate) fn width(self) -> f32 {
        match self {
            FontStyle::Condensed => 0.86,
            _ => 1.0,
        }
    }
}

struct PathSink(PathBuilder);

impl ttf_parser::OutlineBuilder for PathSink {
    // Font units have y up; the canvas has y down.
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to(x, -y);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to(x, -y);
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.0.quad_to(x1, -y1, x, -y);
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.0.cubic_to(x1, -y1, x2, -y2, x, -y);
    }
    fn close(&mut self) {
        self.0.close();
    }
}

/// What draws a letter.
enum Ink {
    /// The font's own glyph.
    Own(ttf_parser::GlyphId),
    /// Another font's, in ems.
    Other(fallback::Glyph),
    /// No font has it: an empty box.
    Mark,
    /// Nothing, and no room (joiners, direction marks, variation selectors).
    Nothing,
}

/// How wide the box for a letter no font has is, in ems.
const MARK_ADVANCE: f32 = 0.6;

/// Whether `c` only steers other letters and is drawn as nothing.
fn invisible(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}'
            | '\u{fe00}'..='\u{fe0f}' | '\u{feff}' | '\u{e0000}'..='\u{e01ef}')
}

/// A font with a cache of glyph outlines.
pub struct Font {
    face: ttf_parser::Face<'static>,
    units_per_em: f32,
    cap_height: f32,
    digit_advance: f32,
    paths: HashMap<u16, Option<Path>>,
    style: FontStyle,
}

impl Font {
    /// The embedded font.
    pub fn embedded() -> Self {
        Self::parse(FONT_DATA).expect("embedded font parses")
    }

    pub fn parse(data: &'static [u8]) -> Option<Self> {
        let face = ttf_parser::Face::parse(data, 0).ok()?;
        let units_per_em = face.units_per_em() as f32;
        let cap_height = face
            .capital_height()
            .map(|c| c as f32)
            .unwrap_or(face.ascender() as f32 * 0.7);
        let digit_advance = ('0'..='9')
            .filter_map(|c| face.glyph_index(c))
            .filter_map(|g| face.glyph_hor_advance(g))
            .max()
            .unwrap_or(0) as f32;
        Some(Self {
            face,
            units_per_em,
            cap_height,
            digit_advance,
            paths: HashMap::new(),
            style: FontStyle::Regular,
        })
    }

    /// Draws (and measures) text in `style` from now on.
    pub fn set_style(&mut self, style: FontStyle) {
        self.style = style;
    }

    /// The style text is drawn in.
    pub fn style(&self) -> FontStyle {
        self.style
    }

    /// Height of capitals (and digits) at `size` pixels.
    pub fn cap_height(&self, size: f32) -> f32 {
        self.cap_height * size / self.units_per_em
    }

    fn glyph(&self, c: char) -> Option<ttf_parser::GlyphId> {
        self.face.glyph_index(c)
    }

    /// Whether its own font has `c` (Latin letters mostly); others come from the
    /// PC's fonts when drawn.
    pub fn has(&self, c: char) -> bool {
        normalize(c.encode_utf8(&mut [0; 4])).chars().all(|c| self.glyph(c).is_some())
    }

    /// What draws `c`.
    fn ink(&self, c: char) -> Ink {
        if let Some(g) = self.glyph(c) {
            return Ink::Own(g);
        }
        if invisible(c) {
            return Ink::Nothing;
        }
        match fallback::glyph(c) {
            Some(g) => Ink::Other(g),
            None => Ink::Mark,
        }
    }

    /// Advance of `c` in font units; digits share one width when `tabular`.
    fn advance(&self, c: char, ink: &Ink, tabular: bool) -> f32 {
        if tabular && c.is_ascii_digit() {
            return self.digit_advance;
        }
        match ink {
            Ink::Own(g) => self.face.glyph_hor_advance(*g).unwrap_or(0) as f32,
            Ink::Other(g) => g.advance * self.units_per_em,
            // A space the font lacks (a wide one) is still a space.
            Ink::Mark if c.is_whitespace() => self.units_per_em * 0.3,
            Ink::Mark => self.units_per_em * MARK_ADVANCE,
            Ink::Nothing => 0.0,
        }
    }

    /// Width of `text` at `size` pixels.
    pub fn measure(&self, text: &str, size: f32, tabular: bool) -> f32 {
        let text = normalize(text);
        text.chars().map(|c| self.advance(c, &self.ink(c), tabular)).sum::<f32>() * size * self.style.width() / self.units_per_em
    }

    fn path(&mut self, g: ttf_parser::GlyphId) -> Option<&Path> {
        let face = &self.face;
        self.paths
            .entry(g.0)
            .or_insert_with(|| {
                let mut sink = PathSink(PathBuilder::new());
                face.outline_glyph(g, &mut sink)?;
                sink.0.finish()
            })
            .as_ref()
    }

    /// Draws `text` with its baseline at `y`, anchored at `x` by `align`. Returns the
    /// drawn width.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        pixmap: &mut Pixmap,
        text: &str,
        x: f32,
        y: f32,
        size: f32,
        align: Align,
        tabular: bool,
        paint: &Paint,
    ) -> f32 {
        let text = normalize(text);
        let width = self.measure(&text, size, tabular);
        let mut pen = match align {
            Align::Left => x,
            Align::Center => x - width / 2.0,
            Align::Right => x - width,
        };
        let scale = size / self.units_per_em;
        let sx = scale * self.style.width();
        // Glyphs have y up from the baseline (flipped as they are read): a slant
        // moves what is higher to the right.
        let skew = if self.style == FontStyle::Italic { -0.2 * scale } else { 0.0 };
        let outline = (self.style == FontStyle::Bold).then(|| Stroke {
            width: self.units_per_em * 0.045,
            line_join: LineJoin::Round,
            ..Default::default()
        });
        let em = self.units_per_em;
        for c in text.chars() {
            let ink = self.ink(c);
            let adv = self.advance(c, &ink, tabular);
            match &ink {
                Ink::Own(g) => {
                    let g = *g;
                    // Centre proportional digits in their tabular cell.
                    let offset = if tabular && c.is_ascii_digit() {
                        (self.digit_advance - self.face.glyph_hor_advance(g).unwrap_or(0) as f32) / 2.0
                    } else {
                        0.0
                    };
                    let t = Transform::from_row(sx, 0.0, skew, scale, pen + offset * sx, y);
                    if let Some(path) = self.path(g) {
                        pixmap.fill_path(path, paint, FillRule::Winding, t, None);
                        if let Some(stroke) = &outline {
                            pixmap.stroke_path(path, paint, stroke, t, None);
                        }
                    }
                }
                Ink::Other(g) => {
                    // Its outline is in ems: one em is this font's units per em.
                    let t = Transform::from_row(sx * em, 0.0, skew * em, scale * em, pen, y);
                    if let Some(path) = g.path.as_deref() {
                        pixmap.fill_path(path, paint, FillRule::Winding, t, None);
                        if let Some(stroke) = &outline {
                            let thin = Stroke { width: stroke.width / em, ..stroke.clone() };
                            pixmap.stroke_path(path, paint, &thin, t, None);
                        }
                    }
                }
                Ink::Mark if !c.is_whitespace() => {
                    // An empty box as tall as the capitals, so a missing letter shows.
                    let t = Transform::from_row(sx, 0.0, skew, scale, pen, y);
                    let line = em * 0.06;
                    if let Some(r) = Rect::from_xywh(em * 0.08 + line / 2.0, -self.cap_height + line / 2.0, em * (MARK_ADVANCE - 0.16) - line, self.cap_height - line) {
                        let path = PathBuilder::from_rect(r);
                        pixmap.stroke_path(&path, paint, &Stroke { width: line, ..Default::default() }, t, None);
                    }
                }
                _ => {}
            }
            pen += adv * sx;
        }
        width
    }
}

/// The text cut to `max` pixels wide at `size`, ending in "…" when cut.
pub fn ellipsized<'a>(font: &Font, text: &'a str, size: f32, tabular: bool, max: f32) -> Cow<'a, str> {
    if font.measure(text, size, tabular) <= max {
        return text.into();
    }
    let mut chars: Vec<char> = text.chars().collect();
    while !chars.is_empty() {
        chars.pop();
        while chars.last().is_some_and(|c| c.is_whitespace()) {
            chars.pop();
        }
        let cut: String = chars.iter().chain(['…'].iter()).collect();
        if font.measure(&cut, size, tabular) <= max {
            return cut.into();
        }
    }
    "…".into()
}

/// Replaces characters the font lacks with close equivalents, and puts
/// right-to-left letters in the order they are drawn.
fn normalize(text: &str) -> Cow<'_, str> {
    let text: Cow<'_, str> = if text.contains(['\u{2103}', '\u{2109}']) {
        text.replace('\u{2103}', "\u{b0}C")
            .replace('\u{2109}', "\u{b0}F")
            .into()
    } else {
        text.into()
    };
    if text.chars().any(right_to_left) {
        visual_order(&text).into()
    } else {
        text
    }
}

/// Hebrew, Arabic and the scripts written like them.
fn right_to_left(c: char) -> bool {
    matches!(c as u32, 0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF | 0x10800..=0x10FFF | 0x1E800..=0x1EFFF)
}

/// A digit, which keeps its order inside right-to-left text.
fn digit(c: char) -> bool {
    c.is_ascii_digit() || matches!(c, '\u{660}'..='\u{669}' | '\u{6f0}'..='\u{6f9}')
}

/// The letters of one line in the order they are drawn from left to right: a
/// small part of Unicode's bidirectional rules (no embeddings): right-to-left
/// runs reversed, numbers in them kept, what lies between two letters of one
/// direction going with them, brackets in right-to-left runs mirrored.
fn visual_order(text: &str) -> String {
    #[derive(Clone, Copy, PartialEq)]
    enum Kind {
        R,
        L,
        Digit,
        Neutral,
    }
    let chars: Vec<char> = text.chars().collect();
    let kinds: Vec<Kind> = chars
        .iter()
        .map(|&c| {
            if right_to_left(c) && !digit(c) {
                Kind::R
            } else if digit(c) {
                Kind::Digit
            } else if c.is_alphabetic() {
                Kind::L
            } else {
                Kind::Neutral
            }
        })
        .collect();
    // The line's direction: that of its first letter.
    let rtl = kinds.iter().find(|k| matches!(k, Kind::R | Kind::L)) == Some(&Kind::R);
    let base = u8::from(rtl);
    // Each strong letter's direction, digits taking that of the letter before.
    let mut strong: Vec<Option<bool>> = vec![None; chars.len()];
    let mut last = rtl;
    for (i, k) in kinds.iter().enumerate() {
        match k {
            Kind::R => {
                last = true;
                strong[i] = Some(true);
            }
            Kind::L => {
                last = false;
                strong[i] = Some(false);
            }
            Kind::Digit => strong[i] = Some(last),
            Kind::Neutral => {}
        }
    }
    let mut levels: Vec<u8> = vec![base; chars.len()];
    for i in 0..chars.len() {
        levels[i] = match (kinds[i], strong[i]) {
            (Kind::R, _) => 1,
            (Kind::L, _) => if rtl { 2 } else { 0 },
            (Kind::Digit, Some(true)) => 2,
            (Kind::Digit, _) => if rtl { 2 } else { 0 },
            (Kind::Neutral, _) => {
                // Numbers count as right-to-left here, as letters around them do.
                let before = strong[..i].iter().rev().flatten().next().copied();
                let after = strong[i + 1..].iter().flatten().next().copied();
                match (before, after) {
                    (Some(true), Some(true)) => 1,
                    (Some(false), Some(false)) => if rtl { 2 } else { 0 },
                    _ => base,
                }
            }
        };
    }
    let mut order: Vec<usize> = (0..chars.len()).collect();
    let top = levels.iter().copied().max().unwrap_or(0);
    for level in (1..=top).rev() {
        let mut i = 0;
        while i < order.len() {
            if levels[order[i]] >= level {
                let start = i;
                while i < order.len() && levels[order[i]] >= level {
                    i += 1;
                }
                order[start..i].reverse();
            } else {
                i += 1;
            }
        }
    }
    order
        .into_iter()
        .map(|i| {
            let c = chars[i];
            if levels[i] % 2 == 1 {
                match c {
                    '(' => ')',
                    ')' => '(',
                    '[' => ']',
                    ']' => '[',
                    '{' => '}',
                    '}' => '{',
                    '<' => '>',
                    '>' => '<',
                    '«' => '»',
                    '»' => '«',
                    _ => c,
                }
            } else {
                c
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn font_metrics() {
        let f = Font::embedded();
        assert!(f.cap_height(100.0) > 55.0 && f.cap_height(100.0) < 80.0);
        // Tabular digits: every digit string of equal length measures the same.
        assert_eq!(f.measure("1111", 50.0, true), f.measure("8888", 50.0, true));
        assert!(f.measure("1111", 50.0, false) < f.measure("8888", 50.0, false));
        assert!(f.measure("°C", 40.0, false) > 0.0);
        assert_eq!(f.measure("45℃", 40.0, false), f.measure("45°C", 40.0, false));
    }

    #[test]
    fn knows_what_it_can_draw() {
        let f = Font::embedded();
        assert!("Grüße, señor Łukasz – “ok” … 21\u{2103} · €5".chars().all(|c| f.has(c)));
        assert!(!"😀Привет今日はשלום\u{200d}\u{fe0f}\n".chars().any(|c| f.has(c)));
    }

    #[test]
    fn draws_ink_where_expected() {
        let mut f = Font::embedded();
        let mut pm = Pixmap::new(200, 100).unwrap();
        let mut paint = Paint::default();
        paint.set_color_rgba8(255, 255, 255, 255);
        let w = f.draw(&mut pm, "88", 100.0, 70.0, 60.0, Align::Center, true, &paint);
        assert!(w > 40.0);
        let ink = |x0: u32, x1: u32| {
            (x0..x1)
                .flat_map(|x| (0..100).map(move |y| (x, y)))
                .filter(|&(x, y)| pm.pixel(x, y).unwrap().red() > 128)
                .count()
        };
        // Centred: ink on both sides of x = 100, none at the far edges.
        assert!(ink(60, 100) > 100 && ink(100, 140) > 100);
        assert_eq!(ink(0, 40), 0);
        assert_eq!(ink(160, 200), 0);
        // Nothing above the cap height or below the baseline (digits).
        let top = (0..100)
            .find(|&y| (0..200).any(|x| pm.pixel(x, y).unwrap().red() > 128))
            .unwrap();
        let cap = f.cap_height(60.0);
        assert!((top as f32 - (70.0 - cap)).abs() <= 2.0, "top {top}, cap {cap}");
    }

    /// Lit pixels of `text` drawn at 40 px.
    fn lit(f: &mut Font, text: &str) -> usize {
        let mut pm = Pixmap::new(400, 80).unwrap();
        let mut paint = Paint::default();
        paint.set_color_rgba8(255, 255, 255, 255);
        f.draw(&mut pm, text, 10.0, 55.0, 40.0, Align::Left, false, &paint);
        pm.pixels().iter().filter(|p| p.red() > 128).count()
    }

    #[test]
    fn a_letter_no_font_has_is_a_box_and_steering_letters_are_nothing() {
        let mut f = Font::embedded();
        // A private-use letter: in no font. A box, not a gap.
        let missing = "\u{10fffd}";
        assert!(lit(&mut f, missing) > 60, "a box shows");
        assert!(f.measure(missing, 40.0, false) > 15.0);
        // Joiners, direction marks and variation selectors take no room and draw nothing.
        for c in ['\u{200d}', '\u{200f}', '\u{fe0f}', '\u{feff}'] {
            assert_eq!(f.measure(&format!("A{c}"), 40.0, false), f.measure("A", 40.0, false), "{c:?}");
            assert_eq!(lit(&mut f, &c.to_string()), 0, "{c:?}");
        }
    }

    #[test]
    fn letters_of_other_scripts_come_from_the_pcs_fonts() {
        let mut f = Font::embedded();
        // Where the PC has a font with Cyrillic (the test machines do), the word
        // is drawn in its letters, not in boxes.
        let word = "Привет";
        if word.chars().all(|c| fallback::glyph(c).is_some()) {
            let drawn = lit(&mut f, word);
            assert!(drawn > 200, "ink: {drawn}");
            let boxes = lit(&mut f, &"\u{10fffd}".repeat(6));
            assert_ne!(drawn, boxes);
        } else {
            eprintln!("no font on this PC has Cyrillic: skipped");
        }
    }

    #[test]
    fn right_to_left_letters_are_put_in_reading_order() {
        assert_eq!(normalize("שלום"), "םולש");
        assert_eq!(normalize("Hello"), "Hello");
        // A number keeps its order; a Latin word in a Hebrew line stays as it is.
        assert_eq!(normalize("שיר 123"), "123 ריש");
        assert_eq!(normalize("Song: שלום עולם"), "Song: םלוע םולש");
        assert_eq!(normalize("שלום Song"), "Song םולש");
        // Brackets turn round with the letters.
        assert_eq!(normalize("(שלום)"), "(םולש)");
        assert_eq!(normalize("مرحبا"), "ابحرم");
        assert_eq!(normalize("21\u{2103}"), "21°C");
    }

    #[test]
    fn a_cut_text_ends_in_an_ellipsis() {
        let f = Font::embedded();
        let long = "Supercalifragilisticexpialidocious";
        let cut = ellipsized(&f, long, 20.0, false, 120.0);
        assert!(cut.ends_with('…') && f.measure(&cut, 20.0, false) <= 120.0, "{cut}");
        assert_eq!(ellipsized(&f, "Hi", 20.0, false, 120.0), "Hi");
    }

    #[test]
    fn styles_change_weight_width_and_slant() {
        let ink = |style: FontStyle| {
            let mut f = Font::embedded();
            f.set_style(style);
            let mut pm = Pixmap::new(300, 100).unwrap();
            let mut paint = Paint::default();
            paint.set_color_rgba8(255, 255, 255, 255);
            let w = f.draw(&mut pm, "CPU 88", 10.0, 70.0, 50.0, Align::Left, true, &paint);
            let lit = pm.pixels().iter().filter(|p| p.red() > 128).count();
            // The rightmost lit column of the top rows, for the slant.
            let right_top = (0..300).rev().find(|&x| (0..40).any(|y| pm.pixel(x, y).unwrap().red() > 128)).unwrap();
            (w, f.measure("CPU 88", 50.0, true), lit, right_top)
        };
        let regular = ink(FontStyle::Regular);
        let bold = ink(FontStyle::Bold);
        let condensed = ink(FontStyle::Condensed);
        let italic = ink(FontStyle::Italic);
        assert!(bold.2 > regular.2 * 11 / 10, "bold is heavier: {} vs {}", bold.2, regular.2);
        assert!((condensed.0 / regular.0 - 0.86).abs() < 0.01 && condensed.0 == condensed.1, "condensed is narrower and measured so");
        assert!(italic.3 > regular.3 + 3, "italic leans right at the top");
        assert_eq!(ink(FontStyle::Bold), bold, "deterministic");
    }
}
