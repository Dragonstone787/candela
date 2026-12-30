//! Colour conversions for captured pictures: sRGB bytes, half floats and HDR tone
//! mapping.

use candela_core::color::srgb_to_linear;
use std::sync::OnceLock;

/// SDR white in scRGB units (1.0 = 80 nits) when the display doesn't report its
/// level: 200 nits.
pub(crate) const DEFAULT_SDR_WHITE: f32 = 2.5;

/// Below this level (relative to SDR white) colours pass through unchanged; above
/// it, highlights roll off smoothly towards 1.
const KNEE: f32 = 0.75;

/// sRGB-encoded byte to linear light.
pub(crate) fn srgb_lut() -> &'static [f32; 256] {
    static LUT: OnceLock<[f32; 256]> = OnceLock::new();
    LUT.get_or_init(|| std::array::from_fn(|i| srgb_to_linear(i as f32 / 255.0)))
}

/// sRGB-encoded 10-bit value to linear light.
pub(crate) fn srgb10_lut() -> &'static [f32; 1024] {
    static LUT: OnceLock<[f32; 1024]> = OnceLock::new();
    LUT.get_or_init(|| std::array::from_fn(|i| srgb_to_linear(i as f32 / 1023.0)))
}

/// IEEE 754 half-precision bits to `f32`.
pub(crate) fn f16_to_f32(h: u16) -> f32 {
    let sign = u32::from(h & 0x8000) << 16;
    let exp = u32::from((h >> 10) & 0x1f);
    let mant = u32::from(h & 0x3ff);
    let bits = match (exp, mant) {
        (0, 0) => sign,
        (0, _) => {
            // Subnormal: shift the mantissa up until it has its implicit leading 1.
            let mut e = 127 - 15 + 1;
            let mut m = mant;
            while m & 0x400 == 0 {
                m <<= 1;
                e -= 1;
            }
            sign | (e << 23) | ((m & 0x3ff) << 13)
        }
        (0x1f, _) => sign | 0x7f80_0000 | (mant << 13),
        _ => sign | ((exp + 127 - 15) << 23) | (mant << 13),
    };
    f32::from_bits(bits)
}

/// `f32` to IEEE 754 half-precision bits (round to nearest; used to synthesise HDR
/// test frames).
pub(crate) fn f32_to_f16(v: f32) -> u16 {
    let bits = v.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exp = ((bits >> 23) & 0xff) as i32;
    let mant = bits & 0x7f_ffff;
    if exp == 0xff {
        return sign | 0x7c00 | if mant != 0 { 0x200 } else { 0 };
    }
    let e = exp - 127 + 15;
    if e >= 0x1f {
        return sign | 0x7c00;
    }
    if e <= 0 {
        if e < -10 {
            return sign;
        }
        return sign | ((mant | 0x80_0000) >> (14 - e)) as u16;
    }
    let m = mant + 0x1000;
    if m & 0x80_0000 != 0 {
        // Rounding carried into the exponent.
        return if e + 1 >= 0x1f {
            sign | 0x7c00
        } else {
            sign | (((e + 1) as u16) << 10)
        };
    }
    sign | ((e as u16) << 10) | ((m >> 13) as u16)
}

/// Maps HDR scRGB (linear, 1.0 = 80 nits) to SDR linear light in 0..=1.
///
/// Colours are first scaled so the display's SDR white level becomes 1.0, so the
/// desktop looks the same as in SDR. Highlights above that roll off on the
/// brightest channel only, which keeps hue and saturation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ToneMap {
    inv_white: f32,
}

impl ToneMap {
    /// `sdr_white` is the scRGB value of SDR white: its level in nits divided by 80.
    pub(crate) fn new(sdr_white: f32) -> Self {
        let white = if sdr_white.is_finite() && sdr_white > 0.0 {
            sdr_white
        } else {
            DEFAULT_SDR_WHITE
        };
        Self {
            inv_white: 1.0 / white,
        }
    }

    pub(crate) fn apply(&self, c: [f32; 3]) -> [f32; 3] {
        // Wide-gamut colours have negative scRGB components; they are clipped.
        let c = c.map(|v| {
            if v.is_finite() {
                v.max(0.0) * self.inv_white
            } else {
                0.0
            }
        });
        let m = c[0].max(c[1]).max(c[2]);
        if m <= KNEE {
            return c;
        }
        let shoulder = KNEE + (1.0 - KNEE) * (1.0 - (-(m - KNEE) / (1.0 - KNEE)).exp());
        let k = shoulder / m;
        c.map(|v| v * k)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_floats_decode() {
        assert_eq!(f16_to_f32(0x3c00), 1.0);
        assert_eq!(f16_to_f32(0x4000), 2.0);
        assert_eq!(f16_to_f32(0xc000), -2.0);
        assert_eq!(f16_to_f32(0x3800), 0.5);
        assert_eq!(f16_to_f32(0x7bff), 65504.0);
        assert_eq!(f16_to_f32(0x0001), 2f32.powi(-24));
        assert_eq!(f16_to_f32(0x0200), 2f32.powi(-15));
        assert_eq!(f16_to_f32(0x0000), 0.0);
        assert!(f16_to_f32(0x7c00).is_infinite());
        assert!(f16_to_f32(0x7e00).is_nan());
    }

    #[test]
    fn half_floats_round_trip() {
        for v in [
            0.0, 1.0, -1.0, 0.5, 2.5, 0.1, 3.3, 1000.0, 65504.0, 1e-5, 6e-8,
        ] {
            let back = f16_to_f32(f32_to_f16(v));
            let tol = (v.abs() * 1e-3).max(6e-8);
            assert!((back - v).abs() <= tol, "{v} -> {back}");
        }
        assert_eq!(f32_to_f16(1e6), 0x7c00, "overflow is infinity");
        for bits in 0..0x7c00u16 {
            assert_eq!(f32_to_f16(f16_to_f32(bits)), bits, "{bits:#06x}");
        }
    }

    #[test]
    fn srgb_lut_matches_the_transfer_function() {
        let lut = srgb_lut();
        assert_eq!(lut[0], 0.0);
        assert_eq!(lut[255], 1.0);
        assert!((lut[128] - 0.2158).abs() < 1e-3);
    }

    #[test]
    fn tone_mapping_keeps_sdr_and_rolls_off_highlights() {
        let tm = ToneMap::new(2.5);
        // Mid tones relative to SDR white pass through unchanged.
        let mid = tm.apply([1.0, 0.5, 0.25]);
        assert!((mid[0] - 0.4).abs() < 1e-6 && (mid[1] - 0.2).abs() < 1e-6);
        // SDR white stays close to white.
        let white = tm.apply([2.5; 3]);
        assert!(white[0] > 0.9 && white[0] < 1.0, "{white:?}");
        // Monotonic and never above 1.
        let mut prev = 0.0;
        for i in 0..400 {
            let v = tm.apply([i as f32 * 0.25, 0.0, 0.0])[0];
            assert!(v >= prev - 1e-6 && v <= 1.0, "{i}: {v}");
            prev = v;
        }
        // A 1000-nit orange highlight keeps its hue (channel ratios).
        let hot = tm.apply([12.5, 6.25, 0.0]);
        assert!(
            hot[0] > 0.99 && (hot[1] / hot[0] - 0.5).abs() < 1e-4,
            "{hot:?}"
        );
        // Out-of-gamut and broken values.
        assert_eq!(tm.apply([-1.0, f32::NAN, f32::INFINITY]), [0.0; 3]);
    }

    #[test]
    fn tone_mapping_follows_the_sdr_white_level() {
        // The same desktop at 80 and 240 nits SDR white maps to the same SDR colour.
        let a = ToneMap::new(1.0).apply([0.5, 0.25, 0.1]);
        let b = ToneMap::new(3.0).apply([1.5, 0.75, 0.3]);
        for i in 0..3 {
            assert!((a[i] - b[i]).abs() < 1e-6);
        }
        assert_eq!(ToneMap::new(0.0), ToneMap::new(DEFAULT_SDR_WHITE));
    }
}
