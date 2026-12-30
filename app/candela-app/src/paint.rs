//! The window's colour until a page paints it: the website's own background, which
//! the page tells the app (`js/app-window.js`), remembered for the next start, so a
//! dark theme never opens with a light flash.

use serde::{Deserialize, Serialize};

pub type Rgb = [u8; 3];

/// Candela Light's and Candela Dark's background (`css/tokens.css`, `--canvas`).
const LIGHT: Rgb = [0xf3, 0xf3, 0xf4];
const DARK: Rgb = [0x11, 0x12, 0x14];

/// The website's background as last seen, while Windows' apps are light and while
/// they are dark (the theme may follow that, or not).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Backgrounds {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    light: Option<Rgb>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    dark: Option<Rgb>,
}

impl Backgrounds {
    /// The one to open a window with. `windows_dark`: Windows' apps are dark.
    pub fn of(&self, windows_dark: bool) -> Rgb {
        match windows_dark {
            true => self.dark.unwrap_or(DARK),
            false => self.light.unwrap_or(LIGHT),
        }
    }

    /// The website's background is `colour`; whether that is news.
    pub fn saw(&mut self, windows_dark: bool, colour: Rgb) -> bool {
        if self.of(windows_dark) == colour {
            return false;
        }
        match windows_dark {
            true => self.dark = Some(colour),
            false => self.light = Some(colour),
        }
        true
    }

    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// The background a page's message tells of: `background #111214`.
pub fn message(text: &str) -> Option<Rgb> {
    let hex = text.strip_prefix("background #")?;
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let part = |at: usize| u8::from_str_radix(&hex[at..at + 2], 16).ok();
    Some([part(0)?, part(2)?, part(4)?])
}

/// Whether text on it should be light.
pub fn is_dark([r, g, b]: Rgb) -> bool {
    // The eye's weights for red, green and blue, in thousandths.
    u32::from(r) * 299 + u32::from(g) * 587 + u32::from(b) * 114 < 128_000
}

/// As CSS writes it.
pub fn css([r, g, b]: Rgb) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_tells_its_background() {
        assert_eq!(message("background #111214"), Some(DARK));
        assert_eq!(message("background #F3f3f4"), Some(LIGHT));
        for other in ["sign-in", "background ", "background #fff", "background #1112145", "background #+1+2+3", "background #ä1214"] {
            assert_eq!(message(other), None, "{other}");
        }
        assert_eq!(css(DARK), "#111214");
    }

    #[test]
    fn the_background_is_remembered_for_light_and_dark_windows() {
        let mut b = Backgrounds::default();
        assert_eq!((b.of(false), b.of(true)), (LIGHT, DARK));
        // Candela's own colours need no remembering.
        assert!(!b.saw(true, DARK));
        assert!(b.is_default());
        // A dark theme while Windows is light.
        let theme = [0x20, 0x10, 0x30];
        assert!(b.saw(false, theme));
        assert!(!b.saw(false, theme));
        assert_eq!((b.of(false), b.of(true)), (theme, DARK));
        // Back to Candela's own.
        assert!(b.saw(false, LIGHT));
        assert_eq!(b.of(false), LIGHT);
    }

    #[test]
    fn text_goes_with_the_background() {
        assert!(is_dark(DARK));
        assert!(!is_dark(LIGHT));
        assert!(is_dark([0, 0, 0xff]), "blue is dark");
        assert!(!is_dark([0xff, 0xff, 0]), "yellow is light");
    }
}
