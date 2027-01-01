//! How much one scene may hold.
//!
//! Every layer is drawn for each LED it lights in every frame, inside the engine's
//! lock; palette stops are searched for each of those LEDs, and the lists of
//! devices, zones and LEDs a layer lights are walked whenever the devices or the
//! scene change. A scene with 10⁵ layers or stops (a shared profile may be 1 MB)
//! would stall the lighting, and be saved. These limits are far above what the
//! website's editors make.
//!
//! The API refuses a scene over them ([`SceneSpec::check_limits`]). A scene that
//! is saved already loads and runs as it is, whatever its size, so nobody loses
//! one they have; only what changes it must fit.

use super::{DeviceScene, LayerSpec, SceneSpec};
use crate::effects::EffectSpec;
use crate::palette::PaletteSpec;
use crate::reactions::{ReactionRule, ReactionSpec};
use serde::Serialize;
use serde_json::Value;

/// Most layers in one list: the linked layers, or one device's or group's own.
pub const MAX_LAYERS: usize = 64;
/// Most reactions in a scene.
pub const MAX_REACTIONS: usize = 128;
/// Most devices with effects of their own in a scene, and most device ids in one
/// layer's or reaction's list.
pub const MAX_DEVICES: usize = 128;
/// Most groups with effects of their own in a scene.
pub const MAX_GROUPS: usize = 16;
/// Most stops in a palette, and colours in an effect's list.
pub const MAX_COLORS: usize = 64;
/// Most zones in a layer's list.
pub const MAX_ZONES: usize = 256;
/// Most LED ranges in a layer's list, and runs in a gauge's fill order.
pub const MAX_RANGES: usize = crate::effects::MAX_ORDER_LEDS;
/// Most LED ranges along the monitor edges in a screen ambience layer.
pub const MAX_EDGE_RANGES: usize = 256;
/// Longest event (or pattern) a reaction waits for, signal it holds for, and
/// signal a binding follows, in characters.
pub const MAX_NAME: usize = 256;
/// Most items in any other list a scene holds (one a later version adds).
pub const MAX_ITEMS: usize = 4096;

/// Most tracks in all animations of a scene's game effects and reactions together. Each is
/// laid over every light when the devices or the scene change.
pub const MAX_TRACKS: usize = 2048;
/// Most shapes with keyframes among them: how often each flashes is worked out from
/// hundreds of pictures of it, once.
pub const MAX_SHAPES: usize = 256;

/// Checks a whole scene; the error names the place.
pub(super) fn scene(s: &SceneSpec) -> Result<(), String> {
    at_most(s.layers.len(), MAX_LAYERS, "layers")?;
    at_most(s.reactions.len(), MAX_REACTIONS, "reactions")?;
    at_most(s.devices.len(), MAX_DEVICES, "devices with effects of their own")?;
    at_most(s.groups.len(), MAX_GROUPS, "groups with effects of their own")?;
    layers(&s.layers)?;
    for (id, own) in &s.devices {
        stack(own).map_err(|e| format!("device {}: {e}", short(id)))?;
    }
    for (id, shared) in &s.groups {
        stack(shared).map_err(|e| format!("group {}: {e}", short(id)))?;
    }
    for (i, r) in s.reactions.iter().enumerate() {
        reaction(r).map_err(|e| format!("reaction {} ({}): {e}", i + 1, short(&r.event)))?;
    }
    crate::game_effects::validate(&s.game_effects)?;
    animations(s)
}

/// Checks how much all the animations of a scene are together, and works out how often
/// its shapes flash: that stays with them, so that it is done before the scene gets to the
/// engine, whose lock the lights wait for.
fn animations(s: &SceneSpec) -> Result<(), String> {
    let all = || {
        let reactions = s.reactions.iter().filter_map(|r| match &r.effect {
            ReactionSpec::Animation(a) => Some(a),
            _ => None,
        });
        s.game_effects.iter().flat_map(|e| &e.levels).filter_map(|l| l.animation.as_ref()).chain(reactions)
    };
    at_most(all().map(|a| a.tracks.len()).sum(), MAX_TRACKS, "tracks in its animations together")?;
    at_most(all().flat_map(|a| &a.tracks).filter(|t| t.figure.is_some()).count(), MAX_SHAPES, "shapes in its animations together")?;
    for a in all() {
        a.plans();
    }
    Ok(())
}

/// Checks a device's or a group's own effects.
pub(super) fn stack(s: &DeviceScene) -> Result<(), String> {
    at_most(s.layers.len(), MAX_LAYERS, "layers")?;
    at_most(s.below.len(), MAX_LAYERS, "layers below the linked lighting")?;
    layers(&s.layers)?;
    layers(&s.below).map_err(|e| format!("below the linked lighting, {e}"))
}

fn layers(list: &[LayerSpec]) -> Result<(), String> {
    for (i, l) in list.iter().enumerate() {
        layer(l).map_err(|e| {
            let name = if l.name.is_empty() { "unnamed".to_string() } else { short(&l.name) };
            format!("layer {} ({name}): {e}", i + 1)
        })?;
    }
    Ok(())
}

fn layer(l: &LayerSpec) -> Result<(), String> {
    if let Some(ids) = &l.devices {
        at_most(ids.len(), MAX_DEVICES, "devices")?;
    }
    if let Some(zones) = &l.zones {
        at_most(zones.len(), MAX_ZONES, "zones")?;
    }
    if let Some(ranges) = &l.leds {
        at_most(ranges.len(), MAX_RANGES, "LED ranges")?;
    }
    match &l.effect {
        EffectSpec::Gradient { palette, .. }
        | EffectSpec::Plasma { palette, .. }
        | EffectSpec::Fire { palette, .. } => stops(palette)?,
        EffectSpec::Gauge { palette, order, .. } => {
            stops(palette)?;
            at_most(order.len(), MAX_RANGES, "runs in the fill order")?;
        }
        EffectSpec::Breathing { colors, .. }
        | EffectSpec::Twinkle { colors, .. }
        | EffectSpec::Rain { colors, .. }
        | EffectSpec::Chase { colors, .. } => at_most(colors.len(), MAX_COLORS, "colours")?,
        EffectSpec::ScreenAmbience(spec) => at_most(spec.map.len(), MAX_EDGE_RANGES, "edge ranges")?,
        EffectSpec::Audio(spec) => stops(&spec.palette)?,
        EffectSpec::RainbowWave { palette, .. } | EffectSpec::Watercolour { palette, .. } => stops(palette)?,
        EffectSpec::Solid { .. }
        | EffectSpec::SpectrumCycle { .. }
        | EffectSpec::Sweep { .. } => {}
    }
    rest(l)
}

fn reaction(r: &ReactionRule) -> Result<(), String> {
    let n = r.event.chars().count();
    if n > MAX_NAME {
        return Err(format!("the event's name is too long: {n} characters (at most {MAX_NAME})"));
    }
    let n = r.hold.as_deref().map_or(0, |s| s.chars().count());
    if n > MAX_NAME {
        return Err(format!("the signal it holds for is too long: {n} characters (at most {MAX_NAME})"));
    }
    if let Some(ids) = &r.devices {
        at_most(ids.len(), MAX_DEVICES, "devices")?;
    }
    if let ReactionSpec::Animation(a) = &r.effect {
        a.validate().map_err(|e| format!("its animation: {e}"))?;
    }
    rest(r)
}

fn stops(palette: &PaletteSpec) -> Result<(), String> {
    match palette {
        PaletteSpec::Stops(s) => at_most(s.len(), MAX_COLORS, "palette stops"),
        PaletteSpec::Preset(_) => Ok(()),
    }
}

/// What the checks above don't name, in `value` as JSON: the signals of its
/// bindings (`signal`, and `with` of a combined one), and any list.
fn rest<T: Serialize>(value: &T) -> Result<(), String> {
    match serde_json::to_value(value) {
        Ok(v) => walk(&v, &mut Vec::new()),
        Err(_) => Ok(()),
    }
}

fn walk(v: &Value, at: &mut Vec<String>) -> Result<(), String> {
    match v {
        Value::Array(items) => {
            if items.len() > MAX_ITEMS {
                return Err(format!(
                    "too many items in {}: {} (at most {MAX_ITEMS})",
                    path(at),
                    items.len()
                ));
            }
            for (i, item) in items.iter().enumerate() {
                at.push(format!("[{i}]"));
                walk(item, at)?;
                at.pop();
            }
        }
        Value::Object(fields) => {
            for (key, v) in fields {
                at.push(key.clone());
                if let (Value::String(name), "signal" | "with") = (v, key.as_str()) {
                    let n = name.chars().count();
                    if n > MAX_NAME {
                        return Err(format!("{} is too long: {n} characters (at most {MAX_NAME})", path(at)));
                    }
                }
                walk(v, at)?;
                at.pop();
            }
        }
        _ => {}
    }
    Ok(())
}

/// `effect.palette[2].pos`, as [`crate::finite::non_finite`] names places.
fn path(at: &[String]) -> String {
    let mut out = String::new();
    for step in at {
        if !out.is_empty() && !step.starts_with('[') {
            out.push('.');
        }
        out.push_str(step);
    }
    out
}

fn at_most(n: usize, max: usize, what: &str) -> Result<(), String> {
    if n > max {
        Err(format!("too many {what}: {n} (at most {max})"))
    } else {
        Ok(())
    }
}

/// A name for an error message: at most 40 characters of it.
fn short(name: &str) -> String {
    match name.char_indices().nth(40) {
        Some((cut, _)) => format!("{}…", &name[..cut]),
        None => name.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::color::Rgb;
    use crate::palette::GradientStop;
    use crate::param::{Binding, Param};
    use crate::reactions::ReactionSpec;
    use serde_json::json;

    fn solid() -> LayerSpec {
        LayerSpec::new("Solid", EffectSpec::Solid { color: Rgb::WHITE })
    }

    fn reaction(event: &str) -> ReactionRule {
        ReactionRule {
            enabled: true,
            event: event.into(),
            effect: ReactionSpec::Flash { color: Rgb::WHITE, duration_ms: 300 },
            devices: None,
            scale_by_value: false,
            hold: None,
            under: false,
        }
    }

    fn gradient(stops: usize) -> EffectSpec {
        let stops = (0..stops).map(|i| GradientStop { pos: i as f32 / stops as f32, color: Rgb::WHITE }).collect();
        EffectSpec::Gradient { palette: PaletteSpec::Stops(stops), angle: 0.0, speed: Param::Const(0.0), scale: 1.0 }
    }

    /// A scene with every list at its limit.
    fn full() -> SceneSpec {
        let mut layer = LayerSpec::new("Full", gradient(MAX_COLORS));
        layer.devices = Some(vec!["hub".into(); MAX_DEVICES]);
        layer.zones = Some(vec![0; MAX_ZONES]);
        layer.leds = Some(vec![[0, 1]; MAX_RANGES]);
        let mut s = SceneSpec::starter();
        s.layers = vec![layer; MAX_LAYERS];
        let mut r = reaction(&"e".repeat(MAX_NAME));
        r.devices = Some(vec!["hub".into(); MAX_DEVICES]);
        s.reactions = vec![r; MAX_REACTIONS];
        let own = DeviceScene::own(vec![solid(); MAX_LAYERS], false);
        s.devices = (0..MAX_DEVICES).map(|i| (format!("dev{i}"), own.clone())).collect();
        s.groups = (0..MAX_GROUPS).map(|i| (format!("group{i}"), own.clone())).collect();
        s
    }

    #[test]
    fn scenes_up_to_the_limits_pass() {
        assert_eq!(SceneSpec::starter().check_limits(), Ok(()));
        let mut s = SceneSpec::starter();
        s.reactions = crate::scene::war_thunder_reactions();
        assert_eq!(s.check_limits(), Ok(()));
        assert_eq!(full().check_limits(), Ok(()));
    }

    #[test]
    fn each_list_over_its_limit_is_refused_by_name() {
        let over = |change: &dyn Fn(&mut SceneSpec)| {
            let mut s = full();
            change(&mut s);
            s.check_limits().unwrap_err()
        };
        assert_eq!(over(&|s| s.layers.push(solid())), "too many layers: 65 (at most 64)");
        assert_eq!(over(&|s| s.reactions.push(reaction("x"))), "too many reactions: 129 (at most 128)");
        assert_eq!(
            over(&|s| {
                s.devices.insert("one more".into(), DeviceScene::default());
            }),
            "too many devices with effects of their own: 129 (at most 128)"
        );
        assert_eq!(
            over(&|s| {
                s.groups.insert("one more".into(), DeviceScene::default());
            }),
            "too many groups with effects of their own: 17 (at most 16)"
        );
        assert_eq!(
            over(&|s| s.devices.get_mut("dev7").unwrap().layers.push(solid())),
            "device dev7: too many layers: 65 (at most 64)"
        );
        assert_eq!(
            over(&|s| s.layers[2].effect = gradient(MAX_COLORS + 1)),
            "layer 3 (Full): too many palette stops: 65 (at most 64)"
        );
        assert_eq!(
            over(&|s| s.layers[0].devices.as_mut().unwrap().push("x".into())),
            "layer 1 (Full): too many devices: 129 (at most 128)"
        );
        assert_eq!(
            over(&|s| s.layers[0].zones.as_mut().unwrap().push(1)),
            "layer 1 (Full): too many zones: 257 (at most 256)"
        );
        assert_eq!(
            over(&|s| s.layers[0].leds.as_mut().unwrap().push([2, 3])),
            "layer 1 (Full): too many LED ranges: 4097 (at most 4096)"
        );
        assert_eq!(
            over(&|s| s.groups.get_mut("group3").unwrap().layers[1].effect =
                EffectSpec::Chase { colors: vec![Rgb::WHITE; 65], speed: Param::Const(1.0), length: 0.3, count: 1.0, bounce: false }),
            "group group3: layer 2 (Solid): too many colours: 65 (at most 64)"
        );
        assert_eq!(
            over(&|s| s.reactions[4].devices.as_mut().unwrap().push("x".into())),
            format!("reaction 5 ({}…): too many devices: 129 (at most 128)", "e".repeat(40))
        );
        assert_eq!(
            over(&|s| s.reactions[0].event.push('e')),
            format!("reaction 1 ({}…): the event's name is too long: 257 characters (at most 256)", "e".repeat(40))
        );
        assert_eq!(
            over(&|s| s.reactions[0].hold = Some("s".repeat(MAX_NAME + 1))),
            format!("reaction 1 ({}…): the signal it holds for is too long: 257 characters (at most 256)", "e".repeat(40))
        );
    }

    #[test]
    fn effects_lists_and_bindings_are_checked_too() {
        let layer = |effect: Value| -> LayerSpec { serde_json::from_value(json!({ "name": "L", "effect": effect })).unwrap() };
        let check = |l: LayerSpec| DeviceScene::own(vec![l], false).check_limits();
        let runs: Vec<[u32; 2]> = vec![[0, 0]; MAX_RANGES + 1];
        assert_eq!(
            check(layer(json!({ "type": "gauge", "value": 0.5, "direction": "custom", "order": runs }))).unwrap_err(),
            "layer 1 (L): too many runs in the fill order: 4097 (at most 4096)"
        );
        let edges: Vec<Value> = (0..=MAX_EDGE_RANGES).map(|_| json!({ "device": "strip", "edge": "top" })).collect();
        assert_eq!(
            check(layer(json!({ "type": "screen_ambience", "map": edges }))).unwrap_err(),
            "layer 1 (L): too many edge ranges: 257 (at most 256)"
        );
        let stops: Vec<Value> = (0..=MAX_COLORS).map(|_| json!({ "pos": 0.5, "color": "#ffffff" })).collect();
        assert_eq!(
            check(layer(json!({ "type": "audio", "palette": stops }))).unwrap_err(),
            "layer 1 (L): too many palette stops: 65 (at most 64)"
        );
        // A binding's signals, wherever the binding is.
        let mut l = layer(json!({ "type": "rainbow_wave" }));
        let long = "s".repeat(MAX_NAME + 1);
        l.opacity = Param::Bound(Binding { signal: long.clone(), ..Default::default() });
        assert_eq!(check(l.clone()).unwrap_err(), "layer 1 (L): opacity.signal is too long: 257 characters (at most 256)");
        l.opacity = Param::Const(1.0);
        l.effect = EffectSpec::rainbow_wave(
            serde_json::from_value(json!({ "signal": "gpu.load", "combine": { "op": "max", "with": long } })).unwrap(),
        );
        assert_eq!(
            check(l).unwrap_err(),
            "layer 1 (L): effect.speed.combine.with is too long: 257 characters (at most 256)"
        );
        // Long names are cut in the message.
        let mut named = solid();
        named.name = "n".repeat(1000);
        named.zones = Some(vec![0; MAX_ZONES + 1]);
        assert_eq!(check(named).unwrap_err(), format!("layer 1 ({}…): too many zones: 257 (at most 256)", "n".repeat(40)));
    }

    #[test]
    fn any_other_list_has_a_limit_too() {
        let v = json!({ "effect": { "future": vec![0; MAX_ITEMS + 1] } });
        assert_eq!(walk(&v, &mut Vec::new()).unwrap_err(), "too many items in effect.future: 4097 (at most 4096)");
        assert_eq!(walk(&json!({ "a": [[1], vec![0; MAX_ITEMS]] }), &mut Vec::new()), Ok(()));
        let deep = json!({ "a": [{}, { "signal": "x".repeat(MAX_NAME + 1) }] });
        assert!(walk(&deep, &mut Vec::new()).unwrap_err().starts_with("a[1].signal is too long"));
    }
}
