//! The whole chain: what passes untouched, what lines up, what any block length
//! gives, and how settings changes sound.

use super::*;
use crate::noise::tests::{voice, white};
use crate::health::{Health, Problem};
use crate::settings::{self, Preset};

/// `input` through `engine` in blocks of `block`.
fn run_blocks(engine: &mut Engine, input: &[f32], block: usize) -> Vec<f32> {
    let mut x = input.to_vec();
    for b in x.chunks_mut(block) {
        engine.process(b);
    }
    x
}

fn sine(n: usize, rate: u32, hz: f32, amp: f32) -> Vec<f32> {
    (0..n).map(|i| (i as f32 * std::f32::consts::TAU * hz / rate as f32).sin() * amp).collect()
}

#[test]
fn the_off_preset_passes_the_sound_untouched_only_delayed() {
    for rate in [16000, 44100, 48000, 96000, 192000] {
        let (mut e, h) = Engine::new(rate, &Preset::Off.settings()).unwrap();
        assert_eq!(h.status().noise, NoiseStatus::Off);
        let input = white(rate as usize / 2, 0.3, 3);
        let out = run_blocks(&mut e, &input, 441);
        let lat = e.latency();
        assert!(out[..lat].iter().all(|&x| x == 0.));
        // Bit for bit.
        assert!(out[lat..].iter().zip(&input).all(|(a, b)| a.to_bits() == b.to_bits()), "{rate}");
    }
}

#[test]
fn the_reported_latency_is_what_the_chain_adds() {
    let noise = NoiseStage::latency(48000);
    let lat = Declick::latency(48000) + noise + Gate::latency(48000, noise) + Limiter::latency(48000);
    assert_eq!(Engine::latency_at(48000), lat);
    // Click removal's 248, the noise stage's (which covers the gate's 30 ms
    // lookahead with DeepFilterNet), the rest of the lookahead, the limiter's 47.
    let expected = if cfg!(feature = "deepfilter") { 248 + 1920 + 47 } else { 248 + 1440 + 47 };
    assert_eq!(lat, expected);
    assert_eq!(Engine::latency_at(44100), 227 + 1323 + 43);
    // The settings don't change it.
    for p in Preset::ALL {
        let (e, h) = Engine::new(44100, &p.settings()).unwrap();
        assert_eq!((e.latency(), h.status().latency), (Engine::latency_at(44100), Engine::latency_at(44100)));
    }
    // An impulse through the default chain (but its click removal and noise
    // removal, which would take it for a click and for noise) comes out at the
    // latency, and nowhere before.
    let mut s = Settings::default();
    s.noise.mode = NoiseMode::Off;
    s.declick.on = false;
    let (mut e, _) = Engine::new(48000, &s).unwrap();
    let mut x = vec![0f32; 4800];
    x[100] = 0.5;
    e.process(&mut x);
    let first = x.iter().position(|v| v.abs() > 1e-4).unwrap();
    assert_eq!(first, 100 + lat);
}

#[test]
fn any_block_length_gives_the_same_output() {
    // Clean voice: every stage, and strong noise removal where it's built.
    let n = 48000 * 2;
    let input: Vec<f32> = voice(n, 0.1).iter().zip(white(n, 0.005, 9)).map(|(a, b)| a + b).collect();
    let mut outs = Vec::new();
    for block in [1, 7, 441, 480, 1024] {
        let (mut e, _) = Engine::new(48000, &Settings::default()).unwrap();
        outs.push(run_blocks(&mut e, &input, block));
    }
    for o in &outs[1..] {
        assert!(o.iter().zip(&outs[0]).all(|(a, b)| a.to_bits() == b.to_bits()));
    }
    assert!(outs[0].iter().any(|&x| x != 0.));
}

/// The largest step from one sample to the next.
fn largest_step(x: &[f32]) -> f32 {
    x.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0., f32::max)
}

#[test]
fn settings_changes_dont_click() {
    // A 200 Hz sine at -20 dBFS while the settings change every 100 ms: from one
    // preset to another, each stage on and off, the noise remover changed, values
    // moved. A step between samples larger than the sine's own (at the loudest it
    // gets) would be a click.
    let rate = 48000;
    let mut changes: Vec<Settings> = Vec::new();
    let d = Settings::default();
    changes.push(Preset::Off.settings());
    changes.push(Preset::Broadcast.settings());
    changes.push(d);
    for i in 0..9 {
        let mut s = d;
        match i {
            0 => s.low_cut.on = false,
            1 => s.noise.mode = NoiseMode::Off,
            2 => s.gate.on = true,
            3 => s.eq.on = false,
            4 => s.compressor.on = false,
            5 => s.limiter.on = false,
            6 => s.declick.on = false,
            7 => s.gate = settings::Gate { on: true, mode: settings::GateMode::Level, threshold_db: -10., ..s.gate },
            _ => s.input_gain.on = false,
        }
        changes.push(s);
        changes.push(d);
    }
    let mut s = d;
    s.noise.mode = NoiseMode::Light;
    changes.push(s);
    s.noise.reduction_db = 6.;
    changes.push(s);
    s.noise.mode = NoiseMode::Strong;
    changes.push(s);
    s.low_cut.hz = 120;
    s.eq.bands.as_mut_slice()[1] = settings::Band::new(settings::BandKind::Peak, 200., 6., 2.);
    s.eq.bands.as_mut_slice()[0].gain_db = -6.;
    s.eq.bands.push(settings::Band::new(settings::BandKind::HighCut, 9000., 0., 0.71));
    changes.push(s);
    s.gate.threshold_db = -10.;
    s.gate.range_db = 30.;
    changes.push(s);
    s.gate.threshold_db = -60.;
    s.compressor.threshold_db = -40.;
    s.compressor.ratio = 10.;
    s.compressor.makeup_db = 10.;
    changes.push(s);
    s.limiter.ceiling_db = -12.;
    s.input_gain.db = -6.;
    changes.push(s);
    s.limiter.ceiling_db = -0.5;
    s.input_gain.db = 3.;
    s.gate.on = true;
    changes.push(s);
    changes.push(Preset::Off.settings());

    let (mut e, mut h) = Engine::new(rate, &d).unwrap();
    let block = rate as usize / 100;
    let steps_per_change = 10;
    let n = block * steps_per_change * (changes.len() + 2);
    let mut x = sine(n, rate, 200., 0.1);
    for (i, b) in x.chunks_mut(block).enumerate() {
        if i % steps_per_change == 0
            && let Some(s) = changes.get(i / steps_per_change)
        {
            h.set(s);
        }
        e.process(b);
    }
    let peak = x.iter().fold(0f32, |m, v| m.max(v.abs()));
    let own = std::f32::consts::TAU * 200. / rate as f32 * peak;
    let step = largest_step(&x);
    assert!(peak > 0.05);
    assert!(step < own * 1.5, "largest step {step}, the sine's own at most {own}");
}

#[test]
fn a_change_reaches_the_engine_at_its_next_block() {
    let (mut e, mut h) = Engine::new(48000, &Settings::default()).unwrap();
    h.set(&Preset::Broadcast.settings());
    assert_eq!(e.settings(), &Settings::default());
    e.process(&mut [0.; 1]);
    assert_eq!(e.settings(), &Preset::Broadcast.settings());
    // Values outside their limits are pulled in on the way.
    let mut wild = Settings::default();
    wild.limiter.ceiling_db = 12.;
    h.set(&wild);
    assert_eq!(h.settings().limiter.ceiling_db, 0.);
    e.process(&mut [0.; 1]);
    assert_eq!(e.settings().limiter.ceiling_db, 0.);
    // Several changes before a block: only the last one counts.
    for g in 1..=5 {
        let mut s = Settings::default();
        s.input_gain.db = g as f32;
        h.set(&s);
    }
    e.process(&mut [0.; 1]);
    assert_eq!(e.settings().input_gain.db, 5.);
}

#[test]
fn noise_removal_needs_48_khz_and_says_so() {
    for (mode, built) in [(NoiseMode::Light, cfg!(feature = "rnnoise")), (NoiseMode::Strong, cfg!(feature = "deepfilter"))] {
        let mut s = Settings::default();
        s.noise.mode = mode;
        let (e, h) = Engine::new(44100, &s).unwrap();
        assert_eq!(h.status().noise, if built { NoiseStatus::WrongRate } else { NoiseStatus::NotBuilt });
        assert_eq!(e.latency(), Engine::latency_at(44100));
        let (_, h) = Engine::new(48000, &s).unwrap();
        assert_eq!(h.status().noise, if built { NoiseStatus::Running(mode) } else { NoiseStatus::NotBuilt });
        assert_eq!(h.status().rate, 48000);
        // A reduction of 0 dB is none.
        s.noise.reduction_db = 0.;
        let (_, h) = Engine::new(48000, &s).unwrap();
        assert_eq!(h.status().noise, NoiseStatus::Off);
    }
    assert_eq!(Engine::new(8000, &Settings::default()).err(), Some(Error::Rate(8000)));
    assert!(Engine::new(384000, &Settings::default()).is_err());
}

#[cfg(feature = "deepfilter")]
#[test]
fn a_remover_switched_on_later_is_made_then_and_warms_up_unheard() {
    let mut s = Settings::default();
    s.noise.mode = NoiseMode::Off;
    let (mut e, mut h) = Engine::new(48000, &s).unwrap();
    assert_eq!(h.status().noise, NoiseStatus::Off);
    s.noise.mode = NoiseMode::Strong;
    h.set(&s);
    assert_eq!(h.status().noise, NoiseStatus::Running(NoiseMode::Strong));
    let mut x = vec![0.; 480 * 5];
    e.process(&mut x);
    assert_eq!(e.noise_running(), None);
    let mut x = vec![0.; 480 * 10];
    e.process(&mut x);
    assert_eq!(e.noise_running(), Some(NoiseMode::Strong));
}

#[test]
fn what_isnt_a_number_comes_out_as_silence() {
    let (mut e, _) = Engine::new(48000, &Settings::default()).unwrap();
    let mut x = vec![f32::NAN; 4800];
    x[10] = f32::INFINITY;
    x[20] = f32::NEG_INFINITY;
    e.process(&mut x);
    let mut y = sine(48000, 48000, 300., 0.1);
    e.process(&mut y);
    assert!(x.iter().chain(&y).all(|v| v.is_finite()));
    assert!(y.iter().any(|&v| v != 0.));
}

#[test]
fn one_overflowing_sample_doesnt_leave_the_microphone_without_numbers() {
    for preset in [Preset::Broadcast, Preset::Off] {
        let (mut e, _) = Engine::new(48000, &preset.settings()).unwrap();
        // A voice (a steady sine would be noise to the noise removal).
        let mut x = voice(48000, 0.1);
        x[1000] = 3e38;
        x[1001] = -3e38;
        let out = run_blocks(&mut e, &x, 480);
        assert!(out.iter().all(|v| v.is_finite()), "{preset:?}");
        assert!(out[24000..].iter().any(|&v| v.abs() > 0.01), "{preset:?}: the sound goes on");
    }
}

#[test]
fn interleaved_channels_are_mixed_down_and_spread() {
    let mut stereo: Vec<f32> = (0..4800).flat_map(|i| [(i % 7) as f32 * 0.01, -((i % 5) as f32) * 0.01]).collect();
    let mut mono = vec![0.; 4800];
    downmix(&stereo, 2, &mut mono);
    assert_eq!(mono[3], (0.03 - 0.03) / 2.);
    assert_eq!(mono[6], (0.06 - 0.01) / 2.);
    let (mut a, _) = Engine::new(48000, &Settings::default()).unwrap();
    let (mut b, _) = Engine::new(48000, &Settings::default()).unwrap();
    a.process_interleaved(&mut stereo, 2);
    b.process(&mut mono);
    for (frame, m) in stereo.chunks_exact(2).zip(&mono) {
        assert_eq!(frame, [*m, *m]);
    }
    // More frames than the scratch holds, and one channel.
    let mut long = vec![0.1; 3000 * 4];
    a.process_interleaved(&mut long, 4);
    let mut one = vec![0.1; 100];
    a.process_interleaved(&mut one, 1);
    let mut out = vec![0.; 6];
    spread(&[1., 2., 3.], 2, &mut out);
    assert_eq!(out, [1., 1., 2., 2., 3., 3.]);
}

#[test]
fn every_stage_does_its_part_in_the_chain() {
    // A -10 dBFS sine at 1 kHz through Clean voice without the noise removal:
    // the compressor takes it down, the make-up brings 3 dB back, the limiter
    // stays out of the way.
    let mut s = Settings::default();
    s.noise.mode = NoiseMode::Off;
    let (mut e, _) = Engine::new(48000, &s).unwrap();
    let mut x = sine(48000, 48000, 1000., db_gain(-10.));
    e.process(&mut x);
    let tail = &x[24000..];
    let peak = tail.iter().fold(0f32, |m, v| m.max(v.abs()));
    let peak_db = 20. * peak.log10();
    // The compressor (threshold -20, 2.5:1, knee 6) on a -10 dB peak: about
    // 6 dB down (its detector rides the peaks), 3 back.
    assert!(peak_db < -10. && peak_db > -16., "{peak_db}");
}

#[test]
fn nothing_comes_out_above_the_ceiling() {
    let rate = 48000;
    // Loud speech, a full-scale square and single full-scale samples, with
    // every gain up: the input gain, the equaliser's bands, the make-up.
    let mut x = voice(rate as usize / 2, 0.2);
    for (i, v) in x.iter_mut().enumerate() {
        if (12000..14400).contains(&i) {
            *v = if (i / 40) % 2 == 0 { 1. } else { -1. };
        }
        if i % 4000 == 17 {
            *v = 1.;
        }
    }
    for input_gain in [-24., 0., 12., 24.] {
        for makeup in [0., 12., 24.] {
            for (on, ceiling) in [(true, -12.), (true, -1.), (true, 0.), (false, -6.)] {
                let mut s = Settings::default();
                s.noise.mode = NoiseMode::Off;
                s.declick.strength = 100.;
                s.input_gain.db = input_gain;
                s.compressor.makeup_db = makeup;
                for b in s.eq.bands.as_mut_slice() {
                    b.gain_db = 18.;
                }
                s.limiter = settings::Limiter { on, ceiling_db: ceiling };
                let (mut e, _) = Engine::new(rate, &s).unwrap();
                let out = run_blocks(&mut e, &x, 480);
                let peak = out.iter().fold(0f32, |m, v| m.max(v.abs()));
                // Off, the limiter still holds full scale.
                let most = if on { db_gain(ceiling) } else { 1. };
                assert!(peak <= most, "gain {input_gain}, make-up {makeup}, limiter {on} at {ceiling}: {peak}");
            }
        }
    }
}

#[test]
fn an_older_files_gain_comes_out_as_loud_as_it_did() {
    let rate = 48000;
    let x = voice(rate as usize * 2, 0.02);
    let old = |gain: f32| -> Settings {
        serde_json::from_str(&format!(r#"{{"noise": {{"mode": "off"}}, "gate": {{"on": false}}, "gain": {{"on": true, "db": {gain}}}}}"#)).unwrap()
    };
    let level = |s: &Settings| {
        let (mut e, _) = Engine::new(rate, s).unwrap();
        let out = run_blocks(&mut e, &x, 480);
        10. * out[rate as usize / 2..].iter().map(|&v| (v as f64).powi(2)).sum::<f64>().log10()
    };
    // Up to 0.1.19-beta.8 the gain came last: as loud as the chain without it,
    // and the gain on top.
    let before = level(&old(0.));
    for gain in [-9.5f32, -6., 6.] {
        let s = old(gain);
        assert_eq!(s.input_gain.db, gain);
        let now = level(&s);
        assert!((now - (before + gain as f64)).abs() < 0.5, "{gain} dB: {:.2} dB from what it was", now - before - gain as f64);
    }
}

#[test]
fn the_input_meter_sees_the_microphone_before_any_gain() {
    let mut s = Preset::Off.settings();
    s.input_gain = settings::InputGain::manual(true, -24.);
    let (mut e, h) = Engine::new(48000, &s).unwrap();
    let mut x = sine(4800, 48000, 1000., 0.5);
    e.process(&mut x);
    let m = h.input_meter();
    assert!((m.peak - 0.5).abs() < 1e-3, "{m:?}");
    assert_eq!(m.clipped, 0);
    // And the gain it went on with.
    assert!((m.gain_db + 24.).abs() < 0.01, "{m:?}");
    // The peak is the loudest since the last look.
    assert_eq!(h.input_meter().peak, 0.);
    // At full scale, or over it (a float stream may go over), however far the
    // input gain turns it down.
    let mut x = sine(4800, 48000, 1000., 1.2);
    e.process(&mut x);
    let m = h.input_meter();
    assert!(m.peak > 1.19 && m.clipped > 1000, "{m:?}");
    // Counted since the start.
    let mut x = sine(4800, 48000, 1000., 0.1);
    e.process(&mut x);
    assert_eq!(h.input_meter().clipped, m.clipped);
}

#[test]
fn the_gate_lets_every_word_through_whole() {
    // At 48 kHz the noise stage's delay gives the gate its lookahead; at
    // 44.1 kHz the gate delays the sound itself.
    for rate in [44100, 48000] {
        let (x, words) = crate::dsp::signals::words(rate, -60.);
        let mut s = Settings::default();
        s.noise.mode = NoiseMode::Off;
        s.compressor.on = false;
        s.input_gain.auto = false;
        s.gate.threshold_db = -60.;
        let run = |gate: bool| {
            let mut s = s;
            s.gate.on = gate;
            let (mut e, _) = Engine::new(rate, &s).unwrap();
            let mut y = run_blocks(&mut e, &x, 441);
            y.drain(..e.latency());
            y
        };
        let (open, gated) = (run(false), run(true));
        let frame = rate as usize / 200;
        let level = |y: &[f32], at: usize| 10. * y[at..at + frame].iter().map(|&v| (v as f64).powi(2)).sum::<f64>().max(1e-30).log10();
        for &(a, b) in &words {
            for at in (a..b - frame).step_by(frame) {
                let d = level(&gated, at) - level(&open, at);
                assert!(d.abs() < 0.01, "{rate} Hz: {a}..{b} at {at}: {d:.2} dB");
            }
        }
        // Between them the noise is 10 dB down.
        let quiet = words[0].1 + rate as usize * 6 / 10;
        let d = level(&gated, quiet) - level(&open, quiet);
        assert!((d + 10.).abs() < 0.1, "{rate} Hz: {d:.2} dB");
    }
}

fn db_gain(db: f32) -> f32 {
    10f32.powf(db / 20.)
}

#[test]
fn the_watch_says_what_the_engine_does_with_noise_removal() {
    let light = crate::noise::tests::only_noise(NoiseMode::Light, 12.);
    let (mut e, mut h) = Engine::new(48000, &light).unwrap();
    let mut w = NoiseWatch::new();
    let input = white(48000, 0.1, 9);
    if !cfg!(feature = "rnnoise") {
        let (r, a) = w.check(&mut h, 0, true);
        assert_eq!((r.health, r.problem, a), (Health::NotWorking, Some(Problem::NotBuilt), Action::None));
        return;
    }
    let (r, _) = w.check(&mut h, 0, false);
    assert_eq!(r.health, Health::Starting);
    run_blocks(&mut e, &input, 480);
    let (r, a) = w.check(&mut h, 1000, true);
    assert_eq!((r.health, r.problem, a, r.restarts), (Health::Working, None, Action::None, 0));
    // The engine stops getting sound while the host has some for it.
    for t in [2000, 3000, 4000] {
        assert_eq!(w.check(&mut h, t, true).1, Action::None);
    }
    let (r, a) = w.check(&mut h, 5000, true);
    assert_eq!((r.problem, a, r.restarts), (Some(Problem::NoAudio), Action::RebuildEngine, 1));
    // The host makes a new engine; it works.
    let (mut e, mut h) = Engine::new(48000, &light).unwrap();
    w.engine_replaced();
    run_blocks(&mut e, &input, 480);
    let (r, _) = w.check(&mut h, 6000, true);
    assert_eq!((r.health, r.restarts, r.last_restart.map(|l| l.problem)), (Health::Working, 1, Some(Problem::NoAudio)));
    // A rebuilt remover takes the old one's place, and works.
    assert!(h.rebuild_remover());
    run_blocks(&mut e, &input, 480);
    let (r, _) = w.check(&mut h, 7000, true);
    assert_eq!(r.health, Health::Working);
    assert_eq!(e.noise_running(), Some(NoiseMode::Light));
    // At 44.1 kHz it can't run, and nothing is rebuilt for that.
    let (_e, mut h) = Engine::new(44100, &light).unwrap();
    let (r, a) = NoiseWatch::new().check(&mut h, 0, true);
    assert_eq!((r.problem, a), (Some(Problem::WrongRate), Action::None));
}

/// Two engines with the automatic level and light noise removal (when built), the
/// same `before` and `after` through both, `one` and `other` between: the input
/// gain of each after it, and of the first all along (dB, a second apart).
fn two_engines(before: &[f32], one: &[f32], other: &[f32], after: &[f32]) -> (f32, f32, Vec<f32>) {
    let mut s = Settings::default();
    s.noise.mode = NoiseMode::Light;
    let (mut a, ha) = Engine::new(48000, &s).unwrap();
    let (mut b, hb) = Engine::new(48000, &s).unwrap();
    let mut gains = Vec::new();
    for part in [before, one, after] {
        for second in part.chunks(48000) {
            run_blocks(&mut a, second, 480);
            gains.push(ha.input_meter().gain_db);
        }
    }
    for part in [before, other, after] {
        run_blocks(&mut b, part, 480);
    }
    (ha.input_meter().gain_db, hb.input_meter().gain_db, gains)
}

#[test]
fn a_shout_is_forgotten_within_seconds() {
    // A quiet microphone (the voice at -38 dBFS): one engine hears a second 25 dB
    // louder in the middle, the other the voice; 10 s after, both have the gain.
    let talk = |seconds: usize, db: f32| voice(48000 * seconds, db_gain(db));
    let (shouted, calm, gains) = two_engines(&talk(20, -38.), &talk(1, -13.), &talk(1, -38.), &talk(10, -38.));
    assert!(calm > 15. && (shouted - calm).abs() < 1., "{calm:.1}, and {gains:?}");
}

#[test]
fn a_voice_far_under_the_users_is_forgotten_when_they_speak() {
    // One engine hears, after the user, 30 s of a voice 15 dB under theirs (the
    // television while they listen), the other silence: then the user again.
    let talk = |seconds: usize, db: f32| voice(48000 * seconds, db_gain(db));
    let before = talk(25, -30.);
    let (heard, quiet, gains) = two_engines(&before, &talk(30, -45.), &vec![0.; 48000 * 30], &talk(4, -30.));
    // About 1.5 dB after 4 s, and a decibel less with each further one.
    assert!((heard - quiet).abs() < 2., "{heard:.1} {quiet:.1}");
    // It was hardly turned up meanwhile.
    let found = gains[24];
    assert!(gains[25..55].iter().all(|g| g - found < 5.), "{gains:?}");
}
