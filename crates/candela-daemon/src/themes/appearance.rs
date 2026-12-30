//! The appearance settings (`appearance` in the configuration; Settings →
//! Appearance): light, dark, like the system or by the time of day, the theme for
//! each, where the accent comes from, and the switches of the page's "More" card. The page applies them;
//! the service keeps them so every screen shows the same.

use super::{colour, valid_id};
use crate::config::Config;
use crate::language::{self, Lang};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};

/// Light, dark, like the system, or by the time of day.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// Like the system: Windows on this PC (another computer or a phone: like
    /// itself).
    #[default]
    System,
    Light,
    Dark,
    /// By the clock of the screen showing the page: light from
    /// [`Appearance::light_from`] until [`Appearance::dark_from`], dark the rest of
    /// the day.
    Time,
}

/// Where the accent comes from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Accent {
    /// The theme's own.
    #[default]
    Theme,
    /// Windows' accent colour.
    Windows,
    /// Ink: the text colour, no hue.
    Graphite,
    /// The main colour of the running lighting effect.
    Lighting,
}

/// How much room the page leaves.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Density {
    #[default]
    Comfortable,
    Compact,
}

pub const DEFAULT_LIGHT: &str = "candela-light";
pub const DEFAULT_DARK: &str = "candela-dark";
/// When the light theme starts and ends in the `time` mode, by default.
pub const DEFAULT_LIGHT_FROM: &str = "07:00";
pub const DEFAULT_DARK_FROM: &str = "19:00";
/// The most themes with changed parts, and changed parts per theme.
pub const MAX_PARTED: usize = 64;
pub const MAX_PARTS: usize = 128;

/// The settings.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Appearance {
    pub mode: Mode,
    /// In the `time` mode, when the light theme starts, as `HH:MM` (24 hours,
    /// the screen's own time).
    pub light_from: String,
    /// In the `time` mode, when the dark theme starts, as `HH:MM`. Before
    /// `light_from` the light theme shows from that time over midnight.
    pub dark_from: String,
    /// The theme in light mode.
    pub light: String,
    /// The theme in dark mode.
    pub dark: String,
    pub accent: Accent,
    /// Themes shown with their own colours: the engine nudges only status colours
    /// and text on the accent, which carry warnings.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub exact: BTreeSet<String>,
    /// Custom CSS of Candela-format themes.
    pub custom_css: bool,
    /// The Lighting page's palette picker offers the theme's colours.
    pub lighting_from_theme: bool,
    pub density: Density,
    /// Parts changed in Settings: theme id → Candela's own key (`candela.*`) →
    /// `#rrggbbaa`. Kept here, so the built-in and bundled themes can be changed
    /// too.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub parts: BTreeMap<String, BTreeMap<String, String>>,
    /// The website's language, a BCP 47 tag such as `de` or `pt-BR`; empty: the
    /// language of the browser showing it, when Candela has it (else English).
    pub language: String,
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            mode: Mode::System,
            light_from: DEFAULT_LIGHT_FROM.into(),
            dark_from: DEFAULT_DARK_FROM.into(),
            light: DEFAULT_LIGHT.into(),
            dark: DEFAULT_DARK.into(),
            accent: Accent::Theme,
            exact: BTreeSet::new(),
            custom_css: true,
            lighting_from_theme: false,
            density: Density::Comfortable,
            parts: BTreeMap::new(),
            language: String::new(),
        }
    }
}

impl Lang {
    /// The language on this PC's screen: the one set for the website, else Windows'.
    pub fn of_screen(cfg: &Config) -> Lang {
        let set = &cfg.appearance.language;
        if set.is_empty() { language::system() } else { Lang::of(set) }
    }
}

impl Appearance {
    /// Back to the defaults that can't hide anything (tray menu → Reset theme,
    /// Ctrl+Shift+Alt+R, `candela theme reset`): like the system with Candela Light and
    /// Dark as they ship, the themes' own accent, and custom CSS off. Themes,
    /// their other parts and the times of the `time` mode stay.
    pub fn reset(&mut self) {
        self.mode = Mode::System;
        self.light = DEFAULT_LIGHT.into();
        self.dark = DEFAULT_DARK.into();
        self.accent = Accent::Theme;
        self.custom_css = false;
        self.parts.remove(DEFAULT_LIGHT);
        self.parts.remove(DEFAULT_DARK);
        self.exact.remove(DEFAULT_LIGHT);
        self.exact.remove(DEFAULT_DARK);
    }

    /// These settings cleaned ([`sanitised`](Self::sanitised)), then [`reset`](Self::reset).
    pub fn after_reset(&self) -> Self {
        let mut a = self.clone().sanitised();
        a.reset();
        a
    }

    /// Settings as stored, cleaned of anything a hand-edited file might hold:
    /// unusable ids fall back to the defaults, parts keep known `candela.*` keys
    /// with colours only.
    pub fn sanitised(mut self) -> Self {
        (self.light_from, self.dark_from) = match (time_of_day(&self.light_from), time_of_day(&self.dark_from)) {
            (Some(l), Some(d)) if l != d => (l, d),
            _ => (DEFAULT_LIGHT_FROM.into(), DEFAULT_DARK_FROM.into()),
        };
        if !valid_id(&self.light) {
            self.light = DEFAULT_LIGHT.into();
        }
        if !valid_id(&self.dark) {
            self.dark = DEFAULT_DARK.into();
        }
        self.exact.retain(|id| valid_id(id));
        self.parts.retain(|id, _| valid_id(id));
        for parts in self.parts.values_mut() {
            *parts = std::mem::take(parts)
                .into_iter()
                .filter_map(|(k, v)| (own_key(&k)).then(|| colour::normalise(&v).map(|c| (k, c))).flatten())
                .take(MAX_PARTS)
                .collect();
        }
        self.parts.retain(|_, p| !p.is_empty());
        if !language_tag(&self.language) {
            self.language.clear();
        }
        while self.parts.len() > MAX_PARTED {
            self.parts.pop_last();
        }
        self
    }

    /// Applies a change (`PUT /api/appearance`): any of the settings; `parts` by
    /// theme (`null` clears a theme's parts). `exists` says whether a theme id is
    /// there. Nothing changes when a part is wrong.
    pub fn patched(&self, body: &Map<String, Value>, exists: impl Fn(&str) -> bool) -> Result<Self, String> {
        let mut a = self.clone();
        let theme = |v: &Value, field: &str| -> Result<String, String> {
            let id = v.as_str().ok_or_else(|| format!("{field}: a theme's id"))?;
            if !exists(id) {
                return Err(format!("{field}: there is no theme {id:?}"));
            }
            Ok(id.to_string())
        };
        let flag = |v: &Value, field: &str| v.as_bool().ok_or_else(|| format!("{field}: true or false"));
        for (key, v) in body {
            match key.as_str() {
                "mode" => a.mode = serde_json::from_value(v.clone()).map_err(|_| "mode: system, light, dark or time")?,
                "light_from" | "dark_from" => {
                    let t = v.as_str().and_then(time_of_day).ok_or_else(|| format!("{key}: a time of day as HH:MM, 00:00 to 23:59"))?;
                    if key == "light_from" {
                        a.light_from = t;
                    } else {
                        a.dark_from = t;
                    }
                }
                "light" => a.light = theme(v, "light")?,
                "dark" => a.dark = theme(v, "dark")?,
                "accent" => {
                    a.accent = serde_json::from_value(v.clone()).map_err(|_| "accent: theme, windows, graphite or lighting")?
                }
                "density" => a.density = serde_json::from_value(v.clone()).map_err(|_| "density: comfortable or compact")?,
                "custom_css" => a.custom_css = flag(v, "custom_css")?,
                "lighting_from_theme" => a.lighting_from_theme = flag(v, "lighting_from_theme")?,
                "language" => {
                    a.language = v
                        .as_str()
                        .filter(|s| language_tag(s))
                        .ok_or("language: a language tag such as de or pt-BR, or \"\" for the browser's")?
                        .to_string()
                }
                "exact" => {
                    let ids = v.as_array().ok_or("exact: a list of theme ids")?;
                    a.exact = ids
                        .iter()
                        .map(|i| i.as_str().filter(|s| valid_id(s)).map(str::to_string).ok_or("exact: a list of theme ids"))
                        .collect::<Result<_, _>>()?;
                    if a.exact.len() > MAX_PARTED {
                        return Err(format!("exact: at most {MAX_PARTED} themes"));
                    }
                }
                "parts" => {
                    let by_theme = v.as_object().ok_or("parts: an object of themes")?;
                    for (id, parts) in by_theme {
                        if !valid_id(id) {
                            return Err(format!("parts: {id:?} is not a theme id"));
                        }
                        if parts.is_null() {
                            a.parts.remove(id);
                            continue;
                        }
                        let parts = parts.as_object().ok_or("parts: each theme's parts are an object")?;
                        if parts.len() > MAX_PARTS {
                            return Err(format!("parts: at most {MAX_PARTS} for a theme"));
                        }
                        let mut kept = BTreeMap::new();
                        for (k, c) in parts {
                            if !own_key(k) {
                                return Err(format!("parts: {k:?} is not one of Candela's own keys"));
                            }
                            let c = c.as_str().and_then(colour::normalise).ok_or_else(|| format!("parts: {k} is not a colour"))?;
                            kept.insert(k.clone(), c);
                        }
                        if kept.is_empty() {
                            a.parts.remove(id);
                        } else {
                            a.parts.insert(id.clone(), kept);
                        }
                    }
                    if a.parts.len() > MAX_PARTED {
                        return Err(format!("parts: at most {MAX_PARTED} themes"));
                    }
                }
                _ => return Err(format!("unknown setting {key:?}")),
            }
        }
        if a.light_from == a.dark_from {
            return Err(format!("light_from and dark_from: two different times, not {} both", a.light_from));
        }
        Ok(a)
    }
}

/// Whether `s` is empty or reads as a language tag: a language of two or three
/// letters, then parts of letters and digits after hyphens (`de`, `pt-BR`).
pub fn language_tag(s: &str) -> bool {
    if s.is_empty() {
        return true;
    }
    let mut parts = s.split('-');
    let lang = parts.next().unwrap_or_default();
    s.len() <= 35
        && (2..=3).contains(&lang.len())
        && lang.bytes().all(|b| b.is_ascii_lowercase())
        && parts.all(|p| (1..=8).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_alphanumeric()))
}

/// A time of day as `HH:MM` (24 hours), written the same way whatever the input
/// had (`7:05` gives `07:05`); `None` for anything else.
pub fn time_of_day(s: &str) -> Option<String> {
    let (h, m) = s.split_once(':')?;
    let digits = |x: &str, len: std::ops::RangeInclusive<usize>| len.contains(&x.len()) && x.bytes().all(|b| b.is_ascii_digit());
    if !digits(h, 1..=2) || !digits(m, 2..=2) {
        return None;
    }
    let (h, m): (u8, u8) = (h.parse().ok()?, m.parse().ok()?);
    (h < 24 && m < 60).then(|| format!("{h:02}:{m:02}"))
}

/// Candela's own colour keys (`candela.*`), which parts are saved as.
fn own_key(k: &str) -> bool {
    k.starts_with("candela.") && super::known_key(k)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn body(v: Value) -> Map<String, Value> {
        v.as_object().unwrap().clone()
    }

    #[test]
    fn settings_change_by_parts_and_wrong_ones_are_refused() {
        let a = Appearance::default();
        let exists = |id: &str| ["dracula", "candela-light", "candela-dark", "mine"].contains(&id);
        let p = a
            .patched(
                &body(json!({"mode": "dark", "dark": "dracula", "accent": "graphite", "density": "compact",
                    "parts": {"dracula": {"candela.accent": "#f0f", "candela.stage.background": "#000000"}},
                    "exact": ["mine"], "custom_css": false, "lighting_from_theme": true})),
                exists,
            )
            .unwrap();
        assert_eq!((p.mode, p.dark.as_str(), p.accent, p.density), (Mode::Dark, "dracula", Accent::Graphite, Density::Compact));
        assert_eq!(p.parts["dracula"]["candela.accent"], "#ff00ffff");
        assert!(p.exact.contains("mine") && !p.custom_css && p.lighting_from_theme);
        assert_eq!(p.language, "");
        assert_eq!(p.patched(&body(json!({"language": "pt-BR"})), exists).unwrap().language, "pt-BR");
        assert_eq!(p.patched(&body(json!({"language": ""})), exists).unwrap().language, "");
        let p2 = p.patched(&body(json!({"parts": {"dracula": null}})), exists).unwrap();
        assert!(p2.parts.is_empty());
        for bad in [
            json!({"mode": "sepia"}),
            json!({"light_from": "7"}),
            json!({"light_from": "24:00"}),
            json!({"dark_from": "19:60"}),
            json!({"dark_from": "19:5"}),
            json!({"dark_from": "-1:00"}),
            json!({"dark_from": 1900}),
            json!({"light_from": "19:00"}),
            json!({"light_from": "08:00", "dark_from": "8:00"}),
            json!({"light": "nope"}),
            json!({"light": 3}),
            json!({"accent": "red"}),
            json!({"parts": {"dracula": {"editor.background": "#000"}}}),
            json!({"parts": {"dracula": {"candela.accent": "url(x)"}}}),
            json!({"parts": {"Bad Id": {}}}),
            json!({"exact": ["../x"]}),
            json!({"custom_css": "yes"}),
            json!({"colour": "red"}),
            json!({"language": "German"}),
            json!({"language": "de_DE"}),
            json!({"language": 7}),
        ] {
            assert!(a.patched(&body(bad.clone()), exists).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_time_mode_has_a_light_and_a_dark_start() {
        let a = Appearance::default();
        assert_eq!((a.light_from.as_str(), a.dark_from.as_str()), ("07:00", "19:00"));
        let exists = |_: &str| true;
        let p = a.patched(&body(json!({"mode": "time", "light_from": "6:30", "dark_from": "21:15"})), exists).unwrap();
        assert_eq!((p.mode, p.light_from.as_str(), p.dark_from.as_str()), (Mode::Time, "06:30", "21:15"));
        // Light over midnight is allowed: a night shift's day.
        let night = p.patched(&body(json!({"light_from": "22:00", "dark_from": "06:00"})), exists).unwrap();
        assert_eq!((night.light_from.as_str(), night.dark_from.as_str()), ("22:00", "06:00"));
        // The two times swapped in one change.
        let swapped = p.patched(&body(json!({"light_from": "21:15", "dark_from": "06:30"})), exists).unwrap();
        assert_eq!((swapped.light_from.as_str(), swapped.dark_from.as_str()), ("21:15", "06:30"));
        let text = serde_json::to_value(&p).unwrap();
        assert_eq!((&text["mode"], &text["light_from"], &text["dark_from"]), (&json!("time"), &json!("06:30"), &json!("21:15")));
        // The reset goes back to like the system and keeps the times.
        let mut r = p.clone();
        r.reset();
        assert_eq!((r.mode, r.light_from.as_str(), r.dark_from.as_str()), (Mode::System, "06:30", "21:15"));
        for (s, want) in [("00:00", Some("00:00")), ("23:59", Some("23:59")), ("7:05", Some("07:05")), ("007:00", None), ("7:5", None), ("ab:cd", None), ("", None), ("12:00:00", None)] {
            assert_eq!(time_of_day(s).as_deref(), want, "{s}");
        }
    }

    #[test]
    fn reset_goes_back_to_what_cant_hide_anything() {
        let mut a = Appearance {
            mode: Mode::Dark,
            light: "mine".into(),
            dark: "dracula".into(),
            accent: Accent::Lighting,
            custom_css: true,
            ..Appearance::default()
        };
        a.parts.insert("candela-dark".into(), BTreeMap::from([("candela.text".into(), "#000000ff".into())]));
        a.parts.insert("dracula".into(), BTreeMap::from([("candela.text".into(), "#000000ff".into())]));
        a.reset();
        assert_eq!((a.mode, a.light.as_str(), a.dark.as_str(), a.accent), (Mode::System, DEFAULT_LIGHT, DEFAULT_DARK, Accent::Theme));
        assert!(!a.custom_css);
        assert_eq!(a.parts.keys().collect::<Vec<_>>(), ["dracula"]);
    }

    #[test]
    fn a_hand_edited_file_is_cleaned() {
        let a: Appearance = serde_json::from_value(json!({
            "light": "../../etc", "dark": "dracula", "mode": "time", "light_from": "25:00", "dark_from": "19:00",
            "parts": {"dracula": {"candela.text": "red", "candela.line": "#123", "evil": "#000"}, "Bad": {"candela.text": "#000"}}
        }))
        .unwrap();
        let a = a.sanitised();
        assert_eq!((a.light.as_str(), a.dark.as_str()), (DEFAULT_LIGHT, "dracula"));
        assert_eq!((a.mode, a.light_from.as_str(), a.dark_from.as_str()), (Mode::Time, DEFAULT_LIGHT_FROM, DEFAULT_DARK_FROM));
        let same: Appearance = serde_json::from_value(json!({"light_from": "08:00", "dark_from": "08:00"})).unwrap();
        assert_eq!(same.sanitised().light_from, DEFAULT_LIGHT_FROM);
        assert_eq!(a.parts.len(), 1);
        assert_eq!(a.parts["dracula"], BTreeMap::from([("candela.line".to_string(), "#112233ff".to_string())]));
        // The defaults, from an empty object.
        assert_eq!(serde_json::from_value::<Appearance>(json!({})).unwrap(), Appearance::default());
    }
}
