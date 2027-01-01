//! Colour gradients ("palettes") used by effects.

use crate::color::{Color, Rgb, linear_to_oklab, oklab_mix};
use serde::{Deserialize, Serialize};

/// One colour stop of a gradient; `pos` is 0..=1.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GradientStop {
    pub pos: f32,
    pub color: Rgb,
}

/// A palette as written in configuration: a preset name or explicit stops.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum PaletteSpec {
    Preset(String),
    Stops(Vec<GradientStop>),
}

impl PaletteSpec {
    pub fn preset(name: &str) -> Self {
        PaletteSpec::Preset(name.to_string())
    }
}

/// Names accepted by [`PaletteSpec::Preset`].
pub const PRESETS: &[&str] = &[
    "rainbow", "fire", "heat", "ocean", "forest", "lava", "sunset", "ice", "neon", "party",
    "toxic", "gold", "watercolour", "pastel",
];

fn preset_stops(name: &str) -> Option<Vec<(f32, Rgb)>> {
    let hex = |s: &str| Rgb::from_hex(s).unwrap_or_default();
    let even = |colors: &[&str]| -> Vec<(f32, Rgb)> {
        let n = colors.len().max(2) - 1;
        colors
            .iter()
            .enumerate()
            .map(|(i, c)| (i as f32 / n as f32, hex(c)))
            .collect()
    };
    Some(match name {
        "rainbow" => even(&[
            "#ff0000", "#ffff00", "#00ff00", "#00ffff", "#0000ff", "#ff00ff", "#ff0000",
        ]),
        "fire" => vec![
            (0.0, hex("#000000")),
            (0.3, hex("#5c0000")),
            (0.55, hex("#e02800")),
            (0.8, hex("#ff9a00")),
            (1.0, hex("#fff3b0")),
        ],
        "heat" => even(&["#0033ff", "#00c8ff", "#00ff6a", "#ffe600", "#ff7300", "#ff0000"]),
        "ocean" => even(&["#000a3d", "#0040ff", "#00b3ff", "#40ffd9"]),
        "forest" => even(&["#002b07", "#0a7a12", "#5bd62a", "#c5ff63"]),
        "lava" => even(&["#000000", "#600000", "#ff2a00", "#ff8c00", "#ffd000"]),
        "sunset" => even(&["#2b0057", "#b0007a", "#ff3d3d", "#ff9a3c", "#ffd36b"]),
        "ice" => even(&["#ffffff", "#a8f0ff", "#2ea8ff", "#0026ff"]),
        "neon" => even(&["#00fff0", "#7a00ff", "#ff00c8", "#00fff0"]),
        "party" => even(&["#5500ab", "#ff0080", "#ff7000", "#ffd000", "#00c8ff", "#5500ab"]),
        "toxic" => even(&["#001a00", "#33ff00", "#d4ff00", "#33ff00", "#001a00"]),
        "gold" => even(&["#3d2200", "#b07800", "#ffd700", "#fff6c2", "#b07800"]),
        // Paint colours, each next to one it mixes well with (no muddy greys between).
        "watercolour" => even(&["#2f6bff", "#8f5bff", "#ff4f9a", "#ffb13b", "#5fe07a", "#1fc8d1", "#2f6bff"]),
        // Soft paint washes, light and milky; round, so a wave flows through them.
        "pastel" => even(&["#ff9ec4", "#c7a4ff", "#8ec8ff", "#8ef0d0", "#fff0a0", "#ffb894", "#ff9ec4"]),
        _ => return None,
    })
}

/// A resolved gradient, sampled with OKLab interpolation.
#[derive(Clone, Debug)]
pub struct Palette {
    stops: Vec<(f32, Color)>,
    /// Each stop's colour in OKLab, worked out once: effects sample palettes for
    /// every LED in every frame, and the conversion takes three cube roots.
    lab: Vec<[f32; 3]>,
}

impl Palette {
    pub fn from_spec(spec: &PaletteSpec) -> Result<Self, String> {
        let stops: Vec<(f32, Rgb)> = match spec {
            PaletteSpec::Preset(name) => preset_stops(&name.to_ascii_lowercase())
                .ok_or_else(|| format!("unknown palette {name:?}; known: {}", PRESETS.join(", ")))?,
            PaletteSpec::Stops(s) => s.iter().map(|s| (s.pos, s.color)).collect(),
        };
        if stops.is_empty() {
            return Err("palette needs at least one colour".into());
        }
        let mut stops: Vec<(f32, Color)> = stops
            .into_iter()
            .map(|(p, c)| (p.clamp(0.0, 1.0), Color::from_rgb8(c)))
            .collect();
        stops.sort_by(|a, b| a.0.total_cmp(&b.0));
        let lab = stops.iter().map(|(_, c)| linear_to_oklab([c.r, c.g, c.b])).collect();
        Ok(Self { stops, lab })
    }

    /// How many colour stops it has.
    pub fn stop_count(&self) -> usize {
        self.stops.len()
    }

    /// The colours of its stops, in order.
    pub(crate) fn colours(&self) -> impl Iterator<Item = Color> + '_ {
        self.stops.iter().map(|s| s.1)
    }

    /// Samples at `t`, clamped to 0..=1.
    pub fn sample(&self, t: f32) -> Color {
        let t = if t.is_finite() { t.clamp(0.0, 1.0) } else { 0.0 };
        let first = self.stops[0];
        if t <= first.0 {
            return first.1;
        }
        for (i, w) in self.stops.windows(2).enumerate() {
            let (a, b) = (w[0], w[1]);
            if t <= b.0 {
                let span = (b.0 - a.0).max(1e-6);
                // As `a.1.mix_oklab(b.1, ..)`, with the stops already in OKLab.
                let u = ((t - a.0) / span).clamp(0.0, 1.0);
                let [r, g, bl] = oklab_mix(self.lab[i], self.lab[i + 1], u);
                return Color::rgba(r, g, bl, a.1.a + (b.1.a - a.1.a) * u);
            }
        }
        self.stops[self.stops.len() - 1].1
    }

    /// Samples at `t` modulo 1, for scrolling effects.
    pub fn sample_wrapped(&self, t: f32) -> Color {
        let t = if t.is_finite() { t.rem_euclid(1.0) } else { 0.0 };
        self.sample(t)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_presets_resolve() {
        for name in PRESETS {
            let p = Palette::from_spec(&PaletteSpec::preset(name)).unwrap();
            let _ = p.sample(0.5);
        }
        assert!(Palette::from_spec(&PaletteSpec::preset("nope")).is_err());
    }

    #[test]
    fn stops_interpolate_and_clamp() {
        let spec: PaletteSpec = serde_json::from_str(
            r##"[{"pos":0.0,"color":"#000000"},{"pos":1.0,"color":"#ffffff"}]"##,
        )
        .unwrap();
        let p = Palette::from_spec(&spec).unwrap();
        assert_eq!(p.sample(-1.0).to_rgb8(), Rgb::BLACK);
        assert_eq!(p.sample(2.0).to_rgb8(), Rgb::WHITE);
        let mid = p.sample(0.5).to_rgb8();
        assert!(mid.r > 90 && mid.r < 170, "OKLab midpoint should be mid-grey, got {mid}");
        assert_eq!(p.sample_wrapped(1.25).to_rgb8(), p.sample(0.25).to_rgb8());
    }

    /// Twenty samples of a few gradients as the engine lights them:
    /// `web/test/fixtures/palette-samples.json` holds the website's new stops
    /// (`sampleStops` in `web/js/lib/color.js`) to the same colours.
    #[test]
    fn the_websites_samples_are_the_engines() {
        let gradients: [&[(f32, &str)]; 4] = [
            &[(0.0, "#ff0000"), (1.0, "#0000ff")],
            &[(0.0, "#000000"), (1.0, "#ffffff")],
            &[(0.0, "#ffd700"), (0.4, "#00c8ff"), (1.0, "#7a00ff")],
            &[(0.2, "#30a46c"), (0.8, "#e5484d")],
        ];
        let at = [0.0, 0.1, 0.25, 0.5, 0.9];
        let mut cases = Vec::new();
        for g in gradients {
            let stops: Vec<GradientStop> = g.iter().map(|(pos, c)| GradientStop { pos: *pos, color: Rgb::from_hex(c).unwrap() }).collect();
            let p = Palette::from_spec(&PaletteSpec::Stops(stops)).unwrap();
            for t in at {
                let c = p.sample(t).to_rgb8();
                // As written, without the noise of an f32 widened.
                let short = |v: f32| (f64::from(v) * 1000.0).round() / 1000.0;
                let stops: Vec<serde_json::Value> = g.iter().map(|(pos, c)| serde_json::json!([short(*pos), c])).collect();
                cases.push(serde_json::json!({ "stops": stops, "at": short(t), "color": format!("#{:02x}{:02x}{:02x}", c.r, c.g, c.b) }));
            }
        }
        assert_eq!(cases.len(), 20);
        let text = serde_json::to_string_pretty(&cases).unwrap() + "\n";
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web/test/fixtures/palette-samples.json");
        if std::env::var_os("UPDATE_GOLDEN").is_some() {
            std::fs::write(&path, &text).unwrap();
        }
        assert_eq!(std::fs::read_to_string(&path).unwrap_or_default(), text, "UPDATE_GOLDEN=1 writes it again");
    }

    #[test]
    fn preset_deserialises_from_string() {
        let spec: PaletteSpec = serde_json::from_str("\"fire\"").unwrap();
        assert_eq!(spec, PaletteSpec::preset("fire"));
    }

    /// Sampling as it was before the stops were kept in OKLab.
    fn sample_before(p: &Palette, t: f32) -> Color {
        let t = if t.is_finite() { t.clamp(0.0, 1.0) } else { 0.0 };
        if t <= p.stops[0].0 {
            return p.stops[0].1;
        }
        for w in p.stops.windows(2) {
            let (a, b) = (w[0], w[1]);
            if t <= b.0 {
                let span = (b.0 - a.0).max(1e-6);
                return a.1.mix_oklab(b.1, (t - a.0) / span);
            }
        }
        p.stops[p.stops.len() - 1].1
    }

    #[test]
    fn stops_in_oklab_sample_exactly_as_before() {
        for name in PRESETS {
            let p = Palette::from_spec(&PaletteSpec::preset(name)).unwrap();
            for i in -10..=1010 {
                let t = i as f32 / 1000.0;
                assert_eq!(p.sample(t), sample_before(&p, t), "{name} at {t}");
            }
        }
    }

    /// Palette sampling with the stops' OKLab kept and converted each time. Run in
    /// release: `cargo test -p candela-core --release -- --ignored --nocapture timing_`.
    #[test]
    #[ignore = "timing; run in release with --nocapture"]
    fn timing_palette_sampling() {
        let p = Palette::from_spec(&PaletteSpec::preset("party")).unwrap();
        let n = 2_000_000;
        let time = |f: &dyn Fn(f32) -> Color| {
            let start = std::time::Instant::now();
            let mut sink = 0.0f32;
            for i in 0..n {
                sink += f(std::hint::black_box((i % 9973) as f32 / 9973.0)).g;
            }
            std::hint::black_box(sink);
            start.elapsed().as_secs_f64() * 1e9 / n as f64
        };
        let before = time(&|t| sample_before(&p, t));
        let after = time(&|t| p.sample(t));
        println!("palette sample: {before:.1} ns converting the stops each time, {after:.1} ns with them in OKLab");
        assert!(after < before);
    }
}
