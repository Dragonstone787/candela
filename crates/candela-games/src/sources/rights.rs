//! Whether Candela runs with administrator rights, which script adapters don't
//! start their program with.
//!
//! A script adapter's file lives in the user's settings folder, which any program
//! of the user can change. Started by a service with administrator rights, the
//! program it names would have them too: a way for those programs to get the
//! rights without the Windows prompt. So the adapter says why it doesn't run
//! instead (see `script.rs`).
//!
//! And whether the user's account may read a file or a game's shared memory without
//! those rights, which adapters ask before they read one with them (see `file.rs` and
//! `memory.rs`).

/// Whether links (symbolic links, junctions) in the adapters folder are refused:
/// while Candela has administrator rights (Windows) or runs as root (Unix), a
/// link an ordinary program put there could make it read, write or delete files
/// that program can't reach itself. Otherwise links are followed, so a folder kept
/// elsewhere (in a dotfiles repository, on another drive) still works.
pub(crate) fn refuse_links() -> bool {
    #[cfg(windows)]
    {
        elevated()
    }
    #[cfg(unix)]
    {
        // SAFETY: geteuid has no preconditions and cannot fail.
        unsafe { libc::geteuid() == 0 }
    }
    #[cfg(not(any(windows, unix)))]
    {
        false
    }
}

/// Whether this process has full administrator rights (Windows): a token that
/// UAC elevated, or an administrator's token without UAC's split. Read once; a
/// process keeps its token. When the token can't be read it counts as elevated,
/// so nothing starts that shouldn't. Elsewhere `false`.
pub(crate) fn elevated() -> bool {
    #[cfg(windows)]
    {
        static ELEVATED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *ELEVATED.get_or_init(|| token_elevated().unwrap_or(true) || in_administrators().unwrap_or(false))
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Whether the programs the user's account runs without administrator rights may
/// read this open file: Windows' own access check of the file's access list, for the
/// account's token without the rights. Without UAC's split every program of the
/// account has the same rights, so they may read what this one opened. Elsewhere
/// `true`: Candela isn't meant to run as root there, and has no other half to ask for.
pub(crate) fn account_may_read(file: &std::fs::File) -> std::io::Result<bool> {
    #[cfg(windows)]
    {
        match unelevated_token()? {
            Some(token) => may_read(file, &token),
            None => Ok(true),
        }
    }
    #[cfg(not(windows))]
    {
        let _ = file;
        Ok(true)
    }
}

/// The same for shared memory, by its open handle.
#[cfg(windows)]
pub(crate) fn account_may_read_memory(memory: windows_sys::Win32::Foundation::HANDLE) -> std::io::Result<bool> {
    match unelevated_token()? {
        Some(token) => may_read_memory(memory, &token),
        None => Ok(true),
    }
}

/// A token's handle, closed when dropped.
#[cfg(windows)]
struct Token(windows_sys::Win32::Foundation::HANDLE);

#[cfg(windows)]
impl Drop for Token {
    fn drop(&mut self) {
        // SAFETY: a handle this owns, closed once.
        unsafe { windows_sys::Win32::Foundation::CloseHandle(self.0) };
    }
}

/// The other half of this account's token when UAC split it (`TokenLinkedToken`):
/// the one its ordinary programs have. An identification token, which is what an
/// access check needs. `None` when there is no split.
#[cfg(windows)]
fn unelevated_token() -> std::io::Result<Option<Token>> {
    use windows_sys::Win32::Foundation::HANDLE;
    use windows_sys::Win32::Security::{
        GetTokenInformation, TOKEN_ELEVATION_TYPE, TOKEN_LINKED_TOKEN, TOKEN_QUERY, TokenElevationType,
        TokenElevationTypeFull, TokenLinkedToken,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    let failed = std::io::Error::last_os_error;
    // SAFETY: this process's token, asked twice into values of the sizes given; both
    // handles are closed by `Token`.
    unsafe {
        let mut handle: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut handle) == 0 {
            return Err(failed());
        }
        let own = Token(handle);
        let mut len = 0u32;
        let mut kind: TOKEN_ELEVATION_TYPE = 0;
        let size = std::mem::size_of::<TOKEN_ELEVATION_TYPE>() as u32;
        if GetTokenInformation(own.0, TokenElevationType, (&raw mut kind).cast(), size, &mut len) == 0 {
            return Err(failed());
        }
        if kind != TokenElevationTypeFull {
            return Ok(None);
        }
        let mut linked = TOKEN_LINKED_TOKEN { LinkedToken: std::ptr::null_mut() };
        let size = std::mem::size_of::<TOKEN_LINKED_TOKEN>() as u32;
        if GetTokenInformation(own.0, TokenLinkedToken, (&raw mut linked).cast(), size, &mut len) == 0 {
            return Err(failed());
        }
        Ok(Some(Token(linked.LinkedToken)))
    }
}

/// Whether `token` may read the file.
#[cfg(windows)]
fn may_read(file: &std::fs::File, token: &Token) -> std::io::Result<bool> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Security::Authorization::SE_FILE_OBJECT;
    use windows_sys::Win32::Security::GENERIC_MAPPING;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ALL_ACCESS, FILE_GENERIC_EXECUTE, FILE_GENERIC_READ, FILE_GENERIC_WRITE, FILE_READ_DATA,
    };
    let mapping = GENERIC_MAPPING {
        GenericRead: FILE_GENERIC_READ,
        GenericWrite: FILE_GENERIC_WRITE,
        GenericExecute: FILE_GENERIC_EXECUTE,
        GenericAll: FILE_ALL_ACCESS,
    };
    has_access(file.as_raw_handle(), SE_FILE_OBJECT, FILE_READ_DATA, &mapping, token)
}

/// Whether `token` may read shared memory.
#[cfg(windows)]
fn may_read_memory(memory: windows_sys::Win32::Foundation::HANDLE, token: &Token) -> std::io::Result<bool> {
    use windows_sys::Win32::Security::Authorization::SE_KERNEL_OBJECT;
    use windows_sys::Win32::Security::GENERIC_MAPPING;
    use windows_sys::Win32::System::Memory::{SECTION_ALL_ACCESS, SECTION_MAP_EXECUTE, SECTION_MAP_READ, SECTION_MAP_WRITE};
    let mapping = GENERIC_MAPPING {
        GenericRead: SECTION_MAP_READ,
        GenericWrite: SECTION_MAP_WRITE,
        GenericExecute: SECTION_MAP_EXECUTE,
        GenericAll: SECTION_ALL_ACCESS,
    };
    has_access(memory, SE_KERNEL_OBJECT, SECTION_MAP_READ, &mapping, token)
}

/// Whether `token` has the right `wanted` on an open object, by the object's own
/// access list, read through its handle.
#[cfg(windows)]
fn has_access(
    object: windows_sys::Win32::Foundation::HANDLE,
    kind: windows_sys::Win32::Security::Authorization::SE_OBJECT_TYPE,
    wanted: u32,
    mapping: &windows_sys::Win32::Security::GENERIC_MAPPING,
    token: &Token,
) -> std::io::Result<bool> {
    use std::ptr::null_mut;
    use windows_sys::Win32::Foundation::{ERROR_SUCCESS, LocalFree};
    use windows_sys::Win32::Security::Authorization::GetSecurityInfo;
    use windows_sys::Win32::Security::{
        AccessCheck, DACL_SECURITY_INFORMATION, GROUP_SECURITY_INFORMATION, OWNER_SECURITY_INFORMATION, PRIVILEGE_SET,
        PSECURITY_DESCRIPTOR,
    };
    // Room for the privileges the check names, aligned for the structure.
    let mut privileges = [0u32; 64];
    let mut privileges_len = std::mem::size_of_val(&privileges) as u32;
    let (mut granted, mut allowed) = (0u32, 0);
    // SAFETY: Windows allocates the security descriptor (owner, group and access
    // list, which an access check needs) for the open object; it is freed once, after
    // the check, which gets a token for access checks and buffers of the sizes given.
    unsafe {
        let mut descriptor: PSECURITY_DESCRIPTOR = null_mut();
        let got = GetSecurityInfo(
            object,
            kind,
            OWNER_SECURITY_INFORMATION | GROUP_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            null_mut(),
            null_mut(),
            null_mut(),
            null_mut(),
            &mut descriptor,
        );
        if got != ERROR_SUCCESS {
            return Err(std::io::Error::from_raw_os_error(got as i32));
        }
        let checked = AccessCheck(
            descriptor,
            token.0,
            wanted,
            mapping,
            privileges.as_mut_ptr().cast::<PRIVILEGE_SET>(),
            &mut privileges_len,
            &mut granted,
            &mut allowed,
        );
        let error = std::io::Error::last_os_error();
        LocalFree(descriptor);
        if checked == 0 {
            return Err(error);
        }
    }
    Ok(allowed != 0)
}

/// Whether this process's token is elevated (`TokenElevation`).
#[cfg(windows)]
fn token_elevated() -> Option<bool> {
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    // SAFETY: this process's token, queried into a correctly sized value, then
    // closed; every pointer refers to a live local value.
    unsafe {
        let mut token: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return None;
        }
        let mut elevation = TOKEN_ELEVATION { TokenIsElevated: 0 };
        let mut len = 0u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            (&mut elevation as *mut TOKEN_ELEVATION).cast(),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut len,
        );
        CloseHandle(token);
        (ok != 0).then_some(elevation.TokenIsElevated != 0)
    }
}

/// Whether this process's token counts as a member of the Administrators group
/// (what the service's own check, `IsUserAnAdmin`, asks): true for an elevated
/// administrator and for one without UAC.
#[cfg(windows)]
fn in_administrators() -> Option<bool> {
    use windows_sys::Win32::Security::{CheckTokenMembership, CreateWellKnownSid, WinBuiltinAdministratorsSid};
    // SAFETY: the group's identifier is built into a buffer of the largest
    // identifier's size (68 bytes, aligned), then checked against this process's
    // token; every pointer refers to a live local value.
    unsafe {
        let mut sid = [0u32; 17];
        let mut size = std::mem::size_of_val(&sid) as u32;
        if CreateWellKnownSid(WinBuiltinAdministratorsSid, std::ptr::null_mut(), sid.as_mut_ptr().cast(), &mut size) == 0 {
            return None;
        }
        let mut member = 0;
        (CheckTokenMembership(std::ptr::null_mut(), sid.as_mut_ptr().cast(), &mut member) != 0)
            .then_some(member != 0)
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    /// This process's own token, for an access check.
    fn own_token() -> Token {
        use windows_sys::Win32::Security::{DuplicateToken, SecurityIdentification, TOKEN_DUPLICATE, TOKEN_QUERY};
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
        let (mut handle, mut copy) = (std::ptr::null_mut(), std::ptr::null_mut());
        // SAFETY: this process's token and a copy of it, both closed by `Token`.
        unsafe {
            assert_ne!(OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY | TOKEN_DUPLICATE, &mut handle), 0);
            let own = Token(handle);
            assert_ne!(DuplicateToken(own.0, SecurityIdentification, &mut copy), 0);
        }
        Token(copy)
    }

    /// A file in the user's own folder may be read, elevated or not; one whose access
    /// list leaves the user out may not, even where the handle was open before.
    #[test]
    fn only_files_the_account_may_read_pass() {
        let icacls = |path: &std::path::Path, args: &[&str]| {
            let done = std::process::Command::new("icacls").arg(path).args(args).output().unwrap();
            assert!(done.status.success(), "{done:?}");
            String::from_utf8_lossy(&done.stdout).into_owned()
        };
        // A folder whose files take everything from it: elsewhere a file can have
        // rights of its own, which stay when it stops inheriting.
        let folder = std::env::temp_dir().join(format!("candela-may-read-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        icacls(&folder, &["/grant", "*S-1-1-0:(OI)(CI)F"]);
        let path = folder.join("game.log");
        std::fs::write(&path, "a line").unwrap();
        let file = std::fs::File::open(&path).unwrap();
        assert!(account_may_read(&file).unwrap(), "the user's own file");
        let own = own_token();
        assert!(may_read(&file, &own).unwrap());
        // Only guests may read it now (S-1-5-32-546), and nobody runs this test as one.
        icacls(&path, &["/grant:r", "*S-1-5-32-546:F"]);
        icacls(&path, &["/inheritance:r"]);
        assert!(!may_read(&file, &own).unwrap(), "not the user's to read any more: {}", icacls(&path, &[]));
        // The owner may always give the rights back.
        icacls(&path, &["/reset"]);
        assert!(may_read(&file, &own).unwrap());
        drop(file);
        let _ = std::fs::remove_dir_all(&folder);
    }
}
