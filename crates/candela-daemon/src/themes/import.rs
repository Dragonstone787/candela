//! Themes from outside made into Candela themes: a VS Code colour theme file, a
//! Candela-format theme file, or an extension package (`.vsix`) with any number of
//! themes. Nothing in a package is run; only its manifest, theme files, token-colour
//! files and licence are read.
//!
//! Ported from T3 Code (`apps/web/src/openVsxThemes.ts` and
//! `apps/web/src/vscodeThemeImport.ts` at 8d1497d4, MIT, © 2026 T3 Tools Inc.; see
//! THIRD-PARTY-NOTICES.md): the limits, `sanitizeThemeObject`, `loadThemeObject`
//! (includes, `.tmTheme` token colours), `contributionType`, `humanizeThemeName`,
//! `truncateThemeName`, `pairVsCodeThemes` and the name collisions. Candela also
//! reads `semanticTokenColors` and `.tmTheme` files named as a theme's own path,
//! looks names like `%themeLabel%` up in `package.nls.json`, skips a theme it can't
//! read instead of the whole package, and keeps every colour for the palette while
//! keeping only known keys.

use super::colour::{self, Use};
use super::jsonc::{self, J};
use super::package::{self, Package};
use super::{Colors, Extra, Kind, MAX_COPYRIGHT, MAX_LICENCE, MAX_NAME, MAX_TEXT, Source, Theme, clean_text, plist, truncate};
use sha2::{Digest, Sha256};
use std::collections::HashMap;

/// The largest file or package taken.
pub const MAX_IMPORT: usize = 20 << 20;
/// The largest manifest (`package.json`, `package.nls.json`).
pub const MAX_MANIFEST: u64 = 256 << 10;
/// The largest theme or token-colour file.
pub const MAX_THEME_FILE: u64 = 256 << 10;
/// The most themes one extension may contribute. Of a package with many, the
/// user ticks the ones to keep before anything is saved.
pub const MAX_THEMES: usize = 100;
/// How deep `include` is followed.
pub const MAX_INCLUDE_DEPTH: usize = 8;
/// The most theme and token-colour files read for one package: as many as 40
/// themes with the deepest `include` chains need, however many themes it has.
pub const MAX_FILES: usize = 40 * MAX_INCLUDE_DEPTH;
/// The most token-colour rules read from one file.
pub const MAX_TOKEN_RULES: usize = 2_000;

/// A theme found in a file or package.
#[derive(Clone, Debug)]
pub struct Found {
    pub theme: Theme,
    /// Its file inside the package, or the file's name.
    pub file: String,
    /// The theme of the other mode with the same name (light for dark and the other
    /// way round), by its place in [`Imported::themes`]. Both then have the name
    /// without "light" and "dark" as their family; saving both makes them a pair
    /// (`Store::commit`).
    pub pair: Option<usize>,
}

/// What an import found.
#[derive(Clone, Debug, Default)]
pub struct Imported {
    pub themes: Vec<Found>,
    /// Themes that couldn't be read: their name or file, and why.
    pub skipped: Vec<(String, String)>,
    /// What was left out of the themes found.
    pub notes: Vec<String>,
}

/// What Open VSX says a package is: the package's own manifest must say the same.
#[derive(Clone, Debug)]
pub struct Expected {
    pub publisher: String,
    pub name: String,
    pub version: String,
    pub licence: String,
}

/// A token-colour rule as far as Candela needs it.
#[derive(Clone, Debug)]
struct Rule {
    scoped: bool,
    settings: bool,
    foreground: Option<String>,
}

/// A theme file as read, before it becomes a [`Theme`] (T3 Code's sanitized
/// theme object).
#[derive(Clone, Debug, Default)]
struct Raw {
    name: Option<String>,
    kind: Option<String>,
    include: Option<String>,
    /// Every colour (string of at most 128 characters), every key.
    colors: Vec<(String, String)>,
    rules: Vec<Rule>,
    /// `tokenColors` given as a path.
    token_file: Option<String>,
    semantic: Vec<(String, String)>,
}

fn colour_text(v: &J) -> Option<String> {
    v.as_str().filter(|s| s.len() <= colour::MAX_VALUE).map(str::to_string)
}

/// Whether a rule's `scope` is there, as JavaScript's truthiness has it.
fn truthy(v: Option<&J>) -> bool {
    match v {
        None | Some(J::Null) | Some(J::Bool(false)) => false,
        Some(J::Str(s)) => !s.is_empty(),
        Some(J::Num(n)) => *n != 0.0 && !n.is_nan(),
        Some(_) => true,
    }
}

fn rules_of(items: &[J]) -> Vec<Rule> {
    items
        .iter()
        .take(MAX_TOKEN_RULES)
        .filter_map(|r| {
            r.as_obj()?;
            let settings = r.get("settings").filter(|s| s.as_obj().is_some());
            Some(Rule {
                scoped: truthy(r.get("scope")),
                settings: settings.is_some(),
                foreground: settings.and_then(|s| s.get("foreground")).and_then(colour_text),
            })
        })
        .collect()
}

fn raw_of(v: &J) -> Raw {
    let mut raw = Raw {
        name: v.get("name").and_then(J::as_str).map(str::to_string),
        kind: v.get("type").and_then(J::as_str).map(str::to_string),
        include: v.get("include").and_then(J::as_str).map(str::to_string),
        ..Raw::default()
    };
    if let Some(colors) = v.get("colors").and_then(J::as_obj) {
        raw.colors = colors.iter().filter_map(|(k, v)| Some((k.clone(), colour_text(v)?))).collect();
    }
    match v.get("tokenColors") {
        Some(J::Arr(items)) => raw.rules = rules_of(items),
        Some(J::Str(path)) if !path.trim().is_empty() => raw.token_file = Some(path.clone()),
        _ => {}
    }
    if let Some(sem) = v.get("semanticTokenColors").and_then(J::as_obj) {
        raw.semantic = sem
            .iter()
            .filter_map(|(k, v)| {
                let fg = match v {
                    J::Str(_) => colour_text(v),
                    J::Obj(_) => v.get("foreground").and_then(colour_text),
                    _ => None,
                }?;
                Some((k.clone(), fg))
            })
            .collect();
    }
    raw
}

/// A TextMate theme's `settings`: its rules, and its first unscoped rule's editor
/// colours as VS Code's keys (VS Code reads `.tmTheme` files that way).
fn raw_of_tm_theme(v: &J) -> Result<Raw, String> {
    let settings = v.get("settings").and_then(J::as_arr).ok_or("it is not a TextMate theme")?;
    let mut raw = Raw {
        name: v.get("name").and_then(J::as_str).map(str::to_string),
        rules: rules_of(settings),
        ..Raw::default()
    };
    if let Some(global) = settings
        .iter()
        .take(MAX_TOKEN_RULES)
        .find(|r| !truthy(r.get("scope")))
        .and_then(|r| r.get("settings"))
    {
        for (from, to) in [
            ("background", "editor.background"),
            ("foreground", "editor.foreground"),
            ("caret", "editorCursor.foreground"),
            ("selection", "editor.selectionBackground"),
            ("lineHighlight", "editor.lineHighlightBackground"),
        ] {
            if let Some(c) = global.get(from).and_then(colour_text) {
                raw.colors.push((to.to_string(), c));
            }
        }
    }
    Ok(raw)
}

fn merge_pairs(base: &mut Vec<(String, String)>, over: Vec<(String, String)>) {
    for (k, v) in over {
        match base.iter_mut().find(|(bk, _)| *bk == k) {
            Some(slot) => slot.1 = v,
            None => base.push((k, v)),
        }
    }
}

/// `{...base, ...own}`, colours and semantic colours merged key by key, the base's
/// token rules first (later rules win ties).
fn merge(mut base: Raw, own: Raw) -> Raw {
    merge_pairs(&mut base.colors, own.colors);
    merge_pairs(&mut base.semantic, own.semantic);
    base.rules.extend(own.rules);
    Raw {
        name: own.name.or(base.name),
        kind: own.kind.or(base.kind),
        include: own.include,
        colors: base.colors,
        rules: base.rules,
        token_file: None,
        semantic: base.semantic,
    }
}

fn is_tm_theme(path: &str) -> bool {
    path.to_ascii_lowercase().ends_with(".tmtheme")
}

/// Reads a package's theme files, following includes (T3 Code's
/// `loadThemeObject`).
struct Loader<'a> {
    pkg: &'a mut Package,
    themes: HashMap<String, Raw>,
    token_files: HashMap<String, Vec<Rule>>,
    files: usize,
}

impl Loader<'_> {
    fn count(&mut self) -> Result<(), Fatal> {
        self.files += 1;
        if self.files > MAX_FILES {
            return Err(Fatal(format!("the extension names more than {MAX_FILES} theme files")));
        }
        Ok(())
    }

    fn load(&mut self, path: &str, ancestors: &mut Vec<String>) -> Result<Result<Raw, String>, Fatal> {
        if ancestors.len() >= MAX_INCLUDE_DEPTH {
            return Ok(Err(format!("its includes are nested more than {MAX_INCLUDE_DEPTH} deep")));
        }
        if ancestors.iter().any(|a| a == path) {
            return Ok(Err("its includes go round in a circle".into()));
        }
        if let Some(raw) = self.themes.get(path) {
            return Ok(Ok(raw.clone()));
        }
        self.count()?;
        let read = self.pkg.read_text(path, MAX_THEME_FILE, path).and_then(|text| {
            if is_tm_theme(path) {
                raw_of_tm_theme(&plist::parse(&text)?)
            } else {
                jsonc::parse_object(&text).map(|v| raw_of(&v)).map_err(|e| format!("{path}: {e}"))
            }
        });
        let mut raw = match read {
            Ok(raw) => raw,
            Err(e) => return Ok(Err(e)),
        };
        if let Some(file) = raw.token_file.take() {
            let at = match package::resolve(&file, path) {
                Ok(at) => at,
                Err(e) => return Ok(Err(e)),
            };
            let rules = match self.token_files.get(&at) {
                Some(rules) => rules.clone(),
                None => {
                    self.count()?;
                    let read = self.pkg.read_text(&at, MAX_THEME_FILE, &at).and_then(|text| {
                        let v = plist::parse(&text)?;
                        let settings = v.get("settings").and_then(J::as_arr).ok_or("it is not a TextMate theme")?;
                        Ok(rules_of(settings))
                    });
                    match read {
                        Ok(rules) => {
                            self.token_files.insert(at, rules.clone());
                            rules
                        }
                        Err(e) => return Ok(Err(e)),
                    }
                }
            };
            // VS Code makes the token file's last unscoped rule the editor's text colour.
            if let Some(fg) = rules.iter().rev().find(|r| !r.scoped && r.settings).and_then(|r| r.foreground.clone()) {
                merge_pairs(&mut raw.colors, vec![("editor.foreground".into(), fg)]);
            }
            raw.rules = rules;
        }
        let Some(include) = raw.include.clone() else {
            self.themes.insert(path.to_string(), raw.clone());
            return Ok(Ok(raw));
        };
        let at = match package::resolve(&include, path) {
            Ok(at) => at,
            Err(e) => return Ok(Err(e)),
        };
        ancestors.push(path.to_string());
        let base = self.load(&at, ancestors);
        ancestors.pop();
        let merged = match base? {
            Ok(base) => merge(base, raw),
            Err(e) => return Ok(Err(e)),
        };
        self.themes.insert(path.to_string(), merged.clone());
        Ok(Ok(merged))
    }
}

/// An error that stops the whole import (a limit of the package), as opposed to one
/// theme that can't be read.
struct Fatal(String);

/// T3 Code's `humanizeThemeName`: `my-theme_dark` becomes "My Theme Dark"; a name
/// with spaces, or without `-`, `_` or `.`, stays as it is.
pub fn humanize(raw: &str) -> String {
    let t = raw.trim();
    if t.chars().any(char::is_whitespace) || !t.contains(['-', '_', '.']) {
        return t.to_string();
    }
    t.split(['-', '_', '.'])
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut c = w.chars();
            c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn name_of(label: Option<&str>, raw: &Raw) -> String {
    for candidate in [label, raw.name.as_deref()].into_iter().flatten() {
        let name = clean_text(&humanize(candidate), MAX_NAME);
        if !name.is_empty() {
            return name;
        }
    }
    "VS Code theme".into()
}

/// A theme read from a file becomes a Candela theme: known keys only, the palette
/// from everything.
fn theme_of(raw: &Raw, label: Option<&str>, ui_theme: Option<&str>) -> Result<Theme, String> {
    let get = |key: &str| raw.colors.iter().rev().find(|(k, _)| k == key).map(|(_, v)| v.as_str());
    let canvas_text = get("editor.background").or_else(|| get("editorPane.background"));
    let canvas = canvas_text.and_then(colour::parse).ok_or(
        "it has no editor background colour (\"editor.background\"), so there is nothing to build a theme from",
    )?;
    let kind = ui_theme
        .and_then(Kind::from_vs_code)
        .or_else(|| raw.kind.as_deref().and_then(Kind::from_vs_code))
        .unwrap_or(if colour::luminance(canvas) < 0.179 { Kind::Dark } else { Kind::Light });
    let mut colors = Colors::default();
    for (k, v) in &raw.colors {
        if super::known_key(k)
            && let Some(c) = colour::normalise(v)
        {
            colors.set(k, c);
        }
    }
    if colors.get("editor.background").is_none() {
        colors.0.insert(0, ("editor.background".into(), colour::hex8(canvas)));
    }
    let uses = raw
        .colors
        .iter()
        .map(|(k, v)| Use { value: v, syntax: k.starts_with("terminal.") || k.starts_with("charts.") })
        .chain(raw.rules.iter().filter_map(|r| r.foreground.as_deref()).map(|value| Use { value, syntax: true }))
        .chain(raw.semantic.iter().map(|(_, value)| Use { value, syntax: true }));
    Ok(Theme {
        name: name_of(label, raw),
        kind,
        family: None,
        pair: None,
        source: None,
        licence: None,
        copyright: None,
        colors,
        palette: colour::harvest(uses),
        candela: None,
    })
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// Whether `bytes` are a zip archive (a `.vsix`).
pub fn is_package(bytes: &[u8]) -> bool {
    bytes.starts_with(b"PK\x03\x04") || bytes.starts_with(b"PK\x05\x06")
}

/// Reads a file the user brought: an extension package, or a theme file (VS Code
/// or Candela format, JSON with comments). `file_name` is only kept as where the
/// theme came from.
pub fn from_file(bytes: Vec<u8>, file_name: &str) -> Result<Imported, String> {
    if bytes.len() > MAX_IMPORT {
        return Err(format!("the file is larger than {} MB", MAX_IMPORT >> 20));
    }
    if is_package(&bytes) {
        return from_package(bytes, None);
    }
    if bytes.len() as u64 > MAX_THEME_FILE {
        return Err(format!("a theme file is at most {} KB; is it an extension (.vsix)?", MAX_THEME_FILE >> 10));
    }
    let sha = sha256_hex(&bytes);
    let text = String::from_utf8(bytes).map_err(|_| "the file is neither a theme (JSON) nor an extension (.vsix)")?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    let file = clean_text(file_name.rsplit(['/', '\\']).next().unwrap_or(file_name), MAX_TEXT);
    let v = jsonc::parse_object(text)?;
    let raw = raw_of(&v);
    let mut out = Imported::default();
    if let Some(inc) = &raw.include {
        out.notes.push(format!(
            "The theme includes another file ({}), which only its extension package has: the colours of that file are left out.",
            clean_text(inc, 80)
        ));
    }
    if raw.token_file.is_some() {
        out.notes.push("The theme's token colours are in another file, which only its extension package has.".into());
    }
    let mut theme = theme_of(&raw, None, None)?;
    // A Candela-format theme brings its palette and its custom CSS.
    if let Some(extra) = v.get("candela").filter(|e| e.as_obj().is_some()) {
        if let Some(items) = extra.get("palette").and_then(J::as_arr) {
            theme.palette = palette_of(items)?;
        }
        if let Some(css) = extra.get("css").and_then(J::as_str).filter(|c| !c.trim().is_empty()) {
            super::check_css(css)?;
            theme.candela = Some(Extra { css: Some(css.to_string()) });
        }
    }
    theme.licence = v.get("licence").or_else(|| v.get("license")).and_then(J::as_str).map(|s| clean_text(s, MAX_LICENCE));
    theme.copyright = v.get("copyright").and_then(J::as_str).map(|s| clean_text(s, MAX_COPYRIGHT));
    theme.source = Some(Source { file: Some(file.clone()), sha256: Some(sha), ..Source::default() });
    let theme = theme.checked()?;
    out.themes.push(Found { theme, file, pair: None });
    Ok(out)
}

/// A Candela-format theme's own palette: `[{hex, count, syntax}]`.
fn palette_of(items: &[J]) -> Result<Vec<colour::Swatch>, String> {
    if items.len() > colour::MAX_PALETTE {
        return Err(format!("the palette has more than {} colours", colour::MAX_PALETTE));
    }
    items
        .iter()
        .map(|p| {
            let c = p.get("hex").and_then(J::as_str).and_then(colour::parse).ok_or("a palette colour is not a colour")?;
            let count = match p.get("count") {
                Some(J::Num(n)) if n.is_finite() && *n >= 1.0 => n.min(f64::from(u32::MAX)) as u32,
                _ => 1,
            };
            Ok(colour::Swatch { hex: colour::hex6(c), count, syntax: truthy(p.get("syntax")) })
        })
        .collect()
}

/// A manifest's string, a `%key%` looked up in `package.nls.json`.
fn localised(v: Option<&J>, nls: Option<&J>) -> Option<String> {
    let s = v?.as_str()?.trim();
    if let Some(key) = s.strip_prefix('%').and_then(|k| k.strip_suffix('%')) {
        let entry = nls?.get(key)?;
        return entry.as_str().or_else(|| entry.get("message").and_then(J::as_str)).map(str::to_string);
    }
    Some(s.to_string())
}

/// The copyright lines of the package's licence file (at most four), if it has any.
fn copyright_of(pkg: &mut Package) -> Option<String> {
    let mut names: Vec<String> = pkg
        .paths()
        .filter(|p| {
            p.strip_prefix("extension/")
                .is_some_and(|n| !n.contains('/') && ["license", "licence"].iter().any(|l| n.to_ascii_lowercase().starts_with(l)))
        })
        .map(str::to_string)
        .collect();
    names.sort();
    let text = pkg.read_text(names.first()?, MAX_MANIFEST, "the licence").ok()?;
    let mut lines: Vec<&str> = Vec::new();
    for line in text.lines().map(|l| l.trim().trim_start_matches(['#', '*', '/', ' ']).trim()) {
        let copyright = line.to_ascii_lowercase().starts_with("copyright") || line.starts_with('©') || line.starts_with("(c)");
        if copyright && !lines.contains(&line) && lines.len() < 4 {
            lines.push(line);
        }
    }
    let notice = clean_text(&lines.join("; "), MAX_COPYRIGHT);
    (!notice.is_empty()).then_some(notice)
}

/// Reads an extension package and every colour theme it contributes. With
/// `expected` (from Open VSX), the package's own manifest must name the same
/// extension, version and licence.
pub fn from_package(bytes: Vec<u8>, expected: Option<&Expected>) -> Result<Imported, String> {
    if bytes.len() > MAX_IMPORT {
        return Err(format!("the package is larger than {} MB", MAX_IMPORT >> 20));
    }
    let sha = sha256_hex(&bytes);
    let mut pkg = Package::open(bytes)?;
    let manifest = jsonc::parse_object(&pkg.read_text("extension/package.json", MAX_MANIFEST, "the manifest (package.json)")?)
        .map_err(|e| format!("the manifest: {e}"))?;
    let text = |key: &str| manifest.get(key).and_then(J::as_str).map(str::trim).unwrap_or("").to_string();
    let (publisher, name, version, licence) = (text("publisher"), text("name"), text("version"), text("license"));
    if let Some(x) = expected {
        if !publisher.eq_ignore_ascii_case(&x.publisher) || !name.eq_ignore_ascii_case(&x.name) || version != x.version {
            return Err("the package is not the extension Open VSX lists".into());
        }
        // A package whose own manifest names no licence has the one Open VSX lists.
        if !licence.is_empty() && !licence.eq_ignore_ascii_case(x.licence.trim()) {
            return Err("the package's licence is not the one Open VSX lists".into());
        }
    }
    let licence = match expected {
        Some(x) if licence.is_empty() => x.licence.trim().to_string(),
        _ => licence,
    };
    let contributions: Vec<&J> = manifest
        .get("contributes")
        .and_then(|c| c.get("themes"))
        .and_then(J::as_arr)
        .map(|t| t.iter().filter(|c| c.as_obj().is_some()).collect())
        .unwrap_or_default();
    if contributions.is_empty() {
        return Err("the extension has no colour themes".into());
    }
    if contributions.len() > MAX_THEMES {
        return Err(format!("the extension has more than {MAX_THEMES} colour themes"));
    }
    let nls = match pkg.has("extension/package.nls.json") {
        true => pkg
            .read_text("extension/package.nls.json", MAX_MANIFEST, "package.nls.json")
            .ok()
            .and_then(|t| jsonc::parse_object(&t).ok()),
        false => None,
    };
    let display = localised(manifest.get("displayName"), nls.as_ref()).filter(|s| !s.is_empty()).unwrap_or(name.clone());
    let copyright = copyright_of(&mut pkg);
    let mut out = Imported::default();
    let mut loader = Loader { pkg: &mut pkg, themes: HashMap::new(), token_files: HashMap::new(), files: 0 };
    for c in contributions {
        let label = localised(c.get("label"), nls.as_ref()).filter(|s| !s.trim().is_empty());
        let shown = label.clone().unwrap_or_else(|| display.clone());
        let Some(path) = c.get("path").and_then(J::as_str) else {
            out.skipped.push((clean_text(&shown, MAX_NAME), "it names no file".into()));
            continue;
        };
        let path = match package::resolve(path, "extension/") {
            Ok(p) => p,
            Err(e) => {
                out.skipped.push((clean_text(&shown, MAX_NAME), e));
                continue;
            }
        };
        let raw = match loader.load(&path, &mut Vec::new()).map_err(|Fatal(e)| e)? {
            Ok(raw) => raw,
            Err(e) => {
                out.skipped.push((clean_text(&shown, MAX_NAME), e));
                continue;
            }
        };
        let ui = c.get("uiTheme").and_then(J::as_str);
        let mut theme = match theme_of(&raw, Some(&shown), ui) {
            Ok(t) => t,
            Err(e) => {
                out.skipped.push((clean_text(&shown, MAX_NAME), e));
                continue;
            }
        };
        theme.licence = Some(licence.clone()).filter(|l| !l.is_empty()).map(|l| clean_text(&l, MAX_LICENCE));
        theme.copyright = copyright.clone();
        theme.source = Some(Source {
            publisher: Some(publisher.clone()).filter(|s| !s.is_empty()),
            extension: Some(name.clone()).filter(|s| !s.is_empty()),
            version: Some(version.clone()).filter(|s| !s.is_empty()),
            // Only a package from Open VSX is known to be there.
            url: (expected.is_some() && !publisher.is_empty() && !name.is_empty())
                .then(|| format!("https://open-vsx.org/extension/{}/{}", url_part(&publisher), url_part(&name))),
            sha256: Some(sha.clone()),
            file: Some(path.strip_prefix("extension/").unwrap_or(&path).to_string()),
        });
        match theme.checked() {
            Ok(theme) => out.themes.push(Found { theme, file: path, pair: None }),
            Err(e) => out.skipped.push((clean_text(&shown, MAX_NAME), e)),
        }
    }
    if out.themes.is_empty() {
        let why = out.skipped.first().map(|(n, e)| format!("{n}: {e}")).unwrap_or_default();
        return Err(format!("no theme in the extension could be read ({why})"));
    }
    distinct_names(&mut out.themes);
    pair(&mut out.themes);
    Ok(out)
}

/// A name or publisher as part of an address: letters, digits, `-`, `_` and `.`
/// only (Open VSX's own rule), anything else as `-`.
fn url_part(s: &str) -> String {
    s.chars().map(|c| if c.is_ascii_alphanumeric() || "-_.".contains(c) { c } else { '-' }).collect()
}

/// Themes of one package with the same name get their file's name instead, then a
/// number (T3 Code's `resolveThemeLabelCollisions`).
fn distinct_names(themes: &mut [Found]) {
    let lower = |s: &str| s.to_lowercase();
    let mut counts: HashMap<String, usize> = HashMap::new();
    for f in themes.iter() {
        *counts.entry(lower(&f.theme.name)).or_default() += 1;
    }
    for f in themes.iter_mut() {
        if counts[&lower(&f.theme.name)] < 2 {
            continue;
        }
        let stem = f.file.rsplit('/').next().unwrap_or(&f.file);
        let stem = stem.rsplit_once('.').map_or(stem, |(s, _)| s);
        let from_file = clean_text(&humanize(stem), MAX_NAME);
        if !from_file.is_empty() && lower(&from_file) != lower(&f.theme.name) {
            f.theme.name = from_file;
        }
    }
    let mut seen: Vec<String> = Vec::new();
    for i in 0..themes.len() {
        let name = themes[i].theme.name.clone();
        if !seen.contains(&lower(&name)) {
            seen.push(lower(&name));
            continue;
        }
        for n in 2..100 {
            let suffix = format!(" {n}");
            let stem = truncate(&name, MAX_NAME.saturating_sub(suffix.len()));
            let candidate = format!("{}{suffix}", stem.trim_end());
            let taken = seen.contains(&lower(&candidate)) || themes.iter().any(|t| lower(&t.theme.name) == lower(&candidate));
            if !taken {
                seen.push(lower(&candidate));
                themes[i].theme.name = candidate;
                break;
            }
        }
    }
}

/// A name without the words "light" and "dark" (T3 Code's `pairVsCodeThemes`).
pub fn without_mode(name: &str) -> String {
    let mut out = String::new();
    let mut word = String::new();
    let flush = |word: &mut String, out: &mut String| {
        if word.eq_ignore_ascii_case("light") || word.eq_ignore_ascii_case("dark") {
            out.push(' ');
        } else {
            out.push_str(word);
        }
        word.clear();
    };
    for c in name.chars() {
        if c.is_ascii_alphanumeric() || c == '_' {
            word.push(c);
        } else {
            flush(&mut word, &mut out);
            out.push(c);
        }
    }
    flush(&mut word, &mut out);
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Pairs a package's light and dark theme of the same name ("GitHub Light" and
/// "GitHub Dark"), when there is exactly one of each, and gives both that name as
/// their family ("GitHub").
fn pair(themes: &mut [Found]) {
    let mut groups: Vec<(String, Vec<usize>, Vec<usize>)> = Vec::new();
    for (i, f) in themes.iter().enumerate() {
        let key = without_mode(&f.theme.name);
        if key == f.theme.name || !key.chars().any(|c| c.is_ascii_alphanumeric()) {
            continue;
        }
        let g = match groups.iter().position(|g| g.0 == key) {
            Some(at) => &mut groups[at],
            None => {
                groups.push((key, Vec::new(), Vec::new()));
                groups.last_mut().expect("just pushed")
            }
        };
        if f.theme.kind.is_dark() { g.2.push(i) } else { g.1.push(i) }
    }
    for (family, light, dark) in groups {
        if let ([l], [d]) = (light.as_slice(), dark.as_slice()) {
            let family = truncate(&family, MAX_NAME).trim_end().to_string();
            themes[*l].pair = Some(*d);
            themes[*d].pair = Some(*l);
            themes[*l].theme.family = Some(family.clone());
            themes[*d].theme.family = Some(family);
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::themes::package::tests::zip_of;

    pub(crate) fn manifest(themes: &str, licence: &str) -> String {
        format!(
            r#"{{"name": "fancy", "publisher": "someone", "version": "1.2.3", "license": "{licence}",
                "displayName": "%display%", "contributes": {{"themes": [{themes}]}}}}"#
        )
    }

    #[test]
    fn a_vs_code_theme_file_keeps_known_colours_and_harvests_all() {
        let file = br##"// comment
        { "name": "my-fancy_theme", "type": "dark",
          "colors": { "editor.background": "#101014", "button.background": "#7aa2f7", "made.up": "#ff0000",
                      "list.hoverBackground": "#ffffff10", "editor.foreground": "url(evil)" },
          "tokenColors": [ { "scope": "comment", "settings": { "foreground": "#565f89" } } ],
          "semanticTokenColors": { "variable": { "foreground": "#c0caf5" } } }"##;
        let got = from_file(file.to_vec(), "C:\\Users\\me\\fancy.json").unwrap();
        let t = &got.themes[0].theme;
        assert_eq!(t.name, "My Fancy Theme");
        assert_eq!(t.kind, Kind::Dark);
        assert_eq!(t.colors.get("editor.background"), Some("#101014ff"));
        assert_eq!(t.colors.get("list.hoverBackground"), Some("#ffffff10"));
        assert_eq!(t.colors.get("made.up"), None);
        assert_eq!(t.colors.get("editor.foreground"), None);
        let hexes: Vec<&str> = t.palette.iter().map(|s| s.hex.as_str()).collect();
        assert_eq!(hexes, ["#101014", "#7aa2f7", "#ff0000", "#565f89", "#c0caf5"]);
        assert!(t.palette[3].syntax && !t.palette[0].syntax);
        assert_eq!(t.source.as_ref().unwrap().file.as_deref(), Some("fancy.json"));
        assert_eq!(t.candela, None);
    }

    #[test]
    fn a_candela_theme_file_brings_its_palette_and_css() {
        let file = br##"{ "name": "Desk", "type": "light", "colors": { "editor.background": "#f3f3f4" },
          "candela": { "palette": [{ "hex": "#2a5fd6", "count": 3, "syntax": true }], "css": "[data-part=nav] { opacity: .9 }" },
          "licence": "MIT", "copyright": "(c) me" }"##;
        let got = from_file(file.to_vec(), "desk.json").unwrap();
        let t = &got.themes[0].theme;
        assert_eq!(t.palette, [colour::Swatch { hex: "#2a5fd6".into(), count: 3, syntax: true }]);
        assert_eq!(t.candela.as_ref().unwrap().css.as_deref(), Some("[data-part=nav] { opacity: .9 }"));
        assert_eq!((t.licence.as_deref(), t.copyright.as_deref()), (Some("MIT"), Some("(c) me")));
    }

    #[test]
    fn theme_files_that_are_not_themes_are_refused() {
        for (bad, why) in [
            (&b"{\"name\": \"x\", \"colors\": {}}"[..], "no editor background"),
            (b"[1, 2]", "not a JSON object"),
            (b"{\"name\": ", "not valid JSON"),
            (b"\xff\xfe{}", "neither a theme"),
        ] {
            let err = from_file(bad.to_vec(), "x.json").unwrap_err();
            assert!(err.contains(why), "{err}");
        }
        let big = vec![b' '; (MAX_THEME_FILE + 1) as usize];
        assert!(from_file(big, "x.json").unwrap_err().contains("at most 256 KB"));
        let huge = vec![b' '; MAX_IMPORT + 1];
        assert!(from_file(huge, "x.json").unwrap_err().contains("larger than 20 MB"));
    }

    #[test]
    fn a_package_follows_includes_token_files_and_names() {
        let tm = br##"<?xml version="1.0"?><plist version="1.0"><dict><key>settings</key><array>
            <dict><key>settings</key><dict><key>foreground</key><string>#eeeeee</string></dict></dict>
            <dict><key>scope</key><string>string</string><key>settings</key><dict><key>foreground</key><string>#a6e22e</string></dict></dict>
            </array></dict></plist>"##;
        let pkg = zip_of(&[
            (
                "extension/package.json",
                manifest(
                    r#"{"label": "%dark%", "uiTheme": "vs-dark", "path": "./themes/dark.json"},
                       {"label": "Fancy Light", "uiTheme": "vs", "path": "themes/light.json"},
                       {"label": "Broken", "uiTheme": "vs-dark", "path": "../outside.json"}"#,
                    "MIT",
                )
                .as_bytes(),
            ),
            ("extension/package.nls.json", br#"{"dark": "Fancy Dark", "display": "Fancy Themes"}"#),
            ("extension/LICENSE", b"MIT License\n\nCopyright (c) 2026 Someone\nCopyright (c) 2026 Someone else\n\nPermission is hereby granted"),
            ("extension/themes/base.json", br##"{"colors": {"editor.background": "#000000", "focusBorder": "#ff00ff"}, "tokenColors": "./base.tmTheme"}"##),
            ("extension/themes/base.tmTheme", tm),
            ("extension/themes/dark.json", br##"{"include": "./base.json", "colors": {"editor.background": "#1a1b26"}}"##),
            ("extension/themes/light.json", br##"{"colors": {"editor.background": "#ffffff"}}"##),
        ]);
        let got = from_package(pkg, None).unwrap();
        assert_eq!(got.themes.len(), 2);
        assert_eq!(got.skipped.len(), 1);
        assert!(got.skipped[0].1.contains("climbs out"), "{:?}", got.skipped);
        let dark = &got.themes[0].theme;
        assert_eq!(dark.name, "Fancy Dark");
        assert_eq!(dark.colors.get("editor.background"), Some("#1a1b26ff"));
        assert_eq!(dark.colors.get("focusBorder"), Some("#ff00ffff"));
        assert_eq!(dark.colors.get("editor.foreground"), Some("#eeeeeeff"), "the token file's unscoped rule");
        assert!(dark.palette.iter().any(|s| s.hex == "#a6e22e" && s.syntax));
        assert_eq!(dark.licence.as_deref(), Some("MIT"));
        assert_eq!(dark.copyright.as_deref(), Some("Copyright (c) 2026 Someone; Copyright (c) 2026 Someone else"));
        let src = dark.source.as_ref().unwrap();
        assert_eq!(src.url, None, "a package from a file names no address");
        assert_eq!((src.publisher.as_deref(), src.extension.as_deref()), (Some("someone"), Some("fancy")));
        assert_eq!(src.file.as_deref(), Some("themes/dark.json"));
        assert_eq!(src.sha256.as_ref().unwrap().len(), 64);
        assert_eq!(got.themes[0].pair, Some(1));
        assert_eq!(got.themes[1].pair, Some(0));
        assert_eq!(got.themes[1].theme.kind, Kind::Light);
        // The pair's shared name; their ids come when they are saved.
        for f in &got.themes {
            assert_eq!((f.theme.family.as_deref(), f.theme.pair.as_deref()), (Some("Fancy"), None));
        }
    }

    #[test]
    fn include_cycles_depth_and_the_file_budget_are_limited() {
        let cycle = zip_of(&[
            ("extension/package.json", manifest(r#"{"label": "A", "path": "a.json"}"#, "MIT").as_bytes()),
            ("extension/a.json", br##"{"include": "b.json", "colors": {"editor.background": "#000"}}"##),
            ("extension/b.json", br#"{"include": "a.json"}"#),
        ]);
        assert!(from_package(cycle, None).unwrap_err().contains("round in a circle"));
        let mut files: Vec<(String, Vec<u8>)> = (0..10)
            .map(|i| (format!("extension/t{i}.json"), format!(r#"{{"include": "t{}.json"}}"#, i + 1).into_bytes()))
            .collect();
        files.push(("extension/t10.json".into(), br##"{"colors": {"editor.background": "#000"}}"##.to_vec()));
        files.push(("extension/package.json".into(), manifest(r#"{"label": "Deep", "path": "t0.json"}"#, "MIT").into_bytes()));
        let refs: Vec<(&str, &[u8])> = files.iter().map(|(n, d)| (n.as_str(), d.as_slice())).collect();
        assert!(from_package(zip_of(&refs), None).unwrap_err().contains("nested more than 8 deep"));
        // 40 themes, each with its own chain of 8 files: past the budget of 320.
        let mut files: Vec<(String, Vec<u8>)> = Vec::new();
        let mut contributions = Vec::new();
        for t in 0..40 {
            contributions.push(format!(r#"{{"label": "T{t}", "path": "t{t}-0.json"}}"#));
            for i in 0..8 {
                let body = if i < 7 {
                    format!(r##"{{"include": "t{t}-{}.json", "colors": {{"editor.background": "#000"}}}}"##, i + 1)
                } else {
                    r##"{"colors": {"editor.background": "#000"}}"##.to_string()
                };
                files.push((format!("extension/t{t}-{i}.json"), body.into_bytes()));
            }
        }
        // The last file names a token file: one more than the budget allows.
        files.pop();
        files.push(("extension/t39-7.json".into(), br##"{"tokenColors": "extra.tmTheme", "colors": {"editor.background": "#000"}}"##.to_vec()));
        files.push(("extension/extra.tmTheme".into(), br#"<plist version="1.0"><dict><key>settings</key><array/></dict></plist>"#.to_vec()));
        files.push(("extension/package.json".into(), manifest(&contributions.join(","), "MIT").into_bytes()));
        let refs: Vec<(&str, &[u8])> = files.iter().map(|(n, d)| (n.as_str(), d.as_slice())).collect();
        assert!(from_package(zip_of(&refs), None).unwrap_err().contains("more than 320 theme files"));
    }

    #[test]
    fn a_package_must_be_what_open_vsx_says() {
        let pkg = || {
            zip_of(&[
                ("extension/package.json", manifest(r#"{"label": "A", "path": "a.json"}"#, "MIT").as_bytes()),
                ("extension/a.json", br##"{"colors": {"editor.background": "#000"}}"##),
            ])
        };
        let expected = |publisher: &str, version: &str, licence: &str| Expected {
            publisher: publisher.into(),
            name: "fancy".into(),
            version: version.into(),
            licence: licence.into(),
        };
        let got = from_package(pkg(), Some(&expected("SomeOne", "1.2.3", "mit"))).unwrap();
        let url = got.themes[0].theme.source.as_ref().and_then(|s| s.url.as_deref());
        assert_eq!(url, Some("https://open-vsx.org/extension/someone/fancy"));
        assert!(from_package(pkg(), Some(&expected("other", "1.2.3", "MIT"))).unwrap_err().contains("not the extension"));
        assert!(from_package(pkg(), Some(&expected("someone", "1.2.4", "MIT"))).unwrap_err().contains("not the extension"));
        assert!(from_package(pkg(), Some(&expected("someone", "1.2.3", "Apache-2.0"))).unwrap_err().contains("licence"));
        let none = zip_of(&[("extension/package.json", br#"{"name": "x", "contributes": {}}"#)]);
        assert!(from_package(none, None).unwrap_err().contains("no colour themes"));
        // A manifest without a licence has the one Open VSX lists, and its themes say it.
        let unnamed = zip_of(&[
            ("extension/package.json", manifest(r#"{"label": "A", "path": "a.json"}"#, "").as_bytes()),
            ("extension/a.json", br##"{"colors": {"editor.background": "#000"}}"##),
        ]);
        let got = from_package(unnamed, Some(&expected("someone", "1.2.3", "MIT"))).unwrap();
        assert_eq!(got.themes[0].theme.licence.as_deref(), Some("MIT"));
        // A package with many themes comes in (the user ticks the ones to keep); one with more than a hundred doesn't.
        let some: Vec<String> = (0..49).map(|i| format!(r#"{{"label": "T{i}", "path": "a.json"}}"#)).collect();
        let files = [("extension/a.json", &br##"{"colors": {"editor.background": "#000"}}"##[..])];
        let fourty_nine = zip_of(&[("extension/package.json", manifest(&some.join(","), "MIT").as_bytes()), files[0]]);
        assert_eq!(from_package(fourty_nine, None).unwrap().themes.len(), 49);
        let many: Vec<String> = (0..101).map(|i| format!(r#"{{"label": "T{i}", "path": "a.json"}}"#)).collect();
        let too_many = zip_of(&[("extension/package.json", manifest(&many.join(","), "MIT").as_bytes())]);
        assert!(from_package(too_many, None).unwrap_err().contains("more than 100"));
    }

    #[test]
    fn names_are_made_readable_distinct_and_paired() {
        assert_eq!(humanize("tokyo-night_storm"), "Tokyo Night Storm");
        assert_eq!(humanize("Tokyo Night"), "Tokyo Night");
        assert_eq!(humanize("dracula"), "dracula");
        assert_eq!(without_mode("GitHub Light Default"), "GitHub Default");
        assert_eq!(without_mode("Darkness"), "Darkness");
        let found = |name: &str, kind: Kind, file: &str| Found {
            theme: Theme {
                name: name.into(),
                kind,
                family: None,
                pair: None,
                source: None,
                licence: None,
                copyright: None,
                colors: Colors::default(),
                palette: Vec::new(),
                candela: None,
            },
            file: file.into(),
            pair: None,
        };
        let mut themes = vec![
            found("Theme", Kind::Dark, "extension/themes/night-owl.json"),
            found("Theme", Kind::Dark, "extension/themes/theme.json"),
            found("Theme", Kind::Light, "extension/themes/x/theme.json"),
        ];
        distinct_names(&mut themes);
        let names: Vec<&str> = themes.iter().map(|t| t.theme.name.as_str()).collect();
        assert_eq!(names, ["Night Owl", "Theme", "Theme 2"]);
    }
}
