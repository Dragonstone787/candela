use super::*;
use crate::dsp::signals::{db, words};
use crate::noise::tests::white;

const RATE: u32 = 48000;

fn voice() -> settings::Gate {
    settings::Gate { on: true, ..settings::Gate::default() }
}

fn ms(rate: u32, m: usize) -> usize {
    m * rate as usize / 1000
}

/// The gate's gain on each sample of the sound, given the key: the gate turns
/// down a steady 1 and the gain is read where each sample comes out, the key
/// leading the sound by `lead` samples (the noise stage's delay).
fn gains(rate: u32, s: &settings::Gate, lead: usize, key: &[f32]) -> Vec<f32> {
    let mut g = Gate::new(rate, s, lead);
    let mut out = vec![1f32; key.len() + lead + ms(rate, 40)];
    let mut key = key.to_vec();
    key.resize(out.len(), 0.);
    for (c, k) in out.chunks_mut(CHUNK).zip(key.chunks(CHUNK)) {
        g.process(c, k);
        g.tick();
    }
    // A sample comes out of the gate `lead` (the noise stage) plus the gate's
    // own delay after the key heard it.
    out.split_off(lead + Gate::latency(rate, lead))
}

fn to_db(g: f32) -> f32 {
    20. * g.max(1e-9).log10()
}

#[test]
fn it_listens_ahead_by_the_noise_stages_delay_or_its_own() {
    assert_eq!(Gate::latency(48000, 1920), 0);
    assert_eq!(Gate::latency(48000, 960), 480);
    assert_eq!(Gate::latency(48000, 0), 1440);
    assert_eq!(Gate::latency(44100, 0), 1323);
}

#[test]
fn it_is_open_for_every_word_from_its_first_sample() {
    for rate in [44100, 48000] {
        for noise_db in [-75., -55.] {
            let (x, words) = words(rate, noise_db);
            // Behind the noise stage, which delays the sound by more than the
            // lookahead at 48 kHz, and with no stage before it.
            for lead in [if rate == 48000 { 1920 } else { 0 }, 0] {
                let g = gains(rate, &voice(), lead, &x);
                for &(a, b) in &words {
                    let worst = g[a..b].iter().copied().fold(1f32, f32::min);
                    assert!(to_db(worst) > -0.1, "{rate} Hz, noise {noise_db} dB, lead {lead}: {a}..{b} down {:.1} dB", to_db(worst));
                }
                // Between the words it turns the noise down by the range (from
                // the hold and the release after a word on).
                for w in words.windows(2) {
                    let quiet = w[0].1 + ms(rate, 30 + 300 + 250 + 10)..w[1].0 - ms(rate, 40);
                    assert!(g[quiet.clone()].iter().all(|&v| (to_db(v) + 10.).abs() < 0.05), "{rate} Hz, noise {noise_db} dB, lead {lead}: {quiet:?}");
                }
            }
        }
    }
}

#[test]
fn it_holds_then_closes_smoothly() {
    let (x, words) = words(RATE, -75.);
    let g = gains(RATE, &voice(), 0, &x);
    let end = words[0].1;
    // Open through the hold after the word's last sample.
    assert!(g[end..end + ms(RATE, 290)].iter().all(|&v| v == 1.));
    // Then down to the range over the release, in a straight line in dB.
    let step = |i: usize| to_db(g[i + 1]) - to_db(g[i]);
    let release = end + ms(RATE, 290)..end + ms(RATE, 600);
    let slope = 10. / ms(RATE, 250) as f32;
    assert!(release.clone().all(|i| step(i) < 1e-4 && step(i) > -slope * 1.05));
    assert!(release.clone().filter(|&i| step(i) < -slope * 0.95).count() >= ms(RATE, 249));
    assert!((to_db(g[release.end]) + 10.).abs() < 0.01);
    // And never a jump anywhere: the attack is the fastest move, 10 dB in 2 ms
    // (somewhat faster at the start of a chunk, where the line between two
    // chunks' gains is steepest in dB).
    assert!((ms(RATE, 50)..g.len() - 1).all(|i| step(i).abs() <= 10. / ms(RATE, 2) as f32 * 1.5));
}

#[test]
fn by_level_it_follows_the_threshold() {
    let s = settings::Gate { mode: GateMode::Level, threshold_db: -40., attack_ms: 1., hold_ms: 100., release_ms: 100., range_db: 20., ..voice() };
    // Quiet, then a tone 20 dB over the threshold, quiet, then one 2 dB under.
    let mut key = white(ms(RATE, 2500), db(-70.), 1);
    let tone = |n: usize, peak: f32| (0..n).map(move |i| peak * (i as f32 * 0.07).sin());
    let loud = ms(RATE, 600)..ms(RATE, 900);
    let soft = ms(RATE, 1600)..ms(RATE, 1900);
    for (i, v) in loud.clone().zip(tone(ms(RATE, 300), db(-20.))) {
        key[i] += v;
    }
    for (i, v) in soft.clone().zip(tone(ms(RATE, 300), db(-42.))) {
        key[i] += v;
    }
    let g = gains(RATE, &s, 0, &key);
    assert!((to_db(g[ms(RATE, 400)]) + 20.).abs() < 0.05);
    assert!(g[loud.clone()].iter().all(|&v| v == 1.));
    assert!(g[loud.end..loud.end + ms(RATE, 100)].iter().all(|&v| v == 1.));
    assert!((to_db(g[loud.end + ms(RATE, 250)]) + 20.).abs() < 0.05);
    assert!(g[soft].iter().all(|&v| (to_db(v) + 20.).abs() < 0.05));
}

#[test]
fn off_or_with_no_range_it_only_delays() {
    let (x, _) = words(RATE, -60.);
    for s in [settings::Gate { on: false, ..voice() }, settings::Gate { range_db: 0., ..voice() }] {
        let mut g = Gate::new(RATE, &s, 0);
        let mut y = x.clone();
        for c in y.chunks_mut(CHUNK) {
            let key = c.to_vec();
            g.process(c, &key);
            g.tick();
        }
        let lat = Gate::latency(RATE, 0);
        assert!(y[..lat].iter().all(|&v| v == 0.));
        assert!(y[lat..].iter().zip(&x).all(|(a, b)| a == b));
    }
}
