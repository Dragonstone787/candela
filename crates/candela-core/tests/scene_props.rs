//! Property tests of scene loading: the JSON of a scene (from the settings file,
//! profiles and the website) parsed into a [`SceneSpec`] and handed to the engine.
//!
//! Scenes are built from the effect catalogue (every effect, with its parameters
//! set to any value of their kind) and then damaged at random. Whatever comes in:
//! parsing and `Engine::set_scene` never panic, a refused scene leaves the running
//! one in place, an accepted one renders every device's LEDs, loading takes memory
//! in proportion to the JSON, and a scene that loads saves and loads unchanged.
//!
//! The test binary counts allocations per thread ([`Meter`]).

use candela_core::effects::{ParamInfo, ParamKind, catalog};
use candela_core::{
    Calibration, DeviceKind, Engine, EngineDevice, OutputMode, OwnEffect, OwnKind, Placement, Rgb,
    SceneSpec, SignalBus, ZoneInfo, ZoneLayout,
};
use proptest::collection::vec;
use proptest::prelude::*;
use proptest::sample::{Index, select};
use serde_json::{Map, Value, json};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

/// The system allocator, counting the bytes each thread has allocated.
struct Meter;

thread_local! {
    static LIVE: Cell<isize> = const { Cell::new(0) };
    static PEAK: Cell<isize> = const { Cell::new(0) };
}

fn note(delta: isize) {
    // `try_with`: a thread being torn down may still free memory.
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

// ---------------------------------------------------------------------------
// The devices scenes are drawn on
// ---------------------------------------------------------------------------

const DEVICE_IDS: &[&str] = &["strip", "ram-1", "ram-2", "keys", "fan", "gone"];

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

/// A strip, two memory sticks (a group), a small keyboard matrix and a fan ring;
/// scenes also name a device that isn't connected ("gone").
fn devices() -> Vec<EngineDevice> {
    let keys = ZoneLayout::Matrix {
        width: 4,
        height: 2,
        map: vec![
            Some(0),
            Some(1),
            Some(2),
            None,
            Some(3),
            Some(4),
            Some(5),
            Some(6),
        ],
    };
    vec![
        device(
            "strip",
            DeviceKind::LedStrip,
            vec![ZoneInfo::new("strip", 24, ZoneLayout::Linear)],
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
            "keys",
            DeviceKind::Keyboard,
            vec![ZoneInfo::new("keys", 7, keys)],
        ),
        device(
            "fan",
            DeviceKind::Fan,
            vec![
                ZoneInfo::new("ring", 12, ZoneLayout::Ring),
                ZoneInfo::new("hub", 1, ZoneLayout::Single),
            ],
        ),
    ]
}

fn engine() -> Engine {
    let mut e = Engine::new();
    e.set_devices(devices());
    e
}

// ---------------------------------------------------------------------------
// Scenes
// ---------------------------------------------------------------------------

/// How far generated values stray from what the website would write.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Values {
    /// Valid values within each parameter's range.
    Tame,
    /// Valid types, and numbers out to the limits of an `f32`.
    Extreme,
    /// Anything: wrong types, unknown names, out-of-range numbers.
    Wild,
}

/// Numbers for a field whose example value is `example`: whole numbers where the
/// example is one (the field may be an integer), within the parameter's range when
/// it has one, and with [`Values::Extreme`] or [`Values::Wild`] beyond it, out past
/// what an `f32` holds (`1e39` reads as infinity, which a scene must refuse).
fn number(
    example: Option<&Value>,
    range: (Option<f32>, Option<f32>),
    values: Values,
) -> BoxedStrategy<Value> {
    let (lo, hi) = (
        range.0.unwrap_or(-1e4) as f64,
        range.1.unwrap_or(1e4) as f64,
    );
    let (lo, hi) = if lo < hi { (lo, hi) } else { (-1e4, 1e4) };
    let whole = example.is_some_and(|v| v.is_u64() || v.is_i64());
    let tame = if whole {
        (lo.ceil().max(-1e6) as i64..=hi.floor().min(1e6) as i64)
            .prop_map(Value::from)
            .boxed()
    } else {
        prop_oneof![3 => (lo..=hi).prop_map(Value::from), 1 => select(vec![lo, hi, 0.0f64.clamp(lo, hi)]).prop_map(Value::from)]
            .boxed()
    };
    let far: Vec<f64> = if whole {
        vec![hi * 10.0 + 1.0, 65_535.0, 4_294_967_295.0, lo.min(0.0)]
    } else {
        vec![1e30, -1e30, 3e38, -3e38, 1e39, -1e39, 1e-30, -1e-30, hi * 1e3, lo * 1e3]
    };
    let far = select(far).prop_map(move |v| {
        if whole {
            Value::from(v as i64)
        } else {
            Value::from(v)
        }
    });
    match values {
        Values::Tame => tame,
        Values::Extreme => prop_oneof![2 => tame, 1 => far].boxed(),
        Values::Wild => prop_oneof![
            4 => tame,
            1 => far,
            1 => select(vec![1e30, -1e30, 3e38, 1e-30, 0.5, -1.0]).prop_map(Value::from),
            1 => any::<i64>().prop_map(Value::from),
        ]
        .boxed(),
    }
}

fn any_number(values: Values) -> BoxedStrategy<Value> {
    number(None, (None, None), values)
}

fn color(values: Values) -> BoxedStrategy<Value> {
    let valid = "#[0-9a-fA-F]{6}".prop_map(Value::String);
    if values == Values::Wild {
        prop_oneof![
            4 => valid,
            1 => ".{0,9}".prop_map(Value::String),
            1 => (0u8..=255, 0u8..=255, 0u8..=255).prop_map(|(r, g, b)| json!([r, g, b])),
        ]
        .boxed()
    } else {
        valid.boxed()
    }
}

fn binding(values: Values) -> impl Strategy<Value = Value> {
    let pair = move || {
        if values == Values::Wild {
            vec(any_number(values), 0..3).prop_map(Value::Array).boxed()
        } else {
            (any_number(values), any_number(values))
                .prop_map(|(a, b)| json!([a, b]))
                .boxed()
        }
    };
    (
        select(vec!["cpu.temp", "gpu.load", "audio.level", "nothing.here", ""]),
        pair(),
        pair(),
        number(None, (Some(0.0), Some(10.0)), values),
    )
        .prop_map(|(signal, input, output, smoothing)| {
            json!({ "signal": signal, "input": input, "output": output, "smoothing": smoothing })
        })
}

/// One of `options`, or with [`Values::Wild`] any text.
fn choice(options: Vec<String>, values: Values) -> BoxedStrategy<Value> {
    if values == Values::Wild {
        prop_oneof![4 => select(options).prop_map(Value::String), 1 => ".{0,8}".prop_map(Value::String)].boxed()
    } else {
        select(options).prop_map(Value::String).boxed()
    }
}

/// A value for parameter `p`, whose example value is `example`.
fn param_value(p: &ParamInfo, example: Option<&Value>, values: Values) -> BoxedStrategy<Value> {
    let range = (p.min, p.max);
    match p.kind {
        ParamKind::Color => color(values),
        ParamKind::Colors => vec(color(values), 0..6).prop_map(Value::Array).boxed(),
        ParamKind::Number => number(example, range, values),
        ParamKind::Monitor => number(Some(&json!(0)), (Some(0.0), Some(3.0)), values),
        ParamKind::Bindable => {
            prop_oneof![3 => number(example, range, values), 1 => binding(values)].boxed()
        }
        ParamKind::Palette => {
            let presets: Vec<String> = candela_core::palette::PRESETS
                .iter()
                .map(|n| n.to_string())
                .collect();
            let stop = (number(None, (Some(0.0), Some(1.0)), values), color(values))
                .prop_map(|(pos, color)| json!({ "pos": pos, "color": color }));
            prop_oneof![
                choice(presets, values),
                vec(stop, 0..6).prop_map(Value::Array)
            ]
            .boxed()
        }
        ParamKind::Choice => choice(p.options.iter().map(|o| o.to_string()).collect(), values),
        ParamKind::Bool => any::<bool>().prop_map(Value::Bool).boxed(),
        ParamKind::AudioSource => prop_oneof![
            Just(json!({ "kind": "default_output" })),
            Just(json!({ "kind": "input", "id": "{0.0.1.00000000}.{mic}", "name": "Microphone" })),
            Just(json!({ "kind": "app", "exe": "spotify.exe" })),
        ]
        .boxed(),
        ParamKind::LedOrder => vec((0u32..64, 0u32..64).prop_map(|(from, to)| json!([from, to])), 0..6)
            .prop_map(Value::Array)
            .boxed(),
        ParamKind::EdgeMap => {
            let edges = ["top", "bottom", "left", "right"]
                .map(String::from)
                .to_vec();
            vec(
                (
                    select(DEVICE_IDS.to_vec()),
                    (0u32..3, 0u32..40),
                    proptest::option::of(0u32..40),
                    choice(edges, values),
                    (
                        number(None, (Some(0.0), Some(1.0)), values),
                        number(None, (Some(0.0), Some(1.0)), values),
                    ),
                )
                    .prop_map(
                        |(device, (zone, first), count, edge, (start, end))| {
                            json!({ "device": device, "zone": zone, "first": first, "count": count,
                                "edge": edge, "start": start, "end": end })
                        },
                    ),
                0..4,
            )
            .prop_map(Value::Array)
            .boxed()
        }
    }
}

/// Any effect of the catalogue, each parameter either its example's value or any
/// value of its kind.
fn effect(values: Values) -> impl Strategy<Value = Value> {
    select(catalog().into_iter().map(|e| e.kind).collect::<Vec<_>>()).prop_flat_map(move |kind| {
        let info = catalog().into_iter().find(|e| e.kind == kind).unwrap();
        let example = serde_json::to_value(&info.example).unwrap();
        let params: Vec<BoxedStrategy<Option<(String, Value)>>> = info
            .params
            .iter()
            .map(|p| {
                let key = p.key.to_string();
                let value = param_value(p, example.get(p.key), values);
                proptest::option::weighted(0.7, value.prop_map(move |v| (key.clone(), v))).boxed()
            })
            .collect();
        params.prop_map(move |changes| {
            let mut e = example.clone();
            for (key, value) in changes.into_iter().flatten() {
                e[key] = value;
            }
            e
        })
    })
}

fn layer(values: Values) -> impl Strategy<Value = Value> {
    let blends = ["normal", "add", "multiply", "screen", "lighten", "darken"]
        .map(String::from)
        .to_vec();
    (
        effect(values),
        (".{0,8}", any::<bool>(), any::<bool>()),
        choice(blends, values),
        prop_oneof![2 => number(None, (Some(0.0), Some(1.0)), values), 1 => binding(values)],
        proptest::option::of(vec(select(DEVICE_IDS.to_vec()), 0..3)),
        proptest::option::of(vec(0u16..4, 0..3)),
        proptest::option::of(vec((0u32..40, 0u32..40).prop_map(|(a, b)| [a, b]), 0..3)),
    )
        .prop_map(|(effect, (name, enabled, accent), blend, opacity, devices, zones, leds)| {
            let mut l = json!({ "name": name, "enabled": enabled, "effect": effect, "blend": blend, "opacity": opacity, "accent": accent });
            if let Some(d) = devices {
                l["devices"] = json!(d);
            }
            if let Some(z) = zones {
                l["zones"] = json!(z);
            }
            if let Some(leds) = leds {
                l["leds"] = json!(leds);
            }
            l
        })
}

fn own_scene(values: Values) -> impl Strategy<Value = Value> {
    (vec(layer(values), 0..3), any::<bool>())
        .prop_map(|(layers, over_linked)| json!({ "layers": layers, "over_linked": over_linked }))
}

/// A whole scene: linked layers, reactions (War Thunder's, some dropped), devices
/// with effects of their own and a group.
fn scene(values: Values) -> impl Strategy<Value = Value> {
    let reactions = serde_json::to_value(candela_core::scene::war_thunder_reactions()).unwrap()
        .as_array()
        .cloned()
        .unwrap_or_default();
    (
        vec(layer(values), 0..4),
        proptest::sample::subsequence(reactions.clone(), 0..=reactions.len()),
        vec((select(DEVICE_IDS.to_vec()), own_scene(values)), 0..3),
        proptest::option::of((select(vec!["memory", "lights"]), own_scene(values))),
    )
        .prop_map(|(layers, reactions, devices, group)| {
            let devices: Map<String, Value> = devices
                .into_iter()
                .map(|(id, s)| (id.to_string(), s))
                .collect();
            let mut s = json!({ "layers": layers, "reactions": reactions, "devices": devices });
            if let Some((id, g)) = group {
                let mut groups = Map::new();
                groups.insert(id.to_string(), g);
                s["groups"] = Value::Object(groups);
            }
            s
        })
}

// ---------------------------------------------------------------------------
// Damage
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
enum Damage {
    Replace(Value),
    Remove,
    Add(String, Value),
}

fn junk() -> impl Strategy<Value = Value> {
    let leaf = prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::Bool),
        any_number(Values::Wild),
        ".{0,10}".prop_map(Value::String),
        color(Values::Wild),
    ];
    leaf.prop_recursive(3, 24, 4, |inner| {
        prop_oneof![
            vec(inner.clone(), 0..4).prop_map(Value::Array),
            vec(("[a-z_]{1,8}", inner), 0..4)
                .prop_map(|kv| Value::Object(kv.into_iter().collect())),
        ]
    })
}

fn damage() -> impl Strategy<Value = Damage> {
    prop_oneof![
        junk().prop_map(Damage::Replace),
        Just(Damage::Remove),
        (
            select(vec![
                "type", "speed", "color", "colors", "palette", "layers", "effect", "leds", "zones",
                "x"
            ]),
            junk()
        )
            .prop_map(|(k, v)| Damage::Add(k.to_string(), v)),
    ]
}

/// The JSON pointers of every value in `v`, `v` itself first.
fn pointers(v: &Value, at: String, out: &mut Vec<String>) {
    out.push(at.clone());
    match v {
        Value::Object(m) => {
            for (k, x) in m {
                pointers(
                    x,
                    format!("{at}/{}", k.replace('~', "~0").replace('/', "~1")),
                    out,
                );
            }
        }
        Value::Array(a) => {
            for (i, x) in a.iter().enumerate() {
                pointers(x, format!("{at}/{i}"), out);
            }
        }
        _ => {}
    }
}

fn apply(doc: &mut Value, at: Index, d: Damage) {
    let mut all = Vec::new();
    pointers(doc, String::new(), &mut all);
    let target = all[at.index(all.len())].clone();
    match d {
        Damage::Replace(v) => {
            if let Some(slot) = doc.pointer_mut(&target) {
                *slot = v;
            }
        }
        Damage::Remove => {
            let Some((parent, last)) = target.rsplit_once('/') else {
                *doc = Value::Null;
                return;
            };
            match doc.pointer_mut(parent) {
                Some(Value::Object(m)) => {
                    m.remove(&last.replace("~1", "/").replace("~0", "~"));
                }
                Some(Value::Array(a)) => {
                    if let Ok(i) = last.parse::<usize>() {
                        a.remove(i);
                    }
                }
                _ => {}
            }
        }
        Damage::Add(k, v) => {
            if let Some(Value::Object(m)) = doc.pointer_mut(&target) {
                m.insert(k, v);
            }
        }
    }
}

fn damaged_scene() -> impl Strategy<Value = Value> {
    (scene(Values::Wild), vec((any::<Index>(), damage()), 0..4)).prop_map(|(mut s, damage)| {
        for (at, d) in damage {
            apply(&mut s, at, d);
        }
        s
    })
}

// ---------------------------------------------------------------------------
// Properties
// ---------------------------------------------------------------------------

/// One effect of a device's own of each kind, taking up to `colours` colours.
fn own_effects(colours: usize) -> Vec<OwnEffect> {
    use OwnKind::*;
    [Breathing, Flashing, Cycle, RainbowWave, Wave, Chase, Twinkle, Fire]
        .map(|kind| OwnEffect::new(format!("{kind:?}"), kind, colours))
        .into()
}

/// Loads `text` as the engine would: parse, then `set_scene` over the starter
/// scene. Checks that a refusal keeps the starter, that an accepted scene renders
/// every device's LEDs, in an accent colour too, that the accent changes neither
/// which scenes are taken nor the scene itself, and that what a device would play of
/// its own effects in its place is something a driver can take.
fn load(text: &str) -> Result<(), TestCaseError> {
    let Ok(scene) = serde_json::from_str::<SceneSpec>(text) else {
        return Ok(());
    };
    let mut e = engine();
    e.set_scene(SceneSpec::starter()).unwrap();
    let mut accented = engine();
    accented.set_accent(Some(Rgb::new(10, 132, 255)));
    let taken = accented.set_scene(scene.clone()).is_ok();
    match e.set_scene(scene.clone()) {
        Err(msg) => {
            prop_assert!(!taken, "only taken in the accent: {}", msg);
            prop_assert!(!msg.trim().is_empty());
            prop_assert_eq!(
                e.scene(),
                &SceneSpec::starter(),
                "a refused scene leaves the running one"
            );
        }
        Ok(()) => {
            let signals = SignalBus::new();
            for (i, dt) in [0.0f32, 0.016, 0.5].into_iter().enumerate() {
                e.render(i as f64 * 0.5, dt, &signals);
            }
            let mut out = Vec::new();
            for (i, d) in devices().iter().enumerate() {
                e.device_frame(i, &mut out);
                let leds: usize = d.zones.iter().map(|z| z.led_count).sum();
                prop_assert_eq!(out.len(), leds, "device {}", d.id);
            }
            prop_assert!(taken, "refused in the accent");
            prop_assert_eq!(accented.scene(), &scene);
            accented.render(0.0, 0.016, &signals);
            e.set_accent(accented.accent());
            prop_assert_eq!(e.drawn_scene(), accented.drawn_scene());
            for i in 0..devices().len() {
                prop_assert!(e.one_colour(i).is_some(), "the accent at least");
                for most in [0, 1, 3] {
                    let own = own_effects(most);
                    let Some(play) = e.own_play(i, &own) else {
                        continue;
                    };
                    prop_assert!(own.iter().any(|o| o.id == play.id), "{:?}", play);
                    prop_assert!(play.colours.len() <= most, "{:?}", play);
                    prop_assert_eq!(play.colours.is_empty(), most == 0, "{:?}", play);
                    prop_assert!((0.05..=3600.0).contains(&play.round), "{:?}", play);
                    prop_assert!((0.0..=1.0).contains(&play.brightness), "{:?}", play);
                }
            }
            e.set_accent(None);
            prop_assert_eq!(e.drawn_scene(), &scene);
        }
    }
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 256,
        ..ProptestConfig::default()
    })]

    #[test]
    fn the_engine_takes_any_scene(scene in prop_oneof![scene(Values::Extreme), damaged_scene()]) {
        load(&scene.to_string())?;
    }

    #[test]
    fn any_text_is_refused_or_loaded(text in ".{0,64}") {
        load(&text)?;
    }

    #[test]
    fn loading_takes_memory_in_proportion(scene in prop_oneof![scene(Values::Extreme), damaged_scene()]) {
        let text = scene.to_string();
        let mut e = engine();
        let (_, top) = peak(|| {
            if let Ok(s) = serde_json::from_str::<SceneSpec>(&text) {
                let _ = e.set_scene(s);
            }
        });
        prop_assert!(top <= 1024 * text.len() + (1 << 20), "{} bytes of JSON took {top}", text.len());
    }

    #[test]
    fn a_scene_that_loads_saves_and_loads_unchanged(scene in scene(Values::Tame)) {
        let parsed = serde_json::from_str::<SceneSpec>(&scene.to_string());
        prop_assert!(parsed.is_ok(), "{:?}", parsed);
        let parsed = parsed.unwrap();
        let mut e = engine();
        if e.set_scene(parsed.clone()).is_ok() {
            let saved = serde_json::to_string(&parsed).unwrap();
            let again = serde_json::from_str::<SceneSpec>(&saved);
            prop_assert_eq!(again.as_ref().ok(), Some(&parsed), "saved as {}", saved);
        }
    }

    /// Extreme numbers, out past what an `f32` holds: a number that reads as
    /// infinity would be saved as `null` and break the next start, so a scene with
    /// one is refused (parsing it, or by the engine); whatever the engine takes
    /// saves and loads unchanged.
    #[test]
    fn a_scene_with_extreme_numbers_is_refused_or_saves_unchanged(scene in scene(Values::Extreme)) {
        let Ok(parsed) = serde_json::from_str::<SceneSpec>(&scene.to_string()) else {
            return Ok(());
        };
        let mut e = engine();
        if e.set_scene(parsed.clone()).is_ok() {
            let saved = serde_json::to_string(&parsed).unwrap();
            let again = serde_json::from_str::<SceneSpec>(&saved);
            prop_assert_eq!(again.as_ref().ok(), Some(&parsed), "saved as {}", saved);
        }
    }
}

/// Every effect's example, as the catalogue gives it, loads and renders.
#[test]
fn every_catalogue_example_loads() {
    for info in catalog() {
        let layer =
            json!({ "name": info.kind, "effect": serde_json::to_value(&info.example).unwrap() });
        let text = json!({ "layers": [layer] }).to_string();
        let mut e = engine();
        let scene: SceneSpec = serde_json::from_str(&text).unwrap();
        e.set_scene(scene)
            .unwrap_or_else(|err| panic!("{}: {err}", info.kind));
        e.render(0.0, 0.016, &SignalBus::new());
    }
}
