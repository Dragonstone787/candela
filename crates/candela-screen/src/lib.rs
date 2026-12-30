//! Screen capture for Candela's screen-ambience effect.
//!
//! - [`list_monitors`]: the monitors that can be captured (`GET /api/screens`).
//! - [`Capture`]: one monitor captured on its own thread into small
//!   [`ScreenFrame`]s ([`GRID_LONG_SIDE`] cells on the long side) at up to
//!   `max_fps`. Stops on drop.
//! - [`CaptureController`]: starts, switches and stops the capture as the active
//!   scene requires; the daemon calls it once per render frame.
//!
//! Capture uses only the operating system's screen-capture interfaces (DXGI
//! desktop duplication on Windows, as OBS and Discord do, and
//! Windows.Graphics.Capture while a game in exclusive fullscreen keeps taking the
//! screen away from it). Nothing is hooked or injected into other processes, so
//! it is safe with anti-cheat systems. Protected (DRM) video captures as black
//! and is never circumvented; the effect then holds its colours and fades out
//! slowly.
//!
//! Per picture, the GPU averages the desktop down to a small mip level and the CPU
//! only touches that (about 120 x 67 pixels): it decodes to linear light, undoes
//! display rotation, averages down to the grid, tone maps HDR (FP16 scRGB) to SDR
//! using the display's SDR white level, and finds letterbox and pillarbox bars.
//!
//! Backends: `dxgi` with its fallback `wgc` (Windows), and `test_pattern`
//! (synthetic, every platform, with a fallback of its own for the tests). Linux
//! capture (PipeWire portal or X11) is not written yet; there capture reports
//! `unsupported`.

mod backend;
mod capture;
mod controller;
mod letterbox;
mod pipeline;
mod tonemap;

pub use backend::test_pattern::{TestPattern, TestScene};
pub use candela_core::ScreenFrame;
pub use capture::{Capture, CaptureConfig, CaptureSource, CaptureState, CaptureStatus};
pub use controller::{CaptureController, ScreenSettings};
use serde::{Deserialize, Serialize};

/// Cells on the long side of the captured picture (64 x 36 for 16:9).
pub const GRID_LONG_SIDE: u16 = 64;

/// One entry of `GET /api/screens`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MonitorInfo {
    /// Capture index, used by the effect's `screen` parameter. It changes when
    /// monitors are plugged in or out.
    pub index: u32,
    /// A stable id for the monitor, used by the effect's `screen_id` parameter:
    /// on Windows the monitor's device path (`\\?\DISPLAY#...`), which stays the
    /// same while the monitor stays on its connector.
    pub id: String,
    pub name: String,
    /// Desktop size in pixels.
    pub width: u32,
    pub height: u32,
    pub primary: bool,
    /// HDR (advanced colour) is on.
    pub hdr: bool,
}

/// The monitors that can be captured, by capture index. Empty where there is no
/// capture backend yet. Takes a few milliseconds on Windows, so call it from a
/// blocking task rather than the render thread.
pub fn list_monitors() -> Vec<MonitorInfo> {
    backend::list_monitors()
}

/// Whether this platform has a native capture backend (Windows for now).
pub fn native_supported() -> bool {
    backend::NATIVE_SUPPORTED
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pipeline::Processor;
    use candela_core::device::{OutputMode, ZoneInfo, ZoneLayout};
    use candela_core::effects::EffectSpec;
    use candela_core::{
        Calibration, Color, Edge, EdgeMapEntry, Engine, EngineDevice, LayerSpec, Placement,
        SceneSpec, ScreenAmbienceSpec, SignalBus, Unmapped,
    };
    use std::sync::Arc;
    use std::time::Duration;

    const RED: [f32; 3] = [1.0, 0.0, 0.0];
    const GREEN: [f32; 3] = [0.0, 1.0, 0.0];
    const BLUE: [f32; 3] = [0.0, 0.0, 1.0];
    const YELLOW: [f32; 3] = [1.0, 1.0, 0.0];

    /// One monitor strip: a single zone of 40 LEDs running up the left edge, across
    /// the top, down the right and back along the bottom.
    fn engine() -> Engine {
        let mut e = Engine::new();
        e.set_devices(vec![EngineDevice {
            id: "ls100".into(),
            kind: candela_core::DeviceKind::LedStrip,
            zones: vec![ZoneInfo::new("strip", 40, ZoneLayout::Linear)],
            placement: Placement::default(),
            parts: Vec::new(),
            output: OutputMode::Live { max_fps: 60.0 },
            calibration: Calibration::default(),
            reactions: true,
        }]);
        let entry = |first, edge, start, end| EdgeMapEntry {
            device: "ls100".into(),
            zone: 0,
            first,
            count: Some(10),
            edge,
            start,
            end,
        };
        let spec = ScreenAmbienceSpec {
            map: vec![
                entry(0, Edge::Left, 1.0, 0.0),
                entry(10, Edge::Top, 0.0, 1.0),
                entry(20, Edge::Right, 0.0, 1.0),
                entry(30, Edge::Bottom, 1.0, 0.0),
            ],
            unmapped: Unmapped::Off,
            hold_ms: 2000.0,
            fade_ms: 3000.0,
            ..Default::default()
        };
        let mut scene = SceneSpec::default();
        scene
            .layers
            .push(LayerSpec::new("tv", EffectSpec::ScreenAmbience(spec)));
        e.set_scene(scene).unwrap();
        e
    }

    fn close(c: Color, want: [f32; 3], tol: f32) -> bool {
        (c.r - want[0]).abs() <= tol && (c.g - want[1]).abs() <= tol && (c.b - want[2]).abs() <= tol
    }

    /// The middle LEDs of each strip show their edge's colour.
    fn assert_edges(canvas: &[Color], t: f64) {
        for (led, want) in [
            (4, YELLOW),
            (5, YELLOW),
            (14, RED),
            (15, RED),
            (24, GREEN),
            (25, GREEN),
            (34, BLUE),
            (35, BLUE),
        ] {
            assert!(
                close(canvas[led], want, 0.03),
                "{t:.2}s LED {led}: {:?}",
                canvas[led]
            );
        }
    }

    #[test]
    fn test_pattern_through_the_whole_pipeline() {
        let s = Duration::from_secs;
        let script = vec![
            (TestScene::Edges, s(3)),
            (TestScene::Letterbox, s(5)),
            (TestScene::Black, s(1)),
            (TestScene::Edges, s(3)),
            (TestScene::Lost, s(2)),
            (TestScene::Edges, s(3)),
        ];
        let pattern = TestPattern::new(script);
        let mut processor = Processor::new(0, GRID_LONG_SIDE);
        let mut engine = engine();
        assert_eq!(engine.screen_request(), Some(&0.into()));
        let bus = SignalBus::new();
        // Render at 60 fps; capture at 30 fps.
        let mut frame = None;
        let mut held = None;
        for i in 0..(17 * 60) {
            let t = f64::from(i) / 60.0;
            if i % 2 == 0 {
                frame = match pattern.scene_at(t) {
                    TestScene::Lost => None,
                    scene => Some(Arc::new(processor.process(&pattern.render(scene, t), t))),
                };
            }
            engine.set_screen_frame(frame.clone());
            engine.render(t, 1.0 / 60.0, &bus);
            let canvas = engine.canvas();
            let at = |s: f64| (t - s).abs() < 1e-6;
            if at(2.5) || at(11.5) || at(16.5) {
                assert_edges(canvas, t);
                held = Some(canvas[15]);
            }
            if at(7.5) {
                // Letterbox bars found (after 2 s): the top strip shows the picture.
                assert!(frame.as_ref().unwrap().content().y0 > 0);
                assert_edges(canvas, t);
            }
            if (8.0..9.0).contains(&t) || (12.0..14.0).contains(&t) {
                // Black picture or lost capture: the colours are held, no flash.
                assert!(close(canvas[15], RED, 0.03), "{t:.2}s: {:?}", canvas[15]);
                assert!(close(canvas[24], GREEN, 0.03), "{t:.2}s: {:?}", canvas[24]);
                assert!(held.is_some());
            }
        }
    }

    #[test]
    fn handles_can_be_shared_with_the_daemon_threads() {
        fn send_sync<T: Send + Sync>() {}
        fn send<T: Send>() {}
        send::<CaptureController>();
        send::<Capture>();
        send::<Engine>();
        send_sync::<Arc<ScreenFrame>>();
        send_sync::<CaptureStatus>();
    }

    #[test]
    fn test_pattern_monitor_entry() {
        let m = TestPattern::edges().monitor();
        assert_eq!(
            serde_json::to_value(&m).unwrap(),
            serde_json::json!({ "index": 0, "id": "test-pattern", "name": "Test pattern", "width": 256,
                                "height": 144, "primary": true, "hdr": false })
        );
        if !native_supported() {
            assert!(list_monitors().is_empty());
        }
    }
}
