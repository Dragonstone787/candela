//! Animations as reactions: where they draw, how long, held, scaled and beneath a game.

use super::*;
use crate::animation::{Light, Place};
use crate::device::DeviceKind;

/// Four lights of a strip, then four of a fan, each in a row.
fn points() -> Vec<LedPoint> {
    (0..8)
        .map(|i| LedPoint { x: (i % 4) as f32 / 3.0, y: 0.5, device: i / 4, zone: 0, index: i % 4, zone_len: 4 })
        .collect()
}

fn ids() -> Vec<String> {
    vec!["strip".into(), "fan".into()]
}

fn lights(points: &[LedPoint]) -> Vec<Light<'static>> {
    points
        .iter()
        .enumerate()
        .map(|(i, p)| Light {
            at: [p.x, p.y],
            canvas: [p.x, p.y],
            place: Place::Few,
            seed: i as u32,
            device: if p.device == 0 { "strip" } else { "fan" },
            kind: Some(if p.device == 0 { DeviceKind::LedStrip } else { DeviceKind::Fan }),
            key: None,
            led: u32::from(p.index),
        })
        .collect()
}

/// Rules laid over the eight lights; `quiet` marks lights no reaction takes.
fn runtime(rules: Vec<ReactionRule>, quiet: Option<&[bool]>) -> ReactionRuntime {
    let mut rt = ReactionRuntime::new();
    rt.set_rules(rules);
    let (points, ids) = (points(), ids());
    let lights = lights(&points);
    rt.resolve_masks(&points, &ids, quiet, Some(&Lights::new(&lights)));
    rt
}

fn rule(effect: ReactionSpec) -> ReactionRule {
    ReactionRule {
        enabled: true,
        event: "hit".into(),
        effect,
        devices: None,
        scale_by_value: false,
        hold: None,
        under: false,
    }
}

/// A red that stays as it is, for a round of `ms`.
fn red(ms: u32) -> ReactionSpec {
    ReactionSpec::Animation(Animation::of(ms, Track { colors: vec![Rgb::new(255, 0, 0)], ..Track::new(Motion::Still) }))
}

/// What the eight lights show at `now`, with these signals.
fn drawn(rt: &mut ReactionRuntime, now: f64, signals: &SignalBus) -> Vec<Color> {
    let mut canvas = vec![Color::BLACK; 8];
    rt.render(now, &points(), &mut canvas, signals);
    canvas
}

fn state(on: bool) -> SignalBus {
    let mut bus = SignalBus::new();
    bus.set_for("shield", f32::from(u8::from(on)), std::time::Duration::from_secs(600));
    bus
}

fn reds(canvas: &[Color]) -> Vec<f32> {
    canvas.iter().map(|c| (c.r * 100.0).round() / 100.0).collect()
}

#[test]
fn an_animation_plays_its_round_once_on_every_light() {
    let mut rt = runtime(vec![rule(red(500))], None);
    assert_eq!(rt.trigger(&Event::new("hit"), 0.0), 1);
    assert_eq!(reds(&drawn(&mut rt, 0.25, &SignalBus::new())), vec![1.0; 8]);
    assert_eq!(drawn(&mut rt, 0.5, &SignalBus::new()), vec![Color::BLACK; 8], "its round is over");
    assert_eq!(rt.active_count(), 0);
}

#[test]
fn an_animation_keeps_to_its_devices_and_leaves_the_quiet_ones_out() {
    let mut only_fan = rule(red(500));
    only_fan.devices = Some(vec!["fan".into()]);
    let mut rt = runtime(vec![only_fan], None);
    rt.trigger(&Event::new("hit"), 0.0);
    assert_eq!(reds(&drawn(&mut rt, 0.1, &SignalBus::new())), [0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0]);
    assert!(rt.lights(4..8) && !rt.lights(0..4), "it lights the fan, not the strip");

    let quiet = [false, false, false, false, true, true, true, true];
    let mut rt = runtime(vec![rule(red(500))], Some(&quiet));
    rt.trigger(&Event::new("hit"), 0.0);
    assert_eq!(reds(&drawn(&mut rt, 0.1, &SignalBus::new())), [1.0, 1.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0]);
    let started = runtime(vec![rule(red(500))], Some(&[true; 8])).trigger_described(&Event::new("hit"), 0.0);
    assert!(started[0].contains("but on no LED"), "{started:?}");
}

#[test]
fn without_the_lights_laid_out_an_animation_draws_nothing() {
    let mut rt = ReactionRuntime::new();
    rt.set_rules(vec![rule(red(500))]);
    assert!(rt.wants_lights());
    rt.resolve_masks(&points(), &ids(), None, None);
    rt.trigger(&Event::new("hit"), 0.0);
    assert_eq!(drawn(&mut rt, 0.1, &SignalBus::new()), vec![Color::BLACK; 8]);
    assert!(!rt.lights(0..8));
}

#[test]
fn a_held_animation_repeats_with_its_pause_while_its_state_lasts_and_fades_out_after() {
    // Red for the first 200 ms of a 400 ms round, then 100 ms of rest: 500 ms each.
    let mut a = Animation::of(400, Track { colors: vec![Rgb::new(255, 0, 0)], length_ms: Some(200), ..Track::new(Motion::Still) });
    a.pause_ms = 100;
    let mut held = rule(ReactionSpec::Animation(a));
    held.hold = Some("shield".into());
    let mut rt = runtime(vec![held], None);
    rt.trigger(&Event::new("hit"), 0.0);
    let on = state(true);
    assert_eq!(reds(&drawn(&mut rt, 0.1, &on))[0], 1.0);
    assert_eq!(reds(&drawn(&mut rt, 0.3, &on))[0], 0.0, "the rest of its round");
    assert_eq!(reds(&drawn(&mut rt, 0.45, &on))[0], 0.0, "its pause");
    assert_eq!(reds(&drawn(&mut rt, 0.6, &on))[0], 1.0, "the next round");
    assert_eq!(rt.trigger(&Event::new("hit"), 0.7), 0, "it plays once at a time");
    // The state ends as the third round begins: that one fades out over 350 ms.
    let off = state(false);
    assert_eq!(reds(&drawn(&mut rt, 1.0, &off))[0], 1.0);
    let half = drawn(&mut rt, 1.175, &off)[0].r;
    assert!((0.45..0.55).contains(&half), "half way out: {half}");
    assert_eq!(reds(&drawn(&mut rt, 1.36, &off))[0], 0.0);
    assert_eq!(rt.active_count(), 0, "and it is over");
}

#[test]
fn released_in_its_first_round_a_held_animation_plays_that_round_out() {
    let mut held = rule(red(400));
    held.hold = Some("shield".into());
    let mut rt = runtime(vec![held], None);
    // A test event: there is no state at all.
    rt.trigger(&Event::new("hit"), 0.0);
    let none = SignalBus::new();
    assert_eq!(reds(&drawn(&mut rt, 0.05, &none))[0], 1.0);
    assert_eq!(reds(&drawn(&mut rt, 0.39, &none))[0], 1.0, "as long as one round");
    assert_eq!(reds(&drawn(&mut rt, 0.41, &none))[0], 0.0);
    assert_eq!(rt.active_count(), 0);
}

#[test]
fn scaled_by_its_value_an_animation_is_as_strong_as_the_event() {
    let mut scaled = rule(red(500));
    scaled.scale_by_value = true;
    let mut rt = runtime(vec![scaled], None);
    rt.trigger(&Event { value: Some(0.5), ..Event::new("hit") }, 0.0);
    let r = drawn(&mut rt, 0.1, &SignalBus::new())[0].r;
    assert!((0.45..0.55).contains(&r), "{r}");
}

#[test]
fn those_drawn_beneath_a_games_lighting_come_in_a_pass_of_their_own() {
    let mut under = rule(red(500));
    under.under = true;
    let blue = ReactionSpec::Animation(Animation::of(500, Track { colors: vec![Rgb::new(0, 0, 255)], ..Track::new(Motion::Still) }));
    let mut rt = runtime(vec![under, rule(blue)], None);
    assert!(rt.any_under());
    rt.trigger(&Event::new("hit"), 0.0);
    rt.update(0.1, &SignalBus::new());
    let mut canvas = vec![Color::BLACK; 8];
    rt.draw(0.1, &points(), &mut canvas, true, &mut Room::of(rt.loads(0.1)));
    assert_eq!((canvas[0].r, canvas[0].b), (1.0, 0.0), "only the one beneath");
    canvas.fill(Color::BLACK);
    rt.draw(0.1, &points(), &mut canvas, false, &mut Room::of(rt.loads(0.1)));
    assert_eq!((canvas[0].r, canvas[0].b), (0.0, 1.0), "only the one over");
    // Drawn whole, the one over comes last.
    assert_eq!(drawn(&mut rt, 0.2, &SignalBus::new())[0].b, 1.0);
}

#[test]
fn a_held_animation_that_stands_still_lets_a_loop_rest_until_its_state_ends() {
    let mut held = rule(red(1000));
    held.hold = Some("shield".into());
    let mut rt = runtime(vec![held.clone()], None);
    rt.trigger(&Event::new("hit"), 0.0);
    drawn(&mut rt, 0.5, &state(true));
    assert!(!rt.moves(), "a still red stays as it is");
    assert_eq!(rt.holding().collect::<Vec<_>>(), ["shield"], "what the loop must watch");
    drawn(&mut rt, 0.6, &state(false));
    assert!(rt.moves(), "fading out");
    assert_eq!(rt.holding().count(), 0);

    // One that moves, or comes again every round, keeps the loop going.
    let breathing = Animation::of(1000, Track::new(Motion::Breathe));
    let mut paused = Animation::of(1000, Track::new(Motion::Still));
    paused.pause_ms = 500;
    for a in [breathing, paused] {
        let mut rt = runtime(vec![ReactionRule { effect: ReactionSpec::Animation(a), ..held.clone() }], None);
        rt.trigger(&Event::new("hit"), 0.0);
        drawn(&mut rt, 0.5, &state(true));
        assert!(rt.moves());
    }
    // So does one that plays once, until it is over.
    let mut rt = runtime(vec![rule(red(500))], None);
    rt.trigger(&Event::new("hit"), 0.0);
    drawn(&mut rt, 0.1, &SignalBus::new());
    assert!(rt.moves());
}

#[test]
fn an_animation_reaction_reads_and_saves_in_the_contracts_form() {
    let json = serde_json::json!({
        "event": "hit",
        "effect": { "type": "animation", "duration_ms": 800, "tracks": [{ "motion": "ring", "colors": ["#ff0000"] }] },
        "under": true
    });
    let r: ReactionRule = serde_json::from_value(json.clone()).unwrap();
    assert!(r.under);
    assert_eq!((r.effect.kind(), r.effect.duration_s(), r.effect.color()), ("animation", 0.8, Rgb::new(255, 0, 0)));
    let back = serde_json::to_value(&r).unwrap();
    assert_eq!(back["effect"], json["effect"]);
    assert_eq!(back["under"], true);
    assert!(serde_json::to_value(rule(red(500))).unwrap().get("under").is_none(), "left out when off");
}

#[test]
fn changing_an_animations_colour_writes_its_motions_own_colours_out_first() {
    let mut effect = ReactionSpec::Animation(Animation::of(800, Track::new(Motion::Ring)));
    let own = Motion::Ring.info().colors;
    assert_eq!(effect.color(), own[0]);
    *effect.color_mut() = Rgb::new(1, 2, 3);
    let ReactionSpec::Animation(a) = &effect else { unreachable!() };
    assert_eq!(a.tracks[0].colors[0], Rgb::new(1, 2, 3));
    assert_eq!(a.tracks[0].colors[1..], own[1..]);
}

#[test]
fn an_animation_out_of_bounds_is_refused_with_the_scene() {
    let mut scene = crate::scene::SceneSpec::starter();
    scene.reactions.push(rule(red(50)));
    let e = scene.check_limits().unwrap_err();
    assert!(e.contains("its animation: a round lasts 100 to 20000 ms, not 50"), "{e}");
}

#[test]
fn the_canvas_picture_shows_an_animation_over_the_whole_desk_without_its_areas() {
    let mut a = Animation::of(500, Track { colors: vec![Rgb::new(255, 0, 0)], ..Track::new(Motion::Still) });
    let only_keys = vec![crate::animation::AreaPart { keys: Some(vec!["KeyW".into()]), ..Default::default() }];
    a.tracks.push(Track { colors: vec![Rgb::new(0, 0, 255)], area: Some(only_keys), ..Track::new(Motion::Still) });
    let mut rt = runtime(vec![rule(ReactionSpec::Animation(a))], None);
    rt.trigger(&Event::new("hit"), 0.0);
    let grid: Vec<LedPoint> = (0..4).map(|i| LedPoint { x: i as f32 / 3.0, ..points()[0] }).collect();
    let mut canvas = vec![Color::BLACK; 4];
    rt.render_unfiltered(0.1, &grid, &mut canvas);
    assert!(canvas.iter().all(|c| (c.r, c.b) == (1.0, 0.0)), "red, not the keys' blue: {canvas:?}");
}
