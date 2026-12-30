//! Which of a device's own effects stands in for the lighting that moves on it, and how
//! the device is to play it: for devices that only take lighting that stands still
//! ([`OutputMode::Still`]; see [`crate::own_effects`]).
//!
//! [`OutputMode::Still`]: crate::OutputMode::Still

use super::Engine;
use super::cycle::moves_steadily;
use crate::color::{Color, Rgb};
use crate::effects::{EffectSpec, WaveShape, comes_round, saturated};
use crate::main_colour::{colour_of, every_hue, like_flames, pale_colour_of};
use crate::output::{Encoder, Gamma};
use crate::own_effects::{OwnEffect, OwnKind, OwnPlay};
use crate::palette::{Palette, PaletteSpec};
use crate::param::Param;

/// The kinds that come close to an effect of Candela's, the closest first. None of them
/// flashes, so [`OwnKind::Flashing`] stands in for none.
fn close_to(effect: &EffectSpec) -> &'static [OwnKind] {
    match effect {
        EffectSpec::Breathing { .. } => &[OwnKind::Breathing],
        EffectSpec::SpectrumCycle { .. } => &[OwnKind::Cycle, OwnKind::RainbowWave],
        EffectSpec::RainbowWave { .. }
        | EffectSpec::Gradient { .. }
        | EffectSpec::Plasma { .. }
        | EffectSpec::Watercolour { .. }
            if in_every_hue(effect) =>
        {
            &[OwnKind::RainbowWave, OwnKind::Cycle]
        }
        EffectSpec::RainbowWave { .. }
        | EffectSpec::Gradient { .. }
        | EffectSpec::Plasma { .. } => &[OwnKind::Wave, OwnKind::Breathing],
        EffectSpec::Watercolour { .. } => &[OwnKind::Breathing, OwnKind::Wave],
        EffectSpec::Chase { .. } | EffectSpec::Sweep { .. } => &[OwnKind::Chase, OwnKind::Wave],
        EffectSpec::Twinkle { .. } | EffectSpec::Rain { .. } => &[OwnKind::Twinkle],
        EffectSpec::Fire { .. } => &[OwnKind::Fire],
        // They stand still, or follow a value, the screen or sound.
        EffectSpec::Solid { .. }
        | EffectSpec::Gauge { .. }
        | EffectSpec::ScreenAmbience(_)
        | EffectSpec::Audio(_) => &[],
    }
}

/// Whether an effect shows hues from all round the wheel.
fn in_every_hue(effect: &EffectSpec) -> bool {
    match effect {
        EffectSpec::SpectrumCycle { .. } => true,
        EffectSpec::Twinkle { colors, .. } => colors.is_empty(),
        EffectSpec::RainbowWave { palette, .. }
        | EffectSpec::Gradient { palette, .. }
        | EffectSpec::Plasma { palette, .. }
        | EffectSpec::Watercolour { palette, .. } => every_hue(palette),
        _ => false,
    }
}

/// An effect's colours, in turn, and whether they go on with the first after the last.
/// `kind`: what plays them; `zones`: how many the device has.
fn colours(effect: &EffectSpec, kind: OwnKind, zones: usize) -> (Vec<Rgb>, bool) {
    let rainbow = PaletteSpec::preset("rainbow");
    let (palette, saturation) = match effect {
        EffectSpec::Breathing { colors, .. } if colors.is_empty() => {
            return (vec![Rgb::WHITE], true);
        }
        EffectSpec::Breathing { colors, .. } => return (colors.clone(), true),
        EffectSpec::Twinkle { colors, .. } | EffectSpec::Rain { colors, .. } if !colors.is_empty() => {
            return (colors.clone(), true);
        }
        EffectSpec::Chase { colors, .. } => {
            // A colour for each zone, over the dark.
            let mut all: Vec<Rgb> = colors.iter().copied().take(zones.max(1)).collect();
            if all.is_empty() {
                all.push(Rgb::WHITE);
            }
            return (behind(all, Rgb::BLACK, kind), true);
        }
        EffectSpec::Sweep {
            color, background, ..
        } => {
            return (behind(vec![*color], *background, kind), true);
        }
        EffectSpec::RainbowWave {
            palette,
            saturation,
            ..
        }
        | EffectSpec::Watercolour {
            palette,
            saturation,
            ..
        } => (palette, *saturation),
        EffectSpec::Gradient { palette, .. }
        | EffectSpec::Plasma { palette, .. }
        | EffectSpec::Fire { palette, .. } => (palette, 1.0),
        EffectSpec::SpectrumCycle { saturation, .. } => (&rainbow, *saturation),
        _ => (&rainbow, 1.0),
    };
    let Ok(palette) = Palette::from_spec(palette) else {
        return (Vec::new(), false);
    };
    let round = comes_round(&palette);
    let saturation = saturation.clamp(0.0, 1.0);
    let mut all: Vec<Rgb> = palette
        .colours()
        .map(|c| saturated(c, saturation).to_rgb8())
        .collect();
    if round {
        all.pop();
    }
    (all, round)
}

/// `all` with what they run over: a chase runs over the dark by itself, while a wave of
/// one colour would stand still.
fn behind(mut all: Vec<Rgb>, background: Rgb, kind: OwnKind) -> Vec<Rgb> {
    if background != Rgb::BLACK || kind != OwnKind::Chase {
        all.push(background);
    }
    all
}

/// `most` of the colours `all`, each standing for an equal part of them.
fn spread(all: &[Rgb], round: bool, most: usize) -> Vec<Rgb> {
    let n = all.len();
    (0..most)
        .map(|i| {
            if round {
                i * n / most
            } else {
                (2 * i + 1) * n / (2 * most)
            }
        })
        .map(|at| all[at])
        .collect()
}

/// A number that follows no value ([`moves_steadily`]).
fn fixed(p: &Param) -> f32 {
    match p {
        Param::Const(v) => *v,
        Param::Bound(_) => 0.0,
    }
}

/// The seconds of one round of an effect (see [`OwnPlay::round`]); of one over the
/// canvas, until its pattern comes again.
fn round_of(effect: &EffectSpec) -> f32 {
    let (units, speed) = match effect {
        EffectSpec::Breathing { period, .. } => return fixed(period),
        // A sparkle is out after about three of its fades.
        EffectSpec::Twinkle { fade, .. } => return fade * 3.0,
        EffectSpec::Chase { speed, bounce: true, .. } | EffectSpec::Sweep { speed, bounce: true, .. } => (2.0, speed),
        EffectSpec::RainbowWave { speed, .. }
        | EffectSpec::Gradient { speed, .. }
        | EffectSpec::Rain { speed, .. }
        | EffectSpec::SpectrumCycle { speed, .. }
        | EffectSpec::Chase { speed, .. }
        | EffectSpec::Sweep { speed, .. } => (1.0, speed),
        // Once round the palette.
        EffectSpec::Plasma { speed, .. } => (20.0, speed),
        EffectSpec::Watercolour { speed, .. } => (40.0, speed),
        // A flame's way up the canvas.
        EffectSpec::Fire { speed, .. } => (2.5, speed),
        EffectSpec::Solid { .. }
        | EffectSpec::Gauge { .. }
        | EffectSpec::ScreenAmbience(_)
        | EffectSpec::Audio(_) => return 1.0,
    };
    units / fixed(speed).abs()
}

/// Whether an effect moves to the left, or straight up.
fn goes_back(effect: &EffectSpec) -> bool {
    let (speed, angle) = match effect {
        EffectSpec::RainbowWave {
            speed,
            angle,
            shape: WaveShape::Straight,
            ..
        }
        | EffectSpec::Gradient { speed, angle, .. }
        | EffectSpec::Sweep { speed, angle, .. } => (speed, *angle),
        EffectSpec::RainbowWave { speed, .. } | EffectSpec::Chase { speed, .. } => (speed, 0.0),
        _ => return false,
    };
    let (down, right) = angle.to_radians().sin_cos();
    let back = if right.abs() > 0.001 {
        right < 0.0
    } else {
        down < 0.0
    };
    back != (fixed(speed) < 0.0)
}

impl Engine {
    /// The one of `effects`, device `device`'s own, that comes closest to what lights it
    /// now, as the device is to play it: in the lighting's colours, at its pace and its
    /// brightness (0 while the lights are off: the device then gets black). By the layer
    /// that shows most, as [`Engine::one_colour`]; `None` when no effect comes close, or
    /// that layer stands still or follows a value, sound or the screen. One that can't be
    /// dimmed ([`OwnEffect::dims`]) counts only from half the brightness on. It changes
    /// with [`Engine::revision`] only.
    pub fn own_play(&self, device: usize, effects: &[OwnEffect]) -> Option<OwnPlay> {
        let d = self.devices.get(device)?;
        let layer = *self.shown_on(device).first()?;
        if !moves_steadily(layer) {
            return None;
        }
        let layer = &layer.spec;
        let curve = self.device_curves.get(device).copied().unwrap_or_default();
        let light = self.light_of(d);
        // Under half the brightness as it was set (whatever the device's output curve),
        // but for the rounding.
        let too_dark = light > 0.0 && Gamma::Srgb.apply(light) < 0.499;
        // One that only has colours of its own shows others than the lighting's, unless
        // those are a rainbow's or a fire's.
        let usual = match layer.effect {
            EffectSpec::Fire { .. } => like_flames(&layer.effect),
            _ => in_every_hue(&layer.effect),
        };
        let (effect, (all, round)) = close_to(&layer.effect).iter().find_map(|&kind| {
            let colours = colours(&layer.effect, kind, d.zones.len());
            // The one that takes all the colours and no more of them, else the most.
            let effect = effects
                .iter()
                .filter(|e| e.kind == kind && (e.colours > 0 || usual) && (e.dims || !too_dark))
                .min_by_key(|e| match e.colours {
                    0 => (0, 0),
                    most => (colours.0.len().saturating_sub(most), most),
                })?;
            Some((effect, colours))
        })?;
        let colours = match (effect.colours, self.accent.filter(|_| layer.in_accent())) {
            (0, _) => Vec::new(),
            // Its shades are for a wave, which one colour would make stand still.
            (most, Some(accent)) if most == 1 || effect.kind != OwnKind::Wave => vec![accent],
            (most, _) if all.len() <= most => all,
            (1, _) => {
                let main = colour_of(&layer.effect).or_else(|| pale_colour_of(&layer.effect));
                vec![main.or(self.accent)?]
            }
            (most, _) => spread(&all, round, most),
        };
        let moves = matches!(
            effect.kind,
            OwnKind::RainbowWave | OwnKind::Wave | OwnKind::Chase
        );
        // Paused, it goes on: a pause is short, and stopping would take a write.
        let pace = if self.time_scale > 0.0 {
            self.time_scale
        } else {
            1.0
        };
        let [r, g, b] = d.calibration.balance.map(|v| v.clamp(0.0, 1.0));
        let encoder = Encoder::new(
            crate::output::OutputCurve {
                dither: false,
                ..curve
            },
            0,
        );
        let full = |c: Rgb| {
            let c = Color::from_rgb8(c);
            encoder.rgb(0, [c.r * r, c.g * g, c.b * b])
        };
        Some(OwnPlay {
            id: effect.id.clone(),
            colours: colours.into_iter().map(full).collect(),
            round: (round_of(&layer.effect) / pace).clamp(0.05, 3600.0),
            reverse: moves && goes_back(&layer.effect),
            brightness: curve.gamma.apply(light),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::device::{DeviceKind, OutputMode, ZoneInfo, ZoneLayout};
    use crate::engine::{Calibration, EngineDevice};
    use crate::layout::Placement;
    use crate::output::{Gamma, OutputCurve};
    use crate::scene::{DeviceScene, SceneSpec};
    use OwnKind::{Breathing, Chase, Cycle, Fire, Flashing, RainbowWave, Twinkle, Wave};
    use serde_json::{Value, json};

    const ACCENT: Rgb = Rgb::new(10, 132, 255);
    const KINDS: [OwnKind; 8] = [
        Breathing,
        Flashing,
        Cycle,
        RainbowWave,
        Wave,
        Chase,
        Twinkle,
        Fire,
    ];

    /// An engine with a lamp of two zones, lit by `layers`, bottom to top.
    fn engine(layers: Value) -> Engine {
        let mut e = Engine::new();
        e.set_devices(vec![EngineDevice {
            id: "lamp".into(),
            kind: DeviceKind::Other,
            zones: vec![
                ZoneInfo::new("Top", 2, ZoneLayout::Linear),
                ZoneInfo::new("Bottom", 2, ZoneLayout::Linear),
            ],
            placement: Placement::default(),
            parts: Vec::new(),
            output: OutputMode::Still {
                min_interval_ms: 2000,
            },
            calibration: Calibration::default(),
            reactions: true,
        }]);
        e.set_accent(Some(ACCENT));
        set(&mut e, layers);
        e
    }

    fn set(e: &mut Engine, layers: Value) {
        e.set_scene(serde_json::from_value(json!({ "layers": layers })).unwrap())
            .unwrap();
    }

    /// An effect of the device's, by its kind.
    fn own(kind: OwnKind, colours: usize) -> OwnEffect {
        OwnEffect::new(format!("{kind:?}"), kind, colours)
    }

    /// What a device whose only effect is `own` plays for Candela's `effect`.
    fn plays(effect: &Value, own: OwnEffect) -> Option<OwnPlay> {
        engine(json!([{ "effect": effect }])).own_play(0, &[own])
    }

    /// Its colours, for one of `kind` that takes `most` of them.
    fn colours(effect: Value, kind: OwnKind, most: usize) -> Vec<String> {
        let play = plays(&effect, own(kind, most)).unwrap_or_else(|| panic!("{effect}: {kind:?}"));
        play.colours.into_iter().map(Rgb::to_hex).collect()
    }

    #[test]
    fn every_effect_has_its_stand_ins_the_closest_first() {
        let round = [RainbowWave, Cycle].as_slice();
        let palette = [Wave, Breathing].as_slice();
        let follows = json!({ "signal": "cpu.load" });
        for (effect, kinds) in [
            (json!({ "type": "breathing" }), [Breathing].as_slice()),
            (json!({ "type": "spectrum_cycle" }), &[Cycle, RainbowWave]),
            // Hues all round the wheel, whatever the palette is called.
            (json!({ "type": "rainbow_wave" }), round),
            (json!({ "type": "gradient", "speed": 0.2 }), round),
            (json!({ "type": "plasma" }), round),
            (json!({ "type": "watercolour" }), round),
            // Colours of its own.
            (
                json!({ "type": "rainbow_wave", "palette": "ocean" }),
                palette,
            ),
            (
                json!({ "type": "gradient", "speed": 0.2, "palette": "heat" }),
                palette,
            ),
            (json!({ "type": "plasma", "palette": "neon" }), palette),
            (
                json!({ "type": "watercolour", "palette": "ice" }),
                &[Breathing, Wave],
            ),
            (json!({ "type": "chase" }), &[Chase, Wave]),
            (
                json!({ "type": "sweep", "color": "#ff0000" }),
                &[Chase, Wave],
            ),
            (json!({ "type": "twinkle" }), &[Twinkle]),
            (json!({ "type": "fire" }), &[Fire]),
            // Still, or not at a pace of their own.
            (json!({ "type": "solid", "color": "#ff0000" }), &[]),
            (json!({ "type": "gradient" }), &[]),
            (json!({ "type": "gauge", "value": 0.5 }), &[]),
            (json!({ "type": "gauge", "value": follows }), &[]),
            (json!({ "type": "screen_ambience" }), &[]),
            (json!({ "type": "audio" }), &[]),
            (json!({ "type": "rainbow_wave", "speed": follows }), &[]),
            (json!({ "type": "breathing", "period": follows }), &[]),
        ] {
            let e = engine(json!([{ "effect": effect }]));
            let mut left: Vec<OwnEffect> = KINDS.map(|k| own(k, 7)).into();
            for &kind in kinds {
                let play = e.own_play(0, &left).map(|p| p.id);
                assert_eq!(play, Some(own(kind, 7).id), "{effect}");
                left.retain(|e| e.kind != kind);
            }
            assert_eq!(
                e.own_play(0, &left),
                None,
                "{effect}: nothing else comes close"
            );
        }
    }

    #[test]
    fn its_colours_are_the_lightings_as_many_as_it_takes() {
        let three = json!({ "type": "breathing", "colors": ["#ffffff", "#ff0000", "#0000ff"] });
        assert_eq!(
            colours(three.clone(), Breathing, 7),
            ["#ffffff", "#ff0000", "#0000ff"]
        );
        assert_eq!(colours(three.clone(), Breathing, 2), ["#ffffff", "#ff0000"]);
        assert_eq!(colours(three, Breathing, 1), ["#ff0000"], "the main one");
        assert_eq!(
            colours(
                json!({ "type": "breathing", "colors": ["#ffffff"] }),
                Breathing,
                1
            ),
            ["#ffffff"]
        );
        assert_eq!(
            colours(json!({ "type": "breathing", "colors": [] }), Breathing, 3),
            ["#ffffff"],
            "as it is drawn"
        );
        // Of a palette, each stands for an equal part of it.
        let ocean = json!({ "type": "plasma", "palette": "ocean" });
        assert_eq!(
            colours(ocean.clone(), Wave, 7),
            ["#000a3d", "#0040ff", "#00b3ff", "#40ffd9"]
        );
        assert_eq!(colours(ocean, Wave, 2), ["#0040ff", "#40ffd9"]);
        // One that goes round isn't given its first colour twice.
        let neon = json!({ "type": "plasma", "palette": "neon" });
        assert_eq!(colours(neon, Wave, 7), ["#00fff0", "#7a00ff", "#ff00c8"]);
        let pale = json!({ "type": "rainbow_wave", "palette": "ocean", "saturation": 0.0 });
        assert_eq!(
            colours(pale, Wave, 4)[1..],
            ["#ffffff", "#ffffff", "#ffffff"]
        );
        // The hue wheel, for one that takes colours. It has no main one: the accent.
        let rainbow = json!({ "type": "rainbow_wave" });
        assert_eq!(
            colours(rainbow.clone(), RainbowWave, 3),
            ["#ff0000", "#00ff00", "#0000ff"]
        );
        assert_eq!(colours(rainbow, RainbowWave, 1), [ACCENT.to_hex()]);
        assert_eq!(
            colours(json!({ "type": "twinkle" }), Twinkle, 2),
            ["#ff0000", "#00ffff"]
        );
        // A colour for each zone it has: this one has two. A wave takes the dark too.
        let chase = json!({ "type": "chase", "colors": ["#ff0000", "#00ff00", "#0000ff"] });
        assert_eq!(colours(chase.clone(), Chase, 7), ["#ff0000", "#00ff00"]);
        assert_eq!(colours(chase, Wave, 7), ["#ff0000", "#00ff00", "#000000"]);
        let sweep = |on: &str| json!({ "type": "sweep", "color": "#ff0000", "background": on });
        assert_eq!(colours(sweep("#000000"), Chase, 2), ["#ff0000"]);
        assert_eq!(colours(sweep("#000000"), Wave, 2), ["#ff0000", "#000000"]);
        assert_eq!(colours(sweep("#0000ff"), Chase, 2), ["#ff0000", "#0000ff"]);
    }

    #[test]
    fn one_with_only_its_own_colours_stands_in_where_those_are_the_lightings() {
        let plain = |effect: Value, kind| plays(&effect, own(kind, 0)).map(|p| p.colours);
        assert_eq!(
            plain(json!({ "type": "rainbow_wave" }), RainbowWave),
            Some(vec![])
        );
        assert_eq!(plain(json!({ "type": "twinkle" }), Twinkle), Some(vec![]));
        assert_eq!(
            plain(json!({ "type": "twinkle", "colors": ["#0000ff"] }), Twinkle),
            None
        );
        assert_eq!(plain(json!({ "type": "breathing" }), Breathing), None);
        assert_eq!(plain(json!({ "type": "fire" }), Fire), Some(vec![]));
        assert_eq!(
            plain(json!({ "type": "fire", "palette": "lava" }), Fire),
            Some(vec![])
        );
        assert_eq!(
            plain(json!({ "type": "fire", "palette": "ice" }), Fire),
            None,
            "not a blue one"
        );
        // Of several of a kind: the one that takes the lighting's colours and no more.
        let of = |own: &[usize], effect: Value| {
            let own: Vec<OwnEffect> = own
                .iter()
                .map(|n| OwnEffect {
                    id: n.to_string(),
                    ..self::own(Breathing, *n)
                })
                .collect();
            engine(json!([{ "effect": effect }]))
                .own_play(0, &own)
                .map(|p| p.id)
        };
        let two = json!({ "type": "breathing", "colors": ["#ff0000", "#0000ff"] });
        assert_eq!(of(&[0, 1, 7, 2], two.clone()), Some("2".into()));
        assert_eq!(of(&[0, 1, 7], two.clone()), Some("7".into()));
        assert_eq!(of(&[0, 1], two), Some("1".into()));
    }

    #[test]
    fn its_pace_and_way_are_the_lightings() {
        let play = |effect: Value, kind| {
            let p = plays(&effect, own(kind, 7)).unwrap_or_else(|| panic!("{effect}"));
            ((p.round * 100.0).round() / 100.0, p.reverse)
        };
        assert_eq!(
            play(
                json!({ "type": "breathing", "period": 3.0, "colors": ["#ff0000", "#0000ff"] }),
                Breathing
            ),
            (3.0, false),
            "one breath"
        );
        assert_eq!(
            play(json!({ "type": "spectrum_cycle", "speed": 0.1 }), Cycle),
            (10.0, false)
        );
        assert_eq!(
            play(json!({ "type": "spectrum_cycle", "speed": -0.1 }), Cycle),
            (10.0, false),
            "it has no way to go"
        );
        assert_eq!(
            play(json!({ "type": "plasma", "speed": 0.5 }), RainbowWave),
            (40.0, false)
        );
        assert_eq!(
            play(json!({ "type": "watercolour", "speed": 0.5 }), RainbowWave),
            (80.0, false)
        );
        assert_eq!(
            play(json!({ "type": "twinkle", "fade": 0.5 }), Twinkle),
            (1.5, false)
        );
        assert_eq!(
            play(json!({ "type": "fire", "speed": 2.0 }), Fire),
            (1.25, false)
        );
        assert_eq!(
            play(json!({ "type": "chase", "speed": 0.5 }), Chase),
            (2.0, false)
        );
        assert_eq!(
            play(json!({ "type": "chase", "speed": -0.5 }), Chase),
            (2.0, true)
        );
        // The scale is how many waves there are, not how fast they come.
        assert_eq!(
            play(
                json!({ "type": "rainbow_wave", "speed": 0.25, "scale": 3.0 }),
                RainbowWave
            ),
            (4.0, false)
        );
        for effect in ["rainbow_wave", "gradient", "sweep"] {
            let way = |angle: f32, speed: f32| {
                let e = json!({ "type": effect, "angle": angle, "speed": speed, "color": "#ff0000", "palette": "ocean" });
                play(e, Wave).1
            };
            // To the right or down is on, to the left or up back; the other way with the speed below 0.
            for (angle, back) in [
                (0.0, false),
                (45.0, false),
                (90.0, false),
                (135.0, true),
                (180.0, true),
                (225.0, true),
                (270.0, true),
                (315.0, false),
                (-90.0, true),
            ] {
                assert_eq!(
                    (way(angle, 0.5), way(angle, -0.5)),
                    (back, !back),
                    "{effect} at {angle}°"
                );
            }
        }
        // Rings and a spiral have no left and right: their angle only turns them.
        let ring = |speed: f32| json!({ "type": "rainbow_wave", "shape": "spiral", "angle": 180.0, "speed": speed });
        assert_eq!(
            (
                play(ring(0.5), RainbowWave).1,
                play(ring(-0.5), RainbowWave).1
            ),
            (false, true)
        );
        // Without a colour that moves over the LEDs there is no way either.
        assert_eq!(
            play(json!({ "type": "rainbow_wave", "angle": 180.0 }), Cycle),
            (4.0, false)
        );
    }

    #[test]
    fn slow_motion_slows_it_and_a_pause_leaves_it() {
        let mut e = engine(json!([{ "effect": { "type": "breathing", "period": 4.0 } }]));
        let own = [own(Breathing, 1)];
        let at = |e: &Engine| e.own_play(0, &own).unwrap().round;
        assert_eq!(at(&e), 4.0);
        e.set_time_scale(0.25);
        assert_eq!(at(&e), 16.0);
        e.set_time_scale(0.0);
        assert_eq!(at(&e), 4.0);
    }

    #[test]
    fn in_the_accent_it_plays_in_the_accent() {
        let accent = |effect: Value, kind, most| {
            let e = engine(json!([{ "accent": true, "effect": effect }]));
            let play = e.own_play(0, &[own(kind, most)]);
            play.map(|p| p.colours.into_iter().map(Rgb::to_hex).collect::<Vec<_>>())
        };
        let only = || Some(vec![ACCENT.to_hex()]);
        assert_eq!(
            accent(
                json!({ "type": "breathing", "colors": ["#ff0000", "#00ff00"] }),
                Breathing,
                7
            ),
            only()
        );
        assert_eq!(
            accent(json!({ "type": "plasma" }), Breathing, 7),
            only(),
            "not a shade of it"
        );
        assert_eq!(accent(json!({ "type": "chase" }), Chase, 7), only());
        assert_eq!(accent(json!({ "type": "fire" }), Fire, 3), only());
        assert_eq!(accent(json!({ "type": "rainbow_wave" }), Wave, 1), only());
        // A wave in one colour would stand still: from its darkest shade to it.
        let wave = accent(json!({ "type": "rainbow_wave" }), Wave, 2).unwrap();
        assert_eq!(wave, [ACCENT.scaled(0.3).to_hex(), ACCENT.to_hex()]);
        assert_eq!(
            accent(json!({ "type": "chase" }), Wave, 2),
            Some(vec![ACCENT.to_hex(), "#000000".into()])
        );
        // It is no rainbow and no yellow flame any more.
        assert_eq!(
            accent(json!({ "type": "rainbow_wave" }), RainbowWave, 0),
            None
        );
        assert_eq!(accent(json!({ "type": "fire" }), Fire, 0), None);
        // The hue wheel's cycle doesn't take the accent.
        assert_eq!(
            accent(json!({ "type": "spectrum_cycle" }), Cycle, 0),
            Some(vec![])
        );
    }

    #[test]
    fn its_colours_are_calibrated_and_the_brightness_is_apart() {
        let mut e = engine(json!([{ "effect": { "type": "breathing", "colors": ["#ff8000"] } }]));
        let own = [own(Breathing, 1)];
        let mut devices = e.devices().to_vec();
        devices[0].calibration = Calibration {
            brightness: 0.5,
            balance: [1.0, 0.5, 1.0],
        };
        e.set_devices(devices);
        e.set_master_brightness(0.8);
        e.set_dim(0.5);
        let play = e.own_play(0, &own).unwrap();
        let green = |c: Rgb| c.g;
        assert!(
            play.colours[0].r == 255 && (80..100).contains(&green(play.colours[0])),
            "{play:?}"
        );
        assert!((play.brightness - 0.2).abs() < 0.001, "{play:?}");
        // Dimmed by the driver, it is about what a frame would show, whatever the output
        // curve (sRGB's isn't quite even in the dark).
        for gamma in [Gamma::Srgb, Gamma::Linear, Gamma::Power(1.8)] {
            e.set_output_curves(vec![(
                "lamp".into(),
                OutputCurve {
                    gamma,
                    dither: true,
                },
            )]);
            let play = e.own_play(0, &own).unwrap();
            let mut frame = Vec::new();
            e.flat_frame(0, Rgb::from_hex("#ff8000").unwrap(), &mut frame);
            let dimmed = play.colours[0].scaled(play.brightness);
            let off = [(dimmed.r, frame[0].r), (dimmed.g, frame[0].g)].map(|(a, b)| a.abs_diff(b));
            assert!(
                off.iter().all(|d| *d <= 7),
                "{gamma:?}: {dimmed} for {}",
                frame[0]
            );
        }
        // Dark: the device gets black, which is the service's to see to.
        e.set_dim(0.0);
        assert_eq!(e.own_play(0, &own).unwrap().brightness, 0.0);
    }

    #[test]
    fn an_effect_that_cannot_be_dimmed_plays_from_half_the_brightness_on() {
        let mut e = engine(json!([{ "effect": { "type": "spectrum_cycle" } }]));
        let cycle = own(Cycle, 0).always_bright();
        let both = [cycle.clone(), own(RainbowWave, 0)];
        // The brightness, and what plays then.
        for (value, alone, of_both) in [
            (1.0, Some("cycle"), Some("cycle")),
            (0.5, Some("cycle"), Some("cycle")),
            (0.48, None, Some("rainbowwave")),
            (0.02, None, Some("rainbowwave")),
            // Dark, the device gets black: no effect plays.
            (0.0, Some("cycle"), Some("cycle")),
        ] {
            e.set_master_brightness(value);
            for gamma in [Gamma::Srgb, Gamma::Linear, Gamma::Power(1.8)] {
                e.set_output_curves(vec![(
                    "lamp".into(),
                    OutputCurve {
                        gamma,
                        dither: false,
                    },
                )]);
                let id = |own: &[OwnEffect]| e.own_play(0, own).map(|p| p.id);
                assert_eq!(id(std::slice::from_ref(&cycle)).as_deref(), alone, "{value}, {gamma:?}");
                assert_eq!(id(&both).as_deref(), of_both, "{value}, {gamma:?}");
            }
        }
    }

    #[test]
    fn the_layer_that_shows_most_decides() {
        let all: Vec<OwnEffect> = KINDS.map(|k| own(k, 7)).into();
        let kind = |layers: Value| engine(layers).own_play(0, &all).map(|p| p.id);
        let breathing = json!({ "effect": { "type": "breathing" } });
        let sparkles = json!({ "effect": { "type": "twinkle" }, "blend": "add" });
        let solid = json!({ "effect": { "type": "solid", "color": "#200000" } });
        assert_eq!(
            kind(json!([solid, breathing])),
            Some("breathing".into()),
            "the solid is covered"
        );
        assert_eq!(kind(json!([breathing, sparkles])), Some("breathing".into()));
        assert_eq!(
            kind(json!([solid, sparkles])),
            None,
            "sparkles over a still colour: that one colour"
        );
        assert_eq!(kind(json!([])), None);
        // A layer for one zone counts only when nothing lights both.
        let mut e = engine(json!([breathing]));
        let top = |over_linked| {
            let chase = json!({ "effect": { "type": "chase" }, "zones": [0] });
            DeviceScene::own(vec![serde_json::from_value(chase).unwrap()], over_linked)
        };
        for (over_linked, plays) in [(true, "breathing"), (false, "chase")] {
            let mut scene: SceneSpec = e.scene().clone();
            scene.devices.insert("lamp".into(), top(over_linked));
            e.set_scene(scene).unwrap();
            assert_eq!(e.own_play(0, &all).map(|p| p.id), Some(plays.into()));
        }
        assert_eq!(e.own_play(1, &all), None, "no such device");
        assert_eq!(e.own_play(0, &[]), None, "none of its own");
    }

    #[test]
    fn whatever_changes_it_changes_the_revision() {
        let mut e = engine(json!([{ "effect": { "type": "breathing", "colors": ["#ff8000"] } }]));
        let own = [own(Breathing, 3), own(Wave, 3)];
        let mut last = (e.revision(), e.own_play(0, &own));
        let mut changed = |what: &str, e: &Engine| {
            let now = (e.revision(), e.own_play(0, &own));
            assert!(now.1 != last.1, "{what} changes the play");
            assert!(now.0 != last.0, "{what} changes the revision");
            last = now;
        };
        set(
            &mut e,
            json!([{ "accent": true, "effect": { "type": "breathing" } }]),
        );
        changed("the scene", &e);
        e.set_accent(Some(Rgb::new(255, 0, 0)));
        changed("the accent", &e);
        e.set_master_brightness(0.5);
        changed("the brightness", &e);
        e.set_dim(0.5);
        changed("the dimming", &e);
        e.set_time_scale(0.5);
        changed("the time scale", &e);
        e.set_output_curves(vec![(
            "lamp".into(),
            OutputCurve {
                gamma: Gamma::Linear,
                dither: false,
            },
        )]);
        changed("the output curve", &e);
        let mut devices = e.devices().to_vec();
        devices[0].calibration.balance = [0.5; 3];
        e.set_devices(devices);
        changed("the calibration", &e);
        let cover =
            serde_json::from_value(json!({ "effect": { "type": "plasma", "palette": "ocean" } }))
                .unwrap();
        e.set_cover(Some(vec![cover]), std::time::Duration::ZERO)
            .unwrap();
        changed("a cover", &e);
    }
}
