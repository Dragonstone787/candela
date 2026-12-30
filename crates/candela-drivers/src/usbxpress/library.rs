//! Silicon Labs' USBXpress library, as Candela uses it on Windows (AXi 3.4.2, 3.6
//! and 3.7): the calls it may look up ([`Export`]), where the file may come from
//! and when it is taken ([`load_from`]), and the one thread that makes every call
//! ([`Runner`]). The Windows loader (`library_win.rs`) and the tests' stand-in give
//! the calls ([`Calls`]) and the PC's folders ([`Shelf`]); everything that decides
//! is here, so the tests can show it on any system.
//!
//! The checks before the library is loaded, in order:
//!
//! 1. A device is bound to Corsair's driver: Windows names [`SERVICE`] as its
//!    service (the driver asks for the library only then).
//! 2. Only the 64-bit x86 library is known (AXi 3.4.2): elsewhere it is left out.
//! 3. The file ([`FILE`]) is looked for only below iCUE's program folders
//!    ([`super::ICUE_FOLDERS`], and their copies such as `… (1)` that Windows makes
//!    for a second install) under the program-files folders as Windows names them
//!    (never from an environment variable, a setting, the current folder, the
//!    search path or FanControl's folder), at most [`DEPTH`] folders down, level by
//!    level with the `driver…` folders first, never through a link ([`find`]).
//! 4. Its folder and every folder above it can be changed only by Administrators,
//!    SYSTEM or TrustedInstaller ([`judge`]): the library carries no signature of its
//!    own, and Candela's service runs with administrator rights.
//! 5. The file is opened, shared for reading only, so nobody can change, rename or
//!    remove it while it is open; through that handle its path is compared with the
//!    one walked, who may change it is read and judged as above, and its header must
//!    say a 64-bit x86 library (machine, optional header and the library flag; a copy
//!    that isn't is skipped without being loaded). Every other file in its folder
//!    passes the same check, because Windows looks there first for what the library
//!    needs in turn ([`checked`]).
//! 6. It is loaded by its full path while the handles are open, with what it needs in
//!    turn looked for only in its own folder and System32.
//! 7. Every call of [`Export`] is there, and nothing else is looked up.
//! 8. The library's and the driver's versions are 3.x (AXi 3.4: a 4.x driver is
//!    another one, for WinUSB).
//!
//! Each copy found gets its try, in the order of the search: the first that passes
//! every check is used; when none does, every copy's reason is given. A refusal goes
//! to the log when it happens, once per copy in a run; a copy found unusable isn't
//! looked at again until its size or change time changes ([`Memory`]).

// The loader runs on Windows only; the tests run it on every system.
#![cfg_attr(not(windows), allow(dead_code))]

use super::{Chip, Pipe};
use candela_core::{DeviceError, DeviceResult};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ffi::CStr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, mpsc};
use std::time::{Duration, Instant, SystemTime};

/// The library's file (AXi 3.4.2; the description writes it with a middle dot,
/// which is no part of the name).
pub(crate) const FILE: &str = "SiUSBXp.dll";
/// The service Windows names for a device bound to Corsair's driver (AXi 3.4).
pub const SERVICE: &str = "SIUSBXP";
/// How many folders below an iCUE folder the file is looked for: the folder isn't
/// confirmed by any source (AXi 3.4.2; `driver\siusbxp` is the guess).
pub(crate) const DEPTH: usize = 3;
/// At most this many folders are opened below one iCUE folder; files are only
/// compared by name.
pub(crate) const FOLDERS_MAX: usize = 1000;
/// What a 64-bit x86 library's header says (`IMAGE_FILE_MACHINE_AMD64`).
pub(crate) const X86_64: u16 = 0x8664;
/// The optional header's magic of a 64-bit image (PE32+).
pub(crate) const PE32_PLUS: u16 = 0x020B;
/// The file header's flag of a library, not a program (`IMAGE_FILE_DLL`).
pub(crate) const IS_LIBRARY: u16 = 0x2000;
/// The room for a product string (AXi 3.4.2).
const STRING_ROOM: usize = 256;
/// Bytes one read of a power supply asks for: what FanControl reads into (AXi
/// 3.4.2). An answer that is longer comes in more reads. Each driver gives its own
/// ([`Want::room`]).
pub(crate) const READ_ROOM: usize = 16;
/// The most one read may ask for (Candela's own limit).
const READ_MAX: usize = 4096;
/// At most this many devices are looked at in one listing (Candela's own limit).
const MAX_DEVICES: u32 = 32;
/// The timeouts the device is opened with (AXi 3.4.2, FanControl's).
const OPEN_LIMIT: Duration = Duration::from_millis(200);
/// The rate the serial bridge's UART is set to (AXi 3.2).
const BAUD: u32 = 115_200;
/// How long a caller waits for one call: the longest wait Candela asks for (the
/// set-up's answer, 2 s) and 3 s more.
pub(crate) const GUARD: Duration = Duration::from_secs(5);

/// The library's calls Candela may look up: AXi 3.4.2's table without the part
/// number, which Candela doesn't need. Nothing else of the library is looked up,
/// so nothing else can be called (AXi section 11).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Export {
    Count,
    ProductString,
    Open,
    Close,
    Read,
    Write,
    Flush,
    Timeouts,
    Baud,
    LibraryVersion,
    DriverVersion,
}

impl Export {
    pub(crate) const ALL: [Export; 11] = [
        Export::Count,
        Export::ProductString,
        Export::Open,
        Export::Close,
        Export::Read,
        Export::Write,
        Export::Flush,
        Export::Timeouts,
        Export::Baud,
        Export::LibraryVersion,
        Export::DriverVersion,
    ];

    /// Its name in the library (AXi 3.4.2, without the middle dots).
    pub(crate) const fn name(self) -> &'static CStr {
        match self {
            Export::Count => c"SI_GetNumDevices",
            Export::ProductString => c"SI_GetProductString",
            Export::Open => c"SI_Open",
            Export::Close => c"SI_Close",
            Export::Read => c"SI_Read",
            Export::Write => c"SI_Write",
            Export::Flush => c"SI_FlushBuffers",
            Export::Timeouts => c"SI_SetTimeouts",
            Export::Baud => c"SI_SetBaudRate",
            Export::LibraryVersion => c"SI_GetDLLVersion",
            Export::DriverVersion => c"SI_GetDriverVersion",
        }
    }

    /// Its place in [`Export::ALL`].
    pub(crate) const fn slot(self) -> usize {
        self as usize
    }
}

/// The statuses of AXi 3.4.2 Candela tells apart.
pub(crate) mod status {
    pub const OK: u32 = 0x00;
    pub const READ_TIMED_OUT: u32 = 0x0D;
    pub const WRITE_TIMED_OUT: u32 = 0x0E;
    pub const NOT_FOUND: u32 = 0xFF;
}

/// A status in words, for the log (AXi 3.4.2's table).
fn said(code: u32) -> String {
    let what = match code {
        0x00 => "success",
        0x01 => "invalid handle",
        0x02 => "read error",
        0x03 => "receive queue not ready",
        0x04 => "write error",
        0x05 => "reset error",
        0x06 => "invalid parameter",
        0x07 => "invalid request length",
        0x08 => "device I/O failed",
        0x09 => "invalid baud rate",
        0x0A => "function not supported",
        0x0B => "global data error",
        0x0C => "system error",
        0x0D => "read timed out",
        0x0E => "write timed out",
        0x0F => "I/O pending",
        0xA0 => "nothing to cancel",
        0xFF => "device not found",
        _ => "unknown status",
    };
    format!("{what} ({code:02X})")
}

/// What a product string is asked for (AXi 3.4.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Text {
    Serial = 0,
    Link = 2,
    Vid = 3,
    Pid = 4,
}

/// The library's calls, each returning its status. A handle is pointer-sized.
pub(crate) trait Calls: Send {
    /// Looks up one allow-listed call: `false` when the library hasn't it.
    fn find(&mut self, export: Export) -> bool;
    fn count(&mut self, n: &mut u32) -> u32;
    fn product_string(&mut self, index: u32, text: Text, room: &mut [u8; STRING_ROOM]) -> u32;
    fn open(&mut self, index: u32, handle: &mut usize) -> u32;
    fn close(&mut self, handle: usize) -> u32;
    fn read(&mut self, handle: usize, buf: &mut [u8], got: &mut u32) -> u32;
    fn write(&mut self, handle: usize, data: &[u8], sent: &mut u32) -> u32;
    fn flush(&mut self, handle: usize, transmit: u8, receive: u8) -> u32;
    /// One setting for the whole process (AXi 3.4.2).
    fn timeouts(&mut self, read_ms: u32, write_ms: u32) -> u32;
    fn baud(&mut self, handle: usize, baud: u32) -> u32;
    fn library_version(&mut self, high: &mut u32, low: &mut u32) -> u32;
    fn driver_version(&mut self, high: &mut u32, low: &mut u32) -> u32;
}

// ── Where the file may come from ────────────────────────────────────────────

/// What a path is, without following a link.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Entry {
    File,
    Folder,
    /// A link or any other reparse point: never followed, never accepted.
    Link,
    Missing,
}

/// One entry of an access list, as far as the check needs it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Ace {
    /// Grants `mask` to the account or group `sid` (in its string form, S-1-…).
    Allow { sid: String, mask: u32, inherit_only: bool },
    /// Takes rights away: never a reason to refuse.
    Deny,
    /// Another kind of entry, which the check doesn't read: refused unless it is
    /// only passed on to what is made inside.
    Other { kind: u8, inherit_only: bool },
}

/// Who owns a file or folder and who may do what to it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Rights {
    pub(crate) owner: String,
    /// `None`: no access list at all, which lets everyone do everything.
    pub(crate) dacl: Option<Vec<Ace>>,
}

/// A file opened to be checked and loaded: shared for reading only, so nobody can
/// change, rename or remove it while it is open.
pub(crate) trait Held {
    /// Where the file that is open is, as Windows says.
    fn path(&self) -> Result<PathBuf, String>;
    /// Who owns it and who may do what to it, read through the handle.
    fn rights(&self) -> Result<Rights, String>;
    /// What its header says it is.
    fn header(&self) -> Result<Header, String>;
}

/// What a Windows file's headers say of it (`MZ`, then at the offset in 3Ch `PE\0\0`,
/// the file header and the optional header's magic).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Header {
    /// The machine it is for.
    pub(crate) machine: u16,
    /// The optional header's magic: [`PE32_PLUS`] for a 64-bit image.
    pub(crate) magic: u16,
    /// The file header's flags: [`IS_LIBRARY`] for a library.
    pub(crate) flags: u16,
}

/// A file's size and change time.
pub(crate) type Stamp = (u64, SystemTime);

/// What the loader remembers from one search to the next in a run of the service.
#[derive(Debug, Default)]
pub(crate) struct Memory {
    /// The copies whose refusal went to the log, once each.
    pub(crate) said: BTreeSet<PathBuf>,
    /// The copies found unusable, by their size and change time then, and why: not
    /// looked at again until one of the two changes.
    pub(crate) unusable: BTreeMap<PathBuf, (Stamp, String)>,
}

impl Memory {
    pub(crate) const fn new() -> Self {
        Self { said: BTreeSet::new(), unusable: BTreeMap::new() }
    }
}

/// The PC's folders as far as the loader looks at them, and the load itself.
pub(crate) trait Shelf {
    /// The iCUE folders to look in, in order: full paths.
    fn roots(&self) -> Vec<PathBuf>;
    /// What a path is now.
    fn entry(&self, path: &Path) -> Entry;
    /// What a folder holds (full paths), and what each is, as the listing says.
    fn children(&self, folder: &Path) -> Vec<(PathBuf, Entry)>;
    /// Who owns a folder and who may change it, by its path.
    fn rights(&self, path: &Path) -> Result<Rights, String>;
    /// Opens a file for reading, shared for reading only, without following a link.
    fn hold(&self, path: &Path) -> Result<Box<dyn Held>, String>;
    /// Loads the library by its full path while `held`, its handle, is open; nothing
    /// of it is called yet.
    fn load(&self, path: &Path, held: &dyn Held) -> Result<Box<dyn Calls>, String>;
    /// A file's size and change time, without following a link; `None` when they
    /// can't be read.
    fn stamp(&self, path: &Path) -> Option<Stamp>;
    /// What the loader remembers in this run.
    fn memory(&self) -> &Mutex<Memory>;
}

/// The accounts that may change the library and the folders above it.
const TRUSTED: [&str; 3] = [
    // Administrators, SYSTEM, TrustedInstaller.
    "S-1-5-32-544",
    "S-1-5-18",
    "S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464",
];

mod access {
    pub const DELETE: u32 = 0x0001_0000;
    pub const WRITE_DAC: u32 = 0x0004_0000;
    pub const WRITE_OWNER: u32 = 0x0008_0000;
    pub const GENERIC_ALL: u32 = 0x1000_0000;
    pub const GENERIC_WRITE: u32 = 0x4000_0000;
    /// A file's data, or a new file in a folder.
    pub const WRITE_DATA: u32 = 0x0002;
    /// Appending to a file, or a new folder in a folder.
    pub const APPEND_DATA: u32 = 0x0004;
    /// Deleting anything in a folder.
    pub const DELETE_CHILD: u32 = 0x0040;
    /// The extended attributes.
    pub const WRITE_EA: u32 = 0x0010;
    /// The attributes, such as read-only.
    pub const WRITE_ATTRIBUTES: u32 = 0x0100;
}

/// What a path on the way to the library is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Object {
    /// The file itself.
    Library,
    /// Its folder: what the library needs in turn comes from it, so a new file there
    /// counts too.
    Folder,
    /// A folder above: what lets anyone replace, rename or remove what is inside, or
    /// change who may.
    Above,
}

impl Object {
    /// The rights only the trusted accounts may have.
    fn guarded(self) -> u32 {
        use access::*;
        let above = DELETE | WRITE_DAC | WRITE_OWNER | GENERIC_ALL | DELETE_CHILD;
        let written = GENERIC_WRITE | WRITE_DATA | APPEND_DATA | WRITE_EA | WRITE_ATTRIBUTES;
        match self {
            Object::Above => above,
            Object::Folder => above | written,
            Object::Library => DELETE | WRITE_DAC | WRITE_OWNER | GENERIC_ALL | written,
        }
    }
}

/// A well-known account by name, for the log.
fn who(sid: &str) -> String {
    let name = match sid {
        "S-1-1-0" => "Everyone",
        "S-1-5-11" => "Authenticated Users",
        "S-1-5-32-545" => "Users",
        "S-1-5-4" => "Interactive users",
        _ => return sid.to_string(),
    };
    format!("{name} ({sid})")
}

/// Whether only Administrators, SYSTEM or TrustedInstaller can change `object`
/// with `rights`; otherwise who else can.
pub(crate) fn judge(rights: &Rights, object: Object) -> Result<(), String> {
    if !TRUSTED.contains(&rights.owner.as_str()) {
        return Err(format!("its owner {}", who(&rights.owner)));
    }
    let Some(entries) = &rights.dacl else {
        return Err("everyone (it has no access list)".into());
    };
    for ace in entries {
        match ace {
            Ace::Allow { sid, mask, inherit_only: false } if mask & object.guarded() != 0 => {
                if !TRUSTED.contains(&sid.as_str()) {
                    return Err(who(sid));
                }
            }
            Ace::Other { kind, inherit_only: false } => {
                return Err(format!("whoever an access entry of a kind Candela doesn't read ({kind:02X}) names"));
            }
            _ => {}
        }
    }
    Ok(())
}

/// Every copy of [`FILE`] below the iCUE folders, in the order they are looked at:
/// the folders and their copies in their order, below each level by level
/// ([`walk`]).
pub(crate) fn find(shelf: &dyn Shelf) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for root in shelf.roots().into_iter().filter(|r| r.is_absolute()) {
        for folder in with_copies(shelf, &root) {
            walk(shelf, &folder, &mut out);
        }
    }
    out
}

/// Where a folder below `root` comes in its level: each folder on the way, the
/// `driver…` ones (any case) first, then by name in any case. Not by the names'
/// bytes, where capitals come first.
fn rank(root: &Path, folder: &Path) -> Vec<(bool, String)> {
    let below = folder.strip_prefix(root).unwrap_or(folder);
    below
        .components()
        .map(|c| {
            let name = c.as_os_str().to_string_lossy().to_lowercase();
            (!name.starts_with("driver"), name)
        })
        .collect()
}

/// The copies of [`FILE`] below `root`: all of its level, then the next, down to
/// [`DEPTH`] folders below it; at each level the folders in [`rank`]'s order. At most
/// [`FOLDERS_MAX`] folders are opened; what a folder holds is only compared by name,
/// and nothing is followed through a link.
fn walk(shelf: &dyn Shelf, root: &Path, out: &mut Vec<PathBuf>) {
    let mut level = vec![root.to_path_buf()];
    let mut opened = 0;
    for depth in 0..=DEPTH {
        let mut next = Vec::new();
        for folder in level {
            if opened == FOLDERS_MAX {
                return;
            }
            opened += 1;
            let mut files = Vec::new();
            for (child, entry) in shelf.children(&folder) {
                match entry {
                    Entry::File if child.file_name().is_some_and(|n| n.eq_ignore_ascii_case(FILE)) => files.push(child),
                    Entry::Folder if depth < DEPTH => next.push(child),
                    _ => {}
                }
            }
            files.sort_by_cached_key(|f| f.to_string_lossy().to_lowercase());
            out.extend(files);
        }
        next.sort_by_cached_key(|f| rank(root, f));
        level = next;
    }
}

/// An iCUE folder and the copies Windows puts beside it for a second install
/// (`Corsair iCUE5 Software (1)`, up to three digits), as the service's list of
/// programs counts them as iCUE's: by name, in any case, in that order; folders
/// only, never a link.
fn with_copies(shelf: &dyn Shelf, root: &Path) -> Vec<PathBuf> {
    let (Some(parent), Some(name)) = (root.parent(), root.file_name().and_then(|n| n.to_str())) else {
        return Vec::new();
    };
    let name = name.to_ascii_lowercase();
    let copy = |n: &str| {
        let n = n.to_ascii_lowercase();
        n == name
            || n.strip_prefix(name.as_str())
                .and_then(|rest| rest.strip_prefix(" ("))
                .and_then(|rest| rest.strip_suffix(')'))
                .is_some_and(|d| (1..=3).contains(&d.len()) && d.bytes().all(|b| b.is_ascii_digit()))
    };
    let mut out: Vec<PathBuf> = shelf
        .children(parent)
        .into_iter()
        .filter(|(c, entry)| *entry == Entry::Folder && c.file_name().and_then(|n| n.to_str()).is_some_and(copy))
        .map(|(c, _)| c)
        .collect();
    out.sort_by_cached_key(|f| f.to_string_lossy().to_lowercase());
    out
}

/// Check 4: the file's folder and every folder above it, up to the drive, by their
/// paths.
pub(crate) fn guarded(shelf: &dyn Shelf, file: &Path) -> Result<(), String> {
    for (i, path) in file.ancestors().enumerate().skip(1) {
        if path.as_os_str().is_empty() {
            break;
        }
        let object = if i == 1 { Object::Folder } else { Object::Above };
        match shelf.entry(path) {
            Entry::Folder => {}
            Entry::Link => return Err(format!("{} is a link", path.display())),
            _ => return Err(format!("{} isn't what it was", path.display())),
        }
        let rights = shelf.rights(path).map_err(|e| format!("{}: {e}", path.display()))?;
        judge(&rights, object).map_err(|w| format!("{} can be changed by {w}", path.display()))?;
    }
    Ok(())
}

/// Two paths of one file, as Windows compares names: in any case.
pub(crate) fn same_path(a: &Path, b: &Path) -> bool {
    a.to_string_lossy().eq_ignore_ascii_case(&b.to_string_lossy())
}

/// Check 5 for one file: opened without following a link, still at the path walked
/// once open, and changeable only by the trusted accounts, read through its handle.
/// The handle, kept open.
pub(crate) fn held_file(shelf: &dyn Shelf, path: &Path) -> Result<Box<dyn Held>, String> {
    match shelf.entry(path) {
        Entry::File => {}
        Entry::Link => return Err(format!("{} is a link", path.display())),
        _ => return Err(format!("{} isn't what it was", path.display())),
    }
    let held = shelf.hold(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let at = held.path().map_err(|e| format!("{}: {e}", path.display()))?;
    if !same_path(&at, path) {
        return Err(format!("{} isn't what it was", path.display()));
    }
    let rights = held.rights().map_err(|e| format!("{}: {e}", path.display()))?;
    judge(&rights, Object::Library).map_err(|w| format!("{} can be changed by {w}", path.display()))?;
    Ok(held)
}

/// Why a copy isn't used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Unused {
    /// Somebody else can change it or what it needs: checks 4 and 5.
    Refused(String),
    /// Not for this machine, or loaded but without a call or of another version:
    /// checks 5, 7 and 8. It stays so.
    Unusable(String),
    /// Windows didn't load it.
    Failed(String),
}

/// Checks 4 and 5 for the copy at `file`: its folders by their paths, then the file
/// and every other library in its folder through their handles, which stay open
/// for the load. The library's handle comes first.
pub(crate) fn checked(shelf: &dyn Shelf, file: &Path) -> Result<Vec<Box<dyn Held>>, Unused> {
    guarded(shelf, file).map_err(Unused::Refused)?;
    let library = held_file(shelf, file).map_err(Unused::Refused)?;
    let unusable = |why: String| Err(Unused::Unusable(format!("{} {why}", file.display())));
    match library.header() {
        Ok(h) if h.machine != X86_64 => return unusable(format!("isn't a 64-bit x86 library ({:04X})", h.machine)),
        Ok(h) if h.magic != PE32_PLUS => {
            return unusable(format!("isn't a 64-bit x86 library (its optional header says {:04X})", h.magic));
        }
        Ok(h) if h.flags & IS_LIBRARY == 0 => return unusable("isn't a library: its header says a program".into()),
        Ok(_) => {}
        Err(e) => return Err(Unused::Refused(format!("{}: {e}", file.display()))),
    }
    let mut held = vec![library];
    // What it imports may be any file of its folder: every entry but folders.
    let folder = file.parent().unwrap_or(file);
    let mut others: Vec<(PathBuf, Entry)> = shelf
        .children(folder)
        .into_iter()
        .filter(|(c, _)| !same_path(c, file))
        .filter(|&(_, e)| e != Entry::Folder)
        .collect();
    others.sort_by_cached_key(|(c, _)| c.to_string_lossy().to_lowercase());
    for (other, _) in others {
        held.push(held_file(shelf, &other).map_err(Unused::Refused)?);
    }
    Ok(held)
}

/// Silicon Labs' library, as far as it was found.
#[derive(Clone)]
pub(crate) enum Loaded {
    /// Loaded and checked, with its thread.
    Ready(Arc<Runner>),
    /// No copy below iCUE's folders. Looked for again at the next search.
    Missing,
    /// Found but left alone, and why: somebody else can change it. Looked at again at
    /// the next search.
    Refused(String),
    /// Found, but a copy didn't load, and why (each copy's reason). Tried again at the
    /// next search.
    Failed(String),
    /// Every copy is for another machine, or was loaded but isn't usable: a call or
    /// the version (each copy's reason). Not tried again until Candela starts again.
    Unusable(String),
}

impl Loaded {
    /// Why it can't be used, for the user; `None` when it can.
    pub(crate) fn why(&self) -> Option<String> {
        match self {
            Loaded::Ready(_) => None,
            Loaded::Missing => Some("Silicon Labs' library isn't in iCUE's folders".into()),
            Loaded::Refused(why) | Loaded::Failed(why) | Loaded::Unusable(why) => {
                Some(format!("Silicon Labs' library isn't used: {why}"))
            }
        }
    }

    /// Whether it is looked for again at the next search.
    pub(crate) fn again(&self) -> bool {
        matches!(self, Loaded::Missing | Loaded::Refused(_) | Loaded::Failed(_))
    }
}

/// One copy: checked, loaded while its handles are held, and bound.
fn try_copy(shelf: &dyn Shelf, path: &Path) -> Result<Arc<Runner>, Unused> {
    let held = checked(shelf, path)?;
    let calls = shelf.load(path, held[0].as_ref());
    drop(held);
    let calls = calls.map_err(|why| Unused::Failed(format!("{} didn't load: {why}", path.display())))?;
    match Runner::start(calls, GUARD) {
        Ok((runner, about)) => {
            tracing::info!("Silicon Labs' library loaded from {} ({about})", path.display());
            Ok(runner)
        }
        Err(why) => Err(Unused::Unusable(format!("{}: {why}", path.display()))),
    }
}

/// Checks 3 to 8 (check 2 is the Windows loader's): every copy in the search's order
/// until one passes all and is bound; a copy that fails is noted and the next one
/// tried. A refused copy goes to the log when it is refused, once per path in a run;
/// an unusable one isn't looked at again while its size and change time stay the
/// same. When none passes: failed if one didn't load, else refused if one was
/// refused, else unusable; with every copy's reason.
pub(crate) fn load_from(shelf: &dyn Shelf) -> Loaded {
    let found = find(shelf);
    if found.is_empty() {
        return Loaded::Missing;
    }
    let mut memory = lock(shelf.memory());
    let mut unused = Vec::new();
    for path in found {
        let stamp = shelf.stamp(&path);
        if let Some((then, why)) = memory.unusable.get(&path)
            && stamp == Some(*then)
        {
            unused.push(Unused::Unusable(why.clone()));
            continue;
        }
        let tried = try_copy(shelf, &path);
        match tried {
            Ok(runner) => return Loaded::Ready(runner),
            Err(Unused::Refused(why)) => {
                if memory.said.insert(path.clone()) {
                    tracing::warn!("Silicon Labs' library at {} isn't used: {why}", path.display());
                }
                unused.push(Unused::Refused(why));
            }
            Err(Unused::Unusable(why)) => {
                if let Some(stamp) = stamp {
                    memory.unusable.insert(path.clone(), (stamp, why.clone()));
                }
                unused.push(Unused::Unusable(why));
            }
            Err(failed) => unused.push(failed),
        }
    }
    let text = |u: &Unused| match u {
        Unused::Refused(w) | Unused::Unusable(w) | Unused::Failed(w) => w.clone(),
    };
    let why = unused.iter().map(text).collect::<Vec<_>>().join("; ");
    if unused.iter().any(|u| matches!(u, Unused::Failed(_))) {
        Loaded::Failed(why)
    } else if unused.iter().any(|u| matches!(u, Unused::Refused(_))) {
        Loaded::Refused(why)
    } else {
        Loaded::Unusable(why)
    }
}

// ── The one thread ──────────────────────────────────────────────────────────

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// A call while an earlier one runs past the guard.
pub(crate) const STUCK: &str = "Silicon Labs' library is stuck in an earlier call";
/// A call on an opening whose earlier call was given up.
pub(crate) const GIVEN_UP: &str = "an earlier call to Silicon Labs' library on this device was given up";
/// The library's list changed between the search, the open and the first write.
pub(crate) const CHANGED: &str = "Silicon Labs' library changed its list while Candela opened it";
const NO_THREAD: &str = "the thread that calls Silicon Labs' library has ended";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Queued,
    Running,
    /// Its caller stopped waiting before it started: never run.
    Dropped,
}

struct Job {
    stage: Arc<Mutex<Stage>>,
    task: Box<dyn FnOnce(&mut Pool) + Send>,
}

/// The library with the one thread that makes every call into it (AXi 3.4.2).
pub(crate) struct Runner {
    jobs: mpsc::Sender<Job>,
    /// When the call the thread makes now began; `None` between calls.
    since: Arc<Mutex<Option<Instant>>>,
    guard: Duration,
    /// The id the next opening's handle gets in [`Pool`], chosen by its caller before
    /// the open is queued: an open given up can then be closed by it
    /// ([`LibPipe::open`]).
    next: AtomicU64,
}

impl Runner {
    /// Starts the thread, which then looks up the calls and checks the versions
    /// (checks 6 and 7). The versions for the log, or why it isn't used.
    pub(crate) fn start(calls: Box<dyn Calls>, guard: Duration) -> Result<(Arc<Runner>, String), String> {
        let (jobs, queue) = mpsc::channel::<Job>();
        let since = Arc::new(Mutex::new(None));
        let mut pool = Pool { calls, since: since.clone(), open: HashMap::new() };
        std::thread::Builder::new()
            .name("usbxpress-library".into())
            .spawn(move || {
                for job in queue {
                    {
                        let mut stage = lock(&job.stage);
                        if *stage != Stage::Queued {
                            continue;
                        }
                        *stage = Stage::Running;
                    }
                    let task = job.task;
                    if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| task(&mut pool))).is_err() {
                        tracing::error!("a request to Silicon Labs' library failed inside Candela");
                        *lock(&pool.since) = None;
                    }
                }
            })
            .map_err(|e| format!("cannot start the thread that calls it: {e}"))?;
        let runner = Arc::new(Runner { jobs, since, guard, next: AtomicU64::new(1) });
        match runner.run(Pool::bind) {
            Ok(Ok(about)) => Ok((runner, about)),
            Ok(Err(why)) => Err(why),
            Err(e) => Err(e.to_string()),
        }
    }

    /// Runs `task` on the thread and waits for it: while it waits its turn, at most
    /// the guard; once it runs, until one of its calls has run past the guard.
    pub(crate) fn run<R: Send + 'static>(&self, task: impl FnOnce(&mut Pool) -> R + Send + 'static) -> DeviceResult<R> {
        if lock(&self.since).is_some_and(|t| t.elapsed() >= self.guard) {
            return Err(DeviceError::Io(STUCK.into()));
        }
        let (tx, rx) = mpsc::channel();
        let stage = Arc::new(Mutex::new(Stage::Queued));
        let task = Box::new(move |pool: &mut Pool| {
            let _ = tx.send(task(pool));
        });
        self.jobs.send(Job { stage: stage.clone(), task }).map_err(|_| DeviceError::Io(NO_THREAD.into()))?;
        let mut wait = self.guard;
        loop {
            match rx.recv_timeout(wait) {
                Ok(result) => return Ok(result),
                Err(mpsc::RecvTimeoutError::Disconnected) => return Err(DeviceError::Io(NO_THREAD.into())),
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    {
                        let mut s = lock(&stage);
                        if *s == Stage::Queued {
                            *s = Stage::Dropped;
                            return Err(DeviceError::Io(STUCK.into()));
                        }
                    }
                    wait = match *lock(&self.since) {
                        Some(t) => {
                            let left = self.guard.saturating_sub(t.elapsed());
                            if left.is_zero() {
                                return Err(DeviceError::Io(STUCK.into()));
                            }
                            left
                        }
                        None => self.guard,
                    };
                }
            }
        }
    }

    /// Sends `task` without waiting for it (a device let go).
    fn post(&self, task: impl FnOnce(&mut Pool) + Send + 'static) {
        let job = Job { stage: Arc::new(Mutex::new(Stage::Queued)), task: Box::new(task) };
        let _ = self.jobs.send(job);
    }
}

/// The device a driver wants opened through the library.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Want {
    pub(crate) vid: u16,
    pub(crate) pid: u16,
    /// Windows' instance id of the USB device (`USB\VID_…&PID_…\…`).
    pub(crate) instance: String,
    pub(crate) serial: Option<String>,
    /// No other device on USB has its ids and serial number.
    pub(crate) alone: bool,
    pub(crate) chip: Chip,
    /// Bytes one read asks the library for, the driver's own: [`READ_ROOM`] for the
    /// AXi, an Asetek cooler's longest answer for it (`asetek.md` 3.1).
    pub(crate) room: usize,
}

/// One device in the library's list.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Listed {
    index: u32,
    vid: Option<u16>,
    pid: Option<u16>,
    link: Option<String>,
    serial: Option<String>,
}

/// Whether the library's path of a device (product string 2, `\\?\usb#vid_…#…#{…}`)
/// is the USB device Windows lists with `instance` (`USB\VID_…\…`).
pub(crate) fn same_device(link: &str, instance: &str) -> bool {
    let link = link.trim_start_matches(r"\\?\").trim_start_matches(r"\\.\");
    let link = match link.rfind("#{") {
        Some(at) => &link[..at],
        None => link,
    };
    !link.is_empty() && link.replace('#', r"\").eq_ignore_ascii_case(instance)
}

/// What the thread keeps: the library and the handles it gave, by the ids their
/// callers chose.
pub(crate) struct Pool {
    calls: Box<dyn Calls>,
    since: Arc<Mutex<Option<Instant>>>,
    open: HashMap<u64, usize>,
}

impl Pool {
    fn timed<R>(&mut self, call: impl FnOnce(&mut dyn Calls) -> R) -> R {
        *lock(&self.since) = Some(Instant::now());
        let r = call(self.calls.as_mut());
        *lock(&self.since) = None;
        r
    }

    /// Checks 6 and 7.
    fn bind(&mut self) -> Result<String, String> {
        for export in Export::ALL {
            if !self.calls.find(export) {
                return Err(format!("it has no {}", export.name().to_string_lossy()));
            }
        }
        let version = |pool: &mut Pool, driver: bool| {
            let (mut high, mut low) = (0, 0);
            let code = pool.timed(|c| if driver { c.driver_version(&mut high, &mut low) } else { c.library_version(&mut high, &mut low) });
            (code == status::OK).then_some([high >> 16, high & 0xFFFF, low >> 16, low & 0xFFFF])
        };
        let shown = |v: [u32; 4]| v.map(|n| n.to_string()).join(".");
        let library = version(self, false).ok_or("it doesn't say its version")?;
        if library[0] != 3 {
            return Err(format!("its version {} isn't 3.x, the one Corsair's driver comes with", shown(library)));
        }
        let driver = version(self, true).ok_or("it doesn't say the driver's version")?;
        if driver[0] != 3 {
            return Err(format!("the driver's version {} isn't 3.x, the one this library is for", shown(driver)));
        }
        Ok(format!("library {}, driver {}", shown(library), shown(driver)))
    }

    fn text(&mut self, index: u32, text: Text) -> Option<String> {
        let mut room = [0u8; STRING_ROOM];
        if self.timed(|c| c.product_string(index, text, &mut room)) != status::OK {
            return None;
        }
        let end = room.iter().position(|&b| b == 0).unwrap_or(room.len());
        let s = String::from_utf8_lossy(&room[..end]).trim().to_string();
        (!s.is_empty()).then_some(s)
    }

    fn listed(&mut self) -> Result<Vec<Listed>, String> {
        let mut n = 0;
        let code = self.timed(|c| c.count(&mut n));
        if code != status::OK {
            return Err(format!("it didn't count its devices: {}", said(code)));
        }
        let hex = |s: Option<String>| s.and_then(|s| u16::from_str_radix(&s, 16).ok());
        Ok((0..n.min(MAX_DEVICES))
            .map(|index| Listed {
                index,
                vid: hex(self.text(index, Text::Vid)),
                pid: hex(self.text(index, Text::Pid)),
                link: self.text(index, Text::Link),
                serial: self.text(index, Text::Serial),
            })
            .collect())
    }

    /// The device in the library's list: by its path, or where no path fits, by ids
    /// and serial number where only one listed device has them and no other device on
    /// USB has them either. A device without a serial number is never taken by it.
    fn pick(listed: &[Listed], want: &Want) -> Option<Listed> {
        let ours = |l: &&Listed| l.vid == Some(want.vid) && l.pid == Some(want.pid);
        let by_link = listed.iter().filter(ours).find(|l| l.link.as_deref().is_some_and(|p| same_device(p, &want.instance)));
        let by_serial = || {
            let alike: Vec<&Listed> =
                listed.iter().filter(ours).filter(|l| want.serial.is_some() && l.serial == want.serial).collect();
            (want.alone && alike.len() == 1).then(|| alike[0])
        };
        by_link.or_else(by_serial).cloned()
    }

    /// AXi section 7, way 2: the device found in the library's list ([`Pool::pick`]),
    /// then counted and read again right before it is opened by index, which must
    /// find the same device with the same ids, serial number and path at the same
    /// index; both timeouts set, both buffers emptied, and the baud rate for the
    /// serial bridge. The handle is kept under `id`, its caller's choice.
    fn open_device(&mut self, want: &Want, id: u64) -> Result<(), String> {
        let Some(entry) = Self::pick(&self.listed()?, want) else {
            return Err("Silicon Labs' library doesn't list it".into());
        };
        let before = self.listed()?;
        if Self::pick(&before, want).as_ref() != Some(&entry) {
            return Err(CHANGED.into());
        }
        let index = entry.index;
        let mut handle = 0usize;
        let code = self.timed(|c| c.open(index, &mut handle));
        if code != status::OK {
            return Err(format!("its driver didn't open it ({}): another program may have it", said(code)));
        }
        // Listed once more before anything reaches the opened device: a device
        // plugged in or out in the moment of the open moves the indexes. None of the
        // library's calls Candela uses tells which device a handle has.
        match self.listed() {
            Ok(after) if after.len() == before.len() && usize::try_from(index).ok().and_then(|i| after.get(i)) == Some(&entry) => {}
            other => {
                self.timed(|c| c.close(handle));
                return Err(other.err().unwrap_or_else(|| CHANGED.into()));
            }
        }
        let limit = millis(OPEN_LIMIT);
        let set_up = self.timed(|c| [c.timeouts(limit, limit), c.flush(handle, 1, 1)]);
        if let Some(&code) = set_up.iter().find(|&&c| c != status::OK) {
            self.timed(|c| c.close(handle));
            return Err(format!("its driver didn't set it up ({})", said(code)));
        }
        if want.chip.takes_a_baud_rate() {
            let code = self.timed(|c| c.baud(handle, BAUD));
            if code != status::OK {
                tracing::debug!("Silicon Labs' library didn't set the baud rate: {}", said(code));
            }
        }
        self.open.insert(id, handle);
        Ok(())
    }

    fn handle(&self, id: u64) -> DeviceResult<usize> {
        self.open.get(&id).copied().ok_or(DeviceError::Disconnected)
    }

    fn write(&mut self, id: u64, data: &[u8], limit: Duration) -> DeviceResult<()> {
        let handle = self.handle(id)?;
        let ms = millis(limit);
        let mut sent = 0;
        let code = self.timed(|c| match c.timeouts(ms, ms) {
            status::OK => c.write(handle, data, &mut sent),
            other => other,
        });
        match code {
            status::OK if usize::try_from(sent).is_ok_and(|n| n == data.len()) => Ok(()),
            status::OK => Err(DeviceError::Io(format!("only {sent} of {} bytes went out", data.len()))),
            code => Err(failure(code)),
        }
    }

    fn read(&mut self, id: u64, want: usize, limit: Duration) -> DeviceResult<Vec<u8>> {
        let handle = self.handle(id)?;
        let ms = millis(limit);
        let mut room = vec![0u8; want.clamp(1, READ_MAX)];
        let mut got = 0;
        let code = self.timed(|c| match c.timeouts(ms, ms) {
            status::OK => c.read(handle, &mut room, &mut got),
            other => other,
        });
        match code {
            status::OK | status::READ_TIMED_OUT => {
                room.truncate(usize::try_from(got).unwrap_or(0).min(room.len()));
                Ok(room)
            }
            code => Err(failure(code)),
        }
    }

    fn flush(&mut self, id: u64, transmit: u8, receive: u8) -> DeviceResult<()> {
        let handle = self.handle(id)?;
        match self.timed(|c| c.flush(handle, transmit, receive)) {
            status::OK => Ok(()),
            code => Err(failure(code)),
        }
    }

    /// With the library's own close (AXi 3.4.2), once.
    fn close(&mut self, id: u64) {
        if let Some(handle) = self.open.remove(&id) {
            let code = self.timed(|c| c.close(handle));
            if code != status::OK {
                tracing::debug!("Silicon Labs' library didn't close a device: {}", said(code));
            }
        }
    }
}

fn millis(d: Duration) -> u32 {
    u32::try_from(d.as_millis()).unwrap_or(u32::MAX).max(1)
}

fn failure(code: u32) -> DeviceError {
    match code {
        status::READ_TIMED_OUT | status::WRITE_TIMED_OUT => DeviceError::Timeout,
        status::NOT_FOUND => DeviceError::Disconnected,
        code => DeviceError::Io(format!("Silicon Labs' library: {}", said(code))),
    }
}

/// A device through the library: every call goes to the library's thread.
pub(crate) struct LibPipe {
    runner: Arc<Runner>,
    id: u64,
    /// Bytes one read asks for at most ([`Want::room`]).
    room: usize,
    /// A read ended without its answer: what comes late is dropped before the next
    /// message.
    stale: bool,
    /// The caller stopped waiting for a call that may still run, and its answer may
    /// still come: no later exchange uses this opening, which is closed once that
    /// call is over. Its owner opens the device again, from the start of the
    /// opening order (AXi section 7).
    given_up: bool,
}

impl LibPipe {
    /// AXi section 7, way 2: the device found and opened ([`Pool::open_device`]). An
    /// open given up (the library stuck in it, or in an earlier call) may still run
    /// and succeed: a close of its id is queued behind it, so its handle never stays
    /// open with nobody to close it.
    pub(crate) fn open(runner: &Arc<Runner>, want: Want) -> Result<Self, String> {
        let room = want.room;
        let id = runner.next.fetch_add(1, Ordering::Relaxed);
        match runner.run(move |pool| pool.open_device(&want, id)) {
            Ok(Ok(())) => Ok(Self { runner: runner.clone(), id, room, stale: false, given_up: false }),
            Ok(Err(why)) => Err(why),
            Err(e) => {
                runner.post(move |pool| pool.close(id));
                Err(e.to_string())
            }
        }
    }

    /// Runs `task` with the device's handle id on the library's thread. After a call
    /// that was given up, nothing more: [`GIVEN_UP`].
    fn call<R: Send + 'static>(&mut self, task: impl FnOnce(&mut Pool, u64) -> R + Send + 'static) -> DeviceResult<R> {
        if self.given_up {
            return Err(DeviceError::Io(GIVEN_UP.into()));
        }
        let id = self.id;
        let got = self.runner.run(move |pool| task(pool, id));
        if got.is_err() {
            // One close, queued behind the call that is stuck, and no other.
            self.given_up = true;
            self.runner.post(move |pool| pool.close(id));
        }
        got
    }
}

impl Pipe for LibPipe {
    fn write(&mut self, bytes: &[u8], limit: Duration) -> DeviceResult<()> {
        let data = bytes.to_vec();
        self.call(move |pool, id| pool.write(id, &data, limit))?
    }

    fn read(&mut self, buf: &mut [u8], limit: Duration) -> DeviceResult<usize> {
        let want = buf.len().min(self.room);
        let got = match self.call(move |pool, id| pool.read(id, want, limit)) {
            Ok(Ok(got)) => got,
            Ok(Err(e)) | Err(e) => {
                self.stale = true;
                return Err(e);
            }
        };
        self.stale = got.is_empty();
        buf[..got.len()].copy_from_slice(&got);
        Ok(got.len())
    }

    fn discard(&mut self) -> DeviceResult<()> {
        if !self.stale && !self.given_up {
            return Ok(());
        }
        self.call(move |pool, id| pool.flush(id, 0, 1))??;
        self.stale = false;
        Ok(())
    }

    fn empty(&mut self) -> DeviceResult<()> {
        self.call(move |pool, id| pool.flush(id, 1, 1))?
    }
}

impl Drop for LibPipe {
    fn drop(&mut self) {
        if !self.given_up {
            let id = self.id;
            self.runner.post(move |pool| pool.close(id));
        }
    }
}

/// The library for this process: loaded once and kept, looked for again at each
/// search while it is missing, refused or failed to load ([`Loaded::again`]).
#[cfg(windows)]
pub(crate) fn loaded() -> Loaded {
    super::library_win::loaded()
}

/// Elsewhere there is no library to load.
#[cfg(not(windows))]
pub(crate) fn loaded() -> Loaded {
    Loaded::Missing
}

/// The library as the last search found it, without looking (for the System page):
/// `None` when it wasn't looked for yet.
#[cfg(windows)]
pub(crate) fn found() -> Option<Loaded> {
    super::library_win::found()
}
