//! A device's channels down to the mix's stereo (section 9.2 of
//! docs/protocols/windows-audio-mixes.md): mono feeds both sides; with more than
//! two channels the centre goes to both sides at −3 dB, every other channel to
//! its own side at −3 dB, and the low-frequency channel is left out. Which
//! channel is which comes from the format's speaker mask, whose set bits name
//! the channels in order; without a mask (or with too few bits) only the first
//! two channels are taken as left and right.

/// −3 dB.
const MINUS_3DB: f32 = std::f32::consts::FRAC_1_SQRT_2;

/// The speaker bits of a channel mask (the values Windows' wave formats use).
mod speaker {
    pub const FRONT_LEFT: u32 = 0x1;
    pub const FRONT_RIGHT: u32 = 0x2;
    pub const FRONT_CENTER: u32 = 0x4;
    pub const LOW_FREQUENCY: u32 = 0x8;
    pub const BACK_LEFT: u32 = 0x10;
    pub const BACK_RIGHT: u32 = 0x20;
    pub const FRONT_LEFT_OF_CENTER: u32 = 0x40;
    pub const FRONT_RIGHT_OF_CENTER: u32 = 0x80;
    pub const BACK_CENTER: u32 = 0x100;
    pub const SIDE_LEFT: u32 = 0x200;
    pub const SIDE_RIGHT: u32 = 0x400;
    pub const TOP_CENTER: u32 = 0x800;
    pub const TOP_FRONT_LEFT: u32 = 0x1000;
    pub const TOP_FRONT_CENTER: u32 = 0x2000;
    pub const TOP_FRONT_RIGHT: u32 = 0x4000;
    pub const TOP_BACK_LEFT: u32 = 0x8000;
    pub const TOP_BACK_CENTER: u32 = 0x1_0000;
    pub const TOP_BACK_RIGHT: u32 = 0x2_0000;
}

/// Each channel's gain into the left and the right side, for `channels`
/// channels laid out as `mask` says (0: no mask).
pub fn gains(channels: usize, mask: u32) -> Vec<(f32, f32)> {
    use speaker::*;
    match channels {
        0 => return Vec::new(),
        1 => return vec![(1.0, 1.0)],
        2 => return vec![(1.0, 0.0), (0.0, 1.0)],
        _ => {}
    }
    let bits: Vec<u32> = (0..32).map(|b| 1u32 << b).filter(|b| mask & b != 0).collect();
    if bits.len() < channels {
        // No layout to go by: the first two as left and right, nothing else.
        let mut out = vec![(0.0, 0.0); channels];
        out[0] = (1.0, 0.0);
        out[1] = (0.0, 1.0);
        return out;
    }
    bits.iter()
        .take(channels)
        .map(|&bit| match bit {
            FRONT_LEFT => (1.0, 0.0),
            FRONT_RIGHT => (0.0, 1.0),
            FRONT_CENTER | BACK_CENTER | TOP_CENTER | TOP_FRONT_CENTER | TOP_BACK_CENTER => (MINUS_3DB, MINUS_3DB),
            LOW_FREQUENCY => (0.0, 0.0),
            BACK_LEFT | FRONT_LEFT_OF_CENTER | SIDE_LEFT | TOP_FRONT_LEFT | TOP_BACK_LEFT => (MINUS_3DB, 0.0),
            BACK_RIGHT | FRONT_RIGHT_OF_CENTER | SIDE_RIGHT | TOP_FRONT_RIGHT | TOP_BACK_RIGHT => (0.0, MINUS_3DB),
            // Bits past the named speakers: nothing.
            _ => (0.0, 0.0),
        })
        .collect()
}

/// Appends interleaved `samples` of `gains.len()` channels to `out` as
/// interleaved stereo; a partial frame at the end is left out.
pub fn down_mix(samples: &[f32], gains: &[(f32, f32)], out: &mut Vec<f32>) {
    let ch = gains.len();
    if ch == 0 {
        return;
    }
    if ch == 2 && gains == [(1.0, 0.0), (0.0, 1.0)] {
        out.extend_from_slice(&samples[..samples.len() - samples.len() % 2]);
        return;
    }
    out.reserve(samples.len() / ch * 2);
    for frame in samples.chunks_exact(ch) {
        let (mut l, mut r) = (0.0f32, 0.0f32);
        for (s, (gl, gr)) in frame.iter().zip(gains) {
            l += s * gl;
            r += s * gr;
        }
        out.push(l);
        out.push(r);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mix(samples: &[f32], channels: usize, mask: u32) -> Vec<f32> {
        let mut out = Vec::new();
        down_mix(samples, &gains(channels, mask), &mut out);
        out
    }

    #[test]
    fn mono_and_stereo() {
        assert_eq!(mix(&[0.5, -0.25], 1, 0), [0.5, 0.5, -0.25, -0.25]);
        assert_eq!(mix(&[0.1, 0.2, 0.3, 0.4, 0.9], 2, 0x3), [0.1, 0.2, 0.3, 0.4], "a partial frame is left out");
    }

    #[test]
    fn surround_folds_to_two_sides() {
        let k = MINUS_3DB;
        // 5.1 (front left, right, centre, low frequency, back left, right).
        let out = mix(&[1.0, 0.0, 0.0, 0.0, 0.0, 0.0], 6, 0x3F);
        assert_eq!(out, [1.0, 0.0]);
        let out = mix(&[0.0, 0.0, 1.0, 0.0, 0.0, 0.0], 6, 0x3F);
        assert!((out[0] - k).abs() < 1e-6 && (out[1] - k).abs() < 1e-6, "the centre to both at −3 dB: {out:?}");
        assert_eq!(mix(&[0.0, 0.0, 0.0, 1.0, 0.0, 0.0], 6, 0x3F), [0.0, 0.0], "the low-frequency channel is left out");
        let out = mix(&[0.0, 0.0, 0.0, 0.0, 1.0, 1.0], 6, 0x3F);
        assert!((out[0] - k).abs() < 1e-6 && (out[1] - k).abs() < 1e-6, "back left and right to their sides: {out:?}");
        // 7.1 with side channels (mask 0x63F).
        let g = gains(8, 0x63F);
        assert_eq!(g[6], (k, 0.0));
        assert_eq!(g[7], (0.0, k));
        // No mask: the first two only.
        assert_eq!(mix(&[0.3, 0.4, 0.9, 0.9], 4, 0), [0.3, 0.4]);
        assert!(gains(0, 0).is_empty());
    }
}
