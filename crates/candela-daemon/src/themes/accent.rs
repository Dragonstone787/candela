//! The accent colour on the LEDs: what effects in the accent colour draw in
//! ([`LayerSpec::accent`]), and what a device that only takes still colours falls
//! back on while its lighting moves ([`Engine::one_colour`]), or shows all the time
//! when that is chosen for it ([`crate::config::StillShows`]).
//!
//! It is the website's accent (Settings → Appearance), which the service finds by
//! itself, as no page need be open: the theme for light or for dark by the mode, and
//! that theme's own accent, Windows', white for graphite, or the main colour of the
//! lighting. The page then moves its accent until it reads well as text; LEDs need
//! the opposite ([`for_leds`]).
//!
//! A change of the appearance settings or the themes works it out again at once
//! (`api.rs`). What else it depends on, a thread of its own ([`spawn`]) follows while
//! something shows it: changes of the lighting wake it, and the clock and Windows'
//! settings, which tell nobody, it looks at every few seconds. The open pages hear of
//! a new accent, and of the lighting's main colour for their own accent "My
//! lighting" (docs/design/ui-plan.md, 6.8). That comes from the scene, not from the
//! LEDs: it changes with the effect or the profile, never with each frame.
//!
//! [`LayerSpec::accent`]: candela_core::scene::LayerSpec::accent
//! [`Engine::one_colour`]: candela_core::Engine::one_colour

use super::appearance::{Accent, Appearance, DEFAULT_DARK, DEFAULT_LIGHT, Mode};
use super::colour::{self, Rgba, Use};
use super::system::{self, SystemAppearance};
use super::{Colors, Theme, api};
use crate::render::Wake;
use crate::state::{AppState, lock};
use crate::supervise;
use candela_core::Rgb;
use candela_core::main_colour::main_colour;
use candela_games::{LocalTime, TimeWindow};
use std::collections::BTreeMap;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// How often the clock and Windows' settings are looked at while the LEDs show the
/// accent.
const LOOK: Duration = Duration::from_secs(3);
/// The least time between two looks: a colour being dragged changes the lighting many
/// times a second.
const PAUSE: Duration = Duration::from_millis(500);
/// With nothing showing the accent, the thread waits until it is woken.
const ASLEEP: Duration = Duration::from_secs(3600);

const WHITE: Rgba = Rgba {
    r: 1.0,
    g: 1.0,
    b: 1.0,
    a: 1.0,
};

/// What the service keeps of the accent.
#[derive(Default)]
pub struct Follow {
    /// Wakes the thread: the lighting changed.
    pub wake: Wake,
    /// The accent last worked out, and what from. Held while it is worked out and
    /// handed to the engine, so an older one never comes after a newer.
    last: Mutex<Option<(Sources, Rgb)>>,
    /// What the open pages were last sent ([`api::appearance_changed`]).
    pub(super) told: Mutex<Option<Told>>,
}

/// What the pages are told of the accent: the lighting's main colour, and the accent
/// for LEDs.
pub(super) type Told = (Option<Rgb>, Rgb);

/// All that decides the accent, but for the colours in the themes.
#[derive(Clone, PartialEq)]
pub(super) struct Sources {
    settings: Appearance,
    pub system: SystemAppearance,
    /// The theme for dark shows.
    dark: bool,
    /// The main colour of the lighting. Layers in the accent colour don't count, so
    /// the accent never follows itself.
    pub lighting: Option<Rgb>,
    /// The store's count of changes.
    themes: u64,
}

impl Sources {
    fn now(s: &AppState) -> Self {
        let settings = lock(&s.config).appearance.clone().sanitised();
        let system = system::read();
        Self {
            dark: dark_shows(&settings, &system, crate::gamelog::local_now()),
            lighting: main_colour(lock(&s.engine).scene()),
            themes: s.themes.generation(),
            settings,
            system,
        }
    }

    /// The accent as the website has it, before it makes it readable. An accent from
    /// Windows or the lighting that there isn't is the theme's; a theme that is gone,
    /// Candela Light or Dark.
    fn accent(&self, theme: impl Fn(&str) -> Option<Theme>) -> Rgba {
        let outside = match self.settings.accent {
            Accent::Theme => None,
            Accent::Windows => self.system.accent.as_deref().and_then(colour::parse),
            Accent::Graphite => Some(WHITE),
            Accent::Lighting => self.lighting.and_then(|c| colour::parse(&c.to_hex())),
        };
        let a = &self.settings;
        let ids = if self.dark {
            [&a.dark, DEFAULT_DARK]
        } else {
            [&a.light, DEFAULT_LIGHT]
        };
        outside
            .or_else(|| {
                ids.into_iter()
                    .find_map(|id| theme(id).map(|t| of_theme(&t, a.parts.get(id))))
            })
            .unwrap_or(WHITE)
    }
}

/// Whether the theme for dark shows on this PC (`shownKind` in
/// `web/js/theme/appearance.js`).
fn dark_shows(a: &Appearance, system: &SystemAppearance, now: LocalTime) -> bool {
    match a.mode {
        Mode::Light => false,
        Mode::Dark => true,
        // Not known anywhere but on Windows: light, as in a browser that doesn't know.
        Mode::System => system.dark == Some(true),
        Mode::Time => {
            let light = TimeWindow {
                from: a.light_from.clone(),
                to: a.dark_from.clone(),
                days: Vec::new(),
            };
            !light.contains(now)
        }
    }
}

/// The VS Code keys a theme's accent is looked for in when it has none of Candela's
/// own (`MAP.accent` in `web/js/theme/engine.js`).
const KEYS: [&str; 6] = [
    "button.background",
    "activityBarBadge.background",
    "progressBar.background",
    "focusBorder",
    "textLink.foreground",
    "list.highlightForeground",
];

/// The colours of OK, a warning and a problem: OKLCH hues within 18° of 145, 75 and 25.
fn is_status(c: Rgba) -> bool {
    let [_, chroma, hue] = colour::oklch(c);
    let gap = |h: f64| (hue - h).abs().min(360.0 - (hue - h).abs());
    chroma > 0.08 && [145.0, 75.0, 25.0].into_iter().any(|h| gap(h) < 18.0)
}

/// A theme's accent, with the user's changed `parts`, as the website finds it
/// (`resolve` in `web/js/theme/engine.js`; `web/test/fixtures/theme-accents.json`
/// holds both to it): Candela's own key, else the first of [`KEYS`] that is coloured
/// and no status colour, else the first that is coloured, else the palette's most used
/// colour, else a blue.
fn of_theme(theme: &Theme, parts: Option<&BTreeMap<String, String>>) -> Rgba {
    let mut colors: Colors = theme.colors.clone();
    for (key, value) in parts.into_iter().flatten() {
        colors.set(key, value.clone());
    }
    let get = |key: &str| colors.get(key).and_then(colour::parse);
    if let Some(own) = get("candela.accent") {
        return Rgba { a: 1.0, ..own };
    }
    // What a see-through colour lies on: near enough to the card the page lays it on.
    let ground = ["candela.canvas", "editor.background"]
        .into_iter()
        .find_map(get);
    let ground = ground.unwrap_or(if theme.kind.is_dark() {
        Rgba {
            r: 0.12,
            g: 0.12,
            b: 0.12,
            a: 1.0,
        }
    } else {
        WHITE
    });
    let coloured: Vec<Rgba> = KEYS
        .into_iter()
        .filter_map(get)
        .filter(|c| c.a >= 0.3)
        .map(|c| colour::over(c, ground))
        .filter(|&c| colour::oklch(c)[1] >= 0.05)
        .collect();
    if let Some(&c) = coloured
        .iter()
        .find(|&&c| !is_status(c))
        .or(coloured.first())
    {
        return c;
    }
    let palette = match &theme.palette[..] {
        [] => colour::harvest(colors.iter().map(|(_, value)| Use {
            value,
            syntax: false,
        })),
        kept => kept.to_vec(),
    };
    palette
        .iter()
        .filter_map(|s| colour::parse(&s.hex).map(|c| (s.count, c)))
        .filter(|&(_, c)| colour::oklch(c)[1] > 0.08 && !is_status(c))
        // Of those used as often, the page takes the first round the colour wheel.
        .min_by(|(n, c), (m, d)| {
            m.cmp(n)
                .then(colour::oklch(*c)[2].total_cmp(&colour::oklch(*d)[2]))
        })
        .map_or_else(
            || {
                colour::from_oklch(
                    if colour::oklch(ground)[0] < 0.6 {
                        0.72
                    } else {
                        0.52
                    },
                    0.15,
                    255.0,
                )
            },
            |(_, c)| c,
        )
}

/// The least HSV saturation of the accent on LEDs, which show a pastel as white with a
/// tinge.
const SATURATION: f64 = 0.85;
/// Under this OKLCH chroma a colour has no hue to keep.
const HUELESS: f64 = 0.04;

/// An accent made for LEDs: its hue, at full brightness and strongly saturated. One
/// without a hue is white.
pub(crate) fn for_leds(c: Rgba) -> Rgb {
    if colour::oklch(c)[1] < HUELESS {
        return Rgb::WHITE;
    }
    let (least, most) = (c.r.min(c.g).min(c.b), c.r.max(c.g).max(c.b));
    let saturation = ((most - least) / most).max(SATURATION);
    let channel = |v: f64| (255.0 * (1.0 - saturation * (most - v) / (most - least))).round() as u8;
    Rgb::new(channel(c.r), channel(c.g), channel(c.b))
}

/// The accent for LEDs now, and what it came from. The engine gets it if the lighting
/// shows it. The theme is only read when something changed, or when asked to `read` it.
pub(super) fn now(s: &AppState, read: bool) -> (Sources, Rgb) {
    let mut last = lock(&s.themes.accent.last);
    let sources = Sources::now(s);
    let accent = match &*last {
        Some((same, accent)) if *same == sources && !read => *accent,
        _ => for_leds(sources.accent(|id| s.themes.get(id).map(|e| e.theme))),
    };
    let mut engine = lock(&s.engine);
    if engine.wants_accent() {
        engine.set_accent(Some(accent));
    }
    drop(engine);
    *last = Some((sources.clone(), accent));
    (sources, accent)
}

/// Works the accent out again, and tells the open pages if it changed.
pub(super) fn again(s: &AppState) {
    let (sources, accent) = now(s, false);
    let pages = s.live_clients.load(Ordering::Relaxed) > 0;
    if pages && *lock(&s.themes.accent.told) != Some((sources.lighting, accent)) {
        api::appearance_changed(s);
    }
}

/// [`again`], while something shows the accent: the LEDs, or open pages whose own
/// accent follows the lighting. Returns whether the LEDs do.
fn look(s: &AppState) -> bool {
    let on_leds = lock(&s.engine).wants_accent();
    let follows = || lock(&s.config).appearance.accent == Accent::Lighting;
    if on_leds || (s.live_clients.load(Ordering::Relaxed) > 0 && follows()) {
        again(s);
    }
    on_leds
}

/// Follows the accent from a thread of its own. The engine has it before this
/// returns, so no frame at start is in the colours it stands in for.
pub fn spawn(state: Arc<AppState>) {
    look(&state);
    let spawned = std::thread::Builder::new()
        .name("accent".into())
        .spawn(move || run(&state));
    if let Err(e) = spawned {
        tracing::warn!("cannot start the accent thread: {e}");
    }
}

fn run(state: &AppState) {
    let wake = &state.themes.accent.wake;
    let mut guard = supervise::Guard::new("the accent thread");
    while !state.shutdown.load(Ordering::Relaxed) {
        wake.clear();
        let round = guard.run(|| if look(state) { LOOK } else { ASLEEP });
        std::thread::sleep(PAUSE);
        wake.wait(round.unwrap_or_else(|pause| pause));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use crate::themes::store;
    use candela_core::effects::EffectSpec;
    use candela_core::layout::Placement;
    use candela_core::scene::{LayerSpec, SceneSpec};
    use candela_core::{Calibration, DeviceKind, EngineDevice, OutputMode, ZoneInfo, ZoneLayout};
    use serde_json::{Value, json};
    use std::time::Instant;

    fn rgb(hex: &str) -> Rgb {
        Rgb::from_hex(hex).unwrap()
    }
    fn theme(json: Value) -> Theme {
        serde_json::from_value(json).unwrap()
    }
    fn shipped(id: &str) -> Option<Theme> {
        store::builtin(id).map(|e| e.theme.clone())
    }

    /// Each shipped theme, and one for every other way an accent is found, with the
    /// accent found here; the website's test (`web/test/theme-engine.test.js`) finds
    /// it with the page's engine. `UPDATE_GOLDEN=1` writes the file again.
    #[test]
    fn a_theme_gives_the_accent_the_website_finds() {
        let made = |what: &str, kind: &str, colors: Value| json!({ "name": what, "type": kind, "colors": colors });
        let palette = json!([
            { "hex": "#101014", "count": 30, "syntax": false },
            { "hex": "#50fa7b", "count": 12, "syntax": true },
            { "hex": "#bd93f9", "count": 7, "syntax": true },
            { "hex": "#8be9fd", "count": 7, "syntax": true },
            { "hex": "#ff79c6", "count": 6, "syntax": true },
        ]);
        let mut from_palette = made(
            "The palette's most used, no status colour, the first round the wheel",
            "dark",
            json!({ "editor.background": "#101014" }),
        );
        from_palette["palette"] = palette;
        let own = [
            made(
                "Its own accent, opaque",
                "dark",
                json!({ "candela.accent": "#ff880080", "button.background": "#3f7bff" }),
            ),
            made(
                "A grey button",
                "dark",
                json!({ "button.background": "#444446", "activityBarBadge.background": "#3f7bff" }),
            ),
            made(
                "A green button and a blue focus ring",
                "light",
                json!({ "button.background": "#238636", "focusBorder": "#0969da" }),
            ),
            made(
                "Status colours only",
                "dark",
                json!({ "button.background": "#238636", "textLink.foreground": "#f85149" }),
            ),
            made(
                "A button too faint to count",
                "dark",
                json!({ "button.background": "#ff00ff40", "focusBorder": "#3f7bff" }),
            ),
            made(
                "A see-through button",
                "light",
                json!({ "editor.background": "#ffffff", "button.background": "#3f7bff80" }),
            ),
            from_palette,
            made(
                "The colours' most used",
                "light",
                json!({ "editor.background": "#fafafa", "terminal.ansiBlue": "#2f5bff", "charts.blue": "#2f5bff", "charts.purple": "#8250df" }),
            ),
            made(
                "No colour, dark",
                "dark",
                json!({ "editor.background": "#202020", "button.background": "#808080" }),
            ),
            made(
                "No colour, light",
                "light",
                json!({ "editor.background": "#f0f0f0" }),
            ),
        ];
        let found = |t: &Theme, parts: Option<&BTreeMap<String, String>>| {
            let accent = of_theme(t, parts);
            json!({ "accent": colour::hex6(accent), "leds": for_leds(accent) })
        };
        let row = |mut head: Value, found: Value| {
            head.as_object_mut()
                .unwrap()
                .extend(found.as_object().unwrap().clone());
            head
        };
        let store = store::Store::new(std::env::temp_dir().join("candela-no-themes"));
        let mut rows: Vec<Value> = store
            .list()
            .themes
            .iter()
            .map(|e| row(json!({ "id": e.id }), found(&e.theme, None)))
            .collect();
        rows.extend(
            own.iter()
                .map(|t| row(json!({ "theme": t }), found(&theme(t.clone()), None))),
        );
        let parts = BTreeMap::from([("candela.accent".to_string(), "#00c8ffff".to_string())]);
        rows.push(row(
            json!({ "id": "dracula", "parts": &parts }),
            found(&shipped("dracula").unwrap(), Some(&parts)),
        ));

        let text = serde_json::to_string_pretty(&rows).unwrap() + "\n";
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../web/test/fixtures/theme-accents.json");
        if std::env::var_os("UPDATE_GOLDEN").is_some() {
            std::fs::write(&path, &text).unwrap();
        }
        assert_eq!(
            std::fs::read_to_string(&path).unwrap_or_default(),
            text,
            "UPDATE_GOLDEN=1 writes it again"
        );
    }

    #[test]
    fn leds_get_the_hue_bright_and_strong() {
        let leds = |hex: &str| for_leds(colour::parse(hex).unwrap()).to_hex();
        // Candela's own blues, for dark and for light: the same hue, no pastel, no shade.
        assert_eq!(
            (leds("#5b9bff"), leds("#2a5fd6")),
            ("#267bff".into(), "#2669ff".into())
        );
        assert_eq!(
            leds("#a3004c"),
            "#ff0077",
            "saturated already: only brighter"
        );
        assert_eq!(
            leds("#ebbcba"),
            "#ff2f26",
            "a pale rose is a red with white in it"
        );
        for (none, why) in [
            ("#ffffff", "white stays white"),
            ("#8a8a8c", "a grey"),
            ("#000000", "black is no light"),
            ("#1b1b1d", "ink"),
        ] {
            assert_eq!(leds(none), "#ffffff", "{why}");
        }
    }

    fn sources(settings: Value) -> Sources {
        let settings = serde_json::from_value(settings).unwrap();
        Sources {
            settings,
            system: SystemAppearance::default(),
            dark: false,
            lighting: None,
            themes: 0,
        }
    }

    #[test]
    fn each_accent_setting_has_its_colour() {
        let hex = |s: &Sources| colour::hex6(s.accent(shipped));
        let mut s = sources(json!({ "light": "github-light", "dark": "dracula" }));
        assert_eq!(hex(&s), "#0969da", "the theme for light");
        s.dark = true;
        assert_eq!(hex(&s), "#ff79c6", "the theme for dark");
        s.settings.parts.insert(
            "dracula".into(),
            [("candela.accent".into(), "#00c8ffff".into())].into(),
        );
        assert_eq!(hex(&s), "#00c8ff", "as the user changed it");
        // Windows' accent, the theme's where that isn't known.
        s.settings.accent = Accent::Windows;
        assert_eq!(hex(&s), "#00c8ff");
        s.system.accent = Some("#e81123ff".into());
        assert_eq!(hex(&s), "#e81123");
        // The lighting's main colour, the theme's when it has none.
        s.settings.accent = Accent::Lighting;
        assert_eq!(hex(&s), "#00c8ff");
        s.lighting = Some(rgb("#00ff40"));
        assert_eq!(hex(&s), "#00ff40");
        s.settings.accent = Accent::Graphite;
        assert_eq!(for_leds(s.accent(shipped)), Rgb::WHITE);
        // A theme that is gone: Candela's own.
        let mut gone = sources(json!({ "light": "deleted", "dark": "deleted" }));
        assert_eq!(hex(&gone), "#2a5fd6");
        gone.dark = true;
        assert_eq!(hex(&gone), "#5b9bff");
    }

    #[test]
    fn light_or_dark_goes_by_the_mode() {
        let shows = |settings: Value, dark: Option<bool>, (hour, minute): (u8, u8)| {
            let system = SystemAppearance {
                dark,
                ..Default::default()
            };
            dark_shows(
                &serde_json::from_value(settings).unwrap(),
                &system,
                LocalTime::new(0, hour, minute),
            )
        };
        assert!(!shows(json!({ "mode": "light" }), Some(true), (23, 0)));
        assert!(shows(json!({ "mode": "dark" }), Some(false), (12, 0)));
        for (windows, dark) in [(Some(true), true), (Some(false), false), (None, false)] {
            assert_eq!(
                shows(json!({ "mode": "system" }), windows, (12, 0)),
                dark,
                "{windows:?}"
            );
        }
        let day = json!({ "mode": "time", "light_from": "07:00", "dark_from": "19:30" });
        for (at, dark) in [
            ((6, 59), true),
            ((7, 0), false),
            ((19, 29), false),
            ((19, 30), true),
            ((0, 0), true),
        ] {
            assert_eq!(shows(day.clone(), Some(!dark), at), dark, "{at:?}");
        }
        // Light over midnight.
        let night = json!({ "mode": "time", "light_from": "20:00", "dark_from": "06:00" });
        for (at, dark) in [
            ((19, 59), true),
            ((20, 0), false),
            ((0, 0), false),
            ((6, 0), true),
        ] {
            assert_eq!(shows(night.clone(), None, at), dark, "{at:?}");
        }
    }

    /// A service without its threads, and with a lamp.
    struct Service {
        state: Arc<AppState>,
        dir: std::path::PathBuf,
    }

    impl Service {
        fn new(name: &str, output: OutputMode) -> Self {
            let dir =
                std::env::temp_dir().join(format!("candela-accent-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let state = AppState::new(
                Config::default(),
                dir.join("config.json"),
                Default::default(),
            );
            lock(&state.engine).set_devices(vec![EngineDevice {
                id: "lamp".into(),
                kind: DeviceKind::LedStrip,
                zones: vec![ZoneInfo::new("Lamp", 4, ZoneLayout::Linear)],
                placement: Placement::default(),
                parts: Vec::new(),
                output,
                calibration: Calibration::default(),
                reactions: true,
            }]);
            Self { state, dir }
        }

        fn light(&self, layers: Vec<LayerSpec>) {
            lock(&self.state.engine)
                .set_scene(SceneSpec {
                    layers,
                    ..Default::default()
                })
                .unwrap();
        }

        /// Changes the settings as `PUT /api/appearance` does.
        fn set(&self, change: impl FnOnce(&mut Appearance)) {
            change(&mut lock(&self.state.config).appearance);
            api::appearance_changed(&self.state);
        }

        fn accent(&self) -> Option<String> {
            lock(&self.state.engine).accent().map(Rgb::to_hex)
        }

        fn one_colour(&self) -> Option<String> {
            lock(&self.state.engine).one_colour(0).map(Rgb::to_hex)
        }
    }

    impl Drop for Service {
        fn drop(&mut self) {
            self.state.shutdown.store(true, Ordering::SeqCst);
            self.state.themes.accent.wake.wake();
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn layer(effect: Value) -> LayerSpec {
        LayerSpec::new("layer", serde_json::from_value(effect).unwrap())
    }
    fn solid(hex: &str) -> LayerSpec {
        LayerSpec::new("layer", EffectSpec::Solid { color: rgb(hex) })
    }
    fn in_accent(l: LayerSpec) -> LayerSpec {
        LayerSpec { accent: true, ..l }
    }
    const ORDINARY: OutputMode = OutputMode::Live { max_fps: 60.0 };
    const STILL_ONLY: OutputMode = OutputMode::Still {
        min_interval_ms: 1000,
    };

    #[test]
    fn nothing_is_worked_out_while_nothing_shows_the_accent() {
        let s = Service::new("idle", ORDINARY);
        s.light(vec![
            solid("#ff0000"),
            in_accent(layer(json!({ "type": "spectrum_cycle" }))),
        ]);
        assert!(!look(&s.state));
        assert!(lock(&s.state.themes.accent.last).is_none());
        // The settings page may ask; the engine isn't bothered.
        assert_eq!(api::appearance_view(&s.state)["led_accent"], "#2669ff");
        assert_eq!(s.accent(), None);
        s.light(vec![in_accent(solid("#ff0000"))]);
        assert!(look(&s.state));
        assert_eq!(s.accent().as_deref(), Some("#2669ff"));
    }

    #[test]
    fn the_accent_follows_the_settings_the_themes_and_the_clock() {
        let s = Service::new("settings", ORDINARY);
        s.light(vec![in_accent(solid("#ff0000"))]);
        s.set(|a| a.mode = Mode::Dark);
        assert_eq!(
            s.accent().as_deref(),
            Some("#267bff"),
            "Candela Dark's, at once"
        );
        s.set(|a| a.dark = "dracula".into());
        assert_eq!(s.accent().as_deref(), Some("#ff26a3"));
        s.set(|a| a.accent = Accent::Graphite);
        assert_eq!(s.accent().as_deref(), Some("#ffffff"));

        // A theme of the user's, then changed.
        let mine = |accent: &str| {
            theme(json!({ "name": "Mine", "type": "dark", "colors": { "candela.accent": accent } }))
        };
        s.state.themes.put("mine", mine("#00c800")).unwrap();
        s.set(|a| {
            a.accent = Accent::Theme;
            a.dark = "mine".into();
        });
        assert_eq!(s.accent().as_deref(), Some("#00ff00"));
        s.state.themes.put("mine", mine("#c80000")).unwrap();
        api::themes_changed(&s.state);
        assert_eq!(s.accent().as_deref(), Some("#ff0000"));
        s.state.themes.delete("mine").unwrap();
        api::theme_gone(&s.state, "mine");
        assert_eq!(s.accent().as_deref(), Some("#267bff"), "Candela Dark again");

        // By time: nothing tells the service, the next look sees it.
        let now = crate::gamelog::local_now().minute;
        let clock = |minutes: u16| format!("{:02}:{:02}", minutes / 60 % 24, minutes % 60);
        {
            let a = &mut lock(&s.state.config).appearance;
            a.mode = Mode::Time;
            (a.light_from, a.dark_from) = (clock(now + 1380), clock(now + 60));
        }
        assert!(look(&s.state));
        assert_eq!(s.accent().as_deref(), Some("#2669ff"), "day");
        {
            let a = &mut lock(&s.state.config).appearance;
            (a.light_from, a.dark_from) = (clock(now + 60), clock(now + 1380));
        }
        assert!(look(&s.state));
        assert_eq!(s.accent().as_deref(), Some("#267bff"), "night");
    }

    /// "My lighting" is the main colour of the layers with colours of their own: those in
    /// the accent colour would follow themselves.
    #[test]
    fn my_lighting_never_follows_itself() {
        let s = Service::new("circle", ORDINARY);
        s.set(|a| a.accent = Accent::Lighting);
        s.light(vec![solid("#c80000"), in_accent(solid("#0000ff"))]);
        assert!(look(&s.state));
        assert_eq!(s.accent().as_deref(), Some("#ff0000"));
        s.light(vec![solid("#00c800"), in_accent(solid("#0000ff"))]);
        for _ in 0..3 {
            assert!(look(&s.state));
            assert_eq!(s.accent().as_deref(), Some("#00ff00"), "and it stays");
        }
        s.light(vec![in_accent(solid("#0000ff"))]);
        assert!(look(&s.state));
        assert_eq!(
            s.accent().as_deref(),
            Some("#2669ff"),
            "nothing to follow: the theme's"
        );
    }

    #[test]
    fn a_still_only_device_falls_back_on_the_accent() {
        let s = Service::new("still", STILL_ONLY);
        // No layer in the accent colour, and a moving effect with a colour of its own.
        s.light(vec![layer(
            json!({ "type": "breathing", "colors": ["#00ff40"] }),
        )]);
        assert!(look(&s.state), "the device is reason enough");
        assert_eq!(s.one_colour().as_deref(), Some("#00ff40"));
        s.light(vec![layer(json!({ "type": "rainbow_wave" }))]);
        assert_eq!(s.one_colour().as_deref(), Some("#2669ff"));
        let revision = lock(&s.state.engine).revision();
        s.set(|a| a.mode = Mode::Dark);
        assert_eq!(s.one_colour().as_deref(), Some("#267bff"));
        assert!(
            lock(&s.state.engine).revision() > revision,
            "the render loop hears of it"
        );
    }

    /// It may be what was chosen for the device, whatever lights it.
    #[test]
    fn a_still_only_device_has_the_accent_also_when_nothing_lights_it() {
        let s = Service::new("unlit", STILL_ONLY);
        s.light(vec![]);
        assert!(look(&s.state));
        assert_eq!(s.accent().as_deref(), Some("#2669ff"));
        let revision = lock(&s.state.engine).revision();
        s.set(|a| a.mode = Mode::Dark);
        assert_eq!(s.accent().as_deref(), Some("#267bff"));
        assert!(lock(&s.state.engine).revision() > revision);
    }

    #[test]
    fn the_engine_has_the_accent_before_the_first_frame() {
        let s = Service::new("start", ORDINARY);
        s.light(vec![in_accent(solid("#ff0000"))]);
        spawn(Arc::clone(&s.state));
        assert_eq!(s.accent().as_deref(), Some("#2669ff"));
    }

    #[test]
    fn the_thread_follows_what_starts_to_show_the_accent() {
        let s = Service::new("thread", ORDINARY);
        s.light(vec![solid("#ff0000")]);
        spawn(Arc::clone(&s.state));
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(s.accent(), None);
        s.light(vec![in_accent(solid("#ff0000"))]);
        let end = Instant::now() + Duration::from_secs(30);
        while s.accent().is_none() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(s.accent().as_deref(), Some("#2669ff"));
    }

    /// The appearance messages sent so far: the lighting's colour and the accent.
    fn told(rx: &mut tokio::sync::broadcast::Receiver<crate::state::Live>) -> Vec<[Value; 2]> {
        let mut out = Vec::new();
        while let Ok(message) = rx.try_recv() {
            if let crate::state::Live::Text(text) = message {
                let v: Value = serde_json::from_str(&text).unwrap();
                if v["type"] == "appearance" {
                    out.push(["lighting", "led_accent"].map(|k| v["appearance"][k].clone()));
                }
            }
        }
        out
    }

    #[test]
    fn open_pages_hear_of_another_accent_once() {
        let s = Service::new("pages", ORDINARY);
        let mut rx = s.state.live.subscribe();
        s.state.live_clients.fetch_add(1, Ordering::Relaxed);
        // The accent is the theme's and nothing shows it: the lighting tells nothing.
        s.light(vec![solid("#3f7bff")]);
        look(&s.state);
        assert!(told(&mut rx).is_empty());
        // The page's own accent follows the lighting.
        s.set(|a| a.accent = Accent::Lighting);
        assert_eq!(told(&mut rx), [["#3f7bff", "#266aff"]]);
        look(&s.state);
        assert!(told(&mut rx).is_empty(), "the pages know it");
        s.light(vec![solid("#ff2a00")]);
        look(&s.state);
        look(&s.state);
        assert_eq!(told(&mut rx), [["#ff2a00", "#ff2a00"]]);
        // A change that keeps the colour, such as the brightness.
        lock(&s.state.engine).set_master_brightness(0.5);
        look(&s.state);
        assert!(told(&mut rx).is_empty());
        // A rainbow has no main colour: the theme's accent.
        s.light(vec![layer(json!({ "type": "rainbow_wave" }))]);
        look(&s.state);
        assert_eq!(told(&mut rx), [[Value::Null, "#2669ff".into()]]);
    }
}
