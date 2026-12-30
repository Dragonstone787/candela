//! What the chains cost per 10 ms block on this machine, on one thread:
//!
//! ```text
//! cargo test --release -p candela-micfx --all-features --test cost -- --ignored --nocapture
//! ```

#![cfg(feature = "engine")]

use std::time::{Duration, Instant};

use candela_micfx::eq::{Band, BandKind};
use candela_micfx::{Engine, NoiseMode, OutputEngine, OutputPreset, Preset, Settings};

/// A voice-ish buzz with white noise under it, 48 kHz: in syllables with the
/// noise about 45 dB down, or without pauses and the noise about 10 dB down
/// (noisy speech). DeepFilterNet runs all three of its models in every frame of
/// either.
fn signal(n: usize, noisy: bool) -> Vec<f32> {
    let mut seed = 777u32;
    let noise_amp = if noisy { 0.05 } else { 0.01 };
    (0..n)
        .map(|i| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let noise = (seed as f32 / u32::MAX as f32 - 0.5) * noise_amp;
            let t = i as f32 / 48000.;
            let on = noisy || (i % 24000) < 14400;
            let f0 = 140. + 20. * (t * 1.3).sin();
            let buzz: f32 = (1..30).map(|h| (std::f32::consts::TAU * f0 * h as f32 * t).sin() / h as f32).sum();
            noise + if on { buzz * 0.05 } else { 0. }
        })
        .collect()
}

#[test]
#[ignore]
fn cost_per_10_ms_block() {
    let mut light = Settings::off();
    light.noise.mode = NoiseMode::Light;
    let mut strong = Settings::off();
    strong.noise.mode = NoiseMode::Strong;
    let mut voice_light = Settings::default();
    voice_light.noise.mode = NoiseMode::Light;
    let mut voice_off = Settings::default();
    voice_off.noise.mode = NoiseMode::Off;
    let mut declick = Settings::off();
    declick.declick.on = true;
    let quiet = signal(48000 * 20, false);
    let noisy = signal(48000 * 20, true);
    // A click every 100 ms: the click stage repairs ten a second.
    let mut clicks = quiet.clone();
    for (i, v) in clicks.iter_mut().enumerate() {
        let k = i % 4800;
        if k < 24 {
            *v += (0.5 - 0.02 * k as f32) * if k % 2 == 0 { 1. } else { -1. };
        }
    }
    for (name, s, input) in [
        ("Off (all stages off)", Preset::Off.settings(), &quiet),
        ("click removal alone, speech in quiet noise", declick, &quiet),
        ("click removal alone, a click every 100 ms", declick, &clicks),
        ("every stage but noise removal", voice_off, &quiet),
        ("light noise removal alone (RNNoise)", light, &quiet),
        ("strong noise removal alone (DeepFilterNet 3), speech in quiet noise", strong, &quiet),
        ("strong noise removal alone (DeepFilterNet 3), noisy speech", strong, &noisy),
        ("Clean voice with light noise removal", voice_light, &quiet),
        ("Clean voice (strong noise removal), speech in quiet noise", Settings::default(), &quiet),
        ("Clean voice (strong noise removal), noisy speech", Settings::default(), &noisy),
    ] {
        let (mut e, _h) = Engine::new(48000, &s).unwrap();
        let mut x = input.clone();
        let mut times = Vec::new();
        for (i, block) in x.chunks_mut(480).enumerate() {
            let t = Instant::now();
            e.process(block);
            // The first second warms up (the remover starts after 100 ms).
            if i >= 100 {
                times.push(t.elapsed());
            }
        }
        times.sort();
        let mean = times.iter().sum::<Duration>() / times.len() as u32;
        let p99 = times[times.len() * 99 / 100];
        let max = times[times.len() - 1];
        let ms = |d: Duration| d.as_secs_f64() * 1000.;
        eprintln!(
            "{name}: mean {:.3} ms, 99th percentile {:.3} ms, worst {:.3} ms per 10 ms block ({:.1} % of one core)",
            ms(mean),
            ms(p99),
            ms(max),
            ms(mean) / 10. * 100.
        );
    }
}

#[test]
#[ignore]
fn an_outputs_cost_per_10_ms_block() {
    // Clear voices with all ten bands (the most an equaliser has), the compressor
    // and the limiter: the dearest an output's chain gets.
    let mut ten = OutputPreset::ClearVoices.settings();
    for (i, kind) in [BandKind::LowCut, BandKind::Peak, BandKind::Peak, BandKind::Peak, BandKind::HighCut, BandKind::Peak].into_iter().enumerate() {
        ten.eq.bands.push(Band::new(kind, 40. * (i + 1) as f32 * (i + 1) as f32, 2., 1.));
    }
    let music = signal(48000 * 20, true);
    for (name, s) in [("Flat (all stages off)", OutputPreset::Flat.settings()), ("Night", OutputPreset::Night.settings()), ("Clear voices with ten bands", ten)] {
        for (layout, channels) in [("stereo", 2), ("7.1", 8)] {
            let (mut e, _h) = OutputEngine::new(48000, channels, &s).unwrap();
            let mut x: Vec<f32> = music.iter().flat_map(|&v| (0..channels).map(move |k| v * (1. - 0.05 * k as f32))).collect();
            let mut times = Vec::new();
            for (i, block) in x.chunks_mut(480 * channels).enumerate() {
                let t = Instant::now();
                e.process(block);
                if i >= 100 {
                    times.push(t.elapsed());
                }
            }
            times.sort();
            let mean = times.iter().sum::<Duration>() / times.len() as u32;
            let p99 = times[times.len() * 99 / 100];
            let max = times[times.len() - 1];
            let ms = |d: Duration| d.as_secs_f64() * 1000.;
            eprintln!(
                "output, {name}, {layout} at 48 kHz: mean {:.4} ms, 99th percentile {:.4} ms, worst {:.4} ms per 10 ms block ({:.2} % of one core)",
                ms(mean),
                ms(p99),
                ms(max),
                ms(mean) / 10. * 100.
            );
        }
    }
}
