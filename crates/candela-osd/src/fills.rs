//! Whether the window in front fills its monitor as a game does: one rule for the
//! on-screen display and the game hold (candela-osd's `foreground`) and for screen
//! capture (candela-screen's `foreground`, which takes this file in as its own).
//!
//! A window counts when it covers the whole monitor, taskbar included. A maximised
//! window with a title bar doesn't, though it hangs 8 pixels over the edges of the
//! area it may fill: with a taskbar that hides itself, or on a monitor without one,
//! it covers the monitor too. Borderless games have no title bar; Windows' taskbar
//! makes the same difference.

// Each crate uses only some of it outside Windows.
#![cfg_attr(not(windows), allow(dead_code))]

/// A window as Windows says it is: its rectangle in desktop pixels (left, top, right,
/// bottom), whether it is maximised (`IsZoomed`) and whether it has a title bar
/// (`WS_CAPTION`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Window {
    pub rect: [i32; 4],
    pub maximised: bool,
    pub caption: bool,
}

/// Whether `window` (left, top, right, bottom) covers all of `monitor`; an empty
/// monitor never counts. Exclusive-fullscreen and some borderless games overhang it
/// a little.
pub fn covers(window: [i32; 4], monitor: [i32; 4]) -> bool {
    let [left, top, right, bottom] = window;
    let [m_left, m_top, m_right, m_bottom] = monitor;
    m_right > m_left && m_bottom > m_top && left <= m_left && top <= m_top && right >= m_right && bottom >= m_bottom
}

/// Whether `window` fills `monitor` as a game does (see the module notes).
pub fn fills(window: Window, monitor: [i32; 4]) -> bool {
    covers(window.rect, monitor) && !(window.maximised && window.caption)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FHD: [i32; 4] = [0, 0, 1920, 1080];
    /// Exclusive fullscreen, or a maximised window with no taskbar to stop it.
    const OVER: [i32; 4] = [-8, -8, 1928, 1088];

    #[test]
    fn a_maximised_window_with_a_title_bar_never_fills_the_monitor() {
        let window = |rect, maximised, caption| Window { rect, maximised, caption };
        assert!(fills(window(FHD, false, false), FHD), "borderless fullscreen");
        assert!(fills(window(OVER, false, false), FHD), "overhanging");
        assert!(fills(window(FHD, true, false), FHD), "a borderless game that is maximised");
        assert!(!fills(window(OVER, true, true), FHD), "maximised, with the taskbar hidden or on a monitor without one");
        assert!(!fills(window([-8, -8, 1928, 1032], true, true), FHD), "maximised, stops at a 48 px taskbar");
        assert!(fills(window(FHD, false, true), FHD), "a window with a title bar dragged over the whole monitor");
        // On the second monitor, measured against that one.
        let second = [1920, 0, 4480, 1440];
        assert!(fills(window(second, false, false), second) && !fills(window(FHD, false, false), second));
        assert!(!fills(window(second, false, false), FHD));
        // Left of the primary: negative desktop coordinates.
        let left = [-2560, 0, 0, 1440];
        assert!(fills(window(left, false, false), left) && !fills(window(FHD, false, false), left));
        assert!(!fills(window(FHD, false, false), [0; 4]), "no monitor");
    }
}
