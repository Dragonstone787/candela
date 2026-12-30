//! Drift control (section 8.2 of docs/protocols/windows-audio-mixes.md): every
//! channel runs on some device's clock and the stream mix on the microphone's,
//! which differ by up to a few hundred parts per million. The mix is paced by the
//! microphone, so each channel's FIFO would slowly fill up or run dry; a
//! proportional-integral controller on the FIFO's fill, low-pass filtered over
//! about a second (so the 10 ms packet steps don't shake it), nudges that
//! channel's resampling step instead, by ±1000 ppm at most.
//!
//! The loop: the fill error e (frames) changes as S · (d − c), where S is the
//! channel's rate, d its clock's offset and c the correction. With
//! c = Kp · e + Ki · ∫e, that is a second-order loop; the gains below make it
//! critically damped at 0.01 Hz, so it settles in about two minutes and never
//! rings. Slower than it could be on purpose: packets of 10 ms counted by a mix
//! thread that wakes every 2 ms make the fill jump by a tick's frames now and
//! then (more often the faster the clock runs), and a faster loop would chase
//! those jumps. The integral alone is the clock's offset found ([`Drift::ppm`]),
//! steady to a few parts per million; the correction applied adds the
//! proportional part, which follows the jumps a little (a hundred parts per
//! million at most, far below what an ear hears).

/// The largest correction, in parts per million (8.4).
pub const MAX_PPM: f64 = 1000.0;
/// The fill's low-pass time constant, in seconds.
const SMOOTH_S: f64 = 1.0;
/// The loop's natural frequency, in radians per second (0.01 Hz).
const LOOP_RAD_S: f64 = std::f64::consts::TAU * 0.01;

/// One channel's controller.
#[derive(Clone, Debug)]
pub struct Drift {
    /// The fill wanted, in the channel's frames.
    target: f64,
    kp: f64,
    ki: f64,
    /// The low-passed fill, once there is one.
    smooth: Option<f64>,
    /// The integral part of the correction (a factor, like the correction).
    integral: f64,
    correction: f64,
}

impl Drift {
    /// A controller keeping a FIFO of a channel at `rate` frames a second at
    /// `target` frames.
    pub fn new(target: f64, rate: f64) -> Drift {
        let rate = if rate.is_finite() && rate > 0.0 { rate } else { 48_000.0 };
        Drift {
            target,
            kp: 2.0 * LOOP_RAD_S / rate,
            ki: LOOP_RAD_S * LOOP_RAD_S / rate,
            smooth: None,
            integral: 0.0,
            correction: 0.0,
        }
    }

    /// Starts over, at `ppm` (a clock already measured, or 0).
    pub fn reset(&mut self, ppm: f64) {
        self.smooth = None;
        self.integral = (ppm / 1e6).clamp(-MAX_PPM / 1e6, MAX_PPM / 1e6);
        self.correction = self.integral;
    }

    /// Takes the fill now (frames held, in the channel's frames) `dt` seconds
    /// after the last call, and returns the correction: the step is the rates'
    /// ratio times 1 plus it (positive when the channel's clock runs fast).
    pub fn update(&mut self, fill: f64, dt: f64) -> f64 {
        let limit = MAX_PPM / 1e6;
        if !fill.is_finite() || !dt.is_finite() || dt <= 0.0 {
            return self.correction;
        }
        let smooth = match self.smooth {
            None => fill,
            Some(s) => s + (fill - s) * (dt / SMOOTH_S).min(1.0),
        };
        self.smooth = Some(smooth);
        let error = smooth - self.target;
        self.integral = (self.integral + self.ki * error * dt).clamp(-limit, limit);
        self.correction = (self.kp * error + self.integral).clamp(-limit, limit);
        self.correction
    }

    /// The channel's clock against the microphone's as found so far (the
    /// integral part), in parts per million: positive when it runs fast.
    pub fn ppm(&self) -> f64 {
        self.integral * 1e6
    }


    /// The low-passed fill, in frames.
    pub fn fill(&self) -> Option<f64> {
        self.smooth
    }

}

#[cfg(test)]
mod tests {
    use super::*;

    /// A channel whose clock runs `ppm` fast against the microphone's: packets of
    /// 480 frames every 10 ms of its own time, taken by the mix every 2 ms of the
    /// microphone's time through the controller. Returns the fill (frames) and
    /// correction (ppm) every second, and the lowest fill once settled.
    fn simulate(ppm: f64, seconds: usize) -> (Vec<(f64, f64)>, f64) {
        let rate = 48_000.0;
        let target = 960.0;
        let mut drift = Drift::new(target, rate);
        let mut fill = target;
        let packet_every = 0.010 / (1.0 + ppm / 1e6);
        let mut next_packet = 0.0;
        let mut seconds_seen = Vec::new();
        let mut lowest_settled = f64::MAX;
        let ticks = seconds * 500;
        for tick in 0..ticks {
            let now = tick as f64 * 0.002;
            while next_packet <= now {
                fill += 480.0;
                next_packet += packet_every;
            }
            let correction = drift.update(fill, 0.002);
            // 96 output frames at the same nominal rate consume 96 · (1 + c).
            fill -= 96.0 * (1.0 + correction);
            if tick % 500 == 499 {
                seconds_seen.push((fill, drift.ppm()));
            }
            if now > 120.0 {
                lowest_settled = lowest_settled.min(fill);
            }
        }
        (seconds_seen, lowest_settled)
    }

    #[test]
    fn a_fast_clock_is_found_and_the_fifo_held_at_its_target() {
        for (ppm, within) in [(300.0, 10.0), (-300.0, 10.0), (800.0, 10.0), (-50.0, 40.0)] {
            let (seen, lowest) = simulate(ppm, 300);
            // From the third minute on, the clock found stays close.
            for (second, (_, found)) in seen.iter().enumerate().skip(180) {
                assert!((found - ppm).abs() < within, "{ppm} ppm: found {found} at {second} s");
            }
            // The fill swings by one packet (480) between packets; on average it
            // stays near the target.
            let (fill, _) = seen[seen.len() - 1];
            let average: f64 = seen[180..].iter().map(|(f, _)| f).sum::<f64>() / (seen.len() - 180) as f64;
            assert!((average - 960.0).abs() < 350.0, "{ppm} ppm: average fill {average}, last {fill}");
            // Never close to running dry once settled.
            assert!(lowest > 200.0, "{ppm} ppm: lowest fill {lowest}");
        }
    }

    #[test]
    fn corrections_stay_within_the_limit() {
        // A clock 3000 ppm off can't be followed (the FIFO's limit handles that);
        // the correction and the clock found stop at 1000 ppm.
        let (seen, _) = simulate(3000.0, 60);
        assert!(seen.iter().all(|(_, ppm)| ppm.abs() <= MAX_PPM + 1e-9));
        assert!((seen[seen.len() - 1].1 - MAX_PPM).abs() < 1e-6);
        let mut d = Drift::new(960.0, 48_000.0);
        assert_eq!(d.update(f64::NAN, 0.002), 0.0, "nonsense changes nothing");
        d.reset(250.0);
        assert!((d.ppm() - 250.0).abs() < 1e-9, "starts from a measured clock");
        d.reset(5000.0);
        assert!((d.ppm() - MAX_PPM).abs() < 1e-9);
    }
}
