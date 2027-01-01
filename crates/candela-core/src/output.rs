//! How a device's 8-bit values are made from the engine's linear light: the
//! transfer curve, and optional temporal dithering.
//!
//! The engine mixes in linear light. Until now every device got sRGB-encoded
//! values, as a monitor expects; that stays the default. LEDs are driven by PWM,
//! though: the light they give is proportional to the value they get, so for them
//! `linear` shows the light the scene means (darker mid-tones, deeper colours), and
//! a gamma number lies in between. Dithering shows the levels between two 8-bit
//! values by alternating between them from frame to frame, which smooths slow
//! fades and dim colours, where one 8-bit step is a visible jump.

use crate::color::{Rgb, encode_table, linear_to_srgb, unit};
use serde::de::{self, Unexpected, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;

/// The transfer curve from linear light to a device's 8-bit values. In JSON:
/// `"srgb"`, `"linear"` or a number from 1.0 to 3.0.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Gamma {
    /// The sRGB curve, as a monitor expects: Candela's output so far.
    #[default]
    Srgb,
    /// Values proportional to the light, for LEDs driven by PWM.
    Linear,
    /// `value = light ^ (1 / gamma)`, gamma from 1.0 to 3.0 (2.2 is close to sRGB).
    Power(f32),
}

impl Gamma {
    pub const MIN: f32 = 1.0;
    pub const MAX: f32 = 3.0;

    /// A power curve, if `gamma` is from [`Gamma::MIN`] to [`Gamma::MAX`].
    pub fn power(gamma: f64) -> Option<Self> {
        (gamma.is_finite() && (f64::from(Self::MIN)..=f64::from(Self::MAX)).contains(&gamma))
            .then_some(Gamma::Power(gamma as f32))
    }

    /// Linear light (0..=1) to the encoded value (0..=1).
    pub(crate) fn apply(self, c: f32) -> f32 {
        match self {
            Gamma::Srgb => linear_to_srgb(c),
            Gamma::Linear => c,
            Gamma::Power(g) => c.powf(1.0 / g),
        }
    }
}

impl Serialize for Gamma {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match *self {
            Gamma::Srgb => s.serialize_str("srgb"),
            Gamma::Linear => s.serialize_str("linear"),
            // To three decimals, as an f64: an f32 would show all its binary
            // digits in JSON (2.200000047683716).
            Gamma::Power(g) => s.serialize_f64((f64::from(g) * 1000.0).round() / 1000.0),
        }
    }
}

impl<'de> Deserialize<'de> for Gamma {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct GammaVisitor;
        impl Visitor<'_> for GammaVisitor {
            type Value = Gamma;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("\"srgb\", \"linear\" or a number from 1.0 to 3.0")
            }
            fn visit_str<E: de::Error>(self, v: &str) -> Result<Gamma, E> {
                match v.trim().to_ascii_lowercase().as_str() {
                    "srgb" => Ok(Gamma::Srgb),
                    "linear" => Ok(Gamma::Linear),
                    _ => Err(E::invalid_value(Unexpected::Str(v), &self)),
                }
            }
            fn visit_f64<E: de::Error>(self, v: f64) -> Result<Gamma, E> {
                Gamma::power(v).ok_or_else(|| E::invalid_value(Unexpected::Float(v), &self))
            }
            fn visit_u64<E: de::Error>(self, v: u64) -> Result<Gamma, E> {
                Gamma::power(v as f64)
                    .ok_or_else(|| E::invalid_value(Unexpected::Unsigned(v), &self))
            }
            fn visit_i64<E: de::Error>(self, v: i64) -> Result<Gamma, E> {
                Gamma::power(v as f64).ok_or_else(|| E::invalid_value(Unexpected::Signed(v), &self))
            }
        }
        d.deserialize_any(GammaVisitor)
    }
}

/// A device's output settings: `{"gamma": "srgb", "dither": false}` by default,
/// which gives exactly the values Candela always sent.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct OutputCurve {
    #[serde(default)]
    pub gamma: Gamma,
    /// Temporal dithering: the levels between two 8-bit values are shown by
    /// alternating between them from frame to frame. Frames then keep changing,
    /// so the render loop never rests while a device dithers.
    #[serde(default)]
    pub dither: bool,
}

impl OutputCurve {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// Makes one device's 8-bit values in one frame.
pub(crate) struct Encoder {
    curve: OutputCurve,
    frame: u64,
}

impl Encoder {
    /// `frame` counts rendered frames: dithering moves on with it.
    pub(crate) fn new(curve: OutputCurve, frame: u64) -> Self {
        Self { curve, frame }
    }

    /// One LED's linear light (each channel clamped to 0..=1) as 8-bit values; `led`
    /// is its index in the device, which spreads the dithering.
    pub(crate) fn rgb(&self, led: usize, [r, g, b]: [f32; 3]) -> Rgb {
        if self.curve.is_default() {
            // Exactly what `Color::to_rgb8` gives.
            let t = encode_table();
            return Rgb::new(t.encode(r), t.encode(g), t.encode(b));
        }
        Rgb::new(
            self.channel(led, 0, r),
            self.channel(led, 1, g),
            self.channel(led, 2, b),
        )
    }

    /// Whether it dithers.
    pub(crate) fn dithers(&self) -> bool {
        self.curve.dither
    }

    /// One LED's linear light as the values [`Encoder::rgb`] rounds, in 8.8 fixed
    /// point (256 to an 8-bit step): what a device that dithers is handed besides
    /// its frame, so frames mixed for a slow device are dithered once, as they go
    /// out ([`dither`]).
    pub(crate) fn fine(&self, [r, g, b]: [f32; 3]) -> [u16; 3] {
        let fine = |c: f32| (self.curve.gamma.apply(unit(c)) * 255.0 * 256.0).round().clamp(0.0, 65_535.0) as u16;
        [fine(r), fine(g), fine(b)]
    }

    fn channel(&self, led: usize, channel: usize, c: f32) -> u8 {
        let c = unit(c);
        let v = self.curve.gamma.apply(c) * 255.0;
        let threshold = if self.curve.dither {
            dither_threshold(self.frame, led, channel)
        } else {
            0.5
        };
        (v + threshold) as u8
    }
}

/// LED `led`'s values in 8.8 fixed point ([`Encoder::fine`]) as 8-bit values,
/// dithered as frame `frame` of the device's own count: the same as the engine
/// dithers, for frames a device's worker mixed.
pub fn dither(fine: [u16; 3], frame: u64, led: usize) -> Rgb {
    let channel = |i: usize| (f32::from(fine[i]) / 256.0 + dither_threshold(frame, led, i)).min(255.0) as u8;
    Rgb::new(channel(0), channel(1), channel(2))
}

/// The dither threshold, in 0..1, of one LED's channel in frame `frame`: the value
/// is rounded down after adding it. One LED and channel steps through a
/// golden-ratio sequence, which spreads its thresholds evenly over any run of
/// frames, so the values average out to the exact level and alternate as fast as
/// they can; LEDs and channels start at different points of it (an R2 sequence),
/// so neighbours don't flicker in step.
fn dither_threshold(frame: u64, led: usize, channel: usize) -> f32 {
    const GOLDEN: f64 = 0.618_033_988_749_894_9;
    const R2: [f64; 2] = [0.754_877_666_246_692_7, 0.569_840_290_998_053_3];
    let start = led as f64 * R2[0] + channel as f64 * R2[1];
    // Frames wrap long before an f64 loses the fraction (a billion frames is half a year).
    ((start + (frame % 1_000_000_007) as f64 * GOLDEN).fract()) as f32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::color::Color;

    #[test]
    fn gamma_reads_and_writes_json() {
        let read = |j: serde_json::Value| serde_json::from_value::<Gamma>(j);
        assert_eq!(read(serde_json::json!("srgb")).unwrap(), Gamma::Srgb);
        assert_eq!(read(serde_json::json!("Linear")).unwrap(), Gamma::Linear);
        assert_eq!(read(serde_json::json!(2.2)).unwrap(), Gamma::Power(2.2));
        assert_eq!(read(serde_json::json!(3)).unwrap(), Gamma::Power(3.0));
        for bad in [
            serde_json::json!(0.5),
            serde_json::json!(3.5),
            serde_json::json!("gamma"),
            serde_json::json!(null),
        ] {
            let e = read(bad.clone()).unwrap_err().to_string();
            assert!(
                e.contains("\"srgb\", \"linear\" or a number from 1.0 to 3.0"),
                "{bad}: {e}"
            );
        }
        for g in [Gamma::Srgb, Gamma::Linear, Gamma::Power(1.8)] {
            assert_eq!(read(serde_json::to_value(g).unwrap()).unwrap(), g);
        }
        assert_eq!(
            serde_json::to_value(Gamma::Power(2.2)).unwrap(),
            serde_json::json!(2.2)
        );
        let c: OutputCurve = serde_json::from_str("{}").unwrap();
        assert!(c.is_default());
        assert_eq!(
            serde_json::to_value(c).unwrap(),
            serde_json::json!({ "gamma": "srgb", "dither": false })
        );
    }

    #[test]
    fn the_default_curve_is_what_was_always_sent() {
        let e = Encoder::new(OutputCurve::default(), 7);
        for i in 0..=2000 {
            let c = i as f32 / 2000.0;
            let rgb = e.rgb(i, [c, c * 0.5, 1.0 - c]);
            assert_eq!(rgb, Color::rgb(c, c * 0.5, 1.0 - c).to_rgb8());
        }
    }

    #[test]
    fn linear_and_power_curves() {
        let linear = Encoder::new(
            OutputCurve {
                gamma: Gamma::Linear,
                dither: false,
            },
            0,
        );
        // Half the light is half the value, where sRGB would send 188.
        assert_eq!(linear.rgb(0, [0.5, 0.0, 1.0]), Rgb::new(128, 0, 255));
        assert_eq!(Color::rgb(0.5, 0.0, 1.0).to_rgb8(), Rgb::new(188, 0, 255));
        let g22 = Encoder::new(
            OutputCurve {
                gamma: Gamma::Power(2.2),
                dither: false,
            },
            0,
        );
        let v = g22.rgb(0, [0.5, 0.2, 0.0]);
        assert_eq!(v, Rgb::new(186, 123, 0), "close to sRGB in the mid-tones");
        // Out of range and not a number stay in 0..=255.
        assert_eq!(linear.rgb(0, [2.0, -1.0, f32::NAN]), Rgb::new(255, 0, 0));
    }

    #[test]
    fn values_before_rounding_dither_as_the_engine_does() {
        let curve = OutputCurve {
            gamma: Gamma::Srgb,
            dither: true,
        };
        let mut same = 0;
        for i in 0..1000u64 {
            let c = (i as f32 / 1000.0).powi(2);
            let e = Encoder::new(curve, i);
            same += usize::from(dither(e.fine([c, c / 2.0, 0.0]), i, 3) == e.rgb(3, [c, c / 2.0, 0.0]));
        }
        // Only a value within a 256th of a step of a threshold may round the other way.
        assert!(same >= 990, "{same}");
    }

    #[test]
    fn dithering_averages_to_the_exact_level() {
        for gamma in [Gamma::Linear, Gamma::Srgb] {
            let curve = OutputCurve {
                gamma,
                dither: true,
            };
            // A level a third of the way from 2 to 3 (in linear: exactly 2.3333 / 255).
            let c = match gamma {
                Gamma::Linear => 7.0 / 3.0 / 255.0,
                _ => crate::color::srgb_to_linear(7.0 / 3.0 / 255.0),
            };
            let frames = 600;
            let mut sum = 0u32;
            let mut seen = std::collections::BTreeSet::new();
            for f in 0..frames {
                let v = Encoder::new(curve, f).rgb(5, [c, c, c]).r;
                seen.insert(v);
                sum += u32::from(v);
            }
            let avg = sum as f32 / frames as f32;
            assert!((avg - 7.0 / 3.0).abs() < 0.01, "{gamma:?}: {avg}");
            assert_eq!(
                seen.into_iter().collect::<Vec<_>>(),
                vec![2, 3],
                "only the two neighbours"
            );
        }
        // Neighbouring LEDs don't flicker in step.
        let curve = OutputCurve {
            gamma: Gamma::Linear,
            dither: true,
        };
        let c = 2.5 / 255.0;
        let same = (0..60u64).filter(|&f| {
            let e = Encoder::new(curve, f);
            e.rgb(0, [c, c, c]).r == e.rgb(1, [c, c, c]).r
        });
        assert!(same.count() < 50);
        // Exact levels don't dither at all.
        for f in 0..50 {
            assert_eq!(
                Encoder::new(curve, f).rgb(3, [0.0, 1.0, 0.2]),
                Rgb::new(0, 255, 51)
            );
        }
    }
}
