//! T3 Code's colour themes (docs/design/ui-plan.md, section 6.7): T3 Code, T3
//! Chat, Grove, Ocean, Ember and Iris, each light and dark, as Candela theme files
//! in `t3/`. MIT, © 2026 T3 Tools Inc.; the licence is in THIRD-PARTY-NOTICES.md.
//!
//! The files are made from T3 Code's own palette file by
//! `scripts/bundle-t3-themes.sh`: it downloads the files pinned here ([`PINNED`],
//! at [`COMMIT`]) from GitHub, checks each against its SHA-256 and runs
//! [`tests::bless`], which reads the palette file as data, converts it with the
//! mapping below and writes the theme files. Nothing is edited by hand.
//!
//! - **Reading.** The palette file is TypeScript; only the objects of the themes
//!   and the list of T3 Code's colour roles (`THEME_COLOR_ROLES`) are read, with a
//!   strict reader of the few shapes they use (strings, `true`/`false`, objects and
//!   lists). Anything else in them stops the conversion, as does a role missing
//!   from a theme or one it has twice. Nothing in the file is run.
//! - **Colours.** `#rrggbb` as written. `oklch(L C h)` as browsers show it on an
//!   sRGB screen ([`colour::from_oklch`]): OKLab to linear sRGB, each channel
//!   clipped to 0..1 as the browsers do with a colour outside sRGB, the sRGB curve,
//!   rounded to 8 bits. Headless Chromium 141 paints 300 of the 310 colours the
//!   same; the other ten lie within 0.02 of a rounding step and come out one step
//!   (of 255) apart in one channel, from Chromium's single-precision arithmetic.
//! - **Roles** ([`ROLES`]). Each of Candela's roles that T3 Code has a colour for
//!   is written as Candela's own key (`candela.*`) with T3 Code's colour as it is,
//!   and the VS Code keys Candela writes for that role ([`VS_CODE`], as `workbench`
//!   in `web/js/theme/engine.js` writes them), so the file also loads in VS Code.
//!   The roles T3 Code has no colour for are left out, and the page derives them
//!   as it does for any VS Code theme: status OK, chart series and grid, tracks,
//!   the stages, zone tags, device drawings, LEDs, the dashboard's tiles, and the
//!   tints and layers made from other roles.
//! - **Palette.** All of the theme's colours, in the order of T3 Code's roles,
//!   harvested as an import harvests a VS Code theme's ([`colour::harvest`]).
//! - **Names.** Ids `t3-…`, names "Ocean Light" and "Ocean Dark", the family
//!   "Ocean" (T3 Code's own label) and each theme naming the other as its pair.
//!   The palette file's `sidebarArtwork` (a picture in T3 Code's side bar) isn't
//!   used.

#[cfg(test)]
use super::colour;

/// Each T3 Code theme's id and file, in the order the gallery shows them: T3
/// Code's own first, then T3 Code's built-in themes in its order.
pub const FILES: [(&str, &str); 12] = [
    ("t3-code-light", include_str!("t3/t3-code-light.json")),
    ("t3-code-dark", include_str!("t3/t3-code-dark.json")),
    ("t3-chat-light", include_str!("t3/t3-chat-light.json")),
    ("t3-chat-dark", include_str!("t3/t3-chat-dark.json")),
    ("t3-grove-light", include_str!("t3/t3-grove-light.json")),
    ("t3-grove-dark", include_str!("t3/t3-grove-dark.json")),
    ("t3-ocean-light", include_str!("t3/t3-ocean-light.json")),
    ("t3-ocean-dark", include_str!("t3/t3-ocean-dark.json")),
    ("t3-ember-light", include_str!("t3/t3-ember-light.json")),
    ("t3-ember-dark", include_str!("t3/t3-ember-dark.json")),
    ("t3-iris-light", include_str!("t3/t3-iris-light.json")),
    ("t3-iris-dark", include_str!("t3/t3-iris-dark.json")),
];

/// The commit of T3 Code the themes are made from.
#[cfg(test)]
pub const COMMIT: &str = "7f400a70bd29b430b6170047a4bbbb67192d9293";

/// A file of T3 Code read at [`COMMIT`], and its SHA-256.
#[cfg(test)]
pub struct Pinned {
    pub path: &'static str,
    pub sha256: &'static str,
}

/// The files read: the licence and the palette file. Also read by
/// `scripts/bundle-t3-themes.sh` (one line each, as written here).
#[cfg(test)]
pub const PINNED: [Pinned; 2] = [
    Pinned { path: "LICENSE", sha256: "935d8f2af0c703f9c39517ee57cc4930b19d02d533be930b63f0e82f93614b43" },
    Pinned { path: "packages/shared/src/themePalettes.ts", sha256: "853e4b681ef024f949a8294df13e90b4009e1ce048b5c96d698b4f551bd7309d" },
];

/// The palette file: its place in [`PINNED`].
#[cfg(test)]
const PALETTE_FILE: usize = 1;

/// Each theme: its id, its family (T3 Code's label of the theme), whether it is
/// the dark one, and the palette file's constant holding its colours: an object of
/// colours, or a theme whose `colors` are of its `appearance` and whose `variants`
/// hold the other mode's.
#[cfg(test)]
const THEMES: [(&str, &str, bool, &str); 12] = [
    ("t3-code-light", "T3 Code", false, "T3_CODE_LIGHT_THEME_COLORS"),
    ("t3-code-dark", "T3 Code", true, "T3_CODE_DARK_THEME_COLORS"),
    ("t3-chat-light", "T3 Chat", false, "T3_CHAT_THEME"),
    ("t3-chat-dark", "T3 Chat", true, "T3_CHAT_THEME"),
    ("t3-grove-light", "Grove", false, "GROVE_THEME"),
    ("t3-grove-dark", "Grove", true, "GROVE_THEME"),
    ("t3-ocean-light", "Ocean", false, "OCEAN_THEME"),
    ("t3-ocean-dark", "Ocean", true, "OCEAN_THEME"),
    ("t3-ember-light", "Ember", false, "EMBER_THEME"),
    ("t3-ember-dark", "Ember", true, "EMBER_THEME"),
    ("t3-iris-light", "Iris", false, "IRIS_THEME"),
    ("t3-iris-dark", "Iris", true, "IRIS_THEME"),
];

/// Candela's role, its own key, and the T3 Code role meaning the same thing
/// (T3 Code's `apps/web/src/index.css` says what each of its roles colours).
#[cfg(test)]
pub const ROLES: [(&str, &str, &str); 18] = [
    // The page; the navigation pane (T3 Code's side bar).
    ("canvas", "candela.canvas", "canvas"),
    ("nav", "candela.nav.background", "sidebar"),
    // Cards and panes (T3 Code's cards); inputs and wells (its message box, the
    // surface its placeholder text is made for); selected rows and the chosen
    // segment (the fill of the item highlighted in its menus and lists).
    ("surface-1", "candela.surface1", "surface"),
    ("surface-2", "candela.surface2", "surfaceRaised"),
    ("surface-3", "candela.surface3", "accentSurface"),
    // Menus and popovers.
    ("popover", "candela.popover.background", "surfaceOverlay"),
    // The hover fill: the same colour, which T3 Code's ghost buttons, menu items
    // and toggles show on hover.
    ("hover", "candela.hover", "accentSurface"),
    ("text", "candela.text", "text"),
    ("text-2", "candela.text2", "mutedForeground"),
    ("text-3", "candela.text3", "placeholder"),
    // Dividers and borders; input borders.
    ("line", "candela.line", "border"),
    ("line-strong", "candela.lineStrong", "input"),
    ("focus", "candela.focus", "focus"),
    // Primary buttons, switches and sliders: T3 Code's action colour, which its
    // solid controls share ("primary"); its accent drives focus and selection.
    ("accent", "candela.accent", "messageAction"),
    ("on-accent", "candela.accent.foreground", "messageActionForeground"),
    // Links and text in the accent's hue: T3 Code's readable accent text (its
    // update badges; its links are a fixed blue).
    ("accent-text", "candela.accent.text", "updateForeground"),
    // Warnings and problems: the readable text colours, not the fills.
    ("warn", "candela.status.warn", "warningForeground"),
    ("bad", "candela.status.bad", "errorForeground"),
];

/// The VS Code keys Candela writes for each role (`workbench` in engine.js, for a
/// theme whose cards aren't its editor).
#[cfg(test)]
pub const VS_CODE: [(&str, &[&str]); 18] = [
    ("canvas", &["editor.background", "tab.activeBackground", "panel.background", "terminal.background"]),
    (
        "nav",
        &[
            "sideBar.background",
            "activityBar.background",
            "titleBar.activeBackground",
            "statusBar.background",
            "editorGroupHeader.tabsBackground",
            "tab.inactiveBackground",
        ],
    ),
    ("surface-1", &["editorWidget.background"]),
    ("surface-2", &["input.background", "dropdown.background"]),
    ("surface-3", &["list.inactiveSelectionBackground", "list.activeSelectionBackground"]),
    ("popover", &["menu.background", "quickInput.background"]),
    ("hover", &["list.hoverBackground"]),
    ("text", &["editor.foreground", "foreground", "list.activeSelectionForeground", "charts.foreground"]),
    ("text-2", &["descriptionForeground"]),
    ("text-3", &["disabledForeground", "input.placeholderForeground"]),
    ("line", &["panel.border", "sideBar.border", "editorGroup.border", "widget.border"]),
    ("line-strong", &["input.border", "dropdown.border"]),
    ("focus", &["focusBorder"]),
    ("accent", &["button.background", "activityBarBadge.background", "progressBar.background"]),
    ("on-accent", &["button.foreground", "activityBarBadge.foreground"]),
    ("accent-text", &["textLink.foreground", "textLink.activeForeground", "list.highlightForeground"]),
    ("warn", &["editorWarning.foreground", "list.warningForeground"]),
    ("bad", &["errorForeground", "editorError.foreground", "list.errorForeground"]),
];

/// Reading the palette file: the value a constant is set to, strictly.
#[cfg(test)]
mod reader {
    /// A value of the palette file: a string, `true` or `false`, a list or an
    /// object (its keys in order).
    #[derive(Clone, Debug, PartialEq)]
    pub enum Value {
        Str(String),
        Bool(bool),
        List(Vec<Value>),
        Object(Vec<(String, Value)>),
    }

    impl Value {
        pub fn object(&self) -> Option<&[(String, Value)]> {
            if let Value::Object(o) = self { Some(o) } else { None }
        }

        pub fn str(&self) -> Option<&str> {
            if let Value::Str(s) = self { Some(s) } else { None }
        }

        /// The value of `key`, when this is an object that has it.
        pub fn get(&self, key: &str) -> Option<&Value> {
            self.object()?.iter().find(|(k, _)| k == key).map(|(_, v)| v)
        }
    }

    /// The deepest a value nests.
    const MAX_DEPTH: usize = 4;
    /// The longest string.
    const MAX_STRING: usize = 200;

    struct Reader<'a> {
        text: &'a str,
        at: usize,
    }

    impl Reader<'_> {
        fn error(&self, what: &str) -> String {
            let line = self.text[..self.at].matches('\n').count() + 1;
            format!("line {line}: {what}")
        }

        fn skip_space(&mut self) {
            let rest = &self.text[self.at..];
            self.at += rest.len() - rest.trim_start_matches([' ', '\t', '\r', '\n']).len();
        }

        fn peek(&mut self) -> Option<u8> {
            self.skip_space();
            self.text.as_bytes().get(self.at).copied()
        }

        fn eat(&mut self, token: &str) -> Result<(), String> {
            self.skip_space();
            if self.text[self.at..].starts_with(token) {
                self.at += token.len();
                Ok(())
            } else {
                Err(self.error(&format!("expected {token:?}")))
            }
        }

        fn word(&mut self) -> Result<&str, String> {
            self.skip_space();
            let rest = &self.text[self.at..];
            let len = rest.bytes().take_while(|b| b.is_ascii_alphanumeric() || *b == b'_').count();
            if len == 0 || rest.as_bytes()[0].is_ascii_digit() {
                return Err(self.error("expected a name"));
            }
            self.at += len;
            Ok(&rest[..len])
        }

        fn string(&mut self) -> Result<String, String> {
            self.eat("\"")?;
            let rest = &self.text[self.at..];
            let end = rest.find('"').ok_or_else(|| self.error("a string that doesn't end"))?;
            let s = &rest[..end];
            if s.len() > MAX_STRING || s.chars().any(|c| c == '\\' || c.is_control()) {
                return Err(self.error("a string this reader doesn't take"));
            }
            self.at += end + 1;
            Ok(s.to_string())
        }

        fn value(&mut self, depth: usize) -> Result<Value, String> {
            if depth > MAX_DEPTH {
                return Err(self.error("nested too deep"));
            }
            match self.peek() {
                Some(b'"') => self.string().map(Value::Str),
                Some(b'{') => {
                    self.eat("{")?;
                    let mut out: Vec<(String, Value)> = Vec::new();
                    while self.peek() != Some(b'}') {
                        let key = self.word()?.to_string();
                        if out.iter().any(|(k, _)| *k == key) {
                            return Err(self.error(&format!("{key} given twice")));
                        }
                        self.eat(":")?;
                        let v = self.value(depth + 1)?;
                        out.push((key, v));
                        if self.peek() != Some(b'}') {
                            self.eat(",")?;
                        }
                    }
                    self.eat("}")?;
                    Ok(Value::Object(out))
                }
                Some(b'[') => {
                    self.eat("[")?;
                    let mut out = Vec::new();
                    while self.peek() != Some(b']') {
                        out.push(self.value(depth + 1)?);
                        if self.peek() != Some(b']') {
                            self.eat(",")?;
                        }
                    }
                    self.eat("]")?;
                    Ok(Value::List(out))
                }
                _ => {
                    let start = self.at;
                    let word = self.word().map(str::to_string);
                    match word.as_deref() {
                        Ok("true") => Ok(Value::Bool(true)),
                        Ok("false") => Ok(Value::Bool(false)),
                        _ => {
                            self.at = start;
                            Err(self.error("a value this reader doesn't take"))
                        }
                    }
                }
            }
        }
    }

    /// The value of `export const NAME` (with its type or `as const`), which must
    /// be in the file once.
    pub fn constant(text: &str, name: &str) -> Result<Value, String> {
        let head = format!("export const {name}");
        let starts: Vec<usize> = text
            .match_indices(&head)
            .map(|(at, _)| at)
            .filter(|&at| at == 0 || text.as_bytes()[at - 1] == b'\n')
            .filter(|&at| matches!(text.as_bytes().get(at + head.len()), Some(b':' | b' ')))
            .collect();
        let [start] = starts[..] else {
            return Err(format!("{name} is in the file {} times, not once", starts.len()));
        };
        let mut r = Reader { text, at: start + head.len() };
        if r.peek() == Some(b':') {
            r.eat(":")?;
            r.word()?;
        }
        r.eat("=")?;
        let value = r.value(0)?;
        if r.peek() == Some(b'a') {
            r.eat("as")?;
            r.eat("const")?;
        }
        r.eat(";")?;
        Ok(value)
    }
}

/// A colour of the palette file as `#rrggbb`: `#rrggbb` itself, or
/// `oklch(L C h)` with plain numbers, converted as browsers show it.
#[cfg(test)]
pub fn colour_of(value: &str) -> Result<String, String> {
    if let Some(hex) = value.strip_prefix('#')
        && hex.len() == 6
        && hex.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Ok(format!("#{}", hex.to_ascii_lowercase()));
    }
    let parts: Option<Vec<f64>> = value
        .strip_prefix("oklch(")
        .and_then(|v| v.strip_suffix(')'))
        .and_then(|inner| inner.split(' ').map(|p| p.parse::<f64>().ok().filter(|n| n.is_finite() && *n >= 0.0)).collect());
    match parts.as_deref() {
        Some(&[l, c, h]) if l <= 1.0 && h <= 360.0 => Ok(colour::hex6(colour::from_oklch(l, c, h))),
        _ => Err(format!("{value:?} is not a colour this converter takes")),
    }
}

/// The themes made from the palette file's text: each id and its theme, in the
/// order of [`FILES`]. `sha256` is the file's; `copyright` the licence's line.
#[cfg(test)]
pub fn convert(text: &str, sha256: &str, copyright: &str) -> Result<Vec<(String, super::Theme)>, String> {
    use super::{Colors, Kind, Source, Theme};
    use reader::Value;
    let roles: Vec<String> = match reader::constant(text, "THEME_COLOR_ROLES")? {
        Value::List(list) => list.iter().map(|v| v.str().map(str::to_string)).collect::<Option<_>>(),
        _ => None,
    }
    .ok_or("THEME_COLOR_ROLES is not a list of names")?;
    for (_, _, t3) in ROLES {
        if !roles.iter().any(|r| r == t3) {
            return Err(format!("T3 Code has no role {t3} any more"));
        }
    }
    let mut out = Vec::new();
    for (id, family, dark, constant) in THEMES {
        let value = reader::constant(text, constant)?;
        let mode = if dark { "dark" } else { "light" };
        let colours = if constant.ends_with("_COLORS") {
            &value
        } else {
            const READ: [&str; 6] = ["id", "label", "appearance", "colors", "variants", "sidebarArtwork"];
            let object = value.object().ok_or_else(|| format!("{constant} is not an object"))?;
            if let Some((k, _)) = object.iter().find(|(k, _)| !READ.contains(&k.as_str())) {
                return Err(format!("{constant} has {k}, which this converter doesn't read yet"));
            }
            if value.get("label").and_then(Value::str) != Some(family) {
                return Err(format!("{constant} is not labelled {family:?}"));
            }
            match value.get("appearance").and_then(Value::str) {
                Some(a) if a == mode => value.get("colors"),
                Some(_) => value.get("variants").and_then(|v| v.get(mode)),
                None => None,
            }
            .ok_or_else(|| format!("{constant} has no {mode} colours"))?
        };
        let given = colours.object().ok_or_else(|| format!("{id}: the colours are not an object"))?;
        if let Some((k, _)) = given.iter().find(|(k, _)| !roles.contains(k)) {
            return Err(format!("{id}: {k} is not one of T3 Code's roles"));
        }
        let mut hex: Vec<(&str, String)> = Vec::new();
        for role in &roles {
            let v = colours.get(role).and_then(Value::str).ok_or_else(|| format!("{id}: no colour for {role}"))?;
            hex.push((role, colour_of(v).map_err(|e| format!("{id}: {role}: {e}"))?));
        }
        let of = |t3: &str| hex.iter().find(|(r, _)| *r == t3).map(|(_, h)| h.clone()).expect("every role was read");
        let of_role = |role: &str| ROLES.iter().find(|(r, ..)| *r == role).map(|(_, _, t3)| of(t3)).expect("every role is mapped");
        let mut colors = Colors::default();
        for (role, keys) in VS_CODE {
            for key in keys {
                colors.set(key, of_role(role));
            }
        }
        for (_, key, t3) in ROLES {
            colors.set(key, of(t3));
        }
        let palette = colour::harvest(hex.iter().map(|(_, h)| colour::Use { value: h, syntax: false }));
        let other = THEMES.iter().find(|t| t.1 == family && t.2 != dark).map(|t| t.0).ok_or("a theme without its pair")?;
        let theme = Theme {
            name: format!("{family} {}", if dark { "Dark" } else { "Light" }),
            kind: if dark { Kind::Dark } else { Kind::Light },
            family: Some(family.to_string()),
            pair: Some(other.to_string()),
            source: Some(Source {
                publisher: Some("pingdotgg".into()),
                extension: Some("t3code".into()),
                version: Some(COMMIT.into()),
                url: Some(format!("https://github.com/pingdotgg/t3code/blob/{COMMIT}/{}", PINNED[PALETTE_FILE].path)),
                sha256: Some(sha256.into()),
                file: Some(PINNED[PALETTE_FILE].path.into()),
            }),
            licence: Some("MIT".into()),
            copyright: Some(copyright.into()),
            colors,
            palette,
            candela: None,
        };
        out.push((id.to_string(), theme.checked().map_err(|e| format!("{id}: {e}"))?));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::themes::{Kind, Theme, ThemeFile, known_key};

    #[test]
    fn every_t3_theme_reads_as_it_was_written_with_t3_codes_colours_for_every_role_it_has() {
        for ((id, text), (tid, family, dark, _)) in FILES.iter().zip(THEMES.iter()) {
            assert_eq!(id, tid);
            let theme: Theme = serde_json::from_str(text).unwrap_or_else(|e| panic!("{id}: {e}"));
            assert_eq!(theme.family.as_deref(), Some(*family), "{id}");
            assert_eq!(theme.kind, if *dark { Kind::Dark } else { Kind::Light }, "{id}");
            let pair = theme.pair.as_deref().unwrap();
            let other: Theme = serde_json::from_str(FILES.iter().find(|(i, _)| *i == pair).unwrap().1).unwrap();
            assert_eq!((other.pair.as_deref(), other.family.as_deref()), (Some(*id), Some(*family)), "{id}");
            assert_eq!(theme.licence.as_deref(), Some("MIT"), "{id}");
            assert_eq!(theme.copyright.as_deref(), Some("Copyright (c) 2026 T3 Tools Inc."), "{id}");
            let src = theme.source.as_ref().unwrap();
            assert_eq!((src.version.as_deref(), src.sha256.as_deref()), (Some(COMMIT), Some(PINNED[PALETTE_FILE].sha256)), "{id}");
            // Each role T3 Code has: Candela's own key, and the VS Code keys Candela
            // writes for it, all the same colour.
            for (role, key, _) in ROLES {
                let c = theme.colors.get(key).unwrap_or_else(|| panic!("{id}: no {key}"));
                let (_, keys) = VS_CODE.iter().find(|(r, _)| *r == role).unwrap();
                for k in *keys {
                    assert_eq!(theme.colors.get(k), Some(c), "{id}: {k}");
                }
            }
            assert_eq!(theme.colors.len(), ROLES.len() + VS_CODE.iter().map(|(_, k)| k.len()).sum::<usize>(), "{id}");
            assert!(!theme.palette.is_empty() && theme.palette.iter().all(|s| !s.syntax), "{id}");
            // Written by the converter: checking it again changes nothing.
            let again = serde_json::to_string_pretty(&ThemeFile::new(&theme.clone().checked().unwrap())).unwrap();
            assert_eq!(format!("{again}\n"), *text, "{id}");
        }
    }

    #[test]
    fn the_mapping_names_candelas_roles_and_keys_once_each() {
        let roles: Vec<&str> = ROLES.iter().map(|r| r.0).collect();
        let vs: Vec<&str> = VS_CODE.iter().map(|r| r.0).collect();
        assert_eq!(roles, vs, "both tables list the same roles in the same order");
        let mut keys: Vec<&str> = ROLES.iter().map(|r| r.1).chain(VS_CODE.iter().flat_map(|(_, k)| k.iter().copied())).collect();
        for k in &keys {
            assert!(known_key(k), "{k} is not a key Candela keeps");
        }
        let n = keys.len();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), n, "a key is written twice");
    }

    /// A palette file in the shapes of T3 Code's, with only the roles the mapping
    /// reads and one more.
    fn fixture(chat: &str) -> String {
        let roles: Vec<&str> = ROLES.iter().map(|r| r.2).chain(["sidebarRowHover"]).collect::<std::collections::BTreeSet<_>>().into_iter().collect();
        let list: String = roles.iter().map(|r| format!("  \"{r}\",\n")).collect();
        let colours = |value: &str, indent: &str| -> String { roles.iter().map(|r| format!("{indent}{r}: \"{value}\",\n")).collect() };
        let mut text = format!("export const THEME_COLOR_ROLES = [\n{list}] as const;\n\n");
        text += &format!("export const T3_CODE_LIGHT_THEME_COLORS: ThemeColors = {{\n{}}};\n\n", colours("#FCFCFC", "  "));
        text += &format!("export const T3_CODE_DARK_THEME_COLORS: ThemeColors = {{\n{}}};\n\n", colours("#0a0a0a", "  "));
        for (constant, label) in [("T3_CHAT_THEME", "T3 Chat"), ("GROVE_THEME", "Grove"), ("OCEAN_THEME", "Ocean"), ("EMBER_THEME", "Ember"), ("IRIS_THEME", "Iris")] {
            let light = if constant == "T3_CHAT_THEME" { chat } else { "oklch(1 0 0)" };
            text += &format!(
                "export const {constant}: ThemeDefinition = {{\n  id: \"x\",\n  label: \"{label}\",\n  appearance: \"light\",\n  colors: {{\n{}  }},\n  variants: {{\n    dark: {{\n{}    }},\n  }},\n  sidebarArtwork: true,\n}};\n\n",
                colours(light, "    "),
                colours("oklch(0.22813 0.020366 307.469)", "      ")
            );
        }
        text
    }

    #[test]
    fn the_converter_reads_t3_codes_shapes_and_nothing_else() {
        let out = convert(&fixture("oklch(0.915 0.11 85)"), &"a".repeat(64), "Copyright (c) 2026 T3 Tools Inc.").unwrap();
        let ids: Vec<&str> = out.iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(ids, FILES.map(|f| f.0));
        let (_, chat) = &out[2];
        assert_eq!((chat.name.as_str(), chat.family.as_deref(), chat.pair.as_deref()), ("T3 Chat Light", Some("T3 Chat"), Some("t3-chat-dark")));
        // Outside sRGB: clipped as browsers clip it.
        assert_eq!(chat.colors.get("candela.canvas"), Some("#ffde8bff"));
        assert_eq!(chat.colors.get("editor.background"), Some("#ffde8bff"));
        assert_eq!(out[0].1.colors.get("candela.text"), Some("#fcfcfcff"));
        assert_eq!(out[3].1.colors.get("candela.accent"), Some("#1f1a24ff"));
        assert_eq!(out[3].1.palette.len(), 1);

        let bad = |from: &str, to: &str, why: &str| {
            let text = fixture("#ffffff").replacen(from, to, 1);
            let err = convert(&text, &"a".repeat(64), "c").unwrap_err();
            assert!(err.contains(why), "{from} → {to}: {err}");
        };
        bad("  label: \"Grove\",", "  label: \"Grove\",\n  css: \"a{}\",", "css, which this converter doesn't read yet");
        bad("  label: \"Ocean\",", "  label: \"Sea\",", "OCEAN_THEME is not labelled \"Ocean\"");
        bad("  canvas: \"#FCFCFC\",\n", "", "t3-code-light: no colour for canvas");
        bad("  canvas: \"#FCFCFC\",\n", "  canvas: \"#FCFCFC\",\n  canvas: \"#000000\",\n", "canvas given twice");
        bad("  canvas: \"#FCFCFC\",\n", "  canvas: \"#FCFCFC\",\n  made: \"#000000\",\n", "made is not one of T3 Code's roles");
        bad("  canvas: \"#FCFCFC\",", "  canvas: \"rgba(0, 0, 0, 0.5)\",", "is not a colour this converter takes");
        bad("  canvas: \"#FCFCFC\",", "  canvas: \"oklch(50% 0.1 20)\",", "is not a colour this converter takes");
        bad("  canvas: \"#FCFCFC\",", "  canvas: `#FCFCFC`,", "a value this reader doesn't take");
        bad("  canvas: \"#FCFCFC\",", "  canvas: \"#FC\\u0046CFC\",", "a string this reader doesn't take");
        bad("  canvas: \"#FCFCFC\",", "  // the page\n  canvas: \"#FCFCFC\",", "expected a name");
        bad("  \"focus\",\n", "", "T3 Code has no role focus any more");
        bad("export const IRIS_THEME", "export const IRIS_THEME_OLD", "IRIS_THEME is in the file 0 times");
        bad("    dark: {", "    dim: {", "T3_CHAT_THEME has no dark colours");
    }

    #[test]
    fn the_notices_name_t3_codes_palette_file_and_commit() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../THIRD-PARTY-NOTICES.md");
        let notices = std::fs::read_to_string(path).unwrap();
        assert!(notices.contains(&format!("`{}`", PINNED[PALETTE_FILE].path)), "the palette file is not in the notices");
        assert!(notices.contains(&format!("`{}`", &COMMIT[..8])), "commit {} is not in the notices", &COMMIT[..8]);
        assert!(notices.contains("\nCopyright (c) 2026 T3 Tools Inc.\n"));
    }

    /// Writes `t3/*.json` from the files in `$CANDELA_T3_SOURCE` (named as the
    /// last part of their path; `scripts/bundle-t3-themes.sh` downloads them), when
    /// `CANDELA_BLESS_THEMES=1`.
    #[test]
    #[ignore = "run by scripts/bundle-t3-themes.sh"]
    fn bless() {
        use sha2::{Digest, Sha256};
        if std::env::var("CANDELA_BLESS_THEMES").as_deref() != Ok("1") {
            return;
        }
        let dir = std::path::PathBuf::from(std::env::var("CANDELA_T3_SOURCE").expect("CANDELA_T3_SOURCE"));
        let read: Vec<String> = PINNED
            .iter()
            .map(|p| {
                let file = dir.join(p.path.rsplit('/').next().unwrap_or(p.path));
                let bytes = std::fs::read(&file).unwrap_or_else(|e| panic!("{}: {e}", file.display()));
                let sha: String = Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect();
                assert_eq!(sha, p.sha256, "{} is not the pinned file", file.display());
                String::from_utf8(bytes).unwrap_or_else(|_| panic!("{} is not text", file.display()))
            })
            .collect();
        let licence = &read[0];
        assert!(licence.starts_with("MIT License\n"), "T3 Code's licence is not the MIT License");
        let copyright = licence.lines().find(|l| l.starts_with("Copyright ")).expect("a copyright line");
        let themes = convert(&read[PALETTE_FILE], PINNED[PALETTE_FILE].sha256, copyright).unwrap_or_else(|e| panic!("{e}"));
        let out = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/themes/t3");
        for (id, theme) in themes {
            let text = serde_json::to_string_pretty(&ThemeFile::new(&theme)).unwrap() + "\n";
            std::fs::write(out.join(format!("{id}.json")), text).unwrap();
        }
    }
}
