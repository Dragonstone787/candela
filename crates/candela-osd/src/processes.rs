//! The running programs, from Windows' snapshot of the process list (Toolhelp):
//! their ids and file names, read without opening any of them.
//!
//! Candela never opens a handle to another program's process: anti-cheat software
//! watches for that beside games. Whatever needs a program's name or wants to know
//! whether it still runs asks here instead.

use std::collections::HashMap;

/// Every running process: its id and its program's file name (`cs2.exe`). `None`
/// when the list can't be read, and elsewhere than on Windows.
pub fn list() -> Option<HashMap<u32, String>> {
    #[cfg(windows)]
    {
        win::list()
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// The file name of process `pid`'s program; `None` when it isn't running or the
/// list can't be read.
pub fn name_of(pid: u32) -> Option<String> {
    name_in(list()?, pid)
}

fn name_in(mut list: HashMap<u32, String>, pid: u32) -> Option<String> {
    list.remove(&pid)
}

/// Whether process `pid` runs, given the list (`None`: unreadable, so nobody
/// knows, and it counts as running).
pub fn runs(list: Option<&HashMap<u32, String>>, pid: u32) -> bool {
    list.is_none_or(|l| l.contains_key(&pid))
}

#[cfg(windows)]
mod win {
    use std::collections::HashMap;
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
    };

    pub(super) fn list() -> Option<HashMap<u32, String>> {
        // SAFETY: the snapshot handle is closed below; the entry is a local with
        // its size set as the API requires.
        unsafe {
            let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
            let mut e = PROCESSENTRY32W {
                dwSize: size_of::<PROCESSENTRY32W>() as u32,
                ..Default::default()
            };
            let mut all = HashMap::new();
            let mut more = Process32FirstW(snap, &mut e).is_ok();
            while more {
                let len = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len());
                all.insert(e.th32ProcessID, String::from_utf16_lossy(&e.szExeFile[..len]));
                more = Process32NextW(snap, &mut e).is_ok();
            }
            let _ = CloseHandle(snap);
            Some(all)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_process_runs_while_the_list_has_it_or_cant_be_read() {
        let list: HashMap<u32, String> = [(4, "System".to_string()), (812, "cs2.exe".to_string())].into();
        assert!(runs(Some(&list), 812));
        assert!(!runs(Some(&list), 813));
        assert!(runs(None, 813), "unknown counts as running");
        assert_eq!(name_in(list.clone(), 812).as_deref(), Some("cs2.exe"));
        assert_eq!(name_in(list, 1), None);
    }
}
