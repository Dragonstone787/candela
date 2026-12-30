//! The system-wide SMBus mutex that Windows hardware tools share.
//!
//! PawnIO's SMBus modules don't take a lock themselves: their documentation asks
//! every program that uses them to hold the named mutex
//! `Global\Access_SMBUS.HTP.Method` around each SMBus transaction, so two programs
//! never drive the chipset's SMBus controller at the same time. OpenRGB holds it
//! (by default); HWiNFO and AIDA64 are said to share the name, which their makers
//! haven't confirmed; Libre Hardware Monitor's current list of locks doesn't have it
//! (docs/research/other-software-windows.md, E.6). Candela holds it around every
//! transaction it sends over PawnIO.

use candela_core::DeviceResult;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

/// Name of the shared mutex.
pub const SMBUS_MUTEX_NAME: &str = "Global\\Access_SMBUS.HTP.Method";

/// How long to wait for another program to release the mutex before giving up on
/// one transaction. Sensor tools hold it for a few milliseconds at a time.
pub const LOCK_TIMEOUT: Duration = Duration::from_millis(250);

/// How an acquisition went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Acquired {
    /// The mutex was free or released normally.
    Clean,
    /// The previous owner exited while holding it. We own it now, but the bus may
    /// have been left mid-transaction (the PawnIO module resets a busy controller).
    Abandoned,
}

/// A cross-process mutex: the real named mutex on Windows, a fake in tests.
pub trait SystemMutex: Send {
    /// Waits at most `timeout`; [`candela_core::DeviceError::Timeout`] if another
    /// program still holds it.
    fn acquire(&self, timeout: Duration) -> DeviceResult<Acquired>;
    /// Releases a mutex acquired by this thread.
    fn release(&self);
}

/// Runs `f` while holding `mutex`, releasing it afterwards whatever `f` returns.
/// If the mutex cannot be had within `timeout`, `f` does not run at all.
pub fn with_lock<T>(
    mutex: &dyn SystemMutex,
    timeout: Duration,
    f: impl FnOnce() -> DeviceResult<T>,
) -> DeviceResult<T> {
    with_lock_noting(mutex, timeout, None, |_| f())
}

/// [`with_lock`] that also counts in `abandoned` the times the mutex came from a
/// program that exited while holding it (the bus state is then unknown, which the
/// memory stick driver acts on: [`crate::dram_lighting`]), and tells `f` whether
/// this hold did.
pub fn with_lock_noting<T>(
    mutex: &dyn SystemMutex,
    timeout: Duration,
    abandoned: Option<&AtomicU64>,
    f: impl FnOnce(bool) -> DeviceResult<T>,
) -> DeviceResult<T> {
    let was_abandoned = mutex.acquire(timeout)? == Acquired::Abandoned;
    if was_abandoned {
        tracing::warn!("another program exited while holding a mutex hardware tools share; continuing");
        if let Some(count) = abandoned {
            count.fetch_add(1, Ordering::AcqRel);
        }
    }
    let _release = Release(mutex);
    f(was_abandoned)
}

struct Release<'a>(&'a dyn SystemMutex);

impl Drop for Release<'_> {
    fn drop(&mut self) {
        self.0.release();
    }
}

#[cfg(windows)]
pub use win::NamedMutex;

#[cfg(windows)]
mod win {
    use super::{Acquired, SystemMutex};
    use candela_core::{DeviceError, DeviceResult};
    use std::time::Duration;
    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_ACCESS_DENIED, GetLastError, HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0,
        WAIT_TIMEOUT,
    };
    use windows_sys::Win32::System::Threading::{
        CreateMutexW, MUTEX_MODIFY_STATE, OpenMutexW, ReleaseMutex, SYNCHRONIZATION_SYNCHRONIZE,
        WaitForSingleObject,
    };

    /// A named Win32 mutex.
    pub struct NamedMutex {
        handle: HANDLE,
    }

    // The handle is only a kernel object reference; ownership of the mutex itself
    // is tracked per thread by Windows, and every acquire/release pair happens on
    // the bus thread.
    unsafe impl Send for NamedMutex {}

    impl NamedMutex {
        /// Opens (or creates) the mutex called `name`. One another program made
        /// with fewer rights for others (a service under SYSTEM with the default
        /// ones) refuses the full rights creating asks for: it is opened with only
        /// the rights to wait for it and release it.
        pub fn open(name: &str) -> std::io::Result<Self> {
            let wide: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
            // SAFETY: `wide` is a NUL-terminated UTF-16 string that outlives the
            // call; a null security descriptor means the default one.
            let handle = unsafe { CreateMutexW(std::ptr::null(), 0, wide.as_ptr()) };
            if !handle.is_null() {
                return Ok(Self { handle });
            }
            // SAFETY: no other call in between.
            if unsafe { GetLastError() } != ERROR_ACCESS_DENIED {
                return Err(std::io::Error::last_os_error());
            }
            // SAFETY: as above.
            let handle = unsafe {
                OpenMutexW(
                    SYNCHRONIZATION_SYNCHRONIZE | MUTEX_MODIFY_STATE,
                    0,
                    wide.as_ptr(),
                )
            };
            if handle.is_null() {
                return Err(std::io::Error::last_os_error());
            }
            Ok(Self { handle })
        }
    }

    impl SystemMutex for NamedMutex {
        fn acquire(&self, timeout: Duration) -> DeviceResult<Acquired> {
            // Never pass INFINITE (u32::MAX).
            let ms = u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX - 1);
            // SAFETY: the handle is valid until drop.
            match unsafe { WaitForSingleObject(self.handle, ms) } {
                WAIT_OBJECT_0 => Ok(Acquired::Clean),
                WAIT_ABANDONED => Ok(Acquired::Abandoned),
                WAIT_TIMEOUT => Err(DeviceError::Timeout),
                _ => Err(DeviceError::Io(format!(
                    "waiting for a mutex hardware tools share failed: {}",
                    std::io::Error::last_os_error()
                ))),
            }
        }

        fn release(&self) {
            // SAFETY: only called after a successful acquire on this thread.
            unsafe { ReleaseMutex(self.handle) };
        }
    }

    impl Drop for NamedMutex {
        fn drop(&mut self) {
            // SAFETY: the handle came from CreateMutexW and is closed once.
            unsafe { CloseHandle(self.handle) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock::FakeMutex;
    use candela_core::DeviceError;
    use std::sync::{Arc, Mutex};

    fn journal() -> Arc<Mutex<Vec<String>>> {
        Arc::default()
    }

    #[test]
    fn holds_the_mutex_exactly_around_the_work() {
        let j = journal();
        let m = FakeMutex::new(Arc::clone(&j));
        let r = with_lock(&m, LOCK_TIMEOUT, || {
            j.lock().unwrap().push("work".into());
            Ok(7)
        });
        assert_eq!(r.unwrap(), 7);
        assert_eq!(*j.lock().unwrap(), ["lock Clean", "work", "unlock"]);
        assert!(!m.is_held());
    }

    #[test]
    fn releases_even_when_the_work_fails() {
        let j = journal();
        let m = FakeMutex::new(Arc::clone(&j));
        let r: DeviceResult<()> =
            with_lock(&m, LOCK_TIMEOUT, || Err(DeviceError::Io("nack".into())));
        assert!(matches!(r, Err(DeviceError::Io(_))));
        assert_eq!(*j.lock().unwrap(), ["lock Clean", "unlock"]);
        assert!(!m.is_held());
    }

    #[test]
    fn does_nothing_when_another_program_keeps_the_mutex() {
        let j = journal();
        let m = FakeMutex::new(Arc::clone(&j));
        m.set_outcome(None);
        let ran = std::cell::Cell::new(false);
        let r = with_lock(&m, LOCK_TIMEOUT, || {
            ran.set(true);
            Ok(())
        });
        assert!(matches!(r, Err(DeviceError::Timeout)));
        assert!(!ran.get());
        assert_eq!(*j.lock().unwrap(), ["lock timed out after 250ms"]);
    }

    #[test]
    fn an_abandoned_mutex_is_ours_and_still_released() {
        let j = journal();
        let m = FakeMutex::new(Arc::clone(&j));
        m.set_outcome(Some(Acquired::Abandoned));
        with_lock(&m, LOCK_TIMEOUT, || Ok(())).unwrap();
        assert_eq!(*j.lock().unwrap(), ["lock Abandoned", "unlock"]);
    }

    #[test]
    fn an_abandoned_mutex_is_counted_and_told_to_the_work() {
        let j = journal();
        let m = FakeMutex::new(Arc::clone(&j));
        let seen = AtomicU64::new(0);
        assert!(!with_lock_noting(&m, LOCK_TIMEOUT, Some(&seen), Ok).unwrap());
        assert_eq!(seen.load(Ordering::Acquire), 0);
        m.set_outcome(Some(Acquired::Abandoned));
        assert!(with_lock_noting(&m, LOCK_TIMEOUT, Some(&seen), Ok).unwrap());
        assert!(with_lock_noting(&m, LOCK_TIMEOUT, Some(&seen), Ok).unwrap());
        m.set_outcome(Some(Acquired::Clean));
        assert!(!with_lock_noting(&m, LOCK_TIMEOUT, Some(&seen), Ok).unwrap());
        assert_eq!(
            seen.load(Ordering::Acquire),
            2,
            "each abandoned hold counts once"
        );
        assert!(!m.is_held());
    }

    #[test]
    fn the_name_matches_the_other_tools() {
        assert_eq!(SMBUS_MUTEX_NAME, r"Global\Access_SMBUS.HTP.Method");
    }

    /// A mutex whose rights let others only wait and release (as a service's with
    /// the default rights lets administrators) is still opened and held.
    #[cfg(windows)]
    #[test]
    fn a_mutex_another_program_made_with_fewer_rights_is_opened() {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::Security::{
            ACL, ACL_REVISION, AddAccessAllowedAce, AllocateAndInitializeSid, FreeSid,
            InitializeAcl, InitializeSecurityDescriptor, PSID, SECURITY_ATTRIBUTES,
            SECURITY_DESCRIPTOR, SECURITY_WORLD_SID_AUTHORITY, SetSecurityDescriptorDacl,
        };
        use windows_sys::Win32::System::Threading::{
            CreateMutexW, MUTEX_MODIFY_STATE, SYNCHRONIZATION_SYNCHRONIZE,
        };
        let name = format!("Local\\candela-test-rights-{}", std::process::id());
        let wide: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
        let mut acl = [0u64; 16];
        let mut sd = SECURITY_DESCRIPTOR::default();
        let mut everyone: PSID = std::ptr::null_mut();
        // SAFETY: every pointer is to a local that outlives the calls; the ACL buffer
        // is 128 bytes, enough for one access-allowed entry; the SID is freed below.
        let made = unsafe {
            let acl = acl.as_mut_ptr().cast::<ACL>();
            let world = &SECURITY_WORLD_SID_AUTHORITY;
            let sid = AllocateAndInitializeSid(world, 1, 0, 0, 0, 0, 0, 0, 0, 0, &mut everyone);
            assert_ne!(sid, 0);
            assert_ne!(InitializeAcl(acl, 128, ACL_REVISION), 0);
            let rights = SYNCHRONIZATION_SYNCHRONIZE | MUTEX_MODIFY_STATE;
            assert_ne!(AddAccessAllowedAce(acl, ACL_REVISION, rights, everyone), 0);
            assert_ne!(InitializeSecurityDescriptor((&raw mut sd).cast(), 1), 0);
            assert_ne!(SetSecurityDescriptorDacl((&raw mut sd).cast(), 1, acl, 0), 0);
            let attributes = SECURITY_ATTRIBUTES {
                nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: (&raw mut sd).cast(),
                bInheritHandle: 0,
            };
            let h = CreateMutexW(&attributes, 0, wide.as_ptr());
            FreeSid(everyone);
            h
        };
        assert!(!made.is_null());
        let m = NamedMutex::open(&name).unwrap();
        assert_eq!(m.acquire(LOCK_TIMEOUT).unwrap(), Acquired::Clean);
        m.release();
        drop(m);
        // SAFETY: the handle came from CreateMutexW above and is closed once.
        unsafe { CloseHandle(made) };
    }
}
