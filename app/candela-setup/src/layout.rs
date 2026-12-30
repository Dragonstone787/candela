//! The layout of Setup's window, in dialog units, made for the language it speaks:
//! each box is as large as its longest text there, measured in the window's own font
//! ([`Ruler`]), and never smaller than in English. What only shows at the end and is
//! longer than its box gets one with a scroll bar ([`ID_LONG_RESULT`]).

use crate::page::Ways;
use crate::template::{Class, Item, Template, Title, style::*};
use crate::words::{Lang, setup, steps};

/// The window's font, and its size in points.
pub const FACE: &str = "Segoe UI";
pub const POINTS: u16 = 9;
/// The heading's font: larger by this, and semibold.
pub const HEADING: (i32, i32) = (4, 3);
pub const HEADING_WEIGHT: i32 = 600;

// The controls (`IDOK` and `IDCANCEL` are the dialog's own: Enter and Esc).
pub const IDOK: u16 = 1;
pub const IDCANCEL: u16 = 2;
pub const ID_ICON: u16 = 100;
pub const ID_HEADING: u16 = 101;
pub const ID_SUBTITLE: u16 = 102;
pub const ID_RULE_TOP: u16 = 103;
pub const ID_FOLDER_LABEL: u16 = 110;
pub const ID_FOLDER: u16 = 111;
pub const ID_BROWSE: u16 = 112;
pub const ID_ALL_USERS: u16 = 113;
pub const ID_ALL_USERS_HELP: u16 = 114;
pub const ID_NOTE: u16 = 115;
/// The terms in short, the button that shows them whole, and the box they are read in.
pub const ID_TERMS_NOTE: u16 = 116;
pub const ID_TERMS: u16 = 117;
pub const ID_TERMS_TEXT: u16 = 118;
pub const ID_STATUS: u16 = 120;
pub const ID_PROGRESS: u16 = 121;
pub const ID_RESULT: u16 = 130;
pub const ID_OPEN: u16 = 131;
/// The result again, in a box to scroll, for one longer than [`ID_RESULT`].
pub const ID_LONG_RESULT: u16 = 132;
pub const ID_RULE_BOTTOM: u16 = 140;

/// Which of the window's two fonts a text has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Font {
    Text,
    Heading,
}

/// Measures texts as the window draws them, in dialog units.
pub trait Ruler {
    /// How wide `text` is on one line.
    fn width(&self, text: &str, font: Font) -> i16;
    /// How many lines `text` takes in a box `width` wide.
    fn lines(&self, text: &str, font: Font, width: i16) -> i16;
}

/// The window is this wide, with this margin on both sides.
const WIDTH: i16 = 300;
const MARGIN: i16 = 10;
const INNER: i16 = WIDTH - 2 * MARGIN;
/// A line of text and of the heading.
const LINE: i16 = 8;
const HEADING_LINE: i16 = 12;
/// Between the help under the checkbox, the note after it and the terms, each something else.
const PARAGRAPH: i16 = 7;
/// The heading and the line under it, right of the icon.
const HEAD_LEFT: i16 = 38;
const HEAD_WIDTH: i16 = 252;
/// The help under the checkbox, in line with the checkbox's text.
const HELP_LEFT: i16 = 21;
const HELP_WIDTH: i16 = 269;
/// A button: its least width, what it has around its text, and Windows' shield.
const BUTTON: i16 = 54;
const BUTTON_PADDING: i16 = 10;
const SHIELD: i16 = 14;
/// Between two buttons.
const GAP: i16 = 4;
/// The buttons end here.
const BUTTONS_RIGHT: i16 = 292;

/// The window's controls for its template.
pub struct Layout {
    pub height: i16,
    items: Vec<Placed>,
}

struct Placed {
    id: u16,
    class: Class,
    text: String,
    style: u32,
    ex_style: u32,
    rect: (i16, i16, i16, i16),
}

/// A text without its access key's `&`, as it is drawn.
fn drawn(text: &str) -> String {
    text.replace('&', "")
}

/// Lays the window out for the language `lang` and the `ways` its pages can go.
pub fn layout(ruler: &dyn Ruler, lang: Lang, ways: &Ways) -> Layout {
    let own = |text| lang.of_text(&text).to_string();
    // As high as the tallest of `texts` in a box this wide, and at least `least`.
    let tall = |texts: Vec<String>, width: i16, least: i16| {
        texts.iter().map(|t| LINE * ruler.lines(t, Font::Text, width)).max().unwrap_or(0).max(least)
    };
    // As wide as the widest of these buttons.
    let wide = |labels: Vec<String>, more: i16| {
        labels.iter().map(|l| ruler.width(&drawn(l), Font::Text) + BUTTON_PADDING + more).max().unwrap_or(0).max(BUTTON)
    };

    // The head: the icon, the heading and what Candela is.
    let headings = ways.headings.iter().map(|h| ruler.lines(&h.to(lang), Font::Heading, HEAD_WIDTH)).max().unwrap_or(1);
    let subtitle_y = 9 + HEADING_LINE * headings;
    let rule = subtitle_y + 15;
    let top = rule + 10;

    // The options.
    let help_height = tall(vec![own(setup::ALL_USERS_HELP)], HELP_WIDTH, 32);
    let help_y = rule + 56;
    let note_y = help_y + help_height + PARAGRAPH;
    let note_height = tall(ways.options.iter().map(|o| o.note.to(lang)).collect(), INNER, 28);
    let terms_y = note_y + note_height + PARAGRAPH;
    let terms_height = tall(vec![own(setup::TERMS_NOTE)], INNER, 0);
    let browse = wide(vec![own(setup::BROWSE)], 0);

    // The progress.
    let status_height = tall(steps::ALL.iter().map(|(_, t)| lang.of_text(t).to_string()).collect(), INNER, 26);
    let progress_y = rule + 14 + status_height + GAP;

    // The result, down to the box that opens Candela.
    let result_least = tall(ways.results.iter().map(|r| r.to(lang)).collect(), INNER, 100);
    let bottom = (terms_y + terms_height + 5).max(progress_y + 14).max(top + result_least + GAP + 14);
    let open_y = bottom - 14;
    let result_height = open_y - GAP - top;

    // The buttons.
    let buttons_y = bottom + 6;
    let first = wide(
        ways.options.iter().map(|o| o.button.to(lang)).collect(),
        SHIELD,
    )
    .max(wide(vec![own(setup::FINISH)], 0));
    let second = wide(vec![own(setup::CANCEL), own(setup::CLOSE), own(setup::BACK)], 0);
    let terms = wide(vec![own(setup::TERMS)], 0);

    let child = WS_CHILD | WS_VISIBLE;
    let item = |id, class, text: String, style: u32, rect| Placed { id, class, text, style: child | style, ex_style: 0, rect };
    let text = |id, rect, text: String, style: u32| item(id, Class::Static, text, SS_LEFT | style, rect);
    let button = |id, rect, text: String, style: u32| item(id, Class::Button, text, WS_TABSTOP | style, rect);
    let result = (MARGIN, top, INNER, result_height);
    let items = vec![
        item(ID_ICON, Class::Static, String::new(), SS_ICON, (MARGIN, 8, 21, 20)),
        text(ID_HEADING, (HEAD_LEFT, 8, HEAD_WIDTH, HEADING_LINE * headings), String::new(), SS_NOPREFIX),
        text(ID_SUBTITLE, (HEAD_LEFT, subtitle_y, HEAD_WIDTH, 9), own(setup::SUBTITLE), SS_NOPREFIX),
        text(ID_RULE_TOP, (0, rule, WIDTH, 1), String::new(), SS_ETCHEDHORZ),
        // The options.
        text(ID_FOLDER_LABEL, (MARGIN, top, INNER, 9), own(setup::FOLDER), 0),
        Placed {
            ex_style: WS_EX_CLIENTEDGE,
            ..item(
                ID_FOLDER,
                Class::Edit,
                String::new(),
                WS_TABSTOP | ES_AUTOHSCROLL,
                (MARGIN, rule + 21, INNER - browse - GAP, 14),
            )
        },
        button(ID_BROWSE, (MARGIN + INNER - browse, rule + 20, browse, 16), own(setup::BROWSE), BS_PUSHBUTTON),
        button(ID_ALL_USERS, (MARGIN, rule + 44, INNER, 10), own(setup::ALL_USERS), BS_AUTOCHECKBOX),
        text(ID_ALL_USERS_HELP, (HELP_LEFT, help_y, HELP_WIDTH, help_height), own(setup::ALL_USERS_HELP), SS_NOPREFIX),
        text(ID_NOTE, (MARGIN, note_y, INNER, note_height), String::new(), SS_NOPREFIX),
        text(ID_TERMS_NOTE, (MARGIN, terms_y, INNER, terms_height), own(setup::TERMS_NOTE), SS_NOPREFIX),
        // The terms, over the options.
        item(
            ID_TERMS_TEXT,
            Class::Edit,
            String::new(),
            WS_TABSTOP | WS_VSCROLL | ES_MULTILINE | ES_READONLY,
            (MARGIN, top, INNER, bottom - 5 - top),
        ),
        // The progress.
        text(ID_STATUS, (MARGIN, rule + 14, INNER, status_height), String::new(), SS_NOPREFIX),
        item(
            ID_PROGRESS,
            Class::Named("msctls_progress32"),
            String::new(),
            PBS_MARQUEE,
            (MARGIN, progress_y, INNER, 10),
        ),
        // The result.
        text(ID_RESULT, result, String::new(), SS_NOPREFIX),
        item(
            ID_LONG_RESULT,
            Class::Edit,
            String::new(),
            WS_TABSTOP | WS_VSCROLL | ES_MULTILINE | ES_READONLY,
            result,
        ),
        button(ID_OPEN, (MARGIN, open_y, INNER, 10), own(setup::OPEN_NOW), BS_AUTOCHECKBOX),
        // The buttons; the terms' own at the left, away from the two that go on or end it.
        text(ID_RULE_BOTTOM, (0, bottom, WIDTH, 1), String::new(), SS_ETCHEDHORZ),
        button(ID_TERMS, (MARGIN, buttons_y, terms, 14), own(setup::TERMS), BS_PUSHBUTTON),
        button(
            IDOK,
            (BUTTONS_RIGHT - second - GAP - first, buttons_y, first, 14),
            own(setup::INSTALL),
            BS_DEFPUSHBUTTON,
        ),
        button(IDCANCEL, (BUTTONS_RIGHT - second, buttons_y, second, 14), own(setup::CANCEL), BS_PUSHBUTTON),
    ];
    Layout { height: buttons_y + 20, items }
}

impl Layout {
    /// The template Windows builds the window from.
    pub fn template(&self, title: &str) -> Vec<u32> {
        let mut t = Template::new(
            title,
            WS_POPUP | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | DS_MODALFRAME | DS_CENTER,
            WS_EX_APPWINDOW,
            (0, 0, WIDTH, self.height),
            POINTS,
            FACE,
        );
        for i in &self.items {
            t.item(Item {
                id: i.id,
                class: i.class,
                title: if i.id == ID_ICON { Title::Resource(1) } else { Title::Text(&i.text) },
                style: i.style,
                ex_style: i.ex_style,
                rect: i.rect,
            });
        }
        t.finish()
    }
}

#[cfg(test)]
mod tests;
