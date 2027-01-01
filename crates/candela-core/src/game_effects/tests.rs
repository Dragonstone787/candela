//! Effects from a game's values, every rule with time from outside.

use super::*;
use crate::animation::{Animation, Light, Lights, Motion, Place, Room, Track};
use crate::color::{Color, Rgb};
use crate::device::DeviceKind;
use crate::signals::Event;

const RED: Rgb = Rgb::new(255, 0, 0);
const BLUE: Rgb = Rgb::new(0, 0, 255);

/// A colour that stays as it is, in rounds of `ms`.
fn still(color: Rgb, ms: u32) -> Animation {
    Animation::of(ms, Track { colors: vec![color], ..Track::new(Motion::Still) })
}

fn level(from: f32, color: Option<Rgb>) -> Level {
    Level::new(from, color.map(|c| still(c, 1000)))
}

fn once(from: f32, color: Rgb) -> Level {
    Level { play: Play::Once, ..Level::new(from, Some(still(color, 500))) }
}

fn effect(when: When, levels: Vec<Level>) -> GameEffect {
    GameEffect {
        id: "e1".into(),
        name: "Test".into(),
        enabled: true,
        game: None,
        when,
        levels,
        margin: 0.0,
        blend: false,
        bar: None,
        only: None,
        under: false,
    }
}

fn value(signal: &str) -> When {
    When::Value { signal: signal.into(), of: None }
}

/// Health: red from 0, blue from 25, nothing from 60.
fn health() -> GameEffect {
    effect(value("hp"), vec![level(0.0, Some(RED)), level(25.0, Some(BLUE)), level(60.0, None)])
}

/// Ten lights of one strip in a row.
fn lights() -> Vec<Light<'static>> {
    (0..10)
        .map(|i| Light {
            at: [i as f32, 0.0],
            canvas: [i as f32 / 9.0, 0.5],
            place: Place::Few,
            seed: i,
            device: "strip",
            kind: Some(DeviceKind::LedStrip),
            key: None,
            led: i,
        })
        .collect()
}

fn running(effects: Vec<GameEffect>, quiet: Option<&[bool]>) -> GameEffects {
    let mut fx = GameEffects::default();
    fx.set_effects(effects);
    let lights = lights();
    fx.resolve(Some(&Lights::new(&lights)), quiet);
    fx
}

fn bus(values: &[(&str, f32)]) -> SignalBus {
    let mut bus = SignalBus::new();
    for (name, v) in values {
        bus.set(*name, *v);
    }
    bus
}

/// What the ten lights show at `now`: red and blue of each, rounded.
fn look(fx: &mut GameEffects, now: f64, signals: &SignalBus) -> Vec<(f32, f32)> {
    fx.update(now, signals);
    let mut canvas = vec![Color::BLACK; 10];
    fx.draw(now, &mut canvas, true, &mut Room::of(fx.loads(now)));
    fx.draw(now, &mut canvas, false, &mut Room::of(fx.loads(now)));
    canvas.iter().map(|c| ((c.r * 100.0).round() / 100.0, (c.b * 100.0).round() / 100.0)).collect()
}

/// What the first light shows.
fn first(fx: &mut GameEffects, now: f64, signals: &SignalBus) -> (f32, f32) {
    look(fx, now, signals)[0]
}

const DARK: (f32, f32) = (0.0, 0.0);
const R: (f32, f32) = (1.0, 0.0);
const B: (f32, f32) = (0.0, 1.0);

#[test]
fn a_value_shows_the_level_it_is_in_and_nothing_below_the_first_or_without_an_animation() {
    let mut fx = running(vec![health()], None);
    assert_eq!(first(&mut fx, 0.0, &bus(&[("hp", 10.0)])), R);
    assert_eq!(first(&mut fx, 1.0, &bus(&[("hp", 40.0)])), B, "at once, the red fading out beneath");
    first(&mut fx, 2.0, &bus(&[("hp", 80.0)]));
    assert_eq!(first(&mut fx, 2.4, &bus(&[("hp", 80.0)])), DARK, "the top level shows nothing");
    let mut below = effect(value("hp"), vec![level(10.0, Some(RED))]);
    below.id = "below".into();
    let mut fx = running(vec![below], None);
    assert_eq!(first(&mut fx, 0.0, &bus(&[("hp", 5.0)])), DARK, "below the first level");
}

#[test]
fn the_level_changes_back_only_once_the_value_is_past_the_margin() {
    let mut e = health();
    e.margin = 2.0;
    let mut fx = running(vec![e], None);
    assert_eq!(first(&mut fx, 0.0, &bus(&[("hp", 30.0)])), B);
    assert_eq!(first(&mut fx, 1.0, &bus(&[("hp", 24.0)])), B, "not two below its border yet");
    assert_eq!(first(&mut fx, 2.0, &bus(&[("hp", 22.9)])), R);
    assert_eq!(first(&mut fx, 3.0, &bus(&[("hp", 24.0)])), R, "up again only at the border itself");
    assert_eq!(first(&mut fx, 4.0, &bus(&[("hp", 25.0)])), B);
}

#[test]
fn with_of_the_value_is_a_share_of_another_signal() {
    let mut e = health();
    e.when = When::Value { signal: "hp".into(), of: Some("hp_max".into()) };
    let mut fx = running(vec![e], None);
    assert_eq!(first(&mut fx, 0.0, &bus(&[("hp", 30.0), ("hp_max", 200.0)])), R, "15 %");
    assert_eq!(first(&mut fx, 1.0, &bus(&[("hp", 30.0), ("hp_max", 100.0)])), B, "30 %");
    first(&mut fx, 3.0, &bus(&[("hp", 30.0), ("hp_max", 0.0)]));
    assert_eq!(first(&mut fx, 3.4, &bus(&[("hp", 30.0), ("hp_max", 0.0)])), DARK, "a share of nothing is nothing");
    first(&mut fx, 4.0, &bus(&[("hp", 30.0), ("hp_max", 100.0)]));
    first(&mut fx, 5.0, &bus(&[("hp", 30.0)]));
    assert_eq!(first(&mut fx, 5.4, &bus(&[("hp", 30.0)])), DARK, "nor of what isn't there");
}

#[test]
fn a_value_that_goes_away_or_stale_shows_nothing_after_a_short_fade() {
    let mut fx = running(vec![health()], None);
    assert_eq!(first(&mut fx, 0.0, &bus(&[("hp", 10.0)])), R);
    let r = first(&mut fx, 1.0, &SignalBus::new()).0;
    assert_eq!(r, 1.0, "it begins to fade out");
    let r = first(&mut fx, 1.175, &SignalBus::new()).0;
    assert!((0.45..0.55).contains(&r), "half way out: {r}");
    assert_eq!(first(&mut fx, 1.4, &SignalBus::new()), DARK);
    let mut stale = SignalBus::new();
    stale.set_for("hp", 10.0, std::time::Duration::ZERO);
    assert_eq!(first(&mut fx, 2.0, &stale), DARK, "a stale value is no value");
}

#[test]
fn a_once_plays_when_the_value_gets_there_but_never_for_the_first_value() {
    let e = effect(value("xp"), vec![level(0.0, None), once(50.0, RED)]);
    let mut fx = running(vec![e], None);
    assert_eq!(first(&mut fx, 0.0, &bus(&[("xp", 70.0)])), DARK, "the first value only tells where it is");
    assert_eq!(first(&mut fx, 1.0, &bus(&[("xp", 40.0)])), DARK);
    assert_eq!(first(&mut fx, 2.0, &bus(&[("xp", 55.0)])), R, "it got there");
    assert_eq!(first(&mut fx, 2.4, &bus(&[("xp", 58.0)])), R, "for its round");
    assert_eq!(first(&mut fx, 2.5, &bus(&[("xp", 58.0)])), DARK, "and once");
    assert!(!fx.moves());
    // Gone and back: that is a first value again.
    first(&mut fx, 3.0, &SignalBus::new());
    first(&mut fx, 4.0, &bus(&[("xp", 40.0)]));
    assert_eq!(first(&mut fx, 5.0, &bus(&[("xp", 55.0)])), R);
}

#[test]
fn rising_and_falling_say_from_which_side_a_once_comes() {
    let falling = Level { entered: Entered::Falling, ..once(50.0, RED) };
    let e = effect(value("fuel"), vec![level(0.0, None), falling, level(80.0, None)]);
    let mut fx = running(vec![e], None);
    first(&mut fx, 0.0, &bus(&[("fuel", 90.0)]));
    assert_eq!(first(&mut fx, 1.0, &bus(&[("fuel", 70.0)])), R, "down into it");
    first(&mut fx, 2.0, &bus(&[("fuel", 40.0)]));
    assert_eq!(first(&mut fx, 3.0, &bus(&[("fuel", 60.0)])), DARK, "up into it");
    let rising = Level { entered: Entered::Rising, ..once(50.0, RED) };
    let mut e = effect(value("fuel"), vec![level(0.0, None), rising, level(80.0, None)]);
    e.id = "rising".into();
    let mut fx = running(vec![e], None);
    first(&mut fx, 0.0, &bus(&[("fuel", 90.0)]));
    assert_eq!(first(&mut fx, 1.0, &bus(&[("fuel", 70.0)])), DARK);
    first(&mut fx, 2.0, &bus(&[("fuel", 40.0)]));
    assert_eq!(first(&mut fx, 3.0, &bus(&[("fuel", 60.0)])), R);
}

#[test]
fn a_change_plays_the_level_of_how_far_the_value_went_within_its_time() {
    let when = When::Change { signal: "hp".into(), way: Way::Down, within_ms: 1000 };
    let mut fx = running(vec![effect(when, vec![once(5.0, RED), once(30.0, BLUE)])], None);
    assert_eq!(first(&mut fx, 0.0, &bus(&[("hp", 100.0)])), DARK, "no change yet");
    assert_eq!(first(&mut fx, 0.1, &bus(&[("hp", 90.0)])), R, "down by 10");
    // Down by 40 within the same change: the higher level, once its turn has come.
    assert_eq!(first(&mut fx, 0.2, &bus(&[("hp", 60.0)])), R);
    assert!(fx.moves(), "it waits");
    assert_eq!(first(&mut fx, 0.45, &bus(&[("hp", 60.0)])), B);
    // A second later the change is over; the next one plays afresh.
    assert_eq!(first(&mut fx, 2.0, &bus(&[("hp", 60.0)])), DARK);
    assert_eq!(first(&mut fx, 2.1, &bus(&[("hp", 50.0)])), R);
    // Healing doesn't count downwards.
    assert_eq!(first(&mut fx, 4.0, &bus(&[("hp", 100.0)])), DARK);
    let up = When::Change { signal: "hp".into(), way: Way::Up, within_ms: 1000 };
    let mut fx = running(vec![effect(up, vec![once(5.0, RED)])], None);
    first(&mut fx, 0.0, &bus(&[("hp", 50.0)]));
    assert_eq!(first(&mut fx, 0.1, &bus(&[("hp", 40.0)])), DARK);
    assert_eq!(first(&mut fx, 0.2, &bus(&[("hp", 60.0)])), R, "up by 20 from the lowest");
}

#[test]
fn an_event_plays_the_level_of_its_value_or_of_how_often_it_came() {
    let kill = || When::Event { event: "kill".into(), count_ms: None };
    let mut fx = running(vec![effect(kill(), vec![once(1.0, RED), once(3.0, BLUE)])], None);
    first(&mut fx, 0.0, &SignalBus::new());
    assert_eq!(fx.event(&Event::new("kill"), 0.0), ["Test"], "no value counts as 1");
    assert_eq!(first(&mut fx, 0.1, &SignalBus::new()), R);
    fx.event(&Event { value: Some(5.0), ..Event::new("kill") }, 1.0);
    assert_eq!(first(&mut fx, 1.1, &SignalBus::new()), B);
    assert!(fx.event(&Event::new("death"), 2.0).is_empty());

    let streak = When::Event { event: "kill".into(), count_ms: Some(10_000) };
    let mut fx = running(vec![effect(streak, vec![once(1.0, RED), once(3.0, BLUE)])], None);
    for t in [0.0, 1.0] {
        fx.event(&Event::new("kill"), t);
        assert_eq!(first(&mut fx, t + 0.1, &SignalBus::new()), R);
    }
    fx.event(&Event::new("kill"), 2.0);
    assert_eq!(first(&mut fx, 2.1, &SignalBus::new()), B, "the third within ten seconds");
    fx.event(&Event::new("kill"), 20.0);
    assert_eq!(first(&mut fx, 20.1, &SignalBus::new()), R, "the others are too long ago");
}

#[test]
fn events_closer_than_a_third_of_a_second_wait_for_their_turn() {
    let kill = When::Event { event: "kill".into(), count_ms: None };
    let mut fx = running(vec![effect(kill, vec![once(1.0, RED), once(3.0, BLUE)])], None);
    fx.event(&Event::new("kill"), 0.0);
    fx.event(&Event { value: Some(3.0), ..Event::new("kill") }, 0.1);
    assert_eq!(first(&mut fx, 0.2, &SignalBus::new()), R);
    assert_eq!(first(&mut fx, 0.34, &SignalBus::new()), B, "its turn");
}

#[test]
fn only_lets_an_effect_show_while_other_values_allow_it() {
    let mut e = health();
    e.only = Some(Only { matches: Match::All, rules: vec![OnlyRule { signal: "alive".into(), above: Some(1.0), below: None }] });
    let mut fx = running(vec![e.clone()], None);
    assert_eq!(first(&mut fx, 0.0, &bus(&[("hp", 10.0)])), DARK, "a signal that isn't there holds nothing");
    assert_eq!(first(&mut fx, 1.0, &bus(&[("hp", 10.0), ("alive", 1.0)])), R, "at or above");
    assert_eq!(first(&mut fx, 2.0, &bus(&[("hp", 10.0), ("alive", 0.0)])), R, "fading out");
    assert_eq!(first(&mut fx, 3.0, &bus(&[("hp", 10.0), ("alive", 0.0)])), DARK);
    e.only = Some(Only {
        matches: Match::Any,
        rules: vec![
            OnlyRule { signal: "alive".into(), above: Some(1.0), below: None },
            OnlyRule { signal: "menu".into(), above: None, below: Some(0.0) },
        ],
    });
    e.id = "any".into();
    let mut fx = running(vec![e], None);
    assert_eq!(first(&mut fx, 0.0, &bus(&[("hp", 10.0), ("menu", 0.0)])), R, "one of them is enough");
}

fn bar(whole: bool) -> GameEffect {
    let mut e = effect(value("rpm"), vec![level(0.0, Some(RED)), level(50.0, Some(BLUE))]);
    e.bar = Some(Bar { from: 0.0, to: 100.0, angle: 0.0, fit: Fit::Area, whole });
    e
}

#[test]
fn a_bar_lights_up_to_the_value_and_each_light_shows_its_own_level() {
    let mut fx = running(vec![bar(false)], None);
    let seen = look(&mut fx, 0.0, &bus(&[("rpm", 45.0)]));
    assert_eq!(seen[..4], [R; 4]);
    assert_eq!(seen[4], (0.5, 0.0), "the light where the value is, half lit");
    assert_eq!(seen[5..], [DARK; 5]);
    let seen = look(&mut fx, 1.0, &bus(&[("rpm", 80.0)]));
    assert_eq!(seen[..5], [R; 5], "those standing for less than 50");
    assert_eq!(seen[5..8], [B; 3]);
    assert_eq!(seen[8..], [DARK; 2]);
    assert!(!fx.moves(), "a still bar lets the loop rest");
}

#[test]
fn a_whole_bar_shows_the_level_of_the_value_now() {
    let mut fx = running(vec![bar(true)], None);
    let seen = look(&mut fx, 0.0, &bus(&[("rpm", 80.0)]));
    assert_eq!(seen[..8], [B; 8]);
    assert_eq!(seen[8..], [DARK; 2]);
}

#[test]
fn a_blend_mixes_two_levels_by_where_the_value_is() {
    let mut e = effect(value("heat"), vec![level(0.0, Some(RED)), level(100.0, Some(BLUE))]);
    e.blend = true;
    let mut fx = running(vec![e], None);
    assert_eq!(first(&mut fx, 0.0, &bus(&[("heat", 25.0)])), (0.75, 0.25));
    assert_eq!(first(&mut fx, 1.0, &bus(&[("heat", 100.0)])), B);
    assert_eq!(first(&mut fx, 2.0, &bus(&[("heat", 0.0)])), R);
}

#[test]
fn a_switched_off_effect_shows_nothing_and_needs_no_lights() {
    let mut e = health();
    e.enabled = false;
    let mut fx = running(vec![e], None);
    assert!(!fx.wants_lights());
    assert_eq!(first(&mut fx, 0.0, &bus(&[("hp", 10.0)])), DARK);
    assert_eq!(fx.signals().count(), 0, "nothing to wake for");
}

#[test]
fn saving_keeps_what_shows_for_effects_that_stay_as_they_were() {
    let e = effect(value("xp"), vec![level(0.0, None), once(50.0, RED)]);
    let mut fx = running(vec![e.clone()], None);
    first(&mut fx, 0.0, &bus(&[("xp", 40.0)]));
    assert_eq!(first(&mut fx, 1.0, &bus(&[("xp", 55.0)])), R);
    fx.set_effects(vec![e.clone()]);
    let lights = lights();
    fx.resolve(Some(&Lights::new(&lights)), None);
    assert_eq!(first(&mut fx, 1.1, &bus(&[("xp", 55.0)])), R, "it plays on");
    let mut changed = e;
    changed.name = "Level up".into();
    fx.set_effects(vec![changed]);
    fx.resolve(Some(&Lights::new(&lights)), None);
    assert_eq!(first(&mut fx, 1.2, &bus(&[("xp", 55.0)])), DARK, "a changed one starts afresh, its value a first one");
}

#[test]
fn effects_beneath_a_games_lighting_and_devices_without_game_effects_are_kept_apart() {
    let mut under = health();
    under.under = true;
    let quiet: Vec<bool> = (0..10).map(|i| i >= 5).collect();
    let mut fx = running(vec![under], Some(&quiet));
    assert!(fx.any_under());
    fx.update(0.0, &bus(&[("hp", 10.0)]));
    let mut canvas = vec![Color::BLACK; 10];
    fx.draw(0.0, &mut canvas, false, &mut Room::of(fx.loads(0.0)));
    assert!(canvas.iter().all(|c| *c == Color::BLACK), "not in the pass over the game");
    fx.draw(0.0, &mut canvas, true, &mut Room::of(fx.loads(0.0)));
    assert!(canvas[..5].iter().all(|c| c.r == 1.0) && canvas[5..].iter().all(|c| *c == Color::BLACK));
    assert!(fx.lights(0..5) && !fx.lights(5..10));
}

#[test]
fn a_still_level_lets_the_loop_rest_and_one_that_moves_does_not() {
    let mut fx = running(vec![health()], None);
    first(&mut fx, 0.0, &bus(&[("hp", 10.0)]));
    assert!(!fx.moves());
    assert_eq!(fx.signals().collect::<Vec<_>>(), ["hp"]);
    let mut breathing = health();
    breathing.levels[0].animation = Some(Animation::of(1000, Track::new(Motion::Breathe)));
    let mut fx = running(vec![breathing], None);
    first(&mut fx, 0.0, &bus(&[("hp", 10.0)]));
    assert!(fx.moves());
}

#[test]
fn the_contracts_example_reads_and_saves_without_what_is_left_at_its_default() {
    let json = serde_json::json!({ "id": "k3f9", "name": "Low health", "enabled": true, "game": "cs2",
        "when": { "type": "value", "signal": "cs2.health" },
        "levels": [ { "from": 0, "animation": { "duration_ms": 900, "tracks": [{ "motion": "breathe" }] } },
                    { "from": 25, "animation": { "duration_ms": 900, "tracks": [{ "motion": "glow" }] }, "opacity": 0.6 },
                    { "from": 60 } ],
        "margin": 2, "blend": false, "bar": null, "only": null, "under": false });
    let e: GameEffect = serde_json::from_value(json).unwrap();
    assert_eq!((e.levels.len(), e.margin, e.levels[1].opacity), (3, 2.0, 0.6));
    e.validate().unwrap();
    let back = serde_json::to_value(&e).unwrap();
    let fields: Vec<&str> = back.as_object().unwrap().keys().map(String::as_str).collect();
    assert_eq!(fields, ["game", "id", "levels", "margin", "name", "when"]);
    let others: GameEffect = serde_json::from_value(serde_json::json!({
        "when": { "type": "change", "signal": "hp" }, "levels": [{ "from": 5 }], "bar": {} })).unwrap();
    assert_eq!(others.when, When::Change { signal: "hp".into(), way: Way::Any, within_ms: 1000 });
    assert_eq!(others.bar, Some(Bar { from: 0.0, to: 100.0, angle: 0.0, fit: Fit::Area, whole: false }));
}

#[test]
fn what_is_out_of_bounds_is_refused_in_words() {
    let wrong = |change: fn(&mut GameEffect)| {
        let mut e = health();
        change(&mut e);
        validate(&[e]).unwrap_err()
    };
    assert_eq!(wrong(|e| e.levels.clear()), "game effect \"Test\": an effect has 1 to 16 levels, this one 0");
    assert!(wrong(|e| e.levels[1].from = 0.0).contains("level 2 (from 0): levels must start higher and higher"));
    assert!(wrong(|e| e.levels[0].opacity = 2.0).contains("the opacity must be 0 to 1, not 2"));
    assert!(wrong(|e| e.levels[0].animation = Some(still(RED, 50))).contains("its animation: a round lasts 100 to 20000 ms"));
    assert!(wrong(|e| e.when = value(" ")).contains("it needs a signal"));
    assert!(wrong(|e| e.margin = -1.0).contains("the margin must be 0 or more"));
    assert!(wrong(|e| e.bar = Some(Bar { from: 5.0, to: 5.0, angle: 0.0, fit: Fit::Area, whole: false })).contains("a bar goes"));
    assert!(wrong(|e| e.only = Some(Only { matches: Match::All, rules: Vec::new() })).contains("`only` has 1 to 8 rules"));
    assert!(wrong(|e| e.when = When::Event { event: "kill".into(), count_ms: Some(0) }).contains("counted over is 1 to"));
    assert!(validate(&vec![health(); MAX_EFFECTS + 1]).unwrap_err().starts_with("too many game effects: 65"));
}

#[test]
fn a_tried_animation_plays_once_over_the_effects() {
    let mut fx = running(vec![health()], None);
    fx.try_animation(still(BLUE, 500), 0.0);
    let lights = lights();
    fx.resolve(Some(&Lights::new(&lights)), None);
    assert_eq!(first(&mut fx, 0.1, &bus(&[("hp", 10.0)])), B, "over the red of low health");
    assert_eq!(first(&mut fx, 0.6, &bus(&[("hp", 10.0)])), R, "once");
}

#[test]
fn a_tried_value_lasts_ten_seconds_after_the_last_call_whatever_other_values_say() {
    let mut e = health();
    e.only = Some(Only { matches: Match::All, rules: vec![OnlyRule { signal: "alive".into(), above: Some(1.0), below: None }] });
    let mut fx = running(Vec::new(), None);
    let lights = lights();
    assert!(fx.try_effect(e.clone(), 10.0, 0.0), "laid the first time");
    fx.resolve(Some(&Lights::new(&lights)), None);
    assert_eq!(first(&mut fx, 0.1, &SignalBus::new()), R);
    assert!(!fx.try_effect(e.clone(), 40.0, 5.0), "the same effect goes on");
    assert_eq!(first(&mut fx, 5.1, &SignalBus::new()), B);
    assert_eq!(first(&mut fx, 14.9, &SignalBus::new()), B);
    first(&mut fx, 15.0, &SignalBus::new());
    assert_eq!(first(&mut fx, 15.4, &SignalBus::new()), DARK, "over ten seconds after the last call");
    fx.try_effect(e, 10.0, 20.0);
    fx.stop_trial(20.5);
    first(&mut fx, 20.5, &SignalBus::new());
    assert_eq!(first(&mut fx, 20.9, &SignalBus::new()), DARK, "stopped");
}

#[test]
fn a_tried_event_or_change_plays_the_level_of_the_value_each_call() {
    let kill = When::Event { event: "kill".into(), count_ms: None };
    let e = effect(kill, vec![once(1.0, RED), once(3.0, BLUE)]);
    let mut fx = running(Vec::new(), None);
    let lights = lights();
    fx.try_effect(e.clone(), 3.0, 0.0);
    fx.resolve(Some(&Lights::new(&lights)), None);
    assert_eq!(first(&mut fx, 0.1, &SignalBus::new()), B);
    assert_eq!(first(&mut fx, 0.6, &SignalBus::new()), DARK, "once");
    fx.try_effect(e, 1.0, 1.0);
    assert_eq!(first(&mut fx, 1.1, &SignalBus::new()), R, "and again");
    // A value's once shows too, though a first value never plays one.
    let xp = effect(value("xp"), vec![level(0.0, None), once(50.0, RED)]);
    fx.try_effect(xp, 60.0, 2.0);
    fx.resolve(Some(&Lights::new(&lights)), None);
    assert_eq!(first(&mut fx, 2.1, &SignalBus::new()), R);
}

/// What eight effects of four tracks each cost on 1000 lights, playing and not. Run with
/// `cargo test --release -p candela-core --lib -- --ignored --nocapture a_thousand_lights`.
#[test]
#[ignore = "a measurement, in a release build"]
fn eight_effects_of_four_tracks_on_a_thousand_lights_per_frame() {
    const STRIPS: [&str; 8] = ["s0", "s1", "s2", "s3", "s4", "s5", "s6", "s7"];
    // A keyboard of 120 keys and eight strips of 110 lights.
    let lights: Vec<Light> = (0..1000_u32)
        .map(|i| {
            let (device, at, place, kind) = if i < 120 {
                ("kb", [(i % 20) as f32, (i / 20) as f32], Place::Keys, DeviceKind::Keyboard)
            } else {
                let n = i - 120;
                (STRIPS[(n / 110) as usize], [(n % 110) as f32, 0.0], Place::Few, DeviceKind::LedStrip)
            };
            Light { at, canvas: [(i % 40) as f32 / 39.0, (i / 40) as f32 / 24.0], place, seed: i, device, kind: Some(kind), key: None, led: i }
        })
        .collect();
    let four: Animation = serde_json::from_value(serde_json::json!({ "duration_ms": 2000, "tracks": [
        { "motion": "wave", "colors": ["#ff2000", "#ffa000"] },
        { "motion": "sparkle", "opacity": 0.7 },
        { "motion": "ring", "fit": "canvas", "blend": "screen" },
        { "motion": "chase", "area": [{ "kinds": ["led_strip"] }], "fade_in_ms": 200 } ] }))
    .unwrap();
    let effects: Vec<GameEffect> = (0..8)
        .map(|k| GameEffect {
            id: format!("e{k}"),
            levels: vec![Level::new(10.0, Some(four.clone())), Level { opacity: 0.8, ..Level::new(60.0, Some(four.clone())) }],
            blend: k % 2 == 0,
            ..effect(value(&format!("v{k}")), Vec::new())
        })
        .collect();
    let mut fx = GameEffects::default();
    fx.set_effects(effects);
    fx.resolve(Some(&Lights::new(&lights)), None);
    let mut canvas = vec![Color::BLACK; lights.len()];
    let mut frame = |values: f32, frames: u32| {
        let bus = bus(&(0..8).map(|k| (["v0", "v1", "v2", "v3", "v4", "v5", "v6", "v7"][k], values)).collect::<Vec<_>>());
        let start = std::time::Instant::now();
        for f in 0..frames {
            let now = 10.0 + f64::from(f) / 60.0;
            fx.update(now, &bus);
            fx.draw(now, &mut canvas, false, &mut Room::of(fx.loads(now)));
        }
        start.elapsed().as_secs_f64() * 1e6 / f64::from(frames)
    };
    frame(40.0, 60);
    let playing = frame(40.0, 600);
    let idle = frame(5.0, 600);
    eprintln!("8 effects × 4 tracks on 1000 lights: {playing:.0} µs a frame playing, {idle:.1} µs with none playing");
    assert!(fx.moves() || idle > 0.0);
}
