//! Windows: PawnIO's LpcIO module (`LpcIO.bin` next to `candela.exe`, from the
//! signed PawnIO.Modules release 0.2.12), the ISA mutex, the board's name from
//! the registry, and the one [`Board`] the sensor source and the fan devices
//! share.

use super::board::{Board, LpcBackend, Platform, Session};
use super::chips::BoardName;
use super::device::BoardFans;
use super::lpc::ISA_MUTEX_NAME;
use super::records::RecordFile;
use super::rescue::{self, Recovered};
use super::source::SuperIoSource;
use super::{Clock, RealClock};
use candela_core::Device;
use candela_smbus::pawnio::{self, OpenError, PawnIoExec};
use candela_smbus::sysmutex::{NamedMutex, SystemMutex};
use std::path::PathBuf;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, Weak};

/// The module file.
pub(crate) const MODULE_FILE: &str = "LpcIO.bin";

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn open_failure(error: &OpenError) -> String {
    match error {
        OpenError::NotInstalled => "PawnIO is not installed, so Candela can't reach the motherboard's fan headers and sensors. Install it from https://pawnio.eu (or run `winget install namazso.PawnIO`).".into(),
        OpenError::NotElevated => "Candela runs without administrator rights, which PawnIO needs to reach the motherboard's fan headers. Use Run with administrator rights on the Devices page (or run `candela install`).".into(),
        OpenError::ModuleMissing { dir, error } => format!(
            "{MODULE_FILE} not found in {} ({error}). It comes with Candela for Windows: put it back next to candela.exe (it is also in the signed PawnIO.Modules release, https://github.com/namazso/PawnIO.Modules/releases).",
            dir.display()
        ),
        OpenError::ModuleInvalid { path } => format!(
            "{} is not a PawnIO module; replace it with the one that comes with Candela.",
            path.display()
        ),
        OpenError::LibraryLoad { path, error } => format!("cannot load {}: {error}; reinstall PawnIO.", path.display()),
        OpenError::LibraryFunctions { path } => format!("{} lacks the PawnIO functions; reinstall PawnIO.", path.display()),
        OpenError::Open(code) => format!("PawnIO's driver didn't open (0x{code:08X}); reinstall PawnIO."),
        OpenError::Load { code, .. } => format!("PawnIO refused {MODULE_FILE} (0x{code:08X})."),
    }
}

fn bios_value(name: &str) -> Option<String> {
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
    let wide = |s: &str| s.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
    let (key, value) = (wide("HARDWARE\\DESCRIPTION\\System\\BIOS"), wide(name));
    let mut buf = vec![0u16; 256];
    let mut size = (buf.len() * 2) as u32;
    // SAFETY: the key and value names are NUL-terminated, and `buf` holds `size` bytes.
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
    if rc != ERROR_SUCCESS {
        return None;
    }
    let len = (size as usize / 2).min(buf.len());
    let end = buf[..len].iter().position(|&c| c == 0).unwrap_or(len);
    let text = String::from_utf16_lossy(&buf[..end]).trim().to_string();
    (!text.is_empty()).then_some(text)
}

struct WinPlatform;

impl Platform for WinPlatform {
    fn module(&mut self) -> Result<Box<dyn PawnIoExec>, String> {
        let dir = pawnio::exe_dir().ok_or("can't find the folder candela.exe runs from")?;
        pawnio::open_module(&dir, MODULE_FILE)
            .map(|e| Box::new(e) as Box<dyn PawnIoExec>)
            .map_err(|e| open_failure(&e))
    }

    fn mutex(&mut self) -> Result<Box<dyn SystemMutex>, String> {
        NamedMutex::open(ISA_MUTEX_NAME)
            .map(|m| Box::new(m) as Box<dyn SystemMutex>)
            .map_err(|e| format!("can't open the ISA mutex: {e}"))
    }

    fn board(&mut self) -> BoardName {
        BoardName::new(
            bios_value("BaseBoardManufacturer").unwrap_or_default(),
            bios_value("BaseBoardProduct").unwrap_or_default(),
        )
    }

    fn clock(&self) -> Arc<dyn Clock> {
        Arc::new(RealClock)
    }
}

static SHARED: Mutex<Weak<Mutex<Board>>> = Mutex::new(Weak::new());
static SESSION: LazyLock<Arc<Mutex<Session>>> = LazyLock::new(Arc::default);

/// The board, opened (7.1, 7.6) when no one has it open; `true` when just opened.
pub(crate) fn shared() -> Result<(Arc<Mutex<Board>>, bool), String> {
    let mut slot = lock(&SHARED);
    if let Some(b) = slot.upgrade() {
        return Ok((b, false));
    }
    let board = Board::open(
        Box::new(WinPlatform),
        super::records_file().map(RecordFile::new),
        Arc::clone(&SESSION),
    )?;
    let b = Arc::new(Mutex::new(board));
    *slot = Arc::downgrade(&b);
    Ok((b, true))
}

/// 7.6 at start, as open question 45 has it: through module instances of its
/// own, which close again before the board is opened.
pub(crate) fn recover(path: PathBuf) -> Vec<Recovered> {
    rescue::recover_on(&mut WinPlatform, &RecordFile::new(path))
}

/// One device per chip whose headers Candela drives.
pub(crate) fn devices(_path: PathBuf) -> (Vec<Box<dyn Device>>, Vec<String>) {
    if crate::pawnio_cpu::KERNEL_PAUSED.load(std::sync::atomic::Ordering::SeqCst) {
        return (
            Vec::new(),
            vec!["motherboard fans: paused while PawnIO access is paused".into()],
        );
    }
    let (board, _) = match shared() {
        Ok(b) => b,
        Err(e) => return (Vec::new(), vec![format!("motherboard fans: {e}")]),
    };
    let (count, mut notes) = {
        let mut b = lock(&board);
        b.wait_for_busy();
        // The board went over every record again when it opened, with its chips
        // unlocked as at any start: what the recovery before it couldn't do is
        // out of date, and what still can't be done is in `attention`.
        super::set_attention(Vec::new());
        let mut notes = b.notes.clone();
        notes.extend(b.attention.iter().map(|t| format!("motherboard fans: {t}")));
        (b.chips.len(), notes)
    };
    let mut out: Vec<Box<dyn Device>> = Vec::new();
    for ci in 0..count {
        match LpcBackend::new(Arc::clone(&board), ci, Box::new(shared)) {
            Ok(backend) => out.push(Box::new(BoardFans::new(Box::new(backend)))),
            Err(why) => notes.push(why),
        }
    }
    (out, notes)
}

/// The sensor source.
pub(crate) fn source() -> SuperIoSource {
    SuperIoSource::new(Box::new(shared))
}
