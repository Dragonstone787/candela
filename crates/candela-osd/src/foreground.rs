//! The window in front: which program it belongs to and whether it fills its
//! monitor (a game in fullscreen or borderless fullscreen), so the OSD can show
//! only over fullscreen windows, or only over some programs, or never over
//! others.
//!
//! A window counts as fullscreen when it covers the whole of its monitor,
//! taskbar included, and isn't a maximised window with a title bar ([`fills`], one
//! rule with screen capture's). The desktop and the taskbar never count, though they
//! cover the monitor too.

use crate::place::Bounds;

#[path = "fills.rs"]
pub mod fills;

/// The window in front.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Foreground {
    /// Its program's file name (`cs2.exe`), from the process list
    /// ([`crate::processes`]: the program's process is never opened); empty when it
    /// wasn't asked for or isn't known.
    pub process: String,
    /// It covers its whole monitor.
    pub fullscreen: bool,
}

/// Window classes of the shell, which cover a monitor without being a game: the
/// desktop and the taskbars.
const SHELL_CLASSES: &[&str] = &[
    "Progman",
    "WorkerW",
    "Shell_TrayWnd",
    "Shell_SecondaryTrayWnd",
];

/// Whether a window of class `class` is part of the shell.
pub fn is_shell(class: &str) -> bool {
    SHELL_CLASSES.iter().any(|c| c.eq_ignore_ascii_case(class))
}

/// Whether `window` covers all of `monitor` (an empty monitor never counts).
pub fn covers(window: Bounds, monitor: Bounds) -> bool {
    fills::covers(edges(window), edges(monitor))
}

/// A rectangle as [`fills`] has it.
fn edges(b: Bounds) -> [i32; 4] {
    [b.left, b.top, b.right, b.bottom]
}

/// The file name of a program's path (`C:\Games\cs2.exe` → `cs2.exe`).
pub fn file_name(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

/// The window in front now, with its program's name; `None` where there is none
/// (the secure desktop) or no OSD (elsewhere than on Windows).
pub fn foreground() -> Option<Foreground> {
    foreground_with(true)
}

/// The window in front now. Its program's name is looked up in the process list
/// only with `name` (and then only when another program came to the front):
/// without it nothing but the window is asked about, `process` stays empty.
pub fn foreground_with(name: bool) -> Option<Foreground> {
    #[cfg(windows)]
    {
        win::foreground(name)
    }
    #[cfg(not(windows))]
    {
        let _ = name;
        None
    }
}

/// Whether the window in front fills its monitor, as [`Foreground::fullscreen`]
/// says, without asking which program it is: this opens nothing and reads no
/// process list, so it may run all the time beside games whose anti-cheat watches
/// for that. False where there is no such window, and
/// elsewhere than on Windows.
pub fn fullscreen_in_front() -> bool {
    #[cfg(windows)]
    {
        win::fullscreen_in_front()
    }
    #[cfg(not(windows))]
    {
        false
    }
}

#[cfg(windows)]
mod win {
    use super::{Foreground, fills, is_shell};
    use windows::Win32::Foundation::{HWND, RECT};
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GWL_STYLE, GetClassNameW, GetForegroundWindow, GetWindowLongW, GetWindowRect,
        GetWindowThreadProcessId, IsIconic, IsZoomed, WS_CAPTION,
    };

    fn edges(r: RECT) -> [i32; 4] {
        [r.left, r.top, r.right, r.bottom]
    }

    /// Window `hwnd` as [`fills`] looks at it, with its rectangle `rect`.
    ///
    /// # Safety
    /// `hwnd` is a window handle (it may have closed meanwhile: then it isn't maximised).
    unsafe fn window(hwnd: HWND, rect: RECT) -> fills::Window {
        // SAFETY: read-only queries about a window.
        let (maximised, style) = unsafe { (IsZoomed(hwnd).as_bool(), GetWindowLongW(hwnd, GWL_STYLE) as u32) };
        fills::Window { rect: edges(rect), maximised, caption: style & WS_CAPTION.0 == WS_CAPTION.0 }
    }

    /// The name of process `pid`'s program, from the process list; the last answer
    /// is kept, so the list is read once per program that comes to the front.
    fn process_name(pid: u32) -> String {
        static LAST: std::sync::Mutex<Option<(u32, String)>> = std::sync::Mutex::new(None);
        if pid == 0 {
            return String::new();
        }
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((p, name)) = last.as_ref()
            && *p == pid
        {
            return name.clone();
        }
        let name = crate::processes::name_of(pid).unwrap_or_default();
        if !name.is_empty() {
            *last = Some((pid, name.clone()));
        }
        name
    }

    pub(super) fn foreground(name: bool) -> Option<Foreground> {
        // SAFETY: read-only queries about the window in front; the buffers and
        // structs are locals.
        unsafe {
            let hwnd = GetForegroundWindow();
            if hwnd.is_invalid() {
                return None;
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            let process = if name { process_name(pid) } else { String::new() };
            let mut class = [0u16; 64];
            let n = GetClassNameW(hwnd, &mut class).max(0) as usize;
            let shell = is_shell(&String::from_utf16_lossy(&class[..n.min(class.len())]));
            let mut rect = RECT::default();
            let mut fullscreen = false;
            if !shell && !IsIconic(hwnd).as_bool() && GetWindowRect(hwnd, &mut rect).is_ok() {
                let m = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
                let mut info = MONITORINFO {
                    cbSize: size_of::<MONITORINFO>() as u32,
                    ..Default::default()
                };
                if GetMonitorInfoW(m, &mut info).as_bool() {
                    fullscreen = fills::fills(window(hwnd, rect), edges(info.rcMonitor));
                }
            }
            Some(Foreground {
                process,
                fullscreen,
            })
        }
    }

    pub(super) fn fullscreen_in_front() -> bool {
        // SAFETY: read-only queries about the window in front; the buffers and
        // structs are locals.
        unsafe {
            let hwnd = GetForegroundWindow();
            if hwnd.is_invalid() || IsIconic(hwnd).as_bool() {
                return false;
            }
            let mut class = [0u16; 64];
            let n = GetClassNameW(hwnd, &mut class).max(0) as usize;
            if is_shell(&String::from_utf16_lossy(&class[..n.min(class.len())])) {
                return false;
            }
            let mut rect = RECT::default();
            if GetWindowRect(hwnd, &mut rect).is_err() {
                return false;
            }
            let m = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            GetMonitorInfoW(m, &mut info).as_bool() && fills::fills(window(hwnd, rect), edges(info.rcMonitor))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FHD: Bounds = Bounds {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1080,
    };

    #[test]
    fn fullscreen_means_covering_the_whole_monitor() {
        assert!(covers(FHD, FHD), "borderless fullscreen");
        // Exclusive-fullscreen and some borderless games overhang a little.
        let over = Bounds {
            left: -8,
            top: -8,
            right: 1928,
            bottom: 1088,
        };
        assert!(covers(over, FHD));
        // Maximised: stops at a 48 px taskbar.
        let maximised = Bounds {
            bottom: 1032,
            ..over
        };
        assert!(!covers(maximised, FHD));
        // On the second monitor, measured against that one.
        let second = Bounds {
            left: 1920,
            top: 0,
            right: 4480,
            bottom: 1440,
        };
        assert!(covers(second, second) && !covers(FHD, second));
        assert!(!covers(FHD, Bounds::default()), "no monitor");
    }

    #[test]
    fn the_shell_and_file_names() {
        assert!(is_shell("Progman") && is_shell("workerw") && is_shell("Shell_TrayWnd"));
        assert!(!is_shell("UnrealWindow") && !is_shell(""));
        assert_eq!(file_name(r"C:\Games\Counter-Strike\cs2.exe"), "cs2.exe");
        assert_eq!(file_name("/usr/bin/game"), "game");
        assert_eq!(file_name("plain.exe"), "plain.exe");
    }

    #[cfg(not(windows))]
    #[test]
    fn elsewhere_nothing_is_in_front() {
        assert_eq!(foreground(), None);
    }
}
