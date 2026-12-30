//! Per-channel power limiter.
//!
//! LS100 strips are reported to flicker at high brightness, and the flicker stops at
//! about a third of full brightness; SignalRGB's LS100 plugin halves every colour
//! without saying why. Both point to a current limit in the strips or the
//! controller's supply. Current grows with the sum of all LED values on a channel,
//! so the limiter caps a channel's average load: a few bright LEDs stay bright, and
//! only a mostly lit channel is dimmed, evenly, which keeps its colours and
//! gradients intact.

use candela_core::Rgb;

/// `r + g + b` of one LED at full white.
const FULL_WHITE: u64 = 765;

/// Sum of all colour values on a channel.
fn total(colors: &[Rgb]) -> u64 {
    colors.iter().map(|c| u64::from(c.channel_sum())).sum()
}

/// A channel's average load, `Σ(r+g+b) / (765·N)`: 0 when dark, 1 at full white.
/// An empty channel has no load.
#[cfg_attr(not(test), allow(dead_code))]
pub(super) fn load(colors: &[Rgb]) -> f64 {
    if colors.is_empty() {
        return 0.0;
    }
    total(colors) as f64 / (FULL_WHITE * colors.len() as u64) as f64
}

/// Scales `colors` down uniformly so that their [`load`] is at most `limit` (a
/// fraction of full white). A channel at or under the limit is left alone; a limit
/// of 1 or more (or NaN) turns the limiter off.
///
/// Integer arithmetic rounding down, so the result never exceeds the limit.
pub(super) fn apply(colors: &mut [Rgb], limit: f64) {
    if colors.is_empty() || limit.is_nan() || limit >= 1.0 {
        return;
    }
    let total = total(colors);
    let full = (FULL_WHITE * colors.len() as u64) as f64;
    // The epsilon keeps exact budgets exact: 0.4 · 765 · 84 is 25704, not 25703.99….
    let budget = (limit.max(0.0) * full + 1e-6).floor() as u64;
    if total <= budget {
        return;
    }
    // budget < total, so every scaled value stays below the original byte.
    let scale = |v: u8| (u64::from(v) * budget / total) as u8;
    for c in colors.iter_mut() {
        *c = Rgb::new(scale(c.r), scale(c.g), scale(c.b));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn load_is_the_fraction_of_full_white() {
        assert_eq!(load(&[]), 0.0);
        assert_eq!(load(&[Rgb::BLACK; 10]), 0.0);
        assert_eq!(load(&[Rgb::WHITE; 10]), 1.0);
        let half = [Rgb::WHITE, Rgb::BLACK];
        assert_eq!(load(&half), 0.5);
        assert!((load(&[Rgb::new(255, 0, 0)]) - 1.0 / 3.0).abs() < 1e-12);
    }

    #[test]
    fn channels_under_the_limit_are_untouched() {
        let original = vec![Rgb::new(200, 10, 30); 84];
        let mut colors = original.clone();
        apply(&mut colors, 0.4);
        assert_eq!(colors, original, "load {} is under 0.4", load(&original));
    }

    #[test]
    fn a_few_bright_leds_stay_bright() {
        let mut colors = vec![Rgb::BLACK; 84];
        for c in colors.iter_mut().take(10) {
            *c = Rgb::WHITE;
        }
        let original = colors.clone();
        apply(&mut colors, 0.4);
        assert_eq!(colors, original);
    }

    #[test]
    fn full_white_is_capped_at_the_limit() {
        let mut colors = vec![Rgb::WHITE; 84];
        apply(&mut colors, 0.4);
        assert!(colors.iter().all(|&c| c == Rgb::new(102, 102, 102)));
        assert!(load(&colors) <= 0.4);

        // Half the strip white is 0.5, scaled by 0.8.
        let mut colors = vec![Rgb::BLACK; 84];
        for c in colors.iter_mut().take(42) {
            *c = Rgb::WHITE;
        }
        apply(&mut colors, 0.4);
        assert_eq!(colors[0], Rgb::new(204, 204, 204));
        assert_eq!(colors[83], Rgb::BLACK);
    }

    #[test]
    fn scaling_is_uniform_and_keeps_hues() {
        let mut colors = vec![Rgb::new(255, 128, 0); 50];
        colors.push(Rgb::new(0, 0, 255));
        apply(&mut colors, 0.25);
        assert!(load(&colors) <= 0.25);
        let c = colors[0];
        assert!(
            c.r > c.g && c.g > 0 && c.b == 0,
            "orange stays orange: {c:?}"
        );
        assert_eq!(colors[50].r, 0);
        assert!(colors[50].b > 0);
    }

    #[test]
    fn never_exceeds_the_limit() {
        for n in [1usize, 2, 15, 21, 27, 84, 138, 204] {
            for limit in [0.1, 0.15, 0.33, 0.4, 0.45, 0.5, 0.75, 0.95] {
                for seed in 0..5u32 {
                    let mut colors: Vec<Rgb> = (0..n as u32)
                        .map(|i| {
                            let v = i.wrapping_mul(2654435761).wrapping_add(seed * 977);
                            Rgb::new((v >> 3) as u8, (v >> 11) as u8 | 0x80, (v >> 19) as u8)
                        })
                        .collect();
                    apply(&mut colors, limit);
                    assert!(load(&colors) <= limit, "n {n} limit {limit} seed {seed}");
                }
            }
        }
    }

    #[test]
    fn limit_of_one_or_nan_is_off() {
        let mut colors = vec![Rgb::WHITE; 20];
        apply(&mut colors, 1.0);
        apply(&mut colors, f64::NAN);
        assert!(colors.iter().all(|&c| c == Rgb::WHITE));
        apply(&mut [], 0.1);
    }
}
