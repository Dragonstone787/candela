//! Where a maker's installer is saved, checked and started on Windows (the rules
//! and checks: `official.rs`; why it is done this way:
//! `docs/research/dependency-installers.md`, section 4).
//!
//! The installer goes into a new folder in ProgramData with a random name. With
//! administrator rights only SYSTEM and Administrators may change that folder.
//! Without them it belongs to the user, with an OWNER RIGHTS entry, so the owner
//! has only the rights that entry grants; once the file is created, those no
//! longer include adding files or changing the access list. Candela holds the
//! folder open without delete sharing (nobody can rename or delete it), writes the
//! file with no sharing at all, and then holds it open read-only, sharing only
//! reading, from the checks until the installer has ended. So nobody can write,
//! delete or rename it in between, and the bytes that were checked are the bytes
//! that run. (Checking the very handle that runs isn't possible: CreateProcessW
//! and ShellExecuteExW take a path. Holding the file shut gives the same.)

use super::official::{DirectError, Pin, Seen, Signer, check_file, check_signer, command_line, trust};
use std::ffi::{OsStr, OsString, c_void};
use std::fs::File;
use std::io::{Seek, SeekFrom};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::{
    ERROR_ALREADY_EXISTS, ERROR_CANCELLED, GENERIC_READ, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE, LocalFree,
    WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::Cryptography::{
    CERT_CONTEXT, CERT_NAME_ATTR_TYPE, CertGetNameStringW, szOID_COMMON_NAME, szOID_ORGANIZATION_NAME,
};
use windows_sys::Win32::Security::WinTrust::{
    WINTRUST_ACTION_GENERIC_VERIFY_V2, WINTRUST_DATA, WINTRUST_DATA_0, WINTRUST_FILE_INFO, WTD_CHOICE_FILE,
    WTD_DISABLE_MD2_MD4, WTD_REVOCATION_CHECK_CHAIN_EXCLUDE_ROOT, WTD_REVOKE_WHOLECHAIN, WTD_STATEACTION_CLOSE,
    WTD_STATEACTION_VERIFY, WTD_UI_NONE, WTHelperGetProvSignerFromChain, WTHelperProvDataFromStateData,
    WinVerifyTrust,
};
use windows_sys::Win32::Security::{
    DACL_SECURITY_INFORMATION, PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES,
    SetKernelObjectSecurity,
};
use windows_sys::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, CREATE_NEW, CreateDirectoryW, CreateFileW, DELETE, DeleteFileW,
    FILE_ADD_FILE, FILE_ADD_SUBDIRECTORY, FILE_APPEND_DATA, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL,
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_DELETE_CHILD, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_GENERIC_EXECUTE, FILE_GENERIC_READ, FILE_GENERIC_WRITE, FILE_LIST_DIRECTORY, FILE_READ_ATTRIBUTES,
    FILE_READ_EA, FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_TRAVERSE, FILE_WRITE_DATA, FindClose, FindFirstFileW,
    FindNextFileW, GetFileInformationByHandle, OPEN_EXISTING, READ_CONTROL, RemoveDirectoryW, SYNCHRONIZE,
    WIN32_FIND_DATAW, WRITE_DAC, WRITE_OWNER,
};
use windows_sys::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoTaskMemFree, CoUninitialize,
};
use windows_sys::Win32::System::Threading::{
    CreateProcessW, GetExitCodeProcess, PROCESS_INFORMATION, STARTF_USESHOWWINDOW, STARTUPINFOW,
    WaitForSingleObject,
};
use windows_sys::Win32::UI::Shell::{
    FOLDERID_ProgramData, KF_FLAG_DEFAULT, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS,
    SEE_MASK_NOZONECHECKS, SHELLEXECUTEINFOW, SHGetKnownFolderPath, ShellExecuteExW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE;

/// How long the installer may run, including the time the Windows prompt waits.
const TIMEOUT_MS: u32 = super::install::TIMEOUT.as_millis() as u32;

/// The owner's rights on the folder while the file is created: list and read it,
/// add the file, delete it afterwards, and change the access list once.
const DIR_OPEN: u32 = FILE_LIST_DIRECTORY
    | FILE_TRAVERSE
    | FILE_READ_ATTRIBUTES
    | FILE_READ_EA
    | READ_CONTROL
    | SYNCHRONIZE
    | DELETE
    | FILE_ADD_FILE
    | WRITE_DAC;
/// The owner's rights on the folder once the file is in it: no adding, no changing
/// the access list.
const DIR_SEALED: u32 =
    FILE_LIST_DIRECTORY | FILE_TRAVERSE | FILE_READ_ATTRIBUTES | FILE_READ_EA | READ_CONTROL | SYNCHRONIZE | DELETE;
/// The owner's rights on the file while it is written.
const FILE_OPEN: u32 = FILE_GENERIC_READ | FILE_GENERIC_WRITE | FILE_GENERIC_EXECUTE | DELETE | WRITE_DAC;
/// The owner's rights on the file once written: read and run it, delete it afterwards.
const FILE_SEALED: u32 = FILE_GENERIC_READ | FILE_GENERIC_EXECUTE | DELETE;
/// Rights on the folder with which the account could put a file (a DLL) next to
/// the installer, or give itself that right.
const DIR_CHANGE: u32 = FILE_ADD_FILE | FILE_ADD_SUBDIRECTORY | FILE_DELETE_CHILD | WRITE_DAC | WRITE_OWNER;
/// Rights on the file with which the account could change it.
const FILE_CHANGE: u32 = FILE_WRITE_DATA | FILE_APPEND_DATA | WRITE_DAC | WRITE_OWNER;

/// An access list in SDDL: full control for SYSTEM and Administrators, not
/// inherited from the folder above; with `owner` set, also an OWNER RIGHTS entry
/// that leaves the owner only those rights.
fn sddl(admin_owner: bool, owner: Option<u32>) -> String {
    let mut text = String::from(if admin_owner { "O:BAD:P" } else { "D:P" });
    text.push_str("(A;;FA;;;SY)(A;;FA;;;BA)");
    if let Some(mask) = owner {
        text.push_str(&format!("(A;;0x{mask:X};;;OW)"));
    }
    text
}

/// A path or text as Windows wants it: UTF-16 with a closing NUL.
fn wide(text: &OsStr) -> Vec<u16> {
    text.encode_wide().chain(Some(0)).collect()
}

/// The last Windows error, after `what`.
fn failed(what: &str) -> String {
    format!("{what} ({})", std::io::Error::last_os_error())
}

/// Windows' own words for an exit code that is a Windows error code, if it has any.
pub fn error_text(code: u32) -> Option<String> {
    let text = std::io::Error::from_raw_os_error(code as i32).to_string();
    let text = text.split(" (os error").next().unwrap_or("").trim();
    // Without words for it Rust's text is "OS Error <code> (FormatMessageW() returned …)".
    (!text.is_empty() && !text.starts_with("OS Error")).then(|| text.to_string())
}

/// A security descriptor made from SDDL, freed when dropped.
struct Descriptor(PSECURITY_DESCRIPTOR);

impl Descriptor {
    fn new(sddl: &str) -> Result<Self, String> {
        let text = wide(OsStr::new(sddl));
        let mut sd: PSECURITY_DESCRIPTOR = null_mut();
        // SAFETY: a NUL-terminated string; Windows allocates the descriptor, which
        // `drop` frees.
        let ok = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(text.as_ptr(), SDDL_REVISION_1, &mut sd, null_mut())
        };
        if ok == 0 || sd.is_null() {
            return Err(failed("the access list could not be made"));
        }
        Ok(Self(sd))
    }

    /// For creating a file or folder with this access list (not inheritable).
    fn attributes(&self) -> SECURITY_ATTRIBUTES {
        SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: self.0,
            bInheritHandle: 0,
        }
    }

    /// Puts this access list on the object open as `handle` (which has WRITE_DAC).
    fn apply(&self, handle: HANDLE, what: &str) -> Result<(), String> {
        // SAFETY: an open handle and a valid descriptor, both alive for the call.
        let ok = unsafe {
            SetKernelObjectSecurity(handle, DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION, self.0)
        };
        if ok == 0 { Err(failed(what)) } else { Ok(()) }
    }
}

impl Drop for Descriptor {
    fn drop(&mut self) {
        // SAFETY: allocated by ConvertStringSecurityDescriptorToSecurityDescriptorW, freed once.
        unsafe { LocalFree(self.0) };
    }
}

/// ProgramData, from Windows' known folder (not from an environment variable,
/// which the user's programs could set).
fn program_data() -> Result<PathBuf, String> {
    let mut path: *mut u16 = null_mut();
    // SAFETY: Windows allocates the path; it is copied, then freed (also on failure).
    unsafe {
        let hr = SHGetKnownFolderPath(&FOLDERID_ProgramData, KF_FLAG_DEFAULT as u32, null_mut(), &mut path);
        if hr < 0 || path.is_null() {
            CoTaskMemFree(path as *const c_void);
            return Err(format!("Windows didn't name the ProgramData folder (0x{:08X})", hr as u32));
        }
        let mut len = 0usize;
        while *path.add(len) != 0 {
            len += 1;
        }
        let text = OsString::from_wide(std::slice::from_raw_parts(path, len));
        CoTaskMemFree(path as *const c_void);
        Ok(PathBuf::from(text))
    }
}

/// Opens `path` without following a link at its end; `None` when it fails.
fn open(path: &Path, access: u32, share: u32, flags: u32) -> Option<OwnedHandle> {
    let name = wide(path.as_os_str());
    // SAFETY: a NUL-terminated path; the handle is taken over below.
    let h = unsafe {
        CreateFileW(name.as_ptr(), access, share, null(), OPEN_EXISTING, flags | FILE_FLAG_OPEN_REPARSE_POINT, null_mut())
    };
    // SAFETY: a valid handle CreateFileW returned, owned from here on.
    (h != INVALID_HANDLE_VALUE).then(|| unsafe { OwnedHandle::from_raw_handle(h) })
}

/// A file's attributes and identity (volume and file index).
fn identity(handle: HANDLE) -> Result<(u32, u32, u64), String> {
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: an open handle and a structure of the right size.
    if unsafe { GetFileInformationByHandle(handle, &mut info) } == 0 {
        return Err(failed("the file could not be inspected"));
    }
    let index = (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow);
    Ok((info.dwFileAttributes, info.dwVolumeSerialNumber, index))
}

/// The names in folder `dir`.
fn entries(dir: &Path) -> Result<Vec<OsString>, String> {
    let pattern = wide(dir.join("*").as_os_str());
    let mut data = WIN32_FIND_DATAW::default();
    // SAFETY: a NUL-terminated pattern and a structure of the right size; the
    // search handle is closed below.
    let find = unsafe { FindFirstFileW(pattern.as_ptr(), &mut data) };
    if find == INVALID_HANDLE_VALUE {
        return Err(failed("the folder could not be listed"));
    }
    let mut names = Vec::new();
    loop {
        let len = data.cFileName.iter().position(|&c| c == 0).unwrap_or(data.cFileName.len());
        let name = OsString::from_wide(&data.cFileName[..len]);
        if name != "." && name != ".." {
            names.push(name);
        }
        // SAFETY: the search handle from above.
        if unsafe { FindNextFileW(find, &mut data) } == 0 {
            break;
        }
    }
    // SAFETY: closed once.
    unsafe { FindClose(find) };
    Ok(names)
}

/// A new folder for one installer, with the installer in it (see the module's text).
pub struct Place {
    dir: PathBuf,
    file: PathBuf,
    /// The file while it is written, shared with nobody.
    writing: Option<File>,
    /// The folder, held open without delete sharing.
    dir_handle: Option<OwnedHandle>,
    /// Candela has administrator rights: the folder belongs to Administrators.
    admin: bool,
}

impl Place {
    /// Makes the folder and the empty file `name` in it, ready for the download.
    pub fn new(name: &str, admin: bool) -> Result<Place, DirectError> {
        let prepare = DirectError::Prepare;
        let base = program_data().map_err(prepare)?;
        let dir_sd = Descriptor::new(&sddl(admin, (!admin).then_some(DIR_OPEN))).map_err(prepare)?;
        let mut dir = None;
        for _ in 0..3 {
            let mut random = [0u8; 8];
            getrandom::fill(&mut random).map_err(|e| prepare(format!("no random name ({e})")))?;
            let path = base.join(format!("candela-install-{}", super::official::hex(&random)));
            let name = wide(path.as_os_str());
            let sa = dir_sd.attributes();
            // SAFETY: a NUL-terminated path and attributes whose descriptor lives on.
            if unsafe { CreateDirectoryW(name.as_ptr(), &sa) } != 0 {
                dir = Some(path);
                break;
            }
            if std::io::Error::last_os_error().raw_os_error() != Some(ERROR_ALREADY_EXISTS as i32) {
                return Err(prepare(failed(&format!("{} could not be made", path.display()))));
            }
        }
        let dir = dir.ok_or_else(|| prepare("no new folder name was free".into()))?;
        let mut place = Place {
            file: dir.join(name),
            dir,
            writing: None,
            dir_handle: None,
            admin,
        };
        // Held open without delete sharing: nobody can rename or delete it now.
        let handle = open(
            &place.dir,
            READ_CONTROL | WRITE_DAC | FILE_LIST_DIRECTORY | FILE_TRAVERSE | FILE_READ_ATTRIBUTES | SYNCHRONIZE,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            FILE_FLAG_BACKUP_SEMANTICS,
        )
        .ok_or_else(|| prepare(failed("the new folder could not be opened")))?;
        let (attributes, _, _) = identity(handle.as_raw_handle()).map_err(prepare)?;
        if attributes & FILE_ATTRIBUTE_DIRECTORY == 0 || attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(prepare("the new folder isn't a plain folder".into()));
        }
        place.dir_handle = Some(handle);
        let file_sd = Descriptor::new(&sddl(admin, (!admin).then_some(FILE_OPEN))).map_err(prepare)?;
        let sa = file_sd.attributes();
        let name = wide(place.file.as_os_str());
        // New, and shared with nobody while it is written.
        // SAFETY: a NUL-terminated path and attributes whose descriptor lives on;
        // the handle is taken over below.
        let h = unsafe {
            CreateFileW(
                name.as_ptr(),
                GENERIC_WRITE | FILE_READ_ATTRIBUTES | READ_CONTROL | WRITE_DAC,
                0,
                &sa,
                CREATE_NEW,
                FILE_ATTRIBUTE_NORMAL,
                null_mut(),
            )
        };
        if h == INVALID_HANDLE_VALUE {
            return Err(prepare(failed(&format!("{} could not be made", place.file.display()))));
        }
        // SAFETY: a valid handle CreateFileW returned, owned from here on.
        place.writing = Some(unsafe { File::from_raw_handle(h) });
        if !admin {
            // From now on no program of this account can add a file next to it, or
            // give itself that right.
            let sealed = Descriptor::new(&sddl(false, Some(DIR_SEALED))).map_err(prepare)?;
            let dir = place.dir_handle.as_ref().map_or(INVALID_HANDLE_VALUE, |h| h.as_raw_handle());
            sealed.apply(dir, "the folder's access list could not be narrowed").map_err(prepare)?;
        }
        Ok(place)
    }

    /// The file to download into.
    pub fn writer(&mut self) -> Result<&mut File, DirectError> {
        self.writing
            .as_mut()
            .ok_or_else(|| DirectError::Prepare("the download's file is closed".into()))
    }

    /// Closes the file for writing, opens it again read-only (sharing only reading),
    /// and checks it: the same file, the pinned bytes, Windows' signature check with
    /// the expected signer, alone in its folder, and nothing the account could
    /// change without administrator rights.
    pub fn check(mut self, pin: &Pin, signer: &Signer) -> Result<Ready, DirectError> {
        let prepare = DirectError::Prepare;
        let writing = self.writing.take().ok_or_else(|| prepare("the download's file is closed".into()))?;
        writing.sync_all().map_err(|e| prepare(format!("the download couldn't be saved ({e})")))?;
        let (_, volume, index) = identity(writing.as_raw_handle()).map_err(prepare)?;
        if !self.admin {
            let sealed = Descriptor::new(&sddl(false, Some(FILE_SEALED))).map_err(prepare)?;
            sealed
                .apply(writing.as_raw_handle(), "the file's access list could not be narrowed")
                .map_err(prepare)?;
        }
        // A program can't start while it is open for writing.
        drop(writing);
        let read = open(&self.file, GENERIC_READ, FILE_SHARE_READ, FILE_ATTRIBUTE_NORMAL)
            .ok_or_else(|| prepare(failed("the download could not be opened again")))?;
        let (attributes, volume_again, index_again) = identity(read.as_raw_handle()).map_err(prepare)?;
        if (volume_again, index_again) != (volume, index)
            || attributes & (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT) != 0
        {
            return Err(DirectError::Refused("the file in the folder isn't the one Candela wrote".into()));
        }
        let mut read = File::from(read);
        check_file(&mut read, pin)?;
        read.seek(SeekFrom::Start(0))
            .map_err(|e| prepare(format!("the download couldn't be read again ({e})")))?;
        let (code, seen) = verify(&self.file, &read);
        let checked = trust(code).map_err(DirectError::Refused)?;
        if !checked {
            tracing::warn!("{}: Windows couldn't check whether a certificate was revoked", self.file.display());
        }
        let seen = seen.ok_or_else(|| DirectError::Refused("Windows' signature check named no signer".into()))?;
        check_signer(&seen, signer).map_err(DirectError::Refused)?;
        let names = entries(&self.dir).map_err(prepare)?;
        let alone = names.len() == 1
            && self.file.file_name().is_some_and(|n| names[0].to_string_lossy().eq_ignore_ascii_case(&n.to_string_lossy()));
        if !alone {
            return Err(DirectError::Refused(format!(
                "something else appeared in its folder ({})",
                names.iter().map(|n| n.to_string_lossy()).collect::<Vec<_>>().join(", ")
            )));
        }
        self.check_rights()?;
        Ok(Ready { read, place: self })
    }

    /// Windows' access check for this account's token without administrator
    /// rights: with them, nothing on the way to the installer may be changeable
    /// by it (the folders above included); without them, the folder must take no
    /// new files and the file no changes (deleting is blocked by the handles
    /// Candela holds).
    fn check_rights(&self) -> Result<(), DirectError> {
        let refuse = |what: String| {
            DirectError::Prepare(format!(
                "your Windows account could change {what} without administrator rights, so Candela didn't run it"
            ))
        };
        if self.admin {
            return match crate::elevation::changeable_by_account(&self.dir, std::slice::from_ref(&self.file)) {
                Ok(None) => Ok(()),
                Ok(Some(place)) => Err(refuse(place.display().to_string())),
                Err(e) => Err(DirectError::Prepare(format!("Windows couldn't check the folder's rights ({e})"))),
            };
        }
        for (path, change) in [(&self.dir, DIR_CHANGE), (&self.file, FILE_CHANGE)] {
            match crate::elevation::account_rights(path) {
                Ok(Some(rights)) if rights & change != 0 => return Err(refuse(path.display().to_string())),
                Ok(_) => {}
                Err(e) => return Err(DirectError::Prepare(format!("Windows couldn't check the folder's rights ({e})"))),
            }
        }
        Ok(())
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        drop(self.writing.take());
        let file = wide(self.file.as_os_str());
        // SAFETY: a NUL-terminated path. It fails while the installer still runs.
        if unsafe { DeleteFileW(file.as_ptr()) } == 0 && self.file.exists() {
            tracing::warn!("{}: {}", self.file.display(), failed("not deleted"));
        }
        // The folder can only go once Candela's own handle on it is closed.
        drop(self.dir_handle.take());
        let dir = wide(self.dir.as_os_str());
        // SAFETY: a NUL-terminated path.
        if unsafe { RemoveDirectoryW(dir.as_ptr()) } == 0 && self.dir.exists() {
            tracing::warn!("{}: {}", self.dir.display(), failed("not deleted"));
        }
    }
}

/// A checked installer, held open read-only (sharing only reading) until it has
/// run. (`read` is closed before `place` is cleaned up.)
pub struct Ready {
    read: File,
    place: Place,
}

impl Ready {
    /// Starts the installer with `args`: through the Windows prompt for
    /// administrator rights (`elevate`), or directly. `started` runs once it has
    /// started (after the prompt). Returns its exit code.
    pub fn run(&self, args: &[&str], elevate: bool, started: impl FnOnce()) -> Result<u32, DirectError> {
        // Still open: nobody could change it since the check.
        let _ = &self.read;
        let process = if elevate {
            start_elevated(&self.place.file, &self.place.dir, args)?
        } else {
            start(&self.place.file, &self.place.dir, args)?
        };
        started();
        wait(&process)
    }
}

/// Windows' signature check of `path`, read through `file` (the handle Candela
/// holds): WinVerifyTrust's answer, and the signer it found (common name,
/// organization, and the root its chain ends in).
fn verify(path: &Path, file: &File) -> (u32, Option<Seen>) {
    let name = wide(path.as_os_str());
    let mut info = WINTRUST_FILE_INFO {
        cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: name.as_ptr(),
        hFile: file.as_raw_handle(),
        pgKnownSubject: null_mut(),
    };
    let mut data = WINTRUST_DATA {
        cbStruct: size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        // Revocation for the whole chain except the root; never MD2 or MD4.
        fdwRevocationChecks: WTD_REVOKE_WHOLECHAIN,
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 { pFile: &mut info },
        dwStateAction: WTD_STATEACTION_VERIFY,
        dwProvFlags: WTD_REVOCATION_CHECK_CHAIN_EXCLUDE_ROOT | WTD_DISABLE_MD2_MD4,
        ..Default::default()
    };
    let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    // SAFETY: the structures and the path outlive both calls; the second call
    // releases what the first one kept (the state), which `signer` reads in between.
    unsafe {
        let code = WinVerifyTrust(INVALID_HANDLE_VALUE, &mut action, (&raw mut data).cast()) as u32;
        let seen = signer(data.hWVTStateData);
        data.dwStateAction = WTD_STATEACTION_CLOSE;
        WinVerifyTrust(INVALID_HANDLE_VALUE, &mut action, (&raw mut data).cast());
        (code, seen)
    }
}

/// The first signer in WinVerifyTrust's kept state, with its chain.
fn signer(state: HANDLE) -> Option<Seen> {
    if state.is_null() {
        return None;
    }
    // SAFETY: the state of a WinVerifyTrust call not yet closed; the provider's
    // data, the signer and its chain live until then.
    unsafe {
        let provider = WTHelperProvDataFromStateData(state);
        if provider.is_null() {
            return None;
        }
        let signer = WTHelperGetProvSignerFromChain(provider, 0, 0, 0);
        if signer.is_null() || (*signer).csCertChain == 0 || (*signer).pasCertChain.is_null() {
            return None;
        }
        let chain = std::slice::from_raw_parts((*signer).pasCertChain, (*signer).csCertChain as usize);
        let leaf = chain.first()?.pCert;
        let root = chain.last()?.pCert;
        Some(Seen {
            common_name: cert_name(leaf, szOID_COMMON_NAME),
            organization: cert_name(leaf, szOID_ORGANIZATION_NAME),
            root: cert_name(root, szOID_COMMON_NAME),
        })
    }
}

/// The first attribute `oid` of a certificate's subject ("" when there is none).
fn cert_name(cert: *const CERT_CONTEXT, oid: *const u8) -> String {
    if cert.is_null() {
        return String::new();
    }
    // SAFETY: a certificate of the chain above, alive for the call; first the
    // length, then the name into a buffer of that length.
    unsafe {
        let n = CertGetNameStringW(cert, CERT_NAME_ATTR_TYPE, 0, oid.cast(), null_mut(), 0);
        if n <= 1 {
            return String::new();
        }
        let mut buf = vec![0u16; n as usize];
        let n = CertGetNameStringW(cert, CERT_NAME_ATTR_TYPE, 0, oid.cast(), buf.as_mut_ptr(), n);
        String::from_utf16_lossy(&buf[..(n as usize).saturating_sub(1)])
    }
}

/// Starts `program` with `args` as Candela's own user and rights: the absolute
/// path as the program, a fixed command line, no inherited handles, no shell.
fn start(program: &Path, dir: &Path, args: &[&str]) -> Result<OwnedHandle, DirectError> {
    let app = wide(program.as_os_str());
    let mut line = wide(OsStr::new(&command_line(&program.to_string_lossy(), args)));
    let cwd = wide(dir.as_os_str());
    let startup = STARTUPINFOW {
        cb: size_of::<STARTUPINFOW>() as u32,
        dwFlags: STARTF_USESHOWWINDOW,
        wShowWindow: SW_HIDE as u16,
        ..Default::default()
    };
    let mut info = PROCESS_INFORMATION::default();
    // SAFETY: NUL-terminated strings that outlive the call, a writable command line
    // as CreateProcessW wants it; the two handles it returns are taken over.
    unsafe {
        let ok = CreateProcessW(
            app.as_ptr(),
            line.as_mut_ptr(),
            null(),
            null(),
            0,
            0,
            null(),
            cwd.as_ptr(),
            &startup,
            &mut info,
        );
        if ok == 0 {
            return Err(DirectError::Failed(format!(
                "Windows couldn't start the installer ({}).",
                std::io::Error::last_os_error()
            )));
        }
        drop(OwnedHandle::from_raw_handle(info.hThread));
        Ok(OwnedHandle::from_raw_handle(info.hProcess))
    }
}

/// COM on this thread (single-threaded, as ShellExecuteEx asks) for the guard's lifetime.
struct Sta(bool);

impl Sta {
    fn init() -> Self {
        // SAFETY: paired with CoUninitialize on drop when it succeeded.
        Self(unsafe { CoInitializeEx(null(), (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32) } >= 0)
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

/// Starts `program` with `args` with administrator rights: Windows asks first, with
/// its usual prompt (ShellExecuteExW's "runas"). `Declined` when the user says no.
fn start_elevated(program: &Path, dir: &Path, args: &[&str]) -> Result<OwnedHandle, DirectError> {
    let _com = Sta::init();
    let verb = wide(OsStr::new("runas"));
    let file = wide(program.as_os_str());
    let params = wide(OsStr::new(&args.join(" ")));
    let cwd = wide(dir.as_os_str());
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI | SEE_MASK_NOZONECHECKS,
        lpVerb: verb.as_ptr(),
        lpFile: file.as_ptr(),
        lpParameters: params.as_ptr(),
        lpDirectory: cwd.as_ptr(),
        nShow: SW_HIDE,
        ..Default::default()
    };
    // SAFETY: the strings outlive the call; the process handle is taken over.
    unsafe {
        if ShellExecuteExW(&mut info) == 0 {
            let e = std::io::Error::last_os_error();
            return Err(if e.raw_os_error() == Some(ERROR_CANCELLED as i32) {
                DirectError::Declined
            } else {
                DirectError::Failed(format!("Windows couldn't start the installer ({e})."))
            });
        }
        if info.hProcess.is_null() {
            return Err(DirectError::Failed(
                "Windows started the installer without a way to wait for it: check under Installed apps \
                 whether it worked."
                    .into(),
            ));
        }
        Ok(OwnedHandle::from_raw_handle(info.hProcess))
    }
}

/// Waits for the installer, at most [`TIMEOUT_MS`], and returns its exit code.
fn wait(process: &OwnedHandle) -> Result<u32, DirectError> {
    // SAFETY: a process handle this module owns.
    match unsafe { WaitForSingleObject(process.as_raw_handle(), TIMEOUT_MS) } {
        WAIT_OBJECT_0 => {
            let mut code = 0u32;
            // SAFETY: as above, with a place for the code.
            if unsafe { GetExitCodeProcess(process.as_raw_handle(), &mut code) } == 0 {
                return Err(DirectError::Failed(format!(
                    "The installer ended, but Windows didn't say how ({}).",
                    std::io::Error::last_os_error()
                )));
            }
            Ok(code)
        }
        WAIT_TIMEOUT => Err(DirectError::Failed(
            "The installer didn't finish within 15 minutes, so Candela stopped waiting. It may still be running."
                .into(),
        )),
        _ => Err(DirectError::Failed(format!(
            "Waiting for the installer failed ({}).",
            std::io::Error::last_os_error()
        ))),
    }
}
