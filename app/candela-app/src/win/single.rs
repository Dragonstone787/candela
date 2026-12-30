//! One app per signed-in user: a second start asks the first to show its window, and
//! the service tells it when an alert starts or ends.

use windows::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, WAIT_OBJECT_0,
};
use windows::Win32::System::Threading::{
    CreateEventW, CreateMutexW, EVENT_MODIFY_STATE, INFINITE, OpenEventW, SetEvent,
    WaitForSingleObject,
};
use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};
use windows::core::w;

/// The running app's claim: a named mutex for the session, the event a second start
/// sets to bring the window up, and the one the service sets when its alerts change
/// (`tray::look` there), for the app to read them now.
pub struct Instance {
    mutex: HANDLE,
    show: HANDLE,
    look: HANDLE,
}

// SAFETY: the handles are plain kernel object handles, usable from any thread.
unsafe impl Send for Instance {}

impl Instance {
    /// Claims the app for this session; `None` when another copy already runs.
    pub fn acquire() -> Option<Self> {
        // SAFETY: plain kernel object calls; handles are closed on drop or below.
        unsafe {
            let mutex = CreateMutexW(None, false, w!("Local\\Candela.App.Instance")).ok()?;
            if GetLastError() == ERROR_ALREADY_EXISTS {
                let _ = CloseHandle(mutex);
                return None;
            }
            let show =
                CreateEventW(None, false, false, w!("Local\\Candela.App.Show")).unwrap_or_default();
            let look =
                CreateEventW(None, false, false, w!("Local\\Candela.App.Look")).unwrap_or_default();
            Some(Self { mutex, show, look })
        }
    }

    /// Calls `on_show` whenever another start of the app asks for the window, and
    /// `on_look` when the service's alerts changed.
    pub fn listen(
        &self,
        on_show: impl Fn() + Send + 'static,
        on_look: impl Fn() + Send + 'static,
    ) {
        each_time(self.show, on_show);
        each_time(self.look, on_look);
    }

    /// Gives up the claim early, so a new copy (after an update) can start.
    pub fn release(&mut self) {
        if !self.mutex.is_invalid() {
            // SAFETY: our own handle, closed once.
            let _ = unsafe { CloseHandle(self.mutex) };
            self.mutex = HANDLE::default();
        }
    }
}

/// Calls `then` each time `event` is set, on a thread of its own.
fn each_time(event: HANDLE, then: impl Fn() + Send + 'static) {
    if event.is_invalid() {
        return;
    }
    let event = event.0 as usize;
    std::thread::spawn(move || {
        let event = HANDLE(event as *mut _);
        // SAFETY: the event handle lives as long as the process (never closed).
        while unsafe { WaitForSingleObject(event, INFINITE) } == WAIT_OBJECT_0 {
            then();
        }
    });
}

/// Asks the running copy to show its window (and lets it take the foreground).
pub fn ask_running_copy_to_show() {
    for _ in 0..30 {
        // SAFETY: plain kernel object calls; the handle is closed after use.
        unsafe {
            if let Ok(event) = OpenEventW(EVENT_MODIFY_STATE, false, w!("Local\\Candela.App.Show"))
            {
                let _ = AllowSetForegroundWindow(ASFW_ANY);
                let _ = SetEvent(event);
                let _ = CloseHandle(event);
                return;
            }
        }
        // The first copy may be starting right now.
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}
