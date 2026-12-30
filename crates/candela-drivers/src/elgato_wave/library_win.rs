//! Elgato's driver library, loaded on Windows (description
//! `docs/protocols/elgato-wave-windows.md`, "Windows" below, sections 3.2, 3.3,
//! 4 and 7.1), and the USB devices Windows lists with Elgato's vendor id.
//!
//! - The library is loaded only while a first-generation Wave is on USB, and
//!   only from Elgato's driver folder under the 64-bit Program Files folder as
//!   Windows names it, by its full path, with what it needs in turn looked for
//!   only in its own folder and System32 (never the current folder or `PATH`). If
//!   the file isn't there, Elgato's driver isn't installed: the devices say so,
//!   and the file is looked for again at the next scan.
//! - Its functions are looked up in one place only, [`WinLibrary::find`], by an
//!   allow-listed name ([`Export`]); nothing else of the library can be called.
//! - Nothing is installed, copied, registered, repaired or updated; the registry
//!   isn't touched; Elgato's other libraries (its streaming driver's, its
//!   firmware updater's) are never loaded. The library stays loaded until the
//!   service ends (Windows section 7.6).

use std::ffi::{CStr, OsStr, OsString, c_char};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::PathBuf;
use std::sync::Mutex;

use nusb::MaybeFuture;
use windows_sys::Win32::Foundation::{FreeLibrary, HMODULE};
use windows_sys::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};

use super::library::{self, Call, Export, Library, RECORD_LEN, status};
use super::library_link::{self, Driver, GUARD, Loaded, UsbDevice};
use super::models::VID;
use super::{DRIVER, Detected, Timing, usb_path};

type RawProc = unsafe extern "system" fn() -> isize;
/// The list's refresh, the device count and the version word: no arguments, 32
/// bits back.
type NoArgsFn = unsafe extern "system" fn() -> u32;
type OpenFn = unsafe extern "system" fn(u32, *mut u64) -> u32;
// Handles go out as 64 bits with the upper half zero, which is right whether the
// library takes a 32-bit number or a pointer-sized slot; the 8-bit arguments go
// out as 32 bits (Windows sections 3.3 and 4.1).
type RecordFn = unsafe extern "system" fn(u64, *mut u8) -> u32;
type GetFn = unsafe extern "system" fn(u64, u32, u32, u32, u32, *mut u8, u32, *mut u32, u32) -> u32;
type SetFn = unsafe extern "system" fn(u64, u32, u32, u32, u32, *const u8, u32, *mut u32, u32) -> u32;
type CloseFn = unsafe extern "system" fn(u64) -> u32;
type CheckFn = unsafe extern "system" fn(u32, u32) -> u32;
type TextFn = unsafe extern "system" fn(u32) -> *const c_char;
type InstanceFn = unsafe extern "system" fn(u64, *mut u16, u32) -> u32;
type InfoFn = unsafe extern "system" fn(*mut u32) -> u32;

/// Room for a record: more than its 1040 bytes, should a newer library fill more
/// (Windows section 4.2 asks for at least 1040).
const RECORD_ROOM: usize = 4096;
/// Room for the instance id, in UTF-16 characters (Windows section 4.5).
const INSTANCE_ROOM: u32 = 1024;
/// Room for the driver information: more than its six numbers (Windows section 4.3).
const INFO_ROOM: usize = 64;

/// The library, loaded, with the allow-listed functions it has.
struct WinLibrary {
    module: HMODULE,
    found: [Option<RawProc>; Export::ALL.len()],
}

// SAFETY: the module handle and the functions' addresses are plain values, and
// the link calls the library from its one thread only.
unsafe impl Send for WinLibrary {}

impl Drop for WinLibrary {
    fn drop(&mut self) {
        // SAFETY: loaded by `load`, freed once, after its last call.
        unsafe { FreeLibrary(self.module) };
    }
}

impl WinLibrary {
    fn function(&self, export: Export) -> Option<RawProc> {
        self.found[export.slot()]
    }
}

impl Library for WinLibrary {
    /// The only lookup of the library's functions: by an allow-listed name.
    fn find(&mut self, export: Export) -> bool {
        // SAFETY: the module is loaded and the name is NUL-terminated.
        let address = unsafe { GetProcAddress(self.module, export.name().as_ptr().cast()) };
        self.found[export.slot()] = address;
        address.is_some()
    }

    fn refresh(&mut self) -> u32 {
        let Some(f) = self.function(Export::Refresh) else { return status::NOT_SUPPORTED };
        // SAFETY: takes nothing and returns a status (Windows section 7.2).
        unsafe { std::mem::transmute::<RawProc, NoArgsFn>(f)() }
    }

    fn count(&mut self) -> u32 {
        let Some(f) = self.function(Export::Count) else { return 0 };
        // SAFETY: takes nothing and returns the number of devices (Windows section 7.2).
        unsafe { std::mem::transmute::<RawProc, NoArgsFn>(f)() }
    }

    fn open(&mut self, index: u32, slot: &mut u64) -> u32 {
        let Some(f) = self.function(Export::Open) else { return status::NOT_SUPPORTED };
        // SAFETY: an index of the list, and an 8-byte slot for the handle that
        // outlives the call (Windows section 3.3).
        unsafe { std::mem::transmute::<RawProc, OpenFn>(f)(index, slot) }
    }

    fn record(&mut self, handle: u32, record: &mut [u8; RECORD_LEN]) -> u32 {
        let Some(f) = self.function(Export::Record) else { return status::NOT_SUPPORTED };
        let mut room = vec![0u8; RECORD_ROOM];
        // SAFETY: a handle from the open call, and a zeroed buffer larger than the
        // record (Windows section 4.2).
        let code = unsafe { std::mem::transmute::<RawProc, RecordFn>(f)(u64::from(handle), room.as_mut_ptr()) };
        record.copy_from_slice(&room[..RECORD_LEN]);
        code
    }

    fn get(&mut self, handle: u32, call: &Call, data: &mut [u8], moved: &mut u32) -> u32 {
        let Some(f) = self.function(Export::Get) else { return status::NOT_SUPPORTED };
        if usize::try_from(call.length).is_ok_and(|n| n > data.len()) {
            return status::BAD_LENGTH;
        }
        let (entity, request, selector, channel) =
            (u32::from(call.entity), u32::from(call.request), u32::from(call.selector), u32::from(call.channel));
        // SAFETY: the arguments of Windows section 4.1; `data` holds at least
        // `length` bytes and `moved` a number, both for the whole call (the calls
        // are synchronous, Windows section 3.3).
        unsafe {
            std::mem::transmute::<RawProc, GetFn>(f)(
                u64::from(handle),
                entity,
                request,
                selector,
                channel,
                data.as_mut_ptr(),
                call.length,
                moved,
                call.timeout,
            )
        }
    }

    fn set(&mut self, handle: u32, call: &Call, data: &[u8], moved: &mut u32) -> u32 {
        let Some(f) = self.function(Export::Set) else { return status::NOT_SUPPORTED };
        if usize::try_from(call.length).is_ok_and(|n| n > data.len()) {
            return status::BAD_LENGTH;
        }
        let (entity, request, selector, channel) =
            (u32::from(call.entity), u32::from(call.request), u32::from(call.selector), u32::from(call.channel));
        // SAFETY: as for the get; the library reads `length` bytes of `data`.
        unsafe {
            std::mem::transmute::<RawProc, SetFn>(f)(
                u64::from(handle),
                entity,
                request,
                selector,
                channel,
                data.as_ptr(),
                call.length,
                moved,
                call.timeout,
            )
        }
    }

    fn close(&mut self, handle: u32) -> u32 {
        let Some(f) = self.function(Export::Close) else { return status::NOT_SUPPORTED };
        // SAFETY: a handle from the open call, closed once (Windows section 3.3).
        unsafe { std::mem::transmute::<RawProc, CloseFn>(f)(u64::from(handle)) }
    }

    fn api_version(&mut self) -> Option<u32> {
        let f = self.function(Export::ApiVersion)?;
        // SAFETY: takes nothing and returns the version word (Windows section 4.4).
        Some(unsafe { std::mem::transmute::<RawProc, NoArgsFn>(f)() })
    }

    fn check_api_version(&mut self, major: u32, minor: u32) -> Option<u32> {
        let f = self.function(Export::CheckApiVersion)?;
        // SAFETY: two 32-bit numbers in, a truth value back (Windows section 4.4).
        Some(unsafe { std::mem::transmute::<RawProc, CheckFn>(f)(major, minor) })
    }

    fn status_text(&mut self, code: u32) -> Option<String> {
        let f = self.function(Export::StatusText)?;
        // SAFETY: a status in, a fixed NUL-terminated text of the library's back,
        // read here and never freed (Windows section 5).
        let text = unsafe { std::mem::transmute::<RawProc, TextFn>(f)(code) };
        if text.is_null() {
            return None;
        }
        // SAFETY: as above.
        Some(unsafe { CStr::from_ptr(text) }.to_string_lossy().into_owned())
    }

    fn instance_id(&mut self, handle: u32) -> Option<String> {
        let f = self.function(Export::InstanceId)?;
        let mut room = vec![0u16; INSTANCE_ROOM as usize + 1];
        // SAFETY: a handle from the open call and a zeroed buffer of the size given
        // in characters, one more for the end (Windows section 4.5).
        let code = unsafe {
            std::mem::transmute::<RawProc, InstanceFn>(f)(u64::from(handle), room.as_mut_ptr(), INSTANCE_ROOM)
        };
        if code != status::OK {
            return None;
        }
        let end = room.iter().position(|&c| c == 0).unwrap_or(room.len());
        Some(String::from_utf16_lossy(&room[..end]))
    }

    fn driver_info(&mut self) -> Option<[u32; 6]> {
        let f = self.function(Export::DriverInfo)?;
        let mut room = [0u32; INFO_ROOM];
        // SAFETY: a zeroed buffer larger than the six numbers (Windows section 4.3).
        let code = unsafe { std::mem::transmute::<RawProc, InfoFn>(f)(room.as_mut_ptr()) };
        (code == status::OK).then(|| [room[0], room[1], room[2], room[3], room[4], room[5]])
    }
}

fn wide(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain(Some(0)).collect()
}

/// The 64-bit Program Files folder as Windows names it (`FOLDERID_ProgramFiles`;
/// Candela is a 64-bit program). Never from an environment variable such as
/// `%ProgramFiles%`: any program can set those for Candela's process, and a
/// library found there would run with Candela's rights.
fn program_files() -> Option<PathBuf> {
    use windows_sys::Win32::System::Com::CoTaskMemFree;
    use windows_sys::Win32::UI::Shell::{FOLDERID_ProgramFiles, SHGetKnownFolderPath};
    let mut raw: windows_sys::core::PWSTR = std::ptr::null_mut();
    // SAFETY: the folder id and the out pointer are valid; the string Windows
    // returns is read up to its NUL and freed with CoTaskMemFree, as it must be
    // whether the call succeeded or not.
    unsafe {
        let hr = SHGetKnownFolderPath(&FOLDERID_ProgramFiles, 0, std::ptr::null_mut(), &mut raw);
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

/// The library's full path (Windows section 3.2).
fn library_path() -> Option<PathBuf> {
    let mut path = program_files()?;
    path.extend(library::FOLDER);
    path.push(library::FILE);
    Some(path)
}

/// Windows section 7.1: the library by its full path if the file is there, its
/// allow-listed functions and its version, checked on its own thread.
fn load() -> Loaded {
    if !cfg!(target_arch = "x86_64") {
        // Only the 64-bit x86 library is known (Windows section 3.2, question 5).
        return Loaded::Unusable("only its 64-bit x86 version is known, so Windows on Arm is left out".into());
    }
    let Some(path) = library_path().filter(|p| p.is_absolute() && p.is_file()) else {
        return Loaded::Missing;
    };
    let name = wide(path.as_os_str());
    // What it needs in turn only from its own folder and System32.
    let flags = LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32;
    // SAFETY: `name` is a NUL-terminated absolute path.
    let module = unsafe { LoadLibraryExW(name.as_ptr(), std::ptr::null_mut(), flags) };
    if module.is_null() {
        let error = std::io::Error::last_os_error();
        tracing::warn!("{DRIVER}: cannot load {}: {error}", path.display());
        return Loaded::Failed(error.to_string());
    }
    let lib = WinLibrary { module, found: [None; Export::ALL.len()] };
    match Driver::start(Box::new(lib), GUARD) {
        Ok((driver, about)) => {
            tracing::info!("{DRIVER}: Elgato's driver library loaded from {} ({about})", path.display());
            Loaded::Ready(driver)
        }
        Err(why) => {
            tracing::warn!("{DRIVER}: Elgato's driver library at {} isn't used: {why}", path.display());
            Loaded::Unusable(why)
        }
    }
}

/// The library as found so far: loaded once and kept; looked for again at each
/// scan while it is missing or failed to load (Windows section 7.1 steps 1 and 2).
static LOADED: Mutex<Option<Loaded>> = Mutex::new(None);

fn loaded() -> Loaded {
    let mut slot = LOADED.lock().unwrap_or_else(|e| e.into_inner());
    if matches!(*slot, None | Some(Loaded::Missing | Loaded::Failed(_))) {
        *slot = Some(load());
    }
    slot.clone().unwrap_or(Loaded::Missing)
}

/// The USB devices with Elgato's vendor id, as Windows lists them (nothing is
/// opened).
fn usb_devices() -> Vec<UsbDevice> {
    let list = match nusb::list_devices().wait() {
        Ok(list) => list,
        Err(e) => {
            tracing::debug!("{DRIVER}: listing USB devices: {e}");
            return Vec::new();
        }
    };
    list.filter(|d| d.vendor_id() == VID)
        .map(|d| {
            let ports: Vec<String> = d.port_chain().iter().map(u8::to_string).collect();
            UsbDevice {
                pid: d.product_id(),
                serial: d.serial_number().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string),
                path: usb_path(&d),
                place: format!("{}-{}", d.bus_id(), ports.join(".")),
                address: (d.bus_id().to_string(), d.device_address()),
            }
        })
        .collect()
}

/// Names of the Wave devices Candela reaches on Windows that are on USB.
pub fn present() -> Vec<String> {
    usb_devices()
        .into_iter()
        .filter(|u| u.path.is_some())
        .filter_map(|u| super::models::opened(VID, u.pid))
        .map(|m| format!("Elgato {}", m.name()))
        .collect()
}

pub fn detect(wanted: &dyn Fn(&str, (u16, u16)) -> bool) -> Detected {
    library_link::detect(&usb_devices(), &loaded, wanted, Timing::REAL)
}
