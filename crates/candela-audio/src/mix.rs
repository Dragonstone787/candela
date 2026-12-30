//! Mixing several sources into one: each stream is folded to mono and brought to
//! one sample rate (linear interpolation, plenty for levels, beats and 16 bands),
//! then the streams are added up.
//!
//! Streams arrive at their own pace: loopback sends nothing while nothing plays,
//! a microphone sends all the time. Each [`Mixer::take`] hands out as much as the
//! fullest stream has, the others counting as silence where they have nothing
//! yet; whatever they bring later follows on. A stream that runs a packet late
//! is so shifted by a few milliseconds, which lights can't show.

/// Folds interleaved frames to mono and resamples them to the mix's rate.
#[derive(Clone, Debug)]
struct Lane {
    /// Input frames per output frame.
    step: f64,
    /// Where the next output frame falls, in input frames from `last`.
    pos: f64,
    /// The last input frame of the previous push (interpolation runs across pushes).
    last: Option<f32>,
    out: Vec<f32>,
}

impl Lane {
    fn new(rate: u32, target: u32) -> Self {
        Self {
            step: f64::from(rate.max(1)) / f64::from(target.max(1)),
            pos: 0.0,
            last: None,
            out: Vec::new(),
        }
    }

    fn push(&mut self, samples: &[f32], channels: usize) {
        let channels = channels.max(1);
        let scale = 1.0 / channels as f32;
        let mono = samples
            .chunks_exact(channels)
            .map(|f| f.iter().sum::<f32>() * scale);
        if self.step == 1.0 {
            self.out.extend(mono);
            return;
        }
        // Frame 0 is `last` (or the first new frame); positions count from it.
        let mut prev = self.last;
        for x in mono {
            let Some(p) = prev else {
                // The very first frame: nothing to interpolate from.
                prev = Some(x);
                self.out.push(x);
                self.pos = self.step;
                continue;
            };
            // Output frames between `p` (at 0) and `x` (at 1).
            while self.pos <= 1.0 {
                let f = self.pos as f32;
                self.out.push(p + (x - p) * f);
                self.pos += self.step;
            }
            self.pos -= 1.0;
            prev = Some(x);
        }
        self.last = prev;
    }
}

/// Mixes streams of different rates and channel counts into mono at one rate.
#[derive(Clone, Debug)]
pub(crate) struct Mixer {
    rate: u32,
    lanes: Vec<Lane>,
}

impl Mixer {
    /// A mix at `rate` of streams at `rates`.
    pub(crate) fn new(rate: u32, rates: &[u32]) -> Self {
        Self {
            rate,
            lanes: rates.iter().map(|&r| Lane::new(r, rate)).collect(),
        }
    }

    pub(crate) fn rate(&self) -> u32 {
        self.rate
    }

    /// Adds interleaved samples of stream `i`.
    pub(crate) fn push(&mut self, i: usize, samples: &[f32], channels: usize) {
        if let Some(lane) = self.lanes.get_mut(i) {
            lane.push(samples, channels);
        }
    }

    /// Appends the mix of everything pushed so far to `out` (mono), as long as the
    /// fullest stream; streams with less count as silence for the rest.
    pub(crate) fn take(&mut self, out: &mut Vec<f32>) {
        let n = self.lanes.iter().map(|l| l.out.len()).max().unwrap_or(0);
        if n == 0 {
            return;
        }
        let start = out.len();
        out.resize(start + n, 0.0);
        for lane in &mut self.lanes {
            for (o, x) in out[start..].iter_mut().zip(&lane.out) {
                *o += x;
            }
            lane.out.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(rate: u32, hz: f32, secs: f32, channels: usize) -> Vec<f32> {
        let n = (rate as f32 * secs) as usize;
        (0..n)
            .flat_map(|i| {
                let x = (std::f32::consts::TAU * hz * i as f32 / rate as f32).sin() * 0.5;
                std::iter::repeat_n(x, channels)
            })
            .collect()
    }

    #[test]
    fn same_rate_streams_fold_to_mono_and_add_up() {
        let mut m = Mixer::new(48_000, &[48_000, 48_000]);
        m.push(0, &[0.2, 0.4, 0.2, 0.4], 2);
        m.push(1, &[0.1], 1);
        let mut out = Vec::new();
        m.take(&mut out);
        // Two frames: the second stream had only one, the rest is silence.
        assert_eq!(out.len(), 2);
        assert!((out[0] - 0.4).abs() < 1e-6 && (out[1] - 0.3).abs() < 1e-6, "{out:?}");
        // Taken: nothing is left.
        let mut again = Vec::new();
        m.take(&mut again);
        assert!(again.is_empty());
        assert_eq!(m.rate(), 48_000);
    }

    #[test]
    fn other_rates_are_resampled_in_time_and_shape() {
        for rate in [44_100u32, 16_000, 96_000] {
            let mut m = Mixer::new(48_000, &[rate]);
            let input = sine(rate, 440.0, 1.0, 2);
            // In uneven pieces, as packets come.
            for chunk in input.chunks(2 * 441) {
                m.push(0, chunk, 2);
            }
            let mut out = Vec::new();
            m.take(&mut out);
            assert!(
                (47_900..=48_100).contains(&out.len()),
                "{rate}: {} frames",
                out.len()
            );
            // Still a 440 Hz sine: compare with the ideal one.
            let ideal = sine(48_000, 440.0, 1.0, 1);
            let err = out
                .iter()
                .zip(&ideal)
                .take(47_000)
                .map(|(a, b)| (a - b).abs())
                .fold(0.0f32, f32::max);
            assert!(err < 0.06, "{rate}: off by {err}");
        }
    }
}
