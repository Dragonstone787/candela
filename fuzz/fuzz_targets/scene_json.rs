//! Scenes: any JSON the scene type accepts goes into an engine with a strip, two
//! memory sticks and a fan, and is rendered; never a panic.
#![no_main]

use candela_core::{
    Calibration, DeviceKind, Engine, EngineDevice, OutputMode, Placement, SceneSpec, SignalBus,
    ZoneInfo, ZoneLayout,
};
use libfuzzer_sys::fuzz_target;

fn device(id: &str, kind: DeviceKind, zones: Vec<ZoneInfo>) -> EngineDevice {
    EngineDevice {
        id: id.into(),
        kind,
        zones,
        placement: Placement::default(),
        parts: Vec::new(),
        output: OutputMode::Live { max_fps: 60.0 },
        calibration: Calibration::default(),
        reactions: true,
    }
}

fuzz_target!(|data: &[u8]| {
    let Ok(scene) = serde_json::from_slice::<SceneSpec>(data) else {
        return;
    };
    let mut engine = Engine::new();
    engine.set_devices(vec![
        device(
            "strip",
            DeviceKind::LedStrip,
            vec![ZoneInfo::new("strip", 16, ZoneLayout::Linear)],
        ),
        device(
            "ram-1",
            DeviceKind::Memory,
            vec![ZoneInfo::new("bar", 8, ZoneLayout::Linear)],
        ),
        device(
            "ram-2",
            DeviceKind::Memory,
            vec![ZoneInfo::new("bar", 8, ZoneLayout::Linear)],
        ),
        device(
            "fan",
            DeviceKind::Fan,
            vec![ZoneInfo::new("ring", 12, ZoneLayout::Ring)],
        ),
    ]);
    if engine.set_scene(scene).is_ok() {
        let signals = SignalBus::new();
        engine.render(0.0, 0.016, &signals);
        engine.render(1.0, 0.5, &signals);
        let mut out = Vec::new();
        for i in 0..4 {
            engine.device_frame(i, &mut out);
        }
    }
});
