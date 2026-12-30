//! What Windows does for the programs that start with a game.

use candela_games::ProcessWatcher;
use std::path::Path;
use std::sync::Arc;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GW_OWNER, GetWindow, GetWindowThreadProcessId, IsWindowVisible, PostMessageW, WM_CLOSE,
};
use windows::core::BOOL;

pub struct System(pub Arc<ProcessWatcher>);

impl super::Os for System {
    fn target(&self, program: &str) -> Option<String> {
        super::target_of(program, |link| {
            let _com = crate::system::win::Com::init();
            crate::vendor_startup::win::shortcut(link).map(|(target, _)| target)
        })
    }

    fn running(&self, name: &str) -> bool {
        self.0.is_running(name)
    }

    /// Always through Explorer, also when Candela has no administrator rights: it
    /// opens shortcuts too, and Windows asks the user itself when a program wants
    /// administrator rights.
    fn start(&self, program: &str, args: &str) -> Result<(), (String, bool)> {
        let path = Path::new(program);
        // Explorer shows a message box for a missing file, over the game. A drive that
        // isn't there for Candela may be there for the user (a network drive isn't
        // shared with a program that has administrator rights): Explorer decides then.
        let gone = |p: &Path| std::fs::metadata(p).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound);
        let drive: String = program.chars().take(2).chain(['\\']).collect();
        if gone(path) && Path::new(&drive).is_dir() {
            return Err(("the file isn't there".into(), false));
        }
        crate::elevation::start_unelevated(path, args)
            .map_err(|e| (format!("Explorer didn't start it: {}", e.message()), true))
    }

    /// Posts `WM_CLOSE` to the program's main windows: visible, without an owner,
    /// what its × would close. Hidden windows are left alone, since closing a tray
    /// program's hidden window can leave it running without its icon; such a program
    /// stays open. The process ids come from the system's list and the windows' own
    /// (`GetWindowThreadProcessId`), so no process is opened, this one's or a game's.
    fn close(&self, name: &str) -> bool {
        let mut found = Found { pids: candela_games::pids_of(name), windows: Vec::new() };
        if found.pids.is_empty() {
            return false;
        }
        // SAFETY: the callback runs only during the call, with a pointer to `found`,
        // which outlives it.
        let _ = unsafe { EnumWindows(Some(collect), LPARAM((&raw mut found) as isize)) };
        let mut asked = false;
        for w in found.windows {
            // SAFETY: posts a message without pointers; a window gone meanwhile fails.
            asked |= unsafe { PostMessageW(Some(w), WM_CLOSE, WPARAM(0), LPARAM(0)) }.is_ok();
        }
        asked
    }
}

struct Found {
    pids: Vec<u32>,
    windows: Vec<HWND>,
}

/// Adds the main windows of the wanted processes to the [`Found`] behind `data`.
unsafe extern "system" fn collect(window: HWND, data: LPARAM) -> BOOL {
    // SAFETY: `close` passes a pointer to its own `Found`, used by nothing else
    // meanwhile; the calls only read the window's properties.
    unsafe {
        let found = &mut *(data.0 as *mut Found);
        let mut pid = 0u32;
        GetWindowThreadProcessId(window, Some(&mut pid));
        let owned = GetWindow(window, GW_OWNER).is_ok_and(|o| !o.is_invalid());
        if found.pids.contains(&pid) && IsWindowVisible(window).as_bool() && !owned {
            found.windows.push(window);
        }
    }
    true.into()
}
