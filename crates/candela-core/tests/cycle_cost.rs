//! What working out a loop of a device's lighting costs ([`Engine::device_cycles`]):
//! the time it holds the engine, and the memory it takes, on a PC like the one
//! Candela is made for (about 1,200 LEDs, three wireless fan clusters). The render
//! loop holds the engine's lock while it does this, so every device waits.
//!
//! The measurement isn't part of the normal tests; run it with
//! `cargo test --release -p candela-core --test cycle_cost -- --ignored --nocapture`.

use candela_core::effects::EffectSpec;
use candela_core::{
    Calibration, DeviceKind, Engine, EngineDevice, LayerSpec, OutputMode, Placement, SceneSpec,
    SignalBus, ZoneInfo, ZoneLayout,
};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::time::{Duration, Instant};

/// The system allocator, counting the bytes each thread has allocated.
struct Meter;

thread_local! {
    static LIVE: Cell<isize> = const { Cell::new(0) };
    static PEAK: Cell<isize> = const { Cell::new(0) };
}

fn note(delta: isize) {
    let _ = LIVE.try_with(|live| {
        let now = live.get() + delta;
        live.set(now);
        let _ = PEAK.try_with(|peak| peak.set(peak.get().max(now)));
    });
}

// SAFETY: every call is passed to the system allocator unchanged; the meter only
// counts, in thread-locals that need no allocation themselves.
unsafe impl GlobalAlloc for Meter {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: the caller's guarantees for `layout` hold for the system allocator.
        let p = unsafe { System.alloc(layout) };
        if !p.is_null() {
            note(layout.size() as isize);
        }
        p
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        // SAFETY: as for `alloc`.
        let p = unsafe { System.alloc_zeroed(layout) };
        if !p.is_null() {
            note(layout.size() as isize);
        }
        p
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: `ptr` came from this allocator, which is the system's.
        unsafe { System.dealloc(ptr, layout) };
        note(-(layout.size() as isize));
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        // SAFETY: as for `dealloc`, with the caller's guarantees for `new_size`.
        let p = unsafe { System.realloc(ptr, layout, new_size) };
        if !p.is_null() {
            note(new_size as isize - layout.size() as isize);
        }
        p
    }
}

#[global_allocator]
static METER: Meter = Meter;

/// Runs `f`, and tells the most it had allocated at once on this thread.
fn peak<T>(f: impl FnOnce() -> T) -> (T, usize) {
    let base = LIVE.with(Cell::get);
    PEAK.with(|p| p.set(base));
    let out = f();
    let top = PEAK.with(Cell::get) - base;
    (out, top.max(0) as usize)
}

fn device(id: &str, kind: DeviceKind, zones: Vec<ZoneInfo>, at: [f32; 4]) -> EngineDevice {
    let [x, y, w, h] = at;
    EngineDevice {
        id: id.into(),
        kind,
        zones,
        placement: Placement { x, y, w, h, rotation: 0.0, mirror: false },
        parts: Vec::new(),
        output: OutputMode::Live { max_fps: 60.0 },
        calibration: Calibration::default(),
        reactions: true,
    }
}

fn zones(name: &str, count: usize, leds: usize, layout: ZoneLayout) -> Vec<ZoneInfo> {
    (0..count).map(|i| ZoneInfo::new(format!("{name} {i}"), leds, layout.clone())).collect()
}

/// Three wireless clusters (4, 4 and 3 fans of 44 LEDs; the first three devices)
/// and the rest of a gaming PC: 1,225 LEDs.
fn rig() -> Vec<EngineDevice> {
    let cluster = |id: &str, fans: usize, x: f32| {
        let mut d = device(id, DeviceKind::Fan, zones("Fan", fans, 44, ZoneLayout::Ring), [x, 10.0, 25.0, 6.0]);
        d.output = OutputMode::Live { max_fps: 20.0 };
        d
    };
    vec![
        cluster("wireless-1", 4, 5.0),
        cluster("wireless-2", 4, 35.0),
        cluster("wireless-3", 3, 65.0),
        device("keyboard", DeviceKind::Keyboard, zones("Keys", 6, 18, ZoneLayout::Linear), [10.0, 85.0, 45.0, 12.0]),
        device("ls100", DeviceKind::LedStrip, zones("Strip", 4, 48, ZoneLayout::Linear), [5.0, 2.0, 90.0, 4.0]),
        device("ram", DeviceKind::Memory, zones("Stick", 4, 11, ZoneLayout::Linear), [40.0, 30.0, 8.0, 10.0]),
        device("gpu", DeviceKind::Gpu, zones("Bar", 1, 24, ZoneLayout::Linear), [20.0, 55.0, 40.0, 5.0]),
        device("mouse", DeviceKind::Mouse, zones("Logo", 1, 1, ZoneLayout::Single), [80.0, 85.0, 5.0, 8.0]),
        device("board", DeviceKind::Motherboard, zones("ARGB", 2, 120, ZoneLayout::Linear), [30.0, 25.0, 40.0, 40.0]),
        device("hub", DeviceKind::Fan, zones("Fan", 6, 20, ZoneLayout::Ring), [75.0, 30.0, 8.0, 50.0]),
        device("aio", DeviceKind::Cooler, zones("Bar", 2, 6, ZoneLayout::Linear), [45.0, 35.0, 6.0, 6.0]),
    ]
}

fn fx(json: serde_json::Value) -> EffectSpec {
    serde_json::from_value(json).unwrap()
}

fn engine(layers: Vec<EffectSpec>) -> Engine {
    let mut e = Engine::new();
    e.set_devices(rig());
    let layers = layers.into_iter().enumerate().map(|(i, f)| LayerSpec::new(format!("l{i}"), f)).collect();
    e.set_scene(SceneSpec { layers, ..Default::default() }).unwrap();
    // Running for a while, as it would be.
    for _ in 0..30 {
        e.render(0.0, 1.0 / 60.0, &SignalBus::default());
    }
    e
}

/// The scenes measured, by name: what each needs (frames) differs.
fn scenes() -> Vec<(&'static str, Vec<EffectSpec>)> {
    vec![
        ("fire (seamless, 10 s, 200 frames)", vec![fx(serde_json::json!({ "type": "fire" }))]),
        ("plasma (seamless, 10 s, 200 frames)", vec![fx(serde_json::json!({ "type": "plasma" }))]),
        (
            "twinkle, slow fade (seamless, 10 s, 200 frames)",
            vec![fx(serde_json::json!({ "type": "twinkle", "fade": 2.0 }))],
        ),
        ("watercolour (seamless, 20 s, 100 frames)", vec![fx(serde_json::json!({ "type": "watercolour" }))]),
        (
            "spiral wave 0.25, soft bands (exact, 4 s, 80 frames)",
            vec![fx(serde_json::json!({ "type": "rainbow_wave", "shape": "spiral", "softness": 0.4, "palette": "ocean" }))],
        ),
        (
            "watercolour wave 0.25, flow (exact, 4 s, 80 frames)",
            vec![fx(serde_json::json!({ "type": "rainbow_wave", "palette": "pastel", "flow": 0.5, "shape": "spiral" }))],
        ),
        ("wave 0.05 (exact, 20 s, 400 frames)", vec![fx(serde_json::json!({ "type": "rainbow_wave", "speed": 0.05 }))]),
        (
            "wave 4 s and breathing 3 s (exact, 12 s, 240 frames)",
            vec![
                fx(serde_json::json!({ "type": "rainbow_wave", "speed": 0.25 })),
                fx(serde_json::json!({ "type": "breathing", "period": 3.0 })),
            ],
        ),
    ]
}

#[test]
fn a_loop_of_one_cluster_takes_its_frames_not_a_canvas_per_frame() {
    let signals = SignalBus::default();
    for (name, layers) in scenes() {
        let e = engine(layers);
        let (cycle, bytes) = peak(|| e.device_cycle(0, 20.0, 20.0, &signals));
        let frames: usize = cycle.unwrap().frames.iter().map(|f| f.len() * 3).sum();
        // Drawing the whole canvas for every frame took 1.6 to 8 MB.
        assert!(bytes < 1_000_000, "{name}: {bytes} bytes for {frames} bytes of frames");
    }
}

/// The median time of `runs` batches of 60 frames of the whole rig.
fn frame_time(layers: Vec<EffectSpec>, runs: usize) -> Duration {
    let mut e = engine(layers);
    let signals = SignalBus::default();
    let mut times: Vec<Duration> = (0..runs)
        .map(|_| {
            let start = Instant::now();
            for _ in 0..60 {
                e.render(0.0, 1.0 / 60.0, &signals);
            }
            start.elapsed()
        })
        .collect();
    times.sort();
    times[runs / 2]
}

#[test]
fn the_newer_effects_cost_about_what_the_noise_effects_cost() {
    // Watercolour is noise with its shape pushed about by more noise: it may cost a
    // few plasmas, not more. A spiral or rings cost a square root and an angle per
    // LED: less than the noise of a plasma. A wave whose edges flow like paint adds
    // two noise samples per LED, one less than a plasma's three.
    let plasma = frame_time(vec![fx(serde_json::json!({ "type": "plasma" }))], 7);
    let water = frame_time(vec![fx(serde_json::json!({ "type": "watercolour", "softness": 0.3 }))], 7);
    let spiral = frame_time(vec![fx(serde_json::json!({ "type": "rainbow_wave", "shape": "spiral", "palette": "ocean", "softness": 0.5 }))], 7);
    assert!(water < plasma * 4, "watercolour {water:?}, plasma {plasma:?}");
    assert!(spiral < plasma * 2, "spiral wave {spiral:?}, plasma {plasma:?}");
    let paint = frame_time(vec![fx(serde_json::json!({ "type": "rainbow_wave", "shape": "spiral", "palette": "pastel", "flow": 0.5 }))], 7);
    assert!(paint < plasma * 2, "watercolour wave {paint:?}, plasma {plasma:?}");
}

#[test]
#[ignore = "a measurement, run by hand in release"]
fn what_a_loop_of_one_cluster_costs() {
    let signals = SignalBus::default();
    let leds: usize = rig().iter().map(|d| d.zones.iter().map(|z| z.led_count).sum::<usize>()).sum();
    let clusters = [(0, 20.0), (1, 20.0), (2, 20.0)];
    for (what, asks) in [("the first cluster (176 LEDs)", &clusters[..1]), ("all three clusters at once (484 LEDs)", &clusters[..])] {
        println!("{leds} LEDs; one cycle of {what} at 20 fps:");
        for (name, layers) in scenes() {
            let e = engine(layers.clone());
            let runs = 10;
            let mut times = Vec::new();
            let mut most = 0;
            for _ in 0..runs {
                let start = Instant::now();
                let (cycles, bytes) = peak(|| e.device_cycles(asks, 20.0, &signals));
                times.push(start.elapsed());
                most = most.max(bytes);
                assert!(cycles.iter().all(Result::is_ok), "{name}: {cycles:?}");
            }
            times.sort();
            let median = times[runs / 2];
            println!("  {name}: {:.1} ms (fastest {:.1}), {:.2} MB", ms(median), ms(times[0]), most as f64 / 1e6);
        }
    }
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}
