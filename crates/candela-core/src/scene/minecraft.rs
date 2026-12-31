//! Minecraft's default lighting: reactions to the `minecraft` adapter's events,
//! and layers that tint the lighting while a state lasts, their opacity bound to
//! its signals (the template is `templates/minecraft.json` in candela-games; the
//! game sends them through Candela's mod). Adding Minecraft gives a profile these
//! (see [`add_defaults`]), as adding War Thunder gives it War Thunder's reactions.
//!
//! The tints show only while their state lasts: without the signal (Minecraft not
//! running, or in another state) a binding's value is the bottom of its output, 0,
//! so the layer is invisible and the profile looks as before. Reactions are drawn
//! above every layer, so a hit still flashes in the Nether.

use super::{LayerSpec, SceneSpec};
use crate::color::Rgb;
use crate::effects::EffectSpec;
use crate::palette::PaletteSpec;
use crate::param::{Binding, Param};
use crate::reactions::{ReactionRule, ReactionSpec};

/// The adapter's id, the start of its signals and events (`minecraft.damage`).
pub const ID: &str = "minecraft";

fn react(event: &str, effect: ReactionSpec, scale_by_value: bool, hold: Option<&str>) -> ReactionRule {
    ReactionRule {
        enabled: true,
        event: format!("{ID}.{event}"),
        effect,
        devices: None,
        scale_by_value,
        hold: hold.map(|s| format!("{ID}.{s}")),
        under: false,
    }
}

/// Minecraft's default reactions: the looks of its Recommended pack on the
/// website (`GAME_PACKS` in `web/js/lib/game-library.js`), in its order.
pub fn reactions() -> Vec<ReactionRule> {
    let red = Rgb::new(255, 0, 0);
    let ring = |color| ReactionSpec::Ripple { color, duration_ms: 1600, width: 0.15, origin: None };
    vec![
        // Hurt: a red flash, full for a heart or more (the event's value is the
        // hearts lost), half as strong for half a heart (fire, poison).
        react("damage", ReactionSpec::Flash { color: red, duration_ms: 900 }, true, None),
        // Low health: a slow red heartbeat for as long as it lasts.
        react("low_health", ReactionSpec::Pulse { color: red, count: 2, period_ms: 1200 }, false, Some("low_health")),
        // Died: three red pulses.
        react("death", ReactionSpec::Pulse { color: red, count: 3, period_ms: 800 }, false, None),
        // A new level: a ring in the green of experience orbs.
        react("level_up", ring(Rgb::new(140, 255, 40)), false, None),
        // A totem of undying saved you: a golden ring.
        react("totem", ring(Rgb::new(255, 190, 0)), false, None),
    ]
}

/// A layer of `effect` whose opacity follows signal `signal` (0 or 1, or 0 to 1)
/// up to `opacity`, fading in and out over about `fade_ms`.
fn tint(name: &str, effect: EffectSpec, signal: &str, opacity: f32, fade_ms: f32) -> LayerSpec {
    let mut layer = LayerSpec::new(format!("Minecraft: {name}"), effect);
    layer.opacity = Param::Bound(Binding {
        signal: format!("{ID}.{signal}"),
        output: [0.0, opacity],
        smooth_ms: Some(fade_ms),
        ..Binding::default()
    });
    layer
}

fn solid(r: u8, g: u8, b: u8) -> EffectSpec {
    EffectSpec::Solid { color: Rgb::new(r, g, b) }
}

/// Minecraft's default tints, bottom to top: the Nether, the End, under water,
/// freezing in powder snow, in lava, on fire (flames over everything else).
pub fn layers() -> Vec<LayerSpec> {
    let flames = EffectSpec::Fire {
        palette: PaletteSpec::preset("fire"),
        intensity: Param::Const(1.0),
        speed: Param::Const(1.0),
    };
    vec![
        tint("Nether", solid(180, 30, 0), "nether", 0.6, 1500.0),
        tint("The End", solid(120, 30, 200), "end", 0.6, 1500.0),
        tint("under water", solid(20, 80, 255), "underwater", 0.5, 500.0),
        tint("freezing", solid(170, 230, 255), "freezing", 0.6, 500.0),
        tint("in lava", solid(255, 80, 0), "in_lava", 0.8, 300.0),
        tint("on fire", flames, "on_fire", 0.7, 300.0),
    ]
}

/// Whether `layer`'s opacity follows one of Minecraft's signals.
fn follows_minecraft(layer: &LayerSpec) -> bool {
    matches!(&layer.opacity, Param::Bound(b) if b.signal.starts_with(&format!("{ID}.")))
}

/// Gives `scene` Minecraft's reactions, unless it reacts to a Minecraft event
/// already, and its tints (on top of its layers), unless a layer follows a
/// Minecraft signal already: so adding the game again adds nothing twice, and
/// what the user set up stays. Whether it changed; an error, with the scene as it
/// was, when the result wouldn't fit the scene's limits.
pub fn add_defaults(scene: &mut SceneSpec) -> Result<bool, String> {
    let prefix = format!("{ID}.");
    let mut changed = scene.clone();
    if !changed.reactions.iter().any(|r| r.event.starts_with(&prefix)) {
        changed.reactions.extend(reactions());
    }
    if !changed.layers.iter().any(follows_minecraft) {
        changed.layers.extend(layers());
    }
    if changed == *scene {
        return Ok(false);
    }
    changed.check_limits()?;
    *scene = changed;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::limits::{MAX_LAYERS, MAX_REACTIONS};

    #[test]
    fn the_defaults_are_valid_and_build() {
        let mut scene = SceneSpec::starter();
        assert_eq!(add_defaults(&mut scene), Ok(true));
        scene.validate().unwrap();
        scene.check_limits().unwrap();
        // The user's layers stay at the bottom, the tints go on top.
        assert_eq!(scene.layers[0], SceneSpec::starter().layers[0]);
        assert_eq!(scene.layers.len(), 1 + layers().len());
        for l in &scene.layers {
            crate::effects::build(&l.effect).unwrap_or_else(|e| panic!("{}: {e}", l.name));
        }
        // Through JSON, as a profile is saved.
        let json = serde_json::to_string(&scene).unwrap();
        assert_eq!(serde_json::from_str::<SceneSpec>(&json).unwrap(), scene);
        // Every tint is invisible without its signal.
        for l in layers() {
            let Param::Bound(b) = &l.opacity else { panic!("{} is not bound", l.name) };
            assert!(b.signal.starts_with("minecraft.") && b.fallback.is_none() && b.output[0] == 0.0, "{}", l.name);
            assert!(b.output[1] > 0.0 && b.output[1] <= 1.0);
        }
        // The low-health pulse holds while the state lasts.
        let low = reactions().into_iter().find(|r| r.event == "minecraft.low_health").unwrap();
        assert_eq!(low.hold.as_deref(), Some("minecraft.low_health"));
    }

    #[test]
    fn nothing_is_added_twice_and_the_users_own_stay() {
        let mut scene = SceneSpec::starter();
        add_defaults(&mut scene).unwrap();
        let once = scene.clone();
        assert_eq!(add_defaults(&mut scene), Ok(false));
        assert_eq!(scene, once);

        // A reaction of the user's own to a Minecraft event: only the tints come.
        let mut own = SceneSpec::starter();
        let mine = react("damage", ReactionSpec::Strobe { color: Rgb::WHITE, duration_ms: 300, hz: 3.0 }, false, None);
        own.reactions.push(mine.clone());
        assert_eq!(add_defaults(&mut own), Ok(true));
        assert_eq!(own.reactions, vec![mine]);
        assert_eq!(own.layers.len(), 1 + layers().len());
        // A layer following a Minecraft signal: only the reactions come.
        let mut bound = SceneSpec::starter();
        bound.layers.push(tint("mine", solid(1, 2, 3), "health", 1.0, 0.0));
        assert_eq!(add_defaults(&mut bound), Ok(true));
        assert_eq!(bound.layers.len(), 2);
        assert_eq!(bound.reactions, reactions());
    }

    #[test]
    fn a_full_scene_is_left_as_it_was() {
        let mut full = SceneSpec::starter();
        full.layers = vec![full.layers[0].clone(); MAX_LAYERS];
        let before = full.clone();
        assert!(add_defaults(&mut full).unwrap_err().contains("layers"));
        assert_eq!(full, before);
        // As many reactions as a scene takes, to another game's events.
        let mut busy = SceneSpec::starter();
        let mut other = react("x", ReactionSpec::Flash { color: Rgb::WHITE, duration_ms: 100 }, false, None);
        other.event = "wt.kill".into();
        busy.reactions = vec![other; MAX_REACTIONS];
        let before = busy.clone();
        assert!(add_defaults(&mut busy).unwrap_err().contains("reactions"));
        assert_eq!(busy, before);
    }
}
