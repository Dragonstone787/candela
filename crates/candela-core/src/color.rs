//! Colour types and colour math.
//!
//! Rendering happens in linear light ([`Color`]) so blending and fading look right;
//! devices receive 8-bit sRGB ([`Rgb`]).

use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;
use std::sync::OnceLock;

/// An 8-bit sRGB colour, the format devices receive. Serialises as `"#rrggbb"`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    pub const BLACK: Rgb = Rgb::new(0, 0, 0);
    pub const WHITE: Rgb = Rgb::new(255, 255, 255);

    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    /// Formats as `#rrggbb`.
    pub fn to_hex(self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
    }

    /// Parses `#rrggbb` or `rrggbb`.
    pub fn from_hex(s: &str) -> Option<Self> {
        let s = s.trim();
        let s = s.strip_prefix('#').unwrap_or(s);
        if s.len() != 6 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let v = u32::from_str_radix(s, 16).ok()?;
        Some(Self::new((v >> 16) as u8, (v >> 8) as u8, v as u8))
    }

    /// Multiplies every channel by `k` (clamped to 0..=1).
    pub fn scaled(self, k: f32) -> Self {
        let k = k.clamp(0.0, 1.0);
        let f = |c: u8| (c as f32 * k).round() as u8;
        Self::new(f(self.r), f(self.g), f(self.b))
    }

    /// Sum of the three channels; some controllers limit this to stay within power budgets.
    pub fn channel_sum(self) -> u16 {
        self.r as u16 + self.g as u16 + self.b as u16
    }
}

impl fmt::Display for Rgb {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_hex())
    }
}

impl Serialize for Rgb {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.to_hex())
    }
}

impl<'de> Deserialize<'de> for Rgb {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        Rgb::from_hex(&s)
            .ok_or_else(|| D::Error::custom(format!("invalid colour {s:?}, expected \"#rrggbb\"")))
    }
}

/// A linear-light RGBA colour with straight (non-premultiplied) alpha.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Color {
    pub const TRANSPARENT: Color = Color::rgba(0.0, 0.0, 0.0, 0.0);
    pub const BLACK: Color = Color::rgb(0.0, 0.0, 0.0);
    pub const WHITE: Color = Color::rgb(1.0, 1.0, 1.0);

    pub const fn rgba(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self { r, g, b, a }
    }

    pub const fn rgb(r: f32, g: f32, b: f32) -> Self {
        Self::rgba(r, g, b, 1.0)
    }

    pub fn from_rgb8(c: Rgb) -> Self {
        let t = decode_table();
        Self::rgb(t[usize::from(c.r)], t[usize::from(c.g)], t[usize::from(c.b)])
    }

    /// Converts to 8-bit sRGB, clamping and ignoring alpha.
    pub fn to_rgb8(self) -> Rgb {
        let t = encode_table();
        Rgb::new(t.encode(self.r), t.encode(self.g), t.encode(self.b))
    }

    /// HSV defined in sRGB space; `h` in degrees, `s` and `v` in 0..=1. Decoded to
    /// linear light through a table (see [`srgb_to_linear_fast`]): rainbow effects
    /// call this for every LED in every frame.
    pub fn from_hsv(h: f32, s: f32, v: f32) -> Self {
        let [r, g, b] = hsv_to_srgb(h, s, v).map(srgb_to_linear_fast);
        Self::rgb(r, g, b)
    }

    pub fn with_alpha(self, a: f32) -> Self {
        Self { a, ..self }
    }

    /// Scales the colour channels (not alpha) by `k`.
    pub fn scale(self, k: f32) -> Self {
        Self::rgba(self.r * k, self.g * k, self.b * k, self.a)
    }

    /// Linear interpolation of all four channels.
    pub fn lerp(self, o: Color, t: f32) -> Self {
        let t = t.clamp(0.0, 1.0);
        Self::rgba(
            self.r + (o.r - self.r) * t,
            self.g + (o.g - self.g) * t,
            self.b + (o.b - self.b) * t,
            self.a + (o.a - self.a) * t,
        )
    }

    /// Interpolates in OKLab, which keeps perceived brightness even across hues.
    pub fn mix_oklab(self, o: Color, t: f32) -> Self {
        let t = t.clamp(0.0, 1.0);
        let a = linear_to_oklab([self.r, self.g, self.b]);
        let b = linear_to_oklab([o.r, o.g, o.b]);
        let [r, g, bl] = oklab_mix(a, b, t);
        Self::rgba(r, g, bl, self.a + (o.a - self.a) * t)
    }

    /// Relative luminance (Rec. 709 weights) of the linear colour.
    pub fn luminance(self) -> f32 {
        0.2126 * self.r + 0.7152 * self.g + 0.0722 * self.b
    }

    /// Every channel in 0..=1 (alpha untouched); NaN becomes 0.
    pub fn clamped(self) -> Self {
        Self::rgba(unit(self.r), unit(self.g), unit(self.b), self.a)
    }
}

/// `v` clamped to 0..=1, with NaN as 0 (dark, not poisoning what it blends with).
pub(crate) fn unit(v: f32) -> f32 {
    if v.is_nan() { 0.0 } else { v.clamp(0.0, 1.0) }
}

/// HSV (`h` in degrees, `s` and `v` clamped to 0..=1) to sRGB-encoded channels.
fn hsv_to_srgb(h: f32, s: f32, v: f32) -> [f32; 3] {
    let h = h.rem_euclid(360.0) / 60.0;
    let s = s.clamp(0.0, 1.0);
    let v = v.clamp(0.0, 1.0);
    let c = v * s;
    let x = c * (1.0 - ((h % 2.0) - 1.0).abs());
    let m = v - c;
    let (r, g, b) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    [r + m, g + m, b + m]
}

/// The step of [`Color::mix_oklab`] after both colours are in OKLab: mixed there
/// and back in linear light, without negatives. Palettes keep their stops in OKLab
/// and call this directly, so sampling one needs no cube roots.
pub(crate) fn oklab_mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let m = [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ];
    oklab_to_linear(m).map(|v| v.max(0.0))
}

/// One channel to 8-bit sRGB the direct way: the curve with its power function,
/// rounded. [`Color::to_rgb8`] gives exactly this through [`EncodeTable`].
fn encode_exact(c: f32) -> u8 {
    (linear_to_srgb(c.clamp(0.0, 1.0)) * 255.0 + 0.5) as u8
}

/// Buckets of [`EncodeTable`]: fine enough that no bucket holds two steps between
/// output values (the closest steps, in the curve's straight part near black, are
/// 1/3295 apart).
const ENCODE_BUCKETS: usize = 4096;

/// Linear light to 8-bit sRGB without a power function per value, giving exactly
/// what [`encode_exact`] gives: every LED goes through this in every frame.
pub(crate) struct EncodeTable {
    /// `step[k]`: the smallest value that encodes to `k` or more.
    step: [f32; 256],
    /// The output value at the start of each bucket of 0..1.
    start: [u8; ENCODE_BUCKETS],
}

impl EncodeTable {
    fn new() -> Self {
        let mut step = [0.0f32; 256];
        for (k, s) in step.iter_mut().enumerate().skip(1) {
            // Bisect over the bit patterns of 0..=1, which are ordered like the values.
            let (mut lo, mut hi) = (0u32, 1.0f32.to_bits());
            while lo < hi {
                let mid = lo + (hi - lo) / 2;
                if usize::from(encode_exact(f32::from_bits(mid))) >= k {
                    hi = mid;
                } else {
                    lo = mid + 1;
                }
            }
            *s = f32::from_bits(lo);
        }
        let start = std::array::from_fn(|i| encode_exact(i as f32 / ENCODE_BUCKETS as f32));
        Self { step, start }
    }

    /// One channel, clamped to 0..=1 (NaN gives 0).
    pub(crate) fn encode(&self, c: f32) -> u8 {
        if c.is_nan() || c <= 0.0 {
            return 0;
        }
        if c >= 1.0 {
            return 255;
        }
        let bucket = ((c * ENCODE_BUCKETS as f32) as usize).min(ENCODE_BUCKETS - 1);
        // The bucket's first value is at most one step off (rounding at the
        // bucket's edges included); the steps settle it.
        let mut k = self.start[bucket];
        while k > 0 && c < self.step[usize::from(k)] {
            k -= 1;
        }
        while k < 255 && c >= self.step[usize::from(k) + 1] {
            k += 1;
        }
        k
    }
}

pub(crate) fn encode_table() -> &'static EncodeTable {
    static TABLE: OnceLock<EncodeTable> = OnceLock::new();
    TABLE.get_or_init(EncodeTable::new)
}

/// [`srgb_to_linear`] of every 8-bit value, `k / 255`.
fn decode_table() -> &'static [f32; 256] {
    static TABLE: OnceLock<[f32; 256]> = OnceLock::new();
    TABLE.get_or_init(|| std::array::from_fn(|k| srgb_to_linear(k as f32 / 255.0)))
}

/// Steps of [`srgb_to_linear_fast`]'s table.
const DECODE_STEPS: usize = 1024;

/// [`srgb_to_linear`] from a table, interpolated: within 1e-6 of it (the smallest
/// 8-bit step, near black, is 3e-4), exact at 0 and 1, and faster.
pub fn srgb_to_linear_fast(c: f32) -> f32 {
    static TABLE: OnceLock<[f32; DECODE_STEPS + 1]> = OnceLock::new();
    let t = TABLE.get_or_init(|| std::array::from_fn(|i| srgb_to_linear(i as f32 / DECODE_STEPS as f32)));
    let x = c.clamp(0.0, 1.0) * DECODE_STEPS as f32;
    let i = (x as usize).min(DECODE_STEPS - 1);
    t[i] + (t[i + 1] - t[i]) * (x - i as f32)
}

/// sRGB transfer function, decoding (0..=1 in, 0..=1 out).
pub fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// sRGB transfer function, encoding (0..=1 in, 0..=1 out).
pub fn linear_to_srgb(c: f32) -> f32 {
    if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

/// Linear sRGB to OKLab.
pub fn linear_to_oklab([r, g, b]: [f32; 3]) -> [f32; 3] {
    let l = 0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b;
    let m = 0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b;
    let s = 0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b;
    let (l, m, s) = (l.cbrt(), m.cbrt(), s.cbrt());
    [
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    ]
}

/// OKLab to linear sRGB (may be slightly out of gamut; callers clamp).
pub fn oklab_to_linear([l, a, b]: [f32; 3]) -> [f32; 3] {
    let l_ = l + 0.396_337_78 * a + 0.215_803_76 * b;
    let m_ = l - 0.105_561_346 * a - 0.063_854_17 * b;
    let s_ = l - 0.089_484_18 * a - 1.291_485_5 * b;
    let (l3, m3, s3) = (l_ * l_ * l_, m_ * m_ * m_, s_ * s_ * s_);
    [
        4.076_741_7 * l3 - 3.307_711_6 * m3 + 0.230_969_94 * s3,
        -1.268_438 * l3 + 2.609_757_4 * m3 - 0.341_319_38 * s3,
        -0.004_196_086_3 * l3 - 0.703_418_6 * m3 + 1.707_614_7 * s3,
    ]
}

/// How a layer is composited onto the layers below it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlendMode {
    #[default]
    Normal,
    Add,
    Multiply,
    Screen,
    Lighten,
    Darken,
}

/// Composites `src` (straight alpha, scaled by `opacity`) over an opaque `dst`.
///
/// The result is clamped to 0..=1: light added beyond full (two additive layers
/// on one LED) is as bright as an LED gets, and the layers above blend with what
/// the LED will really show instead of with an overflow (a half-transparent black
/// layer over doubled white would otherwise still give full white).
pub fn blend(dst: Color, src: Color, mode: BlendMode, opacity: f32) -> Color {
    let a = (src.a * opacity).clamp(0.0, 1.0);
    // Not a number (an opacity gone wrong) draws nothing, like 0.
    if a.is_nan() || a <= 0.0 {
        return dst;
    }
    let mixed = match mode {
        BlendMode::Normal => src,
        BlendMode::Add => Color::rgb(dst.r + src.r, dst.g + src.g, dst.b + src.b),
        BlendMode::Multiply => Color::rgb(dst.r * src.r, dst.g * src.g, dst.b * src.b),
        BlendMode::Screen => Color::rgb(
            1.0 - (1.0 - dst.r) * (1.0 - src.r),
            1.0 - (1.0 - dst.g) * (1.0 - src.g),
            1.0 - (1.0 - dst.b) * (1.0 - src.b),
        ),
        BlendMode::Lighten => Color::rgb(dst.r.max(src.r), dst.g.max(src.g), dst.b.max(src.b)),
        BlendMode::Darken => Color::rgb(dst.r.min(src.r), dst.g.min(src.g), dst.b.min(src.b)),
    };
    dst.lerp(mixed.with_alpha(1.0), a).with_alpha(1.0).clamped()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_round_trip() {
        let c = Rgb::new(0x12, 0xab, 0xff);
        assert_eq!(c.to_hex(), "#12abff");
        assert_eq!(Rgb::from_hex("#12abff"), Some(c));
        assert_eq!(Rgb::from_hex("12ABFF"), Some(c));
        assert_eq!(Rgb::from_hex("#12abf"), None);
        assert_eq!(Rgb::from_hex("#12abfg"), None);
    }

    #[test]
    fn serde_uses_hex_strings() {
        let c: Rgb = serde_json::from_str("\"#ff8000\"").unwrap();
        assert_eq!(c, Rgb::new(255, 128, 0));
        assert_eq!(serde_json::to_string(&c).unwrap(), "\"#ff8000\"");
        assert!(serde_json::from_str::<Rgb>("\"orange\"").is_err());
    }

    #[test]
    fn srgb_round_trip_every_byte() {
        for v in 0..=255u8 {
            let c = Rgb::new(v, v, v);
            assert_eq!(Color::from_rgb8(c).to_rgb8(), c, "value {v}");
        }
    }

    #[test]
    fn hsv_primaries() {
        assert_eq!(Color::from_hsv(0.0, 1.0, 1.0).to_rgb8(), Rgb::new(255, 0, 0));
        assert_eq!(Color::from_hsv(120.0, 1.0, 1.0).to_rgb8(), Rgb::new(0, 255, 0));
        assert_eq!(Color::from_hsv(240.0, 1.0, 1.0).to_rgb8(), Rgb::new(0, 0, 255));
        assert_eq!(Color::from_hsv(360.0, 1.0, 1.0).to_rgb8(), Rgb::new(255, 0, 0));
        assert_eq!(Color::from_hsv(0.0, 0.0, 1.0).to_rgb8(), Rgb::WHITE);
    }

    #[test]
    fn oklab_round_trip() {
        for c in [[1.0, 0.0, 0.0], [0.2, 0.5, 0.9], [0.0, 0.0, 0.0], [1.0, 1.0, 1.0]] {
            let back = oklab_to_linear(linear_to_oklab(c));
            for i in 0..3 {
                assert!((back[i] - c[i]).abs() < 1e-3, "{c:?} -> {back:?}");
            }
        }
    }

    #[test]
    fn blend_modes() {
        let red = Color::rgb(1.0, 0.0, 0.0);
        let blue = Color::rgb(0.0, 0.0, 1.0);
        assert_eq!(blend(red, blue, BlendMode::Normal, 1.0), blue);
        assert_eq!(blend(red, blue, BlendMode::Normal, 0.0), red);
        let half = blend(red, blue, BlendMode::Normal, 0.5);
        assert!((half.r - 0.5).abs() < 1e-6 && (half.b - 0.5).abs() < 1e-6);
        assert_eq!(blend(red, blue, BlendMode::Add, 1.0), Color::rgb(1.0, 0.0, 1.0));
        assert_eq!(blend(red, blue, BlendMode::Multiply, 1.0), Color::BLACK);
        assert_eq!(blend(red, Color::TRANSPARENT, BlendMode::Normal, 1.0), red);
    }

    #[test]
    fn additive_layers_stop_at_full() {
        let orange = Color::rgb(0.8, 0.6, 0.0);
        // Twice the light of each channel, but never more than an LED can show.
        assert_eq!(blend(orange, orange, BlendMode::Add, 1.0), Color::rgb(1.0, 1.0, 0.0));
        let white = blend(Color::WHITE, Color::WHITE, BlendMode::Add, 1.0);
        assert_eq!(white, Color::WHITE);
        // So the layers above see what the LED shows: half-transparent black over
        // the doubled white is half as bright, not still full white (2.0 halved).
        let dimmed = blend(white, Color::BLACK, BlendMode::Normal, 0.5);
        assert!((dimmed.r - 0.5).abs() < 1e-6, "{dimmed:?}");
        // Screen over an out-of-range colour can't go past full either.
        let hot = Color::rgb(3.0, -1.0, f32::NAN);
        let c = blend(Color::BLACK, hot, BlendMode::Screen, 1.0);
        assert_eq!(c, Color::rgb(1.0, 0.0, 0.0), "clamped, and not a number is dark");
        // An opacity that isn't a number draws nothing.
        assert_eq!(blend(orange, Color::WHITE, BlendMode::Normal, f32::NAN), orange);
    }

    /// Every channel value from black to white once, with the values right at the
    /// output steps and just around them, plus values outside 0..=1.
    fn encode_samples() -> Vec<f32> {
        let t = encode_table();
        let mut v: Vec<f32> = (0..=1.0f32.to_bits()).step_by(997).map(f32::from_bits).collect();
        for &s in &t.step {
            for d in -8i32..=8 {
                v.push(f32::from_bits(s.to_bits().saturating_add_signed(d)));
            }
        }
        for i in 0..=ENCODE_BUCKETS {
            let at = i as f32 / ENCODE_BUCKETS as f32;
            v.extend([at, f32::from_bits(at.to_bits().saturating_sub(1)), f32::from_bits(at.to_bits() + 1)]);
        }
        v.extend([-0.0, -1.0, 1.0, 1.5, 1e30, f32::INFINITY, f32::NEG_INFINITY, f32::NAN, f32::MIN_POSITIVE]);
        v
    }

    #[test]
    fn the_encode_table_is_exact() {
        let t = encode_table();
        for c in encode_samples() {
            assert_eq!(t.encode(c), encode_exact(c), "{c} ({:#x})", c.to_bits());
        }
        // No bucket holds two steps: the lookup moves at most one step.
        for w in t.step[1..].windows(2) {
            assert!(w[1] - w[0] > 1.0 / ENCODE_BUCKETS as f32, "{w:?}");
        }
    }

    /// Every `f32` from 0 to 1 (about a billion): run in release with
    /// `cargo test -p candela-core --release -- --ignored every_value_encodes`.
    #[test]
    #[ignore = "slow: all f32 values in 0..=1"]
    fn every_value_encodes_as_before() {
        let t = encode_table();
        let mut wrong = 0u64;
        for bits in 0..=1.0f32.to_bits() {
            let c = f32::from_bits(bits);
            if t.encode(c) != encode_exact(c) {
                wrong += 1;
            }
        }
        assert_eq!(wrong, 0);
    }

    #[test]
    fn decoding_8_bit_values_is_unchanged() {
        for k in 0..=255u8 {
            let c = Color::from_rgb8(Rgb::new(k, k, k));
            assert_eq!(c.r, srgb_to_linear(k as f32 / 255.0), "{k}");
        }
    }

    /// HSV as it was converted before the table: with the power function.
    fn from_hsv_exact(h: f32, s: f32, v: f32) -> Color {
        let [r, g, b] = hsv_to_srgb(h, s, v).map(srgb_to_linear);
        Color::rgb(r, g, b)
    }

    #[test]
    fn the_fast_decode_is_within_a_hair() {
        let mut worst = 0.0f32;
        for i in 0..=100_000 {
            let c = i as f32 / 100_000.0;
            worst = worst.max((srgb_to_linear_fast(c) - srgb_to_linear(c)).abs());
        }
        assert!(worst < 1e-6, "{worst}");
        assert_eq!((srgb_to_linear_fast(0.0), srgb_to_linear_fast(1.0)), (0.0, 1.0));
        // So HSV colours come out as before, to the 8-bit step.
        for h in (0..3600).map(|d| d as f32 / 10.0) {
            for (s, v) in [(1.0, 1.0), (0.85, 1.0), (0.5, 0.7), (0.2, 0.3)] {
                let (a, b) = (Color::from_hsv(h, s, v).to_rgb8(), from_hsv_exact(h, s, v).to_rgb8());
                let d = |x: u8, y: u8| x.abs_diff(y);
                assert!(d(a.r, b.r) <= 1 && d(a.g, b.g) <= 1 && d(a.b, b.b) <= 1, "{h} {s} {v}: {a} {b}");
            }
        }
    }

    /// Nanoseconds per call of `f` over `n` calls.
    fn time_per_call(n: usize, mut f: impl FnMut(usize) -> f32) -> f64 {
        let start = std::time::Instant::now();
        let mut sink = 0.0f32;
        for i in 0..n {
            sink += f(i);
        }
        std::hint::black_box(sink);
        start.elapsed().as_secs_f64() * 1e9 / n as f64
    }

    /// The per-LED conversions with and without their tables. Run in release with
    /// `cargo test -p candela-core --release -- --ignored --nocapture timing_`.
    #[test]
    #[ignore = "timing; run in release with --nocapture"]
    fn timing_colour_conversions() {
        let n = 4_000_000;
        let x = |i: usize| (i % 10_007) as f32 / 10_007.0;
        let t = encode_table();
        let before = time_per_call(n, |i| f32::from(encode_exact(std::hint::black_box(x(i)))));
        let after = time_per_call(n, |i| f32::from(t.encode(std::hint::black_box(x(i)))));
        println!("linear to 8-bit sRGB: {before:.1} ns with powf, {after:.1} ns with the table");
        assert!(after < before);
        let before = time_per_call(n, |i| srgb_to_linear(std::hint::black_box((i % 256) as f32 / 255.0)));
        let after = time_per_call(n, |i| Color::from_rgb8(std::hint::black_box(Rgb::new(i as u8, 0, 0))).r);
        println!("8-bit sRGB to linear: {before:.1} ns with powf, {after:.1} ns (3 channels) with the table");
        let before = time_per_call(n, |i| srgb_to_linear(std::hint::black_box(x(i))));
        let after = time_per_call(n, |i| srgb_to_linear_fast(std::hint::black_box(x(i))));
        println!("sRGB to linear (HSV): {before:.1} ns with powf, {after:.1} ns with the table");
        assert!(after < before);
    }
}
