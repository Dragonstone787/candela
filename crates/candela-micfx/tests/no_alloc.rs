//! `Engine::process` and `OutputEngine::process` don't allocate or free: this
//! test binary's allocator counts every allocation, free and reallocation the
//! test's own thread makes while the engines process.

#![cfg(feature = "engine")]

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use candela_micfx::eq::{Band, BandKind};
use candela_micfx::{Engine, NoiseMode, OutputEngine, OutputPreset, OutputSettings, Preset, Settings};

struct Counting;

thread_local! {
    static COUNTING: Cell<bool> = const { Cell::new(false) };
    static COUNT: Cell<usize> = const { Cell::new(0) };
}

fn count() {
    // `try_with`: a thread's locals may be gone while it exits.
    let _ = COUNTING.try_with(|on| {
        if on.get() {
            let _ = COUNT.try_with(|c| c.set(c.get() + 1));
        }
    });
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count();
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        count();
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        count();
        unsafe { System.realloc(ptr, layout, new_size) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        count();
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// Allocations, frees and reallocations on this thread while `f` runs.
fn counted(f: impl FnOnce()) -> usize {
    COUNT.with(|c| c.set(0));
    COUNTING.with(|c| c.set(true));
    f();
    COUNTING.with(|c| c.set(false));
    COUNT.with(|c| c.get())
}

/// A tone with some noise, and a click every 25 ms (at 48 kHz) for the click
/// stage to repair.
fn signal(n: usize) -> Vec<f32> {
    let mut seed = 12345u32;
    (0..n)
        .map(|i| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let k = i % 1200;
            let click = if k < 24 { (0.6 - 0.025 * k as f32) * if k % 2 == 0 { 1. } else { -1. } } else { 0. };
            (i as f32 * 0.0577).sin() * 0.2 + (seed as f32 / u32::MAX as f32 - 0.5) * 0.02 + click
        })
        .collect()
}

#[test]
fn processing_allocates_nothing_even_while_settings_change() {
    let mut voice = Settings::default();
    // Light noise removal where RNNoise is built (DeepFilterNet's model allocates,
    // see below), and the gate listening for the voice.
    voice.noise.mode = if cfg!(feature = "rnnoise") { NoiseMode::Light } else { NoiseMode::Off };
    voice.gate.on = true;
    let mut broadcast = Preset::Broadcast.settings();
    broadcast.noise = voice.noise;
    broadcast.noise.reduction_db = 12.;
    let changes = [broadcast, Preset::Off.settings(), voice];
    for rate in [48000, 44100, 96000] {
        let (mut engine, mut handle) = Engine::new(rate, &voice).unwrap();
        // A second of sound, played in 10 ms blocks over and over.
        let sound = signal(rate as usize);
        let len = rate as usize / 100;
        let mut block = vec![0f32; len];
        let mut at = 0;
        let mut next = |block: &mut [f32]| {
            if at + block.len() > sound.len() {
                at = 0;
            }
            block.copy_from_slice(&sound[at..at + block.len()]);
            at += block.len();
        };
        // RNNoise's FFT makes its plan on the first frame a thread runs.
        for _ in 0..20 {
            next(&mut block);
            engine.process(&mut block);
        }
        let mut total = 0;
        for (i, s) in changes.iter().cycle().take(30).enumerate() {
            // The settings thread's part (it allocates the update) isn't counted…
            handle.set(s);
            // …the audio thread's is: picking the update up, and 300 ms of sound
            // in blocks of every length.
            total += counted(|| {
                for n in [1, 7, 441, 480, 1024, len] {
                    let n = n.min(len);
                    next(&mut block[..n]);
                    engine.process(&mut block[..n]);
                }
                for _ in 0..30 {
                    next(&mut block);
                    engine.process(&mut block);
                }
            });
            if i % 3 == 2 {
                let mut stereo = signal(2 * block.len());
                total += counted(|| engine.process_interleaved(&mut stereo, 2));
            }
        }
        assert_eq!(total, 0, "{rate} Hz");
        // Dropping frees, on the thread that drops it (not the audio thread).
        drop(handle);
        assert!(counted(|| drop(engine)) > 0);
    }
}

#[test]
fn an_outputs_processing_allocates_nothing_even_while_settings_change() {
    // Ten bands of every type, then bands switched, retyped and taken away, the
    // presets, and stages switched on and off: all while the sound plays.
    let mut ten = OutputPreset::ClearVoices.settings();
    for (i, kind) in [BandKind::LowCut, BandKind::Peak, BandKind::Peak, BandKind::HighShelf, BandKind::HighCut, BandKind::LowShelf].into_iter().enumerate() {
        ten.eq.bands.push(Band::new(kind, 50. * (i + 1) as f32 * (i + 1) as f32, 3., 0.9));
    }
    let mut retyped = ten;
    for b in retyped.eq.bands.as_mut_slice().iter_mut().step_by(2) {
        b.kind = BandKind::Peak;
        b.on = !b.on;
    }
    let mut fewer = ten;
    fewer.eq.bands.remove(0);
    fewer.eq.bands.remove(3);
    let changes: Vec<OutputSettings> = vec![ten, retyped, fewer, OutputPreset::Night.settings(), OutputPreset::Flat.settings(), OutputPreset::BassBoost.settings()];
    for (rate, channels) in [(48000, 2), (48000, 8), (44100, 6), (96000, 1)] {
        let (mut engine, mut handle) = OutputEngine::new(rate, channels, &OutputPreset::Flat.settings()).unwrap();
        let frames = rate as usize / 100;
        let mut block = signal(frames * channels);
        let mut total = 0;
        for s in changes.iter().cycle().take(24) {
            handle.set(s);
            total += counted(|| {
                for len in [1, 7, 441, 480, 1024, frames] {
                    let n = len.min(frames) * channels;
                    engine.process(&mut block[..n]);
                }
                for _ in 0..30 {
                    engine.process(&mut block);
                }
            });
        }
        assert_eq!(total, 0, "{rate} Hz, {channels} channels");
        assert!(block.iter().all(|v| v.is_finite()));
        drop(handle);
        assert!(counted(|| drop(engine)) > 0);
    }
}

/// A buzz in syllables with noise, never repeating (so DeepFilterNet keeps
/// running its decoders).
#[cfg(feature = "deepfilter")]
fn voice_like(n: usize) -> Vec<f32> {
    let mut seed = 99u32;
    (0..n)
        .map(|i| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let t = i as f32 / 48000.;
            let f0 = 130. + 30. * (t * 1.7).sin();
            let buzz: f32 = (1..25).map(|h| (std::f32::consts::TAU * f0 * h as f32 * t).sin() / h as f32).sum();
            (seed as f32 / u32::MAX as f32 - 0.5) * 0.01 + if (i % 24000) < 14400 { buzz * 0.05 } else { 0. }
        })
        .collect()
}

#[cfg(feature = "deepfilter")]
#[test]
fn deepfilternet_allocates_only_inside_tract() {
    // Strong noise removal runs the model in tract, which makes a new tensor for
    // each node's output. Candela's part of the frame (gathering, the STFT, the
    // features, mask, deep filter and limit, the mixing) allocates nothing: in
    // silence the model rests and nothing is allocated at all.
    let mut s = Settings::off();
    s.noise.mode = NoiseMode::Strong;
    let (mut engine, _handle) = Engine::new(48000, &s).unwrap();
    let mut x = voice_like(48000 * 4);
    let mut blocks = x.chunks_mut(480);
    // The first frames on a thread make tract's scratch space.
    for b in blocks.by_ref().take(50) {
        engine.process(b);
    }
    let mut per_frame = Vec::new();
    for b in blocks {
        per_frame.push(counted(|| engine.process(b)));
    }
    per_frame.sort();
    let (least, most) = (per_frame[0], per_frame[per_frame.len() - 1]);
    eprintln!("DeepFilterNet: {least} to {most} allocations and frees per 10 ms frame, all inside tract");
    assert!(most < 1000, "{most}");
    // Silence reaches the model behind the click stage's delay, and it rests
    // after five silent frames.
    let mut silence = vec![0.; 480];
    for _ in 0..20 {
        engine.process(&mut silence);
    }
    assert_eq!(counted(|| (0..100).for_each(|_| engine.process(&mut silence))), 0);
}
