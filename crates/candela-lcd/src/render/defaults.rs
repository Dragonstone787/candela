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
        Suits::Tall => &[(720, 1280), (480, 800), (720, 1472), (1080, 2288), (480, 1920), (462, 1920)],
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

    /// Texts and numbers that start on a card but reach past its edge, or nearer to
    /// it than a hundredth of the shorter side, at `w`×`h`.
    fn off_their_card(layout: &Layout, w: u32, h: u32) -> Vec<usize> {
        let short = w.min(h) as f32;
        let (ux, uy) = (short / w as f32, short / h as f32);
        let font = Font::embedded();
        let cards: Vec<[f32; 4]> = layout
            .elements
            .iter()
            .filter_map(|e| match e {
                Element::Rect(r) if r.rect[2] < 0.99 || r.rect[3] < 0.99 => {
                    Some([r.rect[0], r.rect[1], r.rect[0] + r.rect[2], r.rect[1] + r.rect[3]])
                }
                _ => None,
            })
            .collect();
        let (mx, my) = (0.01 * ux, 0.01 * uy);
        let mut out = Vec::new();
        for (i, e) in layout.elements.iter().enumerate() {
            let pos = match e {
                Element::Text(t) => t.pos,
                Element::Value(v) => v.pos,
                _ => continue,
            };
            let on = |c: &&[f32; 4]| pos[0] > c[0] && pos[0] < c[2] && pos[1] > c[1] && pos[1] < c[3];
            // The smallest card under its anchor.
            let Some(c) = cards.iter().filter(on).min_by(|a, b| {
                ((a[2] - a[0]) * (a[3] - a[1])).partial_cmp(&((b[2] - b[0]) * (b[3] - b[1]))).unwrap()
            }) else {
                continue;
            };
            let b = e.bounds(ux, uy, &font);
            if b[0] < c[0] + mx || b[1] < c[1] + my || b[2] > c[2] - mx || b[3] > c[3] - my {
                out.push(i);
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
                let off = off_their_card(&p.layout, w, h);
                if !off.is_empty() {
                    misfits.push(format!("{} at {w}x{h}: texts reach the edge of their card: {off:?}", p.id));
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

    /// What an element shows live: a value, the time or the song's cover.
    fn is_live(e: &Element) -> bool {
        !e.is_static() || matches!(e, Element::Image(i) if i.image == crate::picture::ALBUM_ART)
    }

    /// How far apart two boxes are (0 when they touch or overlap).
    fn gap(a: [f32; 4], b: [f32; 4]) -> f32 {
        let dx = (a[0] - b[2]).max(b[0] - a[2]).max(0.0);
        let dy = (a[1] - b[3]).max(b[1] - a[3]).max(0.0);
        dx.hypot(dy)
    }

    /// The group each element should be in: a word that of its nearest live element
    /// (on the same card, when it is on one);
    /// a plate, divider or dot that of the live elements on it, none when they are of
    /// several groups or it fills the screen, and that of the nearest without any.
    /// What is as near to live elements of several groups (the grid of a chart with
    /// two lines) is shared and in none, so it shows while any of them does.
    fn wanted_groups(layout: &Layout, w: u32, h: u32) -> Vec<Option<String>> {
        let short = w.min(h) as f32;
        let (ux, uy) = (short / w as f32, short / h as f32);
        let font = Font::embedded();
        let px = |b: [f32; 4]| [b[0] * w as f32, b[1] * h as f32, b[2] * w as f32, b[3] * h as f32];
        let boxes: Vec<[f32; 4]> = layout.elements.iter().map(|e| px(e.bounds(ux, uy, &font))).collect();
        let centre = |b: [f32; 4]| ((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0);
        // Round things whose box holds the word count by their centre: a ring round
        // the whole screen is not near everything.
        let round = |j: usize| {
            matches!(
                layout.elements[j],
                Element::Ring(_) | Element::Clock(_) | Element::Particles(_) | Element::Circle(_)
            )
        };
        let live: Vec<usize> = (0..layout.elements.len()).filter(|&i| is_live(&layout.elements[i])).collect();
        let group = |i: usize| layout.elements[i].group().map(String::from);
        let full = |b: [f32; 4]| b[0] <= 1.0 && b[1] <= 1.0 && b[2] >= w as f32 - 1.0 && b[3] >= h as f32 - 1.0;
        let inside = |b: [f32; 4], j: usize| {
            let (x, y) = centre(boxes[j]);
            x > b[0] && x < b[2] && y > b[1] && y < b[3]
        };
        let nearest = |i: usize| {
            let (cx, cy) = centre(boxes[i]);
            // On a card: only what is on the same card.
            let card = (0..layout.elements.len())
                .filter(|&j| j != i && matches!(layout.elements[j], Element::Rect(_)) && !full(boxes[j]))
                .filter(|&j| inside(boxes[j], i) && live.iter().any(|&k| inside(boxes[j], k)))
                .min_by(|&a, &b| {
                    let area = |b: [f32; 4]| (b[2] - b[0]) * (b[3] - b[1]);
                    area(boxes[a]).partial_cmp(&area(boxes[b])).unwrap()
                });
            let live: Vec<usize> = live.iter().copied().filter(|&k| card.is_none_or(|c| inside(boxes[c], k))).collect();
            let key = |j: usize| {
                let (x, y) = centre(boxes[j]);
                let d = (x - cx).hypot(y - cy);
                let g = gap(boxes[i], boxes[j]);
                (if g == 0.0 && round(j) { d } else { g }, d)
            };
            let best = live.iter().map(|&j| key(j)).min_by(|a, b| a.partial_cmp(b).unwrap())?;
            // Several at the same place (two lines of one chart): shared, in none.
            let mut near: Vec<Option<String>> = live
                .iter()
                .filter(|&&j| {
                    let k = key(j);
                    (k.0 - best.0).abs() < 0.5 && (k.1 - best.1).abs() < 0.5
                })
                .map(|&j| group(j))
                .collect();
            near.sort();
            near.dedup();
            if near.len() == 1 { near.pop().unwrap() } else { None }
        };
        (0..layout.elements.len())
            .map(|i| {
                let e = &layout.elements[i];
                let b = boxes[i];
                if is_live(e) {
                    return group(i);
                }
                if matches!(e, Element::Text(_) | Element::Value(_)) {
                    return nearest(i);
                }
                if full(b) {
                    return None;
                }
                let mut on: Vec<Option<String>> = live
                    .iter()
                    .filter(|&&j| inside(b, j))
                    .map(|&j| group(j))
                    .collect();
                on.sort();
                on.dedup();
                match on.len() {
                    0 => nearest(i),
                    1 => on.pop().unwrap(),
                    _ => None,
                }
            })
            .collect()
    }

    #[test]
    fn every_part_of_a_preset_is_in_the_group_of_what_it_belongs_to() {
        let mut wrong = Vec::new();
        for p in presets() {
            if p.layout.groups.is_empty() {
                wrong.push(format!("{} has no groups", p.id));
            }
            let (w, h) = sizes(p.suits)[0];
            for (i, want) in wanted_groups(&p.layout, w, h).into_iter().enumerate() {
                let e = &p.layout.elements[i];
                if is_live(e) && e.group().is_none() {
                    wrong.push(format!("{} #{i}: live but in no group", p.id));
                } else if e.group() != want.as_deref() {
                    wrong.push(format!("{} #{i}: in {:?}, belongs to {want:?}", p.id, e.group()));
                }
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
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
    fn gradients_end_as_before_in_dark_themes_and_stay_light_in_paper() {
        use crate::render::layout::{Background, Role};
        for t in themes() {
            let end = t.color(Role::BackgroundEnd);
            let dark = t.background.r.max(t.background.g).max(t.background.b) < 64;
            if dark {
                // The background at 47 % over black, where the gradients always ended.
                let was = |v: u8| (f32::from(v) * 0.47).round() as u8;
                assert_eq!([end.r, end.g, end.b], [was(t.background.r), was(t.background.g), was(t.background.b)], "{}", t.name);
            }
        }
        let paper = themes().into_iter().find(|t| t.name == "Paper").unwrap();
        // The GPU layouts are tinted by the theme's green over black; the picture
        // layouts' colours stand in for the user's picture.
        for p in presets().iter().filter(|p| !p.id.ends_with("_gpu") && !p.id.ends_with("_picture")) {
            let l = Layout { theme: Some(paper.clone()), ..p.layout.clone() }.resolved();
            let stops = match &l.background {
                Background::LinearGradient { stops, .. } | Background::RadialGradient { stops, .. } => stops.clone(),
                _ => continue,
            };
            for s in stops {
                let c = s.color.rgba();
                let over_black = |v: u8| u32::from(v) * u32::from(c.a) / 255;
                assert!(over_black(c.r).min(over_black(c.g)).min(over_black(c.b)) >= 180, "{} in Paper: {c:?}", p.id);
            }
        }
    }

    #[test]
    fn temperature_bars_of_one_part_share_their_scale() {
        for p in presets() {
            let mut scales: Vec<(&str, f32, f32)> = Vec::new();
            for e in &p.layout.elements {
                let Element::Bar(b) = e else { continue };
                let Some((part, what)) = b.value.split_once('.') else { continue };
                if !(what.ends_with("temp") || what == "hotspot") {
                    continue;
                }
                if let Some(&(_, min, max)) = scales.iter().find(|s| s.0 == part) {
                    assert_eq!((b.min, b.max), (min, max), "{}: {}", p.id, b.value);
                } else {
                    scales.push((part, b.min, b.max));
                }
            }
        }
    }

    #[test]
    fn graphs_drawn_over_each_other_have_a_key() {
        // Two lines in one box: a word or a dot of each line's colour names it.
        for p in presets() {
            let lines: Vec<_> = p.layout.elements.iter().filter_map(|e| if let Element::Sparkline(s) = e { Some(s) } else { None }).collect();
            for s in &lines {
                if lines.iter().filter(|o| o.rect == s.rect).count() < 2 {
                    continue;
                }
                let keyed = p.layout.elements.iter().any(|e| match e {
                    Element::Text(t) => t.color == s.color && !t.text.contains('{'),
                    Element::Circle(c) => c.fill == Some(s.color),
                    _ => false,
                });
                assert!(keyed, "{}: no key for the {} line", p.id, s.value);
            }
        }
    }

    #[test]
    fn every_theme_tells_its_first_second_and_good_colours_apart() {
        use crate::render::layout::{Color, Rgba8, Role};
        let far = |a: Rgba8, b: Rgba8| {
            let d = |x: u8, y: u8| (f32::from(x) - f32::from(y)).powi(2);
            (d(a.r, b.r) + d(a.g, b.g) + d(a.b, b.b)).sqrt() >= 60.0
        };
        for t in themes() {
            let [a, s, g] = [Role::Accent, Role::Secondary, Role::Good].map(|r| t.color(r));
            assert!(far(a, s) && far(a, g) && far(s, g), "{}", t.name);
        }
        // What is no warning never runs into the warning colour: the song's bars
        // and particles.
        for p in presets() {
            for e in &p.layout.elements {
                let stops = match e {
                    Element::Bar(b) if b.value.starts_with("audio.") => &b.colors,
                    Element::Particles(x) if x.value.as_deref().is_some_and(|v| v.starts_with("audio.")) => &x.colors,
                    _ => continue,
                };
                assert!(stops.iter().all(|s| s.color != Color::Theme(Role::Critical)), "{}", p.id);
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
