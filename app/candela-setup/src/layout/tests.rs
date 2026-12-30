//! Every text in its box, in every language and at every scaling of the screen: by the
//! widths in `widths.rs`, and on Windows by Windows' own font too.

use super::*;
use crate::page::{self, tests::*};
use crate::scope::Job;
use std::collections::BTreeSet;
use std::path::Path;

mod widths;

/// The font's sizes in pixels at 100, 125, 150, 175, 200, 250 and 300 %.
const SIZES: [i32; 7] = [12, 15, 18, 21, 24, 30, 36];
/// Texts count as this much wider than the font's plain widths, in percent: Windows
/// fits the characters to the pixels, those of the heading most of all
/// (`no_text_is_wider_in_windows_than_by_the_widths` measures it).
const fn spare(font: Font) -> i32 {
    match font {
        Font::Text => 3,
        Font::Heading => 11,
    }
}

/// Segoe UI at one size.
struct Segoe(i32);

impl Segoe {
    fn pixels(&self, text: &str, font: Font) -> i32 {
        let size = if font == Font::Heading { self.0 * HEADING.0 / HEADING.1 } else { self.0 };
        let width = |c: char| {
            let c = if c == '\u{a0}' { ' ' } else { c };
            let (_, regular, semibold) = widths::WIDTHS
                .iter()
                .find(|w| w.0 == c)
                .unwrap_or_else(|| panic!("no width for {c:?}: add it to layout/tests/widths.rs"));
            let width = i32::from(if font == Font::Heading { *semibold } else { *regular });
            (width * size + 1024) / 2048
        };
        let plain: i32 = text.chars().map(width).sum();
        (plain * (100 + spare(font)) + 99) / 100
    }

    /// Pixels to four dialog units (a dialog's horizontal base unit).
    fn base(&self) -> i32 {
        let letters: String = ('A'..='Z').chain('a'..='z').collect();
        let plain = self.pixels(&letters, Font::Text) * 100 / (100 + spare(Font::Text));
        (plain / 26 + 1) / 2
    }
}

impl Ruler for Segoe {
    fn width(&self, text: &str, font: Font) -> i16 {
        ((self.pixels(text, font) * 4 + self.base() - 1) / self.base()) as i16
    }

    /// As Windows breaks them: at spaces, never inside a word.
    fn lines(&self, text: &str, font: Font, width: i16) -> i16 {
        let room = i32::from(width) * self.base() / 4;
        let mut lines = 0;
        for paragraph in text.split('\n') {
            let mut line = String::new();
            lines += 1;
            for word in paragraph.split(' ') {
                let longer = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
                if self.pixels(&longer, font) > room && !line.is_empty() {
                    lines += 1;
                    line = word.to_string();
                } else {
                    line = longer;
                }
                assert!(self.pixels(&line, font) <= room || word.contains('\\'), "{word:?} is wider than its box");
            }
        }
        if text.is_empty() { 0 } else { lines }
    }
}

/// The most of all sizes, as the window measures (`win/ruler.rs`).
struct EverySize;

impl Ruler for EverySize {
    fn width(&self, text: &str, font: Font) -> i16 {
        SIZES.iter().map(|s| Segoe(*s).width(text, font)).max().unwrap()
    }

    fn lines(&self, text: &str, font: Font, width: i16) -> i16 {
        SIZES.iter().map(|s| Segoe(*s).lines(text, font, width)).max().unwrap()
    }
}

impl Layout {
    fn rect(&self, id: u16) -> (i16, i16, i16, i16) {
        self.items.iter().find(|i| i.id == id).unwrap_or_else(|| panic!("control {id}")).rect
    }
}

/// What lays the window out, and what then measures the texts at each scaling.
struct Rulers {
    all: Box<dyn Ruler>,
    each: Vec<Box<dyn Ruler>>,
}

fn rulers() -> Vec<Rulers> {
    let by_widths = Rulers { all: Box::new(EverySize), each: SIZES.map(|s| Box::new(Segoe(s)) as _).into() };
    #[cfg(windows)]
    let all = {
        use crate::win::ruler::{DPIS, Gdi};
        vec![by_widths, Rulers { all: Box::new(Gdi::new()), each: DPIS.map(|d| Box::new(Gdi::at(&[d])) as _).into() }]
    };
    #[cfg(not(windows))]
    let all = vec![by_widths];
    all
}

/// The window in `lang` for each state Setup can start in.
fn windows(lang: Lang, ruler: &dyn Ruler) -> Vec<(Layout, Ways, Vec<Job>)> {
    states()
        .into_iter()
        .map(|(found, jobs)| {
            let ways = page::ways(NEW, &jobs, &found, Some(Path::new(MINE)), Some(Path::new(THEIRS)));
            (layout(ruler, lang, &ways), ways, jobs)
        })
        .collect()
}

const OPTIONS: [u16; 8] = [
    ID_FOLDER_LABEL,
    ID_FOLDER,
    ID_BROWSE,
    ID_ALL_USERS,
    ID_ALL_USERS_HELP,
    ID_NOTE,
    ID_TERMS_NOTE,
    ID_TERMS,
];
const ALWAYS: [u16; 7] = [ID_ICON, ID_HEADING, ID_SUBTITLE, ID_RULE_TOP, ID_RULE_BOTTOM, IDOK, IDCANCEL];

#[test]
fn every_text_fits_its_box_in_every_language() {
    for rulers in rulers() {
        for lang in Lang::ALL {
            for (window, ways, _) in windows(lang, &*rulers.all) {
                for (font, size) in rulers.each.iter().zip(SIZES) {
                    every_text_fits(&**font, size, lang, &window, &ways);
                }
            }
        }
    }
}

fn every_text_fits(font: &dyn Ruler, size: i32, lang: Lang, window: &Layout, ways: &Ways) {
    let fits = |id: u16, text: &str, least_left: i16| {
        let (_, _, width, height) = window.rect(id);
        let (font_is, line) = if id == ID_HEADING { (Font::Heading, HEADING_LINE) } else { (Font::Text, LINE) };
        let width = width - least_left;
        let lines = font.lines(text, font_is, width);
        assert!(lines * line <= height, "{lang:?} at {size} px, {id}: {lines} lines of {text:?} in {height}");
        // (A long folder has no place to break it; the window cuts none that a user has.)
        for word in text.split([' ', '\n']).filter(|w| !w.contains('\\')) {
            assert!(font.width(word, font_is) <= width, "{lang:?} at {size} px, {id}: {word:?} is wider than {width}");
        }
    };
    let own = |text| lang.of_text(&text).replace('&', "");
    for h in &ways.headings {
        fits(ID_HEADING, &h.to(lang), 0);
    }
    fits(ID_SUBTITLE, &own(setup::SUBTITLE), 0);
    for label in [setup::FOLDER, setup::FOLDER_MOVE, setup::FOLDER_IS] {
        fits(ID_FOLDER_LABEL, &own(label), 0);
    }
    // The checkbox and the gap after it.
    fits(ID_ALL_USERS, &own(setup::ALL_USERS), HELP_LEFT - MARGIN);
    fits(ID_OPEN, &own(setup::OPEN_NOW), HELP_LEFT - MARGIN);
    fits(ID_ALL_USERS_HELP, &own(setup::ALL_USERS_HELP), 0);
    for (_, step) in steps::ALL {
        fits(ID_STATUS, lang.of_text(step), 0);
    }
    fits(ID_BROWSE, &own(setup::BROWSE), 6);
    fits(ID_TERMS_NOTE, &own(setup::TERMS_NOTE), 0);
    fits(ID_TERMS, &own(setup::TERMS), 6);
    for text in [setup::CANCEL, setup::CLOSE, setup::BACK] {
        fits(IDCANCEL, &own(text), 6);
    }
    fits(IDOK, &own(setup::FINISH), 6);
    for o in &ways.options {
        fits(IDOK, &drawn(&o.button.to(lang)), 6 + SHIELD);
        fits(ID_NOTE, &o.note.to(lang), 0);
    }
    for r in &ways.results {
        fits(ID_RESULT, &r.to(lang), 0);
    }
}

/// So what fits by `widths.rs` fits in Windows' own font.
#[cfg(windows)]
#[test]
fn no_text_is_wider_in_windows_than_by_the_widths() {
    use crate::win::ruler::{DPIS, Gdi};
    let mut wider = Vec::new();
    for (dpi, size) in DPIS.into_iter().zip(SIZES) {
        let (windows, widths) = (Gdi::at(&[dpi]), Segoe(size));
        for (_, text) in steps::ALL.iter().chain(setup::ALL) {
            for lang in Lang::ALL {
                for font in [Font::Text, Font::Heading] {
                    for word in lang.of_text(text).lines().flat_map(|l| std::iter::once(l).chain(l.split(' '))) {
                        let (real, by_widths) = (windows.width(word, font), widths.width(word, font));
                        if real > by_widths + 1 {
                            wider.push(format!("{word:?} at {dpi}, {font:?}: {real} > {by_widths}"));
                        }
                    }
                }
            }
        }
    }
    assert!(wider.is_empty(), "{}: {:#?}", wider.len(), &wider[..wider.len().min(20)]);
}

#[test]
fn no_box_lies_over_another_or_leaves_the_window() {
    for (rulers, lang) in rulers().iter().flat_map(|r| Lang::ALL.map(|lang| (r, lang))) {
        for (window, _, _) in windows(lang, &*rulers.all) {
            for page in [&OPTIONS[..], &[ID_TERMS_TEXT], &[ID_STATUS, ID_PROGRESS], &[ID_RESULT, ID_OPEN], &[ID_LONG_RESULT, ID_OPEN]] {
                let shown: Vec<u16> = ALWAYS.iter().chain(page).copied().collect();
                for (n, a) in shown.iter().enumerate() {
                    let (x, y, w, h) = window.rect(*a);
                    assert!(x >= 0 && y >= 0 && w > 0 && h > 0, "{a}");
                    assert!(x + w <= WIDTH && y + h <= window.height, "{lang:?}: {a} leaves the window");
                    for b in &shown[n + 1..] {
                        let (bx, by, bw, bh) = window.rect(*b);
                        let apart = x + w <= bx || bx + bw <= x || y + h <= by || by + bh <= y;
                        assert!(apart, "{lang:?}: {a} and {b}");
                    }
                }
            }
            // The help and the note after it are two paragraphs.
            let ((_, help, _, height), (_, note, ..)) = (window.rect(ID_ALL_USERS_HELP), window.rect(ID_NOTE));
            let lines = rulers.all.lines(lang.of_text(&setup::ALL_USERS_HELP), Font::Text, HELP_WIDTH);
            assert!(note - (help + lines * LINE) >= PARAGRAPH && note >= help + height, "{lang:?}: no gap over the note");
            println!("{lang:?}: {} high", window.height);
            // A screen of 768 pixels at 125 % has room for about 280 of these.
            assert!(window.height <= 250, "{lang:?}: {} high", window.height);
        }
    }
}

#[test]
fn english_keeps_the_window_it_had() {
    let (window, _, jobs) = &windows(Lang::En, &EverySize)[0];
    assert_eq!(jobs.len(), 2);
    for (id, rect) in [
        (ID_HEADING, (38, 8, 252, 12)),
        (ID_SUBTITLE, (38, 21, 252, 9)),
        (ID_RULE_TOP, (0, 36, 300, 1)),
        (ID_FOLDER, (10, 57, 222, 14)),
        (ID_BROWSE, (236, 56, 54, 16)),
        (ID_ALL_USERS, (10, 80, 280, 10)),
        (IDCANCEL, (238, window.height - 20, 54, 14)),
    ] {
        assert_eq!(window.rect(id), rect, "{id}");
    }
}

#[test]
fn each_page_has_its_own_access_keys() {
    let key = |text: String| -> char {
        let (_, after) = text.split_once('&').unwrap_or_else(|| panic!("{text:?} has no access key"));
        let c = after.chars().next().unwrap().to_ascii_lowercase();
        // One that every keyboard of the language has without a dead key.
        assert!(c.is_ascii_lowercase(), "{text:?}");
        c
    };
    for lang in Lang::ALL {
        let own = |text| lang.of_text(&text).to_string();
        for (_, ways, _) in windows(lang, &EverySize) {
            for o in &ways.options {
                let texts = [o.label, setup::BROWSE, setup::ALL_USERS, setup::TERMS].map(own);
                let keys: Vec<char> = texts.into_iter().chain([o.button.to(lang)]).map(key).collect();
                assert_eq!(BTreeSet::from_iter(&keys).len(), 5, "{lang:?}: {keys:?}");
            }
        }
        let keys = [own(setup::OPEN_NOW), own(setup::FINISH)].map(key);
        assert_ne!(keys[0], keys[1], "{lang:?}");
        key(own(setup::CLOSE));
        key(own(setup::BACK));
    }
}

#[test]
fn the_template_has_the_languages_texts() {
    let (window, ..) = &windows(Lang::De, &EverySize)[0];
    let words = window.template(Lang::De.of_text(&setup::TITLE));
    let units: Vec<u16> = words.iter().flat_map(|d| [*d as u16, (*d >> 16) as u16]).collect();
    let has = |text: &str| {
        let text: Vec<u16> = text.encode_utf16().chain([0]).collect();
        units.windows(text.len()).any(|w| w == text)
    };
    assert!(has("Candela-Setup") && has("&Durchsuchen…") && has("Abbrechen"));
    assert!(!has("Cancel") && !has("&Browse…"));
}
