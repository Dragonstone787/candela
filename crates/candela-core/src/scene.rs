//! A scene: the layer stack plus event reactions, and the devices that have effects
//! of their own. This is what a profile stores.

use crate::color::{BlendMode, Rgb};
use crate::effects::EffectSpec;
use crate::param::Param;
use crate::reactions::{ReactionRule, ReactionSpec};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub mod limits;
pub mod minecraft;

fn d_true() -> bool {
    true
}
fn d_opacity() -> Param {
    Param::Const(1.0)
}

/// One layer: an effect, how it blends onto the layers below, and where it applies.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LayerSpec {
    #[serde(default)]
    pub name: String,
    #[serde(default = "d_true")]
    pub enabled: bool,
    pub effect: EffectSpec,
    #[serde(default)]
    pub blend: BlendMode,
    /// 0..=1; can be bound to a signal (e.g. fade a layer in with GPU load).
    #[serde(default = "d_opacity")]
    pub opacity: Param,
    /// Only these device ids (`None` = all devices). Ignored inside a device scene.
    #[serde(default)]
    pub devices: Option<Vec<String>>,
    /// Only these zones (indices into the device's zones). Used by layers of a
    /// device scene; `None` = all zones. Ignored for linked layers.
    #[serde(default)]
    pub zones: Option<Vec<u16>>,
    /// Only these LEDs of the device, as `[first, last]` pairs of LED indices
    /// (counted from 0 across the device's zones, both ends included), such as one
    /// row of a keyboard. Used by layers of a device scene, together with `zones`;
    /// `None` = every LED. Ignored for linked layers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leds: Option<Vec<[u32; 2]>>,
    /// Draw the effect in shades of the accent colour (see [`crate::accent`]). The
    /// effect's own colours stay stored and count again once this is off, or while
    /// there is no accent. Nothing for effects without colours of their own.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub accent: bool,
    /// Draw the effect in the colours of the cover of the song playing (see
    /// [`crate::album`]). While there is none the layer draws as without this.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub album: bool,
}

impl LayerSpec {
    pub fn new(name: impl Into<String>, effect: EffectSpec) -> Self {
        Self {
            name: name.into(),
            enabled: true,
            effect,
            blend: BlendMode::Normal,
            opacity: d_opacity(),
            devices: None,
            zones: None,
            leds: None,
            accent: false,
            album: false,
        }
    }
}

/// A device's own effects ("this device only"), or its own layers around the
/// linked lighting (`over_linked`): one stack per device, with the linked
/// lighting as a fixed step in it. Bottom to top: `below`, the linked lighting
/// (mixed onto `below` with `linked_blend` and `linked_opacity`), `layers`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DeviceScene {
    /// Drawn bottom (first) to top, in the device's own space (see
    /// [`crate::layout::device_space_points`]), so an effect crosses the device once
    /// wherever it sits on the canvas. With `over_linked`, over the linked lighting.
    #[serde(default)]
    pub layers: Vec<LayerSpec>,
    /// Draw these layers over the linked layers instead of replacing them.
    #[serde(default)]
    pub over_linked: bool,
    /// Layers under the linked lighting, bottom (first) to top, in the device's
    /// own space like `layers`. They show where the linked lighting lets them:
    /// through its blend or its opacity. Without `over_linked` there is no
    /// linked lighting here, and they are simply drawn first. Scenes saved before
    /// they existed have none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub below: Vec<LayerSpec>,
    /// How the linked lighting mixes onto `below` on this device (`over_linked`).
    #[serde(default, skip_serializing_if = "is_normal")]
    pub linked_blend: BlendMode,
    /// How much of the linked lighting shows over `below` on this device, 0..=1
    /// (`over_linked`).
    #[serde(default = "d_one", skip_serializing_if = "is_one")]
    pub linked_opacity: f32,
    /// Its lights are off: drawn black, with the stack above kept as it is for when
    /// they come back on. Saved only when set; scenes without it are on, and a version
    /// before it draws the stack.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub off: bool,
}

fn d_one() -> f32 {
    1.0
}
fn is_one(v: &f32) -> bool {
    *v == 1.0
}
fn is_normal(b: &BlendMode) -> bool {
    *b == BlendMode::Normal
}

impl Default for DeviceScene {
    fn default() -> Self {
        Self {
            layers: Vec::new(),
            over_linked: false,
            below: Vec::new(),
            linked_blend: BlendMode::Normal,
            linked_opacity: 1.0,
            off: false,
        }
    }
}

impl DeviceScene {
    /// Layers of its own over the linked lighting (or replacing it, without
    /// `over_linked`).
    pub fn own(layers: Vec<LayerSpec>, over_linked: bool) -> Self {
        Self { layers, over_linked, ..Self::default() }
    }

    /// Every layer of the stack, bottom to top (`below`, then `layers`).
    pub fn all_layers(&self) -> impl Iterator<Item = &LayerSpec> {
        self.below.iter().chain(&self.layers)
    }

    /// Whether nothing lights it at all: its lights are off (`off`), or there is
    /// no linked lighting and no layer (how a website before the mark said "Lights
    /// off").
    pub fn is_off(&self) -> bool {
        self.off || (!self.over_linked && self.all_layers().next().is_none())
    }

    /// Whether the linked lighting reaches the device as it is: no layers of its
    /// own around it, mixed normally at full strength. Such a scene changes nothing.
    pub fn is_plain_linked(&self) -> bool {
        !self.off
            && self.over_linked
            && self.layers.is_empty()
            && self.below.is_empty()
            && self.linked_blend == BlendMode::Normal
            && self.linked_opacity >= 1.0
    }

    /// [`SceneSpec::check_limits`] for a device's or a group's own effects.
    pub fn check_limits(&self) -> Result<(), String> {
        limits::stack(self)
    }

    /// Lights off (`true`) or back on: `None` when nothing is left that differs
    /// from being linked, so the entry goes. Off for a device with no entry
    /// ([`DeviceScene::lights`] of `None`) marks the linked lighting off.
    pub fn lights(own: Option<Self>, off: bool) -> Option<Self> {
        if off {
            return Some(Self { off: true, ..own.unwrap_or_else(|| Self::own(Vec::new(), true)) });
        }
        let on = Self { off: false, ..own? };
        // Linked as it is, or dark without the mark (an older website's "Lights
        // off"): linked again, as that website's switch did.
        (!on.is_plain_linked() && !on.is_off()).then_some(on)
    }
}

/// Layers are drawn bottom (index 0) to top; reactions are drawn above all layers.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SceneSpec {
    /// The linked layers, drawn across the whole canvas.
    #[serde(default)]
    pub layers: Vec<LayerSpec>,
    #[serde(default)]
    pub reactions: Vec<ReactionRule>,
    /// Devices with their own effects, by device id. A device listed here is
    /// "unlinked": the linked layers skip it (unless `over_linked`). Entries for
    /// devices that aren't connected are kept (profiles outlive devices) but draw
    /// nothing.
    #[serde(default)]
    pub devices: BTreeMap<String, DeviceScene>,
    /// Effects shared by a group of devices (see [`GROUPS`]), drawn across all of
    /// them as they sit on the canvas: a wave crosses the memory sticks. The group's
    /// devices are unlinked like those in `devices` (unless `over_linked`); a
    /// member's own effects replace the group's on it (or draw over them, with
    /// `over_linked`). Kept while no member is connected; they then draw nothing.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub groups: BTreeMap<String, DeviceScene>,
    /// Effects from a game's values, at most 64, later ones over earlier ones: drawn
    /// over the layers and a game's own lighting, beneath the reactions (see
    /// [`crate::game_effects`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub game_effects: Vec<crate::game_effects::GameEffect>,
}

/// The device groups that can share effects: id, name, and the kind of device
/// that belongs to it (every connected device of that kind).
pub const GROUPS: &[(&str, &str, crate::device::DeviceKind)] =
    &[("memory", "Memory", crate::device::DeviceKind::Memory)];

/// The kind of device in group `id`, for a known group.
pub fn group_kind(id: &str) -> Option<crate::device::DeviceKind> {
    GROUPS.iter().find(|(g, _, _)| *g == id).map(|(_, _, k)| *k)
}

/// The War Thunder reactions' timings: kill ring, hit flash, hit-taken flash and
/// crew-lost flash (ms), the fire and death pulses' periods (ms), and the mission
/// sweeps (ms).
type WtTimes = [u32; 7];

/// Long enough to read as a glow rather than a sudden flash.
const WT_TIMES: WtTimes = [1600, 700, 900, 1000, 700, 800, 2000];
/// The first defaults (until 0.1.5), so profiles still using them can be updated.
const WT_TIMES_OLD: WtTimes = [900, 200, 350, 500, 400, 500, 1200];

/// The default reactions to War Thunder's events, with timings `t`.
fn wt_reactions(t: WtTimes) -> Vec<ReactionRule> {
    let [kill, hit, hit_taken, crew, fire, destroyed, mission] = t;
    let react = |event: &str, effect: ReactionSpec, scale_by_value: bool| ReactionRule {
        enabled: true,
        event: event.into(),
        effect,
        devices: None,
        scale_by_value,
        hold: None,
        under: false,
    };
    let gold = Rgb::new(255, 190, 0);
    let red = Rgb::new(255, 0, 0);
    vec![
        // You destroyed something: a gold ring.
        react("wt.kill", ReactionSpec::Ripple { color: gold, duration_ms: kill, width: 0.15, origin: None }, false),
        // You damaged or set fire to an enemy: a warm flash.
        react("wt.hit", ReactionSpec::Flash { color: Rgb::new(255, 225, 140), duration_ms: hit }, false),
        // You were hit: a red flash, full strength for severe damage.
        react("wt.hit_taken", ReactionSpec::Flash { color: red, duration_ms: hit_taken }, true),
        // You were set on fire: orange pulses.
        react("wt.fire", ReactionSpec::Pulse { color: Rgb::new(255, 70, 0), count: 2, period_ms: fire }, false),
        // Tank crew knocked out (read from the gauges; needs no name).
        react("wt.crew_lost", ReactionSpec::Flash { color: Rgb::new(255, 40, 0), duration_ms: crew }, false),
        // You died: three red pulses.
        react("wt.destroyed", ReactionSpec::Pulse { color: red, count: 3, period_ms: destroyed }, false),
        react(
            "wt.mission_success",
            ReactionSpec::Sweep { color: Rgb::new(0, 255, 80), duration_ms: mission, angle: 0.0, width: 0.25 },
            false,
        ),
        react(
            "wt.mission_fail",
            ReactionSpec::Sweep { color: red, duration_ms: mission, angle: 180.0, width: 0.25 },
            false,
        ),
    ]
}

/// War Thunder's overspeed warning: every LED red, over everything, for as long as
/// the aircraft flies too fast for its airframe (`wt.overspeed` starts it and
/// holds it), fading out once it is slow enough again.
pub fn war_thunder_overspeed_reaction() -> ReactionRule {
    ReactionRule {
        enabled: true,
        event: "wt.overspeed".into(),
        effect: ReactionSpec::Flash { color: Rgb::new(255, 0, 0), duration_ms: 600 },
        devices: None,
        scale_by_value: false,
        hold: Some("wt.overspeed".into()),
        under: false,
    }
}

/// War Thunder's over-G warning: every LED a steady amber, over everything, for as
/// long as the aircraft pulls (or pushes) near its wings' load limit
/// (`wt.overg` starts it and holds it), fading out once the load is lower again.
pub fn war_thunder_overg_reaction() -> ReactionRule {
    ReactionRule {
        enabled: true,
        event: "wt.overg".into(),
        effect: ReactionSpec::Solid { color: Rgb::new(255, 176, 0), duration_ms: 1000, fade_ms: 150 },
        devices: None,
        scale_by_value: false,
        hold: Some("wt.overg".into()),
        under: false,
    }
}

/// The reactions a profile gets when War Thunder is added (its module installed).
/// The two warnings aren't among them: they need a table of aircraft limits,
/// which Candela doesn't come with. War Thunder's page adds them once there is one.
pub fn war_thunder_reactions() -> Vec<ReactionRule> {
    wt_reactions(WT_TIMES)
}

/// Whether `r` is one of War Thunder's default reactions as Candela made it
/// (today's timings or the first ones), not one the user set up or changed.
pub fn is_default_war_thunder_reaction(r: &ReactionRule) -> bool {
    wt_reactions(WT_TIMES).contains(r)
        || wt_reactions(WT_TIMES_OLD).contains(r)
        || *r == war_thunder_overspeed_reaction()
        || *r == war_thunder_overg_reaction()
}

impl SceneSpec {
    /// Checks that every number in the scene is finite: an infinity or NaN (from
    /// `1e39` in a request, say) would be saved as `null`, and the configuration
    /// would then fail to load. The error names the layer (or reaction) and the
    /// field, like a layer that doesn't build.
    pub fn validate(&self) -> Result<(), String> {
        let layers = |prefix: &str, list: &[LayerSpec]| {
            list.iter().enumerate().try_for_each(|(i, l)| match crate::finite::non_finite(l) {
                Some(path) => {
                    let name = if l.name.is_empty() { "unnamed" } else { &l.name };
                    Err(format!("{prefix}layer {} ({name}): {path} is not a finite number", i + 1))
                }
                None => Ok(()),
            })
        };
        layers("", &self.layers)?;
        for (id, own) in &self.devices {
            layers(&format!("device {id} below "), &own.below)?;
            layers(&format!("device {id} "), &own.layers)?;
            if !own.linked_opacity.is_finite() {
                return Err(format!("device {id}: linked_opacity is not a finite number"));
            }
        }
        for (id, shared) in &self.groups {
            layers(&format!("group {id} "), &shared.layers)?;
        }
        for (i, r) in self.reactions.iter().enumerate() {
            if let Some(path) = crate::finite::non_finite(r) {
                return Err(format!("reaction {} ({}): {path} is not a finite number", i + 1, r.event));
            }
        }
        // Anything else a scene holds now or later.
        match crate::finite::non_finite(self) {
            Some(path) => Err(format!("{path} is not a finite number")),
            None => Ok(()),
        }
    }

    /// Whether a device's or a group's lights are off ([`DeviceScene::off`]).
    pub fn has_lights_off(&self) -> bool {
        self.devices.values().chain(self.groups.values()).any(|d| d.off)
    }

    /// Draws the devices and groups whose lights are off black: each such stack
    /// becomes one with no layer and no linked lighting, as it draws. Their layers
    /// stay in the scene this is a copy of.
    pub fn put_lights_off(&mut self) {
        for own in self.devices.values_mut().chain(self.groups.values_mut()) {
            if own.off {
                *own = DeviceScene::own(Vec::new(), false);
            }
        }
    }

    /// Checks that the scene's lists fit [`limits`] (layers, reactions, palette
    /// stops, ...): for scenes that come in through the API. A saved scene loads
    /// without it. The error names the place, like [`SceneSpec::validate`]'s.
    pub fn check_limits(&self) -> Result<(), String> {
        limits::scene(self)
    }

    /// The part of [`SceneSpec::check_limits`] that counts its game effects and reactions
    /// together: for a scene put together from one checked already and one sent.
    pub fn check_animations(&self) -> Result<(), String> {
        limits::animations(self)
    }

    /// Works out what takes a while and stays with the scene and its clones (see
    /// [`crate::animation::Animation::prepare`]): up to some seconds for the largest scene
    /// there can be. Before it gets to an engine others wait for.
    pub fn prepare(&self) {
        limits::all_animations(self).for_each(crate::animation::Animation::prepare);
    }

    /// Brings default War Thunder reactions that still have the first, shorter
    /// timings up to today's (reactions the user changed are left alone). Returns
    /// how many it changed.
    pub fn refresh_default_reactions(&mut self) -> usize {
        let (old, new) = (wt_reactions(WT_TIMES_OLD), wt_reactions(WT_TIMES));
        let mut changed = 0;
        for r in &mut self.reactions {
            if let Some(i) = old.iter().position(|o| o == r) {
                *r = new[i].clone();
                changed += 1;
            }
        }
        changed
    }

    /// The scene used on first start: a slow rainbow wave. (Games bring their
    /// reactions when they are added: [`war_thunder_reactions`].)
    pub fn starter() -> Self {
        Self {
            layers: vec![LayerSpec::new(
                "Rainbow",
                EffectSpec::rainbow_wave(Param::Const(0.15)),
            )],
            reactions: Vec::new(),
            devices: BTreeMap::new(),
            groups: BTreeMap::new(),
            game_effects: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_default_reactions_get_the_longer_timings() {
        let mut s = SceneSpec::starter();
        s.reactions = wt_reactions(WT_TIMES_OLD);
        // One the user changed stays as it is.
        if let ReactionSpec::Flash { duration_ms, .. } = &mut s.reactions[1].effect {
            *duration_ms = 250;
        }
        assert_eq!(s.refresh_default_reactions(), 7);
        let new = wt_reactions(WT_TIMES);
        assert_eq!(s.reactions[0], new[0], "the kill ring is longer now");
        assert!(matches!(s.reactions[1].effect, ReactionSpec::Flash { duration_ms: 250, .. }));
        assert_eq!(s.refresh_default_reactions(), 0, "nothing left to update");
        assert_eq!(war_thunder_reactions(), new, "the warnings are added on War Thunder's page");
        assert!(is_default_war_thunder_reaction(&war_thunder_overspeed_reaction()));
        assert!(is_default_war_thunder_reaction(&war_thunder_overg_reaction()));
        let overg = war_thunder_overg_reaction();
        assert_eq!((overg.effect.kind(), overg.hold.as_deref()), ("solid", Some("wt.overg")), "steady amber while it lasts");
        assert!(SceneSpec::starter().reactions.is_empty(), "no game's reactions until it is added");
        assert!(new.iter().chain(&wt_reactions(WT_TIMES_OLD)).all(is_default_war_thunder_reaction));
        assert!(!is_default_war_thunder_reaction(&s.reactions[1]), "one the user changed");
    }

    #[test]
    fn starter_round_trips_through_json() {
        let s = SceneSpec::starter();
        let json = serde_json::to_string_pretty(&s).unwrap();
        let back: SceneSpec = serde_json::from_str(&json).unwrap();
        assert_eq!(back, s);
    }

    #[test]
    fn minimal_layer_json() {
        let l: LayerSpec =
            serde_json::from_str(r##"{"effect":{"type":"solid","color":"#ff0000"}}"##).unwrap();
        assert!(l.enabled);
        assert_eq!(l.opacity, Param::Const(1.0));
        assert_eq!(l.blend, BlendMode::Normal);
        assert_eq!(l.zones, None);
    }

    #[test]
    fn numbers_that_are_not_finite_are_refused_by_name() {
        let mut s = SceneSpec::starter();
        assert_eq!(s.validate(), Ok(()));
        // `"angle": 1e39` in a request is infinity in an f32.
        let wave: LayerSpec = serde_json::from_str(r#"{"name": "Wave", "effect": {"type": "rainbow_wave", "angle": 1e39}}"#).unwrap();
        s.layers.push(wave);
        assert_eq!(s.validate().unwrap_err(), "layer 2 (Wave): effect.angle is not a finite number");
        s.layers.pop();
        let mut own = LayerSpec::new("", EffectSpec::Chase { colors: vec![], speed: Param::Const(f32::NAN), length: 0.3, count: 1.0, bounce: false });
        own.opacity = Param::Const(0.5);
        s.devices.insert("hub".into(), DeviceScene::own(vec![own], false));
        assert_eq!(s.validate().unwrap_err(), "device hub layer 1 (unnamed): effect.speed is not a finite number");
        s.devices.clear();
        let mut bar = LayerSpec::new("Bar", EffectSpec::Solid { color: Rgb::WHITE });
        bar.opacity = Param::Const(f32::INFINITY);
        s.groups.insert("memory".into(), DeviceScene::own(vec![bar], true));
        assert_eq!(s.validate().unwrap_err(), "group memory layer 1 (Bar): opacity is not a finite number");
        s.groups.clear();
        s.reactions = war_thunder_reactions();
        if let ReactionSpec::Ripple { width, .. } = &mut s.reactions[0].effect {
            *width = f32::INFINITY;
        }
        assert_eq!(s.validate().unwrap_err(), "reaction 1 (wt.kill): effect.width is not a finite number");
    }

    #[test]
    fn strobes_default_to_a_photosensitivity_safe_rate() {
        let rule = |json: &str| serde_json::from_str::<ReactionRule>(json).unwrap().effect;
        let ReactionSpec::Strobe { hz, .. } = rule(r##"{"event": "x", "effect": {"type": "strobe", "color": "#ffffff"}}"##) else {
            panic!("a strobe");
        };
        assert!(hz <= 3.0, "WCAG 2.3.1: at most three flashes a second, not {hz}");
        // A rate that was chosen stays.
        let ReactionSpec::Strobe { hz, .. } = rule(r##"{"event": "x", "effect": {"type": "strobe", "color": "#ffffff", "hz": 12}}"##) else {
            panic!("a strobe");
        };
        assert_eq!(hz, 12.0);
    }

    /// Profiles saved before per-device effects load with every device linked, and
    /// a scene always shows its `devices` (possibly empty).
    #[test]
    fn device_scenes_default_to_none_and_round_trip() {
        let old: SceneSpec = serde_json::from_str(r#"{"layers": [], "reactions": []}"#).unwrap();
        assert!(old.devices.is_empty());
        assert_eq!(
            serde_json::to_value(&old).unwrap()["devices"],
            serde_json::json!({})
        );

        let scene: SceneSpec = serde_json::from_str(
            r##"{"devices": {"virtual:fan1": {"layers": [
                {"effect": {"type": "solid", "color": "#00ff00"}, "zones": [0]}
            ]}, "virtual:gpu": {"over_linked": true}}}"##,
        )
        .unwrap();
        let fan = &scene.devices["virtual:fan1"];
        assert!(!fan.over_linked);
        assert_eq!(fan.layers[0].zones, Some(vec![0]));
        assert!(scene.devices["virtual:gpu"].layers.is_empty());
        let back: SceneSpec =
            serde_json::from_str(&serde_json::to_string(&scene).unwrap()).unwrap();
        assert_eq!(back, scene);
    }

    /// Layers under the linked lighting, and its blend and opacity on one device:
    /// a scene saved before them loads without, and only what differs is saved.
    #[test]
    fn device_scenes_keep_layers_below_the_linked_lighting() {
        let old: DeviceScene = serde_json::from_str(r#"{"layers": [], "over_linked": true}"#).unwrap();
        assert!(old.below.is_empty());
        assert_eq!(old.linked_blend, BlendMode::Normal);
        assert_eq!(old.linked_opacity, 1.0);
        assert!(old.is_plain_linked());
        assert_eq!(serde_json::to_value(&old).unwrap(), serde_json::json!({"layers": [], "over_linked": true}));

        let stack: DeviceScene = serde_json::from_str(
            r##"{"over_linked": true, "layers": [],
                "below": [{"name": "Heat", "effect": {"type": "solid", "color": "#ff0000"}}],
                "linked_blend": "screen", "linked_opacity": 0.5}"##,
        )
        .unwrap();
        assert_eq!(stack.below.len(), 1);
        assert_eq!(stack.linked_blend, BlendMode::Screen);
        assert_eq!(stack.linked_opacity, 0.5);
        assert!(!stack.is_plain_linked());
        assert_eq!(stack.all_layers().count(), 1);
        let back: DeviceScene = serde_json::from_str(&serde_json::to_string(&stack).unwrap()).unwrap();
        assert_eq!(back, stack);

        let mut s = SceneSpec::starter();
        let mut bad = stack.clone();
        bad.below[0].opacity = Param::Const(f32::NAN);
        s.devices.insert("hub".into(), bad);
        assert_eq!(s.validate().unwrap_err(), "device hub below layer 1 (Heat): opacity is not a finite number");
    }

    #[test]
    fn lights_off_is_a_mark_that_keeps_the_layers() {
        let red = || vec![LayerSpec::new("red", EffectSpec::Solid { color: Rgb::new(255, 0, 0) })];
        let off = |own| DeviceScene::lights(own, true).unwrap();
        // Saved only when set, and scenes without it are on.
        let own = DeviceScene::own(red(), false);
        assert!(serde_json::to_value(&own).unwrap().get("off").is_none());
        let marked = off(Some(own.clone()));
        assert_eq!(serde_json::to_value(&marked).unwrap()["off"], true);
        assert_eq!(serde_json::from_value::<DeviceScene>(serde_json::to_value(&marked).unwrap()).unwrap(), marked);
        assert!(marked.is_off() && marked.layers == own.layers);
        // On again: the layers as they were.
        assert_eq!(DeviceScene::lights(Some(marked), false), Some(own));
        // A linked device: the linked lighting off, then linked again.
        let linked = off(None);
        assert!(linked.is_off() && !linked.is_plain_linked());
        assert_eq!(DeviceScene::lights(Some(linked), false), None);
        assert_eq!(DeviceScene::lights(None, false), None);
        // Its stack around the linked lighting comes back with it.
        let stack = DeviceScene::own(red(), true);
        assert_eq!(DeviceScene::lights(Some(off(Some(stack.clone()))), false), Some(stack));
        // Dark without the mark (an older website's Lights off): linked again.
        assert_eq!(DeviceScene::lights(Some(DeviceScene::own(Vec::new(), false)), false), None);
        // As it draws: black, in a copy.
        let mut scene = SceneSpec::starter();
        scene.devices.insert("hub".into(), off(Some(DeviceScene::own(red(), true))));
        assert!(scene.has_lights_off());
        let mut drawn = scene.clone();
        drawn.put_lights_off();
        assert_eq!(drawn.devices["hub"], DeviceScene::own(Vec::new(), false));
        assert!(!drawn.has_lights_off() && drawn.devices["hub"].is_off());
    }
}
