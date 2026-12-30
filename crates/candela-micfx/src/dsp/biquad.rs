//! Second-order filters (the Audio EQ Cookbook's, [`crate::eq::Coefs`]), run in
//! transposed direct form II in double precision, and the two stages built from
//! them: a microphone's low cut (stage 1), and the equaliser both chains share (a
//! microphone's stage 4, an output's first), on interleaved frames of up to
//! [`MAX_CHANNELS`] channels, every channel through the same coefficients.

#![cfg_attr(not(test), deny(clippy::indexing_slicing, clippy::unwrap_used, clippy::expect_used, clippy::panic))]

use super::{CHUNK, GLIDE_MS, MAX_CHANNELS, Ramp, Switch, flush, samples, switched};
use crate::eq::{Band, BandKind, Coefs, MAX_BANDS};
use crate::settings;

/// Q of a Butterworth filter: the low cut's, flat up to its corner.
pub(crate) const BUTTERWORTH_Q: f32 = std::f32::consts::FRAC_1_SQRT_2;

/// A filter's memory, one per channel.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct State {
    s1: f64,
    s2: f64,
}

impl State {
    #[inline]
    pub(crate) fn run(&mut self, c: &Coefs, x: f32) -> f32 {
        let x = x as f64;
        let y = c.b0 * x + self.s1;
        self.s1 = c.b1 * x - c.a1 * y + self.s2;
        self.s2 = c.b2 * x - c.a2 * y;
        y as f32
    }

    pub(crate) fn flush(&mut self) {
        self.s1 = flush(self.s1);
        self.s2 = flush(self.s2);
    }

    fn is_clear(&self) -> bool {
        self.s1 == 0. && self.s2 == 0.
    }
}

/// A band's coefficients, its frequency, gain and Q gliding to new values over
/// [`GLIDE_MS`] (frequency and Q on a log scale), recomputed every [`CHUNK`]
/// samples while they move. Its type doesn't glide: [`Slot`] fades the band out
/// and in around a change of type.
pub(crate) struct Glide {
    kind: BandKind,
    rate: f64,
    log_hz: Ramp,
    gain_db: Ramp,
    log_q: Ramp,
    coefs: Coefs,
}

impl Glide {
    pub(crate) fn new(kind: BandKind, rate: u32, hz: f32, gain_db: f32, q: f32) -> Self {
        let steps = samples(rate, GLIDE_MS).div_ceil(CHUNK as u32);
        let mut f = Glide {
            kind,
            rate: rate as f64,
            log_hz: Ramp::new(0., steps),
            gain_db: Ramp::new(0., steps),
            log_q: Ramp::new(0., steps),
            coefs: Coefs::FLAT,
        };
        f.set(hz, gain_db, q, true);
        f
    }

    pub(crate) fn set(&mut self, hz: f32, gain_db: f32, q: f32, snap: bool) {
        let (hz, q) = (hz.max(1.).log2(), q.max(0.01).log2());
        if snap {
            self.log_hz.snap(hz);
            self.gain_db.snap(gain_db);
            self.log_q.snap(q);
            self.coefs = self.compute();
        } else {
            self.log_hz.set(hz);
            self.gain_db.set(gain_db);
            self.log_q.set(q);
        }
    }

    /// Another type, at once (while the band isn't heard).
    fn retype(&mut self, b: &Band) {
        self.kind = b.kind;
        self.set(b.hz, b.gain_db, b.q, true);
    }

    fn compute(&self) -> Coefs {
        let hz = (self.log_hz.value() as f64).exp2();
        let q = (self.log_q.value() as f64).exp2();
        Coefs::band(self.kind, self.rate, hz, self.gain_db.value() as f64, q)
    }

    /// Once every [`CHUNK`] samples.
    pub(crate) fn tick(&mut self) {
        if !(self.log_hz.settled() && self.gain_db.settled() && self.log_q.settled()) {
            self.log_hz.next();
            self.gain_db.next();
            self.log_q.next();
            self.coefs = self.compute();
        }
    }

    /// A peak or shelf at 0 dB, not moving: it passes the sound exactly as it is
    /// once nothing is left of what it did before.
    fn is_flat(&self) -> bool {
        self.kind.has_gain() && self.gain_db.settled() && self.gain_db.value() == 0.
    }

    pub(crate) fn coefs(&self) -> &Coefs {
        &self.coefs
    }
}

/// Stage 1: the low cut, a Butterworth high-pass at 80 or 120 Hz (12 dB per
/// octave).
pub(crate) struct LowCut {
    switch: Switch,
    filter: Glide,
    state: State,
}

impl LowCut {
    pub(crate) fn new(rate: u32, s: &settings::LowCut) -> Self {
        LowCut { switch: Switch::new(rate, s.on), filter: Glide::new(BandKind::LowCut, rate, s.hz as f32, 0., BUTTERWORTH_Q), state: State::default() }
    }

    pub(crate) fn set(&mut self, s: &settings::LowCut, snap: bool) {
        if self.switch.set(s.on, snap) {
            self.state = State::default();
        }
        self.filter.set(s.hz as f32, 0., BUTTERWORTH_Q, snap);
    }

    pub(crate) fn process(&mut self, chunk: &mut [f32]) {
        if self.switch.is_off() {
            return;
        }
        let (filter, state) = (&self.filter, &mut self.state);
        switched(&mut self.switch, chunk, |x| state.run(filter.coefs(), x));
    }

    pub(crate) fn tick(&mut self) {
        self.filter.tick();
        self.state.flush();
    }
}

/// One band's place in the equaliser: its coefficients, its switch (so a band
/// switched on or off, added or taken away fades in or out over 20 ms), and each
/// channel's memory.
struct Slot {
    filter: Glide,
    switch: Switch,
    /// A band of another type, waiting for this one to fade out.
    next: Option<Band>,
    states: [State; MAX_CHANNELS],
}

impl Slot {
    fn new(rate: u32, band: Option<&Band>) -> Slot {
        let b = band.copied().unwrap_or_default();
        Slot {
            filter: Glide::new(b.kind, rate, b.hz, b.gain_db, b.q),
            switch: Switch::new(rate, band.is_some_and(|b| b.on)),
            next: None,
            states: [State::default(); MAX_CHANNELS],
        }
    }

    fn reset(&mut self) {
        self.states = [State::default(); MAX_CHANNELS];
    }

    /// The band in this place now (none: it fades out).
    fn set(&mut self, band: Option<&Band>, snap: bool) {
        let Some(b) = band else {
            self.next = None;
            self.switch.set(false, snap);
            return;
        };
        if b.kind != self.filter.kind && !snap && !self.switch.is_off() {
            // Out first; the new type comes in once this one is silent (`tick`).
            self.next = Some(*b);
            self.switch.set(false, false);
            return;
        }
        self.next = None;
        if b.kind != self.filter.kind {
            self.filter.retype(b);
            self.reset();
        } else {
            self.filter.set(b.hz, b.gain_db, b.q, snap);
        }
        if self.switch.set(b.on, snap) {
            self.reset();
        }
    }

    /// Nothing to do: off, or on and flat with nothing left in its memory.
    fn skips(&self, channels: usize) -> bool {
        self.switch.is_off() || (self.switch.is_on() && self.filter.is_flat() && self.states.iter().take(channels).all(State::is_clear))
    }

    fn process(&mut self, chunk: &mut [f32], channels: usize) {
        if self.skips(channels) {
            return;
        }
        let c = self.filter.coefs;
        let Some(states) = self.states.get_mut(..channels) else { return };
        if self.switch.is_on() {
            for frame in chunk.chunks_exact_mut(channels) {
                for (x, s) in frame.iter_mut().zip(states.iter_mut()) {
                    *x = s.run(&c, *x);
                }
            }
        } else {
            for frame in chunk.chunks_exact_mut(channels) {
                let wet = self.switch.next();
                for (x, s) in frame.iter_mut().zip(states.iter_mut()) {
                    let y = s.run(&c, *x);
                    *x += wet * (y - *x);
                }
            }
        }
    }

    fn tick(&mut self, channels: usize) {
        if let Some(b) = self.next.filter(|_| self.switch.is_off()) {
            self.next = None;
            self.filter.retype(&b);
            self.reset();
            self.switch.set(b.on, false);
        }
        self.filter.tick();
        self.states.iter_mut().take(channels).for_each(State::flush);
    }
}

/// The equaliser: up to [`MAX_BANDS`] bands in a row, behind its own switch, on
/// interleaved frames. Band `i` of the settings always runs in place `i`: a band
/// taken out of the middle lets the ones after it glide to their new places'
/// values.
pub(crate) struct Equaliser {
    switch: Switch,
    channels: usize,
    slots: [Slot; MAX_BANDS],
}

impl Equaliser {
    /// For frames of `channels` channels (1 to [`MAX_CHANNELS`]).
    pub(crate) fn new(rate: u32, channels: usize, s: &crate::eq::Equaliser) -> Self {
        let bands = s.bands.as_slice();
        Equaliser { switch: Switch::new(rate, s.on), channels: channels.clamp(1, MAX_CHANNELS), slots: std::array::from_fn(|i| Slot::new(rate, bands.get(i))) }
    }

    pub(crate) fn set(&mut self, s: &crate::eq::Equaliser, snap: bool) {
        if self.switch.set(s.on, snap) {
            self.slots.iter_mut().for_each(Slot::reset);
        }
        let bands = s.bands.as_slice();
        for (i, slot) in self.slots.iter_mut().enumerate() {
            slot.set(bands.get(i), snap);
        }
    }

    /// Whole frames, in place.
    pub(crate) fn process(&mut self, chunk: &mut [f32]) {
        let channels = self.channels;
        if self.switch.is_off() || self.slots.iter().all(|s| s.skips(channels)) {
            return;
        }
        if self.switch.is_on() {
            for slot in self.slots.iter_mut() {
                slot.process(chunk, channels);
            }
            return;
        }
        // Switching on or off: what comes out of the bands mixed with what went in.
        let mut dry = [0f32; CHUNK * MAX_CHANNELS];
        for piece in chunk.chunks_mut(CHUNK * channels) {
            let Some(dry) = dry.get_mut(..piece.len()) else { return };
            dry.copy_from_slice(piece);
            for slot in self.slots.iter_mut() {
                slot.process(piece, channels);
            }
            for (frame, dry) in piece.chunks_exact_mut(channels).zip(dry.chunks_exact(channels)) {
                let wet = self.switch.next();
                for (x, d) in frame.iter_mut().zip(dry) {
                    *x = d + wet * (*x - d);
                }
            }
        }
    }

    /// Once every [`CHUNK`] frames.
    pub(crate) fn tick(&mut self) {
        let channels = self.channels;
        self.slots.iter_mut().for_each(|s| s.tick(channels));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eq::{Bands, response_db};

    fn db(x: f64) -> f64 {
        20. * x.log10()
    }

    /// The level in dB of a sine at `hz` after `f`, once it has settled.
    fn sine_through(rate: u32, hz: f32, mut f: impl FnMut(&mut [f32])) -> f64 {
        let n = rate as usize;
        let mut x: Vec<f32> = (0..n).map(|i| (i as f32 * std::f32::consts::TAU * hz / rate as f32).sin() * 0.5).collect();
        for c in x.chunks_mut(CHUNK) {
            f(c);
        }
        let tail = &x[n / 2..];
        let peak = tail.iter().fold(0f32, |m, v| m.max(v.abs())) as f64;
        db(peak / 0.5)
    }

    fn eq_of(bands: &[Band]) -> crate::eq::Equaliser {
        crate::eq::Equaliser { on: true, bands: Bands::from_slice(bands).unwrap() }
    }

    #[test]
    fn a_sine_through_the_equaliser_at_a_band_gets_its_gain() {
        for rate in [16000, 44100, 48000, 96000, 192000] {
            let mut s = settings::Settings::default().eq;
            s.bands.as_mut_slice()[1] = Band::new(BandKind::Peak, 1000., 6., 1.);
            let mut eq = Equaliser::new(rate, 1, &s);
            let level = sine_through(rate, 1000., |c| {
                eq.process(c);
                eq.tick();
            });
            assert!((level - 6.).abs() < 0.1, "{rate}: {level}");
            // Off: untouched.
            s.on = false;
            eq.set(&s, true);
            assert_eq!(sine_through(rate, 1000., |c| eq.process(c)), sine_through(rate, 1000., |_| {}));
        }
        // A high shelf above Nyquist stays stable.
        let s = eq_of(&[Band::new(BandKind::HighShelf, 20000., 12., 0.7)]);
        let mut eq = Equaliser::new(16000, 1, &s);
        let level = sine_through(16000, 7000., |c| eq.process(c));
        assert!(level.is_finite() && level < 13.);
    }

    #[test]
    fn what_the_engine_does_is_the_curve_the_website_draws() {
        // Ten bands of every type: the level of a sine through the equaliser is
        // the curve's value at its frequency (`eq::response_db`, which the
        // website's curve gives too: `the_curve_matches_its_golden_values`).
        let bands = [
            Band::new(BandKind::LowCut, 40., 0., 0.71),
            Band::new(BandKind::LowShelf, 120., 4., 0.71),
            Band::new(BandKind::Peak, 300., -5., 1.5),
            Band::new(BandKind::Peak, 800., 3., 0.7),
            Band { on: false, ..Band::new(BandKind::Peak, 1500., 12., 1.) },
            Band::new(BandKind::Peak, 2500., -2., 3.),
            Band::new(BandKind::Peak, 5000., 6., 2.),
            Band::new(BandKind::HighShelf, 9000., -3., 0.71),
            Band::new(BandKind::HighCut, 15000., 0., 0.9),
            Band::new(BandKind::Peak, 60., 2., 1.),
        ];
        let s = eq_of(&bands);
        // The level by the RMS over whole cycles (a peak sampled at 8 kHz misses
        // the top of the wave by up to 1.25 dB).
        let rms_through = |hz: f32, f: &mut dyn FnMut(&mut [f32])| {
            let mut x: Vec<f32> = (0..48000).map(|i| (i as f32 * std::f32::consts::TAU * hz / 48000.).sin() * 0.5).collect();
            x.chunks_mut(CHUNK).for_each(&mut *f);
            let tail = &x[24000..];
            (tail.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / tail.len() as f64).sqrt()
        };
        for hz in [50., 100., 250., 300., 700., 1500., 2500., 4000., 5000., 8000., 12000.] {
            let mut eq = Equaliser::new(48000, 1, &s);
            let level = db(rms_through(hz, &mut |c| {
                eq.process(c);
                eq.tick();
            }) / rms_through(hz, &mut |_| {}));
            let curve = response_db(&bands, 48000., hz as f64);
            assert!((level - curve).abs() < 0.05, "{hz} Hz: engine {level:.3} dB, curve {curve:.3} dB");
        }
    }

    #[test]
    fn every_channel_runs_the_same_bands_on_its_own() {
        let s = eq_of(&[Band::new(BandKind::LowShelf, 200., 6., 0.71), Band::new(BandKind::Peak, 3000., -4., 2.), Band::new(BandKind::HighCut, 9000., 0., 0.71)]);
        let n = 4800;
        let chan = |k: usize| -> Vec<f32> { (0..n).map(|i| ((i * (k + 1)) as f32 * 0.031).sin() * 0.4).collect() };
        for channels in [2, 6, 8] {
            let mut frames: Vec<f32> = (0..n).flat_map(|i| (0..channels).map(move |k| ((i * (k + 1)) as f32 * 0.031).sin() * 0.4)).collect();
            let mut eq = Equaliser::new(48000, channels, &s);
            for c in frames.chunks_mut(CHUNK * channels) {
                eq.process(c);
                eq.tick();
            }
            for k in 0..channels {
                let mut mono = chan(k);
                let mut one = Equaliser::new(48000, 1, &s);
                for c in mono.chunks_mut(CHUNK) {
                    one.process(c);
                    one.tick();
                }
                let got: Vec<f32> = frames.iter().skip(k).step_by(channels).copied().collect();
                assert_eq!(got, mono, "{channels} channels, channel {k}");
            }
        }
    }

    /// The largest step from one sample to the next.
    fn largest_step(x: &[f32]) -> f32 {
        x.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0., f32::max)
    }

    #[test]
    fn bands_switched_retyped_added_and_removed_fade_without_clicks() {
        // A low tone, whose steps from sample to sample are small: a band that
        // jumped in or out would make a step far larger.
        let rate = 48000;
        let tone = |n: usize| -> Vec<f32> { (0..n).map(|i| (i as f32 * std::f32::consts::TAU * 100. / rate as f32).sin() * 0.5).collect() };
        let calm = largest_step(&tone(4800));
        let boost = Band::new(BandKind::LowShelf, 300., 12., 0.71);
        let changes: [&[Band]; 5] = [
            &[boost],
            &[Band { on: false, ..boost }],
            &[Band { kind: BandKind::HighCut, ..boost }],
            &[boost, Band::new(BandKind::Peak, 100., -12., 1.)],
            &[],
        ];
        let mut eq = Equaliser::new(rate, 1, &eq_of(&[]));
        let mut x = tone(rate as usize * 2);
        for (i, c) in x.chunks_mut(CHUNK).enumerate() {
            if i % 300 == 100 {
                eq.set(&eq_of(changes[(i / 300) % changes.len()]), false);
            }
            eq.process(c);
            eq.tick();
        }
        // Up to 4 times louder (+12 dB), so up to 4 times the step, and a little
        // more while the fades turn.
        let step = largest_step(&x);
        assert!(step < calm * 4.5, "{step} against {calm}");
        // A change of type waits for the band to fade out, then fades in.
        let mut eq = Equaliser::new(rate, 1, &eq_of(&[boost]));
        eq.set(&eq_of(&[Band { kind: BandKind::Peak, ..boost }]), false);
        assert_eq!(eq.slots[0].filter.kind, BandKind::LowShelf);
        let mut x = tone(4800);
        for c in x.chunks_mut(CHUNK) {
            eq.process(c);
            eq.tick();
        }
        assert_eq!(eq.slots[0].filter.kind, BandKind::Peak);
        assert!(eq.slots[0].switch.is_on());
    }

    #[test]
    fn the_low_cut_cuts_below_its_corner() {
        let s = settings::LowCut { on: true, hz: 120 };
        let mut lc = LowCut::new(48000, &s);
        assert!(sine_through(48000, 30., |c| lc.process(c)) < -20.);
        let mut lc = LowCut::new(48000, &s);
        assert!(sine_through(48000, 1000., |c| lc.process(c)).abs() < 0.05);
        let mut lc = LowCut::new(48000, &settings::LowCut { on: true, hz: 80 });
        let at_corner = sine_through(48000, 80., |c| lc.process(c));
        assert!((at_corner + 3.).abs() < 0.2, "{at_corner}");
    }

    #[test]
    fn a_moving_filter_glides_to_its_new_coefficients() {
        let mut f = Glide::new(BandKind::Peak, 48000, 1000., 0., 1.);
        let start = *f.coefs();
        f.set(2000., 12., 2., false);
        f.tick();
        assert_ne!(*f.coefs(), start);
        for _ in 0..100 {
            f.tick();
        }
        assert_eq!(*f.coefs(), Coefs::peaking(48000., (2000f32.log2() as f64).exp2(), 12., (2f32.log2() as f64).exp2()));
    }

    /// A noisy signal with two tones, the same every time.
    fn input(n: usize) -> Vec<f32> {
        let mut seed = 0x1234_5678u32;
        (0..n)
            .map(|i| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let t = i as f32 / 48000.;
                (seed as f32 / u32::MAX as f32 - 0.5) * 0.3 + (std::f32::consts::TAU * 97. * t).sin() * 0.2 + (std::f32::consts::TAU * 3100. * t).sin() * 0.1
            })
            .collect()
    }

    fn hash(x: &[f32]) -> u64 {
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        for v in x {
            for b in v.to_bits().to_le_bytes() {
                h ^= b as u64;
                h = h.wrapping_mul(0x0000_0100_0000_01b3);
            }
        }
        h
    }

    #[test]
    #[cfg_attr(not(target_os = "linux"), ignore = "sines and powers differ in the last bit between systems, and the hashes are Linux's")]
    fn the_four_old_bands_sound_bit_for_bit_as_before() {
        // The hashes are of what the equaliser of 0.1.19-beta.7 (four fixed bands) put out
        // for the same input and changes: the bands it reads as now give exactly
        // the same samples, moving, switching off and on, at another rate and in
        // blocks of 7.
        let rate = 48000;
        let n = rate as usize * 2;
        let mut x = input(n);
        // Broadcast's bands then.
        let broadcast = settings::Equaliser {
            on: true,
            bands: crate::eq::Legacy {
                low_shelf: crate::eq::LegacyBand { hz: 100.0, gain_db: 2.5, q: 0.71 },
                peak_1: crate::eq::LegacyBand { hz: 300.0, gain_db: -2.5, q: 1.0 },
                peak_2: crate::eq::LegacyBand { hz: 4000.0, gain_db: 3.0, q: 1.0 },
                high_shelf: crate::eq::LegacyBand { hz: 10000.0, gain_db: 2.0, q: 0.71 },
            }
            .bands(),
        };
        let mut s = broadcast;
        let mut eq = Equaliser::new(rate, 1, &s);
        for (i, c) in x.chunks_mut(CHUNK).enumerate() {
            let at = i * CHUNK;
            if at == 24000 {
                s.bands.as_mut_slice()[1] = Band::new(BandKind::Peak, 250., 6., 2.);
                s.bands.as_mut_slice()[3].gain_db = -4.;
                eq.set(&s, false);
            }
            if at == 48000 {
                s.on = false;
                eq.set(&s, false);
            }
            if at == 60000 {
                s.on = true;
                s.bands.as_mut_slice()[2] = Band::new(BandKind::Peak, 6000., -8., 0.5);
                eq.set(&s, false);
            }
            eq.process(c);
            eq.tick();
        }
        assert_eq!(hash(&x), 0x66a4_9324_cfb6_803d);
        let mut y = input(n);
        let mut eq = Equaliser::new(rate, 1, &settings::Settings::default().eq);
        for c in y.chunks_mut(CHUNK) {
            eq.process(c);
            eq.tick();
        }
        assert_eq!(hash(&y), 0x1ab1_622b_1aee_a53f);
        assert_eq!(y, input(n), "flat: untouched");
        let mut z = input(n);
        let mut eq = Equaliser::new(44100, 1, &broadcast);
        for c in z.chunks_mut(7) {
            eq.process(c);
        }
        assert_eq!(hash(&z), 0x565c_fb01_757f_eda4);
    }
}
