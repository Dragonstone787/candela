//! Built-in dashboard layouts for each kind of screen: round, square, tall panels
//! and wide bar screens. Each is a layout file in `presets/`, named by its id.
//!
//! They bind the common signal names (`cpu.temp`, `cpu.load`, `gpu.temp`,
//! `gpu.load`, `gpu.power`, `mem.load`, the AIO's `aio.coolant_temp`, the song
//! playing); the website can rebind any element to another signal such as
//! `wireview.power` or `wt.speed`. A value a PC doesn't have shows as `--`.
//! The first layout of each kind is the default for screens of that kind; ids and
//! names stay as they are, as saved settings name them.

use super::layout::{Layout, Theme};
use crate::device::LcdShape;
use serde::{Deserialize, Serialize};

/// Screens a layout is designed for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Suits {
    Round,
    Square,
    /// Portrait panels, at least 1.25 times as tall as wide.
    Tall,
    /// Bar screens, more than 1.6 times as wide as tall (1920×480, 1280×400,
    /// 2560×720, a turned 800×480).
    Wide,
}

/// One built-in layout.
#[derive(Clone, Debug, Serialize)]
pub struct Preset {
    pub id: &'static str,
    pub name: &'static str,
    pub suits: Suits,
    pub layout: Layout,
}

macro_rules! presets {
    ($($id:literal, $name:literal, $suits:ident;)*) => {
        /// Every built-in layout: id, name, kind and the layout file.
        const ALL: &[(&str, &str, Suits, &str)] = &[
            $(($id, $name, Suits::$suits, include_str!(concat!("presets/", $id, ".json"))),)*
        ];
    };
}

// The first of each kind is its default. Square screens are mostly small AIO caps
// (2.1″ to 2.8″), where the four tiles' text is hard to read: their default is the
// two gauges, grown to fill the screen without the memory row. "Large readout" is
// for square screens seen from across a room.
presets! {
    "round_twin_rings", "Twin rings", Round;
    "round_power", "Power gauge", Round;
    "round_coolant", "Coolant", Round;
    "round_three", "Three readings", Round;
    "round_orbit", "Orbit", Round;
    "round_clock", "Clock face", Round;
    "round_gpu", "GPU focus", Round;
    "round_now_playing", "Now playing", Round;
    "round_picture", "On your picture", Round;
    "square_gauges", "Two gauges", Square;
    "square_large", "Large readout", Square;
    "square_tiles", "Four tiles", Square;
    "square_big_number", "Big number", Square;
    "square_coolant", "Coolant", Square;
    "square_three", "Three readings", Square;
    "square_chart", "Sensor chart", Square;
    "square_orbit", "Orbit", Square;
    "square_clock", "Clock", Square;
    "square_now_playing", "Now playing", Square;
    "square_picture", "On your picture", Square;
    "tall_panel", "System panel", Tall;
    "tall_sensors", "Sensor panel", Tall;
    "tall_three", "Three gauges", Tall;
    "tall_charts", "Charts", Tall;
    "tall_clock", "Clock", Tall;
    "tall_gpu", "GPU focus", Tall;
    "tall_now_playing", "Now playing", Tall;
    "tall_picture", "On your picture", Tall;
    "wide_strip", "Sensor strip", Wide;
    "wide_sensors", "Sensor panel", Wide;
    "wide_charts", "Charts", Wide;
    "wide_clock", "Clock", Wide;
    "wide_gpu", "GPU focus", Wide;
    "wide_now_playing", "Now playing", Wide;
    "wide_picture", "On your picture", Wide;
}

fn parse(json: &str) -> Layout {
    serde_json::from_str(json).expect("built-in layout parses")
}

/// All built-in layouts, for the website's layout picker.
pub fn presets() -> Vec<Preset> {
    ALL.iter()
        .map(|&(id, name, suits, json)| Preset {
            id,
            name,
            suits,
            layout: parse(json),
        })
        .collect()
}

/// The themes Candela comes with, the default first: any layout can take one
/// (its `theme`), presets included.
pub fn themes() -> Vec<Theme> {
    serde_json::from_str(include_str!("themes.json")).expect("built-in themes parse")
}

/// What kind of screen this is, for picking presets.
pub fn suits(width: u32, height: u32, shape: LcdShape) -> Suits {
    if shape == LcdShape::Round {
        Suits::Round
    } else if height as f32 > width as f32 * 1.25 {
        Suits::Tall
    } else if width as f32 > height as f32 * 1.6 {
        Suits::Wide
    } else {
        Suits::Square
    }
}

/// A good default layout for a screen.
pub fn default_layout(width: u32, height: u32, shape: LcdShape) -> Layout {
    let want = suits(width, height, shape);
    presets()
        .into_iter()
        .find(|p| p.suits == want)
        .map(|p| p.layout)
        .expect("a preset for every kind of screen")
}

/// Typical sizes of each kind of screen: the first is the usual one. Presets are
/// checked against all of them.
pub fn sizes(suits: Suits) -> &'static [(u32, u32)] {
    match suits {
        Suits::Round => &[(480, 480), (240, 240), (640, 640)],
        Suits::Square => &[(480, 480), (640, 640), (240, 240), (400, 400)],
        Suits::Tall => &[(720, 1280), (480, 800), (720, 1472), (1080, 2288), (480, 1920)],
        Suits::Wide => &[(1920, 480), (800, 480), (1280, 400), (2560, 720), (1920, 440)],
    }
}

/// The shape of a kind of screen.
pub fn shape(suits: Suits) -> LcdShape {
    if suits == Suits::Round { LcdShape::Round } else { LcdShape::Rectangle }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::layout::Element;
    use crate::render::text::Font;

    /// Pairs of texts or numbers whose boxes overlap at `w`×`h`, measured with wide
    /// sample values.
    fn overlapping_text(layout: &Layout, w: u32, h: u32) -> Vec<(usize, usize)> {
        let short = w.min(h) as f32;
        let (ux, uy) = (short / w as f32, short / h as f32);
        let font = Font::embedded();
        let boxes: Vec<(usize, [f32; 4])> = layout
            .elements
            .iter()
            .enumerate()
            .filter(|(_, e)| matches!(e, Element::Text(_) | Element::Value(_)))
            .map(|(i, e)| (i, e.bounds(ux, uy, &font)))
            .collect();
        let mut out = Vec::new();
        for (k, &(i, a)) in boxes.iter().enumerate() {
            for &(j, b) in &boxes[k + 1..] {
                let dx = a[2].min(b[2]) - a[0].max(b[0]);
                let dy = a[3].min(b[3]) - a[1].max(b[1]);
                if dx > 0.002 && dy > 0.002 {
                    out.push((i, j));
                }
            }
        }
        out
    }

    #[test]
    fn presets_are_valid_and_fit_their_screens() {
        let all = presets();
        // Every preset and size that doesn't fit, so one run shows them all.
        let mut misfits = Vec::new();
        for p in &all {
            p.layout.validate().unwrap_or_else(|e| panic!("{}: {e}", p.id));
            assert_eq!(p.layout.name, p.name, "{}", p.id);
            let prefix = match p.suits {
                Suits::Round => "round_",
                Suits::Square => "square_",
                Suits::Tall => "tall_",
                Suits::Wide => "wide_",
            };
            assert!(p.id.starts_with(prefix), "{}", p.id);
            assert_eq!(all.iter().filter(|q| q.id == p.id).count(), 1, "{} twice", p.id);
            for &(w, h) in sizes(p.suits) {
                assert_eq!(suits(w, h, shape(p.suits)), p.suits, "{w}x{h}");
                let warnings = p.layout.lint(w, h, shape(p.suits));
                if !warnings.is_empty() {
                    misfits.push(format!("{} at {w}x{h}: {warnings:?}", p.id));
                }
                let overlaps = overlapping_text(&p.layout, w, h);
                if !overlaps.is_empty() {
                    misfits.push(format!("{} at {w}x{h}: texts overlap: {overlaps:?}", p.id));
                }
            }
            assert!(!p.layout.bindings().is_empty() || p.layout.uses_time(), "{} shows nothing live", p.id);
        }
        assert!(misfits.is_empty(), "{}", misfits.join("\n"));
        for kind in [Suits::Round, Suits::Square, Suits::Tall, Suits::Wide] {
            let n = all.iter().filter(|p| p.suits == kind).count();
            assert!((5..=12).contains(&n), "{kind:?}: {n} presets");
        }
        assert_eq!(default_layout(480, 480, LcdShape::Round).name, "Twin rings");
        assert_eq!(default_layout(480, 480, LcdShape::Rectangle).name, "Two gauges");
        assert_eq!(default_layout(720, 1280, LcdShape::Rectangle).name, "System panel");
        assert_eq!(default_layout(1920, 480, LcdShape::Rectangle).name, "Sensor strip");
    }

    #[test]
    fn built_in_themes_have_names_and_the_first_is_the_default() {
        let themes = themes();
        assert!(themes.len() >= 6);
        let first = Theme { name: String::new(), ..themes[0].clone() };
        assert_eq!(first, Theme::default(), "the first is how layouts look without a theme");
        let mut names: Vec<&str> = themes.iter().map(|t| t.name.as_str()).collect();
        assert!(names.iter().all(|n| !n.is_empty()));
        names.dedup();
        assert_eq!(names.len(), themes.len());
        // Every preset takes every theme.
        for p in presets() {
            for t in &themes {
                let l = Layout { theme: Some(t.clone()), ..p.layout.clone() };
                assert!(l.validate().is_ok(), "{} in {}", p.id, t.name);
                assert!(crate::render::Renderer::new(64, 64, LcdShape::Rectangle, l).is_ok());
            }
        }
    }

    #[test]
    fn the_kind_of_screen_follows_its_proportions() {
        assert_eq!(suits(480, 480, LcdShape::Round), Suits::Round);
        assert_eq!(suits(1920, 480, LcdShape::Round), Suits::Round, "a round screen stays round");
        assert_eq!(suits(480, 480, LcdShape::Rectangle), Suits::Square);
        assert_eq!(suits(480, 320, LcdShape::Rectangle), Suits::Square, "3:2 is near enough square");
        assert_eq!(suits(1280, 800, LcdShape::Rectangle), Suits::Square, "16:10 is not yet wide");
        assert_eq!(suits(800, 480, LcdShape::Rectangle), Suits::Wide);
        assert_eq!(suits(1920, 480, LcdShape::Rectangle), Suits::Wide);
        assert_eq!(suits(2560, 720, LcdShape::Rectangle), Suits::Wide);
        assert_eq!(suits(480, 1920, LcdShape::Rectangle), Suits::Tall);
        assert_eq!(suits(720, 1280, LcdShape::Rectangle), Suits::Tall);
    }
}
