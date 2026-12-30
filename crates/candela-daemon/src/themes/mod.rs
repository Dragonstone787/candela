//! Colour themes for the website (docs/design/ui-plan.md, section 6;
//! docs/guide/appearance.md for users, docs/develop/themes.md for authors): the built-in and bundled themes, the user's own
//! in `themes/` beside the settings, importing themes from files and Open VSX, and
//! the appearance settings.
//!
//! The service downloads, unpacks, parses, checks and stores; the page only ever
//! gets themes Candela wrote itself, whose colours are `#rrggbbaa` values of known
//! keys ([`Theme::checked`]). Resolving a theme to the page's colour roles happens
//! in the page (`web/js/theme/engine.js`).
//!
//! - [`colour`]: colour values and the harvested palette.
//! - [`jsonc`], [`plist`] and [`package`]: reading theme files, `.tmTheme` files and
//!   `.vsix` packages from outside, with the limits of section 6.10.
//! - [`import`]: a file or package made into Candela themes.
//! - [`store`]: the themes there are, and the user's on disk; `bundled.rs` and
//!   `t3.rs` make the shipped VS Code and T3 Code themes.
//! - [`appearance`]: the settings (mode, a theme for light and dark, the accent).
//! - [`accent`]: the accent for the LEDs, and the lighting's main colour for the
//!   website's accent "My lighting".
//! - [`system`]: this PC's light or dark mode and accent colour.
//! - [`openvsx`]: searching and installing from open-vsx.org.
//! - [`api`]: the HTTP API (docs/develop/api/themes.md, "Themes and appearance").

pub mod accent;
pub mod api;
pub mod appearance;
mod bundled;
pub mod cli;
pub mod colour;
pub mod css;
pub mod import;
pub mod jsonc;
pub mod openvsx;
pub mod package;
pub mod plist;
pub mod store;
pub mod system;
mod t3;

use colour::Swatch;
use serde::de::{MapAccess, Visitor};
use serde::ser::SerializeMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::HashSet;
use std::sync::OnceLock;

/// The longest theme name, in characters (whole graphemes).
pub const MAX_NAME: usize = 48;
/// The longest custom CSS of a Candela-format theme, in characters.
pub const MAX_CSS: usize = 100_000;
/// The longest licence name.
pub const MAX_LICENCE: usize = 64;
/// The longest of a source's details.
pub const MAX_TEXT: usize = 200;
/// The longest copyright notice (a package's copyright lines together).
pub const MAX_COPYRIGHT: usize = 400;

/// Light or dark, as VS Code's `type` says.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Dark,
    Light,
    /// High contrast, dark.
    Hc,
    /// High contrast, light.
    HcLight,
}

impl Kind {
    /// Dark themes, high contrast dark among them.
    pub fn is_dark(self) -> bool {
        matches!(self, Kind::Dark | Kind::Hc)
    }

    /// VS Code's names: a theme file's `type` (`dark`, `light`, `hc`, `hcLight`,
    /// `hc-black`, `hc-light`) or a contribution's `uiTheme` (`vs`, `vs-dark`,
    /// `hc-black`, `hc-light`).
    pub fn from_vs_code(name: &str) -> Option<Kind> {
        match name.trim().to_ascii_lowercase().as_str() {
            "dark" | "vs-dark" => Some(Kind::Dark),
            "light" | "vs" => Some(Kind::Light),
            "hc" | "hc-black" | "hcdark" | "hc-dark" => Some(Kind::Hc),
            "hclight" | "hc-light" => Some(Kind::HcLight),
            _ => None,
        }
    }
}

/// Where an imported theme came from.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Source {
    /// The extension's publisher (Open VSX namespace).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub publisher: Option<String>,
    /// The extension's name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extension: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// Its page (https only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// The SHA-256 of the package or file, 64 lowercase hex digits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    /// The theme's file in the package, or the imported file's name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
}

/// The `candela` object of a Candela-format theme.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Extra {
    /// Custom CSS (section 6.11), at most [`MAX_CSS`] characters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub css: Option<String>,
}

/// A theme's colours: `#rrggbbaa` by key, in the order the theme gives them, which
/// is the order the page's engine harvests them in. A key given twice keeps its
/// first place and its last value, as in `JSON.parse`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Colors(pub Vec<(String, String)>);

impl Colors {
    pub fn get(&self, key: &str) -> Option<&str> {
        self.0.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
    }

    /// Sets `key`, in its place when it is there.
    pub fn set(&mut self, key: &str, value: String) {
        match self.0.iter_mut().find(|(k, _)| k == key) {
            Some(slot) => slot.1 = value,
            None => self.0.push((key.to_string(), value)),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.0.iter().map(|(k, v)| (k.as_str(), v.as_str()))
    }
}

impl Serialize for Colors {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut map = s.serialize_map(Some(self.0.len()))?;
        for (k, v) in &self.0 {
            map.serialize_entry(k, v)?;
        }
        map.end()
    }
}

impl<'de> Deserialize<'de> for Colors {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Colors;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("an object of colours")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Colors, A::Error> {
                let mut out = Colors::default();
                while let Some((k, v)) = map.next_entry::<String, String>()? {
                    if out.len() >= MAX_COLORS && out.get(&k).is_none() {
                        return Err(serde::de::Error::custom(format!("more than {MAX_COLORS} colours")));
                    }
                    out.set(&k, v);
                }
                Ok(out)
            }
        }
        d.deserialize_map(V)
    }
}

/// The most colours a theme may list (Candela keeps about 130 keys).
pub const MAX_COLORS: usize = 1_000;

/// A theme as Candela keeps it: a VS Code colour theme file (`name`, `type`,
/// `colors`) with where it came from, its harvested palette and, for a
/// Candela-format theme, a `candela` object. VS Code ignores the rest, so the file
/// still loads there. The id is the file's name.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Theme {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: Kind,
    /// The name a light theme and a dark theme that go together share ("Ocean"
    /// for Ocean Light and Ocean Dark), at most [`MAX_NAME`] characters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub family: Option<String>,
    /// The id of the theme of the other mode that goes with this one. The API
    /// serves a pair only when both themes name each other and one is light, the
    /// other dark (`paired` in `api.rs`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pair: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<Source>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub licence: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copyright: Option<String>,
    pub colors: Colors,
    /// The colours harvested from the whole theme when it was imported (token
    /// colours and keys Candela doesn't keep included). Empty for themes made from
    /// their colours alone: the page harvests those itself.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub palette: Vec<Swatch>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub candela: Option<Extra>,
}

/// A theme as written to a file: `$schema` first, so VS Code knows it.
#[derive(Serialize)]
pub struct ThemeFile<'a> {
    #[serde(rename = "$schema")]
    schema: &'static str,
    #[serde(flatten)]
    theme: &'a Theme,
}

impl<'a> ThemeFile<'a> {
    pub fn new(theme: &'a Theme) -> Self {
        Self { schema: "vscode://schemas/color-theme", theme }
    }
}

impl Theme {
    /// The theme checked against the schema, as Candela keeps and serves it:
    ///
    /// - a name of 1 to [`MAX_NAME`] characters, without control characters;
    /// - colours of known keys only, each a colour, written as `#rrggbbaa`
    ///   (other keys are left out: a newer Candela may know more);
    /// - at most [`colour::MAX_PALETTE`] palette colours, each opaque `#rrggbb`;
    /// - plain text of fixed lengths for the source, licence and copyright, and an
    ///   https address;
    /// - custom CSS of at most [`MAX_CSS`] characters that passes the text check;
    /// - a family name like the name (or none), and a pair that is a theme id.
    pub fn checked(self) -> Result<Theme, String> {
        let name = clean_text(&self.name, usize::MAX);
        if name.is_empty() {
            return Err("the theme has no name".into());
        }
        if graphemes(&name) > MAX_NAME {
            return Err(format!("the name is longer than {MAX_NAME} characters"));
        }
        let family = self.family.map(|f| clean_text(&f, usize::MAX)).filter(|f| !f.is_empty());
        if family.as_ref().is_some_and(|f| graphemes(f) > MAX_NAME) {
            return Err(format!("the family name is longer than {MAX_NAME} characters"));
        }
        let pair = self.pair.map(|p| p.trim().to_string()).filter(|p| !p.is_empty());
        if let Some(p) = &pair
            && !valid_id(p)
        {
            return Err(format!("pair: {:?} is not a theme id", short(p)));
        }
        let mut colors = Colors::default();
        for (k, v) in self.colors.iter() {
            if !known_key(k) {
                continue;
            }
            let c = colour::normalise(v).ok_or_else(|| format!("{k}: {:?} is not a colour", short(v)))?;
            colors.set(k, c);
        }
        if colors.is_empty() {
            return Err("the theme has no colours Candela uses".into());
        }
        if self.palette.len() > colour::MAX_PALETTE {
            return Err(format!("the palette has more than {} colours", colour::MAX_PALETTE));
        }
        let palette = self
            .palette
            .iter()
            .map(|s| {
                let c = colour::parse(&s.hex).ok_or_else(|| format!("palette: {:?} is not a colour", short(&s.hex)))?;
                Ok(Swatch { hex: colour::hex6(c), count: s.count.max(1), syntax: s.syntax })
            })
            .collect::<Result<Vec<_>, String>>()?;
        let text = |v: Option<String>, max: usize| v.map(|s| clean_text(&s, max)).filter(|s| !s.is_empty());
        let source = match self.source {
            None => None,
            Some(s) => {
                let url = text(s.url, MAX_TEXT);
                if let Some(u) = &url
                    && !safe_url(u)
                {
                    return Err("source: the address must be https".into());
                }
                let sha256 = text(s.sha256, 64);
                if let Some(h) = &sha256
                    && !(h.len() == 64 && h.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
                {
                    return Err("source: the SHA-256 must be 64 lowercase hex digits".into());
                }
                let s = Source {
                    publisher: text(s.publisher, MAX_TEXT),
                    extension: text(s.extension, MAX_TEXT),
                    version: text(s.version, MAX_TEXT),
                    url,
                    sha256,
                    file: text(s.file, MAX_TEXT),
                };
                (s != Source::default()).then_some(s)
            }
        };
        let candela = match self.candela {
            None => None,
            Some(e) => {
                let css = match e.css {
                    Some(css) if !css.trim().is_empty() => {
                        check_css(&css)?;
                        Some(css)
                    }
                    _ => None,
                };
                css.is_some().then_some(Extra { css })
            }
        };
        Ok(Theme {
            name,
            kind: self.kind,
            family,
            pair,
            source,
            licence: text(self.licence, MAX_LICENCE),
            copyright: text(self.copyright, MAX_COPYRIGHT),
            colors,
            palette,
            candela,
        })
    }
}

/// The service's check of custom CSS (section 6.11): its length, no NUL, nothing
/// that loads a file, and no `}` that closes nothing ([`css`]). Early feedback: the
/// page checks again after the browser parsed it, and applies only what passes.
pub fn check_css(text: &str) -> Result<(), String> {
    if text.chars().count() > MAX_CSS {
        return Err(format!("the custom CSS is longer than {MAX_CSS} characters"));
    }
    if text.contains('\0') {
        return Err("the custom CSS holds a NUL character".into());
    }
    if css::loads_remote_files(text) {
        return Err("the custom CSS loads files: remove @import, image-set(), src() and every url() that isn't data: or #id".into());
    }
    if let Some(at) = css::stray_brace(text) {
        let line = text[..at].matches('\n').count() + 1;
        return Err(format!("the custom CSS has a }} with no {{ before it, on line {line}"));
    }
    Ok(())
}

/// An https address without spaces, quotes or angle brackets, and no user name.
fn safe_url(u: &str) -> bool {
    let Some(rest) = u.strip_prefix("https://") else { return false };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    !host.is_empty() && !host.contains('@') && !u.chars().any(|c| c.is_whitespace() || c.is_control() || "\"'<>\\`".contains(c))
}

/// The colour keys a theme keeps (`keys.txt`, shared with the page's tests).
pub fn known_key(key: &str) -> bool {
    static KEYS: OnceLock<HashSet<&'static str>> = OnceLock::new();
    KEYS.get_or_init(|| {
        include_str!("keys.txt")
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .collect()
    })
    .contains(key)
}

/// The longest theme id: `^[a-z0-9][a-z0-9-]{0,47}$`.
pub const MAX_ID: usize = 48;

/// Ids no file may take: words the API uses, and names Windows keeps for devices.
const RESERVED: [&str; 28] = [
    "system", "default", "import", "openvsx", "safe", "new", "con", "prn", "aux", "nul", "com1", "com2", "com3",
    "com4", "com5", "com6", "com7", "com8", "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8",
    "lpt9",
];

/// Whether `id` is shaped like a theme id. Anything else is never looked up on disk.
pub fn valid_id(id: &str) -> bool {
    let b = id.as_bytes();
    !b.is_empty()
        && b.len() <= MAX_ID
        && (b[0].is_ascii_lowercase() || b[0].is_ascii_digit())
        && b.iter().all(|&c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
}

/// Whether `id` belongs to a built-in or bundled theme, or is a reserved word.
pub fn reserved(id: &str) -> bool {
    RESERVED.contains(&id) || store::builtin(id).is_some()
}

/// An id made from a name: lowercase letters and digits with `-` between words,
/// accents dropped; "theme" when nothing is left.
pub fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars().flat_map(fold) {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
        if out.len() >= MAX_ID {
            break;
        }
    }
    let out = out.trim_end_matches('-');
    if out.is_empty() { "theme".into() } else { out.to_string() }
}

/// Latin letters with accents as their plain letters, for ids.
fn fold(c: char) -> Vec<char> {
    let plain = match c {
        'à'..='å' | 'À'..='Å' => "a",
        'ç' | 'Ç' => "c",
        'è'..='ë' | 'È'..='Ë' => "e",
        'ì'..='ï' | 'Ì'..='Ï' => "i",
        'ñ' | 'Ñ' => "n",
        'ò'..='ö' | 'ø' | 'Ò'..='Ö' | 'Ø' => "o",
        'ù'..='ü' | 'Ù'..='Ü' => "u",
        'ý' | 'ÿ' | 'Ý' => "y",
        'ß' => "ss",
        'æ' | 'Æ' => "ae",
        'œ' | 'Œ' => "oe",
        _ => return vec![c],
    };
    plain.chars().collect()
}

/// Whether `c` continues the character before it on screen (a combining mark, a
/// variation selector, a skin tone, a joiner or an emoji tag), so a name is never
/// cut between them.
fn extends(c: char) -> bool {
    matches!(c as u32,
        0x0300..=0x036f | 0x1ab0..=0x1aff | 0x1dc0..=0x1dff | 0x20d0..=0x20ff | 0xfe20..=0xfe2f
        | 0xfe00..=0xfe0f | 0xe0100..=0xe01ef | 0x1f3fb..=0x1f3ff | 0x200d | 0xe0020..=0xe007f)
}

/// How many characters `s` shows, counting a character and what extends it once
/// (and one joined by U+200D with the one before).
pub fn graphemes(s: &str) -> usize {
    let mut n = 0;
    let mut joined = false;
    for c in s.chars() {
        if !extends(c) && !joined {
            n += 1;
        }
        joined = c == '\u{200d}';
    }
    n
}

/// `s` cut to `max` characters as [`graphemes`] counts them.
pub fn truncate(s: &str, max: usize) -> String {
    let mut n = 0;
    let mut joined = false;
    let mut end = s.len();
    for (i, c) in s.char_indices() {
        if !extends(c) && !joined {
            if n == max {
                end = i;
                break;
            }
            n += 1;
        }
        joined = c == '\u{200d}';
    }
    s[..end].to_string()
}

/// Text from outside, safe to show: control characters and the characters that
/// reorder text (bidirectional overrides) left out, runs of spaces made one, at
/// most `max` characters.
pub fn clean_text(s: &str, max: usize) -> String {
    let mut out = String::with_capacity(s.len().min(4 * max.min(4096)));
    let mut space = false;
    for c in s.chars() {
        let bidi = matches!(c, '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
        if c.is_whitespace() || c == '\u{2028}' || c == '\u{2029}' {
            space = !out.is_empty();
        } else if c.is_control() || bidi || c == '\u{feff}' {
            continue;
        } else {
            if space {
                out.push(' ');
                space = false;
            }
            out.push(c);
        }
    }
    if graphemes(&out) > max { truncate(&out, max).trim_end().to_string() } else { out }
}

fn short(s: &str) -> String {
    let mut out: String = s.chars().take(40).collect();
    if out.len() < s.len() {
        out.push('…');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn theme(colors: &[(&str, &str)]) -> Theme {
        Theme {
            name: "  My\u{202e} theme\t ".into(),
            kind: Kind::Dark,
            family: None,
            pair: None,
            source: None,
            licence: None,
            copyright: None,
            colors: Colors(colors.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()),
            palette: Vec::new(),
            candela: None,
        }
    }

    #[test]
    fn a_checked_theme_keeps_known_keys_as_rrggbbaa_only() {
        let t = theme(&[("editor.background", "#123"), ("made.up", "#fff"), ("candela.stage.grid", "#11223344")])
            .checked()
            .unwrap();
        assert_eq!(t.name, "My theme");
        assert_eq!(t.colors.0, [
            ("editor.background".to_string(), "#112233ff".to_string()),
            ("candela.stage.grid".to_string(), "#11223344".to_string()),
        ]);
        for bad in ["red", "url(x)", "#12", "expression(alert(1))", "</style>"] {
            let err = theme(&[("editor.background", bad)]).checked().unwrap_err();
            assert!(err.contains("is not a colour"), "{bad}: {err}");
        }
        assert!(theme(&[("made.up", "#fff")]).checked().unwrap_err().contains("no colours"));
        let mut long = theme(&[("editor.background", "#000")]);
        long.name = "x".repeat(49);
        assert!(long.checked().is_err());
        let mut bad_url = theme(&[("editor.background", "#000")]);
        bad_url.source = Some(Source { url: Some("javascript:alert(1)".into()), ..Source::default() });
        assert!(bad_url.checked().is_err());
        let mut css = theme(&[("editor.background", "#000")]);
        css.candela = Some(Extra { css: Some("a".repeat(MAX_CSS + 1)) });
        assert!(css.checked().unwrap_err().contains("longer than"));
    }

    #[test]
    fn a_family_and_a_pair_are_checked_like_a_name_and_an_id() {
        let with = |family: Option<&str>, pair: Option<&str>| {
            let mut t = theme(&[("editor.background", "#000")]);
            t.family = family.map(str::to_string);
            t.pair = pair.map(str::to_string);
            t.checked()
        };
        let t = with(Some(" Ocean\u{202e}  Deep "), Some(" t3-ocean-light ")).unwrap();
        assert_eq!((t.family.as_deref(), t.pair.as_deref()), (Some("Ocean Deep"), Some("t3-ocean-light")));
        let t = with(Some(" \t"), Some(" ")).unwrap();
        assert_eq!((t.family, t.pair), (None, None));
        assert!(with(Some(&"x".repeat(49)), None).unwrap_err().contains("family name is longer"));
        for bad in ["../x", "Ocean Light", "a.json", &"a".repeat(49)] {
            assert!(with(None, Some(bad)).unwrap_err().contains("is not a theme id"), "{bad}");
        }
        // Written after the type, read back the same.
        let mut t = with(Some("Ocean"), Some("t3-ocean-light")).unwrap();
        t.kind = Kind::Dark;
        let text = serde_json::to_string(&ThemeFile::new(&t)).unwrap();
        assert!(text.contains(r#""type":"dark","family":"Ocean","pair":"t3-ocean-light","colors""#), "{text}");
        assert_eq!(serde_json::from_str::<Theme>(&text).unwrap(), t);
    }

    #[test]
    fn custom_css_that_loads_files_or_leaves_its_layer_is_refused_with_why() {
        let with = |text: &str| {
            let mut t = theme(&[("editor.background", "#000")]);
            t.candela = Some(Extra { css: Some(text.into()) });
            t.checked()
        };
        // At the limit it is kept, one character more is not (characters, not bytes).
        let at_limit = "é".repeat(MAX_CSS);
        assert_eq!(with(&at_limit).unwrap().candela.unwrap().css.unwrap().chars().count(), MAX_CSS);
        assert!(with(&format!("{at_limit}é")).unwrap_err().contains("longer than 100000 characters"));
        assert!(with("a { color: red }\0").unwrap_err().contains("NUL"));
        for loads in ["@import url(x.css);", "a { background: url(https://example.com/x.png) }", "a { b: image-set(\"x\" 1x) }"] {
            assert!(with(loads).unwrap_err().contains("loads files"), "{loads}");
        }
        assert_eq!(with("a { color: red }\n}\n").unwrap_err(), "the custom CSS has a } with no { before it, on line 2");
        // Only blank: no CSS at all.
        assert_eq!(with("  \n").unwrap().candela, None);
        let kept = with("[data-part=\"nav\"] { background: var(--theme-background-image, none) url(#grain) }").unwrap();
        assert!(kept.candela.unwrap().css.unwrap().contains("url(#grain)"));
    }

    #[test]
    fn colours_keep_their_order_through_json() {
        let text = r##"{"name": "A", "type": "light", "colors": {"z.key": "#000", "editor.background": "#fff", "z.key": "#111"}}"##;
        let t: Theme = serde_json::from_str(text).unwrap();
        assert_eq!(t.colors.0[0], ("z.key".to_string(), "#111".to_string()));
        let out = serde_json::to_string(&ThemeFile::new(&t)).unwrap();
        assert!(out.starts_with(r##"{"$schema":"vscode://schemas/color-theme","name":"A","type":"light","colors":{"z.key""##), "{out}");
        assert!(serde_json::from_str::<Theme>(r#"{"name": "A", "type": "light", "colors": {"a": 1}}"#).is_err());
        assert!(serde_json::from_str::<Theme>(r#"{"name": "A", "type": "sepia", "colors": {}}"#).is_err());
    }

    #[test]
    fn ids_names_and_text() {
        assert!(valid_id("dracula") && valid_id("0-a") && valid_id(&"a".repeat(48)));
        for bad in ["", "-a", "A", "a_b", "a.json", "../a", &"a".repeat(49), "a b"] {
            assert!(!valid_id(bad), "{bad:?}");
        }
        assert!(reserved("candela-dark") && reserved("dracula") && reserved("con") && reserved("import"));
        assert!(!reserved("my-desk"));
        assert_eq!(slug("Rosé Pine Dawn"), "rose-pine-dawn");
        assert_eq!(slug("  GitHub — Light!! "), "github-light");
        assert_eq!(slug("日本"), "theme");
        assert_eq!(slug(&"ab ".repeat(40)).len(), 47);
        assert_eq!(graphemes("e\u{301}a"), 2);
        assert_eq!(graphemes("👩\u{200d}💻!"), 2);
        assert_eq!(truncate("e\u{301}ab", 1), "e\u{301}");
        assert_eq!(clean_text("a\u{0}b\u{202e}c \n\t d\u{7f}", 10), "abc d");
        assert_eq!(clean_text("abcdef", 3), "abc");
        assert_eq!(Kind::from_vs_code("vs"), Some(Kind::Light));
        assert_eq!(Kind::from_vs_code("hc-black"), Some(Kind::Hc));
        assert_eq!(Kind::from_vs_code("hcLight"), Some(Kind::HcLight));
        assert_eq!(Kind::from_vs_code("sepia"), None);
        assert!(known_key("editor.background") && known_key("candela.stage.tag6") && !known_key("editor.lineHighlightBackground"));
    }
}
