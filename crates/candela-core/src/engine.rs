//! The lighting engine: renders the scene onto the shared canvas and produces the
//! final colours for each device.
//!
//! Per frame: the canvas is cleared to black; the linked layers draw onto every LED
//! except those of devices whose own effects replace them; each device scene draws
//! its layers in that device's own space onto its LEDs only; while a profile switch
//! fades, the previous scene draws too and the two are blended; the lighting of a
//! game that lights the devices replaces that, while one runs, on the devices that
//! take game effects (see [`crate::chroma`]); reactions draw over everything.
//!
//! Editing the scene keeps the running state of every layer that is still there
//! ([`Engine::set_scene`]); a profile switch crossfades ([`Engine::set_scene_faded`]).
//! The engine also tells when the next frame would be the same as the last
//! ([`Engine::is_settled`]), so a render loop can rest instead of drawing it again.

use crate::accent::any_in_accent;
use crate::album::any_in_album;
use crate::chroma::{ChromaFrame, ChromaLayer, ChromaTarget, chroma_map};
use crate::color::{Color, Rgb, blend, srgb_to_linear};
use crate::device::{DeviceKind, OutputMode, ZoneInfo};
use crate::effects::{Effect, RenderContext, build};
use crate::layout::{LedPoint, Part, Placement, device_aspect, device_space_points, place_device, round_rings};
use crate::output::{Encoder, OutputCurve};
use crate::param::{LiveParam, Param};
use crate::game_effects::GameEffects;
use crate::reactions::ReactionRuntime;
use crate::scene::{DeviceScene, LayerSpec, SceneSpec};
use crate::screen::ScreenFrame;
use crate::signals::{Event, SignalBus};
use serde::{Deserialize, Serialize};
use std::ops::Range;
use std::sync::Arc;
use std::time::Duration;
mod views;
pub use views::CanvasPicture;

mod cycle;
pub use cycle::{DeviceCycle, SEAMLESS_LEAST_S, seamless_least};
mod animated;
mod one_colour;
mod own_play;

fn one() -> f32 {
    1.0
}
fn unity() -> [f32; 3] {
    [1.0; 3]
}

/// Per-device output correction.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Calibration {
    /// Perceptual brightness, 0..=1.
    #[serde(default = "one")]
    pub brightness: f32,
    /// Per-channel gain (white balance), each 0..=1.
    #[serde(default = "unity")]
    pub balance: [f32; 3],
}

impl Default for Calibration {
    fn default() -> Self {
        Self {
            brightness: 1.0,
            balance: [1.0; 3],
        }
    }
}

/// A short override of one device's output, to identify it or check its LEDs: every
/// LED shows `fill`, except those in `ranges` (LED indices in the device's output
/// order), until engine time `until`. Drawn over everything else.
#[derive(Clone, Debug, PartialEq)]
pub struct Highlight {
    pub fill: Rgb,
    pub ranges: Vec<HighlightRange>,
    /// Engine time (seconds, as passed to [`Engine::render`]) when it ends.
    pub until: f64,
}

/// LEDs `start .. start + count` of a device in one colour.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HighlightRange {
    pub start: usize,
    pub count: usize,
    pub color: Rgb,
}

/// A device as the engine sees it.
#[derive(Clone, Debug)]
pub struct EngineDevice {
    pub id: String,
    /// What it is: decides how a Chroma game's lighting maps onto it.
    pub kind: DeviceKind,
    pub zones: Vec<ZoneInfo>,
    pub placement: Placement,
    /// Pieces of the device placed on their own (see [`Part`]).
    pub parts: Vec<Part>,
    pub output: OutputMode,
    pub calibration: Calibration,
    /// Game reactions (event-triggered flashes, ripples, ...) and the lighting of
    /// Razer Chroma games draw on this device. Off keeps a device out of every
    /// reaction, in every profile, and out of Chroma lighting.
    pub reactions: bool,
}

struct LayerRuntime {
    spec: LayerSpec,
    effect: Box<dyn Effect>,
    opacity: LiveParam,
    /// Which LEDs it draws on (`None` = all it renders): for a linked layer, indexed
    /// like the canvas; for a device scene's layer, like that device's LEDs.
    mask: Option<Vec<bool>>,
    /// Which of those anyone looks at, when fewer (`None`: all it draws on): for a
    /// copy of the layer that only has to get some devices right (a loop of their
    /// lighting). See [`RenderContext::shown`].
    shown: Option<Vec<bool>>,
    /// Nothing it draws is ever looked at, now or later: a copy of a layer for
    /// devices nobody looks at (the canvas picture's layers limited to devices, a
    /// loop's layers lighting other devices). It isn't drawn at all.
    unseen: bool,
}

impl LayerRuntime {
    /// Takes over what `old`, the layer this one was before an edit, was running:
    /// its very effect when the effect and the LEDs it lights are unchanged (all its
    /// state, whatever the effect), otherwise what the new effect takes over from
    /// the old one (see [`Effect::resume_from`]); and the opacity's smoothing when
    /// the opacity is unchanged.
    fn resume_from(&mut self, mut old: LayerRuntime) {
        let same_leds =
            old.spec.devices == self.spec.devices && old.spec.zones == self.spec.zones && old.spec.leds == self.spec.leds;
        if old.spec.effect == self.spec.effect && same_leds {
            self.effect = old.effect;
        } else {
            self.effect.resume_from(old.effect.as_mut());
        }
        if old.spec.opacity == self.spec.opacity {
            self.opacity = old.opacity;
        }
    }

    /// Whether the layer shows anything: it is on and not invisible for good.
    fn draws(&self) -> bool {
        self.spec.enabled && !self.unseen && !matches!(self.spec.opacity, Param::Const(v) if v <= 0.0)
    }

    /// Whether the layer needs further frames, although nothing changes from
    /// outside: its effect moves by itself, or a smoothed value (its opacity's or the
    /// effect's) hasn't arrived yet.
    fn moves(&self) -> bool {
        self.draws() && (!self.effect.is_static() || self.effect.glides() || self.opacity.glides())
    }
}

/// A device group's shared effects, built. Its LEDs (those of every member) are
/// not contiguous on the canvas, so they are gathered into `buf`, drawn in the
/// group's own space and put back.
struct GroupSceneRuntime {
    id: String,
    over_linked: bool,
    /// Its layers bottom to top: those below the linked lighting, then the rest.
    layers: Vec<LayerRuntime>,
    /// Where the linked lighting comes in the stack (see [`Linked`]).
    linked: Linked,
    /// Canvas index of each of the group's LEDs.
    indices: Vec<usize>,
    /// The same LEDs in the group's space: their canvas positions stretched over the
    /// box around all members, so effects cross the members as they sit.
    points: Vec<LedPoint>,
    /// LEDs whose device's own effects replace the group's: drawn but not put back.
    skip: Vec<bool>,
    buf: Vec<Color>,
    scratch: Vec<Color>,
}

/// Where the linked lighting comes in a device's or group's own stack
/// ([`DeviceScene`]'s `below`, `linked_blend` and `linked_opacity`), and how it
/// mixes onto the layers under it.
#[derive(Clone, Copy)]
struct Linked {
    /// How many of the stack's layers are under it.
    at: usize,
    blend: crate::color::BlendMode,
    opacity: f32,
}

impl Linked {
    fn of(ds: &DeviceScene) -> Self {
        let opacity = if ds.linked_opacity.is_finite() { ds.linked_opacity.clamp(0.0, 1.0) } else { 1.0 };
        Self { at: ds.below.len(), blend: ds.linked_blend, opacity }
    }

    /// Whether the linked lighting comes out as it is: nothing under it, mixed
    /// normally at full strength. Then it needn't be set aside and put back.
    fn as_is(&self) -> bool {
        self.at == 0 && self.blend == crate::color::BlendMode::Normal && self.opacity >= 1.0
    }
}

/// A stack to draw onto LEDs that hold the linked lighting: its layers bottom to
/// top, whether they go around the linked lighting (`over_linked`) and where it
/// comes in, and room to set it aside.
struct Stack<'a> {
    layers: &'a mut [LayerRuntime],
    over_linked: bool,
    linked: Linked,
    keep: &'a mut Vec<Color>,
}

impl Stack<'_> {
    /// Draws the stack onto `canvas`, which holds the linked lighting. With
    /// `over_linked`, the layers under the linked lighting are drawn onto black
    /// first, the linked lighting (set aside meanwhile) mixed onto them, and the
    /// rest drawn over it; without, there is no linked lighting here and the
    /// layers are simply drawn in order.
    fn draw(self, ctx: &RenderContext<'_>, round: Option<&[LedPoint]>, scratch: &mut [Color], canvas: &mut [Color]) {
        let Stack { layers, over_linked, linked, keep } = self;
        if !over_linked || linked.as_is() {
            for layer in layers {
                draw_layer(layer, ctx, round, scratch, canvas);
            }
            return;
        }
        let at = linked.at.min(layers.len());
        keep.clear();
        keep.extend_from_slice(canvas);
        canvas.fill(Color::BLACK);
        let (below, above) = layers.split_at_mut(at);
        for layer in below {
            draw_layer(layer, ctx, round, scratch, canvas);
        }
        for (dst, src) in canvas.iter_mut().zip(keep.iter()) {
            *dst = blend(*dst, *src, linked.blend, linked.opacity);
        }
        for layer in above {
            draw_layer(layer, ctx, round, scratch, canvas);
        }
    }
}

/// A device's own effects, built.
struct DeviceSceneRuntime {
    id: String,
    over_linked: bool,
    /// Its layers bottom to top: those below the linked lighting, then the rest.
    layers: Vec<LayerRuntime>,
    /// Where the linked lighting comes in the stack.
    linked: Linked,
    /// The linked lighting set aside while the layers under it draw.
    keep: Vec<Color>,
    /// Engine index of the device, `None` while it isn't connected.
    device: Option<usize>,
}

/// A scene's layer stacks, built, with their running state.
#[derive(Default)]
struct SceneRuntime {
    /// The linked layers.
    layers: Vec<LayerRuntime>,
    /// Devices with their own effects, in `scene.devices` order.
    devices: Vec<DeviceSceneRuntime>,
    /// Groups with shared effects, in `scene.groups` order.
    groups: Vec<GroupSceneRuntime>,
}

impl SceneRuntime {
    /// Builds every layer of `scene` afresh. Errors name the layer, and the device
    /// or group for theirs.
    fn build(scene: &SceneSpec) -> Result<Self, String> {
        let layers = build_layers(&scene.layers, "")?;
        let devices = scene
            .devices
            .iter()
            .map(|(id, ds)| {
                Ok(DeviceSceneRuntime {
                    id: id.clone(),
                    over_linked: ds.over_linked,
                    layers: build_stack(ds, &format!("device {id} "))?,
                    linked: Linked::of(ds),
                    keep: Vec::new(),
                    device: None,
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        let groups = scene
            .groups
            .iter()
            .map(|(id, gs)| {
                Ok(GroupSceneRuntime {
                    id: id.clone(),
                    over_linked: gs.over_linked,
                    layers: build_stack(gs, &format!("group {id} "))?,
                    linked: Linked::of(gs),
                    indices: Vec::new(),
                    points: Vec::new(),
                    skip: Vec::new(),
                    buf: Vec::new(),
                    scratch: Vec::new(),
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        Ok(Self { layers, devices, groups })
    }

    /// Takes over the running state of `old`'s layers, stack by stack (the linked
    /// layers, each device's, each group's; see [`carry_over`]).
    fn resume_from(&mut self, old: SceneRuntime) {
        carry_over(&mut self.layers, old.layers);
        let mut devices = old.devices;
        for ds in &mut self.devices {
            if let Some(i) = devices.iter().position(|o| o.id == ds.id) {
                carry_over(&mut ds.layers, devices.swap_remove(i).layers);
            }
        }
        let mut groups = old.groups;
        for gs in &mut self.groups {
            if let Some(i) = groups.iter().position(|o| o.id == gs.id) {
                carry_over(&mut gs.layers, groups.swap_remove(i).layers);
            }
        }
    }

    /// Whether any layer that draws needs further frames (see [`LayerRuntime::moves`]).
    /// Device scenes of devices that aren't connected, and groups without members,
    /// draw nothing.
    fn moves(&self) -> bool {
        let devices = self.devices.iter().filter(|ds| ds.device.is_some()).flat_map(|ds| &ds.layers);
        let groups = self.groups.iter().filter(|gs| !gs.indices.is_empty()).flat_map(|gs| &gs.layers);
        self.layers.iter().chain(devices).chain(groups).any(LayerRuntime::moves)
    }
}

/// Gives the layers of a stack just built from an edited scene the running state
/// of the layers they were before, so animations carry on through edits:
/// - a layer left as it was keeps its running effect, wherever it moved (layers
///   added, removed or reordered around it);
/// - a layer edited in place (the same effect type at the same position), or
///   found by its name, takes over its phase, clock and smoothing;
/// - any other layer starts afresh.
fn carry_over(new: &mut [LayerRuntime], old: Vec<LayerRuntime>) {
    let mut old: Vec<Option<LayerRuntime>> = old.into_iter().map(Some).collect();
    let mut from: Vec<Option<LayerRuntime>> = new.iter().map(|_| None).collect();
    let kind = |a: &LayerSpec, b: &LayerSpec| std::mem::discriminant(&a.effect) == std::mem::discriminant(&b.effect);
    let find = |old: &[Option<LayerRuntime>], f: &dyn Fn(&LayerSpec) -> bool| {
        old.iter().position(|o| o.as_ref().is_some_and(|o| f(&o.spec)))
    };
    let at = |old: &[Option<LayerRuntime>], i: usize, f: &dyn Fn(&LayerSpec) -> bool| {
        old.get(i).and_then(Option::as_ref).is_some_and(|o| f(&o.spec))
    };
    // Unchanged layers: where they were first, then wherever they moved.
    for (i, l) in new.iter().enumerate() {
        if at(&old, i, &|o| *o == l.spec) {
            from[i] = old[i].take();
        }
    }
    for (i, l) in new.iter().enumerate() {
        if from[i].is_none()
            && let Some(j) = find(&old, &|o| *o == l.spec)
        {
            from[i] = old[j].take();
        }
    }
    // Edited in place, then edited and moved (found by name).
    for (i, l) in new.iter().enumerate() {
        if from[i].is_none() && at(&old, i, &|o| kind(o, &l.spec)) {
            from[i] = old[i].take();
        }
    }
    for (i, l) in new.iter().enumerate() {
        if from[i].is_none()
            && !l.spec.name.is_empty()
            && let Some(j) = find(&old, &|o| o.name == l.spec.name && kind(o, &l.spec))
        {
            from[i] = old[j].take();
        }
    }
    for (layer, old) in new.iter_mut().zip(from) {
        if let Some(old) = old {
            layer.resume_from(old);
        }
    }
}

/// A profile switch in progress: the previous scene fading out under the new one.
struct Fade {
    from: Outgoing,
    /// Seconds into the fade, and its length.
    elapsed: f32,
    duration: f32,
    /// The blend shown in the last frame, for a switch that comes during the fade.
    shown: Vec<Color>,
}

/// What a fade fades out.
enum Outgoing {
    /// The previous scene, still running, drawn on a canvas of its own.
    Scene { rt: SceneRuntime, canvas: Vec<Color> },
    /// A still picture: what showed when another switch interrupted a fade, and which of
    /// its LEDs a layer that copies the screen lit ([`Engine::screen_leds`]).
    Still(Vec<Color>, Option<Vec<bool>>),
}

/// Eases a fade in and out: 0 at 0, 1 at 1, gentle at both ends.
fn smoothstep(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// Builds a layer stack. Errors name the layer, after `prefix` (`"device x "` for
/// a device scene's layers).
fn build_layers(specs: &[LayerSpec], prefix: &str) -> Result<Vec<LayerRuntime>, String> {
    specs
        .iter()
        .enumerate()
        .map(|(i, l)| {
            let effect = build(&l.effect).map_err(|e| {
                let name = if l.name.is_empty() { "unnamed" } else { &l.name };
                format!("{prefix}layer {} ({name}): {e}", i + 1)
            })?;
            Ok(LayerRuntime {
                spec: l.clone(),
                effect,
                opacity: LiveParam::new(l.opacity.clone()),
                mask: None,
                shown: None,
                unseen: false,
            })
        })
        .collect()
}

/// A device's or group's stack, built: the layers below the linked lighting, then
/// the others. Errors name them as the website lists them.
fn build_stack(ds: &DeviceScene, prefix: &str) -> Result<Vec<LayerRuntime>, String> {
    let mut layers = build_layers(&ds.below, &format!("{prefix}below "))?;
    layers.extend(build_layers(&ds.layers, prefix)?);
    Ok(layers)
}

/// Renders one layer and blends it onto `canvas`. `scratch` and `canvas` hold the
/// LEDs of `ctx.leds`; `round` holds the same LEDs as effects that go round a zone
/// see them, when ring parts make a difference (see [`Effect::goes_round`]).
fn draw_layer(
    layer: &mut LayerRuntime,
    ctx: &RenderContext<'_>,
    round: Option<&[LedPoint]>,
    scratch: &mut [Color],
    canvas: &mut [Color],
) {
    if !layer.spec.enabled || layer.unseen {
        return;
    }
    let opacity = layer.opacity.get(ctx.signals, ctx.dt).clamp(0.0, 1.0);
    // The LEDs anyone sees it on: those it lights, or fewer (a loop of some devices).
    let shown = layer.shown.as_deref().or(layer.mask.as_deref());
    let seen = shown.is_none_or(|s| s.contains(&true));
    if seen {
        scratch.fill(Color::TRANSPARENT);
    }
    // Rendered even when invisible, so animations keep running (effects that can
    // skip the LEDs nobody sees do). The effect sees which LEDs it lights, so a
    // gauge can span just those.
    let leds = match round {
        Some(round) if layer.effect.goes_round() => round,
        _ => ctx.leds,
    };
    let ctx = RenderContext {
        leds,
        mask: layer.mask.as_deref(),
        shown,
        ..*ctx
    };
    layer.effect.render(&ctx, scratch);
    if opacity <= 0.0 || !seen {
        return;
    }
    let mode = layer.spec.blend;
    match shown {
        None => {
            for (dst, src) in canvas.iter_mut().zip(scratch.iter()) {
                *dst = blend(*dst, *src, mode, opacity);
            }
        }
        Some(shown) => {
            let lanes = canvas.iter_mut().zip(scratch.iter()).zip(shown);
            for ((dst, src), _) in lanes.filter(|(_, on)| **on) {
                *dst = blend(*dst, *src, mode, opacity);
            }
        }
    }
}

/// Where every device's LEDs are, as [`draw_scene`] and [`resolve_scene`] need it.
struct Lights<'a> {
    devices: &'a [EngineDevice],
    ranges: &'a [Range<usize>],
    leds: &'a [LedPoint],
    local_leds: &'a [LedPoint],
    /// `leds` and `local_leds` with ring parts counted round their ring, when
    /// any device has one (see [`round_rings`]).
    round_leds: Option<&'a [LedPoint]>,
    round_local_leds: Option<&'a [LedPoint]>,
    device_ids: &'a [String],
}

/// Draws one scene onto `canvas` (all black): the linked layers, then the group
/// scenes, then the device scenes.
fn draw_scene(
    rt: &mut SceneRuntime,
    ctx: &RenderContext<'_>,
    lights: &Lights<'_>,
    scratch: &mut [Color],
    canvas: &mut [Color],
) {
    for layer in &mut rt.layers {
        draw_layer(layer, ctx, lights.round_leds, scratch, canvas);
    }
    // Group scenes: drawn on the members' LEDs gathered into the group's space,
    // onto black or onto the linked result (`over_linked`), then put back.
    let mut keep = Vec::new();
    for gs in &mut rt.groups {
        if gs.indices.is_empty() {
            continue;
        }
        for (b, &i) in gs.buf.iter_mut().zip(&gs.indices) {
            *b = canvas[i];
        }
        let gctx = RenderContext {
            leds: &gs.points,
            ..*ctx
        };
        let stack = Stack { layers: &mut gs.layers, over_linked: gs.over_linked, linked: gs.linked, keep: &mut keep };
        stack.draw(&gctx, None, &mut gs.scratch, &mut gs.buf);
        for ((&i, &c), &skip) in gs.indices.iter().zip(&gs.buf).zip(&gs.skip) {
            if !skip {
                canvas[i] = c;
            }
        }
    }
    // Device scenes: each layer renders only its device's LEDs, positioned in the
    // device's own space, onto black or onto the linked result (`over_linked`).
    for ds in &mut rt.devices {
        let Some(range) = ds.device.and_then(|d| lights.ranges.get(d)).cloned() else {
            continue;
        };
        let aspect = ds.device.and_then(|d| lights.devices.get(d)).map_or(1.0, |d| device_aspect(&d.zones, &d.placement));
        let ctx = RenderContext {
            leds: &lights.local_leds[range.clone()],
            aspect,
            ..*ctx
        };
        let round = lights.round_local_leds.map(|r| &r[range.clone()]);
        let stack = Stack { layers: &mut ds.layers, over_linked: ds.over_linked, linked: ds.linked, keep: &mut ds.keep };
        stack.draw(&ctx, round, &mut scratch[range.clone()], &mut canvas[range.clone()]);
    }
}

/// Recomputes what in a scene depends on the devices: the layers' masks, which
/// device each device scene draws on, and the groups' LEDs.
fn resolve_scene(rt: &mut SceneRuntime, lights: &Lights<'_>) {
    let ids = lights.device_ids;
    let n = lights.leds.len();
    // LEDs of devices whose own effects replace the linked layers.
    let mut hidden: Option<Vec<bool>> = None;
    for ds in &mut rt.devices {
        ds.device = ids.iter().position(|id| *id == ds.id);
        let Some(range) = ds.device.and_then(|d| lights.ranges.get(d)).cloned() else {
            continue;
        };
        for layer in &mut ds.layers {
            layer.mask = device_layer_mask(
                layer.spec.zones.as_deref(),
                layer.spec.leds.as_deref(),
                &lights.leds[range.clone()],
            );
        }
        if !ds.over_linked {
            hidden.get_or_insert_with(|| vec![false; n])[range].fill(true);
        }
    }
    // Devices whose own effects replace everything below them.
    let replaced: Vec<bool> = lights
        .devices
        .iter()
        .map(|d| rt.devices.iter().any(|ds| ds.id == d.id && !ds.over_linked))
        .collect();
    for gs in &mut rt.groups {
        let kind = crate::scene::group_kind(&gs.id);
        let members: Vec<usize> = (0..lights.devices.len())
            .filter(|&i| kind.is_some_and(|k| lights.devices[i].kind == k))
            .collect();
        gs.indices = members.iter().flat_map(|&m| lights.ranges[m].clone()).collect();
        // The box around every member's LEDs, with half a step to spare on each
        // side, as device space keeps its LEDs off the edges (a gradient wraps at
        // 1); a flat side stays in the middle.
        let xs: Vec<f32> = gs.indices.iter().map(|&i| lights.leds[i].x).collect();
        let ys: Vec<f32> = gs.indices.iter().map(|&i| lights.leds[i].y).collect();
        let (fx, fy) = (group_axis(&xs), group_axis(&ys));
        gs.points = gs
            .indices
            .iter()
            .map(|&i| {
                let l = lights.leds[i];
                LedPoint { x: fx(l.x), y: fy(l.y), ..l }
            })
            .collect();
        gs.skip = gs.indices.iter().map(|&i| replaced[lights.leds[i].device as usize]).collect();
        gs.buf = vec![Color::BLACK; gs.indices.len()];
        gs.scratch = vec![Color::TRANSPARENT; gs.indices.len()];
        for layer in &mut gs.layers {
            // Within a group a layer's `devices` picks members (one stick).
            layer.mask = device_mask(layer.spec.devices.as_deref(), &gs.points, ids);
        }
        if !gs.over_linked {
            let h = hidden.get_or_insert_with(|| vec![false; n]);
            for &i in &gs.indices {
                h[i] = true;
            }
        }
    }
    for layer in &mut rt.layers {
        let filter = device_mask(layer.spec.devices.as_deref(), lights.leds, ids);
        layer.mask = linked_mask(filter, hidden.as_deref());
    }
}

/// Maps one axis of a group's LED positions into 0..1: the distinct positions
/// (a column of sticks, a row of LEDs) spread like cell centres, half a step in
/// from each end; all in one place gives 0.5.
fn group_axis(values: &[f32]) -> impl Fn(f32) -> f32 {
    let mut sorted: Vec<f32> = values.iter().copied().filter(|v| v.is_finite()).collect();
    sorted.sort_by(f32::total_cmp);
    sorted.dedup_by(|a, b| (*a - *b).abs() < 1e-4);
    let (lo, hi) = (sorted.first().copied().unwrap_or(0.0), sorted.last().copied().unwrap_or(0.0));
    let steps = sorted.len().saturating_sub(1).max(1) as f32;
    let margin = (hi - lo) / steps / 2.0;
    move |v: f32| {
        if hi - lo > 1e-6 {
            ((v - lo + margin) / (hi - lo + 2.0 * margin)).clamp(0.0, 1.0)
        } else {
            0.5
        }
    }
}

/// Per-LED mask of a device scene layer: its zones and its LEDs (`None` = all of
/// the device's LEDs). `leds` holds the device's LEDs in order.
fn device_layer_mask(
    zones: Option<&[u16]>,
    picked: Option<&[[u32; 2]]>,
    leds: &[LedPoint],
) -> Option<Vec<bool>> {
    if zones.is_none() && picked.is_none() {
        return None;
    }
    let mut mask = vec![picked.is_none(); leds.len()];
    if let Some(last) = leds.len().checked_sub(1) {
        for &[a, b] in picked.unwrap_or_default() {
            let (a, b) = (a as usize, (b as usize).min(last));
            if a <= b {
                mask[a..=b].fill(true);
            }
        }
    }
    if let Some(zones) = zones {
        for (on, l) in mask.iter_mut().zip(leds) {
            *on &= zones.contains(&l.zone);
        }
    }
    Some(mask)
}

/// A mask minus some LEDs: a linked layer's device filter minus the LEDs of devices
/// whose own effects replace the linked layers, or a reaction's device filter minus
/// the LEDs of devices that take no reactions (`hidden`).
pub(crate) fn linked_mask(filter: Option<Vec<bool>>, hidden: Option<&[bool]>) -> Option<Vec<bool>> {
    match (filter, hidden) {
        (filter, None) => filter,
        (None, Some(hidden)) => Some(hidden.iter().map(|h| !h).collect()),
        (Some(mut filter), Some(hidden)) => {
            for (f, h) in filter.iter_mut().zip(hidden) {
                *f &= !h;
            }
            Some(filter)
        }
    }
}

/// Per-LED mask for a device filter (`None` = every LED).
pub(crate) fn device_mask(
    filter: Option<&[String]>,
    leds: &[LedPoint],
    device_ids: &[String],
) -> Option<Vec<bool>> {
    filter.map(|ids| {
        leds.iter()
            .map(|l| {
                device_ids
                    .get(l.device as usize)
                    .is_some_and(|id| ids.iter().any(|x| x == id))
            })
            .collect()
    })
}

/// Adds the signals named in `v` (a layer or layers as JSON) to `out`.
fn walk(v: &serde_json::Value, out: &mut Vec<String>) {
    match v {
        serde_json::Value::Object(fields) => {
            for (key, v) in fields {
                match v {
                    serde_json::Value::String(name) if key == "signal" || key == "with" => out.push(name.clone()),
                    _ => walk(v, out),
                }
            }
        }
        serde_json::Value::Array(items) => items.iter().for_each(|v| walk(v, out)),
        _ => {}
    }
}

/// The signals the scene's parameters are bound to: every `"signal"` in its layers,
/// and every `"with"` (the second signal a binding can combine with), and every signal
/// a game effect reads (its value, what that is a share of, those of `only`), sorted.
fn bound_signals(scene: &SceneSpec) -> Vec<String> {
    let mut out = Vec::new();
    let stacks = std::iter::once(&scene.layers)
        .chain(scene.devices.values().flat_map(|d| [&d.below, &d.layers]))
        .chain(scene.groups.values().flat_map(|g| [&g.below, &g.layers]));
    for layers in stacks {
        if let Ok(v) = serde_json::to_value(layers) {
            walk(&v, &mut out);
        }
    }
    let effects = scene.game_effects.iter().filter(|e| e.enabled);
    out.extend(effects.flat_map(|e| e.signals()).map(str::to_string));
    out.sort();
    out.dedup();
    out
}

/// `scene` drawn with a cover's `layers`: they replace the linked layers and
/// reach every device, so devices' own and groups' effects are left out while it
/// lasts (the scene keeps them).
fn cover_scene(layers: Vec<LayerSpec>, scene: &SceneSpec) -> SceneSpec {
    SceneSpec { layers, devices: Default::default(), groups: Default::default(), ..scene.clone() }
}

/// The linked lighting drawn a second time, over a grid of points covering the
/// whole canvas instead of over the LEDs: a picture of the effect behind the
/// device drawings of a preview (see [`Engine::render_grid`]).
///
/// It runs layers of its own, built from the same specs, so effects that keep
/// state per LED (twinkles, gauge bars) keep it for the grid, and the real
/// devices never see the grid's frames. Each picture takes the running layers'
/// clocks (see [`Effect::clock`]), so a moving effect stands where it stands on
/// the LEDs, however seldom the grid is drawn. Each grid row counts as a zone
/// (`zone` = row, `index` = column): effects that work "along each zone" run
/// along each row, which looks like stripes where real devices would show the
/// effect along each strip or fan.
struct CanvasGrid {
    cols: usize,
    rows: usize,
    /// The part of the canvas it covers: left, top, right, bottom, 0..=1.
    view: [f32; 4],
    points: Vec<LedPoint>,
    layers: Vec<LayerRuntime>,
    canvas: Vec<Color>,
    scratch: Vec<Color>,
    /// Changes with the grid's points, like [`Engine::layout_gen`] for the LEDs,
    /// so effects that cache something per point know to start over.
    gen_: u64,
    /// When the grid was last drawn, for the effects' `dt`.
    last: Option<f64>,
}

impl CanvasGrid {
    fn new(scene: &[LayerSpec]) -> Self {
        let mut grid = Self {
            cols: 0,
            rows: 0,
            view: [0.0; 4],
            points: Vec::new(),
            layers: Vec::new(),
            canvas: Vec::new(),
            scratch: Vec::new(),
            gen_: 0,
            last: None,
        };
        grid.rebuild(scene);
        grid
    }

    /// Places the points: cell centres of `cols` × `rows` cells over `view`, row by
    /// row from the top left. The layers run on (a new size or view is the same
    /// effect seen differently); effects with per-point state start it over.
    fn place(&mut self, cols: usize, rows: usize, view: [f32; 4]) {
        let [x0, y0, x1, y1] = view;
        self.points.clear();
        for row in 0..rows {
            for col in 0..cols {
                self.points.push(LedPoint {
                    x: x0 + (x1 - x0) * (col as f32 + 0.5) / cols as f32,
                    y: y0 + (y1 - y0) * (row as f32 + 0.5) / rows as f32,
                    device: 0,
                    zone: row as u16,
                    index: col as u16,
                    zone_len: cols as u16,
                });
            }
        }
        (self.cols, self.rows, self.view) = (cols, rows, view);
        let n = self.points.len();
        self.canvas = vec![Color::BLACK; n];
        self.scratch = vec![Color::TRANSPARENT; n];
        self.gen_ = self.gen_.wrapping_add(1);
        self.mask_layers();
    }

    /// Takes the scene's (edited) linked layers, keeping the running state of
    /// those still there, as the engine does (see [`carry_over`]).
    fn rebuild(&mut self, specs: &[LayerSpec]) {
        // The engine has built these already, so this can't fail; if it did, the
        // picture would just be black.
        let mut layers = build_layers(specs, "").unwrap_or_default();
        carry_over(&mut layers, std::mem::take(&mut self.layers));
        self.layers = layers;
        self.mask_layers();
    }

    /// A layer limited to some devices lights only those: nothing of the grid,
    /// which belongs to no device. Such layers aren't drawn at all.
    fn mask_layers(&mut self) {
        let n = self.points.len();
        for layer in &mut self.layers {
            layer.mask = layer.spec.devices.as_ref().map(|_| vec![false; n]);
            layer.unseen = layer.spec.devices.is_some();
        }
    }
}

/// A view for [`Engine::render_grid`]: inside the canvas, at least a little of
/// it, left of right and above bottom; anything else is the whole canvas.
fn clean_view(view: [f32; 4]) -> [f32; 4] {
    let [x0, y0, x1, y1] = view.map(|v| if v.is_finite() { v.clamp(0.0, 1.0) } else { f32::NAN });
    if x1 - x0 >= 0.001 && y1 - y0 >= 0.001 { [x0, y0, x1, y1] } else { [0.0, 0.0, 1.0, 1.0] }
}

/// Renders scenes onto the LEDs of all devices.
pub struct Engine {
    devices: Vec<EngineDevice>,
    ranges: Vec<Range<usize>>,
    leds: Vec<LedPoint>,
    /// The same LEDs in their device's own space, for device scenes.
    local_leds: Vec<LedPoint>,
    /// `leds` and `local_leds` as effects that go round a zone see them, while any
    /// device has a ring part (see [`round_rings`]).
    round_leds: Option<Vec<LedPoint>>,
    round_local_leds: Option<Vec<LedPoint>>,
    /// For each LED, the index of the part of its device that holds it.
    led_parts: Vec<Option<u16>>,
    scene: SceneSpec,
    /// Layers drawn instead of the scene's linked layers for a while (see
    /// [`Engine::set_cover`]).
    cover: Option<Vec<LayerSpec>>,
    /// The colour of layers in the accent colour (see [`Engine::set_accent`]).
    accent: Option<Rgb>,
    /// The colours of layers in the song's colours (see [`Engine::set_album`]).
    album: Arc<[Rgb]>,
    /// The scene as it draws, while that differs from `scene`: with the cover's
    /// layers, and the accent in the layers that draw in it. Everything that draws
    /// looks at [`Engine::drawn_scene`].
    drawn: Option<SceneSpec>,
    /// The drawn scene's layers, built.
    rt: SceneRuntime,
    /// The previous scene fading out, after a profile switch.
    fade: Option<Fade>,
    reactions: ReactionRuntime,
    /// The scene's effects from a game's values, playing.
    effects: GameEffects,
    canvas: Vec<Color>,
    /// The canvas of the frame before, to tell whether anything changed.
    prev: Vec<Color>,
    /// The last frame equalled the one before it.
    steady: bool,
    /// The last frame had no room for all of it (see [`Engine::is_crowded`]).
    crowded: bool,
    /// Frames rendered; dithering moves on with it.
    frame: u64,
    /// Seconds the animations have moved on by: every frame's `dt`, added up (see
    /// [`Engine::elapsed`]).
    elapsed: f64,
    scratch: Vec<Color>,
    master_brightness: f32,
    /// The session's dimming (see [`Engine::set_dim`]): a factor on the brightness.
    dim: f32,
    /// How fast the layers' animations run (see [`Engine::set_time_scale`]).
    time_scale: f32,
    /// Device ids in engine order, for effects that address devices by id.
    device_ids: Vec<String>,
    /// Bumped by every [`Engine::set_devices`].
    layout_gen: u64,
    /// Bumped with every other scene set (see [`Engine::scene_gen`]).
    scene_gen: u32,
    /// The latest screen picture for screen-ambience layers.
    screen: Option<Arc<ScreenFrame>>,
    /// A game runs (see [`Engine::set_in_game`]).
    in_game: bool,
    /// What [`Engine::screen_request`] returns; it depends on the scene and the
    /// devices, and the render loop asks every frame.
    screen_request: Option<crate::screen::ScreenTarget>,
    /// Highlights by device id (identify, LED walk, strip check).
    highlights: Vec<(String, Highlight)>,
    /// The lighting of the game in charge, and where each LED takes it from.
    chroma: ChromaLayer,
    /// Output curves by device id; devices not listed have the default.
    curves: Vec<(String, OutputCurve)>,
    /// Each device's output curve, in engine order.
    device_curves: Vec<OutputCurve>,
    /// What [`Engine::bound_signals`] returns.
    bound_signals: Vec<String>,
    /// The linked lighting over a grid covering the canvas, while someone watches
    /// it (see [`Engine::render_grid`]).
    grid: Option<CanvasGrid>,
    /// [`Engine::render_grid`] draws the layers that copy the screen black (see
    /// [`Engine::render_grid_in_without_screen`]).
    grid_without_screen: bool,
    /// Called after every change from outside (see [`Engine::on_change`]).
    on_change: Option<Box<dyn Fn() + Send + Sync>>,
    /// Counts those changes (see [`Engine::revision`]).
    revision: u64,
}

impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}

impl Engine {
    pub fn new() -> Self {
        Self {
            devices: Vec::new(),
            ranges: Vec::new(),
            leds: Vec::new(),
            local_leds: Vec::new(),
            round_leds: None,
            round_local_leds: None,
            led_parts: Vec::new(),
            scene: SceneSpec::default(),
            cover: None,
            accent: None,
            album: Arc::default(),
            drawn: None,
            rt: SceneRuntime::default(),
            fade: None,
            reactions: ReactionRuntime::new(),
            effects: GameEffects::default(),
            canvas: Vec::new(),
            prev: Vec::new(),
            steady: false,
            crowded: false,
            frame: 0,
            elapsed: 0.0,
            scratch: Vec::new(),
            master_brightness: 1.0,
            dim: 1.0,
            time_scale: 1.0,
            device_ids: Vec::new(),
            layout_gen: 0,
            scene_gen: 0,
            screen: None,
            in_game: false,
            screen_request: None,
            highlights: Vec::new(),
            chroma: ChromaLayer::default(),
            curves: Vec::new(),
            device_curves: Vec::new(),
            bound_signals: Vec::new(),
            grid: None,
            grid_without_screen: false,
            on_change: None,
            revision: 0,
        }
    }

    /// Calls `f` after every change from outside that alters what the engine draws
    /// or sends (the scene, the accent, the devices, the master brightness and dimming,
    /// highlights, output curves), so a render loop resting while nothing moves (see
    /// [`Engine::is_settled`]) can wake up. `f` runs while the engine is borrowed
    /// for the change: it should only signal, not wait.
    pub fn on_change(&mut self, f: impl Fn() + Send + Sync + 'static) {
        self.on_change = Some(Box::new(f));
    }

    fn changed(&mut self) {
        self.revision = self.revision.wrapping_add(1);
        if let Some(f) = &self.on_change {
            f();
        }
    }

    /// Changes with every change from outside that [`Engine::on_change`] announces,
    /// so a caller can tell whether what it worked out from the scene still holds.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Seconds the animations have moved on by since the engine was made: every
    /// [`Engine::render`]'s `dt`, added up. Loops' cycles count from it (see
    /// [`DeviceCycle::offset`]).
    pub fn elapsed(&self) -> f64 {
        self.elapsed
    }

    /// Replaces the device list and recomputes every LED position, on the canvas and
    /// in each device's own space.
    pub fn set_devices(&mut self, devices: Vec<EngineDevice>) {
        self.leds.clear();
        self.local_leds.clear();
        self.led_parts.clear();
        self.ranges.clear();
        // With ring parts: the LEDs as effects that go round a zone see them, the
        // ring parts' LEDs counted round their ring.
        let (mut round, mut round_local) = (Vec::new(), Vec::new());
        let mut rings = false;
        for (i, d) in devices.iter().enumerate() {
            let start = self.leds.len();
            let (points, parts) = place_device(i as u16, &d.zones, &d.placement, &d.parts);
            let local = device_space_points(i as u16, &d.zones);
            match (round_rings(&points, &d.zones, &d.parts), round_rings(&local, &d.zones, &d.parts)) {
                (Some(r), Some(l)) => {
                    rings = true;
                    round.extend(r);
                    round_local.extend(l);
                }
                _ => {
                    round.extend_from_slice(&points);
                    round_local.extend_from_slice(&local);
                }
            }
            self.leds.extend(points);
            self.led_parts.extend(parts);
            self.local_leds.extend(local);
            self.ranges.push(start..self.leds.len());
        }
        (self.round_leds, self.round_local_leds) = if rings { (Some(round), Some(round_local)) } else { (None, None) };
        self.device_ids = devices.iter().map(|d| d.id.clone()).collect();
        self.layout_gen = self.layout_gen.wrapping_add(1);
        let targets: Vec<ChromaTarget<'_>> = devices
            .iter()
            .zip(&self.ranges)
            .map(|(d, range)| ChromaTarget {
                kind: d.kind,
                zones: &d.zones,
                enabled: d.reactions,
                leds: &self.local_leds[range.clone()],
            })
            .collect();
        self.chroma.map = chroma_map(&targets);
        self.devices = devices;
        self.canvas = vec![Color::BLACK; self.leds.len()];
        self.prev = vec![Color::BLACK; self.leds.len()];
        self.steady = false;
        self.scratch = vec![Color::TRANSPARENT; self.leds.len()];
        self.resolve_curves();
        self.resolve();
        self.changed();
    }

    /// Recomputes what depends on both the devices and the scene: the masks of the
    /// layers and reactions (of a scene fading out too), which device each device
    /// scene draws on, and the screen request.
    fn resolve(&mut self) {
        let lights = Lights {
            devices: &self.devices,
            ranges: &self.ranges,
            leds: &self.leds,
            local_leds: &self.local_leds,
            round_leds: self.round_leds.as_deref(),
            round_local_leds: self.round_local_leds.as_deref(),
            device_ids: &self.device_ids,
        };
        resolve_scene(&mut self.rt, &lights);
        let n = self.leds.len();
        let mut drop_fade = false;
        if let Some(fade) = &mut self.fade {
            match &mut fade.from {
                Outgoing::Scene { rt, canvas } => {
                    resolve_scene(rt, &lights);
                    canvas.resize(n, Color::BLACK);
                }
                // A picture of other LEDs can't be blended with these.
                Outgoing::Still(picture, _) => drop_fade = picture.len() != n,
            }
            fade.shown.resize(n, Color::BLACK);
        }
        if drop_fade {
            self.fade = None;
        }
        self.resolve_game_effects();
        let ids = &self.device_ids;
        self.screen_request = self
            .drawn_scene()
            .screen_request_for(|id| ids.iter().any(|x| x == id));
    }

    /// Recomputes where the reactions and the game effects draw: not on devices that
    /// take none, and for animations each LED's place in their pictures.
    fn resolve_game_effects(&mut self) {
        let n = self.leds.len();
        // LEDs of devices that take no reactions.
        let mut quiet: Option<Vec<bool>> = None;
        for (d, range) in self.devices.iter().zip(&self.ranges) {
            if !d.reactions {
                quiet.get_or_insert_with(|| vec![false; n])[range.clone()].fill(true);
            }
        }
        // Where the animations draw, worked out only when there are some.
        let animated = (self.reactions.wants_lights() || self.effects.wants_lights())
            .then(|| animated::animation_lights(&self.devices, &self.ranges, &self.leds, &self.local_leds));
        let lights = animated.as_deref().map(crate::animation::Lights::new);
        self.reactions.resolve_masks(&self.leds, &self.device_ids, quiet.as_deref(), lights.as_ref());
        self.effects.resolve(lights.as_ref(), quiet.as_deref());
    }

    /// Plays `animation` once at `now` (seconds, as for [`Engine::render`]) on every
    /// device that takes game effects, over the scene's game effects: a trial from
    /// the editor, in place of the one before.
    pub fn try_animation(&mut self, animation: crate::animation::Animation, now: f64) -> Result<(), String> {
        animation.validate()?;
        self.effects.try_animation(animation, now);
        self.resolve_game_effects();
        self.changed();
        Ok(())
    }

    /// Whether `effect` is what a trial shows now: to show it with another value there is
    /// nothing to work out.
    pub fn tries(&self, effect: &crate::game_effects::GameEffect) -> bool {
        self.effects.tries(effect)
    }

    /// Shows game effect `effect` from `now` as if its value were `value` (see
    /// [`GameEffects::try_effect`]): for [`crate::game_effects::TRIAL_S`] after the
    /// last call.
    pub fn try_game_effect(&mut self, effect: crate::game_effects::GameEffect, value: f32, now: f64) -> Result<(), String> {
        effect.validate()?;
        if !value.is_finite() {
            return Err("the value must be a number".into());
        }
        if self.effects.try_effect(effect, value, now) {
            self.resolve_game_effects();
        }
        self.changed();
        Ok(())
    }

    /// Ends a trial; what it shows fades out.
    pub fn stop_trial(&mut self, now: f64) {
        self.effects.stop_trial(now);
        self.changed();
    }

    pub fn devices(&self) -> &[EngineDevice] {
        &self.devices
    }

    pub fn leds(&self) -> &[LedPoint] {
        &self.leds
    }

    /// Every LED in its device's own space (see [`device_space_points`]), in the same
    /// order as [`Engine::leds`]. Device scenes render with these positions.
    pub fn local_leds(&self) -> &[LedPoint] {
        &self.local_leds
    }

    /// For each LED (as in [`Engine::leds`]), the index into its device's `parts` of
    /// the part that holds it; `None` when it is in the device rectangle.
    pub fn led_parts(&self) -> &[Option<u16>] {
        &self.led_parts
    }

    /// Canvas indices of a device's LEDs.
    pub fn led_range(&self, device: usize) -> Option<Range<usize>> {
        self.ranges.get(device).cloned()
    }

    /// The scene set (a profile's): with a cover (see [`Engine::set_cover`]) its
    /// linked layers aren't what draws.
    pub fn scene(&self) -> &SceneSpec {
        &self.scene
    }

    /// Goes up whenever another scene is set: pages that show it look again then.
    pub fn scene_gen(&self) -> u32 {
        self.scene_gen
    }

    /// The scene as it draws: [`Engine::scene`], its linked layers replaced by the
    /// cover's while there is one, devices and groups with their lights off without
    /// layers, layers in the song's colours in those, and layers in the accent colour
    /// in its shades.
    pub fn drawn_scene(&self) -> &SceneSpec {
        self.drawn.as_ref().unwrap_or(&self.scene)
    }

    /// The layers drawn instead of the scene's linked layers, if any, as they were
    /// given.
    pub fn cover(&self) -> Option<&[LayerSpec]> {
        self.cover.as_deref()
    }

    /// `scene` as it draws with the cover, the lights that are off, the song and the
    /// accent there are; `None`: as it is.
    fn as_drawn(&self, scene: &SceneSpec) -> Option<SceneSpec> {
        let mut drawn = self.cover.as_ref().map(|layers| cover_scene(layers.clone(), scene));
        if drawn.as_ref().unwrap_or(scene).has_lights_off() {
            drawn.get_or_insert_with(|| scene.clone()).put_lights_off();
        }
        if !self.album.is_empty() && drawn.as_ref().unwrap_or(scene).uses_album() {
            drawn.get_or_insert_with(|| scene.clone()).put_album(&self.album);
        }
        if let Some(accent) = self.accent
            && drawn.as_ref().unwrap_or(scene).uses_accent()
        {
            drawn.get_or_insert_with(|| scene.clone()).put_accent(accent);
        }
        drawn
    }

    /// Checks `scene` and builds what of it draws, which comes with it
    /// ([`Engine::as_drawn`]).
    fn prepare(&self, scene: &SceneSpec) -> Result<(SceneRuntime, Option<SceneSpec>), String> {
        scene.validate()?;
        let drawn = self.as_drawn(scene);
        if let Some(drawn) = &drawn {
            drawn.validate()?;
            // What a cover or the accent stands in for has to build too: it shows
            // once they are gone.
            SceneRuntime::build(scene)?;
        }
        Ok((SceneRuntime::build(drawn.as_ref().unwrap_or(scene))?, drawn))
    }

    /// The colour of layers in the accent colour (see [`Engine::set_accent`]).
    pub fn accent(&self) -> Option<Rgb> {
        self.accent
    }

    /// Sets the accent colour: layers with their `accent` on draw their effect in
    /// its shades (`None`: in the colours stored in them), and a device that only
    /// takes lighting that stands still can fall back on it ([`Engine::one_colour`]).
    /// At once, as an edit of the scene: running effects carry on. The scene
    /// ([`Engine::scene`]) and the cover stay as they were given.
    pub fn set_accent(&mut self, accent: Option<Rgb>) {
        if accent == self.accent {
            return;
        }
        self.accent = accent;
        if !self.drawn_scene().uses_accent() {
            self.changed();
            return;
        }
        // The scene was built when it was set and an accent only changes its
        // colours, so this doesn't fail; if it did, the old colours would stay.
        let _ = self.set_scene(self.scene.clone());
    }

    /// Sets the colours of the song playing, from its cover (empty: none): layers with
    /// their `album` on draw their effect in them, crossfading over `fade` from what
    /// shows. The scene ([`Engine::scene`]) stays as it was given.
    pub fn set_album(&mut self, colours: &Arc<[Rgb]>, fade: Duration) {
        if *colours == self.album {
            return;
        }
        self.album = Arc::clone(colours);
        if !self.scene.uses_album() && !self.cover.as_ref().is_some_and(any_in_album) {
            return;
        }
        let scene = self.scene.clone();
        // As in `set_accent`, only colours change: this doesn't fail.
        let _ = if fade.is_zero() || self.leds.is_empty() || self.frame == 0 {
            self.set_scene(scene)
        } else {
            self.switch_faded(scene, fade)
        };
    }

    /// The colours of the song playing (see [`Engine::set_album`]).
    pub fn album(&self) -> &Arc<[Rgb]> {
        &self.album
    }

    /// Whether the accent colour shows anywhere: a layer of the scene or the cover
    /// draws in it, or there is a device that may show it by itself (it only takes
    /// still colours).
    pub fn wants_accent(&self) -> bool {
        self.scene.uses_accent()
            || self.cover.as_ref().is_some_and(any_in_accent)
            || self.devices.iter().any(|d| d.output.still().is_some())
    }

    /// Draws `layers` instead of the scene's lighting (`None`: the scene's own
    /// again), crossfading over `fade` as a profile switch does: a quick look over
    /// every device, also those with their own or a group's effects, that changes
    /// nothing of the scene. Reactions, the brightness and everything else stay
    /// the scene's; [`Engine::scene`] stays the scene set, and edits to it
    /// ([`Engine::set_scene`]) keep the cover. Layers that don't build are refused
    /// and what draws stays as it was.
    pub fn set_cover(&mut self, layers: Option<Vec<LayerSpec>>, fade: Duration) -> Result<(), String> {
        if self.cover == layers {
            return Ok(());
        }
        let previous = std::mem::replace(&mut self.cover, layers);
        let scene = self.scene.clone();
        let result = if fade.is_zero() || self.leds.is_empty() || self.frame == 0 {
            self.set_scene(scene)
        } else {
            self.switch_faded(scene, fade)
        };
        if result.is_err() {
            self.cover = previous;
        }
        result
    }

    /// Replaces the scene, at once: for edits. Everything is checked and built
    /// first: if any number isn't finite (see [`SceneSpec::validate`]) or any layer
    /// (linked, of a device scene or of a group) fails to build, the old scene keeps
    /// running, and the error names the layer (and its device or group).
    ///
    /// Layers that are still there keep their running state (see [`carry_over`]):
    /// dragging a layer's speed or colour slider doesn't restart its animation, and
    /// adding, removing or reordering layers leaves the others running.
    ///
    /// A cover (see [`Engine::set_cover`]) stays over the new scene's linked layers.
    pub fn set_scene(&mut self, scene: SceneSpec) -> Result<(), String> {
        let (mut rt, drawn) = self.prepare(&scene)?;
        rt.resume_from(std::mem::take(&mut self.rt));
        self.rt = rt;
        self.adopt(scene, drawn);
        Ok(())
    }

    /// Replaces the scene like [`Engine::set_scene`], but crossfades from what the
    /// LEDs show now to the new scene over `fade`: for switching profiles. The
    /// previous scene keeps running until it has faded out; the new one starts
    /// afresh. A switch during a fade fades out from what shows at that moment.
    /// A zero `fade`, nothing shown yet (no LEDs, no frame rendered), or a scene
    /// equal to the running one switches as [`Engine::set_scene`] does.
    ///
    /// A switch ends a cover (see [`Engine::set_cover`]): the new scene shows as
    /// it is.
    pub fn set_scene_faded(&mut self, scene: SceneSpec, fade: Duration) -> Result<(), String> {
        let cover = self.cover.take();
        let result = if fade.is_zero() || self.leds.is_empty() || self.frame == 0 || (scene == self.scene && cover.is_none()) {
            self.set_scene(scene)
        } else {
            self.switch_faded(scene, fade)
        };
        if result.is_err() {
            self.cover = cover;
        }
        result
    }

    /// [`Engine::set_scene_faded`] once it is clear there is something to fade.
    fn switch_faded(&mut self, scene: SceneSpec, fade: Duration) -> Result<(), String> {
        let (rt, drawn) = self.prepare(&scene)?;
        let screen = self.fade.as_ref().and_then(|_| self.screen_leds());
        let previous = std::mem::replace(&mut self.rt, rt);
        let n = self.leds.len();
        let from = match self.fade.take() {
            None => Outgoing::Scene {
                rt: previous,
                canvas: vec![Color::BLACK; n],
            },
            // Not drawn yet: the scene before it still shows, and keeps fading out.
            Some(f) if f.elapsed <= 0.0 => f.from,
            Some(f) => Outgoing::Still(f.shown, screen),
        };
        self.fade = Some(Fade {
            from,
            elapsed: 0.0,
            duration: fade.as_secs_f32(),
            shown: vec![Color::BLACK; n],
        });
        self.adopt(scene, drawn);
        Ok(())
    }

    /// The rest of a scene change, once its layers are built (see [`Engine::prepare`]).
    fn adopt(&mut self, scene: SceneSpec, drawn: Option<SceneSpec>) {
        self.reactions.set_rules(scene.reactions.clone());
        self.effects.set_effects(scene.game_effects.clone());
        if scene != self.scene {
            self.scene_gen = self.scene_gen.wrapping_add(1);
            self.scene = scene;
        }
        self.drawn = drawn;
        self.bound_signals = bound_signals(self.drawn_scene());
        if let Some(grid) = &mut self.grid {
            grid.rebuild(&self.drawn.as_ref().unwrap_or(&self.scene).layers);
        }
        self.resolve();
        self.changed();
    }

    /// Whether a profile switch is still fading.
    pub fn is_fading(&self) -> bool {
        self.fade.is_some()
    }

    pub fn set_master_brightness(&mut self, b: f32) {
        let b = b.clamp(0.0, 1.0);
        if b != self.master_brightness {
            self.master_brightness = b;
            self.changed();
        }
    }

    pub fn master_brightness(&self) -> f32 {
        self.master_brightness
    }

    /// Dims the lighting to `k` of its brightness (1: as set, 0: dark) without
    /// touching the brightness setting: for a screen that is off or a locked PC.
    /// It scales the light as the master brightness does, before each device's
    /// output curve, so devices with different curves dim alike and dim colours
    /// keep their hue.
    pub fn set_dim(&mut self, k: f32) {
        let k = if k.is_finite() { k.clamp(0.0, 1.0) } else { 1.0 };
        if k != self.dim {
            self.dim = k;
            self.changed();
        }
    }

    pub fn dim(&self) -> f32 {
        self.dim
    }

    /// Runs the layers' animations at `k` of their speed: 1 as set, 0.25 in slow
    /// motion, 0 paused (the lighting editor's Pause, to judge an effect). Only the
    /// layers: reactions, highlights and a profile switch's fade keep their time.
    /// It isn't saved; the service sets it back to 1 (see the daemon's
    /// `/api/scene/clock`).
    pub fn set_time_scale(&mut self, k: f32) {
        let k = if k.is_finite() { k.clamp(0.0, 1.0) } else { 1.0 };
        if k != self.time_scale {
            self.time_scale = k;
            self.changed();
        }
    }

    pub fn time_scale(&self) -> f32 {
        self.time_scale
    }

    /// Whether every device gets black whatever the scene draws: the master
    /// brightness or the dimming is at zero, and no device is being identified
    /// (an identified device shows at full brightness, see
    /// [`Engine::set_highlight`]).
    pub fn is_dark(&self) -> bool {
        self.master_brightness * self.dim <= 0.0 && self.highlights.is_empty()
    }

    /// How many frames [`Engine::render`] has drawn.
    pub fn frames(&self) -> u64 {
        self.frame
    }

    /// Feeds an event to the game effects and the reactions; returns how many it
    /// started.
    pub fn push_event(&mut self, ev: &Event, now: f64) -> usize {
        self.effects.event(ev, now).len() + self.reactions.trigger(ev, now)
    }

    /// Like [`Engine::push_event`], describing each reaction and naming each game
    /// effect it started (for the game log).
    pub fn push_event_described(&mut self, ev: &Event, now: f64) -> Vec<String> {
        let effects: Vec<String> = self.effects.event(ev, now).iter().map(|name| format!("game effect {name:?}")).collect();
        let mut started = self.reactions.trigger_described(ev, now);
        started.extend(effects);
        started
    }

    pub fn active_reactions(&self) -> usize {
        self.reactions.active_count()
    }

    /// Hands screen-ambience layers the latest screen picture. Call it before every
    /// [`Engine::render`] with the capture's current frame, and with `None` while there
    /// is none (capture idle, lost or unsupported): the effect then holds its last
    /// colours and fades out slowly instead of flashing to black.
    pub fn set_screen_frame(&mut self, frame: Option<Arc<ScreenFrame>>) {
        self.screen = frame;
    }

    pub fn screen_frame(&self) -> Option<&Arc<ScreenFrame>> {
        self.screen.as_ref()
    }

    /// Says whether a game runs. In a game a black picture is the game's own (a
    /// loading screen, a fade to black), so screen-ambience layers follow it at
    /// once; otherwise they take it for protected video and hold, then fade.
    pub fn set_in_game(&mut self, in_game: bool) {
        self.in_game = in_game;
    }

    /// The monitor the active scene needs captured, or `None` when no enabled layer
    /// uses screen ambience (capture should then stop). See [`SceneSpec::screen_request`];
    /// device scenes count only while their device is connected.
    pub fn screen_request(&self) -> Option<&crate::screen::ScreenTarget> {
        self.screen_request.as_ref()
    }

    /// Hands the engine the lighting of the game in charge (`None`, or a
    /// frame that lights nothing, when none is). Call it before every
    /// [`Engine::render`]; the engine fades between the scene and the app's lighting.
    pub fn set_chroma(&mut self, frame: Option<Arc<ChromaFrame>>) {
        self.chroma.set_frame(frame);
    }

    /// The Chroma lighting being shown, if an app is in charge.
    pub fn chroma_frame(&self) -> Option<&Arc<ChromaFrame>> {
        self.chroma.frame()
    }

    /// Changes whenever the LED layout is rebuilt.
    pub fn layout_gen(&self) -> u64 {
        self.layout_gen
    }

    /// Renders one frame at time `now` (seconds), `dt` seconds after the previous one.
    pub fn render(&mut self, now: f64, dt: f32, signals: &SignalBus) {
        self.frame = self.frame.wrapping_add(1);
        // The layers' time, slowed or stopped (see `set_time_scale`).
        let layer_dt = dt * self.time_scale;
        self.elapsed += f64::from(layer_dt);
        // The frame before stays, to tell whether this one changed.
        std::mem::swap(&mut self.canvas, &mut self.prev);
        self.canvas.fill(Color::BLACK);
        let ctx = RenderContext {
            time: now,
            dt: layer_dt,
            signals,
            leds: &self.leds,
            device_ids: &self.device_ids,
            layout_gen: self.layout_gen,
            screen: self.screen.as_deref(),
            in_game: self.in_game,
            mask: None,
            shown: None,
            hold_clock: false,
            aspect: 1.0,
        };
        let lights = Lights {
            devices: &self.devices,
            ranges: &self.ranges,
            leds: &self.leds,
            local_leds: &self.local_leds,
            round_leds: self.round_leds.as_deref(),
            round_local_leds: self.round_local_leds.as_deref(),
            device_ids: &self.device_ids,
        };
        draw_scene(&mut self.rt, &ctx, &lights, &mut self.scratch, &mut self.canvas);
        if let Some(fade) = &mut self.fade {
            fade.elapsed += dt.max(0.0);
            if let Outgoing::Scene { rt, canvas } = &mut fade.from {
                canvas.fill(Color::BLACK);
                draw_scene(rt, &ctx, &lights, &mut self.scratch, canvas);
            }
            let (Outgoing::Scene { canvas: from, .. } | Outgoing::Still(from, _)) = &fade.from;
            // In linear light, like two lights dimming across.
            let k = smoothstep(fade.elapsed / fade.duration.max(1e-3));
            for (dst, src) in self.canvas.iter_mut().zip(from) {
                *dst = src.lerp(*dst, k);
            }
            fade.shown.clone_from(&self.canvas);
            if fade.elapsed >= fade.duration {
                self.fade = None;
            }
        }
        // What a game lights itself goes over the game effects and reactions drawn
        // beneath it; the others go over it, the reactions over the game effects.
        self.effects.update(now, signals);
        self.reactions.update(now, signals);
        let mut room = crate::animation::Room::of(self.effects.loads(now).chain(self.reactions.loads(now)));
        self.crowded = room.is_short();
        self.effects.draw(now, &mut self.canvas, true, &mut room);
        self.reactions.draw(now, &self.leds, &mut self.canvas, true, &mut room);
        self.chroma.draw(dt, &mut self.canvas);
        self.effects.draw(now, &mut self.canvas, false, &mut room);
        self.reactions.draw(now, &self.leds, &mut self.canvas, false, &mut room);
        self.draw_highlights(now);
        self.steady = self.canvas == self.prev;
    }

    /// Whether the last frame had more game effects and reactions than one picture has
    /// room for, so that some were left out or drawn with less of a trail (see
    /// [`crate::animation::Room`]).
    pub fn is_crowded(&self) -> bool {
        self.crowded
    }

    /// Whether the next frame would be the same as the last one as long as nothing
    /// changes from outside (the scene, the devices, settings, highlights, events,
    /// Chroma lighting, the values of [`Engine::bound_signals`]), so a render loop
    /// can rest until something does:
    /// - no layer that draws moves by itself (see [`Effect::is_static`]);
    /// - every smoothed parameter has arrived at its signal's value (see
    ///   [`Effect::glides`]);
    /// - no profile switch is fading, no highlight is running, no Chroma app lights
    ///   the devices and no reaction runs, but for held animations that stand still
    ///   (see [`Engine::held_states`]);
    /// - no device dithers (its values change every frame);
    /// - the last frame equalled the one before it, so what changed from outside is
    ///   drawn.
    ///
    /// Without LEDs there is nothing to show.
    pub fn is_settled(&self) -> bool {
        if self.leds.is_empty() {
            return true;
        }
        self.steady
            && self.fade.is_none()
            && !self.reactions.moves()
            && !self.effects.moves()
            && self.highlights.is_empty()
            && self.chroma.frame().is_none()
            && !self.devices.iter().zip(&self.device_curves).any(|(d, c)| c.dither && d.output.still().is_none())
            && (!self.rt.moves() || self.time_scale == 0.0)
    }

    /// The signals the scene's parameters are bound to. A render loop resting while
    /// the engine [is settled](Engine::is_settled) watches these.
    pub fn bound_signals(&self) -> &[String] {
        &self.bound_signals
    }

    /// The states that reactions playing now hold for (see
    /// [`crate::reactions::ReactionRule::hold`]): a render loop resting while one shows a still
    /// picture wakes when [`SignalBus::holds`] changes for any of them.
    pub fn held_states(&self) -> impl Iterator<Item = &str> {
        self.reactions.holding()
    }

    /// Whether something is drawn beneath what a game lights itself (a reaction with
    /// [`crate::reactions::ReactionRule::under`]): that lighting must then leave the lights it
    /// has nothing for as they are, rather than dark.
    pub fn draws_under(&self) -> bool {
        self.reactions.any_under() || self.effects.any_under()
    }

    /// Overrides device `id`'s output with `highlight` (replacing any earlier one),
    /// or ends its highlight (`None`). The device shows it at full brightness,
    /// whatever its own brightness, the master brightness and the dimming. Works for devices not yet in the engine too:
    /// it applies once they are, until it ends.
    pub fn set_highlight(&mut self, id: &str, highlight: Option<Highlight>) {
        self.highlights.retain(|(d, _)| d != id);
        if let Some(h) = highlight {
            self.highlights.push((id.to_string(), h));
        }
        self.changed();
    }

    /// The running highlight of device `id`.
    pub fn highlight(&self, id: &str) -> Option<&Highlight> {
        self.highlights.iter().find(|(d, _)| d == id).map(|(_, h)| h)
    }

    /// Draws the highlights that haven't ended at `now` over their devices' LEDs
    /// and forgets the others.
    fn draw_highlights(&mut self, now: f64) {
        self.highlights.retain(|(_, h)| h.until > now);
        for (id, h) in &self.highlights {
            let Some(range) = self
                .device_ids
                .iter()
                .position(|d| d == id)
                .and_then(|i| self.ranges.get(i).cloned())
            else {
                continue;
            };
            let leds = &mut self.canvas[range];
            leds.fill(Color::from_rgb8(h.fill));
            for r in &h.ranges {
                let end = r.start.saturating_add(r.count).min(leds.len());
                if r.start < end {
                    leds[r.start..end].fill(Color::from_rgb8(r.color));
                }
            }
        }
    }

    /// Sets how device `id`'s 8-bit values are made from the light (see
    /// [`OutputCurve`]). Kept by id, so it applies to a device that joins later too.
    pub fn set_output_curve(&mut self, id: &str, curve: OutputCurve) {
        if self.output_curve(id) == curve {
            return;
        }
        self.curves.retain(|(d, _)| d != id);
        if !curve.is_default() {
            self.curves.push((id.to_string(), curve));
        }
        self.resolve_curves();
        self.changed();
    }

    /// Replaces every device's output curve; devices not listed get the default.
    pub fn set_output_curves(&mut self, curves: impl IntoIterator<Item = (String, OutputCurve)>) {
        let mut next: Vec<(String, OutputCurve)> = curves.into_iter().filter(|(_, c)| !c.is_default()).collect();
        next.sort_by(|a, b| a.0.cmp(&b.0));
        next.dedup_by(|a, b| a.0 == b.0);
        let mut before = std::mem::replace(&mut self.curves, next);
        before.sort_by(|a, b| a.0.cmp(&b.0));
        self.resolve_curves();
        if before != self.curves {
            self.changed();
        }
    }

    /// Device `id`'s output curve.
    pub fn output_curve(&self, id: &str) -> OutputCurve {
        self.curves.iter().find(|(d, _)| d == id).map_or_else(OutputCurve::default, |(_, c)| *c)
    }

    fn resolve_curves(&mut self) {
        let curves: Vec<OutputCurve> = self.device_ids.iter().map(|id| self.output_curve(id)).collect();
        self.device_curves = curves;
    }

    /// The rendered canvas in linear light.
    pub fn canvas(&self) -> &[Color] {
        &self.canvas
    }

    /// Final 8-bit colours for one device, with calibration, master brightness, its
    /// output curve and zone averaging applied. `out` is cleared first.
    pub fn device_frame(&self, device: usize, out: &mut Vec<Rgb>) {
        self.encode_device(&self.canvas, self.frame, device, out, None);
    }

    /// [`Engine::device_frame`], and for a device that dithers its values before
    /// they are rounded, in 8.8 fixed point (`fine`, cleared first, left empty for
    /// one that doesn't): a device slower than the render loop mixes two frames of
    /// those and dithers once as it writes (`candela_core::output::dither`), so the
    /// mix of two dithered frames can't lift dim colours.
    pub fn device_frame_fine(&self, device: usize, out: &mut Vec<Rgb>, fine: &mut Vec<[u16; 3]>) {
        fine.clear();
        self.encode_device(&self.canvas, self.frame, device, out, Some(fine));
    }

    /// [`Engine::device_frame`] of a canvas drawn elsewhere, as frame number `frame`
    /// (for dithering); with `fine`, also its values before rounding if it dithers.
    fn encode_device(
        &self,
        canvas: &[Color],
        frame: u64,
        device: usize,
        out: &mut Vec<Rgb>,
        fine: Option<&mut Vec<[u16; 3]>>,
    ) {
        out.clear();
        let (Some(d), Some(range)) = (self.devices.get(device), self.ranges.get(device)) else {
            return;
        };
        let k = self.light_of(d);
        let [br, bg, bb] = d.calibration.balance.map(|v| v.clamp(0.0, 1.0));
        let mut curve = self.device_curves.get(device).copied().unwrap_or_default();
        // Dithering changes the values with every frame, and such a device only gets
        // a frame that stands still.
        curve.dither &= d.output.still().is_none();
        let encoder = Encoder::new(curve, frame);
        let correct = |led: usize, c: Color| encoder.rgb(led, [c.r * k * br, c.g * k * bg, c.b * k * bb]);
        let Some(colors) = canvas.get(range.clone()) else {
            return;
        };
        if let Some(fine) = fine.filter(|_| encoder.dithers()) {
            match d.output {
                OutputMode::ZoneColors { .. } => {
                    let mut start = 0;
                    for z in &d.zones {
                        let end = (start + z.led_count).min(colors.len());
                        let n = (end - start).max(1) as f32;
                        let sum = colors[start..end].iter().fold([0.0; 3], |a, c| [a[0] + c.r, a[1] + c.g, a[2] + c.b]);
                        let avg = encoder.fine([sum[0] / n * k * br, sum[1] / n * k * bg, sum[2] / n * k * bb]);
                        fine.extend(std::iter::repeat_n(avg, z.led_count));
                        start = end;
                    }
                }
                _ => fine.extend(colors.iter().map(|c| encoder.fine([c.r * k * br, c.g * k * bg, c.b * k * bb]))),
            }
        }
        match d.output {
            OutputMode::ZoneColors { .. } => {
                let mut start = 0;
                for (zone, z) in d.zones.iter().enumerate() {
                    let end = (start + z.led_count).min(colors.len());
                    let leds = &colors[start..end];
                    let n = leds.len().max(1) as f32;
                    let sum = leds.iter().fold(Color::BLACK, |a, c| {
                        Color::rgb(a.r + c.r, a.g + c.g, a.b + c.b)
                    });
                    let avg = correct(zone, Color::rgb(sum.r / n, sum.g / n, sum.b / n));
                    out.extend(std::iter::repeat_n(avg, z.led_count));
                    start = end;
                }
            }
            _ => out.extend(colors.iter().enumerate().map(|(i, &c)| correct(i, c))),
        }
    }

    /// How much of its light a device shows. Brightness is perceptual: scaling linear
    /// light by srgb_to_linear(k) scales the encoded value by roughly k. The session's
    /// dimming is part of it. A device being identified shows at full brightness
    /// whatever the brightness settings and the dimming say, so it can be found even
    /// with the lights turned down or off.
    fn light_of(&self, d: &EngineDevice) -> f32 {
        if self.highlights.iter().any(|(id, _)| *id == d.id) {
            1.0
        } else {
            srgb_to_linear(d.calibration.brightness.clamp(0.0, 1.0) * self.master_brightness * self.dim)
        }
    }

    /// The whole canvas as 8-bit colours without per-device calibration, for previews.
    pub fn preview(&self) -> Vec<Rgb> {
        self.canvas.iter().map(|c| c.to_rgb8()).collect()
    }

    /// Draws the linked lighting at time `now` over a `cols` × `rows` grid of points
    /// covering `view` (left, top, right, bottom of a part of the canvas, 0..=1;
    /// the points are the cell centres, row by row from the top left), as LEDs at
    /// those places would show it: every linked layer with its blending and bound
    /// parameters, and the reactions that light every device. Device and group
    /// scenes, Chroma lighting, highlights and a profile switch's fade are left
    /// out, and so are layers and reactions limited to some devices. Returns the
    /// grid in linear light, `cols * rows` colours.
    ///
    /// The grid runs layers of its own (see [`CanvasGrid`]): it changes nothing of
    /// what the devices get, and costs nothing until first asked for.
    /// [`Engine::drop_grid`] frees it when nobody watches.
    pub fn render_grid(&mut self, view: [f32; 4], cols: usize, rows: usize, now: f64, signals: &SignalBus) -> &[Color] {
        let (cols, rows) = (cols.clamp(1, 1024), rows.clamp(1, 1024));
        let view = clean_view(view);
        let without_screen = self.grid_without_screen;
        let layers = &self.drawn.as_ref().unwrap_or(&self.scene).layers;
        let grid = self.grid.get_or_insert_with(|| CanvasGrid::new(layers));
        if grid.cols != cols || grid.rows != rows || grid.view != view {
            grid.place(cols, rows, view);
        }
        let dt = grid.last.map_or(0.0, |last| (now - last).clamp(0.0, 0.25) as f32);
        grid.last = Some(now);
        grid.canvas.fill(Color::BLACK);
        // The moment the LEDs show: each layer's animation where the running one's
        // is (both are built from the same layers, in the same order).
        for (mine, theirs) in grid.layers.iter_mut().zip(&self.rt.layers) {
            if let (true, Some(clock)) = (mine.spec == theirs.spec, theirs.effect.clock()) {
                mine.effect.set_clock(clock);
            }
        }
        let ctx = RenderContext {
            time: now,
            dt,
            signals,
            leds: &grid.points,
            device_ids: &[],
            layout_gen: grid.gen_,
            screen: self.screen.as_deref(),
            in_game: self.in_game,
            mask: None,
            shown: None,
            hold_clock: true,
            aspect: 1.0,
        };
        for layer in &mut grid.layers {
            if without_screen && layer.copies_screen() {
                views::draw_black(layer, &ctx, &mut grid.canvas);
            } else {
                draw_layer(layer, &ctx, None, &mut grid.scratch, &mut grid.canvas);
            }
        }
        self.effects.draw_grid(now, &grid.points, grid.gen_, &mut grid.canvas);
        self.reactions.render_unfiltered(now, &grid.points, &mut grid.canvas);
        &grid.canvas
    }

    /// Whether the picture of [`Engine::render_grid`] moves by itself: a layer it
    /// draws animates or a reaction runs. Unlike [`Engine::is_settled`] this holds
    /// without LEDs too.
    pub fn grid_animates(&self) -> bool {
        self.grid.as_ref().is_some_and(|g| g.layers.iter().any(LayerRuntime::moves))
            || (self.grid.is_some() && (self.reactions.moves() || self.effects.moves()))
    }

    /// Frees what [`Engine::render_grid`] keeps, once nobody watches the picture.
    pub fn drop_grid(&mut self) {
        self.grid = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::device::ZoneLayout;
    use crate::effects::EffectSpec;
    use crate::reactions::{ReactionRule, ReactionSpec};

    fn device(id: &str, leds: usize, output: OutputMode) -> EngineDevice {
        EngineDevice {
            id: id.into(),
            kind: DeviceKind::LedStrip,
            zones: vec![ZoneInfo::new("z", leds, ZoneLayout::Linear)],
            placement: Placement::default(),
            parts: Vec::new(),
            output,
            calibration: Calibration::default(),
            reactions: true,
        }
    }

    fn solid(color: Rgb) -> SceneSpec {
        SceneSpec {
            layers: vec![LayerSpec::new("s", EffectSpec::Solid { color })],
            ..Default::default()
        }
    }

    #[test]
    fn solid_reaches_every_device() {
        let mut e = Engine::new();
        e.set_devices(vec![
            device("a", 3, OutputMode::Live { max_fps: 60.0 }),
            device("b", 5, OutputMode::Live { max_fps: 60.0 }),
        ]);
        e.set_scene(solid(Rgb::new(10, 200, 30))).unwrap();
        e.render(0.0, 0.016, &SignalBus::new());
        let mut out = Vec::new();
        e.device_frame(1, &mut out);
        assert_eq!(out, vec![Rgb::new(10, 200, 30); 5]);
    }

    #[test]
    fn brightness_is_perceptual_and_balance_applies() {
        let mut e = Engine::new();
        let mut d = device("a", 1, OutputMode::Live { max_fps: 60.0 });
        d.calibration.brightness = 0.5;
        d.calibration.balance = [1.0, 0.0, 1.0];
        e.set_devices(vec![d]);
        e.set_scene(solid(Rgb::WHITE)).unwrap();
        e.render(0.0, 0.016, &SignalBus::new());
        let mut out = Vec::new();
        e.device_frame(0, &mut out);
        let c = out[0];
        assert!((126..=130).contains(&c.r), "half brightness ~ 128, got {c}");
        assert_eq!(c.g, 0);
    }

    /// The session's dimming scales the light before each device's curve: at 30 %
    /// every device gives about 7 % of its light (as the brightness slider would),
    /// whatever its curve, and a dim colour keeps its hue. (Scaling the 8-bit
    /// values instead gave sRGB devices 7 %, linear ones 30 % and gamma 2.8 ones
    /// 3.5 %, and shifted dim colours towards yellow.)
    #[test]
    fn dimming_scales_the_light_alike_on_every_curve() {
        use crate::output::Gamma;
        let curves = [Gamma::Srgb, Gamma::Linear, Gamma::Power(2.8)];
        // The light an 8-bit value gives on a device with this curve.
        let light = |g: Gamma, v: u8| {
            let v = f32::from(v) / 255.0;
            match g {
                Gamma::Srgb => srgb_to_linear(v),
                Gamma::Linear => v,
                Gamma::Power(p) => v.powf(p),
            }
        };
        let mut e = Engine::new();
        let ids = ["srgb", "linear", "gamma"];
        e.set_devices(ids.iter().map(|id| device(id, 1, OutputMode::Live { max_fps: 60.0 })).collect());
        for (id, g) in ids.iter().zip(curves) {
            e.set_output_curve(id, OutputCurve { gamma: g, dither: false });
        }
        let frame = |e: &mut Engine, k: f32, color: Rgb| -> Vec<[f32; 3]> {
            e.set_dim(k);
            e.set_scene(solid(color)).unwrap();
            e.render(0.0, 0.016, &SignalBus::new());
            let mut out = Vec::new();
            (0..ids.len())
                .map(|i| {
                    e.device_frame(i, &mut out);
                    let c = out[0];
                    [light(curves[i], c.r), light(curves[i], c.g), light(curves[i], c.b)]
                })
                .collect()
        };
        let want = srgb_to_linear(0.3);
        for (i, white) in frame(&mut e, 0.3, Rgb::WHITE).into_iter().enumerate() {
            let full = frame(&mut e, 1.0, Rgb::WHITE)[i];
            let share = white[0] / full[0];
            assert!((share - want).abs() < want * 0.03, "{}: {share} of its light, not {want}", ids[i]);
        }
        let orange = Rgb::new(255, 128, 0);
        let full = frame(&mut e, 1.0, orange);
        for (i, dim) in frame(&mut e, 0.3, orange).into_iter().enumerate() {
            let (was, is) = (full[i][1] / full[i][0], dim[1] / dim[0]);
            assert!((is - was).abs() < was * 0.1, "{}: green to red {is}, was {was}", ids[i]);
        }
    }

    #[test]
    fn dimming_is_a_change_and_zero_is_dark() {
        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let mut e = Engine::new();
        let c = Arc::clone(&calls);
        e.on_change(move || {
            c.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        });
        e.set_dim(0.5);
        e.set_dim(0.5);
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1, "the same dimming again is no change");
        assert!(!e.is_dark());
        e.set_dim(0.0);
        assert!(e.is_dark());
        e.set_dim(f32::NAN);
        assert_eq!(e.dim(), 1.0);
        e.set_master_brightness(0.0);
        assert!(e.is_dark(), "the brightness at zero is dark too");
        e.set_dim(2.0);
        assert_eq!(e.dim(), 1.0);
    }

    #[test]
    fn zone_colors_devices_get_averages() {
        let mut e = Engine::new();
        let mut d = device("a", 2, OutputMode::ZoneColors { max_fps: 10.0 });
        d.zones = vec![
            ZoneInfo::new("z1", 2, ZoneLayout::Linear),
            ZoneInfo::new("z2", 1, ZoneLayout::Single),
        ];
        e.set_devices(vec![d]);
        e.set_scene(SceneSpec {
            layers: vec![LayerSpec::new(
                "g",
                EffectSpec::Gradient {
                    palette: crate::palette::PaletteSpec::preset("rainbow"),
                    angle: 0.0,
                    speed: 0.0.into(),
                    scale: 1.0,
                },
            )],
            ..Default::default()
        })
        .unwrap();
        e.render(0.0, 0.016, &SignalBus::new());
        let mut out = Vec::new();
        e.device_frame(0, &mut out);
        assert_eq!(out.len(), 3);
        assert_eq!(out[0], out[1], "LEDs of one zone share the zone average");
    }

    #[test]
    fn layer_device_filter() {
        let mut e = Engine::new();
        e.set_devices(vec![
            device("a", 1, OutputMode::Live { max_fps: 60.0 }),
            device("b", 1, OutputMode::Live { max_fps: 60.0 }),
        ]);
        let mut scene = solid(Rgb::new(0, 0, 255));
        let mut top = LayerSpec::new("only b", EffectSpec::Solid { color: Rgb::new(255, 0, 0) });
        top.devices = Some(vec!["b".into()]);
        scene.layers.push(top);
        e.set_scene(scene).unwrap();
        e.render(0.0, 0.016, &SignalBus::new());
        let (mut a, mut b) = (Vec::new(), Vec::new());
        e.device_frame(0, &mut a);
        e.device_frame(1, &mut b);
        assert_eq!(a[0], Rgb::new(0, 0, 255));
        assert_eq!(b[0], Rgb::new(255, 0, 0));
    }

    #[test]
    fn bad_scene_keeps_previous_one() {
        let mut e = Engine::new();
        e.set_devices(vec![device("a", 1, OutputMode::Live { max_fps: 60.0 })]);
        e.set_scene(solid(Rgb::WHITE)).unwrap();
        let bad = SceneSpec {
            layers: vec![LayerSpec::new(
                "bad",
                EffectSpec::Plasma {
                    palette: crate::palette::PaletteSpec::preset("nope"),
                    speed: 1.0.into(),
                    scale: 1.0,
                },
            )],
            ..Default::default()
        };
        let err = e.set_scene(bad).unwrap_err();
        assert!(err.contains("layer 1 (bad)"), "{err}");
        assert_eq!(e.scene().layers[0].name, "s");
    }

    #[test]
    fn events_trigger_reactions_over_layers() {
        let mut e = Engine::new();
        e.set_devices(vec![device("a", 1, OutputMode::Live { max_fps: 60.0 })]);
        let mut scene = solid(Rgb::BLACK);
        scene.reactions.push(ReactionRule {
            enabled: true,
            event: "wt.kill".into(),
            effect: ReactionSpec::Flash {
                color: Rgb::new(255, 0, 0),
                duration_ms: 500,
            },
            devices: None,
            scale_by_value: false,
            hold: None,
            under: false,
        });
        e.set_scene(scene).unwrap();
        assert_eq!(e.push_event(&Event::new("wt.kill"), 1.0), 1);
        e.render(1.05, 0.016, &SignalBus::new());
        let mut out = Vec::new();
        e.device_frame(0, &mut out);
        assert!(out[0].r > 200, "{}", out[0]);
    }

    #[test]
    fn devices_with_reactions_off_are_skipped() {
        let mut e = Engine::new();
        let mut quiet = device("quiet", 1, OutputMode::Live { max_fps: 60.0 });
        quiet.reactions = false;
        e.set_devices(vec![device("a", 1, OutputMode::Live { max_fps: 60.0 }), quiet]);
        let mut scene = solid(Rgb::new(0, 0, 255));
        let flash = |devices: Option<Vec<String>>| ReactionRule {
            enabled: true,
            event: "wt.kill".into(),
            effect: ReactionSpec::Flash {
                color: Rgb::new(255, 0, 0),
                duration_ms: 500,
            },
            devices,
            scale_by_value: false,
            hold: None,
            under: false,
        };
        // One rule for every device, one naming the quiet device: neither reaches it.
        scene.reactions.push(flash(None));
        scene.reactions.push(flash(Some(vec!["quiet".into()])));
        e.set_scene(scene).unwrap();
        assert_eq!(e.push_event(&Event::new("wt.kill"), 1.0), 2);
        e.render(1.05, 0.016, &SignalBus::new());
        let (mut a, mut q) = (Vec::new(), Vec::new());
        e.device_frame(0, &mut a);
        e.device_frame(1, &mut q);
        assert!(a[0].r > 200, "{}", a[0]);
        assert_eq!(q[0], Rgb::new(0, 0, 255), "the layers still reach it");
        // The game log says what started, and that the second one shows nowhere.
        let started = e.push_event_described(&Event::new("wt.kill"), 2.0);
        assert_eq!(started.len(), 2);
        assert_eq!(started[0], "flash #ff0000, 0.5 s on all devices");
        assert!(started[1].starts_with("flash #ff0000, 0.5 s, but on no LED"), "{}", started[1]);
        assert!(e.push_event_described(&Event::new("wt.hit"), 2.0).is_empty());
    }

    const RED: Rgb = Rgb::new(255, 0, 0);
    const GREEN: Rgb = Rgb::new(0, 255, 0);
    const BLUE: Rgb = Rgb::new(0, 0, 255);

    fn live(id: &str, leds: usize) -> EngineDevice {
        device(id, leds, OutputMode::Live { max_fps: 60.0 })
    }

    fn layer(json: serde_json::Value) -> LayerSpec {
        serde_json::from_value(json).unwrap()
    }

    /// A black-to-white gradient from left to right.
    fn ramp() -> LayerSpec {
        layer(serde_json::json!({ "name": "ramp", "effect": { "type": "gradient",
            "palette": [ { "pos": 0, "color": "#000000" }, { "pos": 1, "color": "#ffffff" } ] } }))
    }

    fn own(layers: Vec<LayerSpec>, over_linked: bool) -> DeviceScene {
        DeviceScene::own(layers, over_linked)
    }

    fn frame(e: &mut Engine, device: usize) -> Vec<Rgb> {
        e.render(0.0, 0.016, &SignalBus::new());
        let mut out = Vec::new();
        e.device_frame(device, &mut out);
        out
    }

    #[test]
    fn chroma_lighting_replaces_the_scene_on_devices_with_game_effects() {
        use crate::chroma::{ChromaDevice, ChromaFrame, ChromaGrid};
        let mut keyboard = live("kb", 3);
        keyboard.kind = DeviceKind::Keyboard;
        keyboard.zones[0].led_names = vec!["W".into(), "A".into(), "Esc".into()];
        let fan = live("fan", 2);
        let mut quiet = live("ram", 2);
        quiet.reactions = false;
        let mut e = Engine::new();
        e.set_devices(vec![keyboard, fan, quiet]);
        e.set_scene(SceneSpec {
            layers: vec![layer(serde_json::json!({ "effect": { "type": "solid", "color": "#0000ff" } }))],
            ..Default::default()
        })
        .unwrap();
        let mut game = ChromaFrame::new("game");
        let mut keys = vec![Rgb::BLACK; 132];
        keys[2 * 22 + 3] = Rgb::new(255, 0, 0); // W
        game.set(ChromaDevice::Keyboard, Some(ChromaGrid::new(6, 22, keys)));
        game.set(ChromaDevice::ChromaLink, Some(ChromaGrid::fill(Rgb::new(0, 255, 0))));
        e.set_chroma(Some(Arc::new(game)));
        // Fully faded in after a second.
        for _ in 0..60 {
            e.render(0.0, 0.016, &SignalBus::new());
        }
        let mut out = Vec::new();
        e.device_frame(0, &mut out);
        assert_eq!(out, vec![Rgb::new(255, 0, 0), Rgb::BLACK, Rgb::BLACK], "W lit, A and Esc dark");
        e.device_frame(1, &mut out);
        assert_eq!(out, vec![Rgb::new(0, 255, 0); 2], "the fan shows Chroma Link");
        e.device_frame(2, &mut out);
        assert_eq!(out, vec![BLUE; 2], "no game effects: the scene");
        assert_eq!(e.chroma_frame().map(|f| f.app.as_str()), Some("game"));
        // What keeps the devices from looping their own lighting names the SDK.
        assert_eq!(e.overlay(0), Some("a Razer Chroma game lights it"));
        assert_eq!(e.overlay(2), None, "takes no game effects");
        let mut other = ChromaFrame::new("game");
        other.source = crate::chroma::LightingSdk::LightFx;
        other.set(ChromaDevice::ChromaLink, Some(ChromaGrid::fill(Rgb::new(0, 255, 0))));
        e.set_chroma(Some(Arc::new(other)));
        assert_eq!(e.overlay(0), Some("an Alienware LightFX game lights it"));
        // The game stops: back to the scene once faded out.
        e.set_chroma(None);
        for _ in 0..60 {
            e.render(0.0, 0.016, &SignalBus::new());
        }
        e.device_frame(1, &mut out);
        assert_eq!(out, vec![BLUE; 2]);
    }

    #[test]
    fn device_scenes_render_in_device_space() {
        let mut small = live("strip", 10);
        small.placement = Placement {
            x: 0.0,
            y: 0.0,
            w: 10.0,
            h: 2.0,
            rotation: 0.0,
            mirror: false,
        };
        let mut e = Engine::new();
        e.set_devices(vec![small.clone()]);
        // Linked, the ramp spans the canvas: a device in its corner stays dark.
        e.set_scene(SceneSpec {
            layers: vec![ramp()],
            ..Default::default()
        })
        .unwrap();
        assert!(frame(&mut e, 0).iter().all(|c| c.r < 90), "{:?}", frame(&mut e, 0));
        // Its own ramp crosses the device once, dark to bright.
        let mut scene = SceneSpec::default();
        scene.devices.insert("strip".into(), own(vec![ramp()], false));
        e.set_scene(scene).unwrap();
        let out = frame(&mut e, 0);
        assert!(out[0].r < 70 && out[9].r > 220, "{out:?}");
        assert!(out.windows(2).all(|w| w[0].r < w[1].r), "{out:?}");
        // Wherever the device sits, however it is turned, mirrored or split up.
        let local = e.local_leds().to_vec();
        let mut moved = small;
        moved.placement = Placement {
            x: 60.0,
            y: 30.0,
            w: 30.0,
            h: 30.0,
            rotation: 135.0,
            mirror: true,
        };
        moved.parts = vec![serde_json::from_value(serde_json::json!(
            { "zone": 0, "start": 2, "count": 3, "x": 5, "y": 80, "w": 10, "h": 2, "mirror": true }
        ))
        .unwrap()];
        e.set_devices(vec![moved]);
        assert_eq!(e.local_leds(), &local[..], "device space ignores all of that");
        assert_eq!(frame(&mut e, 0), out);
        assert_eq!(e.led_parts()[1..6], [None, Some(0), Some(0), Some(0), None]);
        assert!(e.leds()[2].y > 0.79, "the part moved the LED on the canvas");
        assert!((e.local_leds()[2].x - 0.25).abs() < 1e-5, "but not in device space");
        assert_eq!(e.local_leds()[2].device, 0, "local LEDs keep the engine index");
    }

    #[test]
    fn linked_layers_skip_unlinked_devices() {
        let mut e = Engine::new();
        e.set_devices(vec![live("a", 2), live("b", 2)]);
        let mut scene = solid(BLUE);
        scene.layers[0].zones = Some(vec![5]); // ignored for linked layers
        scene.devices.insert("b".into(), own(vec![], false));
        e.set_scene(scene.clone()).unwrap();
        assert_eq!(frame(&mut e, 0), vec![BLUE; 2]);
        assert_eq!(frame(&mut e, 1), vec![Rgb::BLACK; 2], "no effects of its own: black");
        // A linked layer for `b` only now draws nowhere.
        scene.layers[0].devices = Some(vec!["b".into()]);
        e.set_scene(scene).unwrap();
        assert_eq!(frame(&mut e, 0), vec![Rgb::BLACK; 2]);
        assert_eq!(frame(&mut e, 1), vec![Rgb::BLACK; 2]);
    }

    #[test]
    fn lights_off_draw_black_and_keep_the_layers_for_when_they_come_back() {
        let mut e = Engine::new();
        e.set_devices(vec![live("a", 2), live("b", 2), stick("m", 2, 10.0)]);
        let red = || vec![LayerSpec::new("red", EffectSpec::Solid { color: RED })];
        let mut scene = solid(BLUE);
        scene.devices.insert("a".into(), DeviceScene { off: true, ..own(red(), true) });
        scene.devices.insert("b".into(), DeviceScene { off: true, ..own(red(), false) });
        scene.groups.insert("memory".into(), DeviceScene { off: true, ..own(red(), false) });
        e.set_scene(scene.clone()).unwrap();
        for d in 0..3 {
            assert_eq!(frame(&mut e, d), vec![Rgb::BLACK; 2], "device {d}");
            assert!(e.lights_off(d), "device {d}");
        }
        assert_eq!(e.scene(), &scene, "the layers stay in the profile");
        for own in scene.devices.values_mut().chain(scene.groups.values_mut()) {
            own.off = false;
        }
        e.set_scene(scene).unwrap();
        assert_eq!(frame(&mut e, 0), vec![RED; 2], "over the linked lighting again");
        assert_eq!(frame(&mut e, 1), vec![RED; 2]);
        assert_eq!(frame(&mut e, 2), vec![RED; 2]);
        assert!(!e.lights_off(1));
    }

    #[test]
    fn device_scene_replaces_or_draws_over_the_linked_layers() {
        let mut e = Engine::new();
        e.set_devices(vec![live("a", 2), live("b", 2)]);
        let mut add_red = LayerSpec::new("red", EffectSpec::Solid { color: RED });
        add_red.blend = crate::color::BlendMode::Add;
        let mut scene = solid(BLUE);
        scene.devices.insert("b".into(), own(vec![add_red.clone()], false));
        e.set_scene(scene.clone()).unwrap();
        assert_eq!(frame(&mut e, 1), vec![RED; 2], "onto black");
        scene.devices.insert("b".into(), own(vec![add_red], true));
        e.set_scene(scene).unwrap();
        assert_eq!(frame(&mut e, 1), vec![Rgb::new(255, 0, 255); 2], "onto the linked blue");
        assert_eq!(frame(&mut e, 0), vec![BLUE; 2], "other devices are untouched");
    }

    /// One device's stack: layers under the linked lighting, the linked lighting
    /// mixed onto them with its blend and opacity, and layers over it.
    #[test]
    fn device_layers_below_the_linked_lighting_show_through_its_blend_and_opacity() {
        use crate::color::BlendMode;
        let mut e = Engine::new();
        e.set_devices(vec![live("a", 2), live("b", 2)]);
        let red = LayerSpec::new("red", EffectSpec::Solid { color: RED });
        let mut scene = solid(BLUE);

        // Under the linked blue at full strength, normal blend: hidden.
        let mut ds = own(vec![], true);
        ds.below = vec![red.clone()];
        scene.devices.insert("b".into(), ds.clone());
        e.set_scene(scene.clone()).unwrap();
        assert_eq!(frame(&mut e, 1), vec![BLUE; 2], "covered by the linked lighting");

        // The linked lighting added onto it: both.
        ds.linked_blend = BlendMode::Add;
        scene.devices.insert("b".into(), ds.clone());
        e.set_scene(scene.clone()).unwrap();
        assert_eq!(frame(&mut e, 1), vec![Rgb::new(255, 0, 255); 2]);
        assert_eq!(frame(&mut e, 0), vec![BLUE; 2], "other devices are untouched");

        // Half the linked lighting, normal blend: half way between.
        ds.linked_blend = BlendMode::Normal;
        ds.linked_opacity = 0.5;
        scene.devices.insert("b".into(), ds.clone());
        e.set_scene(scene.clone()).unwrap();
        let mixed = frame(&mut e, 1)[0];
        assert!(mixed.r > 100 && mixed.b > 100 && mixed.g == 0, "red and blue mixed: {mixed:?}");

        // No linked lighting at all: only what is under it.
        ds.linked_opacity = 0.0;
        scene.devices.insert("b".into(), ds.clone());
        e.set_scene(scene.clone()).unwrap();
        assert_eq!(frame(&mut e, 1), vec![RED; 2]);

        // And a layer over it still draws on top of everything.
        ds.linked_opacity = 1.0;
        let mut add_green = LayerSpec::new("green", EffectSpec::Solid { color: Rgb::new(0, 255, 0) });
        add_green.blend = BlendMode::Add;
        ds.layers = vec![add_green];
        scene.devices.insert("b".into(), ds.clone());
        e.set_scene(scene.clone()).unwrap();
        assert_eq!(frame(&mut e, 1), vec![Rgb::new(0, 255, 255); 2], "the linked blue, then green added");

        // Without `over_linked` there is no linked lighting: below, then the rest.
        ds.over_linked = false;
        ds.layers = vec![];
        scene.devices.insert("b".into(), ds);
        e.set_scene(scene).unwrap();
        assert_eq!(frame(&mut e, 1), vec![RED; 2]);
    }

    #[test]
    fn a_layer_below_the_linked_lighting_that_fails_is_named_as_below() {
        let mut e = Engine::new();
        e.set_devices(vec![live("a", 2)]);
        let mut scene = solid(BLUE);
        let mut ds = own(vec![], true);
        let mut bad = LayerSpec::new("bad", EffectSpec::Solid { color: RED });
        bad.effect = serde_json::from_value(serde_json::json!({ "type": "gradient", "palette": [] })).unwrap();
        ds.below = vec![bad];
        scene.devices.insert("a".into(), ds);
        let err = e.set_scene(scene).unwrap_err();
        assert!(err.starts_with("device a below layer 1 (bad)"), "{err}");
    }

    #[test]
    fn device_scene_layers_can_be_limited_to_zones() {
        let mut hub = live("hub", 2);
        hub.zones.push(ZoneInfo::new("fan 2", 3, ZoneLayout::Ring));
        let mut e = Engine::new();
        e.set_devices(vec![live("a", 1), hub]);
        let mut fan2 = LayerSpec::new("fan 2", EffectSpec::Solid { color: RED });
        fan2.zones = Some(vec![1]);
        fan2.devices = Some(vec!["a".into()]); // ignored inside a device scene
        let mut gone = LayerSpec::new("gone", EffectSpec::Solid { color: BLUE });
        gone.zones = Some(vec![7]);
        let mut scene = SceneSpec::default();
        scene.devices.insert("hub".into(), own(vec![fan2, gone], false));
        e.set_scene(scene).unwrap();
        let out = frame(&mut e, 1);
        assert_eq!(out[..2], [Rgb::BLACK; 2]);
        assert_eq!(out[2..], [RED; 3]);
        assert_eq!(frame(&mut e, 0), vec![Rgb::BLACK]);
    }

    /// A memory stick of `leds` LEDs standing upright at `x` (canvas units).
    fn stick(id: &str, leds: usize, x: f32) -> EngineDevice {
        let mut d = live(id, leds);
        d.kind = DeviceKind::Memory;
        d.placement = Placement { x, y: 10.0, w: 1.0, h: 10.0, rotation: 0.0, mirror: false };
        d
    }

    #[test]
    fn a_disabled_layer_never_reaches_a_device_nor_after_a_fade() {
        // A layer switched off, linked and in a device scene over the linked
        // lighting: nothing of it shows, also after it was on and a profile fade.
        let off = |c: Rgb| { let mut l = LayerSpec::new("off", EffectSpec::Solid { color: c }); l.enabled = false; l };
        let mut e = Engine::new();
        let mut hub = live("hub", 8);
        hub.placement = Placement { x: 50.0, y: 50.0, w: 10.0, h: 10.0, rotation: 0.0, mirror: false };
        e.set_devices(vec![hub, live("ls100", 4)]);
        let mut scene = solid(BLUE);
        scene.layers.push(off(RED));
        scene.devices.insert("ls100".into(), own(vec![off(RED)], true));
        e.set_scene(scene.clone()).unwrap();
        for _ in 0..5 { assert_eq!(frame(&mut e, 0), vec![BLUE; 8]); }
        // Toggled on, then off again with a profile fade.
        let mut on = scene.clone();
        on.layers[1].enabled = true;
        e.set_scene(on).unwrap();
        assert_eq!(frame(&mut e, 0), vec![RED; 8]);
        e.set_scene_faded(scene.clone(), Duration::from_millis(1)).unwrap();
        let mut t = 0.0;
        for _ in 0..20 { t += 0.05; e.render(t, 0.05, &SignalBus::new()); }
        let mut out = Vec::new();
        e.device_frame(0, &mut out);
        assert_eq!(out, vec![BLUE; 8]);
    }

    #[test]
    fn group_effects_cross_the_memory_sticks() {
        let mut e = Engine::new();
        let mut strip = live("strip", 2);
        strip.placement = Placement { x: 60.0, y: 60.0, w: 10.0, h: 1.0, rotation: 0.0, mirror: false };
        e.set_devices(vec![stick("a", 3, 10.0), stick("b", 3, 20.0), strip]);
        // Linked: blue everywhere. The memory group: a ramp from left to right.
        let mut scene = solid(BLUE);
        scene.groups.insert("memory".into(), own(vec![ramp()], false));
        e.set_scene(scene).unwrap();
        let (a, b) = (frame(&mut e, 0), frame(&mut e, 1));
        assert!(a.iter().all(|c| c.r < 60 && c.b < 60), "the left stick is the dark end: {a:?}");
        assert!(b.iter().all(|c| c.r > 200), "the right stick the bright end: {b:?}");
        assert_eq!(frame(&mut e, 2), vec![BLUE; 2], "other devices keep the linked layers");
        // Over the linked layers: the group draws on top of them.
        let mut over = solid(BLUE);
        over.groups.insert("memory".into(), own(vec![LayerSpec::new("half", EffectSpec::Solid { color: RED })], true));
        e.set_scene(over).unwrap();
        assert_eq!(frame(&mut e, 0), vec![RED; 3]);
        // Saved only when there is one.
        assert!(serde_json::to_value(solid(BLUE)).unwrap().get("groups").is_none());
    }

    #[test]
    fn a_sticks_own_effects_beat_the_groups_and_layers_can_pick_sticks() {
        let mut e = Engine::new();
        e.set_devices(vec![stick("a", 2, 10.0), stick("b", 2, 20.0)]);
        let mut scene = solid(BLUE);
        let mut only_b = LayerSpec::new("b", EffectSpec::Solid { color: Rgb::new(0, 255, 0) });
        only_b.devices = Some(vec!["b".into()]);
        scene.groups.insert("memory".into(), own(vec![LayerSpec::new("red", EffectSpec::Solid { color: RED }), only_b], false));
        scene.devices.insert("a".into(), own(vec![LayerSpec::new("white", EffectSpec::Solid { color: Rgb::WHITE })], false));
        e.set_scene(scene).unwrap();
        assert_eq!(frame(&mut e, 0), vec![Rgb::WHITE; 2], "its own effects replace the group's");
        assert_eq!(frame(&mut e, 1), vec![Rgb::new(0, 255, 0); 2], "a layer for stick b only");
        // No memory stick connected: the group draws nothing and costs nothing.
        e.set_devices(vec![live("strip", 2)]);
        assert_eq!(frame(&mut e, 0), vec![BLUE; 2]);
    }

    #[test]
    fn device_scene_layers_can_be_limited_to_leds() {
        let mut hub = live("hub", 2);
        hub.zones.push(ZoneInfo::new("fan 2", 3, ZoneLayout::Ring));
        let mut e = Engine::new();
        e.set_devices(vec![hub]);
        // LEDs 1..=2 and 4 of the device: across both zones.
        let mut some = LayerSpec::new("some", EffectSpec::Solid { color: RED });
        some.leds = Some(vec![[1, 2], [4, 4]]);
        // With a zone filter too: only the picked LEDs in that zone.
        let mut both = LayerSpec::new("both", EffectSpec::Solid { color: BLUE });
        both.zones = Some(vec![1]);
        both.leds = Some(vec![[0, 2]]);
        let mut scene = SceneSpec::default();
        scene.devices.insert("hub".into(), own(vec![some, both], false));
        e.set_scene(scene).unwrap();
        assert_eq!(frame(&mut e, 0), vec![Rgb::BLACK, RED, BLUE, Rgb::BLACK, RED]);
        // Saved only when set.
        let json = serde_json::to_value(&e.scene().devices["hub"].layers[0]).unwrap();
        assert_eq!(json["leds"], serde_json::json!([[1, 2], [4, 4]]));
        let plain = serde_json::to_value(LayerSpec::new("x", EffectSpec::Solid { color: RED })).unwrap();
        assert!(plain.get("leds").is_none());
    }

    #[test]
    fn device_scene_of_a_missing_device_draws_nothing_until_it_appears() {
        let mut e = Engine::new();
        e.set_devices(vec![live("a", 2)]);
        let mut scene = solid(BLUE);
        let red = LayerSpec::new("red", EffectSpec::Solid { color: RED });
        scene.devices.insert("ghost".into(), own(vec![red], false));
        e.set_scene(scene).unwrap();
        assert_eq!(frame(&mut e, 0), vec![BLUE; 2]);
        assert!(e.scene().devices.contains_key("ghost"), "kept");
        e.set_devices(vec![live("a", 2), live("ghost", 1)]);
        assert_eq!(frame(&mut e, 1), vec![RED]);
        assert_eq!(frame(&mut e, 0), vec![BLUE; 2]);
    }

    #[test]
    fn screen_request_counts_device_scenes_of_present_devices() {
        let tv = layer(serde_json::json!({ "effect": { "type": "screen_ambience", "screen": 2 } }));
        let mut scene = solid(BLUE);
        scene.devices.insert("ls100".into(), own(vec![tv], false));
        assert_eq!(scene.screen_request(), Some(2.into()));
        let mut e = Engine::new();
        e.set_devices(vec![live("a", 1)]);
        e.set_scene(scene.clone()).unwrap();
        assert_eq!(e.screen_request(), None, "the backlight isn't connected");
        e.set_devices(vec![live("a", 1), live("ls100", 4)]);
        assert_eq!(e.screen_request(), Some(&2.into()));
        scene.devices.get_mut("ls100").unwrap().layers[0].enabled = false;
        assert_eq!(scene.screen_request(), None);
        e.set_scene(scene).unwrap();
        assert_eq!(e.screen_request(), None);
    }

    #[test]
    fn highlights_override_one_device_until_they_end() {
        let mut e = Engine::new();
        e.set_devices(vec![live("a", 3), live("b", 4)]);
        e.set_scene(solid(BLUE)).unwrap();
        let walk = Highlight {
            fill: Rgb::BLACK,
            ranges: vec![
                HighlightRange { start: 1, count: 1, color: Rgb::WHITE },
                HighlightRange { start: 3, count: 9, color: RED },
                HighlightRange { start: 9, count: 1, color: RED },
            ],
            until: 1.0,
        };
        e.set_highlight("b", Some(walk.clone()));
        assert_eq!(e.highlight("b"), Some(&walk));
        let render = |e: &mut Engine, now: f64, device: usize| {
            e.render(now, 0.016, &SignalBus::new());
            let mut out = Vec::new();
            e.device_frame(device, &mut out);
            out
        };
        assert_eq!(render(&mut e, 0.5, 1), [Rgb::BLACK, Rgb::WHITE, Rgb::BLACK, RED]);
        assert_eq!(render(&mut e, 0.5, 0), vec![BLUE; 3], "other devices are untouched");
        // The preview shows it too.
        assert_eq!(e.preview()[3..], [Rgb::BLACK, Rgb::WHITE, Rgb::BLACK, RED]);
        // A new one replaces it; it ends on time; `None` ends it at once.
        e.set_highlight("b", Some(Highlight { fill: Rgb::WHITE, ranges: vec![], until: 2.0 }));
        assert_eq!(render(&mut e, 1.5, 1), vec![Rgb::WHITE; 4]);
        assert_eq!(render(&mut e, 2.0, 1), vec![BLUE; 4]);
        assert_eq!(e.highlight("b"), None, "forgotten once over");
        e.set_highlight("a", Some(Highlight { fill: RED, ranges: vec![], until: 9.0 }));
        e.set_highlight("a", None);
        assert_eq!(render(&mut e, 3.0, 0), vec![BLUE; 3]);
        // For a device that comes later.
        e.set_highlight("c", Some(Highlight { fill: RED, ranges: vec![], until: 9.0 }));
        e.set_devices(vec![live("a", 3), live("c", 2)]);
        assert_eq!(render(&mut e, 3.0, 1), vec![RED; 2]);
    }

    #[test]
    fn an_identified_device_shows_at_full_brightness() {
        let mut e = Engine::new();
        let mut dim = live("a", 2);
        dim.calibration.brightness = 0.2;
        e.set_devices(vec![dim, live("b", 2)]);
        e.set_scene(solid(BLUE)).unwrap();
        e.set_master_brightness(0.0);
        assert!(e.is_dark());
        e.set_highlight("a", Some(Highlight { fill: RED, ranges: vec![], until: 1.0 }));
        assert!(!e.is_dark(), "an identify lights up while the lighting is off");
        let render = |e: &mut Engine, now: f64, device: usize| {
            e.render(now, 0.016, &SignalBus::new());
            let mut out = Vec::new();
            e.device_frame(device, &mut out);
            out
        };
        assert_eq!(render(&mut e, 0.5, 0), vec![RED; 2], "its own brightness and the master's are overridden");
        assert_eq!(render(&mut e, 0.5, 1), vec![Rgb::BLACK; 2], "the others stay dark");
        // Once it ends the device goes dark again, in that very frame.
        assert_eq!(render(&mut e, 1.0, 0), vec![Rgb::BLACK; 2]);
        assert!(e.is_dark());
    }

    #[test]
    fn a_bad_device_layer_rejects_the_whole_scene() {
        let mut e = Engine::new();
        e.set_devices(vec![live("a", 1)]);
        e.set_scene(solid(BLUE)).unwrap();
        let fire = layer(serde_json::json!({ "name": "Fire",
            "effect": { "type": "fire", "palette": "nope" } }));
        let mut bad = solid(RED);
        bad.devices.insert(
            "lianli:xyz".into(),
            own(vec![LayerSpec::new("ok", EffectSpec::Solid { color: RED }), fire], false),
        );
        let err = e.set_scene(bad).unwrap_err();
        assert!(err.starts_with("device lianli:xyz layer 2 (Fire): "), "{err}");
        assert_eq!(e.scene(), &solid(BLUE), "the old scene keeps running");
        assert_eq!(frame(&mut e, 0), vec![BLUE]);
    }

    const DT: f32 = 1.0 / 60.0;

    /// An engine with one strip of `leds` LEDs running `scene`.
    fn running(scene: SceneSpec, leds: usize) -> Engine {
        let mut e = Engine::new();
        e.set_devices(vec![live("a", leds)]);
        e.set_scene(scene).unwrap();
        e
    }

    /// Renders `frames` frames 1/60 s apart; returns device `device`'s last frame.
    fn run(e: &mut Engine, frames: usize, device: usize, bus: &SignalBus) -> Vec<Rgb> {
        for _ in 0..frames {
            e.render(0.0, DT, bus);
        }
        let mut out = Vec::new();
        e.device_frame(device, &mut out);
        out
    }

    fn cycle(speed: f32) -> LayerSpec {
        LayerSpec::new("cycle", EffectSpec::SpectrumCycle { speed: speed.into(), saturation: 1.0 })
    }

    #[test]
    fn editing_a_layer_keeps_its_animation_going() {
        let bus = SignalBus::new();
        let mut e = running(SceneSpec { layers: vec![cycle(0.1)], ..Default::default() }, 3);
        run(&mut e, 60, 0, &bus);
        // Faster now: the colour moves on from where it was, at the new speed.
        e.set_scene(SceneSpec { layers: vec![cycle(0.2)], ..Default::default() }).unwrap();
        let out = run(&mut e, 1, 0, &bus);
        let mut phase = 0f64;
        for _ in 0..60 {
            phase = (phase + f64::from(0.1f32) * f64::from(DT)).rem_euclid(1.0);
        }
        phase = (phase + f64::from(0.2f32) * f64::from(DT)).rem_euclid(1.0);
        assert_eq!(out[0], Color::from_hsv(phase as f32 * 360.0, 1.0, 1.0).to_rgb8());
        let restarted = Color::from_hsv(0.2 * DT * 360.0, 1.0, 1.0).to_rgb8();
        assert_ne!(out[0], restarted, "not back at the start");
    }

    #[test]
    fn pause_and_slow_motion_hold_the_layers_time_but_not_the_reactions() {
        let bus = SignalBus::new();
        let mut e = running(SceneSpec { layers: vec![cycle(0.5)], ..Default::default() }, 3);
        let before = run(&mut e, 30, 0, &bus);
        let elapsed = e.elapsed();
        e.set_time_scale(0.0);
        assert_eq!(run(&mut e, 30, 0, &bus), before, "paused: the colour stays");
        assert_eq!(e.elapsed(), elapsed, "and the layers' clock with it");
        assert!(e.is_settled(), "a paused scene needs no frames");
        // A quarter of the speed: 60 frames move it as far as 15 did.
        e.set_time_scale(0.25);
        let slow = run(&mut e, 60, 0, &bus);
        let mut fast = running(SceneSpec { layers: vec![cycle(0.5)], ..Default::default() }, 3);
        run(&mut fast, 30, 0, &bus);
        assert_eq!(slow, run(&mut fast, 15, 0, &bus));
        // Out of range or nonsense: back within 0..=1.
        e.set_time_scale(f32::NAN);
        assert_eq!(e.time_scale(), 1.0);
        e.set_time_scale(3.0);
        assert_eq!(e.time_scale(), 1.0);
        e.set_time_scale(-1.0);
        assert_eq!(e.time_scale(), 0.0);
    }

    #[test]
    fn a_colour_change_keeps_the_comet_where_it_was() {
        let bus = SignalBus::new();
        let chase = |color: Rgb| SceneSpec {
            layers: vec![LayerSpec::new("comet", EffectSpec::Chase { colors: vec![color], speed: 0.7.into(), length: 0.3, count: 1.0, bounce: false })],
            ..Default::default()
        };
        let mut edited = running(chase(RED), 12);
        let mut blue_all_along = running(chase(BLUE), 12);
        run(&mut edited, 40, 0, &bus);
        run(&mut blue_all_along, 40, 0, &bus);
        edited.set_scene(chase(BLUE)).unwrap();
        let out = run(&mut edited, 1, 0, &bus);
        assert_eq!(out, run(&mut blue_all_along, 1, 0, &bus));
        assert!(out.iter().any(|c| c.b > 200) && out.contains(&Rgb::BLACK), "a comet: {out:?}");
    }

    #[test]
    fn adding_removing_and_reordering_layers_leave_the_others_running() {
        let bus = SignalBus::new();
        let on = |mut l: LayerSpec, device: &str| {
            l.devices = Some(vec![device.into()]);
            l
        };
        // A colour cycle on one strip, sparkles (with their own random state) on the other.
        let sparkle = LayerSpec::new(
            "sparkle",
            EffectSpec::Twinkle { colors: vec![], density: 3.0, fade: 0.4, background: Rgb::BLACK },
        );
        let scene = SceneSpec { layers: vec![on(cycle(0.13), "a"), on(sparkle, "b")], ..Default::default() };
        let twins = || {
            let mut e = Engine::new();
            e.set_devices(vec![live("a", 4), live("b", 16)]);
            e.set_scene(scene.clone()).unwrap();
            e
        };
        let (mut edited, mut left_alone) = (twins(), twins());
        let both = |e: &mut Engine| (run(e, 30, 0, &bus), run(e, 0, 1, &bus));
        assert_eq!(both(&mut edited), both(&mut left_alone));
        // A layer added below them (every index moves), then removed, then the two swapped.
        let mut added = scene.clone();
        added.layers.insert(0, on(LayerSpec::new("elsewhere", EffectSpec::Solid { color: RED }), "nowhere"));
        let mut swapped = scene.clone();
        swapped.layers.swap(0, 1);
        for next in [added, scene.clone(), swapped] {
            edited.set_scene(next).unwrap();
            assert_eq!(both(&mut edited), both(&mut left_alone));
        }
        // A layer whose effect type changes starts afresh, as before.
        let mut other = scene;
        other.layers[0].effect = EffectSpec::Solid { color: BLUE };
        edited.set_scene(other).unwrap();
        assert_eq!(run(&mut edited, 1, 0, &bus), vec![BLUE; 4]);
    }

    #[test]
    fn profile_switches_crossfade() {
        let bus = SignalBus::new();
        let mut e = running(solid(RED), 2);
        let at = |e: &mut Engine, dt: f32| {
            e.render(0.0, dt, &bus);
            let mut out = Vec::new();
            e.device_frame(0, &mut out);
            out[0]
        };
        assert_eq!(at(&mut e, DT), RED);
        e.set_scene_faded(solid(BLUE), Duration::from_millis(400)).unwrap();
        assert_eq!(e.scene(), &solid(BLUE), "the new scene is the scene at once");
        assert_eq!(at(&mut e, 0.0), RED, "it starts from what showed");
        // Half way, in linear light: half the red light and half the blue.
        let half = Color::rgb(0.5, 0.0, 0.5).to_rgb8();
        assert_eq!(at(&mut e, 0.2), half);
        assert!(e.is_fading() && !e.is_settled());
        assert_eq!(at(&mut e, 0.2), BLUE);
        assert!(!e.is_fading());
        // A switch half way fades out from what shows then: no jump.
        let green = Rgb::new(0, 255, 0);
        e.set_scene_faded(solid(RED), Duration::from_millis(400)).unwrap();
        at(&mut e, 0.2);
        e.set_scene_faded(solid(green), Duration::from_millis(400)).unwrap();
        assert_eq!(at(&mut e, 0.0), half);
        assert_eq!(at(&mut e, 0.4), green);
        // No fade cuts, as edits do; so does a profile whose scene is the one running.
        e.set_scene_faded(solid(RED), Duration::ZERO).unwrap();
        assert_eq!(at(&mut e, DT), RED);
        e.set_scene_faded(solid(RED), Duration::from_millis(400)).unwrap();
        assert!(!e.is_fading());
        // Before anything was drawn (the service starting) there is nothing to fade from.
        let mut fresh = Engine::new();
        fresh.set_devices(vec![live("a", 1)]);
        fresh.set_scene_faded(solid(BLUE), Duration::from_millis(400)).unwrap();
        assert!(!fresh.is_fading());
    }

    #[test]
    fn the_scene_fading_out_keeps_running() {
        let bus = SignalBus::new();
        let cycling = SceneSpec { layers: vec![cycle(1.0)], ..Default::default() };
        let mut e = running(cycling.clone(), 1);
        let mut alone = running(cycling, 1);
        run(&mut e, 10, 0, &bus);
        run(&mut alone, 10, 0, &bus);
        e.set_scene_faded(solid(Rgb::BLACK), Duration::from_secs(1)).unwrap();
        for _ in 0..30 {
            e.render(0.0, DT, &bus);
            alone.render(0.0, DT, &bus);
        }
        // Half a second into the fade: the cycle (as it is now, not as it was) at half.
        let k = smoothstep(30.0 * DT);
        let expected: Vec<Color> = alone.canvas().iter().map(|c| c.scale(1.0 - k)).collect();
        for (a, b) in e.canvas().iter().zip(&expected) {
            assert!((a.r - b.r).abs() < 1e-5 && (a.g - b.g).abs() < 1e-5 && (a.b - b.b).abs() < 1e-5, "{a:?} {b:?}");
        }
    }

    #[test]
    fn a_still_scene_settles_and_anything_moving_keeps_it_awake() {
        let mut bus = SignalBus::new();
        let mut e = running(solid(RED), 3);
        assert!(!e.is_settled(), "nothing drawn yet");
        e.render(0.0, DT, &bus);
        assert!(!e.is_settled(), "the first frame changed everything");
        e.render(0.0, DT, &bus);
        assert!(e.is_settled());
        // Moving effects never settle; standing still they do.
        let wave = |speed: f32| SceneSpec {
            layers: vec![LayerSpec::new("w", EffectSpec::rainbow_wave(speed.into()))],
            ..Default::default()
        };
        e.set_scene(wave(0.2)).unwrap();
        run(&mut e, 3, 0, &bus);
        assert!(!e.is_settled());
        e.set_scene(wave(0.0)).unwrap();
        run(&mut e, 2, 0, &bus);
        assert!(e.is_settled());
        // A moving layer that can't be seen doesn't count.
        let mut hidden = wave(0.5);
        hidden.layers[0].opacity = Param::Const(0.0);
        hidden.layers.insert(0, LayerSpec::new("base", EffectSpec::Solid { color: BLUE }));
        e.set_scene(hidden.clone()).unwrap();
        run(&mut e, 2, 0, &bus);
        assert!(e.is_settled());
        // A reaction, a highlight or a fade keeps it awake while it runs.
        hidden.reactions.push(ReactionRule {
            enabled: true,
            event: "hit".into(),
            effect: ReactionSpec::Flash { color: RED, duration_ms: 100 },
            devices: None,
            scale_by_value: false,
            hold: None,
            under: false,
        });
        e.set_scene(hidden).unwrap();
        e.push_event(&Event::new("hit"), 0.0);
        e.render(0.05, DT, &bus);
        e.render(0.06, DT, &bus);
        assert!(!e.is_settled(), "flashing");
        e.render(0.2, DT, &bus);
        e.render(0.2, DT, &bus);
        assert!(e.is_settled(), "flashed");
        e.set_highlight("a", Some(Highlight { fill: RED, ranges: vec![], until: 1.0 }));
        e.render(0.5, DT, &bus);
        e.render(0.5, DT, &bus);
        assert!(!e.is_settled());
        e.render(1.0, DT, &bus);
        e.render(1.0, DT, &bus);
        assert!(e.is_settled());
        // A gauge bound to a signal settles once its smoothed value has.
        let mut gauge = LayerSpec::new(
            "gauge",
            serde_json::from_value(serde_json::json!({ "type": "gauge", "value": { "signal": "load", "smoothing": 0.05 } }))
                .unwrap(),
        );
        gauge.opacity = Param::Bound(serde_json::from_value(serde_json::json!({ "signal": "dim", "fallback": 1.0 })).unwrap());
        e.set_scene(SceneSpec { layers: vec![gauge], ..Default::default() }).unwrap();
        assert_eq!(e.bound_signals(), ["dim", "load"]);
        let settle = |e: &mut Engine, bus: &SignalBus| {
            (1..2000).find(|_| {
                e.render(0.0, DT, bus);
                e.is_settled()
            })
        };
        bus.set("load", 0.2);
        assert!(settle(&mut e, &bus).is_some());
        // The value moves: it glides there, and settles once it has arrived.
        bus.set("load", 0.8);
        let frames = settle(&mut e, &bus);
        assert!(frames.is_some_and(|n| n > 5), "settles after smoothing, not at once: {frames:?}");
        // Also where the frames on its way look the same: blue up to 0.7, red from 0.9.
        let zones = |opacity: Param| {
            let mut l = LayerSpec::new(
                "zones",
                serde_json::from_value(serde_json::json!({
                    "type": "gauge", "mode": "color", "value": { "signal": "load", "smoothing": 0.5 },
                    "palette": [{ "pos": 0.7, "color": "#0000ff" }, { "pos": 0.9, "color": "#ff0000" }],
                }))
                .unwrap(),
            );
            l.opacity = opacity;
            SceneSpec { layers: vec![l], ..Default::default() }
        };
        bus.set("load", 0.0);
        e.set_scene(zones(Param::Const(1.0))).unwrap();
        assert!(settle(&mut e, &bus).is_some());
        assert_eq!(frame(&mut e, 0)[0], BLUE);
        bus.set("load", 1.0);
        assert!(settle(&mut e, &bus).is_some());
        assert_eq!(frame(&mut e, 0)[0], RED, "it doesn't rest half way, still blue");
        // Paused, the value stands where it is: nothing to wait for.
        bus.set("load", 0.0);
        e.set_time_scale(0.0);
        assert!(settle(&mut e, &bus).is_some_and(|n| n <= 3));
        e.set_time_scale(1.0);
        // Nor does a layer nobody sees keep the loop awake.
        e.set_scene(zones(Param::Const(0.0))).unwrap();
        bus.set("load", 1.0);
        assert!(settle(&mut e, &bus).is_some_and(|n| n <= 3));
        // Dithering changes the values every frame.
        e.set_output_curve("a", OutputCurve { gamma: crate::output::Gamma::Linear, dither: true });
        run(&mut e, 2, 0, &bus);
        assert!(!e.is_settled());
        // No LEDs, nothing to show.
        e.set_devices(Vec::new());
        assert!(e.is_settled());
    }

    #[test]
    fn changes_from_outside_are_announced() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let count = Arc::new(AtomicUsize::new(0));
        let mut e = Engine::new();
        let c = Arc::clone(&count);
        e.on_change(move || {
            c.fetch_add(1, Ordering::SeqCst);
        });
        let calls = || count.load(Ordering::SeqCst);
        e.set_devices(vec![live("a", 1)]);
        assert_eq!(calls(), 1);
        e.set_scene(solid(RED)).unwrap();
        e.set_scene_faded(solid(BLUE), Duration::from_millis(400)).unwrap();
        e.set_master_brightness(0.5);
        e.set_master_brightness(0.5);
        e.set_highlight("a", None);
        e.set_output_curve("a", OutputCurve { gamma: crate::output::Gamma::Linear, dither: false });
        e.set_output_curve("a", OutputCurve { gamma: crate::output::Gamma::Linear, dither: false });
        assert_eq!(calls(), 6, "unchanged brightness and curves are no change");
        // What the render loop does itself is not.
        e.render(0.0, DT, &SignalBus::new());
        e.push_event(&Event::new("x"), 0.0);
        e.set_chroma(None);
        assert_eq!(calls(), 6);
        assert!(e.set_scene(SceneSpec { layers: vec![layer(serde_json::json!({ "effect": { "type": "fire", "palette": "nope" } }))], ..Default::default() }).is_err());
        assert_eq!(calls(), 6, "a scene that doesn't build changes nothing");
    }

    #[test]
    fn the_default_output_is_bit_for_bit_what_it_was() {
        // The encoding as it always was, with its power function.
        let encode = |c: f32| (crate::color::linear_to_srgb(c.clamp(0.0, 1.0)) * 255.0 + 0.5) as u8;
        let bus = SignalBus::new();
        let mut d = live("a", 48);
        d.calibration = Calibration { brightness: 0.7, balance: [1.0, 0.8, 0.9] };
        let mut e = Engine::new();
        e.set_devices(vec![d]);
        e.set_master_brightness(0.9);
        let mut plasma = layer(serde_json::json!({ "effect": { "type": "plasma", "speed": 0.4 } }));
        plasma.blend = crate::color::BlendMode::Screen;
        let scene = SceneSpec {
            layers: vec![layer(serde_json::json!({ "effect": { "type": "rainbow_wave", "speed": 0.3 } })), plasma],
            ..Default::default()
        };
        e.set_scene(scene).unwrap();
        let k = srgb_to_linear(0.7 * 0.9);
        let mut out = Vec::new();
        for _ in 0..30 {
            e.render(0.0, DT, &bus);
            e.device_frame(0, &mut out);
            let expected: Vec<Rgb> =
                e.canvas().iter().map(|c| Rgb::new(encode(c.r * k), encode(c.g * k * 0.8), encode(c.b * k * 0.9))).collect();
            assert_eq!(out, expected);
        }
        // Linear, for LEDs: half the light is half the value (sRGB sends 188).
        let grey = Rgb::new(188, 188, 188);
        let mut e = running(solid(grey), 1);
        e.set_output_curve("a", OutputCurve { gamma: crate::output::Gamma::Linear, dither: false });
        assert_eq!(frame(&mut e, 0), vec![Rgb::new(128, 128, 128)]);
        e.set_output_curve("a", OutputCurve::default());
        assert_eq!(frame(&mut e, 0), vec![grey]);
        // Kept by id: it applies to a device that comes later, and stays across rebuilds.
        e.set_output_curve("b", OutputCurve { gamma: crate::output::Gamma::Linear, dither: false });
        e.set_devices(vec![live("a", 1), live("b", 1)]);
        assert_eq!((frame(&mut e, 0), frame(&mut e, 1)), (vec![grey], vec![Rgb::new(128, 128, 128)]));
        e.set_output_curves(Vec::new());
        assert_eq!(frame(&mut e, 1), vec![grey]);
    }

    #[test]
    fn additive_layers_cannot_overflow() {
        // Two additive whites, then black at half opacity: half as bright. Unclamped,
        // the whites made 2.0, which the black only brought back to full white.
        let add = |c: Rgb| {
            let mut l = LayerSpec::new("add", EffectSpec::Solid { color: c });
            l.blend = crate::color::BlendMode::Add;
            l
        };
        let mut dim = LayerSpec::new("dim", EffectSpec::Solid { color: Rgb::BLACK });
        dim.opacity = Param::Const(0.5);
        let mut e = running(SceneSpec { layers: vec![add(Rgb::WHITE), add(Rgb::WHITE), dim], ..Default::default() }, 1);
        assert_eq!(frame(&mut e, 0), vec![Color::rgb(0.5, 0.5, 0.5).to_rgb8()]);
        assert!(e.canvas().iter().all(|c| c.r <= 1.0 && c.g <= 1.0 && c.b <= 1.0));
    }

    #[test]
    fn a_number_that_is_not_finite_is_refused_by_name() {
        let mut e = running(solid(BLUE), 1);
        let bad: SceneSpec = serde_json::from_value(serde_json::json!({
            "layers": [ { "name": "Wave", "effect": { "type": "rainbow_wave", "angle": 1e39 } } ]
        }))
        .unwrap();
        assert_eq!(e.set_scene(bad.clone()).unwrap_err(), "layer 1 (Wave): effect.angle is not a finite number");
        assert_eq!(
            e.set_scene_faded(bad, Duration::from_millis(400)).unwrap_err(),
            "layer 1 (Wave): effect.angle is not a finite number"
        );
        assert_eq!(e.scene(), &solid(BLUE), "the old scene keeps running");
        assert_eq!(frame(&mut e, 0), vec![BLUE]);
    }

    #[test]
    fn chases_and_gauges_go_round_each_fan_of_a_chain() {
        // A header with two fans of 8 LEDs (ring parts) and 4 LEDs of strip after them.
        let bus = SignalBus::new();
        let fan = |start: u16, x: f32| -> Part {
            serde_json::from_value(serde_json::json!(
                { "zone": 0, "start": start, "count": 8, "ring": true, "x": x, "y": 10, "w": 20, "h": 20 }
            ))
            .unwrap()
        };
        let mut header = live("board", 20);
        header.parts = vec![fan(0, 10.0), fan(8, 50.0)];
        let mut e = Engine::new();
        e.set_devices(vec![header.clone()]);
        let lit = |e: &mut Engine, dt: f32| {
            e.render(0.0, dt, &bus);
            let mut out = Vec::new();
            e.device_frame(0, &mut out);
            (0..20).filter(|&i| out[i].r > 128).collect::<Vec<_>>()
        };
        let comet = LayerSpec::new("comet", EffectSpec::Chase { colors: vec![Rgb::WHITE], speed: 1.0.into(), length: 0.05, count: 1.0, bounce: false });
        e.set_scene(SceneSpec { layers: vec![comet.clone()], ..Default::default() }).unwrap();
        assert_eq!(lit(&mut e, 0.0), vec![0, 8], "a head on each fan");
        assert_eq!(lit(&mut e, 0.125), vec![1, 9]);
        // A device's own effects go round them too (a new stack: from the start).
        let mut own_scene = SceneSpec::default();
        own_scene.devices.insert("board".into(), own(vec![comet], false));
        e.set_scene(own_scene).unwrap();
        assert_eq!(lit(&mut e, 0.0), vec![0, 8]);
        assert_eq!(lit(&mut e, 0.25), vec![2, 10]);
        // A gauge filling along its zone fills each fan; the strip keeps the zone's count.
        let half = layer(serde_json::json!({ "effect": { "type": "gauge", "value": 0.5,
            "palette": [ { "pos": 0, "color": "#ffffff" }, { "pos": 1, "color": "#ffffff" } ] } }));
        e.set_scene(SceneSpec { layers: vec![half], ..Default::default() }).unwrap();
        assert_eq!(lit(&mut e, 0.0), vec![0, 1, 2, 3, 8, 9, 10, 11]);
        // Without ring parts, the whole header is one lap.
        header.parts.clear();
        e.set_devices(vec![header]);
        assert_eq!(lit(&mut e, 0.0), (0..10).collect::<Vec<_>>());
    }

    #[test]
    fn picking_other_leds_moves_a_running_gauge_bar() {
        let mut hub = live("hub", 4);
        hub.zones[0] = ZoneInfo::new("z", 4, ZoneLayout::Linear);
        let gauge = |leds: [u32; 2]| {
            let mut l = layer(serde_json::json!({ "effect": { "type": "gauge", "value": 1.0, "direction": "left_to_right",
                "palette": [ { "pos": 0, "color": "#ffffff" }, { "pos": 1, "color": "#ffffff" } ] } }));
            l.leds = Some(vec![leds]);
            let mut scene = SceneSpec::default();
            scene.devices.insert("hub".into(), own(vec![l], false));
            scene
        };
        let mut e = Engine::new();
        e.set_devices(vec![hub]);
        e.set_scene(gauge([0, 1])).unwrap();
        assert_eq!(frame(&mut e, 0), [Rgb::WHITE, Rgb::WHITE, Rgb::BLACK, Rgb::BLACK]);
        // As many LEDs, other ones: the bar follows.
        e.set_scene(gauge([2, 3])).unwrap();
        assert_eq!(frame(&mut e, 0), [Rgb::BLACK, Rgb::BLACK, Rgb::WHITE, Rgb::WHITE]);
    }

    const WHOLE: [f32; 4] = [0.0, 0.0, 1.0, 1.0];

    #[test]
    fn the_canvas_grid_shows_what_leds_at_its_points_show() {
        let bus = SignalBus::new();
        let mut strip = live("a", 8);
        strip.placement = Placement { x: 10.0, y: 30.0, w: 70.0, h: 4.0, rotation: 0.0, mirror: false };
        let mut e = Engine::new();
        e.set_devices(vec![strip]);
        e.set_scene(SceneSpec { layers: vec![ramp()], ..Default::default() }).unwrap();
        e.render(1.0, DT, &bus);
        // Points where the LEDs are: the very colours the LEDs got.
        let leds = e.leds().to_vec();
        e.render_grid(WHOLE, leds.len(), 1, 1.0, &bus);
        let grid = e.grid.as_mut().unwrap();
        for (p, l) in grid.points.iter_mut().zip(&leds) {
            (p.x, p.y) = (l.x, l.y);
        }
        let at_leds = e.render_grid(WHOLE, leds.len(), 1, 1.0, &bus).to_vec();
        assert_eq!(at_leds, e.canvas());
        // The grid itself: the same ramp from left to right, each row alike.
        let (cols, rows) = (96, 54);
        let grid = e.render_grid(WHOLE, cols, rows, 1.0, &bus).to_vec();
        assert_eq!(grid.len(), cols * rows);
        let row = |r: usize| &grid[r * cols..(r + 1) * cols];
        assert_eq!(row(0), row(rows - 1));
        assert!(row(0).windows(2).all(|w| w[0].r <= w[1].r), "brighter to the right");
        assert!(row(0)[0].r < 0.01 && row(0)[cols - 1].r > 0.9);
        // A part of the canvas: its points, from the middle to the right.
        let half = e.render_grid([0.5, 0.0, 1.0, 1.0], cols, rows, 1.0, &bus).to_vec();
        assert!((half[0].r - row(0)[cols / 2].r).abs() < 0.02);
        assert!((half[cols - 1].r - row(0)[cols - 1].r).abs() < 0.02);
        assert!(half[..cols].windows(2).all(|w| w[0].r <= w[1].r));
        // Views that make no sense cover the whole canvas.
        assert_eq!(clean_view([0.6, 0.0, 0.2, 1.0]), WHOLE);
        assert_eq!(clean_view([f32::NAN, 0.0, 1.0, 1.0]), WHOLE);
        assert_eq!(clean_view([-1.0, 0.25, 2.0, 0.75]), [0.0, 0.25, 1.0, 0.75]);
    }

    #[test]
    fn the_canvas_grid_shows_the_moment_the_leds_show() {
        let bus = SignalBus::new();
        let mut wave = LayerSpec::new("w", EffectSpec::rainbow_wave(0.4.into()));
        wave.opacity = Param::Const(0.8);
        let mut tint = cycle(0.25);
        tint.blend = crate::color::BlendMode::Screen;
        tint.opacity = Param::Const(0.5);
        let mut e = running(SceneSpec { layers: vec![wave, tint], ..Default::default() }, 6);
        let leds = e.leds().to_vec();
        // Points where the LEDs are.
        e.render_grid(WHOLE, leds.len(), 1, 0.0, &bus);
        for (p, l) in e.grid.as_mut().unwrap().points.iter_mut().zip(&leds) {
            (p.x, p.y) = (l.x, l.y);
        }
        for i in 1..40u32 {
            let t = f64::from(i) * f64::from(DT);
            e.render(t, DT, &bus);
            // Drawn now and then, as the render loop does.
            if i % 4 != 3 {
                continue;
            }
            let at_leds = e.render_grid(WHOLE, leds.len(), 1, t, &bus).to_vec();
            for (a, b) in at_leds.iter().zip(e.canvas()) {
                assert_eq!(a.to_rgb8(), b.to_rgb8(), "frame {i}");
            }
        }
    }

    #[test]
    fn the_canvas_grid_leaves_the_devices_alone() {
        let bus = SignalBus::new();
        let scene = || SceneSpec {
            layers: vec![cycle(0.3), LayerSpec::new("comet", EffectSpec::Chase { colors: vec![RED], speed: 0.7.into(), length: 0.3, count: 1.0, bounce: false })],
            ..Default::default()
        };
        let mut watched = running(scene(), 12);
        let mut alone = running(scene(), 12);
        for i in 0..90 {
            let t = f64::from(i as u32) * f64::from(DT);
            watched.render(t, DT, &bus);
            alone.render(t, DT, &bus);
            // Drawn at other times, other sizes and edited along the way.
            watched.render_grid([0.1, 0.0, 0.9, 0.5 + 0.1 * (i % 3) as f32], 96, 40 + i % 3, t * 3.0 + 7.0, &bus);
            if i == 45 {
                watched.set_scene(scene()).unwrap();
                alone.set_scene(scene()).unwrap();
            }
            assert_eq!(watched.canvas(), alone.canvas(), "frame {i}");
        }
        let lit = watched.canvas().to_vec();
        watched.drop_grid();
        assert!(watched.grid.is_none());
        assert_eq!(watched.canvas(), lit);
    }

    #[test]
    fn the_canvas_grid_shows_the_effect_without_any_device() {
        let bus = SignalBus::new();
        let mut e = Engine::new();
        e.set_scene(solid(RED)).unwrap();
        assert!(e.is_settled(), "no LEDs: nothing to show on them");
        assert!(!e.grid_animates());
        assert!(e.render_grid(WHOLE, 8, 8, 0.0, &bus).iter().all(|c| c.to_rgb8() == RED));
        assert!(!e.grid_animates(), "a still effect lets the loop rest");
        e.set_scene(SceneSpec { layers: vec![cycle(0.2)], ..Default::default() }).unwrap();
        assert!(e.grid_animates(), "a moving one keeps the picture going");
        e.drop_grid();
        assert!(!e.grid_animates());
    }

    #[test]
    fn the_canvas_grid_skips_layers_and_reactions_for_some_devices() {
        let bus = SignalBus::new();
        let mut only_a = LayerSpec::new("red", EffectSpec::Solid { color: RED });
        only_a.devices = Some(vec!["a".into()]);
        let mut e = running(SceneSpec { layers: vec![LayerSpec::new("blue", EffectSpec::Solid { color: BLUE }), only_a], ..Default::default() }, 3);
        e.render(0.0, DT, &bus);
        assert_eq!(e.canvas()[0].to_rgb8(), RED);
        assert!(e.render_grid(WHOLE, 4, 2, 0.0, &bus).iter().all(|c| c.to_rgb8() == BLUE));
    }

    #[test]
    fn layers_limited_to_devices_cost_the_canvas_grid_nothing() {
        let bus = SignalBus::new();
        let mut only_a = cycle(0.2);
        only_a.devices = Some(vec!["a".into()]);
        let mut e = running(SceneSpec { layers: vec![LayerSpec::new("blue", EffectSpec::Solid { color: BLUE }), only_a], ..Default::default() }, 3);
        e.render(0.0, DT, &bus);
        assert!(!e.is_settled(), "the LEDs move");
        assert!(e.render_grid(WHOLE, 4, 2, 0.0, &bus).iter().all(|c| c.to_rgb8() == BLUE));
        // Not drawn on the picture, so the picture stands still.
        assert!(!e.grid_animates());
    }

    /// A cover (quick lighting) draws instead of the linked layers on every
    /// device, unlinked ones too, and leaves the scene as it was: edits keep it, a profile
    /// switch ends it.
    #[test]
    fn a_cover_draws_over_the_linked_layers_and_leaves_the_scene_alone() {
        let mut e = Engine::new();
        e.set_devices(vec![live("a", 2), live("b", 2)]);
        let mut scene = solid(RED);
        scene.devices.insert("b".into(), own(vec![LayerSpec::new("own", EffectSpec::Solid { color: BLUE })], false));
        e.set_scene(scene.clone()).unwrap();
        let cover = vec![LayerSpec::new("Quick", EffectSpec::Solid { color: GREEN })];
        e.set_cover(Some(cover.clone()), Duration::ZERO).unwrap();
        assert_eq!(frame(&mut e, 0), vec![GREEN; 2]);
        // It covers "This device only" devices too.
        assert_eq!(frame(&mut e, 1), vec![GREEN; 2]);
        assert_eq!(e.scene(), &scene);
        assert_eq!(e.cover(), Some(cover.as_slice()));
        assert_eq!(e.drawn_scene().layers, cover);
        // An edit of the scene goes into the scene; the cover stays over it.
        let mut edited = scene.clone();
        edited.layers[0].name = "edited".into();
        e.set_scene(edited.clone()).unwrap();
        assert_eq!(e.scene(), &edited);
        assert_eq!(frame(&mut e, 0), vec![GREEN; 2]);
        // Layers that aren't sound are refused, and what draws stays.
        let mut bad = LayerSpec::new("bad", EffectSpec::Solid { color: GREEN });
        bad.opacity = Param::Const(f32::NAN);
        assert!(e.set_cover(Some(vec![bad]), Duration::ZERO).is_err());
        assert_eq!(e.cover(), Some(cover.as_slice()));
        assert_eq!(frame(&mut e, 0), vec![GREEN; 2]);
        // Ended: the scene's own lighting again.
        e.set_cover(None, Duration::ZERO).unwrap();
        assert_eq!(frame(&mut e, 0), vec![RED; 2]);
        assert_eq!(frame(&mut e, 1), vec![BLUE; 2], "its own effects again");
        // A profile switch ends it too, even to the same scene, fading.
        e.set_cover(Some(cover), Duration::ZERO).unwrap();
        e.set_scene_faded(edited.clone(), Duration::from_millis(300)).unwrap();
        assert_eq!(e.cover(), None);
        assert!(e.is_fading());
        e.render(0.0, 1.0, &SignalBus::new());
        assert_eq!(frame(&mut e, 0), vec![RED; 2]);
        assert_eq!(e.scene(), &edited);
    }

    fn in_accent(l: LayerSpec) -> LayerSpec {
        LayerSpec { accent: true, ..l }
    }

    #[test]
    fn layers_in_the_accent_colour_follow_it_and_the_scene_stays_as_it_was() {
        let mut e = Engine::new();
        e.set_devices(vec![live("a", 2), live("b", 2), stick("ram", 2, 0.5)]);
        let mut scene = SceneSpec { layers: vec![in_accent(solid(RED).layers.remove(0))], ..Default::default() };
        let own_layer = in_accent(LayerSpec::new("own", EffectSpec::Solid { color: RED }));
        scene.devices.insert("b".into(), DeviceScene { below: vec![own_layer.clone()], ..own(vec![], false) });
        scene.groups.insert("memory".into(), own(vec![own_layer], false));
        e.set_scene(scene.clone()).unwrap();
        // While there is no accent, the stored colours.
        for d in 0..3 {
            assert_eq!(frame(&mut e, d), vec![RED; 2]);
        }
        let revision = e.revision();
        e.set_accent(Some(BLUE));
        assert!(e.revision() > revision, "a change that wakes the render loop");
        for d in 0..3 {
            assert_eq!(frame(&mut e, d), vec![BLUE; 2], "linked, a device's own and a group's");
        }
        assert_eq!(e.scene(), &scene, "saved as it was");
        let revision = e.revision();
        e.set_accent(Some(BLUE));
        assert_eq!(e.revision(), revision, "nothing new");
        // The switch off: the colours stored.
        let mut off = scene.clone();
        off.layers[0].accent = false;
        e.set_scene(off).unwrap();
        assert_eq!(frame(&mut e, 0), vec![RED; 2]);
        assert_eq!(frame(&mut e, 1), vec![BLUE; 2]);
        e.set_scene(scene.clone()).unwrap();
        e.set_accent(None);
        assert_eq!(frame(&mut e, 0), vec![RED; 2]);
        assert_eq!(e.drawn_scene(), &scene);
    }

    #[test]
    fn layers_in_the_songs_colours_follow_it_and_the_scene_stays_as_it_was() {
        let song = |c: &[Rgb]| -> Arc<[Rgb]> { c.into() };
        let mut e = Engine::new();
        e.set_devices(vec![live("a", 2), live("b", 2)]);
        let album = |l: LayerSpec| LayerSpec { album: true, ..l };
        let mut scene = SceneSpec { layers: vec![album(solid(RED).layers.remove(0))], ..Default::default() };
        // One with the accent's switch on as well: in the accent while nothing plays.
        let both = in_accent(album(LayerSpec::new("own", EffectSpec::Solid { color: RED })));
        scene.devices.insert("b".into(), own(vec![both], false));
        e.set_accent(Some(Rgb::WHITE));
        e.set_scene(scene.clone()).unwrap();
        assert!(scene.audio_demand().media, "it needs the media session");
        assert_eq!((frame(&mut e, 0), frame(&mut e, 1)), (vec![RED; 2], vec![Rgb::WHITE; 2]), "no song yet");
        let set = e.scene_gen();
        e.set_album(&song(&[BLUE, GREEN]), Duration::ZERO);
        assert_eq!((frame(&mut e, 0), frame(&mut e, 1)), (vec![BLUE; 2], vec![BLUE; 2]));
        assert_eq!((e.scene(), e.scene_gen()), (&scene, set), "saved as it was");
        // The next song fades in.
        e.set_album(&song(&[GREEN]), Duration::from_secs(1));
        assert!(e.is_fading());
        for _ in 0..61 {
            e.render(0.0, 1.0 / 60.0, &SignalBus::new());
        }
        assert_eq!((frame(&mut e, 0), e.is_fading()), (vec![GREEN; 2], false));
        // The music stops.
        e.set_album(&song(&[]), Duration::ZERO);
        assert_eq!((frame(&mut e, 0), frame(&mut e, 1)), (vec![RED; 2], vec![Rgb::WHITE; 2]));
        // Without such a layer a song changes nothing.
        e.set_scene(solid(RED)).unwrap();
        frame(&mut e, 0);
        let revision = e.revision();
        e.set_album(&song(&[BLUE]), Duration::from_secs(1));
        assert_eq!((e.revision(), e.is_fading()), (revision, false));
    }

    #[test]
    fn a_cover_can_be_in_the_accent_colour() {
        let mut e = Engine::new();
        e.set_devices(vec![live("a", 2)]);
        e.set_scene(solid(RED)).unwrap();
        assert!(!e.wants_accent());
        e.set_accent(Some(BLUE));
        assert_eq!(frame(&mut e, 0), vec![RED; 2], "no layer is in it");
        let cover = vec![in_accent(LayerSpec::new("Accent", EffectSpec::Solid { color: GREEN }))];
        e.set_cover(Some(cover.clone()), Duration::ZERO).unwrap();
        assert!(e.wants_accent());
        assert_eq!(frame(&mut e, 0), vec![BLUE; 2]);
        assert_eq!(e.cover(), Some(cover.as_slice()), "as it was given");
        e.set_accent(Some(RED));
        assert_eq!(frame(&mut e, 0), vec![RED; 2]);
        // An edit of the scene under it keeps both.
        e.set_scene(solid(GREEN)).unwrap();
        assert_eq!(frame(&mut e, 0), vec![RED; 2]);
        e.set_cover(None, Duration::ZERO).unwrap();
        assert_eq!(frame(&mut e, 0), vec![GREEN; 2]);
    }

    /// What an effect runs (its phase, its sparkles, a bar falling back) goes on in
    /// the new colour, wherever the engine draws it.
    #[test]
    fn another_accent_restarts_nothing() {
        use crate::effects::catalog;
        let mut bus = SignalBus::new();
        bus.set("audio.beat", 1.0);
        bus.set("audio.level", 1.0);
        for info in catalog() {
            let mut effect = serde_json::to_value(&info.example).unwrap();
            if info.kind == "audio" {
                effect["mode"] = "pulse".into();
                effect["smoothing_ms"] = 1000.into();
            }
            let l = in_accent(layer(serde_json::json!({ "name": info.kind, "effect": effect })));
            let scene = SceneSpec { layers: vec![l], ..Default::default() };
            let mut changed = running(scene.clone(), 24);
            changed.set_accent(Some(RED));
            run(&mut changed, 40, 0, &bus);
            let was = changed.rt.layers[0].effect.clock();
            changed.set_accent(Some(BLUE));
            assert_eq!(changed.rt.layers[0].effect.clock(), was, "{}", info.kind);
            // From here on as if it had been blue all along (sparkles lit in red fade out first).
            let mut blue = running(scene, 24);
            blue.set_accent(Some(BLUE));
            run(&mut blue, 40, 0, &bus);
            let frames = if info.kind == "twinkle" { 600 } else { 1 };
            let silent = SignalBus::new();
            assert_eq!(run(&mut changed, frames, 0, &silent), run(&mut blue, frames, 0, &silent), "{}", info.kind);
        }
    }

    #[test]
    fn the_canvas_picture_and_loops_show_the_accent_too() {
        let bus = SignalBus::new();
        let wave = in_accent(LayerSpec::new("wave", EffectSpec::rainbow_wave(0.5.into())));
        let mut e = running(SceneSpec { layers: vec![wave], ..Default::default() }, 12);
        e.render_grid([0.0, 0.0, 1.0, 1.0], 8, 2, 0.0, &bus);
        e.set_accent(Some(BLUE));
        run(&mut e, 7, 0, &bus);
        let blue_only = |c: Rgb| c.b > 40 && c.r == 0 && c.g == 0;
        let picture: Vec<Rgb> = e.render_grid([0.0, 0.0, 1.0, 1.0], 8, 2, 0.0, &bus).iter().map(|c| c.to_rgb8()).collect();
        assert!(picture.iter().copied().all(blue_only), "{picture:?}");
        // The loop a device plays on its own stands where the live frames are.
        let cycle = e.device_cycle(0, 20.0, 10.0, &bus).unwrap();
        assert!(cycle.exact && cycle.frames.iter().flatten().copied().all(blue_only));
        let clock = e.rt.layers[0].effect.clock().unwrap();
        assert!((cycle.offset - clock * cycle.period).abs() < 1e-3, "{} and {clock}", cycle.offset);
    }

    #[test]
    fn a_layer_that_would_not_build_without_the_accent_is_refused() {
        let mut e = running(solid(RED), 2);
        e.set_accent(Some(BLUE));
        let bad = in_accent(layer(serde_json::json!({ "effect": { "type": "plasma", "palette": "nope" } })));
        let why = e.set_scene(SceneSpec { layers: vec![bad.clone()], ..Default::default() }).unwrap_err();
        assert!(why.contains("nope"), "{why}");
        assert_eq!(frame(&mut e, 0), vec![RED; 2]);
        // Nor under a cover, where it would only fail once that ends.
        e.set_cover(Some(vec![LayerSpec::new("Quick", EffectSpec::Solid { color: GREEN })]), Duration::ZERO).unwrap();
        assert!(e.set_scene(SceneSpec { layers: vec![bad], ..Default::default() }).is_err());
        e.set_cover(None, Duration::ZERO).unwrap();
        assert_eq!(frame(&mut e, 0), vec![RED; 2]);
    }

    /// Effects go by time, not by frames: the render loop may draw at the rate of
    /// its fastest device (40 a second) instead of the one set (60), and the lighting
    /// must be the same at the same moment.
    #[test]
    fn effects_look_the_same_at_any_frame_rate() {
        // Twinkle draws its sparkles by chance at each frame (as often a second at any
        // rate); the screen and gauge effects follow inputs.
        for kind in ["rainbow_wave", "watercolour", "gradient", "spectrum_cycle", "breathing", "plasma", "fire", "chase", "sweep", "rain"] {
            let at_rate = |fps: u32| {
                let mut e = Engine::new();
                e.set_devices(vec![device("a", 40, OutputMode::Live { max_fps: 60.0 })]);
                let layer: LayerSpec = serde_json::from_value(serde_json::json!({ "name": "l", "effect": { "type": kind, "color": "#20a0ff" } })).expect(kind);
                e.set_scene(SceneSpec { layers: vec![layer], ..Default::default() }).expect(kind);
                let bus = SignalBus::new();
                let dt = 1.0 / fps as f32;
                for n in 1..=(fps * 3 / 2) {
                    e.render(f64::from(n) / f64::from(fps), dt, &bus);
                }
                let mut out = Vec::new();
                e.device_frame(0, &mut out);
                out
            };
            let (sixty, forty) = (at_rate(60), at_rate(40));
            assert!(sixty.iter().any(|c| c.r.max(c.g).max(c.b) > 8), "{kind}: something shows");
            let off = sixty
                .iter()
                .zip(&forty)
                .map(|(a, b)| [a.r.abs_diff(b.r), a.g.abs_diff(b.g), a.b.abs_diff(b.b)].into_iter().max().unwrap_or(0))
                .max()
                .unwrap_or(0);
            assert!(off <= 2, "{kind}: {off} apart after 1.5 s at 60 and at 40 frames a second");
        }
    }
}
