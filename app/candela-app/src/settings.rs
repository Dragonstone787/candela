//! The app's own settings (`app.json`): the window's size and place, the dashboard
//! windows, and the language last known.

use crate::paint::Backgrounds;
use serde::{Deserialize, Serialize};
use std::path::Path;

/// The window's default inner size in logical pixels.
pub const DEFAULT_SIZE: (f64, f64) = (1280.0, 800.0);
/// The smallest inner size the window remembers or gets.
pub const MIN_SIZE: (f64, f64) = (640.0, 480.0);

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AppSettings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window: Option<WindowPlace>,
    /// Setting up "Start with Windows" was offered once already.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub setup_offered: bool,
    /// The alerts were introduced once already (see `notices::introduction`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub alerts_introduced: bool,
    /// The version that last told Windows to refresh its cached icons (an update
    /// can bring a new icon).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icons_refreshed: Option<String>,
    /// The dashboard windows the app shows, and where (see `screens.rs`). They
    /// open again when the app starts.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub screen_windows: Vec<ScreenPlace>,
    /// The website's background, to open the window in.
    #[serde(default, skip_serializing_if = "Backgrounds::is_default")]
    pub backgrounds: Backgrounds,
    /// The website's language (its tag), as the service last said it: the app's own
    /// until it says another.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    /// The website's address the app's web views were last signed in at, until a
    /// page says that it isn't: their cookie holds, so the website loads there
    /// without a ticket first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signed_in_at: Option<String>,
}

/// A dashboard window the app shows full screen, and the monitor it fills.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScreenPlace {
    /// The service's screen id, e.g. `window:1`.
    pub screen: String,
    /// Windows' name for the monitor, e.g. `\\.\DISPLAY2`, and its size in pixels.
    pub monitor: String,
    pub width: u32,
    pub height: u32,
    /// The monitor's lasting id (its device path), which stays when Windows numbers
    /// its monitors anew; empty when Windows gives none, or remembered before.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub monitor_id: String,
}

/// Where the window was: the outer position in physical pixels (virtual-screen
/// coordinates) and the inner size in logical pixels, both of the normal (not
/// maximised) window.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct WindowPlace {
    pub x: i32,
    pub y: i32,
    pub width: f64,
    pub height: f64,
    #[serde(default)]
    pub maximized: bool,
}

impl AppSettings {
    /// Reads the settings; defaults when the file is missing or unreadable.
    pub fn load(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    /// Writes the settings whole through the writer the service uses: a temporary
    /// file of this write's own, flushed, then renamed over the file (so the window
    /// and the menu saving at once never mix), and with administrator rights never
    /// through a link.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let text = serde_json::to_string_pretty(self)?;
        crate::files::write_atomic(path, text.as_bytes(), elevated())
    }
}

/// Whether this app runs with administrator rights (then links in its settings
/// folder aren't followed; see `files.rs`).
fn elevated() -> bool {
    #[cfg(windows)]
    {
        crate::elevation::is_elevated()
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// A remembered size, made sensible: at least [`MIN_SIZE`], at most `max` (the
/// work area of the monitor, logical pixels).
pub fn clamp_size(size: (f64, f64), max: (f64, f64)) -> (f64, f64) {
    let fit = |v: f64, lo: f64, hi: f64| {
        let v = if v.is_finite() { v } else { lo };
        v.min(hi).max(lo.min(hi))
    };
    (
        fit(size.0, MIN_SIZE.0, max.0),
        fit(size.1, MIN_SIZE.1, max.1),
    )
}

/// The height of a window's title bar, in logical pixels.
const TITLE_BAR: f64 = 32.0;

/// Where a window opens that has no place yet, or whose place is gone: its outer top-left
/// corner (physical pixels) and its inner size (logical pixels). `size` is the size it
/// would like. It fits, with its title bar, in the middle of `area`, the monitor's part
/// that the taskbar leaves (`(x, y, width, height)` in physical pixels).
pub fn first_place(size: (f64, f64), area: (i32, i32, i32, i32), scale: f64) -> ((i32, i32), (f64, f64)) {
    let (width, height) = (f64::from(area.2) / scale, f64::from(area.3) / scale);
    let size = clamp_size(size, (width * 0.95, height * 0.95 - TITLE_BAR));
    let middle = |at: i32, all: f64, needs: f64| at + ((all - needs) / 2.0 * scale) as i32;
    ((middle(area.0, width, size.0), middle(area.1, height, size.1 + TITLE_BAR)), size)
}

/// Whether a window at `pos` (outer top-left, physical pixels) with `width`
/// physical pixels keeps enough of its title bar on one of the `monitors`
/// (`(x, y, width, height)` in physical pixels) to be dragged back.
pub fn title_bar_visible(pos: (i32, i32), width: i32, monitors: &[(i32, i32, i32, i32)]) -> bool {
    // A band 120 px wide and 24 px tall from the top-left corner of the title bar.
    let band = (pos.0 + 40, pos.1 + 4, 120.min(width.max(1)), 24);
    monitors.iter().any(|&(mx, my, mw, mh)| {
        let x0 = band.0.max(mx);
        let y0 = band.1.max(my);
        let x1 = (band.0 + band.2).min(mx + mw);
        let y1 = (band.1 + band.3).min(my + mh);
        x1 - x0 >= 40 && y1 - y0 >= 12
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip_and_tolerate_damage() {
        let dir = std::env::temp_dir().join(format!("candela-app-settings-{}", std::process::id()));
        let path = dir.join("app.json");
        assert_eq!(AppSettings::load(&path), AppSettings::default());
        let s = AppSettings {
            window: Some(WindowPlace {
                x: -1800,
                y: 120,
                width: 1400.0,
                height: 900.0,
                maximized: true,
            }),
            setup_offered: true,
            alerts_introduced: true,
            icons_refreshed: Some("0.1.14".into()),
            screen_windows: vec![ScreenPlace {
                screen: "window:1".into(),
                monitor: r"\\.\DISPLAY2".into(),
                width: 1920,
                height: 480,
                monitor_id: r"\\?\DISPLAY#DEL1234#5&abc&0&UID4352#{e6f07b5f-ee97-4a90-b076-33f57bf4eaa7}".into(),
            }],
            backgrounds: {
                let mut b = Backgrounds::default();
                b.saw(true, [1, 2, 3]);
                b
            },
            language: Some("pt-BR".into()),
            signed_in_at: Some("http://127.0.0.1:7733/".into()),
        };
        s.save(&path).unwrap();
        assert_eq!(AppSettings::load(&path), s);
        std::fs::write(&path, "{ broken").unwrap();
        assert_eq!(AppSettings::load(&path), AppSettings::default());
        // A brightness an older app kept for its lighting switch (the service keeps it now).
        std::fs::write(&path, r#"{"lighting_brightness": 0.7, "setup_offered": true, "future": true}"#).unwrap();
        assert_eq!(AppSettings::load(&path), AppSettings { setup_offered: true, ..AppSettings::default() });
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn sizes_are_clamped() {
        let screen = (1920.0, 1040.0);
        assert_eq!(clamp_size(DEFAULT_SIZE, screen), (1280.0, 800.0));
        assert_eq!(clamp_size((100.0, 50.0), screen), MIN_SIZE);
        assert_eq!(clamp_size((5000.0, 3000.0), screen), screen);
        assert_eq!(clamp_size((f64::NAN, 700.0), screen), (640.0, 700.0));
        // A screen smaller than the minimum wins.
        assert_eq!(clamp_size(DEFAULT_SIZE, (600.0, 400.0)), (600.0, 400.0));
    }

    #[test]
    fn a_first_window_leaves_the_taskbar_free() {
        // Room for all of it: in the middle.
        assert_eq!(first_place(DEFAULT_SIZE, (0, 0, 1920, 1032), 1.0), ((320, 100), DEFAULT_SIZE));
        // Small screens, the second one 1920 × 1080 at 150 %, the taskbar on the left.
        for (area, scale) in [((0, 0, 1280, 752), 1.0), ((72, 0, 1848, 1080), 1.5)] {
            let ((x, y), size) = first_place(DEFAULT_SIZE, area, scale);
            let (right, bottom) = (f64::from(x) + size.0 * scale, f64::from(y) + (size.1 + TITLE_BAR) * scale);
            assert!(x >= area.0 && right <= f64::from(area.0 + area.2), "{x} to {right} in {area:?}");
            assert!(y >= area.1 && bottom <= f64::from(area.1 + area.3), "{y} to {bottom} in {area:?}");
        }
    }

    #[test]
    fn windows_must_stay_reachable() {
        let monitors = [(0, 0, 1920, 1080), (-2560, -200, 2560, 1440)];
        assert!(title_bar_visible((100, 100), 1280, &monitors));
        assert!(title_bar_visible((-2000, 0), 1280, &monitors));
        assert!(
            !title_bar_visible((5000, 100), 1280, &monitors),
            "monitor gone"
        );
        assert!(
            !title_bar_visible((100, 1075), 1280, &monitors),
            "title bar below the screen"
        );
        assert!(
            !title_bar_visible((1900, 100), 1280, &monitors),
            "only the edge left"
        );
    }
}
