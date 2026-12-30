//! Rev lights that can only be on or off: a frame's colours as lit LEDs.

use candela_core::Rgb;

/// The lit LEDs, bit 0 the first: an LED counts as lit when it is at least half as
/// bright as the frame's brightest, so a rev bar's dim background stays dark and a
/// dimmed picture still shows; a nearly black frame lights none.
pub(crate) fn lit(colors: &[Rgb]) -> u32 {
    let level = |c: &Rgb| c.r.max(c.g).max(c.b);
    let most = colors.iter().map(level).max().unwrap_or(0);
    if most < 16 {
        return 0;
    }
    colors
        .iter()
        .take(32)
        .enumerate()
        .filter(|(_, c)| u16::from(level(c)) * 2 >= u16::from(most))
        .fold(0, |bits, (i, _)| bits | 1 << i)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_the_brightest_is_lit() {
        let grey = |v| Rgb::new(v, v, v);
        assert_eq!(lit(&[]), 0);
        assert_eq!(lit(&[grey(10); 5]), 0);
        assert_eq!(
            lit(&[grey(255), Rgb::new(0, 200, 0), grey(40), grey(0)]),
            0b0011
        );
        assert_eq!(lit(&[grey(40), grey(20), grey(19)]), 0b011);
    }
}
