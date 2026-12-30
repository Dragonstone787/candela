//! The main colour of lighting: of a whole scene, for an accent that follows the
//! lighting (Settings → Appearance → Accent: My lighting), and of what lights one
//! device, for a device that only takes lighting that stands still while its own
//! moves ([`Engine::one_colour`]).
//!
//! It comes from the effects' settings, not from the LEDs: it changes when the scene
//! does, never with each frame.
//!
//! [`Engine::one_colour`]: crate::Engine::one_colour

use crate::color::{BlendMode, Color, Rgb, linear_to_oklab};
use crate::effects::EffectSpec;
use crate::palette::{Palette, PaletteSpec};
use crate::param::Param;
use crate::scene::{LayerSpec, SceneSpec};

/// Colours with less chroma than this (OKLCH) have no hue to follow: white, greys
/// and black.
const MIN_CHROMA: f32 = 0.04;
/// How many points of a palette are looked at.
const SAMPLES: usize = 48;
/// A palette whose hues spread more than this has no main colour: the length of
/// the mean of its hues as vectors weighted by chroma, 1 when every colour has
/// one hue and near 0 for a rainbow.
const MIN_AGREEMENT: f32 = 0.5;
/// The main colour of a palette is its most colourful within this of its mean hue.
const NEAR_HUE: f32 = 0.6; // radians, about 34°
/// A palette's hues go all round the wheel when it leaves out no more than a quarter of
/// it in one place.
const WIDEST_GAP: f32 = std::f32::consts::FRAC_PI_2;
/// The hues of flames, red to yellow.
const FLAMES: std::ops::RangeInclusive<f32> = 0.3..=1.95; // radians, about 17° to 112°

/// The main colour of a scene, or None when it has none: a rainbow, the screen or
/// sound, random twinkles, white or nothing lit.
///
/// Of the linked layers ([`showing`]), the first with a colour gives it. Layers for
/// some devices only count when no layer lights every device. Layers in the accent
/// colour ([`LayerSpec::in_accent`]) never count: the accent may be made of this
/// colour.
pub fn main_colour(scene: &SceneSpec) -> Option<Rgb> {
    let layers = scene.layers.iter().filter(|l| !l.in_accent());
    let lit = layers
        .map(|l| Lit {
            layer: l,
            whole: l.devices.is_none(),
            covers: covers(l),
        })
        .collect();
    showing(lit).into_iter().find_map(|l| colour_of(&l.effect))
}

/// A layer of a stack.
pub(crate) struct Lit<'a> {
    pub layer: &'a LayerSpec,
    /// It lights all that is asked about: every device, or every LED of one.
    pub whole: bool,
    /// It hides the layers under it.
    pub covers: bool,
}

/// The layers that show in a stack (bottom to top), the one that shows most first:
/// the top one of those that are on and light everything that covers the layers
/// under it, or, with none that covers, the lowest of them; then the layers above it.
/// Layers that light only a part count when none lights everything.
pub(crate) fn showing(stack: Vec<Lit<'_>>) -> Vec<&LayerSpec> {
    let mut on: Vec<Lit<'_>> = stack
        .into_iter()
        .filter(|l| l.layer.enabled && !invisible(l.layer))
        .collect();
    if on.iter().any(|l| l.whole) {
        on.retain(|l| l.whole);
    }
    let base = on.iter().rposition(|l| l.covers).unwrap_or(0);
    on.drain(..).skip(base).map(|l| l.layer).collect()
}

/// A layer that draws nothing: its opacity is a constant 0.
fn invisible(l: &LayerSpec) -> bool {
    matches!(l.opacity, Param::Const(o) if o <= 0.001)
}

/// A layer that hides the layers under it: normal blend, fully opaque.
pub(crate) fn covers(l: &LayerSpec) -> bool {
    l.blend == BlendMode::Normal && matches!(l.opacity, Param::Const(o) if o >= 0.999)
}

/// An effect's main colour, if it has a hue.
pub(crate) fn colour_of(effect: &EffectSpec) -> Option<Rgb> {
    match effect {
        EffectSpec::Solid { color } => hued(*color),
        EffectSpec::Sweep {
            color, background, ..
        } => hued(*color).or_else(|| hued(*background)),
        // The first colour with a hue: the one the user put first.
        EffectSpec::Breathing { colors, .. }
        | EffectSpec::Chase { colors, .. }
        | EffectSpec::Rain { colors, .. }
        | EffectSpec::Twinkle { colors, .. } => colors.iter().copied().find_map(hued),
        EffectSpec::Gradient { palette, .. }
        | EffectSpec::Plasma { palette, .. }
        | EffectSpec::Fire { palette, .. }
        | EffectSpec::Gauge { palette, .. }
        | EffectSpec::Watercolour { palette, .. } => palette_colour(palette),
        EffectSpec::Audio(a) => palette_colour(&a.palette),
        // A wave in its own colours has a main colour; the hue wheel has none.
        EffectSpec::RainbowWave {
            palette: PaletteSpec::Preset(name),
            ..
        } if name.eq_ignore_ascii_case("rainbow") => None,
        EffectSpec::RainbowWave { palette, .. } => palette_colour(palette),
        EffectSpec::SpectrumCycle { .. } | EffectSpec::ScreenAmbience(_) => None,
    }
}

/// The colour of an effect in white or grey, which has no hue and so no
/// [main colour](colour_of): its brightest. `None` for black.
pub(crate) fn pale_colour_of(effect: &EffectSpec) -> Option<Rgb> {
    let colours = match effect {
        EffectSpec::Solid { color } | EffectSpec::Sweep { color, .. } => {
            std::slice::from_ref(color)
        }
        EffectSpec::Breathing { colors, .. }
        | EffectSpec::Chase { colors, .. }
        | EffectSpec::Rain { colors, .. }
        | EffectSpec::Twinkle { colors, .. } => colors,
        _ => return None,
    };
    let colours = colours
        .iter()
        .copied()
        .filter(|&c| c != Rgb::BLACK && hued(c).is_none());
    colours.max_by_key(|c| c.channel_sum())
}

/// OKLCH chroma and hue (radians) of a colour in linear light.
fn chroma_hue(c: Color) -> (f32, f32) {
    let [_, a, b] = linear_to_oklab([c.r, c.g, c.b]);
    (a.hypot(b), b.atan2(a))
}

/// The colour, if it has a hue.
fn hued(c: Rgb) -> Option<Rgb> {
    (chroma_hue(Color::from_rgb8(c)).0 >= MIN_CHROMA).then_some(c)
}

/// Points along a palette that have a hue: the colour, its chroma and its hue.
fn points(spec: &PaletteSpec) -> Vec<(Color, f32, f32)> {
    let Ok(palette) = Palette::from_spec(spec) else {
        return Vec::new();
    };
    (0..SAMPLES)
        .map(|i| palette.sample(i as f32 / (SAMPLES - 1) as f32))
        .map(|c| {
            let (chroma, hue) = chroma_hue(c);
            (c, chroma, hue)
        })
        .filter(|&(_, chroma, _)| chroma >= MIN_CHROMA)
        .collect()
}

/// Whether a palette's hues go all round the wheel, as a rainbow's do.
pub(crate) fn every_hue(spec: &PaletteSpec) -> bool {
    let mut hues: Vec<f32> = points(spec).iter().map(|p| p.2).collect();
    hues.sort_by(f32::total_cmp);
    let (Some(first), Some(last)) = (hues.first(), hues.last()) else {
        return false;
    };
    let across = first + std::f32::consts::TAU - last;
    hues.windows(2).map(|w| w[1] - w[0]).fold(across, f32::max) <= WIDEST_GAP
}

/// Whether an effect is in the colours of flames, as a fire usually is.
pub(crate) fn like_flames(effect: &EffectSpec) -> bool {
    colour_of(effect).is_some_and(|c| FLAMES.contains(&chroma_hue(Color::from_rgb8(c)).1))
}

/// A palette's main colour: its most colourful near the hue most of it has, or
/// None when its hues spread round the wheel (a rainbow) or it has none.
fn palette_colour(spec: &PaletteSpec) -> Option<Rgb> {
    let points = points(spec);
    let total: f32 = points.iter().map(|p| p.1).sum();
    if total <= 0.0 {
        return None;
    }
    let (x, y) = points.iter().fold((0.0, 0.0), |(x, y), &(_, chroma, hue)| {
        (x + chroma * hue.cos(), y + chroma * hue.sin())
    });
    if x.hypot(y) / total < MIN_AGREEMENT {
        return None;
    }
    let mean = y.atan2(x);
    let gap = |hue: f32| {
        let d = (hue - mean).rem_euclid(std::f32::consts::TAU);
        d.min(std::f32::consts::TAU - d)
    };
    points
        .iter()
        .filter(|p| gap(p.2) <= NEAR_HUE)
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map(|p| p.0.to_rgb8())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::palette::GradientStop;

    fn layer(effect: EffectSpec) -> LayerSpec {
        LayerSpec::new("layer", effect)
    }
    fn scene(layers: Vec<LayerSpec>) -> SceneSpec {
        SceneSpec {
            layers,
            ..SceneSpec::default()
        }
    }
    fn solid(hex: &str) -> EffectSpec {
        EffectSpec::Solid {
            color: Rgb::from_hex(hex).unwrap(),
        }
    }
    fn hex(c: Option<Rgb>) -> Option<String> {
        c.map(Rgb::to_hex)
    }
    fn effect(json: serde_json::Value) -> EffectSpec {
        serde_json::from_value(json).unwrap()
    }
    /// The hue of a colour in degrees, 0 to 360.
    fn hue(c: Rgb) -> f32 {
        chroma_hue(Color::from_rgb8(c))
            .1
            .to_degrees()
            .rem_euclid(360.0)
    }

    #[test]
    fn an_effects_colour_is_its_main_colour() {
        let one = |e: EffectSpec| hex(main_colour(&scene(vec![layer(e)])));
        assert_eq!(one(solid("#3f7bff")), Some("#3f7bff".into()));
        assert_eq!(
            one(effect(
                serde_json::json!({"type": "sweep", "color": "#ff2a00"})
            )),
            Some("#ff2a00".into())
        );
        // The first colour with a hue: white has none.
        assert_eq!(
            one(effect(
                serde_json::json!({"type": "breathing", "colors": ["#ffffff", "#00c8ff", "#ff0000"]})
            )),
            Some("#00c8ff".into())
        );
        assert_eq!(
            one(effect(
                serde_json::json!({"type": "chase", "colors": ["#ff00c8"]})
            )),
            Some("#ff00c8".into())
        );
        // None: no hue, every hue, random hues, the screen's and the sound's.
        assert_eq!(one(solid("#ffffff")), None);
        assert_eq!(one(solid("#000000")), None);
        assert_eq!(one(solid("#808080")), None);
        assert_eq!(
            one(effect(serde_json::json!({"type": "rainbow_wave"}))),
            None
        );
        assert_eq!(
            one(effect(serde_json::json!({"type": "spectrum_cycle"}))),
            None
        );
        assert_eq!(one(effect(serde_json::json!({"type": "twinkle"}))), None);
        assert_eq!(
            one(effect(serde_json::json!({"type": "screen_ambience"}))),
            None
        );
    }

    #[test]
    fn a_palettes_main_colour_is_its_prevailing_hue_and_a_rainbow_has_none() {
        let of = |p: &str| palette_colour(&PaletteSpec::preset(p));
        // Each a colour of the palette, of the hue most of it has.
        let fire = of("fire").unwrap();
        assert!(
            (15.0..60.0).contains(&hue(fire)),
            "fire is red-orange: {fire} at {}°",
            hue(fire)
        );
        let ocean = of("ocean").unwrap();
        assert!(
            (230.0..275.0).contains(&hue(ocean)),
            "ocean is blue: {ocean} at {}°",
            hue(ocean)
        );
        let forest = of("forest").unwrap();
        assert!(
            (120.0..150.0).contains(&hue(forest)),
            "forest is green: {forest} at {}°",
            hue(forest)
        );
        let gold = of("gold").unwrap();
        assert!(
            (60.0..100.0).contains(&hue(gold)),
            "gold is yellow: {gold} at {}°",
            hue(gold)
        );
        // Every hue: none.
        assert_eq!(of("rainbow"), None);
        assert_eq!(of("party"), None);
        // Stops of one hue, light to dark: the most colourful of them.
        let stops = PaletteSpec::Stops(vec![
            GradientStop {
                pos: 0.0,
                color: Rgb::from_hex("#0a1440").unwrap(),
            },
            GradientStop {
                pos: 1.0,
                color: Rgb::from_hex("#2060ff").unwrap(),
            },
        ]);
        assert_eq!(hex(palette_colour(&stops)), Some("#2060ff".into()));
        // Black to white has no hue.
        let grey = PaletteSpec::Stops(vec![
            GradientStop {
                pos: 0.0,
                color: Rgb::BLACK,
            },
            GradientStop {
                pos: 1.0,
                color: Rgb::WHITE,
            },
        ]);
        assert_eq!(palette_colour(&grey), None);
        // Effects with a palette use it.
        let plasma = main_colour(&scene(vec![layer(effect(
            serde_json::json!({"type": "plasma", "palette": "ocean"}),
        ))]));
        assert_eq!(plasma, Some(ocean));
        let audio = main_colour(&scene(vec![layer(effect(
            serde_json::json!({"type": "audio", "palette": "forest"}),
        ))]));
        assert_eq!(audio, Some(forest));
    }

    #[test]
    fn the_layer_that_shows_most_gives_it() {
        // The top layer that covers the others.
        let s = scene(vec![layer(solid("#ff0000")), layer(solid("#00ff00"))]);
        assert_eq!(hex(main_colour(&s)), Some("#00ff00".into()));
        // A layer added on top, or half see-through, doesn't hide the one under it.
        let mut add = layer(solid("#00ff00"));
        add.blend = BlendMode::Add;
        let mut half = layer(solid("#0000ff"));
        half.opacity = Param::Const(0.5);
        let s = scene(vec![layer(solid("#ff0000")), add, half]);
        assert_eq!(hex(main_colour(&s)), Some("#ff0000".into()));
        // With no colour of its own (a rainbow), the first layer above it with one.
        let mut sparkle = layer(effect(
            serde_json::json!({"type": "twinkle", "colors": ["#ffd000"]}),
        ));
        sparkle.blend = BlendMode::Add;
        let s = scene(vec![
            layer(effect(serde_json::json!({"type": "rainbow_wave"}))),
            sparkle,
        ]);
        assert_eq!(hex(main_colour(&s)), Some("#ffd000".into()));
        // Off, or drawn at 0: not there.
        let mut off = layer(solid("#00ff00"));
        off.enabled = false;
        let mut clear = layer(solid("#0000ff"));
        clear.opacity = Param::Const(0.0);
        let s = scene(vec![layer(solid("#ff0000")), off, clear]);
        assert_eq!(hex(main_colour(&s)), Some("#ff0000".into()));
        // An opacity that follows a signal doesn't cover.
        let mut bound = layer(solid("#00ff00"));
        bound.opacity = serde_json::from_value(serde_json::json!({"signal": "gpu.load"})).unwrap();
        let s = scene(vec![layer(solid("#ff0000")), bound]);
        assert_eq!(hex(main_colour(&s)), Some("#ff0000".into()));
        // A layer for some devices only counts when no layer lights every device.
        let mut keyboard = layer(solid("#00ff00"));
        keyboard.devices = Some(vec!["keyboard".into()]);
        assert_eq!(
            hex(main_colour(&scene(vec![
                layer(solid("#ff0000")),
                keyboard.clone()
            ]))),
            Some("#ff0000".into())
        );
        assert_eq!(
            hex(main_colour(&scene(vec![keyboard]))),
            Some("#00ff00".into())
        );
        // Nothing lit.
        assert_eq!(main_colour(&SceneSpec::default()), None);
    }

    #[test]
    fn layers_in_the_accent_colour_do_not_count() {
        let mut accent = layer(solid("#00ff00"));
        accent.accent = true;
        let s = scene(vec![layer(solid("#ff0000")), accent.clone()]);
        assert_eq!(
            hex(main_colour(&s)),
            Some("#ff0000".into()),
            "the accent would follow itself"
        );
        assert_eq!(main_colour(&scene(vec![accent])), None);
        // The switch does nothing on an effect without colours of its own.
        let mut cycle = layer(effect(serde_json::json!({"type": "spectrum_cycle"})));
        cycle.accent = true;
        assert_eq!(
            main_colour(&scene(vec![layer(solid("#ff0000")), cycle])),
            None,
            "the rainbow still covers"
        );
    }

    #[test]
    fn white_lighting_has_a_colour_without_a_hue() {
        let of = |json: serde_json::Value| hex(pale_colour_of(&effect(json)));
        assert_eq!(
            of(serde_json::json!({"type": "breathing", "colors": ["#808080", "#ffffff"]})),
            Some("#ffffff".into())
        );
        assert_eq!(
            of(serde_json::json!({"type": "sweep", "color": "#ffffff"})),
            Some("#ffffff".into())
        );
        assert_eq!(
            of(serde_json::json!({"type": "solid", "color": "#000000"})),
            None
        );
        assert_eq!(
            of(serde_json::json!({"type": "solid", "color": "#ff0000"})),
            None
        );
        assert_eq!(of(serde_json::json!({"type": "rainbow_wave"})), None);
        assert_eq!(of(serde_json::json!({"type": "twinkle"})), None);
    }
}
