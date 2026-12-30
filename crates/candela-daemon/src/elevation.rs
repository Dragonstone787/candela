//! Administrator rights on Windows: asking for them through the usual Windows
//! prompt, telling whether this process or its account has them, starting a program
//! without them, and keeping what runs with them away from what the account's own
//! programs can change: Windows' own programs and DLLs from System32 only, and a
//! check that a program folder is one the account can't change without the rights
//! (before a login task starts Candela from it with them).
//!
//! One copy for the service, the tray app and Setup, which include this file (it
//! uses the standard library and the `windows` crate only, in what both versions of
//! it that they use, 0.62 and 0.101, have alike). The rules are plain code, tested
//! everywhere; the calls to Windows are Windows-only.

use std::path::{Path, PathBuf};

// Access rights, as `winnt.h` numbers them (a folder's "add file" is a file's
// "write data", its "add subfolder" a file's "append data").
const FILE_WRITE_DATA: u32 = 0x0002;
const FILE_APPEND_DATA: u32 = 0x0004;
const FILE_DELETE_CHILD: u32 = 0x0040;
const DELETE: u32 = 0x0001_0000;
const WRITE_DAC: u32 = 0x0004_0000;
const WRITE_OWNER: u32 = 0x0008_0000;

/// The rights on a program folder with which an account could change what runs
/// from it: adding files or folders (a DLL put next to a program is loaded into
/// it), deleting or renaming what is in it, deleting the folder, or changing who
/// may do any of that.
const FOLDER_CHANGE: u32 =
    FILE_WRITE_DATA | FILE_APPEND_DATA | FILE_DELETE_CHILD | DELETE | WRITE_DAC | WRITE_OWNER;
/// The rights on a program with which an account could replace it.
const PROGRAM_CHANGE: u32 = FILE_WRITE_DATA | FILE_APPEND_DATA | DELETE | WRITE_DAC | WRITE_OWNER;

/// The programs Candela's login task runs with administrator rights: the launcher,
/// which starts the service.
pub const TASK_PROGRAMS: [&str; 2] = ["candelaw.exe", "candela.exe"];

/// The first place through which an account could change what runs from program
/// folder `dir`, or `None` when there is none. `programs` are the programs in it
/// that run with administrator rights; `granted` gives the rights the account has
/// on a file or folder (Windows' access check for its token without administrator
/// rights). Checked: the folder, the programs, and every folder above it, any of
/// which the account could rename or delete (or empty, through its parent) to put
/// a folder of its own in its place.
pub fn first_changeable(
    dir: &Path,
    programs: &[PathBuf],
    granted: impl Fn(&Path) -> Result<u32, String>,
) -> Result<Option<PathBuf>, String> {
    if granted(dir)? & FOLDER_CHANGE != 0 {
        return Ok(Some(dir.to_path_buf()));
    }
    for program in programs {
        if granted(program)? & PROGRAM_CHANGE != 0 {
            return Ok(Some(program.clone()));
        }
    }
    let mut child = dir;
    while let Some(parent) = child.parent().filter(|p| !p.as_os_str().is_empty()) {
        let rights = granted(parent)?;
        if rights & FILE_DELETE_CHILD != 0 {
            return Ok(Some(child.to_path_buf()));
        }
        // A drive's top folder can't be renamed or deleted.
        if parent.parent().is_some() && rights & DELETE != 0 {
            return Ok(Some(parent.to_path_buf()));
        }
        child = parent;
    }
    Ok(None)
}

/// Why Candela's login task, which starts it with administrator rights at sign-in,
/// can't start it from its program folder. (Its words are English; the tray app has
/// them in its own language.)
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TaskRefusal {
    /// This account can change `place` (the folder, or something in or above it)
    /// without administrator rights.
    Changeable { dir: PathBuf, place: PathBuf },
    /// Windows couldn't say whether it can.
    Unknown { dir: PathBuf, error: String },
}

impl std::fmt::Display for TaskRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Changeable { dir, place } => {
                write!(f, "Candela can't start with administrator rights from {}: your Windows account can change ", dir.display())?;
                if place == dir {
                    f.write_str("that folder")?;
                } else {
                    write!(f, "{}", place.display())?;
                }
                f.write_str(
                    " without them, so any program you run could put its own program there and have Windows start \
                     it with administrator rights when you sign in.",
                )?;
            }
            Self::Unknown { dir, error } => write!(
                f,
                "Candela can't start with administrator rights from {}: Windows couldn't say whether your account \
                 can change that folder ({error}).",
                dir.display()
            )?,
        }
        f.write_str(
            " Choose to start Candela without administrator rights, or install it for all users of this PC with \
             Candela-Setup.exe (in Program Files, which only administrators can change).",
        )
    }
}

/// Why the login task can't start Candela from program folder `dir`, given what
/// [`first_changeable`] found there (`Err`: it could not be checked). `None`: it can.
pub fn login_task_refusal(dir: &Path, found: Result<Option<PathBuf>, String>) -> Option<TaskRefusal> {
    let dir = dir.to_path_buf();
    match found {
        Ok(None) => None,
        Ok(Some(place)) => Some(TaskRefusal::Changeable { dir, place }),
        Err(error) => Some(TaskRefusal::Unknown { dir, error }),
    }
}

#[cfg(windows)]
pub use imp::*;

#[cfg(windows)]
mod imp {
    use super::{TASK_PROGRAMS, TaskRefusal, first_changeable, login_task_refusal};
    use std::path::{Path, PathBuf};
    use std::time::Duration;
    use windows::Win32::Foundation::{
        CloseHandle, ERROR_CANCELLED, HANDLE, HLOCAL, HWND, LocalFree, WAIT_OBJECT_0,
    };
    use windows::Win32::Security::Authorization::{
        ConvertSidToStringSidW, GetNamedSecurityInfoW, SE_FILE_OBJECT,
    };
    use windows::Win32::Security::{
        AccessCheck, DACL_SECURITY_INFORMATION, DuplicateToken, GENERIC_MAPPING,
        GROUP_SECURITY_INFORMATION, GetTokenInformation, OWNER_SECURITY_INFORMATION, PRIVILEGE_SET,
        PSECURITY_DESCRIPTOR, SecurityIdentification, TOKEN_DUPLICATE, TOKEN_ELEVATION,
        TOKEN_ELEVATION_TYPE, TOKEN_INFORMATION_CLASS, TOKEN_LINKED_TOKEN, TOKEN_QUERY, TOKEN_USER,
        TokenElevation, TokenElevationType, TokenElevationTypeDefault, TokenElevationTypeFull,
        TokenLinkedToken, TokenUser,
    };
    use windows::Win32::System::Com::{
        CLSCTX_LOCAL_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
        CoUninitialize, IDispatch, IServiceProvider,
    };
    use windows::Win32::System::LibraryLoader::{
        LOAD_LIBRARY_SEARCH_APPLICATION_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32, SetDefaultDllDirectories,
    };
    use windows::Win32::System::SystemInformation::GetSystemDirectoryW;
    use windows::Win32::System::Threading::{
        GetCurrentProcess, GetExitCodeProcess, INFINITE, OpenProcessToken, WaitForSingleObject,
    };
    use windows::Win32::System::Variant::VARIANT;
    use windows::Win32::UI::Shell::{
        CSIDL_DESKTOP, IShellBrowser, IShellDispatch2, IShellFolderViewDual, IShellView,
        IShellWindows, IsUserAnAdmin, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC,
        SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, SID_STopLevelBrowser, SVGIO_BACKGROUND,
        SWC_DESKTOP, SWFO_NEEDDISPATCH, ShellExecuteExW, ShellWindows,
    };
    use windows::Win32::UI::WindowsAndMessaging::{SW_HIDE, SW_SHOWNORMAL};
    use windows::core::{BSTR, HSTRING, Interface, PCWSTR, PWSTR, w};

    /// `MAXIMUM_ALLOWED`: an access check that answers with every right granted.
    const MAXIMUM_ALLOWED: u32 = 0x0200_0000;
    /// How generic rights map to a file's or folder's (`FILE_GENERIC_*`,
    /// `FILE_ALL_ACCESS`), for the access check.
    const FILE_MAPPING: GENERIC_MAPPING = GENERIC_MAPPING {
        GenericRead: 0x0012_0089,
        GenericWrite: 0x0012_0116,
        GenericExecute: 0x0012_00A0,
        GenericAll: 0x001F_01FF,
    };

    /// A handle closed when dropped.
    struct Owned(HANDLE);

    impl Drop for Owned {
        fn drop(&mut self) {
            if !self.0.is_invalid() {
                // SAFETY: a handle this module opened, closed once.
                let _ = unsafe { CloseHandle(self.0) };
            }
        }
    }

    /// This process's token.
    fn process_token(access: windows::Win32::Security::TOKEN_ACCESS_MASK) -> Option<Owned> {
        let mut token = HANDLE::default();
        // SAFETY: this process's own token, closed by `Owned`.
        unsafe { OpenProcessToken(GetCurrentProcess(), access, &mut token) }.ok()?;
        Some(Owned(token))
    }

    /// A fixed-size value from `token`.
    fn token_value<T: Default>(token: &Owned, class: TOKEN_INFORMATION_CLASS) -> Option<T> {
        let mut value = T::default();
        let mut len = 0u32;
        // SAFETY: a correctly sized value of the class's type.
        unsafe {
            GetTokenInformation(
                token.0,
                class,
                Some((&mut value as *mut T).cast()),
                size_of::<T>() as u32,
                &mut len,
            )
        }
        .ok()
        .map(|()| value)
    }

    /// A fixed-size value from this process's token.
    fn token_info<T: Default>(class: TOKEN_INFORMATION_CLASS) -> Option<T> {
        token_value(&process_token(TOKEN_QUERY)?, class)
    }

    /// Whether this program was started with administrator rights through the
    /// Windows prompt ("Run as administrator", or a program that asked for them),
    /// while the account's other programs run without them. (With UAC switched off,
    /// every program has the rights, and this is false.)
    pub fn elevated_by_prompt() -> bool {
        match token_info::<TOKEN_ELEVATION_TYPE>(TokenElevationType) {
            Some(kind) => kind == TokenElevationTypeFull,
            // SAFETY: a parameterless shell32 query.
            None => unsafe { IsUserAnAdmin() }.as_bool(),
        }
    }

    /// Whether this program has administrator rights: elevated through the prompt,
    /// or an administrator's program with UAC switched off.
    pub fn is_elevated() -> bool {
        token_info::<TOKEN_ELEVATION>(TokenElevation).is_some_and(|e| e.TokenIsElevated != 0)
    }

    /// Whether a Windows prompt for administrator rights elevates this same account
    /// (an administrator with UAC's split token, or already elevated). A standard
    /// user's prompt asks for another account's password, and a login task set up
    /// then would belong to that other account.
    pub fn elevates_as_self() -> bool {
        match token_info::<TOKEN_ELEVATION_TYPE>(TokenElevationType) {
            // "Default": no split token, so UAC is off or this is a standard user.
            // SAFETY: a parameterless shell32 query.
            Some(kind) => kind != TokenElevationTypeDefault || unsafe { IsUserAnAdmin() }.as_bool(),
            None => true,
        }
    }

    /// This account's security identifier (`S-1-5-21-…`), from this process's
    /// token: what the Task Scheduler may report as a task's account instead of a
    /// name, and what names this account's own kernel objects.
    pub fn account_sid() -> Option<String> {
        let token = process_token(TOKEN_QUERY)?;
        // SAFETY: the token's user, read into a buffer of the size Windows asks for
        // (aligned for the structure in it); the string Windows allocates is
        // copied, then freed.
        unsafe {
            let mut len = 0u32;
            let _ = GetTokenInformation(token.0, TokenUser, None, 0, &mut len);
            let mut buf = vec![0u64; (len as usize).div_ceil(8)];
            let read = GetTokenInformation(
                token.0,
                TokenUser,
                Some(buf.as_mut_ptr().cast()),
                (buf.len() * 8) as u32,
                &mut len,
            );
            if read.is_err() || buf.len() * 8 < size_of::<TOKEN_USER>() {
                return None;
            }
            let user = &*buf.as_ptr().cast::<TOKEN_USER>();
            let mut text = PWSTR::null();
            ConvertSidToStringSidW(user.User.Sid, &mut text).ok()?;
            let sid = text.to_string().ok();
            let _ = LocalFree(Some(HLOCAL(text.0.cast())));
            sid
        }
    }

    /// What Windows says about an error, in its own language; its number when Windows
    /// has no words for it.
    pub fn why(e: &windows::core::Error) -> String {
        match e.message() {
            words if words.trim().is_empty() => format!("0x{:08X}", e.code().0),
            words => words,
        }
    }

    /// How an elevated run ended without an exit code.
    #[derive(Debug)]
    pub enum Elevated {
        /// The Windows prompt was declined.
        Declined,
        Failed(String),
    }

    /// A program that runs with administrator rights.
    pub struct ElevatedRun(Option<Owned>);

    // SAFETY: a process's handle works on every thread.
    unsafe impl Send for ElevatedRun {}

    impl ElevatedRun {
        /// Its exit code once it has ended, waiting for at most `time` (`None`: for as
        /// long as it takes); `None` while it runs on.
        pub fn wait(&self, time: Option<Duration>) -> Option<u32> {
            // Windows gave no process to wait for.
            let Some(process) = &self.0 else { return Some(0) };
            let limit = time.map_or(INFINITE, |t| u32::try_from(t.as_millis()).unwrap_or(INFINITE - 1));
            // SAFETY: a handle this holds open.
            unsafe {
                if WaitForSingleObject(process.0, limit) != WAIT_OBJECT_0 {
                    return None;
                }
                let mut code = 1u32;
                let _ = GetExitCodeProcess(process.0, &mut code);
                Some(code)
            }
        }
    }

    /// Runs `program args` with administrator rights (Windows asks first, through
    /// ShellExecute's "runas"), without a window, and waits for its exit code.
    /// `owner`: the window the prompt belongs to.
    pub fn run_elevated(program: &Path, args: &str, owner: Option<HWND>) -> Result<u32, Elevated> {
        Ok(start_elevated(program, args, owner)?.wait(None).unwrap_or(1))
    }

    /// [`run_elevated`], but it returns as soon as the program runs, once the prompt is
    /// answered.
    pub fn start_elevated(program: &Path, args: &str, owner: Option<HWND>) -> Result<ElevatedRun, Elevated> {
        let file = HSTRING::from(program.as_os_str());
        let params = HSTRING::from(args);
        let dir = HSTRING::from(program.parent().unwrap_or(Path::new(".")).as_os_str());
        let mut info = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
            hwnd: owner.unwrap_or_default(),
            lpVerb: w!("runas"),
            lpFile: PCWSTR(file.as_ptr()),
            lpParameters: PCWSTR(params.as_ptr()),
            lpDirectory: PCWSTR(dir.as_ptr()),
            nShow: SW_HIDE.0,
            ..Default::default()
        };
        // SAFETY: the strings outlive the call; the process handle is closed by `Owned`.
        if let Err(e) = unsafe { ShellExecuteExW(&mut info) } {
            return Err(if e.code() == ERROR_CANCELLED.to_hresult() {
                Elevated::Declined
            } else {
                Elevated::Failed(why(&e))
            });
        }
        Ok(ElevatedRun((!info.hProcess.is_invalid()).then(|| Owned(info.hProcess))))
    }

    /// Windows' system folder (System32), which only administrators can change:
    /// where Windows' own programs are taken from, never through `PATH`.
    pub fn system_dir() -> Option<PathBuf> {
        let mut buf = [0u16; 260];
        // SAFETY: a correctly sized buffer; the call writes at most its length.
        let n = unsafe { GetSystemDirectoryW(Some(&mut buf)) } as usize;
        (n > 0 && n < buf.len()).then(|| PathBuf::from(String::from_utf16_lossy(&buf[..n])))
    }

    /// Windows' program `name` in its system folder.
    pub fn system_program(name: &str) -> Option<PathBuf> {
        Some(system_dir()?.join(name))
    }

    /// Has this process load DLLs it asks for by name from System32 only (and, with
    /// `app_dir`, from its own folder, where the tray app's WebView2Loader.dll is),
    /// never from the working folder or `PATH`. Call it first thing in `main`.
    pub fn restrict_dll_search(app_dir: bool) -> Result<(), String> {
        let mut flags = LOAD_LIBRARY_SEARCH_SYSTEM32;
        if app_dir {
            flags |= LOAD_LIBRARY_SEARCH_APPLICATION_DIR;
        }
        // SAFETY: a plain call without pointers.
        unsafe { SetDefaultDllDirectories(flags) }.map_err(|e| why(&e))
    }

    /// COM on this thread (single-threaded apartment, as the shell's automation
    /// objects expect) for the guard's lifetime.
    struct Sta(bool);

    impl Sta {
        fn init() -> Self {
            // SAFETY: paired with CoUninitialize on drop when it succeeded.
            Self(unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok())
        }
    }

    impl Drop for Sta {
        fn drop(&mut self) {
            if self.0 {
                // SAFETY: this thread initialised COM in `init`.
                unsafe { CoUninitialize() };
            }
        }
    }

    /// Has Explorer start `program args`: it then runs as the signed-in user without
    /// administrator rights, whatever rights this process has (the desktop's shell
    /// automation object's `ShellExecute`, as Raymond Chen describes in "How can I
    /// launch an unelevated process from my elevated process and vice versa?", The
    /// Old New Thing, 2013-11-18). Fails while Explorer isn't running.
    pub fn start_unelevated(program: &Path, args: &str) -> windows::core::Result<()> {
        let _com = Sta::init();
        // A shortcut says itself which folder its program starts in.
        let shortcut = program.extension().is_some_and(|e| e.eq_ignore_ascii_case("lnk"));
        let dir = program
            .parent()
            .filter(|_| !shortcut)
            .map(|d| d.display().to_string())
            .unwrap_or_default();
        // SAFETY: COM calls on interfaces Explorer hands out, used on this thread
        // while COM is initialised; every interface is released when dropped.
        unsafe {
            let windows: IShellWindows =
                CoCreateInstance(&ShellWindows, None, CLSCTX_LOCAL_SERVER)?;
            let location = VARIANT::from(CSIDL_DESKTOP as i32);
            let root = VARIANT::default();
            let mut hwnd = 0i32;
            let desktop = windows.FindWindowSW(
                &location,
                &root,
                SWC_DESKTOP,
                &mut hwnd,
                SWFO_NEEDDISPATCH,
            )?;
            let browser: IShellBrowser = desktop
                .cast::<IServiceProvider>()?
                .QueryService(&SID_STopLevelBrowser)?;
            let view: IShellView = browser.QueryActiveShellView()?;
            let background: IDispatch = view.GetItemObject(SVGIO_BACKGROUND)?;
            let shell: IShellDispatch2 = background
                .cast::<IShellFolderViewDual>()?
                .Application()?
                .cast()?;
            shell.ShellExecute(
                &BSTR::from(program.display().to_string()),
                &VARIANT::from(args),
                &VARIANT::from(dir.as_str()),
                &VARIANT::from(""),
                &VARIANT::from(SW_SHOWNORMAL.0),
            )
        }
    }

    /// The token of this account as its programs run without administrator rights,
    /// for an access check; `None` when there is no such thing: an administrator
    /// with UAC switched off, whose every program has the rights.
    fn unelevated_token() -> Result<Option<Owned>, String> {
        let process = process_token(TOKEN_QUERY | TOKEN_DUPLICATE)
            .ok_or("this program's token could not be read")?;
        let kind: TOKEN_ELEVATION_TYPE = token_value(&process, TokenElevationType)
            .ok_or("this program's elevation could not be read")?;
        if kind == TokenElevationTypeFull {
            // Elevated through the prompt: the account's other half, without the
            // rights (an identification token, which is what an access check needs).
            let linked: TOKEN_LINKED_TOKEN = token_value(&process, TokenLinkedToken)
                .ok_or("the account's token without administrator rights could not be read")?;
            return Ok(Some(Owned(linked.LinkedToken)));
        }
        if kind == TokenElevationTypeDefault
            && token_value::<TOKEN_ELEVATION>(&process, TokenElevation)
                .is_some_and(|e| e.TokenIsElevated != 0)
        {
            return Ok(None);
        }
        let mut copy = HANDLE::default();
        // SAFETY: duplicates this process's token for an access check; closed by
        // `Owned`.
        unsafe { DuplicateToken(process.0, SecurityIdentification, &mut copy) }
            .map_err(|e| why(&e))?;
        Ok(Some(Owned(copy)))
    }

    /// The rights `token` has on file or folder `path` (0: none).
    fn granted_rights(path: &Path, token: &Owned) -> Result<u32, String> {
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        // SAFETY: Windows allocates the security descriptor (owner, group and DACL,
        // which an access check needs), freed below.
        let status = unsafe {
            GetNamedSecurityInfoW(
                &HSTRING::from(path.as_os_str()),
                SE_FILE_OBJECT,
                OWNER_SECURITY_INFORMATION | GROUP_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
                None,
                None,
                None,
                None,
                &mut descriptor,
            )
        };
        if status.0 != 0 {
            return Err(format!(
                "{}: {}",
                path.display(),
                why(&windows::core::Error::from_hresult(status.to_hresult()))
            ));
        }
        // Room for the privileges the check names, aligned for the structure.
        let mut privileges = [0u32; 64];
        let mut privileges_len = (privileges.len() * 4) as u32;
        let mut granted = 0u32;
        let mut allowed = windows::core::BOOL::default();
        // SAFETY: the descriptor from above, a token for access checks, and buffers
        // of the stated sizes; the descriptor is freed once.
        let checked = unsafe {
            let checked = AccessCheck(
                descriptor,
                token.0,
                MAXIMUM_ALLOWED,
                &FILE_MAPPING,
                Some(privileges.as_mut_ptr().cast::<PRIVILEGE_SET>()),
                &mut privileges_len,
                &mut granted,
                &mut allowed,
            );
            let _ = LocalFree(Some(HLOCAL(descriptor.0)));
            checked
        };
        checked.map_err(|e| format!("{}: {}", path.display(), why(&e)))?;
        Ok(if allowed.as_bool() { granted } else { 0 })
    }

    /// The first place through which this account, without administrator rights,
    /// could change what Candela's login task runs from program folder `dir` (see
    /// [`first_changeable`]): the folder, the programs the task runs that are there,
    /// and the folders above it. `Ok(None)` when there is none, or when this account
    /// has no programs without the rights (UAC switched off).
    pub fn changeable_without_rights(dir: &Path) -> Result<Option<PathBuf>, String> {
        let programs: Vec<PathBuf> = TASK_PROGRAMS
            .iter()
            .map(|name| dir.join(name))
            .filter(|p| p.is_file())
            .collect();
        changeable_by_account(dir, &programs)
    }

    /// The first place through which this account, without administrator rights,
    /// could change folder `dir`, the `programs` in it, or a folder above it (see
    /// [`first_changeable`]). `Ok(None)` when there is none, or when this account
    /// has no programs without the rights (UAC switched off).
    pub fn changeable_by_account(dir: &Path, programs: &[PathBuf]) -> Result<Option<PathBuf>, String> {
        let Some(token) = unelevated_token()? else {
            return Ok(None);
        };
        first_changeable(dir, programs, |path| granted_rights(path, &token))
    }

    /// The rights this account has on file or folder `path` without administrator
    /// rights (Windows' access check for that token; 0: none). `Ok(None)` when it
    /// has no programs without them (UAC switched off).
    pub fn account_rights(path: &Path) -> Result<Option<u32>, String> {
        let Some(token) = unelevated_token()? else {
            return Ok(None);
        };
        granted_rights(path, &token).map(Some)
    }

    /// Why Candela's login task can't start Candela from `dir` with administrator
    /// rights (see [`login_task_refusal`]); `None` when it can.
    pub fn admin_task_refusal(dir: &Path) -> Option<TaskRefusal> {
        login_task_refusal(dir, changeable_without_rights(dir))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    /// An account's rights on paths (none where not listed), as the check sees them.
    fn rights(list: &[(&str, u32)]) -> impl Fn(&Path) -> Result<u32, String> {
        let map: HashMap<PathBuf, u32> = list.iter().map(|(p, r)| (PathBuf::from(p), *r)).collect();
        move |p: &Path| Ok(map.get(p).copied().unwrap_or(0))
    }

    /// Read and run: what everyone has on Program Files.
    const READ: u32 = 0x0012_00A9;

    fn programs() -> Vec<PathBuf> {
        TASK_PROGRAMS
            .iter()
            .map(|n| Path::new("/pf/Candela").join(n))
            .collect()
    }

    #[cfg(windows)]
    #[test]
    fn an_error_windows_has_no_words_for_shows_its_number() {
        use windows::core::{Error, HRESULT};
        assert_eq!(why(&Error::from_hresult(HRESULT(0x8007_FFF1_u32 as i32))), "0x8007FFF1");
        assert!(why(&Error::from_hresult(HRESULT(0x8007_0005_u32 as i32))).len() > 12);
    }

    #[test]
    fn a_folder_only_administrators_can_change_passes() {
        let dir = Path::new("/pf/Candela");
        let granted = rights(&[
            ("/pf/Candela", READ),
            ("/pf/Candela/candela.exe", READ),
            ("/pf/Candela/candelaw.exe", READ),
            ("/pf", READ),
            ("/", READ | FILE_APPEND_DATA),
        ]);
        assert_eq!(first_changeable(dir, &programs(), granted), Ok(None));
    }

    #[test]
    fn anything_the_account_can_change_is_found() {
        let dir = Path::new("/pf/Candela");
        // The account's own folder: it may add files (a DLL next to the program).
        for right in [
            FILE_WRITE_DATA,
            FILE_APPEND_DATA,
            FILE_DELETE_CHILD,
            DELETE,
            WRITE_DAC,
            WRITE_OWNER,
        ] {
            let found =
                first_changeable(dir, &programs(), rights(&[("/pf/Candela", READ | right)]));
            assert_eq!(found, Ok(Some(dir.to_path_buf())), "{right:#x}");
        }
        // A program it may overwrite.
        let found = first_changeable(
            dir,
            &programs(),
            rights(&[("/pf/Candela/candela.exe", READ | FILE_WRITE_DATA)]),
        );
        assert_eq!(found, Ok(Some(PathBuf::from("/pf/Candela/candela.exe"))));
        // A folder above that it may rename, or whose parent lets it remove the
        // folder below: it could put a folder of its own in the path.
        assert_eq!(
            first_changeable(dir, &programs(), rights(&[("/pf", READ | DELETE)])),
            Ok(Some(PathBuf::from("/pf")))
        );
        assert_eq!(
            first_changeable(
                dir,
                &programs(),
                rights(&[("/pf", READ | FILE_DELETE_CHILD)])
            ),
            Ok(Some(dir.to_path_buf()))
        );
        assert_eq!(
            first_changeable(dir, &programs(), rights(&[("/", READ | FILE_DELETE_CHILD)])),
            Ok(Some(PathBuf::from("/pf")))
        );
        // A drive's top folder can't be renamed: its own "delete" doesn't count.
        assert_eq!(
            first_changeable(dir, &programs(), rights(&[("/", READ | DELETE)])),
            Ok(None)
        );
        // Reading, running or adding a folder at the top changes nothing.
        assert_eq!(
            first_changeable(dir, &[], rights(&[("/", READ | FILE_APPEND_DATA)])),
            Ok(None)
        );
    }

    #[test]
    fn a_check_that_fails_is_a_refusal() {
        let dir = Path::new("/pf/Candela");
        let failing = |p: &Path| -> Result<u32, String> {
            if p == Path::new("/pf") {
                Err("access denied".into())
            } else {
                Ok(READ)
            }
        };
        let found = first_changeable(dir, &programs(), failing);
        assert_eq!(found, Err("access denied".to_string()));
        let text = login_task_refusal(dir, found).unwrap().to_string();
        assert!(
            text.contains("couldn't say") && text.contains("access denied"),
            "{text}"
        );
        assert!(text.contains("Candela-Setup.exe"), "{text}");
    }

    #[test]
    fn the_refusal_names_the_place_and_the_way_out() {
        let dir = Path::new("/home/jo/Candela");
        assert_eq!(login_task_refusal(dir, Ok(None)), None);
        let text = login_task_refusal(dir, Ok(Some(dir.to_path_buf()))).unwrap().to_string();
        assert!(
            text.contains("/home/jo/Candela") && text.contains("change that folder"),
            "{text}"
        );
        assert!(
            text.contains("without administrator rights") && text.contains("all users"),
            "{text}"
        );
        let exe = dir.join("candela.exe");
        let text = login_task_refusal(dir, Ok(Some(exe.clone()))).unwrap().to_string();
        // Joined with the platform's separator (a backslash on Windows).
        assert!(
            text.contains(&format!("{} without them", exe.display())),
            "{text}"
        );
    }
}
