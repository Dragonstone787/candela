//! The AMD chipset SMBus on Windows, through PawnIO (<https://pawnio.eu>).
//!
//! PawnIO is a signed kernel driver that runs small signed modules; the
//! `SmbusPIIX4` module drives the SMBus controller of AMD FCH chipsets
//! (PCI 1022:790B, X870E included). Candela loads `PawnIOLib.dll` from the PawnIO
//! installation at runtime and talks to the module through these functions
//! (names and layouts from the module's documented ioctls):
//!
//! - `ioctl_smbus_xfer`: in `[address, read(1)/write(0), command, protocol,
//!   data...]` (9 cells; block data byte-packed little-endian from cell 4, length
//!   first), out 5 cells (a byte or word in cell 0, a block byte-packed).
//!   Protocols: 1 byte, 2 byte data, 3 word data, 5 block data.
//! - `ioctl_piix4_port_sel`: in `[port]`, out `[previous port]`. The port selector
//!   is shared hardware state, so it is set (and restored) inside the global SMBus
//!   mutex with every transaction. The module takes no lock itself: the program
//!   holds the mutex ([`crate::sysmutex`]).
//! - `ioctl_identity`: out `[type, I/O base, PCI ids]`.
//! - `ioctl_set_sleep_mode`: in `[mode]`, how the module waits for the bus.
//!
//! PawnIO needs administrator rights.
//!
//! # The shared loader
//!
//! The part that has nothing to do with the SMBus is public so other crates can
//! use other PawnIO modules the same way: [`PawnIoExec`] (running a module's
//! functions), [`OpenError`] (why a module could not be opened) and, on Windows,
//! `open_module` (loading `PawnIOLib.dll` and a module blob), `exe_dir` and
//! `is_elevated`. candela-sensors reads CPU temperatures with it through the
//! `AMDFamily17` and `IntelMSR` modules, [`crate::nvidia_temps`] NVIDIA cards through
//! `Nvidia`.

use crate::bus::{Bus, Op, Reply, SMBUS_BLOCK_MAX, abandoned_error};
use crate::pci::PciIds;
use crate::sysmutex::{LOCK_TIMEOUT, SystemMutex, with_lock_noting};
use candela_core::{DeviceError, DeviceResult};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::time::Duration;

/// File name of the module blob in the PawnIO.Modules releases.
pub const MODULE_FILE: &str = "SmbusPIIX4.bin";
pub const FN_XFER: &str = "ioctl_smbus_xfer";
pub const FN_PORT_SELECT: &str = "ioctl_piix4_port_sel";
pub const FN_IDENTITY: &str = "ioctl_identity";
pub const FN_SLEEP_MODE: &str = "ioctl_set_sleep_mode";
/// The FCH SMBus port the DIMMs are on.
pub const RAM_PORT: u64 = 0;
/// Cells passed to and returned by `ioctl_smbus_xfer` (as OpenRGB does).
pub const XFER_IN: usize = 9;
pub const XFER_OUT: usize = 5;

const READ: u64 = 1;
const WRITE: u64 = 0;
const PROTO_BYTE: u64 = 1;
const PROTO_BYTE_DATA: u64 = 2;
const PROTO_WORD_DATA: u64 = 3;
const PROTO_BLOCK_DATA: u64 = 5;

/// HRESULT for an access-denied error (not running as administrator).
pub const E_ACCESSDENIED: u32 = 0x8007_0005;
/// HRESULT the module returns when its chipset is not present.
pub const E_NOT_SUPPORTED: u32 = 0x8007_0032;
/// HRESULT for a timed-out transaction (`STATUS_IO_TIMEOUT`).
const E_SEM_TIMEOUT: u32 = 0x8007_0079;

/// Set while Candela must stay off PawnIO: an auto-profile rule pauses SMBus devices
/// for a game with anti-cheat. The readers of sensors look at it before every read and
/// close what they have open (`candela_sensors::pause_kernel_access`).
pub static KERNEL_PAUSED: AtomicBool = AtomicBool::new(false);

/// How many PawnIO handles this process holds now.
static OPEN_HANDLES: AtomicUsize = AtomicUsize::new(0);

/// How many PawnIO handles Candela holds now: PawnIO's setup waits for none.
pub fn open_handles() -> usize {
    OPEN_HANDLES.load(Ordering::SeqCst)
}

/// One open PawnIO handle, counted in [`open_handles`] while it lives.
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
struct Counted;

#[cfg_attr(not(any(windows, test)), allow(dead_code))]
impl Counted {
    fn new() -> Self {
        OPEN_HANDLES.fetch_add(1, Ordering::SeqCst);
        Counted
    }
}

impl Drop for Counted {
    fn drop(&mut self) {
        OPEN_HANDLES.fetch_sub(1, Ordering::SeqCst);
    }
}

/// How the PawnIO module waits for a transaction to finish.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SleepMode {
    /// Spin for the whole transfer: fastest, uses a CPU core while it lasts.
    AlwaysBusy,
    /// Sleep for the expected transfer time, then spin briefly. Low CPU use; each
    /// transaction takes at least one Windows timer tick.
    #[default]
    ShortBusy,
    /// Sleep for every wait (OpenRGB's default): least CPU, slowest.
    AlwaysSleep,
}

impl SleepMode {
    pub fn code(self) -> u64 {
        match self {
            SleepMode::AlwaysBusy => 0,
            SleepMode::ShortBusy => 1,
            SleepMode::AlwaysSleep => 2,
        }
    }
}

/// Packs `bytes` little-endian into consecutive 64-bit cells.
pub fn pack_le(bytes: &[u8], cells: &mut [u64]) {
    for (i, &b) in bytes.iter().enumerate() {
        cells[i / 8] |= u64::from(b) << (8 * (i % 8));
    }
}

/// The bytes of `cells`, little-endian.
pub fn unpack_le(cells: &[u64]) -> Vec<u8> {
    cells.iter().flat_map(|c| c.to_le_bytes()).collect()
}

/// Input cells of `ioctl_smbus_xfer` for `op`.
pub fn xfer_input(op: &Op) -> DeviceResult<[u64; XFER_IN]> {
    let mut cells = [0u64; XFER_IN];
    let (addr, direction, cmd, protocol) = match op {
        Op::ReadByte { addr } => (*addr, READ, 0, PROTO_BYTE),
        Op::ReadByteData { addr, cmd } => (*addr, READ, *cmd, PROTO_BYTE_DATA),
        Op::WriteByteData { addr, cmd, value } => {
            cells[4] = u64::from(*value);
            (*addr, WRITE, *cmd, PROTO_BYTE_DATA)
        }
        Op::ReadWordData { addr, cmd } => (*addr, READ, *cmd, PROTO_WORD_DATA),
        Op::WriteWordData { addr, cmd, value } => {
            cells[4] = u64::from(*value);
            (*addr, WRITE, *cmd, PROTO_WORD_DATA)
        }
        Op::ReadBlockData { addr, cmd } => (*addr, READ, *cmd, PROTO_BLOCK_DATA),
        Op::WriteBlockData { addr, cmd, data } => {
            let mut block = Vec::with_capacity(data.len() + 1);
            block.push(data.len() as u8);
            block.extend_from_slice(data);
            pack_le(&block, &mut cells[4..]);
            (*addr, WRITE, *cmd, PROTO_BLOCK_DATA)
        }
        Op::I2cRead { .. } | Op::I2cWrite { .. } | Op::ReadI2cBlock { .. } => {
            return Err(DeviceError::Unsupported(
                "the PawnIO SMBus module has no plain I2C transfers".into(),
            ));
        }
    };
    cells[0] = u64::from(addr);
    cells[1] = direction;
    cells[2] = u64::from(cmd);
    cells[3] = protocol;
    Ok(cells)
}

/// Decodes the output cells of `ioctl_smbus_xfer` for `op`.
pub fn xfer_reply(op: &Op, out: &[u64; XFER_OUT]) -> DeviceResult<Reply> {
    Ok(match op {
        Op::ReadByte { .. } | Op::ReadByteData { .. } => Reply::Byte(out[0] as u8),
        Op::ReadWordData { .. } => Reply::Word(out[0] as u16),
        Op::ReadBlockData { .. } => {
            let bytes = unpack_le(out);
            let len = usize::from(bytes[0]);
            if len == 0 || len > SMBUS_BLOCK_MAX {
                return Err(DeviceError::Protocol(format!("block read of {len} bytes")));
            }
            Reply::Block(bytes[1..=len].to_vec())
        }
        _ => Reply::Done,
    })
}

/// Maps a failed HRESULT to a device error.
pub fn hresult_error(what: &str, hr: i32) -> DeviceError {
    match hr as u32 {
        E_SEM_TIMEOUT => DeviceError::Timeout,
        code => DeviceError::Io(format!("{what}: PawnIO error 0x{code:08X}")),
    }
}

/// What `ioctl_identity` reports.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Identity {
    /// Controller type, "PIIX4" for this module.
    pub kind: String,
    pub io_base: u64,
    pub ids: PciIds,
}

pub fn decode_identity(out: &[u64; 3]) -> Identity {
    let kind = out[0]
        .to_le_bytes()
        .iter()
        .take_while(|&&b| b != 0)
        .map(|&b| char::from(b))
        .collect();
    let pci = out[2];
    Identity {
        kind,
        io_base: out[1],
        ids: PciIds {
            vendor: pci as u16,
            device: (pci >> 16) as u16,
            subsystem_vendor: (pci >> 32) as u16,
            subsystem_device: (pci >> 48) as u16,
        },
    }
}

/// Runs functions of a loaded PawnIO module: `PawnIOLib.dll` on Windows, a fake in
/// tests.
pub trait PawnIoExec: Send {
    /// Runs `function`. `Ok` holds the number of output cells written, `Err` the
    /// failing HRESULT.
    fn execute(&mut self, function: &str, input: &[u64], output: &mut [u64]) -> Result<usize, i32>;
}

/// Largest module blob accepted (the PawnIO.Modules blobs are 2 to 60 KiB).
pub const MODULE_MAX_LEN: usize = 1 << 20;

/// Why a PawnIO module could not be opened, in the order the steps run: load
/// `PawnIOLib.dll`, read the module file, open the driver, load the module.
#[derive(Debug)]
pub enum OpenError {
    /// `PawnIOLib.dll` is not in the PawnIO installation: PawnIO is not installed.
    NotInstalled,
    /// `PawnIOLib.dll` exists but Windows could not load it.
    LibraryLoad {
        path: PathBuf,
        error: std::io::Error,
    },
    /// `PawnIOLib.dll` lacks the PawnIO functions.
    LibraryFunctions { path: PathBuf },
    /// The module file could not be read from the folder `dir`.
    ModuleMissing { dir: PathBuf, error: std::io::Error },
    /// The module file is empty or larger than [`MODULE_MAX_LEN`].
    ModuleInvalid { path: PathBuf },
    /// The driver refused access and this process has no administrator rights.
    NotElevated,
    /// Opening the driver failed with this HRESULT.
    Open(u32),
    /// The driver refused the module with this HRESULT: [`E_NOT_SUPPORTED`] when
    /// the hardware the module drives is not present.
    Load { path: PathBuf, code: u32 },
}

/// The note the RAM lighting detection gives the user for a module that would
/// not open.
#[cfg_attr(not(windows), allow(dead_code))]
fn ram_note(error: &OpenError) -> String {
    ram_note_on(error, crate::intel_processor())
}

/// [`ram_note`] on a PC whose processor is Intel's (`intel`) or not.
#[cfg_attr(not(windows), allow(dead_code))]
fn ram_note_on(error: &OpenError, intel: bool) -> String {
    match error {
        OpenError::Load {
            code: E_NOT_SUPPORTED,
            ..
        } if intel => format!("PawnIO's SMBus module found no AMD controller: {}.", crate::INTEL_MEMORY_BUS),
        OpenError::NotInstalled => "PawnIO is not installed, so RAM lighting is unavailable. \
Install it from https://pawnio.eu (or run `winget install namazso.PawnIO`), then rescan."
            .to_string(),
        OpenError::LibraryLoad { path, error } => format!(
            "cannot load {}: {}; RAM lighting unavailable",
            path.display(),
            error
        ),
        OpenError::LibraryFunctions { path } => format!(
            "{} lacks the PawnIO functions; reinstall PawnIO",
            path.display()
        ),
        OpenError::ModuleInvalid { path } => format!(
            "{} is not a PawnIO module; RAM lighting unavailable",
            path.display()
        ),
        OpenError::ModuleMissing { dir, error } => format!(
            "{MODULE_FILE} not found in {} ({error}), so RAM lighting is unavailable. Put \
             SmbusPIIX4.bin from the signed PawnIO.Modules release \
             (https://github.com/namazso/PawnIO.Modules/releases) next to candela.exe, or \
             point smbus.pawnio_module_dir at its folder.",
            dir.display()
        ),
        OpenError::NotElevated => "Candela is not running as administrator, \
                    and PawnIO needs that to reach the SMBus: RAM lighting unavailable. Run \
                    Candela as administrator (for example as a service or an elevated \
                    scheduled task)."
            .to_string(),
        OpenError::Open(code) => format!(
            "cannot open the PawnIO driver (0x{code:08X}); reinstall PawnIO or restart \
             Windows. RAM lighting unavailable."
        ),
        OpenError::Load {
            code: E_NOT_SUPPORTED,
            ..
        } => "PawnIO's SMBus module found no AMD FCH SMBus controller \
                    (PCI 1022:790B); RAM lighting unavailable."
            .to_string(),
        OpenError::Load { path, code } => format!(
            "PawnIO refused {} (0x{code:08X}); use the unmodified signed module from the \
             PawnIO.Modules release. RAM lighting unavailable.",
            path.display()
        ),
    }
}

/// Opens the module again after a pause, as at the start: a module checked to drive
/// the controller Candela knows.
pub type Reopen<E> = Box<dyn FnMut() -> DeviceResult<E> + Send>;

/// What a transaction gets while the memory bus is paused and its module closed.
const PAUSED: &str = "paused while an auto-profile rule pauses the memory sticks: Candela stays \
                      away from PawnIO until the rule ends";

/// The chipset SMBus behind a PawnIO `SmbusPIIX4` module. Every transaction holds
/// the global SMBus mutex, selects port 0, runs, and puts back whatever port
/// another program had selected. The module is let go while the memory bus is
/// paused ([`crate::pause_memory_bus`]) and opened again with `reopen` after it.
pub struct PawnIoBus<E: PawnIoExec> {
    /// The module, while it is open.
    exec: Option<E>,
    reopen: Reopen<E>,
    paused: fn() -> bool,
    mutex: Box<dyn SystemMutex>,
    label: String,
    lock_timeout: Duration,
    /// The times the mutex came from a program that exited while holding it.
    abandoned: Arc<AtomicU64>,
    /// The last call's timeout came from the mutex, not from a transfer
    /// ([`Bus::lock_missed`]).
    lock_missed: bool,
    /// The last call failed before any transfer: the module isn't opened during a
    /// pause, or couldn't be opened again ([`Bus::not_run`]).
    not_run: bool,
}

impl<E: PawnIoExec> PawnIoBus<E> {
    /// The bus over the open module `exec`. Once let go it isn't opened again unless
    /// [`PawnIoBus::reopening_with`] says how.
    pub fn new(exec: E, mutex: Box<dyn SystemMutex>, label: impl Into<String>) -> Self {
        Self {
            exec: Some(exec),
            reopen: Box::new(|| Err(DeviceError::Io("PawnIO can't be opened again".into()))),
            paused: crate::bus::memory_bus_paused,
            mutex,
            label: label.into(),
            lock_timeout: LOCK_TIMEOUT,
            abandoned: Arc::new(AtomicU64::new(0)),
            lock_missed: false,
            not_run: false,
        }
    }

    /// How the module is opened again after a pause.
    pub fn reopening_with(mut self, reopen: Reopen<E>) -> Self {
        self.reopen = reopen;
        self
    }

    /// Asks the module which controller it drives (no bus traffic).
    pub fn identity(&mut self) -> DeviceResult<Identity> {
        identity_of(self.module()?)
    }

    /// Sets how the module waits for transfers (affects only this module instance).
    pub fn set_sleep_mode(&mut self, mode: SleepMode) -> DeviceResult<()> {
        sleep_mode_of(self.module()?, mode)
    }

    /// The module, opened again if it was let go during a pause that has ended.
    /// Nothing is opened while paused.
    fn module(&mut self) -> DeviceResult<&mut E> {
        if self.exec.is_none() {
            if (self.paused)() {
                return Err(DeviceError::Io(PAUSED.into()));
            }
            let exec = (self.reopen)()?;
            tracing::info!("{}: PawnIO opened again after the pause", self.label);
            self.exec = Some(exec);
        }
        Ok(self.exec.as_mut().expect("opened above"))
    }

    fn select_port(exec: &mut E, port: u64) -> DeviceResult<u64> {
        let mut out = [0u64; 1];
        exec.execute(FN_PORT_SELECT, &[port], &mut out)
            .map_err(|hr| hresult_error("select the SMBus port", hr))?;
        Ok(out[0])
    }
}

impl<E: PawnIoExec> Bus for PawnIoBus<E> {
    fn describe(&self) -> String {
        self.label.clone()
    }

    fn execute(&mut self, op: &Op) -> DeviceResult<Reply> {
        let mut replies = self.execute_all(std::slice::from_ref(op))?;
        replies
            .pop()
            .ok_or_else(|| DeviceError::Protocol("no reply from the SMBus module".into()))
    }

    /// One hold of the mutex and one port selection for the whole sequence.
    fn execute_all(&mut self, ops: &[Op]) -> DeviceResult<Vec<Reply>> {
        self.run(ops, false)
    }

    fn execute_all_unless_abandoned(&mut self, ops: &[Op]) -> DeviceResult<Vec<Reply>> {
        self.run(ops, true)
    }

    fn abandoned_count(&self) -> Option<Arc<AtomicU64>> {
        Some(Arc::clone(&self.abandoned))
    }

    fn lock_missed(&self) -> bool {
        self.lock_missed
    }

    fn not_run(&self) -> bool {
        self.not_run
    }

    /// While paused, closes the PawnIO handle, which unloads the module: what the
    /// paused devices sent as they stopped has gone out by now.
    fn idle(&mut self) {
        if (self.paused)() && self.exec.take().is_some() {
            tracing::info!("{}: PawnIO let go while the memory sticks are paused", self.label);
        }
    }
}

/// Asks `exec`'s module which controller it drives (no bus traffic).
fn identity_of<E: PawnIoExec>(exec: &mut E) -> DeviceResult<Identity> {
    let mut out = [0u64; 3];
    exec.execute(FN_IDENTITY, &[0], &mut out)
        .map_err(|hr| hresult_error("identify the SMBus controller", hr))?;
    Ok(decode_identity(&out))
}

/// Sets how `exec`'s module waits for transfers.
fn sleep_mode_of<E: PawnIoExec>(exec: &mut E, mode: SleepMode) -> DeviceResult<()> {
    exec.execute(FN_SLEEP_MODE, &[mode.code()], &mut [])
        .map(|_| ())
        .map_err(|hr| hresult_error("set the SMBus sleep mode", hr))
}

impl<E: PawnIoExec> PawnIoBus<E> {
    /// `ops` in one hold of the mutex with one port selection, stopping at the
    /// first failure. With `unless_abandoned`, a sequence that writes sends nothing
    /// when the mutex came abandoned (see [`Bus::execute_all_unless_abandoned`]).
    /// A timeout of a call whose work never ran is the mutex's: another program
    /// kept it longer than [`LOCK_TIMEOUT`] ([`Bus::lock_missed`]); a transfer's
    /// own timeout (`E_SEM_TIMEOUT`) is not. A call the module isn't there for never
    /// reached the bus ([`Bus::not_run`]).
    fn run(&mut self, ops: &[Op], unless_abandoned: bool) -> DeviceResult<Vec<Reply>> {
        self.lock_missed = false;
        self.not_run = false;
        let inputs = ops.iter().map(xfer_input).collect::<DeviceResult<Vec<_>>>()?;
        let writes = ops.iter().any(Op::is_write);
        if let Err(e) = self.module() {
            self.not_run = true;
            return Err(e);
        }
        let exec = self.exec.as_mut().expect("opened above");
        let mut held = false;
        let result = with_lock_noting(
            self.mutex.as_ref(),
            self.lock_timeout,
            Some(&self.abandoned),
            |abandoned| {
                held = true;
                if abandoned && unless_abandoned && writes {
                    return Err(abandoned_error());
                }
                let previous = Self::select_port(exec, RAM_PORT)?;
                let mut replies = Vec::with_capacity(ops.len());
                let mut result = Ok(());
                for (op, input) in ops.iter().zip(&inputs) {
                    let mut out = [0u64; XFER_OUT];
                    let step = exec
                        .execute(FN_XFER, input, &mut out)
                        .map_err(|hr| hresult_error("SMBus transfer", hr))
                        .and_then(|_| xfer_reply(op, &out));
                    match step {
                        Ok(reply) => replies.push(reply),
                        Err(e) => {
                            result = Err(e);
                            break;
                        }
                    }
                }
                if previous != RAM_PORT
                    && previous <= 4
                    && let Err(e) = Self::select_port(exec, previous)
                {
                    tracing::warn!("could not restore SMBus port {previous}: {e}");
                }
                result.map(|()| replies)
            },
        );
        self.lock_missed = !held && matches!(result, Err(DeviceError::Timeout));
        result
    }
}

#[cfg(windows)]
pub(crate) use win::open_ram_bus;
#[cfg(windows)]
pub use win::{Executor, exe_dir, is_elevated, open_module};

#[cfg(windows)]
mod win {
    use super::*;
    use crate::SmbusSettings;
    use crate::sysmutex::{NamedMutex, SMBUS_MUTEX_NAME};
    use std::ffi::{CString, OsString};
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use std::path::Path;
    use std::sync::Arc;
    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_SUCCESS, FreeLibrary, HANDLE, HMODULE,
    };
    use windows_sys::Win32::Security::{
        GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation,
    };
    use windows_sys::Win32::System::LibraryLoader::{
        GetProcAddress, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
    };
    use windows_sys::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    type RawProc = unsafe extern "system" fn() -> isize;
    type OpenFn = unsafe extern "system" fn(*mut HANDLE) -> i32;
    type LoadFn = unsafe extern "system" fn(HANDLE, *const u8, usize) -> i32;
    type ExecuteFn = unsafe extern "system" fn(
        HANDLE,
        *const u8,
        *const u64,
        usize,
        *mut u64,
        usize,
        *mut usize,
    ) -> i32;
    type CloseFn = unsafe extern "system" fn(HANDLE) -> i32;

    /// `PawnIOLib.dll`, loaded from the PawnIO installation.
    struct Library {
        module: HMODULE,
        open: OpenFn,
        load: LoadFn,
        execute: ExecuteFn,
        close: CloseFn,
    }

    // The function pointers and module handle may be used from any thread.
    unsafe impl Send for Library {}
    unsafe impl Sync for Library {}

    impl Drop for Library {
        fn drop(&mut self) {
            // SAFETY: the module was loaded by `load` and is freed once.
            unsafe { FreeLibrary(self.module) };
        }
    }

    fn wide(s: &std::ffi::OsStr) -> Vec<u16> {
        s.encode_wide().chain(Some(0)).collect()
    }

    /// Where PawnIO is installed: the `InstallLocation` of its uninstall entry
    /// (which only administrators can change), else `PawnIO` in the Program Files
    /// folder as Windows names it (the installer allows no other folder). Never
    /// from an environment variable such as `%ProgramFiles%`: any program can set
    /// those for Candela's process, and the library found there would run with
    /// Candela's rights.
    fn install_dir() -> Option<PathBuf> {
        let key = wide("SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\PawnIO".as_ref());
        let value = wide("InstallLocation".as_ref());
        let mut buf = vec![0u16; 1024];
        let mut size = (buf.len() * 2) as u32;
        // SAFETY: all pointers are valid for the sizes given.
        let rc = unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                key.as_ptr(),
                value.as_ptr(),
                RRF_RT_REG_SZ,
                std::ptr::null_mut(),
                buf.as_mut_ptr().cast(),
                &mut size,
            )
        };
        if rc == ERROR_SUCCESS {
            let len = (size as usize / 2).min(buf.len());
            let end = buf[..len].iter().position(|&c| c == 0).unwrap_or(len);
            let dir = PathBuf::from(OsString::from_wide(&buf[..end]));
            if dir.is_absolute() {
                return Some(dir);
            }
        }
        program_files().map(|p| p.join("PawnIO"))
    }

    /// The Program Files folder (`FOLDERID_ProgramFiles`).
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

    impl Library {
        fn load() -> Result<Arc<Library>, OpenError> {
            let path = install_dir()
                .map(|d| d.join("PawnIOLib.dll"))
                .filter(|p| p.is_absolute() && p.exists())
                .ok_or(OpenError::NotInstalled)?;
            let name = wide(path.as_os_str());
            // The library by its full path; what it needs in turn only from its
            // own folder and System32, never from the current folder or `PATH`.
            let flags = LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32;
            // SAFETY: `name` is a NUL-terminated absolute path.
            let module = unsafe { LoadLibraryExW(name.as_ptr(), std::ptr::null_mut(), flags) };
            if module.is_null() {
                let error = std::io::Error::last_os_error();
                return Err(OpenError::LibraryLoad { path, error });
            }
            // SAFETY: the names are NUL-terminated; the module is loaded.
            let sym =
                |name: &std::ffi::CStr| unsafe { GetProcAddress(module, name.as_ptr().cast()) };
            let (Some(open), Some(load), Some(execute), Some(close)) = (
                sym(c"pawnio_open"),
                sym(c"pawnio_load"),
                sym(c"pawnio_execute"),
                sym(c"pawnio_close"),
            ) else {
                // SAFETY: loaded above, not used afterwards.
                unsafe { FreeLibrary(module) };
                return Err(OpenError::LibraryFunctions { path });
            };
            // SAFETY: the signatures are those of PawnIOLib.h (stdcall, HRESULT).
            Ok(Arc::new(unsafe {
                Library {
                    module,
                    open: std::mem::transmute::<RawProc, OpenFn>(open),
                    load: std::mem::transmute::<RawProc, LoadFn>(load),
                    execute: std::mem::transmute::<RawProc, ExecuteFn>(execute),
                    close: std::mem::transmute::<RawProc, CloseFn>(close),
                }
            }))
        }
    }

    /// An open PawnIO handle with a module loaded. Dropping it closes the handle,
    /// which unloads the module.
    pub struct Executor {
        lib: Arc<Library>,
        handle: HANDLE,
        _counted: Counted,
    }

    // A PawnIO handle may be used from another thread; Candela only uses each one
    // from a single thread (the bus thread, a sensor's worker).
    unsafe impl Send for Executor {}

    impl PawnIoExec for Executor {
        fn execute(
            &mut self,
            function: &str,
            input: &[u64],
            output: &mut [u64],
        ) -> Result<usize, i32> {
            let name = CString::new(function).map_err(|_| 0x8007_0057u32 as i32)?;
            let in_ptr = if input.is_empty() {
                std::ptr::null()
            } else {
                input.as_ptr()
            };
            let out_ptr = if output.is_empty() {
                std::ptr::null_mut()
            } else {
                output.as_mut_ptr()
            };
            let mut written = 0usize;
            // SAFETY: the handle is open; buffers are valid for the given counts.
            let hr = unsafe {
                (self.lib.execute)(
                    self.handle,
                    name.as_ptr().cast(),
                    in_ptr,
                    input.len(),
                    out_ptr,
                    output.len(),
                    &mut written,
                )
            };
            if hr < 0 { Err(hr) } else { Ok(written) }
        }
    }

    impl Drop for Executor {
        fn drop(&mut self) {
            // SAFETY: the handle came from pawnio_open and is closed once.
            unsafe { (self.lib.close)(self.handle) };
        }
    }

    /// Whether this process runs with administrator rights (an elevated token).
    pub fn is_elevated() -> bool {
        let mut token: HANDLE = std::ptr::null_mut();
        // SAFETY: the pseudo handle of the current process needs no closing; the
        // token handle is closed below.
        unsafe {
            if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
                return false;
            }
            let mut elevation = TOKEN_ELEVATION { TokenIsElevated: 0 };
            let mut len = 0u32;
            let ok = GetTokenInformation(
                token,
                TokenElevation,
                (&mut elevation as *mut TOKEN_ELEVATION).cast(),
                size_of::<TOKEN_ELEVATION>() as u32,
                &mut len,
            );
            CloseHandle(token);
            ok != 0 && elevation.TokenIsElevated != 0
        }
    }

    /// The folder of the running executable, where Candela's Windows build puts
    /// the module blobs.
    pub fn exe_dir() -> Option<PathBuf> {
        std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(Path::to_path_buf))
    }

    /// Loads `PawnIOLib.dll` from the PawnIO installation, reads the module blob
    /// `file` from `dir`, opens the driver and loads the module into it.
    pub fn open_module(dir: &Path, file: &str) -> Result<Executor, OpenError> {
        let lib = Library::load()?;
        let path = dir.join(file);
        let blob = match std::fs::read(&path) {
            Ok(blob) if !blob.is_empty() && blob.len() <= MODULE_MAX_LEN => blob,
            Ok(_) => return Err(OpenError::ModuleInvalid { path }),
            Err(error) => {
                return Err(OpenError::ModuleMissing {
                    dir: dir.to_path_buf(),
                    error,
                });
            }
        };
        let mut handle: HANDLE = std::ptr::null_mut();
        // SAFETY: `handle` receives the new PawnIO handle.
        let hr = unsafe { (lib.open)(&mut handle) };
        if hr < 0 {
            return Err(match hr as u32 {
                E_ACCESSDENIED if !is_elevated() => OpenError::NotElevated,
                code => OpenError::Open(code),
            });
        }
        let exec = Executor { lib, handle, _counted: Counted::new() };
        // SAFETY: the blob outlives the call.
        let hr = unsafe { (exec.lib.load)(exec.handle, blob.as_ptr(), blob.len()) };
        if hr < 0 {
            return Err(OpenError::Load {
                path,
                code: hr as u32,
            });
        }
        Ok(exec)
    }

    fn module_dir(settings: &SmbusSettings) -> Option<PathBuf> {
        settings.pawnio_module_dir.clone().or_else(exe_dir)
    }

    /// Opens PawnIO with the SMBus module, ready for the DIMM port. On failure the
    /// reason is added to `notes` for the user.
    pub(crate) fn open_ram_bus(
        settings: &SmbusSettings,
        notes: &mut Vec<String>,
    ) -> Option<PawnIoBus<Executor>> {
        let dir = module_dir(settings).unwrap_or_default();
        let exec = match open_module(&dir, MODULE_FILE) {
            Ok(exec) => exec,
            Err(e) => {
                notes.push(ram_note(&e));
                return None;
            }
        };
        let mutex = match NamedMutex::open(SMBUS_MUTEX_NAME) {
            Ok(m) => m,
            Err(e) => {
                notes.push(format!(
                    "cannot open the global SMBus mutex ({e}); RAM lighting is disabled so \
                     Candela never mixes its messages with another program's on the SMBus"
                ));
                return None;
            }
        };
        let mut bus = PawnIoBus::new(exec, Box::new(mutex), "PawnIO SMBus PIIX4 port 0");
        match bus.identity() {
            Ok(id) if known_controller(&id) => {
                tracing::info!(
                    "PawnIO {} SMBus at I/O 0x{:X}: {}",
                    id.kind,
                    id.io_base,
                    id.ids
                );
            }
            Ok(id) => {
                notes.push(format!(
                    "PawnIO reports an unexpected SMBus controller {}; RAM lighting unavailable",
                    id.ids
                ));
                return None;
            }
            Err(e) => {
                notes.push(format!(
                    "PawnIO SMBus module: {e}; RAM lighting unavailable"
                ));
                return None;
            }
        }
        if let Err(e) = bus.set_sleep_mode(settings.sleep_mode) {
            tracing::warn!("PawnIO: {e}");
        }
        let mode = settings.sleep_mode;
        Some(bus.reopening_with(Box::new(move || reopen(&dir, mode))))
    }

    /// The only controller the module is used on: AMD's PIIX4-type SMBus.
    fn known_controller(id: &Identity) -> bool {
        id.ids.vendor == 0x1022 && id.ids.device == 0x790B
    }

    /// Opens the module again after a pause, checked as at the start.
    fn reopen(dir: &Path, mode: SleepMode) -> DeviceResult<Executor> {
        let mut exec = open_module(dir, MODULE_FILE).map_err(|e| DeviceError::Io(ram_note(&e)))?;
        let id = identity_of(&mut exec)?;
        if !known_controller(&id) {
            return Err(DeviceError::Unsupported(format!(
                "PawnIO reports an unexpected SMBus controller {}",
                id.ids
            )));
        }
        if let Err(e) = sleep_mode_of(&mut exec, mode) {
            tracing::warn!("PawnIO: {e}");
        }
        Ok(exec)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock::FakeMutex;
    use std::sync::{Arc, Mutex};

    /// A fake module: records calls in the shared journal and answers like the
    /// PIIX4 module would.
    struct FakeModule {
        journal: Arc<Mutex<Vec<String>>>,
        port: u64,
        read_value: u64,
        fail_xfer: Option<i32>,
    }

    impl PawnIoExec for FakeModule {
        fn execute(
            &mut self,
            function: &str,
            input: &[u64],
            output: &mut [u64],
        ) -> Result<usize, i32> {
            self.journal
                .lock()
                .unwrap()
                .push(format!("{function} {input:x?} out {}", output.len()));
            match function {
                FN_PORT_SELECT => {
                    output[0] = self.port;
                    self.port = input[0];
                    Ok(1)
                }
                FN_XFER => {
                    if let Some(hr) = self.fail_xfer {
                        return Err(hr);
                    }
                    output[0] = self.read_value;
                    Ok(XFER_OUT)
                }
                FN_IDENTITY => {
                    output[0] = u64::from_le_bytes(*b"PIIX4\0\0\0");
                    output[1] = 0xB00;
                    output[2] = 0x5001_1458_790B_1022;
                    Ok(3)
                }
                FN_SLEEP_MODE => Ok(0),
                other => panic!("unknown function {other}"),
            }
        }
    }

    fn rig(port: u64) -> (Arc<Mutex<Vec<String>>>, FakeMutex, PawnIoBus<FakeModule>) {
        let journal: Arc<Mutex<Vec<String>>> = Arc::default();
        let mutex = FakeMutex::new(Arc::clone(&journal));
        let module = FakeModule {
            journal: Arc::clone(&journal),
            port,
            read_value: 0x1B,
            fail_xfer: None,
        };
        let bus = PawnIoBus::new(module, Box::new(mutex.clone()), "PawnIO SMBus PIIX4 port 0");
        (journal, mutex, bus)
    }

    #[test]
    fn packs_transfers_like_the_module_expects() {
        assert_eq!(
            xfer_input(&Op::ReadByteData {
                addr: 0x19,
                cmd: 0x43
            })
            .unwrap(),
            [0x19, 1, 0x43, 2, 0, 0, 0, 0, 0]
        );
        assert_eq!(
            xfer_input(&Op::WriteByteData {
                addr: 0x19,
                cmd: 0x61,
                value: 0x00
            })
            .unwrap(),
            [0x19, 0, 0x61, 2, 0, 0, 0, 0, 0]
        );
        assert_eq!(
            xfer_input(&Op::WriteWordData {
                addr: 0x67,
                cmd: 0x00,
                value: 0x2080
            })
            .unwrap(),
            [0x67, 0, 0x00, 3, 0x2080, 0, 0, 0, 0]
        );
        assert_eq!(
            xfer_input(&Op::ReadByte { addr: 0x19 }).unwrap(),
            [0x19, 1, 0, 1, 0, 0, 0, 0, 0]
        );
        assert_eq!(
            xfer_input(&Op::ReadWordData {
                addr: 0x19,
                cmd: 0x10
            })
            .unwrap(),
            [0x19, 1, 0x10, 3, 0, 0, 0, 0, 0]
        );
        assert_eq!(
            xfer_input(&Op::ReadBlockData {
                addr: 0x19,
                cmd: 0x20
            })
            .unwrap(),
            [0x19, 1, 0x20, 5, 0, 0, 0, 0, 0]
        );
        // Block: length byte, then data, byte-packed little-endian from cell 4.
        let data: Vec<u8> = (1..=32).collect();
        let cells = xfer_input(&Op::WriteBlockData {
            addr: 0x19,
            cmd: 0x31,
            data,
        })
        .unwrap();
        assert_eq!(&cells[..4], &[0x19, 0, 0x31, 5]);
        assert_eq!(cells[4], 0x0706_0504_0302_0120);
        assert_eq!(cells[8], 0x0000_0000_0000_0020);
        let mut block = vec![32u8];
        block.extend(1..=32u8);
        assert_eq!(&unpack_le(&cells[4..])[..33], block.as_slice());
        let short = xfer_input(&Op::WriteBlockData {
            addr: 0x19,
            cmd: 0x32,
            data: vec![0xAA, 0xBB, 0xCC],
        })
        .unwrap();
        assert_eq!(short[4], 0xCC_BB_AA_03);
        assert!(
            xfer_input(&Op::I2cWrite {
                addr: 0x19,
                data: vec![1]
            })
            .is_err()
        );
        assert!(xfer_input(&Op::I2cRead { addr: 0x19, len: 1 }).is_err());
    }

    #[test]
    fn unpacks_replies() {
        let out = [0x1234_5678u64, 0, 0, 0, 0];
        assert_eq!(
            xfer_reply(&Op::ReadByteData { addr: 1, cmd: 2 }, &out).unwrap(),
            Reply::Byte(0x78)
        );
        assert_eq!(
            xfer_reply(&Op::ReadWordData { addr: 1, cmd: 2 }, &out).unwrap(),
            Reply::Word(0x5678)
        );
        assert_eq!(
            xfer_reply(
                &Op::WriteByteData {
                    addr: 1,
                    cmd: 2,
                    value: 3
                },
                &out
            )
            .unwrap(),
            Reply::Done
        );
        let block = [0x0000_0000_0C0B_0A03u64, 0, 0, 0, 0];
        assert_eq!(
            xfer_reply(&Op::ReadBlockData { addr: 1, cmd: 2 }, &block).unwrap(),
            Reply::Block(vec![0x0A, 0x0B, 0x0C])
        );
        assert!(xfer_reply(&Op::ReadBlockData { addr: 1, cmd: 2 }, &[0; 5]).is_err());
    }

    /// The memory bus's pause for [`a_paused_memory_bus_lets_go_of_pawnio`] alone.
    static PAUSE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

    /// A module that says in the journal when its handle is closed.
    struct Closing(FakeModule);

    impl PawnIoExec for Closing {
        fn execute(&mut self, f: &str, input: &[u64], output: &mut [u64]) -> Result<usize, i32> {
            self.0.execute(f, input, output)
        }
    }

    impl Drop for Closing {
        fn drop(&mut self) {
            self.0.journal.lock().unwrap().push("closed".into());
        }
    }

    #[test]
    fn a_paused_memory_bus_lets_go_of_pawnio() {
        use std::sync::atomic::Ordering::SeqCst;
        let journal: Arc<Mutex<Vec<String>>> = Arc::default();
        let module = |j: &Arc<Mutex<Vec<String>>>| {
            let journal = Arc::clone(j);
            Closing(FakeModule { journal, port: 0, read_value: 0x1B, fail_xfer: None })
        };
        let opened = Arc::new(AtomicU64::new(0));
        let (j, n) = (Arc::clone(&journal), Arc::clone(&opened));
        let mutex = FakeMutex::new(Arc::clone(&journal));
        let mut bus = PawnIoBus::new(module(&journal), Box::new(mutex), "PawnIO SMBus PIIX4 port 0")
            .reopening_with(Box::new(move || {
                n.fetch_add(1, SeqCst);
                j.lock().unwrap().push("opened".into());
                Ok(module(&j))
            }));
        bus.paused = || PAUSE.load(SeqCst);
        let read = Op::ReadByteData { addr: 0x58, cmd: 0x00 };
        // Not paused, it keeps its module however long it has nothing to do.
        bus.idle();
        assert!(bus.exec.is_some());
        PAUSE.store(true, SeqCst);
        // What the devices send as they are paused still goes out.
        assert_eq!(bus.execute(&read).unwrap(), Reply::Byte(0x1B));
        journal.lock().unwrap().clear();
        // Then it lets go: the handle is closed, so PawnIO unloads the module.
        bus.idle();
        assert!(bus.exec.is_none());
        assert_eq!(*journal.lock().unwrap(), ["closed"]);
        // While paused nothing opens it again, and nothing is sent.
        let refused = bus.execute(&read).unwrap_err().to_string();
        assert!(refused.contains("paused"), "{refused}");
        assert!(bus.not_run(), "it never reached the bus");
        assert!(bus.identity().is_err());
        assert_eq!(opened.load(SeqCst), 0);
        assert_eq!(*journal.lock().unwrap(), ["closed"]);
        // Once a device on the bus resumes, its first transaction opens it again.
        PAUSE.store(false, SeqCst);
        assert_eq!(bus.execute(&read).unwrap(), Reply::Byte(0x1B));
        assert_eq!(opened.load(SeqCst), 1);
        assert_eq!(
            *journal.lock().unwrap(),
            [
                "closed",
                "opened",
                "lock Clean",
                "ioctl_piix4_port_sel [0] out 1",
                "ioctl_smbus_xfer [58, 1, 0, 2, 0, 0, 0, 0, 0] out 5",
                "unlock",
            ]
        );
        assert!(!bus.not_run());
        bus.idle();
        assert!(bus.exec.is_some(), "kept while not paused");
        // A module that can't be opened again after the pause: nothing reached the
        // bus either.
        let mutex = FakeMutex::new(Arc::clone(&journal));
        let mut bus = PawnIoBus::new(module(&journal), Box::new(mutex), "PawnIO SMBus PIIX4 port 0");
        bus.paused = || false;
        bus.exec = None;
        journal.lock().unwrap().clear();
        assert!(bus.execute(&read).is_err());
        assert!(bus.not_run());
        assert!(journal.lock().unwrap().iter().all(|line| !line.starts_with("ioctl")), "{journal:?}");
    }

    #[test]
    fn every_transaction_selects_port_0_inside_the_mutex() {
        let (journal, mutex, mut bus) = rig(0);
        assert_eq!(
            bus.execute(&Op::ReadByteData {
                addr: 0x19,
                cmd: 0x43
            })
            .unwrap(),
            Reply::Byte(0x1B)
        );
        assert_eq!(
            *journal.lock().unwrap(),
            [
                "lock Clean",
                "ioctl_piix4_port_sel [0] out 1",
                "ioctl_smbus_xfer [19, 1, 43, 2, 0, 0, 0, 0, 0] out 5",
                "unlock",
            ]
        );
        assert!(!mutex.is_held());
    }

    #[test]
    fn restores_the_port_another_program_left_selected() {
        let (journal, _mutex, mut bus) = rig(2);
        bus.execute(&Op::WriteByteData {
            addr: 0x19,
            cmd: 0x21,
            value: 0,
        })
        .unwrap();
        assert_eq!(
            *journal.lock().unwrap(),
            [
                "lock Clean",
                "ioctl_piix4_port_sel [0] out 1",
                "ioctl_smbus_xfer [19, 0, 21, 2, 0, 0, 0, 0, 0] out 5",
                "ioctl_piix4_port_sel [2] out 1",
                "unlock",
            ]
        );
    }

    #[test]
    fn a_busy_mutex_means_no_bus_access_at_all() {
        let (journal, mutex, mut bus) = rig(0);
        mutex.set_outcome(None);
        assert!(matches!(
            bus.execute(&Op::ReadByteData {
                addr: 0x19,
                cmd: 0x43
            }),
            Err(DeviceError::Timeout)
        ));
        assert_eq!(*journal.lock().unwrap(), ["lock timed out after 250ms"]);
    }

    #[test]
    fn failed_transfers_still_restore_and_unlock() {
        let (journal, mutex, mut bus) = rig(3);
        bus.exec.as_mut().unwrap().fail_xfer = Some(0x8007_0079u32 as i32);
        assert!(matches!(
            bus.execute(&Op::ReadByteData {
                addr: 0x19,
                cmd: 0x43
            }),
            Err(DeviceError::Timeout)
        ));
        bus.exec.as_mut().unwrap().fail_xfer = Some(0x8007_0002u32 as i32);
        assert!(matches!(
            bus.execute(&Op::ReadByteData {
                addr: 0x19,
                cmd: 0x43
            }),
            Err(DeviceError::Io(_))
        ));
        let j = journal.lock().unwrap();
        assert_eq!(j.iter().filter(|e| *e == "unlock").count(), 2);
        assert_eq!(
            j.iter()
                .filter(|e| e.starts_with("ioctl_piix4_port_sel [3]"))
                .count(),
            2
        );
        assert!(!mutex.is_held());
    }

    #[test]
    fn unsupported_operations_never_take_the_mutex() {
        let (journal, _mutex, mut bus) = rig(0);
        assert!(bus.execute(&Op::I2cRead { addr: 0x19, len: 2 }).is_err());
        assert!(journal.lock().unwrap().is_empty());
    }

    #[test]
    fn a_sequence_holds_the_mutex_and_the_port_once() {
        let (journal, mutex, mut bus) = rig(2);
        let pointer = Op::WriteWordData {
            addr: 0x71,
            cmd: 0x00,
            value: 0x2080,
        };
        let write = Op::WriteByteData {
            addr: 0x71,
            cmd: 0x01,
            value: 0x01,
        };
        assert_eq!(
            bus.execute_all(&[pointer.clone(), write.clone()]).unwrap(),
            [Reply::Done, Reply::Done]
        );
        assert_eq!(
            *journal.lock().unwrap(),
            [
                "lock Clean",
                "ioctl_piix4_port_sel [0] out 1",
                "ioctl_smbus_xfer [71, 0, 0, 3, 2080, 0, 0, 0, 0] out 5",
                "ioctl_smbus_xfer [71, 0, 1, 2, 1, 0, 0, 0, 0] out 5",
                "ioctl_piix4_port_sel [2] out 1",
                "unlock",
            ]
        );
        // A failed step ends the sequence; the port and the mutex are still put back.
        journal.lock().unwrap().clear();
        bus.exec.as_mut().unwrap().fail_xfer = Some(0x8007_0002u32 as i32);
        assert!(bus.execute_all(&[pointer, write]).is_err());
        let j = journal.lock().unwrap();
        assert_eq!(j.iter().filter(|e| e.starts_with("ioctl_smbus_xfer")).count(), 1);
        assert_eq!(j.last().map(String::as_str), Some("unlock"));
        assert!(!mutex.is_held());
    }

    #[test]
    fn an_abandoned_mutex_is_counted_by_the_bus() {
        let (_journal, mutex, mut bus) = rig(0);
        let count = bus.abandoned_count().unwrap();
        let read = Op::ReadByteData {
            addr: 0x19,
            cmd: 0x43,
        };
        bus.execute(&read).unwrap();
        assert_eq!(count.load(std::sync::atomic::Ordering::Acquire), 0);
        mutex.set_outcome(Some(crate::sysmutex::Acquired::Abandoned));
        bus.execute(&read).unwrap();
        mutex.set_outcome(Some(crate::sysmutex::Acquired::Clean));
        bus.execute(&read).unwrap();
        assert_eq!(count.load(std::sync::atomic::Ordering::Acquire), 1);
    }

    /// A timeout of the mutex's wait is told from a transfer's own timeout
    /// (`E_SEM_TIMEOUT`): only the first sends nothing at all.
    #[test]
    fn a_mutex_kept_by_another_program_is_told_from_a_transfer_timeout() {
        let (journal, mutex, mut bus) = rig(0);
        let read = Op::ReadByteData {
            addr: 0x19,
            cmd: 0x43,
        };
        mutex.set_outcome(None);
        assert!(matches!(bus.execute(&read), Err(DeviceError::Timeout)));
        assert!(bus.lock_missed());
        assert!(journal.lock().unwrap().iter().all(|e| !e.starts_with("ioctl")));
        mutex.set_outcome(Some(crate::sysmutex::Acquired::Clean));
        bus.exec.as_mut().unwrap().fail_xfer = Some(E_SEM_TIMEOUT as i32);
        assert!(matches!(bus.execute(&read), Err(DeviceError::Timeout)));
        assert!(!bus.lock_missed());
        bus.exec.as_mut().unwrap().fail_xfer = None;
        bus.execute(&read).unwrap();
        assert!(!bus.lock_missed());
    }

    #[test]
    fn a_guarded_sequence_writes_nothing_after_an_abandoned_mutex() {
        let (journal, mutex, mut bus) = rig(2);
        let pointer = Op::WriteWordData {
            addr: 0x71,
            cmd: 0x00,
            value: 0x2080,
        };
        let read = Op::ReadByteData {
            addr: 0x71,
            cmd: 0x81,
        };
        mutex.set_outcome(Some(crate::sysmutex::Acquired::Abandoned));
        assert!(
            bus.execute_all_unless_abandoned(&[pointer.clone(), read.clone()])
                .is_err()
        );
        // Taken and given back, and nothing selected or sent in between.
        assert_eq!(*journal.lock().unwrap(), ["lock Abandoned", "unlock"]);
        assert!(!mutex.is_held());
        // Reads alone still go out in such a hold; the plain sequence sends all.
        journal.lock().unwrap().clear();
        bus.execute_all_unless_abandoned(std::slice::from_ref(&read))
            .unwrap();
        bus.execute_all(&[pointer, read]).unwrap();
        let j = journal.lock().unwrap();
        assert_eq!(
            j.iter().filter(|e| e.starts_with("ioctl_smbus_xfer")).count(),
            3
        );
        assert_eq!(
            bus.abandoned_count()
                .unwrap()
                .load(std::sync::atomic::Ordering::Acquire),
            3
        );
    }

    #[test]
    fn identity_and_sleep_mode() {
        let (journal, _mutex, mut bus) = rig(0);
        let id = bus.identity().unwrap();
        assert_eq!(id.kind, "PIIX4");
        assert_eq!(id.io_base, 0xB00);
        assert_eq!(
            id.ids,
            PciIds {
                vendor: 0x1022,
                device: 0x790B,
                subsystem_vendor: 0x1458,
                subsystem_device: 0x5001
            }
        );
        bus.set_sleep_mode(SleepMode::ShortBusy).unwrap();
        let j = journal.lock().unwrap();
        assert_eq!(j[0], "ioctl_identity [0] out 3");
        assert_eq!(j[1], "ioctl_set_sleep_mode [1] out 0");
        assert_eq!(SleepMode::default(), SleepMode::ShortBusy);
        assert_eq!(SleepMode::AlwaysBusy.code(), 0);
        assert_eq!(SleepMode::AlwaysSleep.code(), 2);
    }

    #[test]
    fn error_codes() {
        assert!(matches!(
            hresult_error("x", 0x8007_0079u32 as i32),
            DeviceError::Timeout
        ));
        match hresult_error("SMBus transfer", 0x8007_0002u32 as i32) {
            DeviceError::Io(m) => assert!(m.contains("0x80070002"), "{m}"),
            other => panic!("{other:?}"),
        }
    }

    /// The RAM lighting notes read word for word as before the loader was shared.
    #[test]
    fn ram_notes_for_modules_that_do_not_open() {
        let dir = PathBuf::from("C:/Candela");
        let module = dir.join(MODULE_FILE);
        let lib = PathBuf::from("C:/Program Files/PawnIO/PawnIOLib.dll");
        let io = || std::io::Error::other("os error 2");
        let cases = [
            (
                OpenError::NotInstalled,
                "PawnIO is not installed, so RAM lighting is unavailable. Install it from \
                 https://pawnio.eu (or run `winget install namazso.PawnIO`), then rescan."
                    .to_string(),
            ),
            (
                OpenError::LibraryLoad {
                    path: lib.clone(),
                    error: io(),
                },
                format!(
                    "cannot load {}: os error 2; RAM lighting unavailable",
                    lib.display()
                ),
            ),
            (
                OpenError::LibraryFunctions { path: lib.clone() },
                format!(
                    "{} lacks the PawnIO functions; reinstall PawnIO",
                    lib.display()
                ),
            ),
            (
                OpenError::ModuleInvalid {
                    path: module.clone(),
                },
                format!(
                    "{} is not a PawnIO module; RAM lighting unavailable",
                    module.display()
                ),
            ),
            (
                OpenError::ModuleMissing {
                    dir: dir.clone(),
                    error: io(),
                },
                format!(
                    "SmbusPIIX4.bin not found in {} (os error 2), so RAM lighting is \
                     unavailable. Put SmbusPIIX4.bin from the signed PawnIO.Modules release \
                     (https://github.com/namazso/PawnIO.Modules/releases) next to candela.exe, \
                     or point smbus.pawnio_module_dir at its folder.",
                    dir.display()
                ),
            ),
            (
                OpenError::NotElevated,
                "Candela is not running as administrator, and PawnIO needs that to reach the \
                 SMBus: RAM lighting unavailable. Run Candela as administrator (for example as \
                 a service or an elevated scheduled task)."
                    .to_string(),
            ),
            (
                OpenError::Open(0x8007_0002),
                "cannot open the PawnIO driver (0x80070002); reinstall PawnIO or restart \
                 Windows. RAM lighting unavailable."
                    .to_string(),
            ),
            (
                OpenError::Load {
                    path: module.clone(),
                    code: E_NOT_SUPPORTED,
                },
                "PawnIO's SMBus module found no AMD FCH SMBus controller (PCI 1022:790B); RAM \
                 lighting unavailable."
                    .to_string(),
            ),
            (
                OpenError::Load {
                    path: module.clone(),
                    code: 0x8007_000D,
                },
                format!(
                    "PawnIO refused {} (0x8007000D); use the unmodified signed module from the \
                     PawnIO.Modules release. RAM lighting unavailable.",
                    module.display()
                ),
            ),
        ];
        for (error, expected) in cases {
            assert_eq!(ram_note_on(&error, false), expected, "{error:?}");
        }
        // On an Intel board the module finds no controller of its kind: said so.
        let none = OpenError::Load { path: module.clone(), code: E_NOT_SUPPORTED };
        assert!(ram_note_on(&none, true).contains("Intel's memory bus, which Candela can't use yet"));
    }

    /// No other test holds a PawnIO handle (none opens on Linux).
    #[cfg(not(windows))]
    #[test]
    fn every_open_pawnio_handle_is_counted_until_it_is_closed() {
        assert_eq!(open_handles(), 0);
        let one = Counted::new();
        let two = Counted::new();
        assert_eq!(open_handles(), 2);
        drop(one);
        assert_eq!(open_handles(), 1);
        drop(two);
        assert_eq!(open_handles(), 0);
    }
}
