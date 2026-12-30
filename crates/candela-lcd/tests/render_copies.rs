//! What a dashboard frame costs in memory: a picture that didn't change copies no
//! frame, a changed one a single frame (the one handed out). Allocations are counted
//! per thread by this binary's allocator, so the file is a test binary of its own.
//!
//! The timings behind the change (an optimised build of this crate):
//!
//! ```text
//! cargo test -p candela-lcd --test render_copies \
//!     --config 'profile.dev.package.candela-lcd.opt-level=3' -- --ignored --nocapture
//! ```

use candela_lcd::LcdShape;
use candela_lcd::render::{Renderer, defaults};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

struct Counting;

thread_local! {
    static ALLOCATED: Cell<usize> = const { Cell::new(0) };
}

fn count(bytes: usize) {
    let _ = ALLOCATED.try_with(|n| n.set(n.get() + bytes));
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count(layout.size());
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        count(layout.size());
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        count(new_size);
        unsafe { System.realloc(ptr, layout, new_size) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static COUNTING: Counting = Counting;

/// Bytes `f` allocated on this thread.
fn allocated<T>(f: impl FnOnce() -> T) -> (T, usize) {
    let before = ALLOCATED.with(Cell::get);
    let out = f();
    (out, ALLOCATED.with(Cell::get) - before)
}

fn renderer(preset: &str, w: u32, h: u32) -> Renderer {
    let layout = defaults::presets()
        .into_iter()
        .find(|p| p.id == preset)
        .expect("preset")
        .layout;
    Renderer::new(w, h, LcdShape::Rectangle, layout).unwrap()
}

fn values(temp: f32) -> BTreeMap<String, f32> {
    [
        ("cpu.temp", temp),
        ("gpu.temp", temp + 5.0),
        ("cpu.load", 37.0),
        ("gpu.load", 81.0),
        ("mem.load", 44.0),
        ("cpu.power", 120.0),
        ("gpu.power", 310.0),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v))
    .collect()
}

#[test]
fn an_unchanged_frame_copies_nothing_and_a_changed_one_once() {
    let (w, h) = (480, 480);
    let frame = (w * h * 4) as usize;
    let mut r = renderer("square_tiles", w, h);
    let t = Duration::from_secs(10);
    assert!(r.render_changed_at(&values(50.0), t).is_some());
    // Same values, same time: the same picture.
    let (same, bytes) = allocated(|| r.render_changed_at(&values(50.0), t));
    assert!(same.is_none());
    // Drawing itself takes about a fifth of a frame (text, paths).
    assert!(
        bytes < frame / 2,
        "an unchanged frame allocated {bytes} bytes"
    );
    // A new value: one frame's worth for the frame handed out, no second copy.
    let (changed, bytes) =
        allocated(|| r.render_changed_at(&values(80.0), t + Duration::from_secs(2)));
    let changed = changed.expect("a new picture");
    assert!(
        bytes < frame + frame / 2,
        "a changed frame allocated {bytes} bytes"
    );
    // What comes out is what a plain render draws.
    let mut fresh = renderer("square_tiles", w, h);
    fresh.render_at(&values(50.0), t);
    let again = fresh.render_at(&values(80.0), t + Duration::from_secs(2));
    assert_eq!(changed.rgba(), again.rgba());
    // After `invalidate` the same picture goes out again, once.
    r.invalidate();
    let t2 = t + Duration::from_secs(2);
    assert!(r.render_changed_at(&values(80.0), t2).is_some());
    assert!(r.render_changed_at(&values(80.0), t2).is_none());
}

/// Prints the time per frame; run with `--ignored --nocapture` (see the top).
#[test]
#[ignore]
fn timings() {
    for (preset, w, h) in [("square_tiles", 480, 480), ("tall_panel", 1080, 2288)] {
        let mut r = renderer(preset, w, h);
        let t = Duration::from_secs(10);
        r.render_changed_at(&values(50.0), t);
        let n = if w > 500 { 50 } else { 300 };
        let (start, mut bytes) = (Instant::now(), 0);
        for _ in 0..n {
            let (f, b) = allocated(|| r.render_changed_at(&values(50.0), t));
            assert!(f.is_none());
            bytes += b;
        }
        let same = start.elapsed() / n;
        let same_bytes = bytes / n as usize;
        let (start, mut bytes) = (Instant::now(), 0);
        for i in 0..n {
            let at = t + Duration::from_millis(100 * (i as u64 + 1));
            let (f, b) = allocated(|| r.render_changed_at(&values(40.0 + (i % 40) as f32), at));
            assert!(f.is_some());
            bytes += b;
        }
        let changed = start.elapsed() / n;
        let changed_bytes = bytes / n as usize;
        println!(
            "{preset} {w}x{h}: unchanged {same:?} ({same_bytes} bytes), changed {changed:?} ({changed_bytes} bytes) per frame"
        );
    }
}
