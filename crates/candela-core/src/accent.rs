//! Lighting in the accent colour: a layer with its switch on
//! ([`LayerSpec::accent`]) draws its effect in shades of one colour, which the
//! service works out and hands to the engine ([`Engine::set_accent`]). The colours
//! stored in the effect stay as they are.
//!
//! The website's thumbnails do the same (`web/js/lib/accent.js`);
//! `web/test/fixtures/accent-effects.json` holds both to it.
//!
//! [`Engine::set_accent`]: crate::Engine::set_accent

use crate::color::Rgb;
use crate::effects::EffectSpec;
use crate::palette::{GradientStop, PaletteSpec};
use crate::scene::{LayerSpec, SceneSpec};

/// The accent's darker shades in a palette. The darkest still lights an LED: it is
/// a gauge's first LED and a spectrum's bass.
pub(crate) const DARK: f32 = 0.3;
const MIDDLE: f32 = 0.65;

/// Palettes of the accent's shades: where on the palette, and how bright.
type Shades = &'static [(f32, f32)];

/// Dark to full: along a bar, or by a value.
const RISING: Shades = &[(0.0, DARK), (0.5, MIDDLE), (1.0, 1.0)];
/// Dark to full and back, for effects that go round and round their palette: one
/// that ends brighter than it starts would show an edge there.
const ROUND: Shades = &[
    (0.0, DARK),
    (0.25, MIDDLE),
    (0.5, 1.0),
    (0.75, MIDDLE),
    (1.0, DARK),
];
/// Placed as the `fire` palette's colours are: black where nothing burns.
const FLAMES: Shades = &[(0.0, 0.0), (0.3, DARK), (0.55, MIDDLE), (0.8, 1.0)];

fn palette(accent: Rgb, shades: Shades) -> PaletteSpec {
    PaletteSpec::Stops(
        shades
            .iter()
            .map(|&(pos, k)| GradientStop {
                pos,
                color: accent.scaled(k),
            })
            .collect(),
    )
}

/// Whether an effect has colours the accent can stand in for: not the hue wheel's
/// cycle, nor the screen's picture.
pub fn takes_accent(effect: &EffectSpec) -> bool {
    !matches!(
        effect,
        EffectSpec::SpectrumCycle { .. } | EffectSpec::ScreenAmbience(_)
    )
}

/// Puts `accent` in place of an effect's colours, or a palette of its shades in
/// place of its palette. Its background and all else stay; an effect that doesn't
/// [take it](takes_accent) stays as it is.
pub fn put_accent(effect: &mut EffectSpec, accent: Rgb) {
    match effect {
        EffectSpec::Solid { color } | EffectSpec::Sweep { color, .. } => *color = accent,
        EffectSpec::Breathing { colors, .. }
        | EffectSpec::Chase { colors, .. }
        | EffectSpec::Rain { colors, .. }
        | EffectSpec::Twinkle { colors, .. } => {
            *colors = vec![accent];
        }
        EffectSpec::Gradient { palette: p, .. }
        | EffectSpec::RainbowWave { palette: p, .. }
        | EffectSpec::Watercolour { palette: p, .. }
        | EffectSpec::Plasma { palette: p, .. } => *p = palette(accent, ROUND),
        EffectSpec::Fire { palette: p, .. } => *p = palette(accent, FLAMES),
        EffectSpec::Gauge { palette: p, .. } => *p = palette(accent, RISING),
        EffectSpec::Audio(a) => a.palette = palette(accent, RISING),
        EffectSpec::SpectrumCycle { .. } | EffectSpec::ScreenAmbience(_) => {}
    }
}

impl LayerSpec {
    /// Whether it draws in the accent colour, once there is one: its switch is on
    /// and its effect takes it.
    pub fn in_accent(&self) -> bool {
        self.accent && takes_accent(&self.effect)
    }
}

/// Whether any of `layers` draws in the accent colour. Hidden ones count too: they
/// may be shown the next moment.
pub(crate) fn any_in_accent<'a>(layers: impl IntoIterator<Item = &'a LayerSpec>) -> bool {
    layers.into_iter().any(LayerSpec::in_accent)
}

impl SceneSpec {
    /// Whether any layer (linked, a device's or a group's) draws in the accent colour.
    pub fn uses_accent(&self) -> bool {
        any_in_accent(
            self.layers.iter().chain(
                self.devices
                    .values()
                    .chain(self.groups.values())
                    .flat_map(|s| s.all_layers()),
            ),
        )
    }

    /// Puts `accent` into the layers that draw in it. Their switch stays on.
    pub(crate) fn put_accent(&mut self, accent: Rgb) {
        let stacks = self.devices.values_mut().chain(self.groups.values_mut());
        let own = stacks.flat_map(|s| s.below.iter_mut().chain(&mut s.layers));
        for layer in self.layers.iter_mut().chain(own).filter(|l| l.in_accent()) {
            put_accent(&mut layer.effect, accent);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::effects::{build, catalog};

    const BLUE: Rgb = Rgb::new(10, 132, 255);

    fn effect(json: serde_json::Value) -> EffectSpec {
        serde_json::from_value(json).unwrap()
    }

    fn recoloured(json: serde_json::Value) -> serde_json::Value {
        let mut e = effect(json);
        put_accent(&mut e, BLUE);
        build(&e).expect("it builds in the accent");
        serde_json::to_value(e).unwrap()
    }

    #[test]
    fn colours_become_the_accent() {
        for kind in ["solid", "sweep"] {
            let e = recoloured(
                serde_json::json!({"type": kind, "color": "#ff0000", "background": "#001000"}),
            );
            assert_eq!(e["color"], "#0a84ff", "{kind}");
        }
        for kind in ["breathing", "chase", "twinkle"] {
            let e = recoloured(serde_json::json!({"type": kind, "colors": ["#ff0000", "#00ff00"]}));
            assert_eq!(e["colors"], serde_json::json!(["#0a84ff"]), "{kind}");
        }
        // Random hues are an empty list: the accent too.
        assert_eq!(
            recoloured(serde_json::json!({"type": "twinkle"}))["colors"],
            serde_json::json!(["#0a84ff"])
        );
        // What is behind stays, and so do the settings.
        let sweep = recoloured(
            serde_json::json!({"type": "sweep", "color": "#ff0000", "background": "#001000", "speed": 0.7}),
        );
        assert_eq!(
            (&sweep["background"], &sweep["speed"]),
            (&"#001000".into(), &serde_json::json!(0.7f32))
        );
    }

    #[test]
    fn palettes_become_its_shades_from_dark_to_full() {
        for kind in [
            "gradient",
            "rainbow_wave",
            "watercolour",
            "plasma",
            "fire",
            "gauge",
            "audio",
        ] {
            let e = recoloured(serde_json::json!({"type": kind, "palette": "heat", "value": 0.5}));
            let stops: Vec<GradientStop> = serde_json::from_value(e["palette"].clone()).unwrap();
            assert!(
                stops.windows(2).all(|w| w[0].pos < w[1].pos),
                "{kind}: {stops:?}"
            );
            let light = |s: &GradientStop| s.color.channel_sum();
            assert!(
                stops.iter().any(|s| s.color == BLUE),
                "{kind}: the accent itself: {stops:?}"
            );
            assert!(
                light(&stops[0]) * 3 <= BLUE.channel_sum(),
                "{kind} starts dark: {stops:?}"
            );
            // Fire has places where nothing burns; the others light every LED.
            assert_eq!(stops[0].color == Rgb::BLACK, kind == "fire", "{kind}");
            // What goes round its palette ends as it starts.
            let round = ["gradient", "rainbow_wave", "watercolour", "plasma"].contains(&kind);
            assert_eq!(
                stops[0].color == stops[stops.len() - 1].color,
                round,
                "{kind}: {stops:?}"
            );
        }
    }

    #[test]
    fn effects_without_colours_of_their_own_stay() {
        for kind in ["spectrum_cycle", "screen_ambience"] {
            let e = effect(serde_json::json!({"type": kind}));
            assert!(!takes_accent(&e), "{kind}");
            let mut same = e.clone();
            put_accent(&mut same, BLUE);
            assert_eq!(same, e);
            assert!(
                !LayerSpec {
                    accent: true,
                    ..LayerSpec::new("l", e)
                }
                .in_accent()
            );
        }
    }

    /// Every effect takes the accent exactly when it has a colour setting besides its
    /// background: that is where the website puts the switch.
    #[test]
    fn the_switch_is_where_the_colours_are() {
        use crate::effects::ParamKind;
        for info in catalog() {
            let colours = info.params.iter().any(|p| {
                matches!(
                    p.kind,
                    ParamKind::Color | ParamKind::Colors | ParamKind::Palette
                ) && p.key != "background"
            });
            assert_eq!(takes_accent(&info.example), colours, "{}", info.kind);
        }
    }

    #[test]
    fn the_switch_is_saved_only_when_on() {
        let mut l = LayerSpec::new("l", EffectSpec::Solid { color: BLUE });
        assert!(serde_json::to_value(&l).unwrap().get("accent").is_none());
        l.accent = true;
        let json = serde_json::to_value(&l).unwrap();
        assert_eq!(json["accent"], true);
        assert_eq!(serde_json::from_value::<LayerSpec>(json).unwrap(), l);
    }

    /// Each effect of the catalogue in an accent, for the website's test of its own
    /// recolouring (`web/test/accent.test.js`). `UPDATE_GOLDEN=1` writes it again.
    #[test]
    fn the_websites_recolouring_has_its_worked_examples() {
        let accents = ["#0a84ff", "#ff7a00", "#ffffff"].map(|h| Rgb::from_hex(h).unwrap());
        let cases: Vec<serde_json::Value> = catalog()
            .into_iter()
            .flat_map(|info| {
                accents.map(|accent| {
                    let mut out = info.example.clone();
                    put_accent(&mut out, accent);
                    serde_json::json!({ "accent": accent, "takes": takes_accent(&info.example), "effect": info.example, "out": out })
                })
            })
            .collect();
        let text = serde_json::to_string_pretty(&cases).unwrap() + "\n";
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../web/test/fixtures/accent-effects.json");
        if std::env::var_os("UPDATE_GOLDEN").is_some() {
            std::fs::write(&path, &text).unwrap();
        }
        assert_eq!(
            std::fs::read_to_string(&path).unwrap_or_default(),
            text,
            "UPDATE_GOLDEN=1 writes it again"
        );
    }
}
