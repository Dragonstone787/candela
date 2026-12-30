//! Silicon Labs' USBXpress library on Windows: the PC's folders and the calls for
//! [`super::library`], which decides (its module documentation lists the checks).
//!
//! - The program-files folders come from Windows (`FOLDERID_ProgramFiles` and
//!   `FOLDERID_ProgramFilesX86`), never from an environment variable such as
//!   `%ProgramFiles%`: any program can set those for Candela's process, and a
//!   library found there would run with Candela's rights. Below them only iCUE's
//!   folders are looked in.
//! - Who may change a folder is read from its owner and access list. A file is opened
//!   first, shared for reading only and without following a link; its path, owner,
//!   access list and header are read through that handle ([`WinHeld`]), which stays
//!   open until the library is loaded.
//! - The library is loaded by its full path, with what it needs in turn looked for
//!   only in its own folder and System32 (never the current folder or `PATH`).
//! - Its calls are looked up in one place only, [`WinCalls::find`], by an
//!   allow-listed name ([`Export`]).
//! - Nothing is installed, copied, registered or bound, and the registry isn't
//!   touched. The library stays loaded until the service ends.

use std::ffi::{OsStr, OsString, c_void};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::fs::{FileExt, MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use windows_sys::Win32::Foundation::{FreeLibrary, HANDLE, HLOCAL, HMODULE, LocalFree};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, GetNamedSecurityInfoW, GetSecurityInfo, SE_FILE_OBJECT,
};
use windows_sys::Win32::Security::{
    ACCESS_ALLOWED_ACE, ACE_HEADER, ACL, ACL_SIZE_INFORMATION, AclSizeInformation, DACL_SECURITY_INFORMATION,
    GetAce, GetAclInformation, INHERIT_ONLY_ACE, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID,
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_NAME_NORMALIZED, FILE_SHARE_READ, GetFinalPathNameByHandleW, VOLUME_NAME_DOS,
};
use windows_sys::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};

use super::ICUE_FOLDERS;
use super::library::{self, Ace, Calls, Entry, Export, Header, Held, Loaded, Memory, Rights, Shelf, Stamp, Text};

/// Given for a call that wasn't found (never by the library itself): "function not
/// supported".
const NOT_LOOKED_UP: u32 = 0x0A;
/// A file attribute: a link, a junction or any other reparse point.
const REPARSE_POINT: u32 = 0x0400;

type RawProc = unsafe extern "system" fn() -> isize;
type CountFn = unsafe extern "system" fn(*mut u32) -> u32;
type StringFn = unsafe extern "system" fn(u32, *mut c_void, u32) -> u32;
type OpenFn = unsafe extern "system" fn(u32, *mut usize) -> u32;
type CloseFn = unsafe extern "system" fn(usize) -> u32;
type ReadFn = unsafe extern "system" fn(usize, *mut c_void, u32, *mut u32, *mut c_void) -> u32;
type WriteFn = unsafe extern "system" fn(usize, *const c_void, u32, *mut u32, *mut c_void) -> u32;
type FlushFn = unsafe extern "system" fn(usize, u8, u8) -> u32;
type TimeoutsFn = unsafe extern "system" fn(u32, u32) -> u32;
type BaudFn = unsafe extern "system" fn(usize, u32) -> u32;
type VersionFn = unsafe extern "system" fn(*mut u32, *mut u32) -> u32;

/// The library, loaded, with the allow-listed calls it has.
struct WinCalls {
    module: HMODULE,
    found: [Option<RawProc>; Export::ALL.len()],
}

// SAFETY: the module handle and the calls' addresses are plain values, and the
// library is called from its one thread only (`library::Runner`).
unsafe impl Send for WinCalls {}

impl Drop for WinCalls {
    fn drop(&mut self) {
        // SAFETY: loaded by `WinShelf::load`, freed once, after its last call.
        unsafe { FreeLibrary(self.module) };
    }
}

impl WinCalls {
    fn function(&self, export: Export) -> Option<RawProc> {
        self.found[export.slot()]
    }
}

/// The length of a buffer as the library takes it.
fn len32(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

impl Calls for WinCalls {
    /// The only lookup of the library's calls: by an allow-listed name.
    fn find(&mut self, export: Export) -> bool {
        // SAFETY: the module is loaded and the name is NUL-terminated.
        let address = unsafe { GetProcAddress(self.module, export.name().as_ptr().cast()) };
        self.found[export.slot()] = address;
        address.is_some()
    }

    fn count(&mut self, n: &mut u32) -> u32 {
        let Some(f) = self.function(Export::Count) else { return NOT_LOOKED_UP };
        // SAFETY: a pointer to a 32-bit count (AXi 3.4.2).
        unsafe { std::mem::transmute::<RawProc, CountFn>(f)(n) }
    }

    fn product_string(&mut self, index: u32, text: Text, room: &mut [u8; 256]) -> u32 {
        let Some(f) = self.function(Export::ProductString) else { return NOT_LOOKED_UP };
        // SAFETY: an index, a zeroed 256-byte buffer, and the flag (AXi 3.4.2).
        unsafe { std::mem::transmute::<RawProc, StringFn>(f)(index, room.as_mut_ptr().cast(), text as u32) }
    }

    fn open(&mut self, index: u32, handle: &mut usize) -> u32 {
        let Some(f) = self.function(Export::Open) else { return NOT_LOOKED_UP };
        // SAFETY: an index of the list and a pointer-sized slot for the handle.
        unsafe { std::mem::transmute::<RawProc, OpenFn>(f)(index, handle) }
    }

    fn close(&mut self, handle: usize) -> u32 {
        let Some(f) = self.function(Export::Close) else { return NOT_LOOKED_UP };
        // SAFETY: a handle from the open call, closed once.
        unsafe { std::mem::transmute::<RawProc, CloseFn>(f)(handle) }
    }

    fn read(&mut self, handle: usize, buf: &mut [u8], got: &mut u32) -> u32 {
        let Some(f) = self.function(Export::Read) else { return NOT_LOOKED_UP };
        // SAFETY: a handle, a buffer of the length given and a count, both for the
        // whole call; no overlapped structure, so the call blocks (AXi 3.4.2).
        unsafe {
            std::mem::transmute::<RawProc, ReadFn>(f)(
                handle,
                buf.as_mut_ptr().cast(),
                len32(buf.len()),
                got,
                std::ptr::null_mut(),
            )
        }
    }

    fn write(&mut self, handle: usize, data: &[u8], sent: &mut u32) -> u32 {
        let Some(f) = self.function(Export::Write) else { return NOT_LOOKED_UP };
        // SAFETY: as for the read; the library reads `data`.
        unsafe {
            std::mem::transmute::<RawProc, WriteFn>(f)(
                handle,
                data.as_ptr().cast(),
                len32(data.len()),
                sent,
                std::ptr::null_mut(),
            )
        }
    }

    fn flush(&mut self, handle: usize, transmit: u8, receive: u8) -> u32 {
        let Some(f) = self.function(Export::Flush) else { return NOT_LOOKED_UP };
        // SAFETY: a handle and two bytes (AXi 3.4.2).
        unsafe { std::mem::transmute::<RawProc, FlushFn>(f)(handle, transmit, receive) }
    }

    fn timeouts(&mut self, read_ms: u32, write_ms: u32) -> u32 {
        let Some(f) = self.function(Export::Timeouts) else { return NOT_LOOKED_UP };
        // SAFETY: two 32-bit numbers.
        unsafe { std::mem::transmute::<RawProc, TimeoutsFn>(f)(read_ms, write_ms) }
    }

    fn baud(&mut self, handle: usize, baud: u32) -> u32 {
        let Some(f) = self.function(Export::Baud) else { return NOT_LOOKED_UP };
        // SAFETY: a handle and a 32-bit number.
        unsafe { std::mem::transmute::<RawProc, BaudFn>(f)(handle, baud) }
    }

    fn library_version(&mut self, high: &mut u32, low: &mut u32) -> u32 {
        let Some(f) = self.function(Export::LibraryVersion) else { return NOT_LOOKED_UP };
        // SAFETY: two pointers to 32-bit words.
        unsafe { std::mem::transmute::<RawProc, VersionFn>(f)(high, low) }
    }

    fn driver_version(&mut self, high: &mut u32, low: &mut u32) -> u32 {
        let Some(f) = self.function(Export::DriverVersion) else { return NOT_LOOKED_UP };
        // SAFETY: two pointers to 32-bit words.
        unsafe { std::mem::transmute::<RawProc, VersionFn>(f)(high, low) }
    }
}

fn wide(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain(Some(0)).collect()
}

/// A folder as Windows names it, never from the environment.
fn known_folder(id: &windows_sys::core::GUID) -> Option<PathBuf> {
    use windows_sys::Win32::System::Com::CoTaskMemFree;
    use windows_sys::Win32::UI::Shell::SHGetKnownFolderPath;
    let mut raw: windows_sys::core::PWSTR = std::ptr::null_mut();
    // SAFETY: the folder id and the out pointer are valid; the string Windows
    // returns is read up to its NUL and freed with CoTaskMemFree, as it must be
    // whether the call succeeded or not.
    unsafe {
        let hr = SHGetKnownFolderPath(id, 0, std::ptr::null_mut(), &mut raw);
        let path = (hr >= 0 && !raw.is_null()).then(|| {
            let mut len = 0;
            while *raw.add(len) != 0 {
                len += 1;
            }
            PathBuf::from(OsString::from_wide(std::slice::from_raw_parts(raw, len)))
        });
        CoTaskMemFree(raw.cast());
        path.filter(|p| p.is_absolute())
    }
}

/// A SID in its string form.
fn sid_text(sid: PSID) -> Option<String> {
    let mut raw: windows_sys::core::PWSTR = std::ptr::null_mut();
    // SAFETY: a SID from the security descriptor that is still held; the string is
    // read up to its NUL and freed with LocalFree.
    unsafe {
        if sid.is_null() || ConvertSidToStringSidW(sid, &mut raw) == 0 || raw.is_null() {
            return None;
        }
        let mut len = 0;
        while *raw.add(len) != 0 {
            len += 1;
        }
        let text = String::from_utf16_lossy(std::slice::from_raw_parts(raw, len));
        LocalFree(raw as HLOCAL);
        Some(text)
    }
}

/// The access list's entries.
///
/// # Safety
/// `dacl` is a valid access list of a security descriptor that is still held.
unsafe fn entries(dacl: *mut ACL) -> Result<Vec<Ace>, String> {
    let mut size = ACL_SIZE_INFORMATION::default();
    // SAFETY: as the function's; the buffer is the structure asked for.
    let read = unsafe {
        GetAclInformation(
            dacl,
            (&mut size as *mut ACL_SIZE_INFORMATION).cast(),
            len32(std::mem::size_of::<ACL_SIZE_INFORMATION>()),
            AclSizeInformation,
        )
    };
    if read == 0 {
        return Err("its access list can't be read".into());
    }
    let mut out = Vec::new();
    for i in 0..size.AceCount {
        let mut ace: *mut c_void = std::ptr::null_mut();
        // SAFETY: an index below the count; the entry stays inside the list.
        if unsafe { GetAce(dacl, i, &mut ace) } == 0 || ace.is_null() {
            return Err("an entry of its access list can't be read".into());
        }
        // SAFETY: every entry starts with its header.
        let header = unsafe { *(ace as *const ACE_HEADER) };
        let inherit_only = u32::from(header.AceFlags) & INHERIT_ONLY_ACE != 0;
        out.push(match header.AceType {
            // An allowed-access entry: its mask, then its SID.
            0 => {
                let allowed = ace as *const ACCESS_ALLOWED_ACE;
                // SAFETY: the header says this is an allowed-access entry.
                let (mask, sid) = unsafe { ((*allowed).Mask, std::ptr::addr_of!((*allowed).SidStart) as PSID) };
                let sid = sid_text(sid).ok_or("a SID of its access list can't be read")?;
                Ace::Allow { sid, mask, inherit_only }
            }
            // The denied-access kinds.
            0x01 | 0x06 | 0x0A | 0x0C => Ace::Deny,
            kind => Ace::Other { kind, inherit_only },
        });
    }
    Ok(out)
}

/// Owner and access list from a security descriptor Windows gave for `code` 0;
/// the descriptor is freed here.
///
/// # Safety
/// `owner`, `dacl` and `descriptor` come from one call of `GetNamedSecurityInfoW`
/// or `GetSecurityInfo` that returned `code`.
unsafe fn rights_from(code: u32, owner: PSID, dacl: *mut ACL, descriptor: PSECURITY_DESCRIPTOR) -> Result<Rights, String> {
    if code != 0 {
        let error = std::io::Error::from_raw_os_error(i32::try_from(code).unwrap_or(i32::MAX));
        return Err(format!("who may change it can't be read: {error}"));
    }
    let rights = sid_text(owner).ok_or_else(|| "its owner can't be read".to_string()).and_then(|owner| {
        if dacl.is_null() {
            return Ok(Rights { owner, dacl: None });
        }
        // SAFETY: the list of the descriptor held until below.
        Ok(Rights { owner, dacl: Some(unsafe { entries(dacl) }?) })
    });
    // SAFETY: the descriptor the call gave, freed once.
    unsafe { LocalFree(descriptor as HLOCAL) };
    rights
}

/// What a path is, by what Windows says of it without following a link.
fn kind(m: &std::fs::Metadata) -> Entry {
    match m {
        m if m.file_attributes() & REPARSE_POINT != 0 => Entry::Link,
        m if m.is_dir() => Entry::Folder,
        m if m.is_file() => Entry::File,
        _ => Entry::Missing,
    }
}

/// A path as Windows gives it for a handle (`\\?\C:\…`), in the usual form.
fn usual(path: OsString) -> PathBuf {
    let text = path.to_string_lossy().into_owned();
    match text.strip_prefix(r"\\?\UNC\") {
        Some(rest) => PathBuf::from(format!(r"\\{rest}")),
        None => PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(&text)),
    }
}

/// A file held open for reading only and shared for reading only: nobody can
/// write, rename or remove it while it is held. A link is opened as itself.
struct WinHeld(std::fs::File);

impl WinHeld {
    fn handle(&self) -> HANDLE {
        self.0.as_raw_handle() as HANDLE
    }

    /// `n` bytes of the file at `at`.
    fn bytes(&self, at: u64, n: usize) -> Result<Vec<u8>, String> {
        let mut buf = vec![0u8; n];
        let mut done = 0;
        while done < n {
            match self.0.seek_read(&mut buf[done..], at + done as u64) {
                Ok(0) => return Err("its header is cut short".into()),
                Ok(k) => done += k,
                Err(e) => return Err(format!("its header can't be read: {e}")),
            }
        }
        Ok(buf)
    }
}

impl Held for WinHeld {
    fn path(&self) -> Result<PathBuf, String> {
        let mut room = vec![0u16; 1024];
        loop {
            // SAFETY: an open handle, and a buffer of the length given.
            let n = unsafe {
                GetFinalPathNameByHandleW(self.handle(), room.as_mut_ptr(), len32(room.len()), FILE_NAME_NORMALIZED | VOLUME_NAME_DOS)
            } as usize;
            if n == 0 {
                return Err(format!("its path can't be read: {}", std::io::Error::last_os_error()));
            }
            if n < room.len() {
                room.truncate(n);
                return Ok(usual(OsString::from_wide(&room)));
            }
            if room.len() > 32_768 {
                return Err("its path is too long".into());
            }
            room.resize(n + 1, 0);
        }
    }

    fn rights(&self) -> Result<Rights, String> {
        let mut owner: PSID = std::ptr::null_mut();
        let mut dacl: *mut ACL = std::ptr::null_mut();
        let mut descriptor: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
        // SAFETY: an open handle with the right to read its security, and out pointers
        // that live through the call; `rights_from` frees the descriptor.
        unsafe {
            let code = GetSecurityInfo(
                self.handle(),
                SE_FILE_OBJECT,
                OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
                &mut owner,
                std::ptr::null_mut(),
                &mut dacl,
                std::ptr::null_mut(),
                &mut descriptor,
            );
            rights_from(code, owner, dacl, descriptor)
        }
    }

    /// After `MZ`, at the offset in 3Ch: `PE\0\0`, the file header (machine at 0,
    /// flags at 18) and the optional header's magic right after it.
    fn header(&self) -> Result<Header, String> {
        let dos = self.bytes(0, 64)?;
        if !dos.starts_with(b"MZ") {
            return Err("it isn't a Windows library".into());
        }
        let at = u32::from_le_bytes([dos[0x3C], dos[0x3D], dos[0x3E], dos[0x3F]]);
        let pe = self.bytes(u64::from(at), 26)?;
        if !pe.starts_with(b"PE\0\0") {
            return Err("it isn't a Windows library".into());
        }
        let word = |i: usize| u16::from_le_bytes([pe[i], pe[i + 1]]);
        Ok(Header { machine: word(4), flags: word(22), magic: word(24) })
    }
}

/// The PC's folders and the loader, as [`library::load_from`] asks for them.
struct WinShelf;

impl Shelf for WinShelf {
    fn roots(&self) -> Vec<PathBuf> {
        use windows_sys::Win32::UI::Shell::{FOLDERID_ProgramFiles, FOLDERID_ProgramFilesX86};
        let mut roots = Vec::new();
        for base in [known_folder(&FOLDERID_ProgramFiles), known_folder(&FOLDERID_ProgramFilesX86)].into_iter().flatten() {
            for folder in ICUE_FOLDERS {
                let mut path = base.clone();
                path.extend(folder.split('\\'));
                if !roots.contains(&path) {
                    roots.push(path);
                }
            }
        }
        roots
    }

    fn entry(&self, path: &Path) -> Entry {
        std::fs::symlink_metadata(path).map_or(Entry::Missing, |m| kind(&m))
    }

    /// What the folder's listing says of each entry (no call per entry on Windows),
    /// links as links.
    fn children(&self, folder: &Path) -> Vec<(PathBuf, Entry)> {
        std::fs::read_dir(folder)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| (e.path(), e.metadata().map_or(Entry::Missing, |m| kind(&m))))
            .collect()
    }

    fn rights(&self, path: &Path) -> Result<Rights, String> {
        let name = wide(path.as_os_str());
        let mut owner: PSID = std::ptr::null_mut();
        let mut dacl: *mut ACL = std::ptr::null_mut();
        let mut descriptor: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
        // SAFETY: a NUL-terminated path and out pointers that live through the call;
        // `rights_from` frees the descriptor, the owner and the list point into it.
        let code = unsafe {
            GetNamedSecurityInfoW(
                name.as_ptr(),
                SE_FILE_OBJECT,
                OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
                &mut owner,
                std::ptr::null_mut(),
                &mut dacl,
                std::ptr::null_mut(),
                &mut descriptor,
            )
        };
        // SAFETY: what that call gave; `rights_from` frees the descriptor.
        unsafe { rights_from(code, owner, dacl, descriptor) }
    }

    /// Read access only, shared for reading only, the link itself where it is one.
    fn hold(&self, path: &Path) -> Result<Box<dyn Held>, String> {
        let file = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)
            .map_err(|e| format!("it can't be opened for reading alone: {e}"))?;
        match file.metadata().map(|m| kind(&m)) {
            Ok(Entry::File) => Ok(Box::new(WinHeld(file))),
            Ok(Entry::Link) => Err("it is a link".into()),
            Ok(_) => Err("it isn't a file".into()),
            Err(e) => Err(format!("it can't be looked at: {e}")),
        }
    }

    /// By the full path that was walked, while `_held` keeps the checked file as it is.
    fn load(&self, path: &Path, _held: &dyn Held) -> Result<Box<dyn Calls>, String> {
        if !path.is_absolute() {
            return Err("its path isn't a full one".into());
        }
        let name = wide(path.as_os_str());
        // What it needs in turn only from its own folder and System32.
        let flags = LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32;
        // SAFETY: `name` is a NUL-terminated absolute path.
        let module = unsafe { LoadLibraryExW(name.as_ptr(), std::ptr::null_mut(), flags) };
        if module.is_null() {
            return Err(std::io::Error::last_os_error().to_string());
        }
        Ok(Box::new(WinCalls { module, found: [None; Export::ALL.len()] }))
    }

    fn stamp(&self, path: &Path) -> Option<Stamp> {
        let m = std::fs::symlink_metadata(path).ok()?;
        Some((m.len(), m.modified().ok()?))
    }

    fn memory(&self) -> &Mutex<Memory> {
        &MEMORY
    }
}

/// What the loader remembers in this run of the service.
static MEMORY: Mutex<Memory> = Mutex::new(Memory::new());

/// Check 2, then [`library::load_from`].
fn load() -> Loaded {
    if !cfg!(target_arch = "x86_64") {
        return Loaded::Unusable("only its 64-bit x86 version is known".into());
    }
    library::load_from(&WinShelf)
}

/// The library as found so far.
static LOADED: Mutex<Option<Loaded>> = Mutex::new(None);

/// Loaded once and kept; looked for again while it is missing, refused or failed to
/// load. A reason it isn't used goes to the log once, when it changes.
pub(super) fn loaded() -> Loaded {
    let mut slot = LOADED.lock().unwrap_or_else(|e| e.into_inner());
    if slot.as_ref().is_none_or(Loaded::again) {
        let before = slot.as_ref().and_then(Loaded::why);
        let now = load();
        if let Some(why) = now.why().filter(|w| before.as_ref() != Some(w)) {
            tracing::warn!("{why}");
        }
        *slot = Some(now);
    }
    slot.clone().unwrap_or(Loaded::Missing)
}

pub(super) fn found() -> Option<Loaded> {
    LOADED.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The first runs of this file's code: on Windows only, with no device (the lead
/// runs them on the Windows test PC: `cargo test -p candela-drivers --lib
/// usbxpress::library_win::`). Run them as a user, not as SYSTEM: the temp folder of
/// SYSTEM is one only the trusted accounts can change.
#[cfg(test)]
mod tests {
    use super::*;
    use library::{Object, Unused};
    use std::time::{Duration, Instant};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;

    fn system32() -> PathBuf {
        use windows_sys::Win32::UI::Shell::FOLDERID_System;
        known_folder(&FOLDERID_System).expect("Windows names System32")
    }

    /// A system library and its folders pass the check, through the file's handle as
    /// the loader reads it (not every other library of System32: there are thousands).
    #[test]
    fn a_system_library_in_system32_passes_the_check() {
        let file = system32().join("kernel32.dll");
        library::guarded(&WinShelf, &file).unwrap_or_else(|e| panic!("{e}"));
        let held = library::held_file(&WinShelf, &file).unwrap_or_else(|e| panic!("{e}"));
        assert!(library::same_path(&held.path().unwrap(), &file));
        library::judge(&held.rights().unwrap(), Object::Library).unwrap();
        let header = held.header().unwrap();
        assert_eq!((header.machine, header.magic), (library::X86_64, library::PE32_PLUS));
        assert_ne!(header.flags & library::IS_LIBRARY, 0);
    }

    /// A file made in the temp folder: refused, naming who can change it.
    #[test]
    fn a_file_made_in_the_temp_folder_is_refused_with_who_can_change_it() {
        let dir = std::env::temp_dir().join(format!("candela-usbxpress-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join(library::FILE);
        std::fs::write(&file, b"MZ").unwrap();
        let why = library::checked(&WinShelf, &file).err();
        let _ = std::fs::remove_dir_all(&dir);
        match why {
            Some(Unused::Refused(why)) => assert!(why.contains("can be changed by"), "{why}"),
            other => panic!("not refused: {other:?}"),
        }
    }

    /// The load by the full path, of a system library that hasn't Silicon Labs' calls:
    /// it loads, stops at the first allow-listed call it hasn't, and is let go again
    /// once its thread ends.
    #[test]
    fn a_system_library_loads_fails_on_the_first_missing_call_and_is_let_go() {
        let file = system32().join("cabinet.dll");
        let name = wide(file.as_os_str());
        // SAFETY: a NUL-terminated name; asking loads nothing.
        let loaded = || unsafe { !GetModuleHandleW(name.as_ptr()).is_null() };
        assert!(!loaded(), "cabinet.dll is loaded already: the test needs a library that isn't");
        let held = library::held_file(&WinShelf, &file).unwrap_or_else(|e| panic!("{e}"));
        let calls = WinShelf.load(&file, held.as_ref()).unwrap_or_else(|e| panic!("{e}"));
        drop(held);
        assert!(loaded());
        let Err(why) = library::Runner::start(calls, library::GUARD) else { panic!("bound") };
        assert_eq!(why, "it has no SI_GetNumDevices");
        let since = Instant::now();
        while loaded() && since.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(!loaded(), "still loaded");
    }

    /// A new folder of this test in the temp folder, by its long path as a handle
    /// gives it (a temp folder may be named in its short form).
    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("candela-usbxpress-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        usual(std::fs::canonicalize(&dir).unwrap().into_os_string())
    }

    /// The handle-based check alone, on a file made in the temp folder (the folder
    /// check refuses it before): opened, found at the path walked, and refused by who
    /// may change it as its handle tells.
    #[test]
    fn the_handle_check_alone_refuses_a_file_made_in_the_temp_folder() {
        let dir = scratch("held");
        let file = dir.join(library::FILE);
        std::fs::write(&file, b"MZ").unwrap();
        let why = library::held_file(&WinShelf, &file).err();
        let _ = std::fs::remove_dir_all(&dir);
        let why = why.expect("not refused");
        assert!(why.starts_with(&format!("{} can be changed by ", file.display())), "{why}");
    }

    /// Windows' shelf with one pretend root in place of iCUE's folders.
    struct Rooted(PathBuf);

    impl Shelf for Rooted {
        fn roots(&self) -> Vec<PathBuf> {
            vec![self.0.clone()]
        }
        fn entry(&self, path: &Path) -> Entry {
            WinShelf.entry(path)
        }
        fn children(&self, folder: &Path) -> Vec<(PathBuf, Entry)> {
            WinShelf.children(folder)
        }
        fn rights(&self, path: &Path) -> Result<Rights, String> {
            WinShelf.rights(path)
        }
        fn hold(&self, path: &Path) -> Result<Box<dyn Held>, String> {
            WinShelf.hold(path)
        }
        fn load(&self, path: &Path, held: &dyn Held) -> Result<Box<dyn Calls>, String> {
            WinShelf.load(path, held)
        }
        fn stamp(&self, path: &Path) -> Option<Stamp> {
            WinShelf.stamp(path)
        }
        fn memory(&self) -> &Mutex<Memory> {
            &MEMORY
        }
    }

    /// A junction below a pretend root, made as any user can (`mklink /J`), to a
    /// folder with a copy of the library: listed as a link, and the walk doesn't go
    /// through it. A copy in a real folder beside it is found.
    #[test]
    fn a_junction_below_a_root_is_listed_as_a_link_and_not_followed() {
        use std::os::windows::process::CommandExt;
        let dir = scratch("junction");
        let (root, behind) = (dir.join("iCUE"), dir.join("behind"));
        let (link, real) = (root.join("driver"), root.join("other"));
        for folder in [&behind, &real] {
            std::fs::create_dir_all(folder).unwrap();
            std::fs::write(folder.join(library::FILE), b"MZ").unwrap();
        }
        let made = std::process::Command::new("cmd")
            .raw_arg(format!("/C mklink /J \"{}\" \"{}\"", link.display(), behind.display()))
            .output()
            .unwrap();
        let mut listed = WinShelf.children(&root);
        listed.sort_by(|a, b| a.0.cmp(&b.0));
        let entry = WinShelf.entry(&link);
        let found = library::find(&Rooted(root.clone()));
        // The junction itself goes first, so that nothing below it is touched.
        let _ = std::fs::remove_dir(&link);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
        assert_eq!(listed, vec![(link, Entry::Link), (real.clone(), Entry::Folder)]);
        assert_eq!(entry, Entry::Link);
        assert_eq!(found, vec![real.join(library::FILE)]);
    }

    /// Corsair's older Asetek coolers are looked for on Windows, each through this
    /// library when Windows names Corsair's driver for it, or raw USB on WinUSB (their
    /// own tests go through both with stand-ins).
    #[test]
    fn the_asetek_coolers_way_in_goes_by_the_driver_windows_names() {
        use crate::asetek::{System, Way, way_in};
        assert_eq!(System::THIS, System::Windows);
        assert_eq!(way_in(System::THIS, Some(library::SERVICE)), Way::Library);
        assert_eq!(way_in(System::THIS, Some("WinUSB")), Way::RawUsb);
        assert!(matches!(way_in(System::THIS, None), Way::LeftAlone(_)));
    }
}
