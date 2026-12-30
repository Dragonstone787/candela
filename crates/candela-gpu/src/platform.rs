//! Where driver libraries are loaded from, and whether Candela runs elevated.

/// `C:\Windows\System32\<name>`, from `GetSystemDirectoryW` (never from an
/// environment variable). Drivers put their libraries there; loading them by full
/// path means a DLL of the same name elsewhere (on the PATH, in the current
/// folder) never runs inside Candela, which may have administrator rights.
#[cfg(windows)]
pub(crate) fn system32(name: &str) -> Option<std::path::PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;
    let mut buf = [0u16; 512];
    // SAFETY: the buffer and its length in characters match.
    let n = unsafe { GetSystemDirectoryW(buf.as_mut_ptr(), buf.len() as u32) } as usize;
    if n == 0 || n >= buf.len() {
        return None;
    }
    let dir = std::ffi::OsString::from_wide(&buf[..n]);
    Some(std::path::PathBuf::from(dir).join(name))
}

/// Whether this process runs as root, which NVML wants for changes on Linux.
/// `None` on other systems (Windows asks the service, which knows its token).
pub fn is_root() -> Option<bool> {
    #[cfg(target_os = "linux")]
    {
        let status = std::fs::read_to_string("/proc/self/status").ok()?;
        effective_uid(&status).map(|uid| uid == 0)
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}

/// The effective user id from `/proc/self/status` (`Uid: real effective saved fs`).
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn effective_uid(status: &str) -> Option<u32> {
    let ids = status.lines().find_map(|l| l.strip_prefix("Uid:"))?;
    ids.split_whitespace().nth(1)?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_effective_uid() {
        let status =
            "Name:\tcandela\nUmask:\t0022\nUid:\t1000\t0\t0\t0\nGid:\t1000\t1000\t1000\t1000\n";
        assert_eq!(effective_uid(status), Some(0));
        assert_eq!(effective_uid("Uid:\t1000\t1000\t1000\t1000\n"), Some(1000));
        assert_eq!(effective_uid("Name:\tx\n"), None);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn knows_whether_this_process_is_root() {
        assert!(is_root().is_some());
    }
}
