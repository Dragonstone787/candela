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
}
