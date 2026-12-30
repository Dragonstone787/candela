//! The window in front, as far as capture cares: whether it covers the captured
//! monitor (a game in fullscreen) and which program it belongs to, for the log
//! and the status while desktop duplication keeps being lost, and to know when
//! the fallback capture can go back to it.
//!
//! The test is the OSD's (candela-osd's `fills.rs`, taken in here): a window counts
//! when it covers the whole monitor, taskbar included, and isn't a maximised window
//! with a title bar; the desktop and the taskbars never count. (The OSD's own window
//! is never in front: it takes no focus.) Names come from the process list, so no
//! game's process is ever opened.

// The pure parts are used by the Windows backends (and the tests) only.
#![cfg_attr(not(windows), allow(dead_code))]

#[path = "../../../candela-osd/src/fills.rs"]
mod fills;

/// The window in front.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Foreground {
    /// Its program's file name (`javaw.exe`); empty when not asked for, or when
    /// the process list doesn't have it.
    pub process: String,
    /// It covers the whole captured monitor.
    pub covers: bool,
}

impl Foreground {
    /// For the log: `javaw.exe, covering the monitor`.
    pub(crate) fn describe(&self) -> String {
        let who = if self.process.is_empty() {
            "a window".to_string()
        } else {
            format!("{:?}", self.process)
        };
        let what = if self.covers {
            "covering the monitor"
        } else {
            "not covering the monitor"
        };
        format!("{who}, {what}")
    }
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
pub(crate) fn is_shell(class: &str) -> bool {
    SHELL_CLASSES.iter().any(|c| c.eq_ignore_ascii_case(class))
}

#[cfg(windows)]
pub(crate) use win::query;

#[cfg(windows)]
mod win {
    use super::{Foreground, fills, is_shell};
    use std::sync::{Mutex, PoisonError};
    use windows::Win32::Foundation::{CloseHandle, RECT};
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, HMONITOR, MONITOR_DEFAULTTONULL, MONITORINFO, MonitorFromWindow,
    };
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GWL_STYLE, GetClassNameW, GetForegroundWindow, GetWindowLongW, GetWindowRect,
        GetWindowThreadProcessId, IsIconic, IsZoomed, WS_CAPTION,
    };

    fn edges(r: RECT) -> [i32; 4] {
        [r.left, r.top, r.right, r.bottom]
    }

    /// The name of process `pid`'s program, from the process list; the last answer
    /// is kept, so a game that keeps taking the screen away has the list read
    /// once, not on every loss.
    fn process_name(pid: u32) -> String {
        static LAST: Mutex<Option<(u32, String)>> = Mutex::new(None);
        if pid == 0 {
            return String::new();
        }
        let mut last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((p, name)) = last.as_ref()
            && *p == pid
        {
            return name.clone();
        }
        let name = name_of(pid).unwrap_or_default();
        if !name.is_empty() {
            *last = Some((pid, name.clone()));
        }
        name
    }

    /// The file name of process `pid`'s program in Windows' snapshot of the
    /// process list. The process itself is never opened: anti-cheat software
    /// watches for that beside games (as in candela-osd's `processes`).
    fn name_of(pid: u32) -> Option<String> {
        // SAFETY: the snapshot handle is closed below; the entry is a local with
        // its size set as the API requires.
        unsafe {
            let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
            let mut e = PROCESSENTRY32W {
                dwSize: size_of::<PROCESSENTRY32W>() as u32,
                ..Default::default()
            };
            let mut found = None;
            let mut more = Process32FirstW(snap, &mut e).is_ok();
            while more && found.is_none() {
                if e.th32ProcessID == pid {
                    let len = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len());
                    found = Some(String::from_utf16_lossy(&e.szExeFile[..len]));
                }
                more = Process32NextW(snap, &mut e).is_ok();
            }
            let _ = CloseHandle(snap);
            found
        }
    }

    /// The window in front and whether it covers `monitor`; `name` also reads
    /// its program's file name. `None` while no window is in front (the secure
    /// desktop). The thread must be per-monitor DPI aware, as the capture thread
    /// is, so the window and the monitor are measured in the same pixels.
    pub(crate) fn query(monitor: HMONITOR, name: bool) -> Option<Foreground> {
        // SAFETY: read-only queries about the window in front; the buffers and
        // structs are locals.
        unsafe {
            let hwnd = GetForegroundWindow();
            if hwnd.is_invalid() {
                return None;
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            let process = if name {
                process_name(pid)
            } else {
                String::new()
            };
            let mut class = [0u16; 64];
            let n = GetClassNameW(hwnd, &mut class).max(0) as usize;
            let shell = is_shell(&String::from_utf16_lossy(&class[..n.min(class.len())]));
            let mut window = RECT::default();
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            let covering = !shell
                && !IsIconic(hwnd).as_bool()
                && MonitorFromWindow(hwnd, MONITOR_DEFAULTTONULL) == monitor
                && GetWindowRect(hwnd, &mut window).is_ok()
                && GetMonitorInfoW(monitor, &mut info).as_bool()
                && fills::fills(
                    fills::Window {
                        rect: edges(window),
                        maximised: IsZoomed(hwnd).as_bool(),
                        caption: GetWindowLongW(hwnd, GWL_STYLE) as u32 & WS_CAPTION.0 == WS_CAPTION.0,
                    },
                    edges(info.rcMonitor),
                );
            Some(Foreground {
                process,
                covers: covering,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shell_and_the_log() {
        assert!(is_shell("Progman") && is_shell("workerw") && is_shell("Shell_SecondaryTrayWnd"));
        assert!(!is_shell("GLFW30") && !is_shell(""));
        let game = Foreground {
            process: "javaw.exe".into(),
            covers: true,
        };
        assert_eq!(game.describe(), "\"javaw.exe\", covering the monitor");
        assert_eq!(
            Foreground::default().describe(),
            "a window, not covering the monitor"
        );
    }
}
