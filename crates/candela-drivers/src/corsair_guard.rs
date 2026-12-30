//! The lock the other programs that talk to Corsair's USB controllers share
//! (FanControl, OpenRGB, SignalRGB, HWiNFO): the global named mutex
//! `Global\CorsairLinkReadWriteGuardMutex`, held for each whole exchange so their
//! reads and Candela's don't take each other's answers (research note
//! `corsair-icue-link.md` §10). Windows only; elsewhere every lock is granted at
//! once. The iCUE LINK hub and the Commander drivers take it. The Razer driver
//! takes the mutex of the same kind that OpenRGB holds while it writes to a Razer
//! device, `Global\RazerLinkReadWriteGuardMutex` ([`Guard::named`]); the Razer fan
//! controller the one Libre Hardware Monitor and Fan Control hold,
//! `Global\RazerReadWriteGuardMutex`.

#[cfg(test)]
thread_local! {
    /// Another program keeps every lock this thread asks for.
    pub(crate) static TAKEN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Another program keeps the next this many locks this thread asks for.
    pub(crate) static TAKEN_NEXT: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    /// This thread holds a lock now.
    pub(crate) static HOLDING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Corsair's mutex.
const CORSAIR: &str = "Global\\CorsairLinkReadWriteGuardMutex";

/// The shared lock, if it could be made.
pub(crate) struct Guard {
    #[cfg(windows)]
    mutex: Option<win::Mutex>,
}

/// The lock while held: released when dropped.
pub(crate) struct Held {
    #[cfg(windows)]
    mutex: Option<win::Raw>,
}

impl Guard {
    /// Opens (or creates) the shared lock. Without it Candela still works, only not
    /// in step with those programs (logged once).
    pub(crate) fn new() -> Self {
        Self::named(CORSAIR, "Corsair")
    }

    /// Opens (or creates) the global named mutex `name` that `who`'s programs share,
    /// as [`Guard::new`] does Corsair's.
    pub(crate) fn named(name: &str, who: &str) -> Self {
        #[cfg(windows)]
        {
            let mutex = match win::Mutex::open(name) {
                Ok(m) => Some(m),
                Err(e) => {
                    tracing::warn!("{who}: no shared lock with other {who} programs: {e}");
                    None
                }
            };
            Self { mutex }
        }
        #[cfg(not(windows))]
        {
            let _ = (name, who);
            Self {}
        }
    }

    /// A lock that is always granted (tests).
    #[cfg(test)]
    pub(crate) fn none() -> Self {
        Self {
            #[cfg(windows)]
            mutex: None,
        }
    }

    /// Waits up to `timeout_ms` for the lock; `None` when another program kept it
    /// all that time.
    pub(crate) fn lock(&self, timeout_ms: u32) -> Option<Held> {
        #[cfg(test)]
        {
            let next = TAKEN_NEXT.get();
            if next > 0 {
                TAKEN_NEXT.set(next - 1);
                return None;
            }
            if TAKEN.get() {
                return None;
            }
        }
        #[cfg(windows)]
        let held = match &self.mutex {
            Some(m) => m.lock(timeout_ms).then(|| Held { mutex: Some(m.raw()) }),
            None => Some(Held { mutex: None }),
        };
        #[cfg(not(windows))]
        let held = {
            let _ = timeout_ms;
            Some(Held {})
        };
        #[cfg(test)]
        HOLDING.set(held.is_some());
        held
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        #[cfg(windows)]
        if let Some(raw) = self.mutex {
            win::release(raw);
        }
        #[cfg(test)]
        HOLDING.set(false);
    }
}

#[cfg(windows)]
mod win {
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0};
    use windows_sys::Win32::Security::{
        InitializeSecurityDescriptor, SECURITY_ATTRIBUTES, SECURITY_DESCRIPTOR, SetSecurityDescriptorDacl,
    };
    use windows_sys::Win32::System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject};

    /// `SECURITY_DESCRIPTOR_REVISION`.
    const REVISION: u32 = 1;

    /// The mutex handle, copied into a held lock to release it.
    #[derive(Clone, Copy)]
    pub(crate) struct Raw(HANDLE);

    pub(crate) struct Mutex(HANDLE);

    // SAFETY: a Win32 mutex handle may be used from any thread; each lock is taken
    // and released on the thread that runs one exchange.
    unsafe impl Send for Mutex {}

    impl Mutex {
        /// Opens the mutex called `name`, creating it if no other program has: with a
        /// null DACL, so every program may take it whoever made it, as FanControl and
        /// OpenRGB do.
        pub(crate) fn open(name: &str) -> Result<Self, String> {
            let name: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
            // SAFETY: an all-zero SECURITY_DESCRIPTOR is valid storage for
            // InitializeSecurityDescriptor, which fills it in.
            let mut sd: SECURITY_DESCRIPTOR = unsafe { std::mem::zeroed() };
            let psd = (&raw mut sd).cast();
            // SAFETY: `psd` points at `sd`, which outlives both calls; a null DACL
            // pointer with "present" set grants everyone access.
            let ready = unsafe {
                InitializeSecurityDescriptor(psd, REVISION) != 0 && SetSecurityDescriptorDacl(psd, 1, std::ptr::null(), 0) != 0
            };
            if !ready {
                return Err(std::io::Error::last_os_error().to_string());
            }
            let sa = SECURITY_ATTRIBUTES {
                nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: psd,
                bInheritHandle: 0,
            };
            // SAFETY: `sa` and `name` (NUL-terminated) outlive the call.
            let handle = unsafe { CreateMutexW(&sa, 0, name.as_ptr()) };
            if handle.is_null() {
                return Err(std::io::Error::last_os_error().to_string());
            }
            Ok(Self(handle))
        }

        /// Waits for the mutex. A mutex its last owner never released (it ended) is
        /// ours as well.
        pub(crate) fn lock(&self, timeout_ms: u32) -> bool {
            // SAFETY: the handle is open until `self` drops.
            let r = unsafe { WaitForSingleObject(self.0, timeout_ms) };
            r == WAIT_OBJECT_0 || r == WAIT_ABANDONED
        }

        pub(crate) fn raw(&self) -> Raw {
            Raw(self.0)
        }
    }

    pub(crate) fn release(raw: Raw) {
        // SAFETY: called once per successful wait, on the same thread, while the
        // mutex is open (a held lock never outlives its guard).
        unsafe { ReleaseMutex(raw.0) };
    }

    impl Drop for Mutex {
        fn drop(&mut self) {
            // SAFETY: opened by `open`, closed exactly once.
            unsafe { CloseHandle(self.0) };
        }
    }
}
