//! The screen-ambience flow as the daemon runs it, through the public API only:
//! once per render frame, ask the engine which screen the scene needs, let the
//! controller start or stop capture, and hand the latest picture to the engine.

use candela_core::device::{OutputMode, ZoneInfo, ZoneLayout};
use candela_core::effects::EffectSpec;
use candela_core::{
    Calibration, Edge, EdgeMapEntry, Engine, EngineDevice, LayerSpec, Placement, Rgb, SceneSpec,
    ScreenAmbienceSpec, SignalBus, Unmapped,
};
use candela_screen::{
    CaptureController, CaptureSource, CaptureState, CaptureStatus, ScreenSettings, TestPattern,
    TestScene,
};
use std::time::{Duration, Instant};

fn scene(enabled: bool) -> SceneSpec {
    let entry = |first, edge| EdgeMapEntry {
        device: "monitor-strip".into(),
        zone: 0,
        first,
        count: Some(5),
        edge,
        start: 0.0,
        end: 1.0,
    };
    let mut layer = LayerSpec::new(
        "Monitor",
        EffectSpec::ScreenAmbience(ScreenAmbienceSpec {
            map: vec![entry(0, Edge::Top), entry(5, Edge::Left)],
            unmapped: Unmapped::Off,
            smoothing_ms: 50.0,
            ..Default::default()
        }),
    );
    layer.enabled = enabled;
    SceneSpec {
        layers: vec![
            LayerSpec::new(
                "Base",
                EffectSpec::Solid {
                    color: Rgb::new(0, 0, 0),
                },
            ),
            layer,
        ],
        ..Default::default()
    }
}

#[test]
fn capture_follows_the_scene_and_colours_reach_the_leds() {
    let mut engine = Engine::new();
    engine.set_devices(vec![EngineDevice {
        id: "monitor-strip".into(),
        kind: candela_core::DeviceKind::LedStrip,
        zones: vec![ZoneInfo::new("LS100", 10, ZoneLayout::Linear)],
        placement: Placement::default(),
        parts: Vec::new(),
        output: OutputMode::Live { max_fps: 60.0 },
        calibration: Calibration::default(),
        reactions: true,
    }]);
    engine.set_scene(scene(true)).unwrap();
    let pattern = TestPattern {
        width: 128,
        height: 72,
        ..TestPattern::new(vec![(TestScene::Edges, Duration::from_secs(3600))])
    };
    let mut screen = CaptureController::with_source(
        ScreenSettings::default(),
        CaptureSource::TestPattern(pattern),
    );
    let bus = SignalBus::new();
    let start = Instant::now();
    let mut leds = Vec::new();
    // The render loop: about 60 fps until the strip shows the picture.
    loop {
        let t = start.elapsed().as_secs_f64();
        assert!(t < 10.0, "no picture on the LEDs: {:?}", screen.status());
        let frame = screen.update(engine.screen_request());
        engine.set_screen_frame(frame);
        engine.render(t, 1.0 / 60.0, &bus);
        engine.device_frame(0, &mut leds);
        // The strips' end LEDs sit in the corners, where two edge colours meet.
        let red = leds[1..4].iter().all(|c| c.r > 240 && c.g < 20 && c.b < 20);
        let yellow = leds[6..9]
            .iter()
            .all(|c| c.r > 240 && c.g > 240 && c.b < 20);
        if red && yellow {
            break;
        }
        std::thread::sleep(Duration::from_millis(16));
    }
    let status = screen.status();
    assert_eq!(status.state, CaptureState::Ok);
    assert_eq!(status.screen, Some(0));
    assert_eq!(status.backend.as_deref(), Some("test_pattern"));

    // The layer is switched off: capture stops.
    engine.set_scene(scene(false)).unwrap();
    assert_eq!(engine.screen_request(), None);
    let frame = screen.update(engine.screen_request());
    assert!(frame.is_none());
    engine.set_screen_frame(frame);
    assert_eq!(screen.status(), CaptureStatus::idle());
    screen.shutdown();
}
