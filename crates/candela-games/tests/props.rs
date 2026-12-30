//! Property tests of the parsers here that read untrusted input:
//!
//! - the game libraries' wire decoder (`chroma::wire`), which reads any UDP datagram sent to
//!   the service's port: it never panics, never allocates (messages borrow from
//!   the datagram), and what it accepts encodes back to the same bytes;
//! - a Corsair game's requests (`corsair`), from the pipes any program can open: never
//!   a panic, always a reply that is JSON and fits a message, and memory in proportion
//!   to the request;
//! - adapter definitions (`validate_adapter`), from files and the website: never a
//!   panic, the same verdict every time, and memory in proportion to the input plus
//!   the budget all of an adapter's regular expressions share;
//! - games' key files (`keys::read`), which any program of the user's may write: never
//!   a panic, and memory in proportion to the file.
//!
//! The test binary counts allocations per thread ([`Meter`]).

use candela_games::chroma::wire::{self, Device, EFFECT_CELL, EffectKind, Library, MAX_MESSAGE, MAX_NAME, Message};
use candela_games::corsair;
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

/// Runs `f`, and tells the most it had allocated at once on this thread (what it
/// returns included).
fn peak<T>(f: impl FnOnce() -> T) -> (T, usize) {
    let base = LIVE.with(Cell::get);
    PEAK.with(|p| p.set(base));
    let out = f();
    let top = PEAK.with(Cell::get) - base;
    (out, top.max(0) as usize)
}

// ---------------------------------------------------------------------------
// Game libraries' datagrams
// ---------------------------------------------------------------------------

/// A message as a library means to send it.
#[derive(Clone, Debug)]
enum Sent {
    Hello(String, String),
    Bye,
    Frame(Device, u8, u8, Vec<u8>),
    Event(String),
    /// Device, rows, columns, kind, interval, duration, cells.
    Effect(Device, u8, u8, EffectKind, u32, u32, Vec<u8>),
    Stop(Device, u8, u8, Vec<u8>),
    StopAll,
}

impl Sent {
    fn message(&self) -> Message<'_> {
        match self {
            Sent::Hello(title, exe) => Message::Hello { title, exe },
            Sent::Bye => Message::Bye,
            Sent::Frame(device, rows, cols, rgb) => Message::Frame {
                device: *device,
                rows: *rows,
                cols: *cols,
                rgb,
            },
            Sent::Event(name) => Message::Event { name },
            Sent::Effect(device, rows, cols, kind, interval_ms, duration_ms, cells) => Message::Effect {
                device: *device,
                rows: *rows,
                cols: *cols,
                kind: *kind,
                interval_ms: *interval_ms,
                duration_ms: *duration_ms,
                cells,
            },
            Sent::Stop(device, rows, cols, cells) => Message::Stop {
                device: *device,
                rows: *rows,
                cols: *cols,
                cells,
            },
            Sent::StopAll => Message::StopAll,
        }
    }

    /// What the service should read: texts cut to [`MAX_NAME`] bytes, a frame of a
    /// size its device doesn't take as "nothing shown" (0 × 0), colours cut or
    /// padded with black to the frame's size. Effects and stops likewise, their cells
    /// marked 0 or 1 and an effect's interval at least 1.
    fn received(&self) -> Sent {
        let clip = |s: &str| wire::clip(s, MAX_NAME).to_string();
        let sized = |device: &Device, rows: u8, cols: u8, bytes: &[u8], each: usize| {
            let (rows, cols) = if device.accepts(rows, cols) { (rows, cols) } else { (0, 0) };
            let mut bytes = bytes.to_vec();
            bytes.resize(rows as usize * cols as usize * each, 0);
            (rows, cols, bytes)
        };
        match self {
            Sent::Hello(title, exe) => Sent::Hello(clip(title), clip(exe)),
            Sent::Bye => Sent::Bye,
            Sent::Frame(device, rows, cols, rgb) => {
                let (rows, cols, rgb) = sized(device, *rows, *cols, rgb, 3);
                Sent::Frame(*device, rows, cols, rgb)
            }
            Sent::Event(name) => Sent::Event(clip(name)),
            Sent::Effect(device, rows, cols, kind, interval, duration, cells) => {
                let (rows, cols, mut cells) = sized(device, *rows, *cols, cells, EFFECT_CELL);
                cells.chunks_exact_mut(EFFECT_CELL).for_each(|c| c[0] = c[0].min(1));
                Sent::Effect(*device, rows, cols, *kind, (*interval).max(1), *duration, cells)
            }
            Sent::Stop(device, rows, cols, cells) => {
                let (rows, cols, mut cells) = sized(device, *rows, *cols, cells, 1);
                cells.iter_mut().for_each(|c| *c = (*c).min(1));
                Sent::Stop(*device, rows, cols, cells)
            }
            Sent::StopAll => Sent::StopAll,
        }
    }
}

/// Any text, often longer than [`MAX_NAME`] bytes.
fn text() -> impl Strategy<Value = String> {
    ".{0,160}"
}

/// A device, a size (mostly one it takes) and about as many bytes as that needs with
/// `each` per cell.
fn cells(each: usize) -> impl Strategy<Value = (Device, u8, u8, Vec<u8>)> {
    select(Device::ALL.to_vec()).prop_flat_map(move |device| {
        let mut sizes = device.sizes().to_vec();
        sizes.extend([(0, 0), (1, 1)]);
        let size = prop_oneof![3 => select(sizes), 1 => (0u8..30, 0u8..30)];
        size.prop_flat_map(move |(rows, cols)| {
            let n = rows as usize * cols as usize * each;
            vec(any::<u8>(), 0..n + 7).prop_map(move |bytes| (device, rows, cols, bytes))
        })
    })
}

fn effect() -> impl Strategy<Value = Sent> {
    (cells(EFFECT_CELL), select(EffectKind::ALL.to_vec()), 0u32..5000, any::<u32>())
        .prop_map(|((d, r, c, cells), kind, interval, duration)| Sent::Effect(d, r, c, kind, interval, duration, cells))
}

fn sent() -> impl Strategy<Value = Sent> {
    prop_oneof![
        (text(), text()).prop_map(|(title, exe)| Sent::Hello(title, exe)),
        Just(Sent::Bye),
        cells(3).prop_map(|(d, r, c, rgb)| Sent::Frame(d, r, c, rgb)),
        text().prop_map(Sent::Event),
        effect(),
        cells(1).prop_map(|(d, r, c, cells)| Sent::Stop(d, r, c, cells)),
        Just(Sent::StopAll),
    ]
}

fn library() -> impl Strategy<Value = Library> {
    select(Library::ALL.to_vec())
}

/// Datagrams: random bytes, and the start of a real message followed by random
/// bytes, so the decoder gets past its first checks.
fn datagram() -> impl Strategy<Value = Vec<u8>> {
    prop_oneof![
        vec(any::<u8>(), 0..MAX_MESSAGE + 64),
        (library(), any::<u32>(), 0u8..9, vec(any::<u8>(), 0..1000)).prop_map(|(library, pid, kind, body)| {
            let mut d = library.magic().to_vec();
            d.extend_from_slice(&pid.to_le_bytes());
            d.push(kind);
            d.extend_from_slice(&body);
            d
        }),
    ]
}

/// Decodes `data` checking that nothing is allocated, and that an accepted
/// datagram encodes back to the same bytes.
fn check_datagram(data: &[u8]) -> Result<(), TestCaseError> {
    let (accepted, top) = peak(|| wire::decode(data).is_ok());
    prop_assert_eq!(top, 0, "decoding {} bytes allocated", data.len());
    if accepted {
        let (library, pid, msg) = wire::decode(data).unwrap();
        let mut again = Vec::new();
        wire::encode(library, pid, &msg, &mut again);
        prop_assert_eq!(&again[..], data, "accepted bytes encode back unchanged");
    }
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 512,
        ..ProptestConfig::default()
    })]

    #[test]
    fn messages_arrive_as_sent(library in library(), pid: u32, s in sent()) {
        let mut out = Vec::new();
        wire::encode(library, pid, &s.message(), &mut out);
        prop_assert!(out.len() <= MAX_MESSAGE, "{} bytes", out.len());
        let want = s.received();
        prop_assert_eq!(wire::decode(&out), Ok((library, pid, want.message())));
    }

    #[test]
    fn any_datagram_is_read_or_refused_without_allocating(data in datagram()) {
        check_datagram(&data)?;
    }

    #[test]
    fn damaged_messages_are_read_or_refused_without_allocating(
        library in library(),
        pid: u32,
        s in sent(),
        damage in vec((any::<Index>(), any::<u8>()), 0..4),
        cut in any::<Index>(),
        truncate: bool,
        extra in vec(any::<u8>(), 0..4),
    ) {
        let mut data = Vec::new();
        wire::encode(library, pid, &s.message(), &mut data);
        for (at, byte) in &damage {
            let i = at.index(data.len());
            data[i] = *byte;
        }
        if truncate {
            data.truncate(cut.index(data.len()));
        }
        data.extend_from_slice(&extra);
        check_datagram(&data)?;
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 64, ..ProptestConfig::default() })]

    /// Any messages, at any times: the hub never panics, and a frame, effects
    /// included, costs it little memory.
    #[test]
    fn the_hub_takes_any_messages(messages in vec((library(), 0u32..3, sent(), 0u64..2000), 1..40)) {
        let hub = candela_games::chroma::ChromaHub::new();
        let mut now = std::time::Instant::now();
        for (library, pid, s, wait) in &messages {
            now += std::time::Duration::from_millis(*wait);
            let mut data = Vec::new();
            wire::encode(*library, *pid, &s.message(), &mut data);
            prop_assert_eq!(hub.datagram(&data, now), Ok(()));
            let (frame, top) = peak(|| hub.current_at(now, Some(0), &|_| false));
            prop_assert!(frame.is_none_or(|f| !f.is_empty()));
            prop_assert!(top < 8192, "{top} bytes for a frame");
        }
        prop_assert!(hub.status(None, &|_| false, now).len() <= 9);
    }
}

// ---------------------------------------------------------------------------
// Adapter definitions
// ---------------------------------------------------------------------------

/// The keys adapter definitions use (top level, signals, events, conditions).
const KEYS: &[&str] = &[
    "id",
    "name",
    "description",
    "type",
    "enabled",
    "process",
    "in_match",
    "detail",
    "stale_ms",
    "signals",
    "events",
    "url",
    "urls",
    "interval_ms",
    "timeout_ms",
    "token",
    "bind",
    "command",
    "cwd",
    "env",
    "path",
    "scale",
    "offset",
    "unit",
    "range",
    "when",
    "on",
    "threshold",
    "pattern",
    "cooldown_ms",
    "key",
    "equals",
    "equals_path",
    "matches",
    "not",
];

/// Values that mean something somewhere in a definition.
const WORDS: &[&str] = &[
    "http_poll",
    "http_push",
    "udp_json",
    "script",
    "increase",
    "decrease",
    "change",
    "above",
    "below",
    "match",
    "/",
    "/a",
    "/player/state/health",
    "~1",
    "^live$",
    "(",
    "\\w+",
    "a{2,1}",
    "127.0.0.1:0",
    "0.0.0.0:47000",
    "http://127.0.0.1:8111/state",
    "https://example.com",
    "C:\\x.exe",
    "x",
    "",
];

/// The most all of a definition's regular expressions may take while it is checked:
/// the budget def.rs shares out among them (8 MiB), with what the regex crate needs
/// besides while it compiles one.
const REGEXES: usize = 16 << 20;

fn key() -> impl Strategy<Value = String> {
    prop_oneof![3 => select(KEYS).prop_map(String::from), 1 => "[a-z_]{1,10}"]
}

/// Any JSON, built from the definitions' own words and keys.
fn json() -> impl Strategy<Value = Value> {
    let leaf = prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::Bool),
        any::<i64>().prop_map(Value::from),
        any::<f64>().prop_filter_map("JSON numbers are finite", |f| serde_json::Number::from_f64(
            f
        )
        .map(Value::Number)),
        (-1e4f64..1e4).prop_map(Value::from),
        select(WORDS).prop_map(|w| Value::String(w.to_string())),
        ".{0,16}".prop_map(Value::String),
    ];
    leaf.prop_recursive(5, 96, 8, |inner| {
        prop_oneof![
            vec(inner.clone(), 0..8).prop_map(Value::Array),
            vec((key(), inner), 0..10)
                .prop_map(|kv| Value::Object(kv.into_iter().collect::<Map<_, _>>())),
        ]
    })
}

/// A change to a definition.
#[derive(Clone, Debug)]
enum Damage {
    Replace(Value),
    Remove,
    Add(String, Value),
}

fn damage() -> impl Strategy<Value = Damage> {
    prop_oneof![
        json().prop_map(Damage::Replace),
        Just(Damage::Remove),
        (key(), json()).prop_map(|(k, v)| Damage::Add(k, v)),
    ]
}

/// The JSON pointers of every value in `v`, `v` itself first.
fn pointers(v: &Value, at: String, out: &mut Vec<String>) {
    match v {
        Value::Object(m) => {
            out.push(at.clone());
            for (k, x) in m {
                pointers(
                    x,
                    format!("{at}/{}", k.replace('~', "~0").replace('/', "~1")),
                    out,
                );
            }
        }
        Value::Array(a) => {
            out.push(at.clone());
            for (i, x) in a.iter().enumerate() {
                pointers(x, format!("{at}/{i}"), out);
            }
        }
        _ => out.push(at),
    }
}

fn apply(def: &mut Value, at: Index, d: Damage) {
    let mut all = Vec::new();
    pointers(def, String::new(), &mut all);
    let target = all[at.index(all.len())].clone();
    match d {
        Damage::Replace(v) => {
            if let Some(slot) = def.pointer_mut(&target) {
                *slot = v;
            }
        }
        Damage::Remove => {
            let Some((parent, last)) = target.rsplit_once('/') else {
                *def = Value::Null;
                return;
            };
            match def.pointer_mut(parent) {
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
            if let Some(Value::Object(m)) = def.pointer_mut(&target) {
                m.insert(k, v);
            }
        }
    }
}

/// A template from the website's "new adapter" menu with a few things changed.
fn damaged_template() -> impl Strategy<Value = Value> {
    let templates = candela_games::adapter_templates();
    (select(templates), vec((any::<Index>(), damage()), 1..5)).prop_map(|(mut def, damage)| {
        for (at, d) in damage {
            apply(&mut def, at, d);
        }
        def
    })
}

/// Checks a definition: same answer twice, a message for every refusal, and
/// memory in proportion to its size plus [`REGEXES`] for its regular expressions.
fn check_definition(def: &Value) -> Result<(), TestCaseError> {
    let n = def.to_string().len();
    let (first, top) = peak(|| candela_games::validate_adapter(def));
    let budget = 1024 * n + REGEXES + (1 << 20);
    prop_assert!(top <= budget, "{n} bytes took {top} bytes");
    if let Err(e) = &first {
        prop_assert!(!e.trim().is_empty());
    }
    prop_assert_eq!(candela_games::validate_adapter(def), first);
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 384,
        ..ProptestConfig::default()
    })]

    #[test]
    fn any_json_is_judged_without_panicking(def in json()) {
        check_definition(&def)?;
    }

    #[test]
    fn changed_templates_are_judged_without_panicking(def in damaged_template()) {
        check_definition(&def)?;
    }
}

#[test]
fn every_template_is_a_valid_definition() {
    for t in candela_games::adapter_templates() {
        let id = candela_games::validate_adapter(&t).unwrap_or_else(|e| panic!("{t}: {e}"));
        assert_eq!(Some(id.as_str()), t["id"].as_str());
    }
}

/// `n` match rules with `pattern`, and as many conditions matching it.
fn matching(n: usize, pattern: &str) -> Value {
    let events: Vec<Value> = (0..n)
        .map(|i| {
            json!({ "name": format!("e{i}"), "path": "/a", "on": "match", "pattern": pattern,
                    "when": { "path": "/b", "matches": pattern } })
        })
        .collect();
    json!({ "id": "flood", "type": "http_push", "events": events })
}

/// The definition that made the service allocate 578 MB: 31 KB of JSON with 512
/// rules matching `\w{20}` (about 1.1 MB compiled each). It is refused before a
/// single one is compiled.
#[test]
fn a_flood_of_regular_expressions_is_refused_before_any_is_compiled() {
    let events: Vec<Value> = (0..512)
        .map(|i| json!({ "name": format!("e{i}"), "path": "/a", "on": "match", "pattern": "\\w{20}" }))
        .collect();
    let def = json!({ "id": "flood", "type": "http_push", "events": events });
    assert!((30_000..32_000).contains(&def.to_string().len()), "31 KB as reported");
    let (verdict, top) = peak(|| candela_games::validate_adapter(&def));
    let e = verdict.unwrap_err();
    assert!(e.contains("at most 64 regular expressions") && e.contains("has 512"), "{e}");
    assert!(top < 1 << 20, "took {top} bytes");
}

/// However heavy the patterns, and however many of them up to the cap, a
/// definition's regular expressions stay within the budget they share.
#[test]
fn heavy_regular_expressions_stay_within_their_shared_budget() {
    for pattern in ["\\w{20}", "\\w{5}", "[\\w\\s]+", "(?i)^(kill|death|assist)$", "\\p{L}+\\d*"] {
        for n in [1, 4, 32] {
            let def = matching(n, pattern);
            let (verdict, top) = peak(|| candela_games::validate_adapter(&def));
            assert!(top <= REGEXES, "{n} × 2 × {pattern}: {top} bytes ({verdict:?})");
            if let Err(e) = verdict {
                assert!(e.contains("is too large"), "{n} × 2 × {pattern}: {e}");
            }
        }
    }
    // A pattern this size alone is fine; 64 of them are too large for their share.
    assert!(candela_games::validate_adapter(&matching(1, "\\w{20}")).is_ok());
    let e = candela_games::validate_adapter(&matching(32, "\\w{20}")).unwrap_err();
    assert!(e.contains("is too large"), "{e}");
}

/// The meter counts: a definition's checks do allocate.
#[test]
fn the_meter_sees_allocations() {
    let t = &candela_games::adapter_templates()[0];
    let (r, top) = peak(|| candela_games::validate_adapter(t));
    assert!(r.is_ok() && top > 0);
}

/// One of the requests Corsair's library makes, or another name.
fn corsair_method() -> impl Strategy<Value = String> {
    let names = [
        "CorsiarHandshakeMethod", "CorsairGetDeviceCount", "CorsairGetDeviceInfo", "CorsairGetLedPositions",
        "CorsairGetLedPositionsByDeviceIndex", "CorsairSetLedsColors", "CorsairSetLedsColorsFlushBuffer",
        "CorsairGetLedsColors", "CorsairGetLedsColorsByDeviceIndex", "CorsairGetLedIdForKeyName",
        "InternalAquireAccessMode", "CorsiarReleaseControlMethod", "CorsairSetLayerPriority", "CgSdkSetState",
    ];
    prop_oneof![9 => select(names.to_vec()).prop_map(String::from), 1 => ".{0,40}"]
}

/// A list of colours, mostly well-formed, up to more LEDs than are taken.
fn corsair_colors() -> impl Strategy<Value = Value> {
    let color = || prop_oneof![9 => 0i64..256, 1 => any::<i64>()];
    let id = prop_oneof![8 => 0i64..220, 1 => any::<i64>()];
    let entry = (id, color(), color(), color()).prop_map(|(id, r, g, b)| format!("{id},{r},{g},{b}"));
    prop_oneof![
        8 => vec(entry, 0..200).prop_map(|e| json!(e.join("#"))),
        1 => (0usize..8000).prop_map(|n| json!(vec!["1,2,3,4"; n].join("#"))),
        1 => "[0-9,#-]{0,60}".prop_map(|s| json!(s)),
        1 => json(),
    ]
}

fn corsair_request() -> impl Strategy<Value = String> {
    let index = || prop_oneof![8 => (0i64..4).prop_map(|i| json!(i)), 1 => json()];
    let buffered = vec((index(), corsair_colors()), 0..4)
        .prop_map(|d| Value::from_iter(d.into_iter().map(|(i, c)| json!({ "deviceIndex": i, "ledColors": c }))));
    let request = (corsair_method(), index(), corsair_colors(), buffered, json()).prop_map(|(method, index, colors, buffered, any)| {
        let params = json!({
            "deviceIndex": index, "ledsColors": colors, "ledsColorsByDeviceIndex": buffered,
            "keyName": any, "accessMode": any, "sdkProtocolVersion": any,
        });
        json!({ "method": method, "params": params }).to_string()
    });
    prop_oneof![
        8 => request,
        1 => json().prop_map(|v| v.to_string()),
        1 => vec(any::<u8>(), 0..300).prop_map(|b| corsair::wire::text(&b).into_owned()),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 256,
        ..ProptestConfig::default()
    })]

    /// A connection with any requests: each is answered, and what it lights is a frame
    /// the hub takes.
    #[test]
    fn corsair_requests_are_answered_without_panicking(requests in vec(corsair_request(), 1..8)) {
        let mut session = corsair::Session::default();
        let hub = candela_games::chroma::ChromaHub::new();
        let app = candela_games::chroma::GameApp { source: candela_core::LightingSdk::Corsair, pid: 7, title: "", exe: "" };
        for request in &requests {
            let (answer, top) = peak(|| session.handle(request));
            prop_assert!(top <= 256 * request.len() + (1 << 18), "{} bytes took {top}", request.len());
            prop_assert!(serde_json::from_str::<Value>(&answer.reply).is_ok_and(|v| v.is_object()));
            let message = corsair::wire::encode(&answer.reply);
            let length = corsair::wire::body_len(message[..4].try_into().unwrap());
            prop_assert_eq!(length, Ok(message.len() - 4));
            if let Some(grids) = answer.show {
                hub.show(&app, grids, std::time::Instant::now());
                hub.current(None, &|_| false);
            }
        }
    }

    /// A list that is taken reads the same when written again.
    #[test]
    fn corsair_colors_round_trip(list in corsair_colors()) {
        if let Some(colors) = list.as_str().and_then(corsair::wire::read_colors) {
            let again = corsair::wire::write_colors(colors.iter().copied());
            prop_assert_eq!(corsair::wire::read_colors(&again), Some(colors));
        }
    }
}

// ---------------------------------------------------------------------------
// Games' key files
// ---------------------------------------------------------------------------

/// The samples of each game's file (`fixtures/keys`), to damage.
const KEY_SAMPLES: &[(&str, &[u8])] = &[
    ("war_thunder", include_bytes!("fixtures/keys/war_thunder_machine.blk")),
    ("war_thunder", include_bytes!("fixtures/keys/war_thunder_exported.blk")),
    ("star_citizen", include_bytes!("fixtures/keys/star_citizen_actionmaps.xml")),
    ("star_citizen", include_bytes!("fixtures/keys/star_citizen_exported.xml")),
    ("elite", include_bytes!("fixtures/keys/elite_custom.4.2.binds")),
    ("elite", include_bytes!("fixtures/keys/elite_german.4.2.binds")),
    ("minecraft", include_bytes!("fixtures/keys/minecraft_options.txt")),
    ("factorio", include_bytes!("fixtures/keys/factorio_config.ini")),
];

/// The games with a built-in description.
const KEY_GAMES: [&str; 5] = ["war_thunder", "star_citizen", "elite", "minecraft", "factorio"];

/// Reads `bytes` as `game`'s file: never a panic, a reason for a file that isn't read,
/// and memory in proportion to the file. Beside it a fixed budget: the defaults a file of
/// changes is filled up with are the same whatever the file.
fn check_keys(game: &str, bytes: &[u8]) -> Result<(), TestCaseError> {
    use candela_games::keys;
    // The descriptions are read once, at the first look: not the file's cost.
    let desc = keys::by_id(game).expect("a built-in game");
    let letters = keys::Letters::named("de-DE").expect("a German table");
    let (result, top) = peak(|| keys::read(desc, bytes, &letters));
    prop_assert!(top <= 96 * bytes.len() + (128 << 10), "{top} bytes for {} bytes of {game}", bytes.len());
    match result {
        Ok(k) => prop_assert!(k.unknown == k.unknown_names.len() && k.actions.iter().all(|a| !a.name.is_empty())),
        Err(e) => prop_assert!(!e.text.is_empty() && e.line.is_none_or(|l| l >= 1)),
    }
    Ok(())
}

/// Text made of what the key files' grammars hang on.
fn key_text() -> impl Strategy<Value = String> {
    "[<>/=\"'&;#{}\\[\\]:+ \t\na-zA-Z0-9_.!?-]{0,800}"
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 256, ..ProptestConfig::default() })]

    #[test]
    fn any_bytes_are_read_or_refused_as_a_key_file(game in select(&KEY_GAMES[..]), data in vec(any::<u8>(), 0..2048)) {
        check_keys(game, &data)?;
    }

    #[test]
    fn any_text_is_read_or_refused_as_a_key_file(game in select(&KEY_GAMES[..]), text in key_text()) {
        check_keys(game, text.as_bytes())?;
    }

    #[test]
    fn damaged_key_files_are_read_or_refused(
        sample in select(KEY_SAMPLES),
        damage in vec((any::<Index>(), any::<u8>()), 0..6),
        cut in any::<Index>(),
        truncate: bool,
    ) {
        let (game, bytes) = sample;
        let mut data = bytes.to_vec();
        for (at, byte) in &damage {
            let i = at.index(data.len());
            data[i] = *byte;
        }
        if truncate {
            data.truncate(cut.index(data.len()));
        }
        check_keys(game, &data)?;
    }

    /// Elements in elements, brackets in brackets: the readers stop at a depth, without
    /// running out of stack.
    #[test]
    fn deep_key_files_are_refused_without_overflow(game in select(&KEY_GAMES[..]), depth in 0usize..5000) {
        let xml = format!("{}{}", "<a>".repeat(depth), "</a>".repeat(depth));
        check_keys(game, xml.as_bytes())?;
        let blk = format!("{}{}", "a{".repeat(depth), "}".repeat(depth));
        check_keys(game, blk.as_bytes())?;
    }
}
