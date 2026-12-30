//! An in-memory dialog template (`DLGTEMPLATEEX` with its `DLGITEMTEMPLATEEX`
//! items), the layout Windows builds Setup's window from with
//! `DialogBoxIndirectParamW`. Building it here, rather than in a resource script,
//! keeps the layout next to the code that drives it, and lets the bytes be tested on
//! any platform.
//!
//! The format: a header (version 1, signature `0xFFFF`, styles, item count, position
//! and size in dialog units, menu, class, title and, with `DS_SETFONT`, the font),
//! then each item on a 4-byte boundary (styles, position and size, id, class, title,
//! and the size of extra data, here none). Strings are UTF-16 with a terminating
//! zero; a class or a title can instead be `0xFFFF` and a number: one of the
//! predefined window classes, or a resource such as the program's icon.

/// Window and control styles this module's users need (from the Windows headers).
pub mod style {
    pub const WS_POPUP: u32 = 0x8000_0000;
    pub const WS_CHILD: u32 = 0x4000_0000;
    pub const WS_VISIBLE: u32 = 0x1000_0000;
    pub const WS_CAPTION: u32 = 0x00C0_0000;
    pub const WS_SYSMENU: u32 = 0x0008_0000;
    pub const WS_TABSTOP: u32 = 0x0001_0000;
    pub const WS_MINIMIZEBOX: u32 = 0x0002_0000;
    pub const WS_VSCROLL: u32 = 0x0020_0000;
    pub const WS_EX_CLIENTEDGE: u32 = 0x0000_0200;
    pub const WS_EX_APPWINDOW: u32 = 0x0004_0000;
    pub const DS_SETFONT: u32 = 0x40;
    pub const DS_MODALFRAME: u32 = 0x80;
    pub const DS_CENTER: u32 = 0x0800;
    pub const BS_PUSHBUTTON: u32 = 0x0;
    pub const BS_DEFPUSHBUTTON: u32 = 0x1;
    pub const BS_AUTOCHECKBOX: u32 = 0x3;
    pub const ES_MULTILINE: u32 = 0x4;
    pub const ES_AUTOHSCROLL: u32 = 0x80;
    pub const ES_READONLY: u32 = 0x800;
    pub const SS_LEFT: u32 = 0x0;
    pub const SS_ICON: u32 = 0x3;
    pub const SS_ETCHEDHORZ: u32 = 0x10;
    pub const SS_NOPREFIX: u32 = 0x80;
    pub const PBS_MARQUEE: u32 = 0x08;
}

/// A control's window class.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    Button,
    Edit,
    Static,
    /// A registered class by name, such as `msctls_progress32`.
    Named(&'static str),
}

/// A control's text, or a resource (the icon of a `SS_ICON` static).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Title<'a> {
    Text(&'a str),
    Resource(u16),
}

/// One control: position and size in dialog units.
#[derive(Clone, Copy, Debug)]
pub struct Item<'a> {
    pub id: u16,
    pub class: Class,
    pub title: Title<'a>,
    pub style: u32,
    pub ex_style: u32,
    pub rect: (i16, i16, i16, i16),
}

/// A dialog template being built.
pub struct Template {
    words: Vec<u16>,
    /// Where the item count is.
    count_at: usize,
    count: u16,
}

impl Template {
    /// The header: `title` on the caption, the font (`points`, `face`), and the
    /// dialog's position and size in dialog units.
    pub fn new(title: &str, style: u32, ex_style: u32, rect: (i16, i16, i16, i16), points: u16, face: &str) -> Self {
        let mut t = Self {
            words: Vec::new(),
            count_at: 0,
            count: 0,
        };
        t.word(1); // dlgVer
        t.word(0xFFFF); // signature
        t.dword(0); // helpID
        t.dword(ex_style);
        t.dword(style | style::DS_SETFONT);
        t.count_at = t.words.len();
        t.word(0); // cDlgItems, filled in by `item`
        t.rect(rect);
        t.word(0); // no menu
        t.word(0); // the standard dialog class
        t.text(title);
        t.word(points);
        t.word(400); // weight
        t.word(0x0100); // italic = 0, charset = DEFAULT_CHARSET (1)
        t.text(face);
        t
    }

    /// Adds a control.
    pub fn item(&mut self, item: Item<'_>) -> &mut Self {
        self.align();
        self.dword(0); // helpID
        self.dword(item.ex_style);
        self.dword(item.style);
        self.rect(item.rect);
        self.dword(u32::from(item.id));
        match item.class {
            Class::Button => self.ordinal(0x0080),
            Class::Edit => self.ordinal(0x0081),
            Class::Static => self.ordinal(0x0082),
            Class::Named(name) => self.text(name),
        }
        match item.title {
            Title::Text(text) => self.text(text),
            Title::Resource(id) => self.ordinal(id),
        }
        self.word(0); // no extra data
        self.count += 1;
        self.words[self.count_at] = self.count;
        self
    }

    /// The template in memory as Windows wants it: aligned to 4 bytes.
    pub fn finish(mut self) -> Vec<u32> {
        self.align();
        self.words
            .chunks(2)
            .map(|pair| u32::from(pair[0]) | (u32::from(pair.get(1).copied().unwrap_or(0)) << 16))
            .collect()
    }

    fn word(&mut self, w: u16) {
        self.words.push(w);
    }

    fn dword(&mut self, d: u32) {
        self.words.push(d as u16);
        self.words.push((d >> 16) as u16);
    }

    fn rect(&mut self, (x, y, cx, cy): (i16, i16, i16, i16)) {
        for v in [x, y, cx, cy] {
            self.word(v as u16);
        }
    }

    fn ordinal(&mut self, id: u16) {
        self.word(0xFFFF);
        self.word(id);
    }

    fn text(&mut self, s: &str) {
        self.words.extend(s.encode_utf16());
        self.word(0);
    }

    /// Pads to the next 4-byte boundary (the start is aligned).
    fn align(&mut self) {
        if self.words.len() % 2 == 1 {
            self.word(0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::style::*;
    use super::*;

    fn bytes(t: Template) -> Vec<u8> {
        t.finish().iter().flat_map(|d| d.to_le_bytes()).collect()
    }

    fn u16_at(b: &[u8], at: usize) -> u16 {
        u16::from_le_bytes([b[at], b[at + 1]])
    }

    fn u32_at(b: &[u8], at: usize) -> u32 {
        u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
    }

    fn utf16(s: &str) -> Vec<u8> {
        s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
    }

    #[test]
    fn the_header_is_a_dlgtemplateex_with_its_font() {
        let t = Template::new("Setup", WS_POPUP | WS_CAPTION, 0, (0, 0, 300, 188), 9, "Segoe UI");
        let b = bytes(t);
        assert_eq!(u16_at(&b, 0), 1, "dlgVer");
        assert_eq!(u16_at(&b, 2), 0xFFFF, "signature");
        assert_eq!(u32_at(&b, 12), WS_POPUP | WS_CAPTION | DS_SETFONT, "style, with the font");
        assert_eq!(u16_at(&b, 16), 0, "no items yet");
        assert_eq!((u16_at(&b, 22), u16_at(&b, 24)), (300, 188), "size");
        assert_eq!((u16_at(&b, 26), u16_at(&b, 28)), (0, 0), "no menu, standard class");
        let title = utf16("Setup");
        assert_eq!(&b[30..30 + title.len()], &title[..]);
        let font = 30 + title.len();
        assert_eq!(u16_at(&b, font), 9, "points");
        assert_eq!(u16_at(&b, font + 2), 400, "weight");
        let face = utf16("Segoe UI");
        assert_eq!(&b[font + 6..font + 6 + face.len()], &face[..]);
        assert_eq!(b.len() % 4, 0);
    }

    #[test]
    fn items_are_aligned_and_counted() {
        let mut t = Template::new("S", 0, 0, (0, 0, 10, 10), 9, "Segoe UI");
        t.item(Item {
            id: 1,
            class: Class::Button,
            title: Title::Text("OK"),
            style: WS_CHILD | BS_DEFPUSHBUTTON,
            ex_style: 0,
            rect: (1, 2, 3, 4),
        });
        t.item(Item {
            id: 7,
            class: Class::Static,
            title: Title::Resource(1),
            style: WS_CHILD | SS_ICON,
            ex_style: 0,
            rect: (5, 6, 7, 8),
        });
        t.item(Item {
            id: 9,
            class: Class::Named("msctls_progress32"),
            title: Title::Text(""),
            style: WS_CHILD | PBS_MARQUEE,
            ex_style: 0,
            rect: (0, 0, 1, 1),
        });
        let b = bytes(t);
        assert_eq!(u16_at(&b, 16), 3, "three items");
        // The header: 30 bytes, "S" (4), the font (6 + "Segoe UI" 18): 58, padded to 60.
        let first = 60;
        assert_eq!(u32_at(&b, first + 8), WS_CHILD | BS_DEFPUSHBUTTON);
        assert_eq!(u16_at(&b, first + 12), 1, "x");
        assert_eq!(u32_at(&b, first + 20), 1, "id");
        assert_eq!((u16_at(&b, first + 24), u16_at(&b, first + 26)), (0xFFFF, 0x0080), "Button");
        assert_eq!(&b[first + 28..first + 34], &utf16("OK")[..]);
        assert_eq!(u16_at(&b, first + 34), 0, "no extra data");
        // 36 bytes: the next item starts right after, on a 4-byte boundary.
        let second = first + 36;
        assert_eq!(u32_at(&b, second + 20), 7);
        assert_eq!((u16_at(&b, second + 24), u16_at(&b, second + 26)), (0xFFFF, 0x0082), "Static");
        assert_eq!((u16_at(&b, second + 28), u16_at(&b, second + 30)), (0xFFFF, 1), "icon resource 1");
        // 34 bytes, padded to 36.
        let third = second + 36;
        assert_eq!(third % 4, 0);
        assert_eq!(u32_at(&b, third + 20), 9);
        let class = utf16("msctls_progress32");
        assert_eq!(&b[third + 24..third + 24 + class.len()], &class[..]);
        assert_eq!(b.len() % 4, 0);
    }
}
