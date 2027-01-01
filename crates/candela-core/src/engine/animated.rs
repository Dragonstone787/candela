//! The LEDs as animations see them (see [`crate::animation`]): each in its device's own
//! space and on the canvas, with its device, what that is and, on a keyboard, its key.
//! Worked out when the devices or the rules change, so that a frame only looks them up.

use super::EngineDevice;
use crate::animation::{Light, Place};
use crate::device::DeviceKind;
use crate::keys::place_of;
use crate::layout::LedPoint;
use std::ops::Range;

/// Every LED of `devices` (their `ranges` of `leds`, on the canvas, and of `local`, in
/// each device's own space), in canvas order.
pub(super) fn animation_lights<'a>(
    devices: &'a [EngineDevice],
    ranges: &[Range<usize>],
    leds: &[LedPoint],
    local: &[LedPoint],
) -> Vec<Light<'a>> {
    let mut out = Vec::with_capacity(leds.len());
    for (d, range) in devices.iter().zip(ranges) {
        // Only a keyboard has room for the shapes that need keys.
        let place = if d.kind == DeviceKind::Keyboard { Place::Keys } else { Place::Few };
        let names = d.zones.iter().flat_map(|z| (0..z.led_count).map(move |k| z.led_names.get(k).map(String::as_str)));
        let names = names.chain(std::iter::repeat(None));
        let own = seed_of(&d.id);
        for (n, (i, name)) in range.clone().zip(names).enumerate() {
            let (Some(at), Some(canvas)) = (local.get(i), leds.get(i)) else { break };
            out.push(Light {
                at: [at.x, at.y],
                canvas: [canvas.x, canvas.y],
                place,
                // The same for the same light, whatever devices come and go.
                seed: own ^ (n as u32).wrapping_mul(0x9e37_79b9),
                device: &d.id,
                kind: Some(d.kind),
                key: name.and_then(place_of),
                led: n as u32,
            });
        }
    }
    out
}

/// A number of a device's own, from its id (FNV-1a).
fn seed_of(id: &str) -> u32 {
    id.bytes().fold(0x811c_9dc5, |h: u32, b| (h ^ u32::from(b)).wrapping_mul(0x0100_0193))
}

#[cfg(test)]
mod tests {
    use crate::animation::{Animation, AreaPart, Motion, Track};
    use crate::chroma::{ChromaDevice, ChromaFrame, ChromaGrid};
    use crate::color::Rgb;
    use crate::device::{DeviceKind, OutputMode, ZoneInfo, ZoneLayout};
    use crate::engine::{Calibration, Engine, EngineDevice};
    use crate::game_effects::{GameEffect, Level, Match, Only, OnlyRule, When};
    use crate::layout::Placement;
    use crate::reactions::{ReactionRule, ReactionSpec};
    use crate::scene::SceneSpec;
    use crate::signals::{Event, SignalBus};
    use std::sync::Arc;

    const RED: Rgb = Rgb::new(255, 0, 0);
    const BLUE: Rgb = Rgb::new(0, 0, 255);

    fn device(id: &str, kind: DeviceKind, names: &[&str]) -> EngineDevice {
        let mut zone = ZoneInfo::new("z", names.len(), ZoneLayout::Linear);
        zone.led_names = names.iter().map(|n| n.to_string()).collect();
        EngineDevice {
            id: id.into(),
            kind,
            zones: vec![zone],
            placement: Placement::default(),
            parts: Vec::new(),
            output: OutputMode::Live { max_fps: 60.0 },
            calibration: Calibration::default(),
            reactions: true,
        }
    }

    /// A keyboard of three keys and a strip of two lights, dark, with these rules.
    fn engine(rules: Vec<ReactionRule>, strip_reacts: bool) -> Engine {
        let mut strip = device("strip", DeviceKind::LedStrip, &["", ""]);
        strip.reactions = strip_reacts;
        let mut e = Engine::new();
        e.set_devices(vec![device("kb", DeviceKind::Keyboard, &["W", "A", "Esc"]), strip]);
        e.set_scene(SceneSpec { reactions: rules, ..Default::default() }).unwrap();
        e
    }

    fn still(color: Rgb) -> Track {
        Track { colors: vec![color], ..Track::new(Motion::Still) }
    }

    fn rule(tracks: Vec<Track>) -> ReactionRule {
        ReactionRule {
            enabled: true,
            event: "hit".into(),
            effect: ReactionSpec::Animation(Animation { duration_ms: 2000, pause_ms: 0, tracks }),
            devices: None,
            scale_by_value: false,
            hold: None,
            under: false,
        }
    }

    fn frame(e: &Engine, device: usize) -> Vec<Rgb> {
        let mut out = Vec::new();
        e.device_frame(device, &mut out);
        out
    }

    #[test]
    fn an_animation_lights_the_keys_its_area_names_and_no_device_without_game_effects() {
        let w = AreaPart { keys: Some(vec!["KeyW".into()]), ..Default::default() };
        let strips = AreaPart { kinds: Some(vec![DeviceKind::LedStrip]), ..Default::default() };
        let tracks = vec![Track { area: Some(vec![w]), ..still(RED) }, Track { area: Some(vec![strips]), ..still(BLUE) }];
        let mut e = engine(vec![rule(tracks)], true);
        assert_eq!(e.push_event(&Event::new("hit"), 0.0), 1);
        e.render(0.1, 0.016, &SignalBus::new());
        assert_eq!(frame(&e, 0), [RED, Rgb::BLACK, Rgb::BLACK], "W, not A or Esc");
        assert_eq!(frame(&e, 1), [BLUE; 2], "the strip by its kind");

        let mut e = engine(vec![rule(vec![still(RED)])], false);
        e.push_event(&Event::new("hit"), 0.0);
        e.render(0.1, 0.016, &SignalBus::new());
        assert_eq!(frame(&e, 0), [RED; 3]);
        assert_eq!(frame(&e, 1), [Rgb::BLACK; 2], "game effects are off on the strip");
    }

    #[test]
    fn beneath_a_games_own_lighting_a_reaction_shows_where_the_game_leaves_room() {
        let mut under = rule(vec![still(BLUE)]);
        under.under = true;
        let mut e = engine(vec![under], true);
        assert!(e.draws_under());
        let mut game = ChromaFrame::new("game");
        // W red, the rest of the keyboard left to what lies beneath.
        let cells = (0..132).map(|i| if i == 2 * 22 + 3 { (RED, 255) } else { (Rgb::BLACK, 0) });
        game.set(ChromaDevice::Keyboard, Some(ChromaGrid::over(6, 22, cells)));
        e.set_chroma(Some(Arc::new(game)));
        e.push_event(&Event::new("hit"), 0.0);
        // The game's lighting has faded in after a second.
        for i in 0..60 {
            e.render(f64::from(i) * 0.016, 0.016, &SignalBus::new());
        }
        assert_eq!(frame(&e, 0), [RED, BLUE, BLUE]);

        // Over it, the reaction hides the game's red.
        let mut e2 = engine(vec![rule(vec![still(BLUE)])], true);
        assert!(!e2.draws_under());
        let mut game = ChromaFrame::new("game");
        game.set(ChromaDevice::Keyboard, Some(ChromaGrid::fill(RED)));
        e2.set_chroma(Some(Arc::new(game)));
        e2.push_event(&Event::new("hit"), 0.0);
        for i in 0..60 {
            e2.render(f64::from(i) * 0.016, 0.016, &SignalBus::new());
        }
        assert_eq!(frame(&e2, 0), [BLUE; 3]);
    }

    fn low_health(color: Rgb, under: bool) -> GameEffect {
        let level = Level::new(0.0, Some(Animation::of(1000, still(color))));
        let when = When::Value { signal: "hp".into(), of: None };
        let only = Only { matches: Match::All, rules: vec![OnlyRule { signal: "alive".into(), above: Some(1.0), below: None }] };
        GameEffect {
            id: "hp".into(),
            name: "Low health".into(),
            enabled: true,
            game: None,
            when,
            levels: vec![level, Level::new(30.0, None)],
            margin: 0.0,
            blend: false,
            bar: None,
            only: Some(only),
            under,
        }
    }

    #[test]
    fn game_effects_lie_over_a_games_lighting_and_beneath_the_reactions() {
        let mut e = engine(vec![rule(vec![still(BLUE)])], true);
        let mut scene = SceneSpec { reactions: vec![rule(vec![still(BLUE)])], ..Default::default() };
        scene.game_effects = vec![low_health(RED, false)];
        e.set_scene(scene.clone()).unwrap();
        assert_eq!(e.bound_signals(), ["alive", "hp"], "the loop wakes for what the effects read");
        let mut signals = SignalBus::new();
        signals.set("hp", 10.0);
        signals.set("alive", 1.0);
        let mut game = ChromaFrame::new("game");
        game.set(ChromaDevice::Keyboard, Some(ChromaGrid::fill(Rgb::new(0, 255, 0))));
        e.set_chroma(Some(Arc::new(game)));
        for i in 0..60 {
            e.render(f64::from(i) * 0.016, 0.016, &signals);
        }
        assert_eq!(frame(&e, 0), [RED; 3], "over the game's green");
        e.push_event(&Event::new("hit"), 1.0);
        e.render(1.1, 0.016, &signals);
        assert_eq!(frame(&e, 0), [BLUE; 3], "the reaction over the effect");

        // Beneath the game's lighting, it shows only where the game leaves room.
        scene.game_effects = vec![low_health(RED, true)];
        scene.reactions.clear();
        e.set_scene(scene).unwrap();
        assert!(e.draws_under());
        for i in 0..30 {
            e.render(3.0 + f64::from(i) * 0.016, 0.016, &signals);
        }
        assert_eq!(frame(&e, 0), [Rgb::new(0, 255, 0); 3], "the game covers all of the keyboard");
    }

    #[test]
    fn a_game_effect_that_stands_still_lets_the_engine_rest() {
        let mut e = engine(Vec::new(), true);
        e.set_scene(SceneSpec { game_effects: vec![low_health(RED, false)], ..Default::default() }).unwrap();
        let mut signals = SignalBus::new();
        signals.set("hp", 10.0);
        signals.set("alive", 1.0);
        for i in 0..3 {
            e.render(f64::from(i) * 0.016, 0.016, &signals);
        }
        assert_eq!(frame(&e, 1), [RED; 2]);
        assert!(e.is_settled());
        assert_eq!(e.overlay(1), Some("a game effect is showing"));
    }

    #[test]
    fn a_held_animation_that_stands_still_lets_the_engine_rest_and_names_its_state() {
        let mut held = rule(vec![still(RED)]);
        held.hold = Some("shield".into());
        let mut e = engine(vec![held], true);
        let mut on = SignalBus::new();
        on.set_for("shield", 1.0, std::time::Duration::from_secs(600));
        e.push_event(&Event::new("hit"), 0.0);
        for i in 0..5 {
            e.render(0.1 * f64::from(i), 0.016, &on);
        }
        assert!(e.is_settled(), "red that stays red");
        assert_eq!(e.held_states().collect::<Vec<_>>(), ["shield"]);
        e.render(0.6, 0.016, &SignalBus::new());
        assert!(!e.is_settled(), "fading out once the shield is down");
        assert_eq!(e.held_states().count(), 0);
    }

    /// A scene of `effects` game effects that all show, each with `tracks` big stars that
    /// move over the desk and drag a trail of three seconds, over a red one.
    fn heavy(effects: usize, tracks: usize) -> SceneSpec {
        let at = |i: usize| serde_json::json!({ "at": i as f32 / 7.0, "form": "star", "x": i as f32 / 7.0, "y": 0.5, "w": 20, "h": 6, "line": 1.5 });
        let star = serde_json::json!({
            "motion": "shape", "colors": ["#0000ff"], "runs": 50,
            "shape": { "keyframes": (0..8).map(at).collect::<Vec<_>>(), "trail_ms": 3000 },
        });
        let effect = |tracks: Vec<serde_json::Value>| -> GameEffect {
            let when = serde_json::json!({ "type": "value", "signal": "mem.load" });
            let level = serde_json::json!({ "from": 0, "animation": { "duration_ms": 20_000, "tracks": tracks } });
            serde_json::from_value(serde_json::json!({ "id": "e", "when": when, "levels": [level] })).unwrap()
        };
        // Clones of one star, so that its flashes are counted once.
        let mut stars = effect(vec![star]);
        let animation = stars.levels[0].animation.as_mut().unwrap();
        animation.tracks = vec![animation.tracks[0].clone(); tracks];
        let named = |(i, e): (usize, GameEffect)| GameEffect { id: format!("e{i}"), ..e };
        let top = effect(vec![serde_json::json!({ "motion": "still", "colors": ["#ff0000"] })]);
        let all = vec![stars; effects].into_iter().chain([top]).enumerate().map(named);
        SceneSpec { game_effects: all.collect(), ..Default::default() }
    }

    #[test]
    fn a_scene_made_to_be_heavy_takes_no_longer_than_a_picture_may() {
        let mut e = Engine::new();
        let strips = (0..10).map(|i| device(&format!("s{i}"), DeviceKind::LedStrip, &[""; 100]));
        e.set_devices(strips.collect());
        let mut signals = SignalBus::new();
        signals.set("mem.load", 50.0);
        let frames = |e: &mut Engine| {
            e.render(0.0, 0.016, &signals);
            let start = std::time::Instant::now();
            (1..6).for_each(|i| e.render(f64::from(i), 0.016, &signals));
            start.elapsed() / 5
        };
        let mut two = heavy(1, 2);
        for t in &mut two.game_effects[0].levels[0].animation.as_mut().unwrap().tracks {
            t.figure.as_mut().unwrap().trail_ms = 0;
        }
        e.set_scene(two).unwrap();
        frames(&mut e);
        assert!(!e.is_crowded(), "two stars fit");
        // 62 effects of 4 stars: 17 seconds a picture once. It takes 7 ms in a release
        // build; the limit here leaves room for a debug build on a busy PC.
        e.set_scene(heavy(62, 4)).unwrap();
        let took = frames(&mut e);
        assert!(e.is_crowded());
        assert!(took < std::time::Duration::from_millis(1500), "{took:?} a picture");
        assert!((0..10).all(|d| frame(&e, d) == [RED; 100]), "the topmost shows");
        e.set_scene(SceneSpec::default()).unwrap();
        frames(&mut e);
        assert!(!e.is_crowded());
    }

    #[test]
    fn a_scene_has_only_so_many_tracks_and_shapes_in_its_animations() {
        use crate::scene::limits::{MAX_SHAPES, MAX_TRACKS};
        assert_eq!(heavy(63, 4).check_limits(), Ok(()));
        let e = heavy(40, 8).check_limits().unwrap_err();
        assert!(40 * 8 > MAX_SHAPES && e.contains(&format!("{MAX_SHAPES}")) && e.contains("shapes"), "{e}");
        // Plain tracks, in every level of an effect and in the reactions.
        let scene = |levels: usize, rules: usize| {
            let track = serde_json::json!({ "motion": "still", "colors": ["#ff0000"] });
            let level = |i: usize| serde_json::json!({ "from": i, "animation": { "duration_ms": 1000, "tracks": vec![track.clone(); 8] } });
            let levels: Vec<_> = (0..levels).map(level).collect();
            let effect = |i: usize| serde_json::json!({ "id": format!("e{i}"), "when": { "type": "value", "signal": "mem.load" }, "levels": levels });
            let mut s: SceneSpec = serde_json::from_value(serde_json::json!({ "game_effects": (0..64).map(effect).collect::<Vec<_>>() })).unwrap();
            s.reactions = vec![rule(vec![still(RED)]); rules];
            s
        };
        assert_eq!(MAX_TRACKS, 64 * 4 * 8);
        assert_eq!(scene(4, 0).check_limits(), Ok(()));
        for over in [scene(4, 1), scene(5, 0)] {
            let e = over.check_limits().unwrap_err();
            assert!(e.contains("2048") && e.contains("tracks"), "{e}");
        }
    }
}
