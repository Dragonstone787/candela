//! A small radix-2 FFT: iterative, in place, with the twiddle factors and the
//! bit-reversal order worked out once per size. The analysis runs one 2048-point
//! transform about every 10 ms, which this does in a few tens of microseconds.

/// A complex number as `(re, im)`.
pub(crate) type Complex = (f32, f32);

/// A forward FFT of one power-of-two size.
pub(crate) struct Fft {
    n: usize,
    /// `e^(-2πik/n)` for `k` in `0..n/2`.
    twiddles: Vec<Complex>,
    /// Where each index goes in bit-reversed order.
    reversed: Vec<u32>,
}

impl Fft {
    /// An FFT of `n` points; `n` must be a power of two (at least 2).
    pub(crate) fn new(n: usize) -> Self {
        assert!(
            n >= 2 && n.is_power_of_two(),
            "FFT size {n} is not a power of two"
        );
        let bits = n.trailing_zeros();
        let twiddles = (0..n / 2)
            .map(|k| {
                let a = -2.0 * std::f64::consts::PI * k as f64 / n as f64;
                (a.cos() as f32, a.sin() as f32)
            })
            .collect();
        let reversed = (0..n as u32)
            .map(|i| i.reverse_bits() >> (32 - bits))
            .collect();
        Self {
            n,
            twiddles,
            reversed,
        }
    }

    /// Transforms `data` (`len()` values) in place: `X[k] = Σ x[j]·e^(-2πijk/n)`.
    pub(crate) fn forward(&self, data: &mut [Complex]) {
        assert_eq!(data.len(), self.n, "FFT input length");
        for (i, &r) in self.reversed.iter().enumerate() {
            let r = r as usize;
            if i < r {
                data.swap(i, r);
            }
        }
        let mut half = 1;
        while half < self.n {
            // Twiddle stride for butterflies spanning `2 * half` points.
            let stride = self.n / (2 * half);
            for start in (0..self.n).step_by(2 * half) {
                for k in 0..half {
                    let (wr, wi) = self.twiddles[k * stride];
                    let (br, bi) = data[start + k + half];
                    let t = (br * wr - bi * wi, br * wi + bi * wr);
                    let a = data[start + k];
                    data[start + k] = (a.0 + t.0, a.1 + t.1);
                    data[start + k + half] = (a.0 - t.0, a.1 - t.1);
                }
            }
            half *= 2;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The definition, for comparison.
    fn dft(x: &[Complex]) -> Vec<Complex> {
        let n = x.len();
        (0..n)
            .map(|k| {
                x.iter()
                    .enumerate()
                    .fold((0.0f64, 0.0f64), |(re, im), (j, &(xr, xi))| {
                        let a = -2.0 * std::f64::consts::PI * (j * k) as f64 / n as f64;
                        let (c, s) = (a.cos(), a.sin());
                        (
                            re + xr as f64 * c - xi as f64 * s,
                            im + xr as f64 * s + xi as f64 * c,
                        )
                    })
            })
            .map(|(re, im)| (re as f32, im as f32))
            .collect()
    }

    #[test]
    fn matches_the_definition() {
        for n in [2, 4, 8, 64, 256] {
            let x: Vec<Complex> = (0..n)
                .map(|i| {
                    let t = i as f32;
                    (
                        (t * 0.37).sin() + 0.2 * (t * 1.9).cos(),
                        (t * 0.11).cos() * 0.5,
                    )
                })
                .collect();
            let want = dft(&x);
            let mut got = x.clone();
            Fft::new(n).forward(&mut got);
            for (k, (g, w)) in got.iter().zip(&want).enumerate() {
                let err = (g.0 - w.0).abs().max((g.1 - w.1).abs());
                assert!(err < 1e-3 * n as f32, "n {n}, bin {k}: {g:?} vs {w:?}");
            }
        }
    }

    #[test]
    fn a_sine_lands_in_its_bin() {
        let n = 1024;
        let fft = Fft::new(n);
        let mut x: Vec<Complex> = (0..n)
            .map(|i| {
                (
                    (2.0 * std::f32::consts::PI * 37.0 * i as f32 / n as f32).cos(),
                    0.0,
                )
            })
            .collect();
        fft.forward(&mut x);
        let mag = |k: usize| (x[k].0 * x[k].0 + x[k].1 * x[k].1).sqrt();
        assert!((mag(37) - n as f32 / 2.0).abs() < 0.1, "{}", mag(37));
        assert!((mag(n - 37) - n as f32 / 2.0).abs() < 0.1);
        assert!(
            (0..n)
                .filter(|&k| k != 37 && k != n - 37)
                .all(|k| mag(k) < 0.05)
        );
    }

    #[test]
    #[should_panic(expected = "not a power of two")]
    fn other_sizes_are_refused() {
        let _ = Fft::new(1000);
    }
}
