//! How a port's LEDs map to the hub's two LED ports for that port.
//!
//! Each SL-INF fan has a hub ring of 8 LEDs and a frame strip of 12 (see
//! [`candela_core::products::lianli::sl_inf`], which also places them). On the hub,
//! port `g` drives all hub rings of its fans on LED port `2g` and all frame strips on
//! `2g + 1`, fan after fan.

use candela_core::Rgb;
use candela_core::products::lianli::sl_inf;

/// LEDs in a fan's hub ring.
pub(super) const INNER_LEDS: usize = sl_inf::INNER_LEDS;
/// LEDs per fan.
pub(super) const LEDS_PER_FAN: usize = sl_inf::LEDS;

/// Splits a port's colours (its fans' zones in order, each hub ring then frame
/// strip) into the LEDs of its inner LED port and of its outer LED port, in port
/// order.
pub(super) fn split_rings(colors: &[Rgb]) -> (Vec<Rgb>, Vec<Rgb>) {
    let fans = colors.len() / LEDS_PER_FAN;
    let mut inner = Vec::with_capacity(fans * INNER_LEDS);
    let mut outer = Vec::with_capacity(fans * (LEDS_PER_FAN - INNER_LEDS));
    for fan in colors.chunks_exact(LEDS_PER_FAN) {
        let (i, o) = fan.split_at(INNER_LEDS);
        inner.extend_from_slice(i);
        outer.extend_from_slice(o);
    }
    (inner, outer)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn port_colours_split_into_ring_ports() {
        let colors: Vec<Rgb> = (0..40u8).map(|i| Rgb::new(i, 0, 0)).collect();
        let (inner, outer) = split_rings(&colors);
        let reds = |v: &[Rgb]| v.iter().map(|c| c.r).collect::<Vec<_>>();
        assert_eq!(
            reds(&inner),
            [0, 1, 2, 3, 4, 5, 6, 7, 20, 21, 22, 23, 24, 25, 26, 27]
        );
        assert_eq!(
            reds(&outer),
            [
                8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 28, 29, 30, 31, 32, 33, 34, 35, 36,
                37, 38, 39
            ]
        );
        let (inner, outer) = split_rings(&[]);
        assert!(inner.is_empty() && outer.is_empty());
    }
}
