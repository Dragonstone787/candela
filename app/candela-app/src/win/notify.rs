//! Windows notifications for alerts (`notices.rs` says which, and what they say).
//!
//! A toast (`Windows.UI.Notifications`, part of Windows 10 and 11) under
//! Candela's own name and icon. Windows shows toasts only for an app id it knows;
//! an unpackaged program like this one makes its own known by writing
//! `HKCU\Software\Classes\AppUserModelId\Candela.App` (`DisplayName`, and
//! `IconUri`: a PNG of the program's icon next to the app's settings). Nothing is
//! installed, no Start-menu shortcut has to carry the id, and no COM server is
//! registered: a click reaches the app while it runs (`Activated`), which is
//! always while there are alerts to show, and opens the window on the alerts (or
//! on a notice's own page: a microphone's).
//!
//! Where toasts can't be made (an old or stripped-down Windows), a balloon from
//! the tray icon says the same; Windows 10 and 11 show it as a notification of
//! the program. Notifications Windows' settings turn off for Candela stay off.
//!
//! The toasts are urgent, so they show in Do Not Disturb too, which Windows turns
//! on by itself in games, once that is allowed. Windows 11 asks with the first one,
//! and until then shows only its question there, not the toast. So the app shows an
//! introduction beforehand, once, in a quiet moment (`App::introduce_alerts`).

use super::app::UserEvent;
use super::sys;
use crate::config;
use crate::log::log;
use crate::notices::{self, Notice};
use std::collections::VecDeque;
use tao::event_loop::EventLoopProxy;
use tray_icon::TrayIcon;
use windows::Data::Xml::Dom::XmlDocument;
use windows::Foundation::TypedEventHandler;
use windows::UI::Notifications::{NotificationSetting, ToastNotification, ToastNotificationManager, ToastNotifier};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Shell::{
    NIF_INFO, NIIF_NOSOUND, NIIF_RESPECT_QUIET_TIME, NIIF_WARNING, NIM_MODIFY, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows::core::{HSTRING, IInspectable};

/// Candela's app id for notifications.
const APP_ID: &str = "Candela.App";
/// Where Windows reads what the app id is called and its icon.
const APP_ID_KEY: &str = r"Software\Classes\AppUserModelId\Candela.App";
/// Windows' own settings for the app id's notifications, only read here.
const SETTINGS_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Notifications\Settings\Candela.App";
/// The program's icon as a PNG (build.rs takes it from `resources/candela.ico`).
const ICON_PNG: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/notify-icon.png"));
/// Toasts kept, so a click on one in the notification centre still reaches the
/// app (their click handlers live as long as they do).
const KEEP: usize = 16;
/// The first Windows build that knows urgent toasts (Windows 10 2004).
const URGENT_BUILD: u32 = 19041;

/// Shows the notifications.
pub struct Notifier {
    /// `None` where toasts can't be made: balloons then.
    toasts: Option<ToastNotifier>,
    /// This Windows knows urgent toasts.
    urgent: bool,
    proxy: EventLoopProxy<UserEvent>,
    shown: VecDeque<ToastNotification>,
}

/// What became of a toast.
enum Shown {
    Toast(ToastNotification),
    /// Turned off in Windows' settings (for Candela, for every app, or by policy).
    Off(NotificationSetting),
}

impl Notifier {
    /// Makes Candela's app id known to Windows (for this account) and readies
    /// the toasts. Call on the main thread.
    pub fn new(proxy: EventLoopProxy<UserEvent>) -> Self {
        register();
        let toasts = match ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(APP_ID)) {
            Ok(n) => Some(n),
            Err(e) => {
                log!("notifications: no toasts here ({e}); balloons from the tray icon instead");
                None
            }
        };
        Self {
            toasts,
            urgent: sys::windows_build().is_some_and(|b| b >= URGENT_BUILD),
            proxy,
            shown: VecDeque::new(),
        }
    }

    /// Whether Windows is still to ask if Candela's urgent notifications may show in
    /// Do Not Disturb. It does with the first one, and keeps the answer (0 or 1),
    /// which is the user's to give.
    pub fn to_be_asked(&self) -> bool {
        let root = windows::Win32::System::Registry::HKEY_CURRENT_USER;
        self.urgent
            && self.toasts.as_ref().is_some_and(|t| turned_off(t).is_none())
            && sys::reg_dword(root, SETTINGS_KEY, "AllowUrgentNotifications").is_none()
    }

    /// Shows `notice`: a toast, else a balloon from `tray`.
    pub fn show(&mut self, notice: &Notice, tray: Option<&TrayIcon>) {
        if self.show_toast(notice) {
            return;
        }
        match tray {
            Some(tray) if balloon(tray, notice) => log!("notification (balloon): {}: {}", notice.title, notice.text),
            _ => log!("cannot show a notification: {}: {}", notice.title, notice.text),
        }
    }

    /// Shows `notice` as a toast, unless Windows' settings turn them off; false when
    /// it can't.
    pub fn show_toast(&mut self, notice: &Notice) -> bool {
        let Some(notifier) = &self.toasts else {
            return false;
        };
        // The alert's last one leaves the screen first: Windows can hold back the one
        // that takes its place, and its sound, for some seconds.
        let tag = tag(notice);
        self.shown.retain(|last| {
            let same = last.Tag().is_ok_and(|t| t == tag);
            if same {
                let _ = notifier.Hide(last);
            }
            !same
        });
        match toast(notifier, &self.proxy, notice, self.urgent) {
            Ok(Shown::Toast(t)) => {
                log!("notification: {}: {}", notice.title, notice.text);
                self.shown.push_back(t);
                while self.shown.len() > KEEP {
                    self.shown.pop_front();
                }
                true
            }
            Ok(Shown::Off(setting)) => {
                log!("notification not shown, Windows' settings turn them off ({}): {}", setting.0, notice.title);
                true
            }
            Err(e) => {
                log!("cannot show a notification as a toast: {e}");
                false
            }
        }
    }
}

/// How Windows' settings turn Candela's notifications off, where they do. Some
/// Windows versions can't tell before the first toast: not off then.
fn turned_off(notifier: &ToastNotifier) -> Option<NotificationSetting> {
    notifier.Setting().ok().filter(|s| *s != NotificationSetting::Enabled)
}

/// Writes the app id's name and icon for Windows, where they aren't already.
fn register() {
    let icon = config::notify_icon_path().filter(|path| {
        if std::fs::read(path).is_ok_and(|b| b == ICON_PNG) {
            return true;
        }
        let written = crate::files::write_atomic(path, ICON_PNG, crate::elevation::is_elevated());
        if let Err(e) = &written {
            log!("notifications: cannot write their icon {}: {e}", path.display());
        }
        written.is_ok()
    });
    let mut values = vec![("DisplayName", "Candela".to_string())];
    if let Some(path) = icon {
        values.push(("IconUri", path.display().to_string()));
    }
    for (name, value) in values {
        let root = windows::Win32::System::Registry::HKEY_CURRENT_USER;
        if sys::reg_string(root, APP_ID_KEY, Some(name)).as_deref() == Some(value.as_str()) {
            continue;
        }
        if let Err(e) = sys::set_user_string(APP_ID_KEY, name, &value) {
            log!("notifications: {e}");
        }
    }
}

/// One per alert in the notification centre: a newer one takes its place.
fn tag(notice: &Notice) -> HSTRING {
    HSTRING::from(notice.alert.chars().take(64).collect::<String>())
}

/// Shows `notice` as a toast.
fn toast(
    notifier: &ToastNotifier,
    proxy: &EventLoopProxy<UserEvent>,
    notice: &Notice,
    urgent: bool,
) -> windows::core::Result<Shown> {
    if let Some(setting) = turned_off(notifier) {
        return Ok(Shown::Off(setting));
    }
    let doc = XmlDocument::new()?;
    doc.LoadXml(&HSTRING::from(notices::toast_xml(notice, urgent)))?;
    let toast = ToastNotification::CreateToastNotification(&doc)?;
    toast.SetTag(&tag(notice))?;
    toast.SetGroup(&HSTRING::from("alerts"))?;
    let proxy = proxy.clone();
    let page = notice.page.clone();
    toast.Activated(&TypedEventHandler::<ToastNotification, IInspectable>::new(move |_, _| {
        let _ = proxy.send_event(match &page {
            Some(page) => UserEvent::ShowPage(page.clone()),
            None => UserEvent::ShowAlerts,
        });
        Ok(())
    }))?;
    notifier.Show(&toast)?;
    Ok(Shown::Toast(toast))
}

/// Shows `notice` as a balloon from the tray icon; false when it can't.
fn balloon(tray: &TrayIcon, notice: &Notice) -> bool {
    let mut data = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: HWND(tray.window_handle()),
        uFlags: NIF_INFO,
        dwInfoFlags: NIIF_WARNING | NIIF_RESPECT_QUIET_TIME,
        ..Default::default()
    };
    if notice.silent {
        data.dwInfoFlags |= NIIF_NOSOUND;
    }
    copy_into(&mut data.szInfoTitle, &notice.title);
    let text = if notice.text.is_empty() { &notice.title } else { &notice.text };
    copy_into(&mut data.szInfo, text);
    // tray-icon numbers its icons from 1 and doesn't say which is which: the app
    // has one, the first number the change is taken for.
    (1..=8).any(|id| {
        data.uID = id;
        // SAFETY: `data` is a whole NOTIFYICONDATAW with its size set.
        unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) }.as_bool()
    })
}

/// Copies `text` into a fixed UTF-16 field, cut to fit (never within a
/// character), ending in a 0.
fn copy_into(field: &mut [u16], text: &str) {
    let mut units: Vec<u16> = text.encode_utf16().take(field.len() - 1).collect();
    if units.last().is_some_and(|u| (0xD800..0xDC00).contains(u)) {
        units.pop();
    }
    field[..units.len()].copy_from_slice(&units);
    field[units.len()] = 0;
}
