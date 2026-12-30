//! Property tests of what this client reads from an OpenRGB server: packet headers
//! and controller descriptions. Whatever the bytes, parsing never panics and
//! allocates in proportion to the bytes received, never to the counts they claim;
//! descriptions survive a trip through every protocol version, and modes the
//! client writes read back as written.
//!
//! The test binary counts allocations per thread ([`Meter`]) to check the second
//! point.

use crate::description::{ControllerDescription, Led, MatrixMap, Mode, Segment, Zone};
use crate::wire::{HEADER_LEN, Header, MAX_PAYLOAD, Reader, WireError};
use proptest::collection::vec;
use proptest::prelude::*;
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

/// What parsing `n` bytes may allocate: a fixed amount per byte (a list may
/// reserve one item per byte left, and items are a few hundred bytes), never
/// anything a claimed count could blow up.
fn budget(n: usize) -> usize {
    1024 * n + 64 * 1024
}

/// Strings as OpenRGB sends them: no NUL (a NUL ends the string on the wire).
fn text() -> impl Strategy<Value = String> {
    "[^\u{0}]{0,12}"
}

fn matrix() -> impl Strategy<Value = MatrixMap> {
    (1u32..4, 1u32..4).prop_flat_map(|(height, width)| {
        vec(any::<u32>(), (height * width) as usize).prop_map(move |map| MatrixMap {
            height,
            width,
            map,
        })
    })
}

/// A mode as a protocol 6 server describes it (no device-specific value).
fn mode() -> impl Strategy<Value = Mode> {
    (text(), any::<[u32; 11]>(), vec(any::<u32>(), 0..4)).prop_map(|(name, v, colors)| Mode {
        name,
        value: 0,
        flags: v[0],
        speed_min: v[1],
        speed_max: v[2],
        brightness_min: v[3],
        brightness_max: v[4],
        colors_min: v[5],
        colors_max: v[6],
        speed: v[7],
        brightness: v[8],
        direction: v[9],
        color_mode: v[10],
        colors,
    })
}

fn segment() -> impl Strategy<Value = Segment> {
    (text(), any::<[u32; 4]>(), proptest::option::of(matrix())).prop_map(|(name, v, matrix)| {
        Segment {
            name,
            segment_type: v[0],
            start: v[1],
            leds_count: v[2],
            matrix,
            flags: v[3],
        }
    })
}

fn zone() -> impl Strategy<Value = Zone> {
    (
        (text(), any::<[u32; 4]>(), 0u32..64),
        proptest::option::of(matrix()),
        vec(segment(), 0..3),
        (any::<i32>(), vec(mode(), 0..2), text()),
    )
        .prop_map(
            |((name, v, leds_count), matrix, segments, (active_mode, modes, display_name))| Zone {
                name,
                zone_type: v[0],
                leds_min: v[1],
                leds_max: v[2],
                leds_count,
                matrix,
                segments,
                flags: v[3],
                active_mode,
                modes,
                display_name,
            },
        )
}

/// A controller as a protocol 6 server describes it.
fn description() -> impl Strategy<Value = ControllerDescription> {
    (
        (
            any::<i32>(),
            proptest::array::uniform6(text()),
            any::<i32>(),
        ),
        (vec(mode(), 0..4), vec(zone(), 0..4)),
        (
            vec(text().prop_map(|name| Led { name, value: 0 }), 0..6),
            vec(any::<u32>(), 0..8),
        ),
        (vec(text(), 0..4), any::<u32>(), text(), "[^\u{0}]{0,64}"),
    )
        .prop_map(
            |(
                (device_type, [name, vendor, description, version, serial, location], active_mode),
                (modes, zones),
                (leds, colors),
                (led_display_names, flags, display_name, configuration),
            )| ControllerDescription {
                device_type,
                name,
                vendor,
                description,
                version,
                serial,
                location,
                active_mode,
                modes,
                zones,
                leds,
                colors,
                led_display_names,
                flags,
                display_name,
                configuration,
            },
        )
}

/// Bytes after a controller-data reply's size field, with a size that matches,
/// so parsing gets past it.
fn sized(body: &[u8]) -> Vec<u8> {
    let mut out = ((body.len() + 4) as u32).to_le_bytes().to_vec();
    out.extend_from_slice(body);
    out
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 512,
        ..ProptestConfig::default()
    })]

    #[test]
    fn any_header_bytes_are_read_or_refused(bytes in vec(any::<u8>(), 0..40)) {
        match Header::decode(&bytes) {
            Ok(h) => {
                prop_assert!(bytes.len() >= HEADER_LEN && bytes[..4] == *b"ORGB" && h.size <= MAX_PAYLOAD);
                prop_assert_eq!(&h.encode()[..], &bytes[..HEADER_LEN]);
            }
            Err(WireError::Truncated(_)) => prop_assert!(bytes.len() < HEADER_LEN),
            Err(WireError::BadMagic(m)) => prop_assert_eq!(&m[..], &bytes[..4]),
            Err(WireError::TooLarge(n)) => prop_assert!(n > MAX_PAYLOAD),
            Err(e) => prop_assert!(false, "unexpected error {}", e),
        }
    }

    #[test]
    fn headers_round_trip(dev_id: u32, pkt_id: u32, size in 0..=MAX_PAYLOAD) {
        let h = Header { dev_id, pkt_id, size };
        prop_assert_eq!(Header::decode(&h.encode()), Ok(h));
    }

    #[test]
    fn any_controller_data_parses_or_fails_within_budget(
        body in vec(any::<u8>(), 0..2048),
        protocol in 0u32..8,
        keep_size in any::<bool>(),
    ) {
        // Mostly with a matching size field, so the claimed counts get read.
        let payload = if keep_size { sized(&body) } else { body };
        let (_, top) = peak(|| ControllerDescription::from_reply(&payload, protocol));
        prop_assert!(top <= budget(payload.len()), "{} bytes allocated {top}", payload.len());
    }

    #[test]
    fn damaged_descriptions_fail_within_budget(
        d in description(),
        protocol in 0u32..=6,
        damage in vec((any::<prop::sample::Index>(), any::<u8>()), 1..6),
        cut in any::<prop::sample::Index>(),
        truncate in any::<bool>(),
    ) {
        let mut payload = d.reply_payload(protocol);
        for (at, byte) in &damage {
            let i = at.index(payload.len());
            payload[i] = *byte;
        }
        if truncate {
            payload.truncate(cut.index(payload.len()));
        }
        // Keep the size field right so the damage is what gets read.
        if payload.len() >= 4 {
            let n = (payload.len() as u32).to_le_bytes();
            payload[..4].copy_from_slice(&n);
        }
        let (_, top) = peak(|| ControllerDescription::from_reply(&payload, protocol));
        prop_assert!(top <= budget(payload.len()), "{} bytes allocated {top}", payload.len());
    }

    #[test]
    fn descriptions_survive_every_protocol_version(d in description(), protocol in 0u32..=6) {
        let once = ControllerDescription::from_reply(&d.reply_payload(protocol), protocol);
        prop_assert!(once.is_ok(), "a server's own description: {:?}", once);
        let once = once.unwrap();
        // What one trip keeps comes back unchanged from the next.
        let twice = ControllerDescription::from_reply(&once.reply_payload(protocol), protocol);
        prop_assert_eq!(twice.as_ref(), Ok(&once));
        // Protocol 6 carries everything a generated description has.
        if protocol == 6 {
            prop_assert_eq!(&once, &d);
        }
    }

    #[test]
    fn modes_the_client_writes_read_back(m in mode(), value: i32, protocol in 0u32..=6) {
        let m = Mode { value, ..m };
        let mut out = Vec::new();
        m.write(protocol, &mut out);
        let mut r = Reader::new(&out);
        let back = Mode::read(&mut r, protocol);
        prop_assert!(r.finish("mode").is_ok());
        let mut want = m.clone();
        if protocol < 3 {
            want.brightness_min = 0;
            want.brightness_max = 0;
            want.brightness = 0;
        }
        if protocol >= 6 {
            want.value = 0;
        }
        prop_assert_eq!(back, Ok(want));
    }
}

/// The budget is meaningful: a few bytes claiming 65535 of everything stay small.
#[test]
fn claimed_counts_do_not_reserve_memory() {
    let mut body = Vec::new();
    body.extend_from_slice(&0i32.to_le_bytes()); // device type
    for _ in 0..6 {
        body.extend_from_slice(&0u16.to_le_bytes()); // empty strings
    }
    body.extend_from_slice(&u16::MAX.to_le_bytes()); // modes
    body.extend_from_slice(&0i32.to_le_bytes()); // active mode
    body.extend_from_slice(&[0; 200]); // a few modes' worth, then the data ends
    let payload = sized(&body);
    let (result, top) = peak(|| ControllerDescription::from_reply(&payload, 1));
    assert!(result.is_err());
    // The meter counts: the parser reserves room for as many modes as bytes are left.
    assert!(top > 0);
    assert!(
        top < 64 * 1024,
        "{top} bytes for a {}-byte payload",
        payload.len()
    );
}
