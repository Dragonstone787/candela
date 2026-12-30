use std::ops::Range;

use super::*;
use crate::dsp::signals::{Part, add, click, db, energy_db, speech};
use crate::noise::tests::white;

const RATE: u32 = 48000;

/// Speech of every kind the stage must leave alone: low, high and very low
/// voices, creaky voice, vowels starting from silence, "s" and "sh", "t", "p"
/// and "k".
fn utterance(rate: u32) -> (Vec<f32>, Vec<(usize, usize)>) {
    use Part::*;
    let parts = [
        Pause(300.),
        Sibilant { ms: 150., db: -30., low: false },
        Vowel { ms: 250., from: 110., to: 95., formants: [700., 1200., 2600.], db: -22. },
        Plosive { db: -20., hz: 2500. },
        Vowel { ms: 200., from: 120., to: 100., formants: [500., 1700., 2500.], db: -22. },
        Pause(200.),
        Plosive { db: -24., hz: 500. },
        Vowel { ms: 300., from: 220., to: 260., formants: [400., 2000., 2800.], db: -20. },
        Creak { ms: 200., hz: 35., db: -26. },
        Pause(150.),
        Plosive { db: -22., hz: 1500. },
        Vowel { ms: 250., from: 80., to: 70., formants: [600., 1000., 2400.], db: -20. },
        Sibilant { ms: 120., db: -28., low: true },
        Vowel { ms: 200., from: 300., to: 280., formants: [800., 1800., 3000.], db: -20. },
        Pause(400.),
    ];
    let (mut x, spans) = speech(rate, &parts, 7);
    let noise = white(x.len(), db(-72.), 11);
    add(&mut x, &noise, 0);
    (x, spans)
}

fn run(rate: u32, strength: f32, input: &[f32]) -> (Vec<f32>, u64) {
    let mut d = Declick::new(rate, &settings::Declick { on: true, strength });
    let mut x = input.to_vec();
    for c in x.chunks_mut(32) {
        d.process(c);
    }
    let lat = Declick::latency(rate);
    let mut out = x[lat..].to_vec();
    out.resize(input.len(), 0.);
    (out, d.repairs())
}

#[test]
fn speech_alone_is_left_untouched() {
    for rate in [16000, 44100, 48000, 96000] {
        let (x, spans) = utterance(rate);
        for strength in [0., 50., 100.] {
            let (out, repairs) = run(rate, strength, &x);
            if strength <= 50. {
                assert_eq!(repairs, 0, "{rate} Hz, strength {strength}");
                let n = x.len() - Declick::latency(rate);
                assert!(out[..n].iter().zip(&x).all(|(a, b)| a.to_bits() == b.to_bits()));
            } else {
                // At full strength, at 16 kHz, it takes two pulses of the creaky
                // voice for clicks, which leaves the creak 1 dB quieter; at 44.1 kHz
                // and up it touches nothing.
                assert!(repairs <= if rate < 44100 { 2 } else { 0 }, "{rate} Hz: {repairs} repairs");
                for &(a, b) in &spans {
                    let kept = energy_db(out[a..b].iter().copied()) - energy_db(x[a..b].iter().copied());
                    assert!(kept.abs() < 1.2, "{rate} Hz, {a}..{b}: {kept:.2} dB");
                }
            }
        }
    }
}

#[test]
fn clicks_are_taken_out_between_and_during_words() {
    let (base, spans) = utterance(RATE);
    let ms = |m: usize| m * RATE as usize / 1000;
    // In pauses, in vowels (as loud as the vowel's peaks), in a sibilant.
    let mut clicks = Vec::new();
    let pauses = [spans[0], spans[5], spans[9], spans[14]];
    for (k, &(a, _)) in pauses.iter().enumerate() {
        clicks.push((a + ms(80 + 30 * k), -20., k % 2 == 0, "pause"));
    }
    for (k, i) in [2usize, 4, 7, 11, 13].into_iter().enumerate() {
        let (a, b) = spans[i];
        clicks.push(((a + b) / 2 + ms(3 * k), -14., k % 2 == 1, "vowel"));
    }
    clicks.push((spans[1].0 + ms(70), -20., true, "sibilant"));
    let mut x = base.clone();
    let mut clicks_only = vec![0f32; x.len()];
    for (k, &(at, peak, bright, _)) in clicks.iter().enumerate() {
        let c = click(RATE, db(peak), bright, 100 + k as u64);
        add(&mut x, &c, at);
        add(&mut clicks_only, &c, at);
    }
    for strength in [50., 100.] {
        let (out, repairs) = run(RATE, strength, &x);
        let mut by_kind: Vec<(&str, f64, f64)> = Vec::new();
        for &(at, _, _, kind) in &clicks {
            let (reduction, kept) = left_and_kept(&x, &out, &base, at - ms(1)..at + ms(7));
            by_kind.push((kind, reduction, kept));
        }
        eprintln!("strength {strength}: {repairs} repairs; (where, click reduced by, speech kept) in dB: {by_kind:.1?}");
        let of = |kind: &str| by_kind.iter().filter(|r| r.0 == kind).map(|r| r.1).collect::<Vec<f64>>();
        let mean = |kind: &str| of(kind).iter().sum::<f64>() / of(kind).len() as f64;
        let worst = |kind: &str| of(kind).into_iter().fold(f64::INFINITY, f64::min);
        // Measured at strength 50: 18-35 dB in pauses (a key's thud rings on
        // past the 4 ms a repair may take), 2-31 dB in vowels, 15 dB in the "s".
        assert!(mean("pause") >= 20. && worst("pause") >= 15., "{by_kind:?}");
        assert!(mean("vowel") >= 15. && worst("vowel") >= 1., "{by_kind:?}");
        assert!(worst("sibilant") >= 10., "{by_kind:?}");
        assert!(by_kind.iter().filter(|r| r.0 != "pause").all(|r| r.2 >= -1.), "{by_kind:?}");
        if strength == 50. {
            // Away from the clicks nothing changed.
            assert_eq!(repairs as usize, clicks.len());
            let near = |i: usize| clicks.iter().any(|&(at, ..)| i + ms(5) >= at && i < at + ms(10));
            let n = x.len() - Declick::latency(RATE);
            assert!((0..n).filter(|&i| !near(i)).all(|i| out[i] == x[i]));
        }
        // The plosives and sibilants keep their energy.
        for &i in &[1usize, 3, 6, 10, 12] {
            let (a, b) = spans[i];
            let kept = energy_db(out[a..b].iter().copied()) - energy_db(base[a..b].iter().copied());
            let with_clicks = energy_db(x[a..b].iter().copied()) - energy_db(base[a..b].iter().copied());
            assert!(kept.abs() <= with_clicks.abs() + 0.1, "part {i}: {kept:.2} dB");
        }
    }
}

/// The energy in 500 Hz bands of `x` under a Hann window.
fn bands(x: &[f32]) -> Vec<f64> {
    use std::f64::consts::TAU;
    let n = x.len();
    let per = ((500. * n as f64 / RATE as f64).round() as usize).max(1);
    let mut out = vec![0.; (n / 2).div_ceil(per)];
    for k in 0..n / 2 {
        let (mut re, mut im) = (0f64, 0f64);
        for (i, &v) in x.iter().enumerate() {
            let w = v as f64 * (0.5 - 0.5 * (TAU * i as f64 / n as f64).cos());
            let a = TAU * ((k * i) % n) as f64 / n as f64;
            re += w * a.cos();
            im += w * a.sin();
        }
        out[k / per] += re * re + im * im;
    }
    out
}

/// By how much the click added to `base` in `w` is smaller in `out` than in
/// `input`, and how much of the speech `out` kept there, both in dB. Both go by
/// the energy in 500 Hz bands, so a glottal pulse put back a few samples off
/// (inaudible, as speech never repeats its pulses exactly) counts as kept,
/// not as a click left over; what a band gained counts from 2 dB up.
fn left_and_kept(input: &[f32], out: &[f32], base: &[f32], w: Range<usize>) -> (f64, f64) {
    let b = bands(&base[w.clone()]);
    let added = |x: &[f32]| bands(&x[w.clone()]).iter().zip(&b).map(|(x, b)| (x - b * 1.585).max(0.)).sum::<f64>();
    let o = bands(&out[w.clone()]);
    let kept = o.iter().zip(&b).map(|(o, b)| o.min(*b)).sum::<f64>() / b.iter().sum::<f64>();
    (10. * (added(input) / added(out).max(1e-30)).log10(), 10. * kept.log10())
}

#[test]
fn a_click_is_taken_out_at_any_rate() {
    for rate in [16000, 44100, 96000, 192000] {
        let mut x = white(rate as usize, db(-60.), 3);
        let c = click(rate, db(-12.), true, 9);
        let at = rate as usize / 2;
        add(&mut x, &c, at);
        let (out, repairs) = run(rate, 50., &x);
        let w = at - rate as usize / 1000..at + rate as usize * 7 / 1000;
        let base = white(rate as usize, db(-60.), 3);
        let reduction = energy_db(c.iter().copied()) - energy_db(w.map(|i| out[i] - base[i]));
        eprintln!("{rate} Hz: {repairs} repairs, {reduction:.1} dB");
        assert!(repairs >= 1 && reduction > 15., "{rate}: {reduction}");
    }
}

#[test]
fn off_it_only_delays() {
    let (x, _) = utterance(RATE);
    let mut d = Declick::new(RATE, &settings::Declick { on: false, strength: 100. });
    let mut y = x.clone();
    let c = click(RATE, 0.5, true, 1);
    add(&mut y, &c, 30000);
    let input = y.clone();
    d.process(&mut y);
    let lat = Declick::latency(RATE);
    assert_eq!(lat, 248);
    assert!(y[..lat].iter().all(|&v| v == 0.));
    assert_eq!(&y[lat..], &input[..input.len() - lat]);
    assert_eq!(d.repairs(), 0);
}
