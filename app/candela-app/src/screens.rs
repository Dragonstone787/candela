//! Dashboard windows in the app, apart from Windows itself: the monitors they can
//! be shown on, the monitor a remembered window goes back to, the size the service
//! draws them at, and their part of the tray menu. (The windows: `win/screens.rs`.)

use crate::api::{ScreenWindows, WindowLimits};
use crate::settings::ScreenPlace;
use crate::words::{Lang, menu};

/// A monitor as the app sees it (sizes in physical pixels).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Monitor {
    /// Windows' name for it, e.g. `\\.\DISPLAY2`.
    pub name: String,
    pub width: u32,
    pub height: u32,
    /// The main display (Windows Settings → Display).
    pub primary: bool,
    /// Its lasting id: the device path of the monitor on its connector, the same
    /// after a driver update or a restart; empty when Windows gives none.
    pub id: String,
}

/// A monitor in the menu: "Main display – 2560 × 1440", "Display 2 – 1920 × 480".
pub fn monitor_label(m: &Monitor, lang: Lang) -> String {
    let number = m
        .name
        .rsplit_once("DISPLAY")
        .and_then(|(_, n)| n.parse::<u32>().ok());
    format!("{} – {} × {}", lang.display(m.primary, number), m.width, m.height)
}

/// The size the service draws a dashboard window at for a monitor of `width` ×
/// `height` pixels: the monitor's own, or smaller in the same shape when that is
/// more than the service takes (the window stretches the picture to fill). The
/// same as the website's `fitSize` (`web/js/lib/screen-window.js`).
pub fn fit_size(width: u32, height: u32, limits: &WindowLimits) -> (u32, u32) {
    let (w, h) = (f64::from(width.max(1)), f64::from(height.max(1)));
    let k = 1f64
        .min((f64::from(limits.max_pixels) / (w * h)).sqrt())
        .min(f64::from(limits.max_side) / w.max(h));
    let (w, h) = if k < 1.0 { ((w * k).floor(), (h * k).floor()) } else { (w, h) };
    let side = |v: f64| (v as u32).max(limits.min_side).min(limits.max_side);
    (side(w), side(h))
}

/// The monitor a remembered dashboard window goes back to: the one with its
/// lasting id, whatever its number and size now; else (no id on either side) the
/// one with its name and size. Windows may number its monitors anew, and a window
/// that fills a monitor must never land on the main one by surprise: it waits for
/// its own.
pub fn remembered_monitor<'a>(monitors: &'a [Monitor], place: &ScreenPlace) -> Option<&'a Monitor> {
    let id = place.monitor_id.as_str();
    if !id.is_empty()
        && let Some(m) = monitors.iter().find(|m| m.id.eq_ignore_ascii_case(id))
    {
        return Some(m);
    }
    monitors.iter().find(|m| {
        m.name == place.monitor
            && (m.width, m.height) == (place.width, place.height)
            && (m.id.is_empty() || id.is_empty())
    })
}

/// The "Dashboard windows" submenu.
#[derive(Clone, Debug, PartialEq)]
pub struct ScreensMenu {
    /// The language it is in.
    pub lang: Lang,
    /// Off until the service has said which dashboard windows there are.
    pub enabled: bool,
    pub windows: Vec<ScreenEntry>,
}

/// A dashboard window in the menu: the monitors it can be shown on.
#[derive(Clone, Debug, PartialEq)]
pub struct ScreenEntry {
    /// The screen's id, e.g. `window:1`.
    pub id: String,
    pub name: String,
    pub monitors: Vec<MonitorEntry>,
    /// "Waiting for Display 2 – 1920 × 480": the monitor it is remembered on, while
    /// that one isn't there.
    pub waiting_for: Option<String>,
    /// Shown now, or waiting for its monitor: it can be closed.
    pub open: bool,
}

/// A monitor in a dashboard window's submenu, checked where the window is now.
#[derive(Clone, Debug, PartialEq)]
pub struct MonitorEntry {
    /// Windows' name for the monitor.
    pub name: String,
    pub label: String,
    pub checked: bool,
}

impl ScreensMenu {
    /// Whether `other` has the same items, so only check marks and greyed-out
    /// items need changing.
    pub fn same_items(&self, other: &ScreensMenu) -> bool {
        let same_monitors = |a: &[MonitorEntry], b: &[MonitorEntry]| {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.name == b.name && a.label == b.label)
        };
        self.lang == other.lang
            && self.windows.len() == other.windows.len()
            && self
                .windows
                .iter()
                .zip(&other.windows)
                .all(|(a, b)| {
                    a.id == b.id
                        && a.name == b.name
                        && a.waiting_for == b.waiting_for
                        && same_monitors(&a.monitors, &b.monitors)
                })
    }

    /// The item that opens the Screens page.
    pub fn page_label(&self) -> &'static str {
        if self.windows.is_empty() {
            self.lang.of_text(&menu::ADD_WINDOW)
        } else {
            self.lang.of_text(&menu::CHANGE_WINDOWS)
        }
    }
}

/// Builds the submenu from the service's dashboard windows (`None` until it has
/// said), the monitors there are, the windows shown now (screen id, monitor
/// name) and the remembered ones.
pub fn screens_menu(
    windows: Option<&ScreenWindows>,
    monitors: &[Monitor],
    shown: &[(String, String)],
    places: &[ScreenPlace],
    lang: Lang,
) -> ScreensMenu {
    let Some(list) = windows else {
        return ScreensMenu { lang, enabled: false, windows: Vec::new() };
    };
    let windows = list
        .windows
        .iter()
        .map(|w| {
            let on = shown.iter().find(|(id, _)| *id == w.id).map(|(_, m)| m.as_str());
            let waiting_for = match on {
                Some(_) => None,
                None => places.iter().find(|p| p.screen == w.id).map(|p| {
                    let monitor = Monitor {
                        name: p.monitor.clone(),
                        width: p.width,
                        height: p.height,
                        primary: false,
                        id: p.monitor_id.clone(),
                    };
                    lang.waiting_for(&monitor_label(&monitor, lang))
                }),
            };
            ScreenEntry {
                id: w.id.clone(),
                name: w.name.clone(),
                monitors: monitors
                    .iter()
                    .map(|m| MonitorEntry {
                        name: m.name.clone(),
                        label: monitor_label(m, lang),
                        checked: on == Some(m.name.as_str()),
                    })
                    .collect(),
                open: on.is_some() || waiting_for.is_some(),
                waiting_for,
            }
        })
        .collect();
    ScreensMenu { lang, enabled: true, windows }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::ScreenWindow;

    fn monitor(name: &str, width: u32, height: u32, primary: bool) -> Monitor {
        Monitor { name: name.into(), width, height, primary, id: String::new() }
    }

    fn place(screen: &str, monitor: &str, width: u32, height: u32) -> ScreenPlace {
        ScreenPlace { screen: screen.into(), monitor: monitor.into(), width, height, monitor_id: String::new() }
    }

    #[test]
    fn monitors_are_named_like_windows_settings() {
        assert_eq!(monitor_label(&monitor(r"\\.\DISPLAY1", 2560, 1440, true), Lang::En), "Main display – 2560 × 1440");
        assert_eq!(monitor_label(&monitor(r"\\.\DISPLAY2", 1920, 480, false), Lang::En), "Display 2 – 1920 × 480");
        assert_eq!(monitor_label(&monitor("odd", 800, 480, false), Lang::En), "Display – 800 × 480");
    }

    #[test]
    fn sizes_fit_the_service_like_the_website() {
        let limits = WindowLimits::default();
        assert_eq!(fit_size(1920, 480, &limits), (1920, 480));
        assert_eq!(fit_size(2560, 1600, &limits), (2560, 1600));
        // A 4K monitor: fewer pixels in the same shape (as `fitSize` in the website).
        let (w, h) = fit_size(3840, 2160, &limits);
        assert_eq!((w, h), (2698, 1517));
        assert!(w * h <= limits.max_pixels);
        // Very long and thin: the longest side counts too; tiny: at least the smallest.
        assert_eq!(fit_size(9000, 100, &limits), (7680, 85));
        assert_eq!(fit_size(10, 10, &limits), (64, 64));
        assert_eq!(fit_size(0, 0, &limits), (64, 64));
    }

    #[test]
    fn a_remembered_window_waits_for_its_own_monitor() {
        let monitors = [
            monitor(r"\\.\DISPLAY1", 2560, 1440, true),
            monitor(r"\\.\DISPLAY2", 1920, 480, false),
        ];
        let panel = place("window:1", r"\\.\DISPLAY2", 1920, 480);
        assert_eq!(remembered_monitor(&monitors, &panel), Some(&monitors[1]));
        // Windows numbered them anew: the name alone isn't enough.
        let renumbered = place("window:1", r"\\.\DISPLAY1", 1920, 480);
        assert_eq!(remembered_monitor(&monitors, &renumbered), None);
        // The panel is off.
        assert_eq!(remembered_monitor(&monitors[..1], &panel), None);
    }

    #[test]
    fn a_remembered_window_finds_its_monitor_by_its_lasting_id() {
        let with = |m: Monitor, id: &str| Monitor { id: id.into(), ..m };
        let main = with(monitor(r"\\.\DISPLAY1", 2560, 1440, true), r"\\?\DISPLAY#AAA0001#1");
        let panel = with(monitor(r"\\.\DISPLAY3", 1920, 480, false), r"\\?\DISPLAY#BBB0002#7");
        let monitors = [main.clone(), panel.clone()];
        let remembered = ScreenPlace { monitor_id: r"\\?\display#bbb0002#7".into(), ..place("window:1", r"\\.\DISPLAY2", 1920, 480) };
        // A new cable or driver: another number, another size, the same monitor.
        let bigger = with(monitor(r"\\.\DISPLAY3", 1920, 515, false), &panel.id);
        assert_eq!(remembered_monitor(&monitors, &remembered), Some(&panel));
        assert_eq!(remembered_monitor(&[main.clone(), bigger.clone()], &remembered), Some(&bigger));
        // Another monitor that has its old number and size now is not it.
        let other = with(monitor(r"\\.\DISPLAY2", 1920, 480, false), r"\\?\DISPLAY#CCC0003#2");
        assert_eq!(remembered_monitor(&[main.clone(), other], &remembered), None);
        // Remembered before there were ids: by name and size, as before.
        let old = place("window:1", r"\\.\DISPLAY3", 1920, 480);
        assert_eq!(remembered_monitor(&monitors, &old), Some(&panel));
        // Old settings load, and the id is kept.
        let back: ScreenPlace = serde_json::from_str(&serde_json::to_string(&remembered).unwrap()).unwrap();
        assert_eq!(back, remembered);
        let older: ScreenPlace = serde_json::from_str(r#"{"screen":"window:1","monitor":"x","width":1,"height":1}"#).unwrap();
        assert_eq!(older.monitor_id, "");
    }

    #[test]
    fn the_menu_lists_windows_and_monitors() {
        let monitors = [
            monitor(r"\\.\DISPLAY1", 2560, 1440, true),
            monitor(r"\\.\DISPLAY2", 1920, 480, false),
        ];
        let list = ScreenWindows {
            windows: vec![
                ScreenWindow { id: "window:1".into(), name: "Side panel".into(), width: 1920, height: 480 },
                ScreenWindow { id: "window:2".into(), name: "Desk".into(), width: 800, height: 480 },
            ],
            limits: WindowLimits::default(),
        };
        // Unknown until the service says: greyed out.
        let none = screens_menu(None, &monitors, &[], &[], Lang::En);
        assert!(!none.enabled && none.windows.is_empty());
        assert_eq!(none.page_label(), "Add a dashboard window…");

        let shown = [("window:1".to_string(), r"\\.\DISPLAY2".to_string())];
        let places = [place("window:1", r"\\.\DISPLAY2", 1920, 480)];
        let menu = screens_menu(Some(&list), &monitors, &shown, &places, Lang::En);
        assert!(menu.enabled);
        assert_eq!(menu.page_label(), "Add or change dashboard windows…");
        let panel = &menu.windows[0];
        assert_eq!((panel.id.as_str(), panel.name.as_str(), panel.open), ("window:1", "Side panel", true));
        assert_eq!(panel.waiting_for, None);
        let checks: Vec<(&str, bool)> = panel.monitors.iter().map(|m| (m.label.as_str(), m.checked)).collect();
        assert_eq!(checks, [("Main display – 2560 × 1440", false), ("Display 2 – 1920 × 480", true)]);
        assert!(!menu.windows[1].open && menu.windows[1].monitors.iter().all(|m| !m.checked));

        // Showing a window elsewhere changes only check marks; a new monitor changes items.
        let moved = screens_menu(Some(&list), &monitors, &[("window:1".into(), r"\\.\DISPLAY1".into())], &places, Lang::En);
        assert!(moved.same_items(&menu) && moved != menu);
        // The panel is off: the window waits for it, and can still be closed.
        let off = screens_menu(Some(&list), &monitors[..1], &[], &places, Lang::En);
        assert!(!off.same_items(&menu));
        assert_eq!(off.windows[0].waiting_for.as_deref(), Some("Waiting for Display 2 – 1920 × 480"));
        // In another language every item is another.
        let german = screens_menu(Some(&list), &monitors[..1], &[], &places, Lang::De);
        assert!(!german.same_items(&off));
        assert_eq!(german.windows[0].waiting_for.as_deref(), Some("Wartet auf Bildschirm 2 – 1920 × 480"));
        assert_eq!(german.windows[1].monitors[0].label, "Hauptbildschirm – 2560 × 1440");
        assert_eq!(german.page_label(), "Dashboard-Fenster hinzufügen oder ändern…");
        assert!(off.windows[0].open && off.windows[0].monitors.iter().all(|m| !m.checked));
    }
}
