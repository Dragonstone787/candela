//! One colour for a device whose lighting moves, for devices that only take
//! lighting that stands still ([`OutputMode::Still`]): an effect in motion never
//! reaches them, so they show the main colour of what lights them instead.
//!
//! [`OutputMode::Still`]: crate::OutputMode::Still

use super::{Engine, LayerRuntime, Linked};
use crate::color::{BlendMode, Color, Rgb};
use crate::main_colour::{Lit, colour_of, covers, pale_colour_of, showing};
use crate::scene::{LayerSpec, group_kind};

/// A layer that lights a device.
pub(super) struct On<'a> {
    pub layer: &'a LayerRuntime,
    /// It lights every LED of the device.
    whole: bool,
    /// Layers of the device's own under it show through: it is part of the linked
    /// lighting, which mixes onto them with its own blend or opacity.
    mixed: bool,
}

/// `layer` on the LEDs numbered `leds` in its mask, if it lights any of them.
fn on(layer: &LayerRuntime, leds: impl Iterator<Item = usize>) -> Option<On<'_>> {
    let Some(mask) = &layer.mask else {
        return Some(On {
            layer,
            whole: true,
            mixed: false,
        });
    };
    let (mut any, mut all) = (false, true);
    for i in leds {
        let lit = mask.get(i).copied().unwrap_or(false);
        any |= lit;
        all &= lit;
    }
    any.then_some(On {
        layer,
        whole: all,
        mixed: false,
    })
}

/// A device's or group's layers `own` around the lighting that is there already, or
/// in its place without `over_linked`. `lit`: see [`on`].
fn around<'a>(
    before: Vec<On<'a>>,
    own: &'a [LayerRuntime],
    linked: Linked,
    over_linked: bool,
    lit: impl Fn(&'a LayerRuntime) -> Option<On<'a>>,
) -> Vec<On<'a>> {
    let (below, above) = own.split_at(linked.at.min(own.len()));
    let mixed = linked.blend != BlendMode::Normal || linked.opacity < 1.0;
    let before = before.into_iter().filter(|_| over_linked).map(|l| On {
        mixed: l.mixed || mixed,
        ..l
    });
    below
        .iter()
        .filter_map(&lit)
        .chain(before)
        .chain(above.iter().filter_map(&lit))
        .collect()
}

impl Engine {
    /// The layers that light device `device` (an engine index), bottom to top as
    /// they are drawn: the linked ones, its group's and its own.
    pub(super) fn layers_on(&self, device: usize) -> Vec<On<'_>> {
        let Some(range) = self.ranges.get(device).cloned() else {
            return Vec::new();
        };
        let mut stack: Vec<On<'_>> = self
            .rt
            .layers
            .iter()
            .filter_map(|l| on(l, range.clone()))
            .collect();
        for g in &self.rt.groups {
            // Its LEDs in the group, but for a device whose own effects replace those.
            let leds: Vec<usize> = (0..g.indices.len())
                .filter(|&i| range.contains(&g.indices[i]) && !g.skip[i])
                .collect();
            if !leds.is_empty() {
                stack = around(stack, &g.layers, g.linked, g.over_linked, |l| {
                    on(l, leds.iter().copied())
                });
            }
        }
        for ds in self
            .rt
            .devices
            .iter()
            .filter(|ds| ds.device == Some(device))
        {
            stack = around(stack, &ds.layers, ds.linked, ds.over_linked, |l| {
                on(l, 0..range.len())
            });
        }
        stack
    }

    /// The layers that show on device `device`, the one that shows most first
    /// ([`showing`]).
    pub(super) fn shown_on(&self, device: usize) -> Vec<&LayerRuntime> {
        let stack = self.layers_on(device);
        let lit = stack.iter().map(|l| {
            let layer = &l.layer.spec;
            Lit {
                layer,
                whole: l.whole,
                covers: !l.mixed && covers(layer),
            }
        });
        let running = |spec: &LayerSpec| {
            stack
                .iter()
                .map(|l| l.layer)
                .find(|l| std::ptr::eq(&l.spec, spec))
        };
        showing(lit.collect())
            .into_iter()
            .filter_map(running)
            .collect()
    }

    /// The one colour that stands for what lights device `device` while that moves:
    /// its main colour (white for white lighting), else the accent (see
    /// [`Engine::set_accent`]); `None` when there is neither. It changes with
    /// [`Engine::revision`] only.
    pub fn one_colour(&self, device: usize) -> Option<Rgb> {
        let shows: Vec<&LayerSpec> = self.shown_on(device).into_iter().map(|l| &l.spec).collect();
        // Of a palette of the accent's shades, the accent itself.
        let accent = |l: &LayerSpec| self.accent.filter(|_| l.in_accent());
        shows
            .iter()
            .find_map(|l| accent(l).or_else(|| colour_of(&l.effect)))
            .or_else(|| pale_colour_of(&shows.first()?.effect))
            .or(self.accent)
    }

    /// Whether device `device`'s lights are set to off ([`DeviceScene::is_off`]), or
    /// its group's, unless it has lighting of its own.
    pub fn lights_off(&self, device: usize) -> bool {
        let Some(d) = self.devices.get(device) else {
            return false;
        };
        let scene = self.drawn_scene();
        let group = || {
            let mut groups = scene.groups.iter();
            groups
                .find(|(id, _)| group_kind(id) == Some(d.kind))
                .is_some_and(|(_, g)| g.is_off())
        };
        match scene.devices.get(&d.id) {
            Some(own) if !own.over_linked || own.all_layers().next().is_some() => own.is_off(),
            _ => group(),
        }
    }

    /// Device `device`'s frame with every LED in `colour`: with its calibration and
    /// the brightness, as [`Engine::device_frame`] gives any other. `out` is
    /// cleared first.
    pub fn flat_frame(&self, device: usize, colour: Rgb, out: &mut Vec<Rgb>) {
        let canvas = vec![Color::from_rgb8(colour); self.leds.len()];
        self.encode_device(&canvas, self.frame, device, out, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::device::{DeviceKind, OutputMode, ZoneInfo, ZoneLayout};
    use crate::engine::{Calibration, EngineDevice};
    use crate::layout::Placement;
    use crate::scene::{DeviceScene, SceneSpec};
    use crate::signals::SignalBus;

    const ACCENT: Rgb = Rgb::new(10, 132, 255);

    fn lamp(id: &str, kind: DeviceKind) -> EngineDevice {
        EngineDevice {
            id: id.into(),
            kind,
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
        }
    }

    fn layer(json: serde_json::Value) -> LayerSpec {
        serde_json::from_value(json).unwrap()
    }
    fn breathing(color: &str) -> LayerSpec {
        layer(serde_json::json!({ "effect": { "type": "breathing", "colors": [color] } }))
    }
    fn solid(color: &str) -> LayerSpec {
        layer(serde_json::json!({ "effect": { "type": "solid", "color": color } }))
    }
    fn rainbow() -> LayerSpec {
        layer(serde_json::json!({ "effect": { "type": "rainbow_wave" } }))
    }

    /// An engine with the lamp `a`, whose own effects a test may set, the lamp `b`
    /// and a memory stick, all lit by `layers`.
    fn engine(layers: Vec<LayerSpec>, accent: Option<Rgb>) -> Engine {
        let mut e = Engine::new();
        e.set_devices(vec![
            lamp("a", DeviceKind::LedStrip),
            lamp("b", DeviceKind::LedStrip),
            lamp("ram", DeviceKind::Memory),
        ]);
        e.set_accent(accent);
        e.set_scene(SceneSpec {
            layers,
            ..Default::default()
        })
        .unwrap();
        e
    }

    fn colour(e: &Engine, device: usize) -> Option<String> {
        e.one_colour(device).map(Rgb::to_hex)
    }

    #[test]
    fn moving_lighting_gives_its_main_colour_and_a_colourless_one_the_accent() {
        let one = |l: LayerSpec, accent| colour(&engine(vec![l], accent), 0);
        assert_eq!(
            one(breathing("#00ff40"), Some(ACCENT)),
            Some("#00ff40".into())
        );
        assert_eq!(one(rainbow(), Some(ACCENT)), Some("#0a84ff".into()));
        assert_eq!(
            one(
                layer(serde_json::json!({ "effect": { "type": "spectrum_cycle" } })),
                Some(ACCENT)
            ),
            Some("#0a84ff".into())
        );
        assert_eq!(one(rainbow(), None), None, "nothing to show");
        // White is a colour, though it has no hue.
        assert_eq!(
            one(breathing("#ffffff"), Some(ACCENT)),
            Some("#ffffff".into())
        );
        // In the accent colour: the accent itself, not a shade of it, and white too.
        for effect in ["solid", "breathing", "plasma", "fire", "audio"] {
            let l = LayerSpec {
                accent: true,
                ..layer(serde_json::json!({ "effect": { "type": effect, "color": "#ff0000" } }))
            };
            assert_eq!(
                one(l.clone(), Some(ACCENT)),
                Some("#0a84ff".into()),
                "{effect}"
            );
            assert_eq!(one(l, Some(Rgb::WHITE)), Some("#ffffff".into()), "{effect}");
        }
        // It changes with the accent.
        let mut e = engine(vec![rainbow()], Some(ACCENT));
        e.set_accent(Some(Rgb::new(255, 0, 0)));
        assert_eq!(colour(&e, 0), Some("#ff0000".into()));
    }

    #[test]
    fn what_lights_the_device_counts_not_what_lights_others() {
        let on = |l: LayerSpec, device: &str| LayerSpec {
            devices: Some(vec![device.into()]),
            ..l
        };
        // A layer for one device over the one for every device.
        let e = engine(
            vec![breathing("#00ff40"), on(breathing("#ff0000"), "b")],
            Some(ACCENT),
        );
        assert_eq!(
            (colour(&e, 0), colour(&e, 1)),
            (Some("#00ff40".into()), Some("#ff0000".into()))
        );
        // Its own effects in place of the linked ones, then around them.
        let mut e = engine(vec![breathing("#00ff40")], Some(ACCENT));
        let mut set = |own: DeviceScene| {
            let mut scene = e.scene().clone();
            scene.devices.insert("a".into(), own);
            e.set_scene(scene).unwrap();
            assert_eq!(colour(&e, 1), Some("#00ff40".into()));
            colour(&e, 0)
        };
        assert_eq!(
            set(DeviceScene::own(vec![breathing("#ff0000")], false)),
            Some("#ff0000".into())
        );
        assert_eq!(
            set(DeviceScene::own(vec![breathing("#ff0000")], true)),
            Some("#ff0000".into()),
            "on top"
        );
        let under = DeviceScene {
            below: vec![solid("#ff0000")],
            ..DeviceScene::own(vec![], true)
        };
        assert_eq!(
            set(under.clone()),
            Some("#00ff40".into()),
            "covered by the linked lighting"
        );
        assert_eq!(
            set(DeviceScene {
                linked_opacity: 0.5,
                ..under
            }),
            Some("#ff0000".into()),
            "which lets it through here"
        );
        // A layer for one zone doesn't stand for the whole device, unless nothing else does.
        let top = LayerSpec {
            zones: Some(vec![0]),
            ..breathing("#ff0000")
        };
        assert_eq!(
            set(DeviceScene::own(vec![top.clone()], true)),
            Some("#00ff40".into())
        );
        assert_eq!(
            set(DeviceScene::own(vec![top], false)),
            Some("#ff0000".into())
        );
        // A group's effects light its members, unless they have their own.
        let mut e = engine(vec![breathing("#00ff40")], Some(ACCENT));
        let mut scene = e.scene().clone();
        scene.groups.insert(
            "memory".into(),
            DeviceScene::own(vec![breathing("#ff0000")], false),
        );
        e.set_scene(scene.clone()).unwrap();
        assert_eq!(
            (colour(&e, 0), colour(&e, 2)),
            (Some("#00ff40".into()), Some("#ff0000".into()))
        );
        assert!(!e.stands_still(2));
        scene.devices.insert(
            "ram".into(),
            DeviceScene::own(vec![solid("#0000ff")], false),
        );
        e.set_scene(scene).unwrap();
        assert_eq!(colour(&e, 2), Some("#0000ff".into()));
        assert!(e.stands_still(2), "the group's effect moves, but not on it");
    }

    #[test]
    fn lights_off_is_the_devices_own_setting_or_its_groups() {
        let mut e = engine(vec![rainbow()], None);
        let mut off = |set: &dyn Fn(&mut SceneSpec)| {
            let mut scene = SceneSpec::default();
            set(&mut scene);
            e.set_scene(scene).unwrap();
            [0, 1, 2].map(|d| e.lights_off(d))
        };
        let dark = || DeviceScene::own(vec![], false);
        // Lit by no layer isn't off.
        assert_eq!(off(&|_| {}), [false; 3]);
        assert_eq!(
            off(&|s| {
                s.devices.insert("a".into(), dark());
            }),
            [true, false, false]
        );
        // Its own layers, even a hidden one, and the linked lighting.
        let hidden = LayerSpec {
            enabled: false,
            ..solid("#ff0000")
        };
        let own = DeviceScene::own(vec![hidden], false);
        assert_eq!(
            off(&|s| {
                s.devices.insert("a".into(), own.clone());
            }),
            [false; 3]
        );
        assert_eq!(
            off(&|s| {
                s.devices.insert("a".into(), DeviceScene::own(vec![], true));
            }),
            [false; 3]
        );
        // The group's, unless a member has lighting of its own.
        let group = |s: &mut SceneSpec| {
            s.groups.insert("memory".into(), dark());
        };
        assert_eq!(off(&group), [false, false, true]);
        for (own, still_off) in [(vec![], true), (vec![solid("#ff0000")], false)] {
            let set = |s: &mut SceneSpec| {
                group(s);
                s.devices
                    .insert("ram".into(), DeviceScene::own(own.clone(), true));
            };
            assert_eq!(off(&set), [false, false, still_off]);
        }
    }

    #[test]
    fn a_flat_frame_is_calibrated_and_dimmed_like_any_other() {
        let mut e = engine(vec![solid("#ff8000")], None);
        let mut devices = e.devices().to_vec();
        devices[1].calibration = Calibration {
            brightness: 0.5,
            balance: [1.0, 0.8, 0.6],
        };
        e.set_devices(devices);
        e.set_master_brightness(0.7);
        e.render(0.0, 0.016, &SignalBus::new());
        let (mut drawn, mut flat) = (Vec::new(), vec![Rgb::WHITE; 9]);
        for d in 0..2 {
            e.device_frame(d, &mut drawn);
            e.flat_frame(d, Rgb::from_hex("#ff8000").unwrap(), &mut flat);
            assert_eq!(flat, drawn);
        }
        e.set_dim(0.0);
        e.flat_frame(0, Rgb::WHITE, &mut flat);
        assert_eq!(flat, vec![Rgb::BLACK; 4]);
    }
}
