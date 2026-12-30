//! Pictures of more than one part of the canvas at once: two windows that show the
//! lighting behind the devices at different zoom levels each get their own.
//!
//! The engine keeps the grid of one picture ([`Engine::render_grid`]); a picture of
//! another part keeps its grid in a [`CanvasPicture`] of the caller's, so each has
//! its own points and the state effects keep per point, and moving one view
//! doesn't start the other's effects over.

use super::{CanvasGrid, Engine, LayerRuntime, Outgoing, SceneRuntime};
use crate::color::{Color, blend};
use crate::effects::{EffectSpec, RenderContext};
use crate::signals::SignalBus;

/// The grid of a picture of the linked lighting over a part of the canvas, kept
/// by the caller (see [`Engine::render_grid_in`]). Empty until first drawn.
#[derive(Default)]
pub struct CanvasPicture {
    grid: Option<CanvasGrid>,
}

impl Engine {
    /// [`Engine::render_grid`] with the grid kept in `picture` instead of the
    /// engine: for a picture of another part of the canvas at the same time. A
    /// grid that sat out a scene change takes the scene's layers first, keeping
    /// the running state of those still there.
    pub fn render_grid_in<'a>(
        &mut self,
        picture: &'a mut CanvasPicture,
        view: [f32; 4],
        cols: usize,
        rows: usize,
        now: f64,
        signals: &SignalBus,
    ) -> &'a [Color] {
        std::mem::swap(&mut self.grid, &mut picture.grid);
        let layers = &self.drawn.as_ref().unwrap_or(&self.scene).layers;
        if let Some(grid) = &mut self.grid
            && !grid.layers.iter().map(|l| &l.spec).eq(layers.iter())
        {
            grid.rebuild(layers);
        }
        self.render_grid(view, cols, rows, now, signals);
        std::mem::swap(&mut self.grid, &mut picture.grid);
        picture.grid.as_ref().map_or(&[], |g| &g.canvas)
    }

    /// [`Engine::render_grid_in`] with the layers that copy the screen drawn black,
    /// as they cover what is under them: the picture for another computer, which
    /// mustn't show this PC's screen. Its grid is its own, so the pictures this PC
    /// gets don't change.
    pub fn render_grid_in_without_screen<'a>(
        &mut self,
        picture: &'a mut CanvasPicture,
        view: [f32; 4],
        cols: usize,
        rows: usize,
        now: f64,
        signals: &SignalBus,
    ) -> &'a [Color] {
        self.grid_without_screen = true;
        let colors = self.render_grid_in(picture, view, cols, rows, now, signals);
        self.grid_without_screen = false;
        colors
    }

    /// The LEDs a layer that copies the screen lights (indexed like the canvas),
    /// also one of the scene a profile switch fades out of, or `None` while no such
    /// layer draws. Another computer gets them black (see [`Engine::preview`]).
    pub fn screen_leds(&self) -> Option<Vec<bool>> {
        let (fading, still) = match self.fade.as_ref().map(|f| &f.from) {
            Some(Outgoing::Scene { rt, .. }) => (Some(rt), None),
            Some(Outgoing::Still(_, lit)) => (None, lit.as_ref()),
            None => (None, None),
        };
        if self.screen_request.is_none() && fading.is_none() && still.is_none() {
            return None;
        }
        let mut lit = still.filter(|s| s.len() == self.leds.len()).cloned().unwrap_or_else(|| vec![false; self.leds.len()]);
        let mut any = lit.contains(&true);
        any |= self.mark_screen(&self.rt, &mut lit);
        if let Some(rt) = fading {
            any |= self.mark_screen(rt, &mut lit);
        }
        any.then_some(lit)
    }

    /// Marks in `lit` the LEDs the layers of `rt` that copy the screen light;
    /// whether there were any.
    fn mark_screen(&self, rt: &SceneRuntime, lit: &mut [bool]) -> bool {
        let n = lit.len();
        let mut any = false;
        let mut mark = |layers: &[LayerRuntime], index: &dyn Fn(usize) -> Option<usize>, count: usize| {
            for layer in layers.iter().filter(|l| l.copies_screen() && l.spec.enabled && !l.unseen) {
                let on = layer.shown.as_deref().or(layer.mask.as_deref());
                for i in (0..count).filter(|&i| on.is_none_or(|on| on.get(i) == Some(&true))) {
                    if let Some(at) = index(i).filter(|&at| at < n) {
                        lit[at] = true;
                        any = true;
                    }
                }
            }
        };
        mark(&rt.layers, &|i| Some(i), n);
        for gs in &rt.groups {
            let index = |i: usize| gs.indices.get(i).copied().filter(|_| !gs.skip.get(i).copied().unwrap_or(false));
            mark(&gs.layers, &index, gs.indices.len());
        }
        for ds in &rt.devices {
            let Some(range) = ds.device.and_then(|d| self.ranges.get(d)).cloned() else {
                continue;
            };
            let start = range.start;
            mark(&ds.layers, &|i| Some(start + i), range.len());
        }
        any
    }
}

impl LayerRuntime {
    /// Whether it draws what is on the screen.
    pub(super) fn copies_screen(&self) -> bool {
        matches!(self.spec.effect, EffectSpec::ScreenAmbience(_))
    }
}

/// Draws `layer` as if it were black, without running its effect: what a layer that
/// copies the screen shows another computer.
pub(super) fn draw_black(layer: &mut LayerRuntime, ctx: &RenderContext<'_>, canvas: &mut [Color]) {
    if !layer.spec.enabled || layer.unseen {
        return;
    }
    let opacity = layer.opacity.get(ctx.signals, ctx.dt).clamp(0.0, 1.0);
    let on = layer.shown.as_deref().or(layer.mask.as_deref());
    for (i, dst) in canvas.iter_mut().enumerate() {
        if on.is_none_or(|on| on.get(i) == Some(&true)) {
            *dst = blend(*dst, Color::BLACK, layer.spec.blend, opacity);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::SceneSpec;

    fn scene(layer: serde_json::Value) -> SceneSpec {
        serde_json::from_value(serde_json::json!({ "layers": [layer] })).unwrap()
    }

    /// Red on the left of the canvas, blue on the right.
    fn ramp() -> SceneSpec {
        scene(
            serde_json::json!({ "name": "ramp", "effect": { "type": "gradient",
            "palette": [ { "pos": 0, "color": "#ff0000" }, { "pos": 1, "color": "#0000ff" } ] } }),
        )
    }

    #[test]
    fn two_parts_of_the_canvas_each_get_their_own_picture() {
        let mut e = Engine::new();
        e.set_scene(ramp()).unwrap();
        let bus = SignalBus::new();
        let mut right = CanvasPicture::default();
        let left = e
            .render_grid([0.0, 0.0, 0.5, 1.0], 4, 2, 1.0, &bus)
            .to_vec();
        let other = e
            .render_grid_in(&mut right, [0.5, 0.0, 1.0, 1.0], 4, 2, 1.0, &bus)
            .to_vec();
        assert!(
            left.iter().all(|c| c.r > c.b),
            "the left half is redder: {left:?}"
        );
        assert!(
            other.iter().all(|c| c.b > c.r),
            "the right half is bluer: {other:?}"
        );
        // The engine's own grid stays where it was: drawn again, the same picture,
        // and its points were placed once.
        let gen_ = e.grid.as_ref().unwrap().gen_;
        assert_eq!(
            e.render_grid([0.0, 0.0, 0.5, 1.0], 4, 2, 1.1, &bus),
            &left[..]
        );
        assert_eq!(e.grid.as_ref().unwrap().gen_, gen_);
        // A scene change reaches a kept grid at its next picture.
        e.set_scene(scene(serde_json::json!({ "name": "green", "effect": { "type": "solid", "color": "#00ff00" } })))
            .unwrap();
        let green = e
            .render_grid_in(&mut right, [0.5, 0.0, 1.0, 1.0], 4, 2, 1.2, &bus)
            .to_vec();
        assert!(
            green.iter().all(|c| c.g > 0.9 && c.r < 0.01 && c.b < 0.01),
            "{green:?}"
        );
    }

    /// Two strips, red under it all, and a screen layer over the second one's LEDs
    /// (`only_b`) or over all of them (the canvas picture leaves layers limited to
    /// some devices out).
    fn screen_on(only_b: bool) -> (Engine, SignalBus) {
        use crate::device::{DeviceKind, OutputMode, ZoneInfo, ZoneLayout};
        use crate::engine::{Calibration, EngineDevice};
        let strip = |id: &str| EngineDevice {
            id: id.into(),
            kind: DeviceKind::LedStrip,
            zones: vec![ZoneInfo::new("z", 4, ZoneLayout::Linear)],
            placement: crate::layout::Placement::default(),
            parts: Vec::new(),
            output: OutputMode::Live { max_fps: 60.0 },
            calibration: Calibration::default(),
            reactions: true,
        };
        let mut e = Engine::new();
        e.set_devices(vec![strip("a"), strip("b")]);
        let scene: SceneSpec = serde_json::from_value(serde_json::json!({ "layers": [
            { "name": "red", "effect": { "type": "solid", "color": "#ff0000" } },
            { "name": "tv", "effect": { "type": "screen_ambience", "smoothing_ms": 0, "unmapped": "canvas" } },
        ] }))
        .unwrap();
        let mut scene = scene;
        if only_b {
            scene.layers[1].devices = Some(vec!["b".into()]);
        }
        e.set_scene(scene).unwrap();
        let white = crate::screen::ScreenFrame::new(0, 1, 4, 4, vec![[1.0; 3]; 16]);
        e.set_screen_frame(Some(std::sync::Arc::new(white)));
        let bus = SignalBus::new();
        e.render(0.0, 0.016, &bus);
        (e, bus)
    }

    #[test]
    fn the_leds_a_screen_layer_lights_are_known() {
        let (e, _) = screen_on(true);
        assert_eq!(e.screen_leds(), Some([vec![false; 4], vec![true; 4]].concat()));
        let mut plain = Engine::new();
        plain.set_scene(ramp()).unwrap();
        assert_eq!(plain.screen_leds(), None, "no screen layer: nothing to work out");
    }

    #[test]
    fn a_screen_layer_faded_out_of_still_counts() {
        let (mut e, bus) = screen_on(true);
        e.set_scene_faded(ramp(), std::time::Duration::from_secs(1)).unwrap();
        e.render(0.1, 0.1, &bus);
        assert_eq!(e.screen_leds(), Some([vec![false; 4], vec![true; 4]].concat()), "while it fades");
        // Another switch in the middle: its picture still has the screen's colours.
        e.set_scene_faded(SceneSpec::default(), std::time::Duration::from_secs(1)).unwrap();
        e.render(0.3, 0.2, &bus);
        assert_eq!(e.screen_leds(), Some([vec![false; 4], vec![true; 4]].concat()), "a fade out of a fade");
        e.render(1.8, 1.5, &bus);
        assert_eq!(e.screen_leds(), None, "faded out");
    }

    #[test]
    fn another_computers_picture_shows_screen_layers_black() {
        let (mut e, bus) = screen_on(false);
        let whole = [0.0, 0.0, 1.0, 1.0];
        let mut away = CanvasPicture::default();
        let theirs = e.render_grid_in_without_screen(&mut away, whole, 4, 4, 0.1, &bus).to_vec();
        let ours = e.render_grid(whole, 4, 4, 0.1, &bus).to_vec();
        let bright = |p: &[Color]| p.iter().map(|c| c.r + c.g + c.b).sum::<f32>();
        assert!(theirs.iter().all(|c| c.g < 0.01 && c.b < 0.01), "nothing of the white screen: {theirs:?}");
        assert!(ours.iter().any(|c| c.g > 0.5), "this PC's picture keeps it: {ours:?}");
        assert!(bright(&theirs) < bright(&ours));
        // And this PC's stays as it was after theirs.
        assert_eq!(e.render_grid(whole, 4, 4, 0.1, &bus), &ours[..]);
    }
}
