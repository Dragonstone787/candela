//! Small safe wrappers over the Win32 calls of the Windows-only parts: named
//! mutexes (HWiNFO's, and the `Access_USB_Sensors` lock sensor programs share),
//! copying a named shared memory section, the System32 folder, and asking a device
//! (a drive, a volume) something with `DeviceIoControl`.

use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_FILE_NOT_FOUND, GENERIC_READ, GetLastError, HANDLE, INVALID_HANDLE_VALUE, WAIT_ABANDONED, WAIT_OBJECT_0,
    WAIT_TIMEOUT,
};
use windows_sys::Win32::System::Memory::{
    FILE_MAP_READ, MEM_COMMIT, MEMORY_BASIC_INFORMATION, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile,
    OpenFileMappingW, UnmapViewOfFile, VirtualQuery,
};
use windows_sys::Win32::System::Threading::{
    CreateMutexW, MUTEX_MODIFY_STATE, OpenMutexW, ReleaseMutex, SYNCHRONIZATION_SYNCHRONIZE,
    WaitForSingleObject,
};

/// A NUL-terminated UTF-16 copy of `s`.
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Owns a kernel handle and closes it on drop.
struct Handle(HANDLE);

// SAFETY: a kernel object handle may be used and closed from any thread.
unsafe impl Send for Handle {}
// SAFETY: the calls made with it (waiting on and releasing a mutex, mapping a
// section) are thread-safe in the kernel.
unsafe impl Sync for Handle {}

impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: the handle was returned by a successful Win32 call and is closed once.
            unsafe { CloseHandle(self.0) };
        }
    }
}

/// A named Win32 mutex.
pub(crate) struct NamedMutex {
    handle: Handle,
}

impl NamedMutex {
    /// Opens the mutex, creating it if no other program has yet.
    pub(crate) fn create(name: &str) -> io::Result<Self> {
        let name = wide(name);
        // SAFETY: `name` is NUL-terminated and outlives the call; null attributes are allowed.
        let h = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
        if h.is_null() {
            return Err(io::Error::last_os_error());
        }
        Ok(Self { handle: Handle(h) })
    }

    /// Opens an existing mutex.
    pub(crate) fn open(name: &str) -> io::Result<Self> {
        let name = wide(name);
        // SAFETY: `name` is NUL-terminated and outlives the call.
        let h = unsafe {
            OpenMutexW(
                SYNCHRONIZATION_SYNCHRONIZE | MUTEX_MODIFY_STATE,
                0,
                name.as_ptr(),
            )
        };
        if h.is_null() {
            return Err(io::Error::last_os_error());
        }
        Ok(Self { handle: Handle(h) })
    }

    fn wait(&self, timeout: Duration) -> io::Result<bool> {
        let ms = u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX - 1);
        // SAFETY: the handle is a valid mutex handle owned by `self`.
        match unsafe { WaitForSingleObject(self.handle.0, ms) } {
            // An abandoned mutex (its owner died) is ours now.
            WAIT_OBJECT_0 | WAIT_ABANDONED => Ok(true),
            WAIT_TIMEOUT => Ok(false),
            _ => Err(io::Error::last_os_error()),
        }
    }

    fn release(&self) {
        // SAFETY: called once per successful wait, on the thread that waited.
        unsafe { ReleaseMutex(self.handle.0) };
    }

    /// Waits up to `timeout`; `None` if another program kept the mutex.
    pub(crate) fn lock(&self, timeout: Duration) -> io::Result<Option<MutexGuard<'_>>> {
        Ok(self.wait(timeout)?.then_some(MutexGuard { mutex: self }))
    }

    /// Like [`NamedMutex::lock`], with a guard that keeps the mutex alive itself.
    /// The guard must be dropped on the thread that locked it.
    pub(crate) fn lock_owned(
        this: &Arc<Self>,
        timeout: Duration,
    ) -> io::Result<Option<OwnedGuard>> {
        Ok(this.wait(timeout)?.then(|| OwnedGuard {
            mutex: Arc::clone(this),
        }))
    }
}

/// Releases the mutex on drop.
pub(crate) struct MutexGuard<'a> {
    mutex: &'a NamedMutex,
}

impl Drop for MutexGuard<'_> {
    fn drop(&mut self) {
        self.mutex.release();
    }
}

/// Releases the mutex on drop; owns a reference to it.
pub(crate) struct OwnedGuard {
    mutex: Arc<NamedMutex>,
}

impl Drop for OwnedGuard {
    fn drop(&mut self) {
        self.mutex.release();
    }
}

/// Unmaps a view on drop.
struct View(MEMORY_MAPPED_VIEW_ADDRESS);

impl Drop for View {
    fn drop(&mut self) {
        // SAFETY: the view was returned by a successful MapViewOfFile.
        unsafe { UnmapViewOfFile(self.0) };
    }
}

/// Copies the named shared memory section into `out`. `needed` gets the first
/// bytes (up to 64) and says how many bytes the content occupies; the copy is
/// limited to that. Returns `Ok(false)` when the section does not exist.
pub(crate) fn read_shared_memory(
    name: &str,
    out: &mut Vec<u8>,
    needed: impl Fn(&[u8]) -> Option<usize>,
) -> io::Result<bool> {
    let name = wide(name);
    // SAFETY: `name` is NUL-terminated and outlives the call.
    let mapping = unsafe { OpenFileMappingW(FILE_MAP_READ, 0, name.as_ptr()) };
    if mapping.is_null() {
        // SAFETY: trivially safe; reads the calling thread's last error.
        let err = unsafe { GetLastError() };
        if err == ERROR_FILE_NOT_FOUND {
            return Ok(false);
        }
        return Err(io::Error::from_raw_os_error(err as i32));
    }
    let mapping = Handle(mapping);
    // SAFETY: valid mapping handle; offset 0 and length 0 map the whole section.
    let view = unsafe { MapViewOfFile(mapping.0, FILE_MAP_READ, 0, 0, 0) };
    if view.Value.is_null() {
        return Err(io::Error::last_os_error());
    }
    let view = View(view);
    // SAFETY: MEMORY_BASIC_INFORMATION is plain data; all-zero is a valid value.
    let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: `info` is writable and its size is passed.
    let n = unsafe {
        VirtualQuery(
            view.0.Value,
            &mut info,
            std::mem::size_of::<MEMORY_BASIC_INFORMATION>(),
        )
    };
    if n == 0 {
        return Err(io::Error::last_os_error());
    }
    // Only committed memory is there to read: a section made with SEC_RESERVE has
    // a size but no pages behind it, and touching it ends the process.
    let region = if info.State == MEM_COMMIT { info.RegionSize } else { 0 };
    let src = view.0.Value as *const u8;

    // The section is written by another process: copy with raw pointer reads
    // instead of forming a slice over shared memory.
    let mut head = [0u8; 64];
    let head_len = head.len().min(region);
    // SAFETY: the view is readable for `region` bytes and `head` has room for `head_len`.
    unsafe { std::ptr::copy_nonoverlapping(src, head.as_mut_ptr(), head_len) };
    let len = needed(&head[..head_len]).map_or(region, |n| n.min(region));
    out.clear();
    out.resize(len, 0);
    // SAFETY: `len <= region` bytes are readable and `out` has exactly `len` bytes.
    unsafe { std::ptr::copy_nonoverlapping(src, out.as_mut_ptr(), len) };
    drop(view);
    drop(mapping);
    Ok(true)
}

/// The Windows system folder (`C:\Windows\System32`), as Windows itself says
/// (never from an environment variable, which another program could set).
pub(crate) fn system_dir() -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;
    let mut buf = [0u16; 512];
    // SAFETY: the buffer is writable for its length, which is passed.
    let n = unsafe { GetSystemDirectoryW(buf.as_mut_ptr(), buf.len() as u32) } as usize;
    (n > 0 && n < buf.len()).then(|| PathBuf::from(std::ffi::OsString::from_wide(&buf[..n])))
}

/// A device opened to ask about it.
pub(crate) struct Device(Handle);

impl Device {
    /// Opens `path` (`\\.\PhysicalDrive0`, `\\.\C:`), shared with everyone: without
    /// access of its own, or `for_reading` (administrators). Never for writing.
    pub(crate) fn open(path: &str, for_reading: bool) -> io::Result<Self> {
        use windows_sys::Win32::Storage::FileSystem::{
            CreateFileW, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
        };
        let path = wide(path);
        // SAFETY: `path` is NUL-terminated and outlives the call; null attributes and
        // no template are allowed.
        let h = unsafe {
            CreateFileW(
                path.as_ptr(),
                if for_reading { GENERIC_READ } else { 0 },
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                std::ptr::null(),
                OPEN_EXISTING,
                0,
                std::ptr::null_mut(),
            )
        };
        if h == INVALID_HANDLE_VALUE || h.is_null() {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(Handle(h)))
    }

    /// Asks with `code`; the answer, of at most `room` bytes.
    pub(crate) fn control(&self, code: u32, input: &[u8], room: usize) -> io::Result<Vec<u8>> {
        use windows_sys::Win32::System::IO::DeviceIoControl;
        // Words, so the answer's structure is aligned as the driver may expect.
        let mut out = vec![0u64; room.div_ceil(8)];
        let mut got = 0u32;
        // SAFETY: the handle is valid; both buffers are valid for the lengths given and
        // outlive the call, which isn't overlapped.
        let ok = unsafe {
            DeviceIoControl(
                self.0.0,
                code,
                if input.is_empty() { std::ptr::null() } else { input.as_ptr().cast() },
                input.len() as u32,
                out.as_mut_ptr().cast(),
                room as u32,
                &mut got,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut bytes: Vec<u8> = out.iter().flat_map(|w| w.to_ne_bytes()).collect();
        bytes.truncate((got as usize).min(room));
        Ok(bytes)
    }
}

/// The letters of the fixed drives (not DVDs, sticks and network shares).
pub(crate) fn drive_letters() -> Vec<char> {
    use windows_sys::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};
    /// `DRIVE_FIXED` of `fileapi.h`.
    const FIXED: u32 = 3;
    // SAFETY: trivially safe; returns a bit per letter.
    let mask = unsafe { GetLogicalDrives() };
    let fixed = |c: &char| {
        let root = wide(&format!(r"{c}:\"));
        // SAFETY: `root` is NUL-terminated and outlives the call.
        unsafe { GetDriveTypeW(root.as_ptr()) == FIXED }
    };
    ('A'..='Z').enumerate().filter(|(i, _)| mask & (1 << i) != 0).map(|(_, c)| c).filter(fixed).collect()
}

/// The size of the volume at `root` (`C:\`) and what is free for the user, bytes.
pub(crate) fn disk_space(root: &str) -> Option<(u64, u64)> {
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let root = wide(root);
    let (mut free, mut total) = (0u64, 0u64);
    // SAFETY: `root` is NUL-terminated, both numbers are writable, and the last may be null.
    let ok = unsafe { GetDiskFreeSpaceExW(root.as_ptr(), &mut free, &mut total, std::ptr::null_mut()) };
    (ok != 0).then_some((total, free))
}

/// How long the PC has been running.
pub(crate) fn uptime() -> Duration {
    use windows_sys::Win32::System::SystemInformation::GetTickCount64;
    // SAFETY: trivially safe.
    Duration::from_millis(unsafe { GetTickCount64() })
}
