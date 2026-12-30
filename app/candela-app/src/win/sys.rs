//! Small Win32 helpers: the registry, message boxes, COM on worker threads, the
//! system theme and opening links outside the app.

use std::path::PathBuf;
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, HWND, RECT};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, REG_SZ, RRF_RT_REG_BINARY, RRF_RT_REG_DWORD,
    RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW,
};
use windows::Win32::UI::Shell::{
    QUNS_ACCEPTS_NOTIFICATIONS, SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify,
    SHQueryUserNotificationState, ShellExecuteW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    IDYES, IsZoomed, MB_ICONERROR, MB_ICONINFORMATION, MB_ICONQUESTION, MB_ICONWARNING, MB_OK,
    MB_SETFOREGROUND, MB_TOPMOST,
    MB_YESNO, MESSAGEBOX_STYLE, MessageBoxW, SPI_GETWORKAREA, SW_SHOWNORMAL,
    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
};
use windows::core::{HSTRING, PCWSTR, w};

/// COM for the calling thread (the Task Scheduler and the shell need it).
pub struct Com(bool);

impl Com {
    pub fn init() -> Self {
        // SAFETY: balanced by CoUninitialize in Drop when it succeeded.
        Self(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok())
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: this thread's successful CoInitializeEx.
            unsafe { CoUninitialize() };
        }
    }
}

/// Has Explorer drop the icons it cached (it would go on showing the old icon of
/// an updated program on its shortcuts), the way installers do it.
pub fn refresh_shell_icons() {
    // SAFETY: a notification that takes no items.
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
}

/// Whether something that can wait may show now: someone is at the desktop, with no
/// game, film or presentation filling the screen and no lock or screen saver on.
pub fn quiet_moment() -> bool {
    // SAFETY: a plain query.
    unsafe { SHQueryUserNotificationState() }.is_ok_and(|s| s == QUNS_ACCEPTS_NOTIFICATIONS)
}

/// The part of the primary monitor the taskbar leaves: `(x, y, width, height)` in
/// physical pixels.
pub fn work_area() -> Option<(i32, i32, i32, i32)> {
    let mut area = RECT::default();
    // SAFETY: Windows fills in the rectangle it is given.
    let told = unsafe {
        let area = Some((&raw mut area).cast());
        SystemParametersInfoW(SPI_GETWORKAREA, 0, area, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0))
    };
    let (width, height) = (area.right - area.left, area.bottom - area.top);
    (told.is_ok() && width > 0 && height > 0).then_some((area.left, area.top, width, height))
}

/// Whether the window is maximised, by Windows. (tao's `is_maximized` still says no
/// while it tells of the move that comes with maximising.)
pub fn maximised(window: isize) -> bool {
    // SAFETY: a plain query; a handle that is no window's any more answers no.
    unsafe { IsZoomed(HWND(window as _)) }.as_bool()
}

/// The kind of a message box.
#[derive(Clone, Copy)]
pub enum Kind {
    Info,
    Warning,
    Error,
}

fn message_box(text: &str, style: MESSAGEBOX_STYLE) -> i32 {
    // SAFETY: plain MessageBoxW with valid strings; no owner window.
    unsafe {
        MessageBoxW(
            None,
            &HSTRING::from(text),
            w!("Candela"),
            style | MB_SETFOREGROUND | MB_TOPMOST,
        )
    }
    .0
}

fn icon(kind: Kind) -> MESSAGEBOX_STYLE {
    match kind {
        Kind::Info => MB_ICONINFORMATION,
        Kind::Warning => MB_ICONWARNING,
        Kind::Error => MB_ICONERROR,
    }
}

/// Shows a message on a thread of its own, so nothing waits for it.
pub fn message(text: impl Into<String>, kind: Kind) {
    let text = text.into();
    std::thread::spawn(move || message_box(&text, MB_OK | icon(kind)));
}

/// Shows a message and waits until it is closed (before the app quits, which
/// would take a message on another thread with it).
pub fn message_and_wait(text: &str, kind: Kind) {
    message_box(text, MB_OK | icon(kind));
}

/// Asks a yes/no question and waits for the answer.
pub fn ask(text: &str) -> bool {
    message_box(text, MB_YESNO | MB_ICONQUESTION) == IDYES.0
}

/// Opens a web address (or `mailto:`) with the program Windows has for it.
pub fn open_external(url: &str) {
    // SAFETY: plain ShellExecuteW with valid strings.
    let r = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            &HSTRING::from(url),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    if r.0 as isize <= 32 {
        crate::log::log!("could not open {url} (ShellExecute {})", r.0 as isize);
    }
}

fn reg_get(root: HKEY, subkey: &str, value: Option<&str>, flags: u32) -> Option<Vec<u8>> {
    let subkey = HSTRING::from(subkey);
    let value = value.map(HSTRING::from);
    let value_ptr = value
        .as_ref()
        .map_or(PCWSTR::null(), |v| PCWSTR(v.as_ptr()));
    let flags = windows::Win32::System::Registry::REG_ROUTINE_FLAGS(flags);
    let mut size = 0u32;
    // SAFETY: a size query, then a read into a buffer of that size.
    unsafe {
        if RegGetValueW(root, &subkey, value_ptr, flags, None, None, Some(&mut size))
            != ERROR_SUCCESS
        {
            return None;
        }
        let mut data = vec![0u8; size as usize];
        let status = RegGetValueW(
            root,
            &subkey,
            value_ptr,
            flags,
            None,
            Some(data.as_mut_ptr().cast()),
            Some(&mut size),
        );
        if status != ERROR_SUCCESS {
            return None;
        }
        data.truncate(size as usize);
        Some(data)
    }
}

/// A `REG_SZ` value (`None` as the value name reads the key's default value).
pub fn reg_string(root: HKEY, subkey: &str, value: Option<&str>) -> Option<String> {
    let data = reg_get(root, subkey, value, RRF_RT_REG_SZ.0)?;
    let units: Vec<u16> = data
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .take_while(|&u| u != 0)
        .collect();
    Some(String::from_utf16_lossy(&units))
}

/// Windows' build number: 19045, 26200 (`None` when it can't be read).
pub fn windows_build() -> Option<u32> {
    let key = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
    reg_string(HKEY_LOCAL_MACHINE, key, Some("CurrentBuildNumber"))?.trim().parse().ok()
}

/// A `REG_DWORD` value.
pub fn reg_dword(root: HKEY, subkey: &str, value: &str) -> Option<u32> {
    let data = reg_get(root, subkey, Some(value), RRF_RT_REG_DWORD.0)?;
    Some(u32::from_le_bytes(data.get(..4)?.try_into().ok()?))
}

/// A `REG_BINARY` value.
pub fn reg_binary(root: HKEY, subkey: &str, value: &str) -> Option<Vec<u8>> {
    reg_get(root, subkey, Some(value), RRF_RT_REG_BINARY.0)
}

/// Writes a `REG_SZ` value under `HKEY_CURRENT_USER`, creating the key if needed.
pub fn set_user_string(subkey: &str, value: &str, data: &str) -> Result<(), String> {
    let mut units: Vec<u16> = data.encode_utf16().collect();
    units.push(0);
    // SAFETY: the buffer holds `units.len() * 2` bytes.
    let status = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            &HSTRING::from(subkey),
            &HSTRING::from(value),
            REG_SZ.0,
            Some(units.as_ptr().cast()),
            (units.len() * 2) as u32,
        )
    };
    if status == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(format!(
            "cannot write HKCU\\{subkey}\\{value} (error {})",
            status.0
        ))
    }
}

/// Deletes a value under `HKEY_CURRENT_USER`; a missing one is fine.
pub fn delete_user_value(subkey: &str, value: &str) -> Result<(), String> {
    // SAFETY: plain registry call with valid strings.
    let status = unsafe {
        RegDeleteKeyValueW(
            HKEY_CURRENT_USER,
            &HSTRING::from(subkey),
            &HSTRING::from(value),
        )
    };
    if status == ERROR_SUCCESS || status == ERROR_FILE_NOT_FOUND {
        Ok(())
    } else {
        Err(format!(
            "cannot delete HKCU\\{subkey}\\{value} (error {})",
            status.0
        ))
    }
}

/// Whether apps use the dark theme (Settings > Personalisation > Colours).
pub fn dark_theme() -> bool {
    reg_dword(
        HKEY_CURRENT_USER,
        r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
        "AppsUseLightTheme",
    ) == Some(0)
}

/// Whether the taskbar is light (Settings > Personalisation > Colours: Windows
/// mode), for a value drawn as the tray icon.
pub fn light_taskbar() -> bool {
    reg_dword(
        HKEY_CURRENT_USER,
        r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
        "SystemUsesLightTheme",
    ) == Some(1)
}

/// Microsoft Edge, from the App Paths registration.
pub fn edge_path() -> Option<PathBuf> {
    let key = r"Software\Microsoft\Windows\CurrentVersion\App Paths\msedge.exe";
    [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE]
        .into_iter()
        .filter_map(|root| reg_string(root, key, None))
        .map(|p| PathBuf::from(p.trim().trim_matches('"')))
        .find(|p| p.is_file())
}

/// The fallback when the app's own window can't be created: the website in an
/// Edge app window (no tabs or address bar), else in the default browser.
pub fn open_browser_window(url: &str) {
    if let Some(edge) = edge_path() {
        let spawned = std::process::Command::new(&edge)
            .arg(format!("--app={url}"))
            .spawn();
        match spawned {
            Ok(_) => return,
            Err(e) => crate::log::log!("could not start {}: {e}", edge.display()),
        }
    }
    open_external(url);
}
