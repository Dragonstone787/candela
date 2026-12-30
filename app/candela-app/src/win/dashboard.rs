//! A dashboard window: a plain borderless window that shows the pictures the service
//! draws, without a browser engine (docs/design/dashboard-windows.md).
//!
//! The window lives on the app's main thread, whose message loop serves it. A thread of
//! its own fetches the pictures and decodes them (`feed.rs`, `win/jpeg.rs`); the main
//! thread copies the last one to the window whenever Windows asks for it. The thread
//! touches the window only under the lock that says it still exists.

use super::jpeg::Decoder;
use super::sys::Com;
use crate::api::{Client, Link};
use crate::config;
use crate::feed::{Away, Canvas, Feed, Gate, Note, Pace};
use crate::log::log;
use crate::place::{self, Front, Rect};
use crate::words;
use std::cell::{Cell, RefCell};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{COLORREF, HANDLE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DWMWINDOWATTRIBUTE, DwmGetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLACK_BRUSH, BeginPaint, CLEARTYPE_QUALITY,
    CLIP_DEFAULT_PRECIS, COLORONCOLOR, CreateFontW, DC_BRUSH, DEFAULT_CHARSET, DIB_RGB_COLORS,
    DRAW_TEXT_FORMAT, DT_CALCRECT, DT_CENTER, DT_NOPREFIX, DT_WORDBREAK, DeleteObject, DrawTextW,
    EndPaint, FW_NORMAL, FillRect, GetDC, GetMonitorInfoW, GetStockObject, GetWindowRgnBox, HBRUSH,
    HDC, HFONT, InvalidateRect, MONITOR_DEFAULTTONEAREST, MONITORINFO, MONITORINFOEXW,
    MonitorFromWindow, OUT_DEFAULT_PRECIS, PAINTSTRUCT, RGN_ERROR, ReleaseDC, SRCCOPY, SelectObject,
    SetBkMode, SetDCBrushColor, SetStretchBltMode, SetTextColor, StretchDIBits, TRANSPARENT,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Power::{
    HPOWERNOTIFY, POWERBROADCAST_SETTING, RegisterPowerSettingNotification,
    UnregisterPowerSettingNotification,
};
use windows::Win32::System::RemoteDesktop::{
    NOTIFY_FOR_THIS_SESSION, WTS_SESSIONSTATE_LOCK, WTSFreeMemory, WTSINFOEXW,
    WTSQuerySessionInformationW, WTSRegisterSessionNotification, WTSSessionInfoEx,
    WTSUnRegisterSessionNotification,
};
use windows::Win32::System::SystemServices::{
    GUID_SESSION_DISPLAY_STATUS, SS_NOPREFIX, SS_OWNERDRAW,
};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{
    CLSID_AccPropServices, IAccPropServices, LiveSetting_Property_GUID, NotifyWinEvent,
};
use windows::Win32::UI::Controls::DRAWITEMSTRUCT;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    CHILDID_SELF, CREATESTRUCTW, CreateWindowExW, DEVICE_NOTIFY_WINDOW_HANDLE, DefWindowProcW,
    DestroyWindow, EVENT_OBJECT_LIVEREGIONCHANGED, GW_HWNDPREV, GWL_EXSTYLE,
    GWLP_USERDATA, GetClientRect, GetCursorPos, GetForegroundWindow, GetWindow, GetWindowLongPtrW,
    GetWindowLongW, GetWindowRect, IDC_ARROW, IsIconic, IsWindowVisible, KillTimer, LoadCursorW,
    LoadIconW, OBJID_CLIENT, PBT_POWERSETTINGCHANGE, PostMessageW, RegisterClassExW,
    SIZE_MINIMIZED, SW_HIDE, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    SWP_NOZORDER, SWP_SHOWWINDOW, SetCursor, SetTimer, SetWindowLongPtrW, SetWindowPos,
    SetWindowTextW, ShowWindow, WINDOW_STYLE, WINDOWPOS, WM_APP, WM_CLOSE, WM_DISPLAYCHANGE, WM_DPICHANGED,
    WM_DRAWITEM, WM_ERASEBKGND, WM_MOUSEMOVE, WM_NCCREATE, WM_NCDESTROY, WM_PAINT,
    WM_POWERBROADCAST, WM_SETCURSOR, WM_SIZE, WM_TIMER, WM_WINDOWPOSCHANGED, WM_WTSSESSION_CHANGE,
    WNDCLASSEXW, WNDPROC, WS_CHILD, WS_CLIPCHILDREN, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
    WS_SYSMENU, WindowFromPoint,
};
use windows::core::{HSTRING, PCWSTR, PWSTR, w};

const WINDOW: PCWSTR = w!("CandelaDashboard");
const OWNER: PCWSTR = w!("CandelaDashboards");
/// The app's icon in the program's resources (build.rs).
const ICON: u16 = 1;

/// From the window's thread: what the window says, or whether it has a picture,
/// changed.
const WM_NOTE: u32 = WM_APP + 1;
/// The pointer hides over a dashboard when it stood still for this long, in ms (as on the
/// website's page).
const POINTER: usize = 1;
const POINTER_IDLE: u32 = 2500;
/// How often a window's thread looks whether another window hides it.
const LOOK_EVERY: Duration = Duration::from_secs(1);

/// The website's colours for the message, over a picture and without one (0x00BBGGRR).
const NOTE_BACK: COLORREF = COLORREF(0x001B_1818);
const NOTE_TEXT: COLORREF = COLORREF(0x00EC_E9E9);
const ALONE_BACK: COLORREF = COLORREF(0);
const ALONE_TEXT: COLORREF = COLORREF(0x00B0_A9A9);

/// What a dashboard window tells the app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Told {
    /// It is to be closed (Alt+F4).
    Close,
    /// It has another place or size.
    Moved,
}

/// What Windows says about all of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Heard {
    /// Whether nobody can see any window: locked, displays off.
    Away(bool),
    /// Monitors came, went or changed.
    Displays,
}

/// A window procedure's own data, made in `WM_NCCREATE` from the pointer given to
/// `CreateWindowExW` and freed in `WM_NCDESTROY`.
///
/// # Safety
/// Only for windows of this file's classes, on their own thread.
unsafe fn data_of<'a, T>(hwnd: HWND) -> Option<&'a T> {
    // SAFETY: the pointer is the `Box<T>` of this window's class, or null.
    unsafe { (GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const T).as_ref() }
}

/// Handles the messages that give a window its data and take it away.
///
/// # Safety
/// As [`data_of`]; `T` is the type the window was created with.
unsafe fn keep_data<T>(hwnd: HWND, msg: u32, lparam: LPARAM) {
    // SAFETY: Windows sends WM_NCCREATE with the CREATESTRUCTW of the CreateWindowExW call,
    // whose parameter is a `Box<T>` made into a pointer; WM_NCDESTROY is the last message.
    unsafe {
        match msg {
            WM_NCCREATE => {
                let created = &*(lparam.0 as *const CREATESTRUCTW);
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, created.lpCreateParams as isize);
            }
            WM_NCDESTROY => {
                let data = SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) as *mut T;
                if !data.is_null() {
                    drop(Box::from_raw(data));
                }
            }
            _ => {}
        }
    }
}

/// Creates a hidden borderless window of `class` with `data`.
fn create<T>(class: PCWSTR, proc: WNDPROC, title: &str, owner: Option<HWND>, at: Rect, data: T) -> Result<HWND, String> {
    // SAFETY: plain calls with static names; the window takes `data` over (`keep_data`).
    // When no window comes of it, `WM_NCCREATE` may or may not have been sent, so the data
    // is left alone (a few bytes, once).
    unsafe {
        let instance = GetModuleHandleW(PCWSTR::null()).map_err(|e| e.message())?;
        let icon = LoadIconW(Some(instance.into()), PCWSTR(ICON as usize as *const u16)).unwrap_or_default();
        let description = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: proc,
            hInstance: instance.into(),
            hIcon: icon,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: class,
            ..Default::default()
        };
        // Once per process; registering it again fails harmlessly.
        RegisterClassExW(&description);
        let data = Box::into_raw(Box::new(data));
        CreateWindowExW(
            Default::default(),
            class,
            &HSTRING::from(title),
            WS_POPUP | WS_CLIPCHILDREN | WS_SYSMENU,
            at.x,
            at.y,
            at.w,
            at.h,
            owner,
            None,
            Some(instance.into()),
            Some(data as *const _),
        )
        .map_err(|e| e.message())
    }
}

/// The hidden window that owns the dashboard windows, which keeps them out of the
/// taskbar, and hears what concerns them all.
pub struct Owner {
    hwnd: HWND,
    power: Option<HPOWERNOTIFY>,
}

struct OwnerData {
    away: Cell<Away>,
    tell: Box<dyn Fn(Heard)>,
}

impl Owner {
    /// `tell` hears what Windows says, on this thread; at once, too, when nobody can
    /// see a window now.
    pub fn new(tell: impl Fn(Heard) + 'static) -> Result<Self, String> {
        let away = Away { locked: locked_now(), ..Away::default() };
        if away.any() {
            tell(Heard::Away(true));
        }
        let data = OwnerData { away: Cell::new(away), tell: Box::new(tell) };
        let hwnd = create(OWNER, Some(owner_proc), "Candela", None, Rect::default(), data)?;
        // SAFETY: registrations for the window just made, ended before it is destroyed.
        let power = unsafe {
            if let Err(e) = WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION) {
                log!("dashboard windows can't hear when the PC is locked: {}", e.message());
            }
            // (Windows says the displays' state right away.)
            RegisterPowerSettingNotification(HANDLE(hwnd.0), &GUID_SESSION_DISPLAY_STATUS, DEVICE_NOTIFY_WINDOW_HANDLE)
        };
        let power = power
            .inspect_err(|e| log!("dashboard windows can't hear when the displays are off: {}", e.message()))
            .ok();
        Ok(Self { hwnd, power })
    }
}

impl Drop for Owner {
    fn drop(&mut self) {
        // SAFETY: this thread's window and its registrations, each ended once.
        unsafe {
            if let Some(power) = self.power.take() {
                let _ = UnregisterPowerSettingNotification(power);
            }
            let _ = WTSUnRegisterSessionNotification(self.hwnd);
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

/// Whether this Windows session is locked now.
fn locked_now() -> bool {
    let mut info = PWSTR::null();
    let mut size = 0;
    // SAFETY: Windows gives a buffer of `size` bytes, read as what was asked for when it is
    // that long, and freed once.
    unsafe {
        // This server (none), this session (-1).
        if WTSQuerySessionInformationW(None, u32::MAX, WTSSessionInfoEx, &mut info, &mut size).is_err() {
            return false;
        }
        let locked = size as usize >= size_of::<WTSINFOEXW>() && {
            let info = info.0.cast::<WTSINFOEXW>().read_unaligned();
            info.Level == 1 && info.Data.WTSInfoExLevel1.SessionFlags == WTS_SESSIONSTATE_LOCK as i32
        };
        WTSFreeMemory(info.0.cast());
        locked
    }
}

unsafe extern "system" fn owner_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: this class's windows have an `OwnerData`; the pointers in messages are
    // Windows' own, for the time of the message.
    unsafe {
        if let Some(data) = data_of::<OwnerData>(hwnd) {
            let was = data.away.get();
            let mut away = was;
            match msg {
                WM_WTSSESSION_CHANGE => away.session(wparam.0 as u32),
                WM_POWERBROADCAST if wparam.0 as u32 == PBT_POWERSETTINGCHANGE && lparam.0 != 0 => {
                    let setting = lparam.0 as *const POWERBROADCAST_SETTING;
                    if (*setting).PowerSetting == GUID_SESSION_DISPLAY_STATUS && (*setting).DataLength >= 4 {
                        away.displays((&raw const (*setting).Data).cast::<u32>().read_unaligned());
                    }
                }
                WM_DISPLAYCHANGE => (data.tell)(Heard::Displays),
                _ => {}
            }
            data.away.set(away);
            if away.any() != was.any() {
                (data.tell)(Heard::Away(away.any()));
            }
        }
        keep_data::<OwnerData>(hwnd, msg, lparam);
        DefWindowProcW(hwnd, msg, wparam, lparam)
    }
}

/// A picture as GDI takes it: 4 bytes a pixel (blue, green, red, unused), the top row
/// first.
struct Picture {
    size: (u32, u32),
    pixels: Vec<u8>,
}

/// Between a window and its thread.
struct Shared {
    gate: Gate,
    screen: Mutex<Screen>,
}

/// What the window shows.
struct Screen {
    /// The window; null once it is destroyed.
    hwnd: isize,
    size: (u32, u32),
    picture: Option<Picture>,
    note: Option<Note>,
}

impl Shared {
    fn screen(&self) -> MutexGuard<'_, Screen> {
        self.screen.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Screen {
    fn window(&self) -> Option<HWND> {
        (self.hwnd != 0).then_some(HWND(self.hwnd as _))
    }

    /// Has the main thread paint the window (never waits for it).
    fn repaint(&self) {
        if let Some(hwnd) = self.window() {
            // SAFETY: the window exists while the lock is held and `hwnd` is set.
            let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
        }
    }

    fn note_changed(&self) {
        if let Some(hwnd) = self.window() {
            // SAFETY: as in `repaint`.
            let _ = unsafe { PostMessageW(Some(hwnd), WM_NOTE, WPARAM(0), LPARAM(0)) };
        }
    }
}

/// A dashboard window; dropped, it is closed.
pub struct Dashboard {
    hwnd: HWND,
    shared: Arc<Shared>,
}

impl Dashboard {
    /// Opens a window at `at` that shows the service's screen `screen`. The window in use
    /// keeps the keyboard. `tell` hears of it on this thread.
    pub fn open(owner: &Owner, screen: &str, title: &str, at: Rect, tell: impl Fn(Told) + 'static) -> Result<Self, String> {
        let window = Self::window(owner, title, at, tell)?;
        let (shared, screen) = (Arc::clone(&window.shared), screen.to_string());
        std::thread::Builder::new()
            .name("dashboard".into())
            .spawn(move || feed(&shared, &screen))
            .map_err(|e| e.to_string())?;
        Ok(window)
    }

    /// The window alone, black, before something gives it pictures.
    fn window(owner: &Owner, title: &str, at: Rect, tell: impl Fn(Told) + 'static) -> Result<Self, String> {
        let shared = Arc::new(Shared {
            gate: Gate::default(),
            screen: Mutex::new(Screen { hwnd: 0, size: (0, 0), picture: None, note: None }),
        });
        let data = WindowData {
            shared: Arc::clone(&shared),
            tell: Box::new(tell),
            note: Cell::new(HWND::default()),
            font: Cell::new(HFONT::default()),
            said: RefCell::default(),
            pointer: Cell::new(None),
            pointer_hidden: Cell::new(false),
        };
        let hwnd = create(WINDOW, Some(window_proc), title, Some(owner.hwnd), at, data)?;
        let window = Self { hwnd, shared };
        window.shared.screen().hwnd = hwnd.0 as isize;
        // SAFETY: the window just made, on its own thread.
        unsafe {
            if let Some(data) = data_of::<WindowData>(hwnd) {
                data.make_note(hwnd);
                data.sized(hwnd);
            }
            // Before it shows (`WM_SIZE` came before its data knew the window).
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        }
        Ok(window)
    }

    pub fn set_title(&self, title: &str) {
        // SAFETY: this thread's window.
        let _ = unsafe { SetWindowTextW(self.hwnd, &HSTRING::from(title)) };
    }

    /// Where it is, borders included (it has none).
    pub fn place(&self) -> Option<Rect> {
        window_rect(self.hwnd)
    }

    /// Lays it over `at`; the window in use keeps the keyboard.
    pub fn fill(&self, at: Rect) {
        // SAFETY: this thread's window.
        let _ = unsafe { SetWindowPos(self.hwnd, None, at.x, at.y, at.w, at.h, SWP_NOACTIVATE | SWP_NOZORDER) };
    }

    pub fn is_minimised(&self) -> bool {
        // SAFETY: a plain query.
        unsafe { IsIconic(self.hwnd) }.as_bool()
    }

    /// Shows it again after it was minimised.
    pub fn restore(&self) {
        // SAFETY: this thread's window.
        let _ = unsafe { ShowWindow(self.hwnd, SW_SHOWNOACTIVATE) };
    }

    /// Windows' name for the monitor most of it is on, e.g. `\\.\DISPLAY2`.
    pub fn monitor(&self) -> Option<String> {
        let name = monitor_of(self.hwnd)?.szDevice;
        let end = name.iter().position(|c| *c == 0).unwrap_or(name.len());
        Some(String::from_utf16_lossy(&name[..end]))
    }

    /// Whether nobody can see any window ([`Heard::Away`]).
    pub fn away(&self, is: bool) {
        self.shared.gate.away(is);
    }

    /// The service is back: the picture is asked for at once.
    pub fn retry(&self) {
        self.shared.gate.now();
    }

    /// Says what it says in the app's language, which may be another now.
    pub fn speak(&self) {
        // SAFETY: this window's data, on its own thread.
        if let Some(data) = unsafe { data_of::<WindowData>(self.hwnd) } {
            data.say(self.hwnd);
        }
    }
}

impl Drop for Dashboard {
    fn drop(&mut self) {
        self.shared.gate.end();
        // (Gone already when Windows destroyed it with its owner.)
        let there = std::mem::take(&mut self.shared.screen().hwnd) != 0;
        if there {
            // SAFETY: this thread's window, destroyed once; its thread no longer knows it.
            let _ = unsafe { DestroyWindow(self.hwnd) };
        }
    }
}

/// The window procedure's part of a dashboard window.
struct WindowData {
    shared: Arc<Shared>,
    tell: Box<dyn Fn(Told)>,
    /// The text control with the message.
    note: Cell<HWND>,
    font: Cell<HFONT>,
    /// The message shown, and whether it lies over a picture.
    said: RefCell<(String, bool)>,
    /// Where the pointer was last.
    pointer: Cell<Option<(i32, i32)>>,
    pointer_hidden: Cell<bool>,
}

impl Drop for WindowData {
    fn drop(&mut self) {
        let mut screen = self.shared.screen();
        screen.hwnd = 0;
        screen.picture = None;
        // SAFETY: the font this window made, used by nothing any more.
        let _ = unsafe { DeleteObject(self.font.get().into()) };
    }
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: this class's windows have a `WindowData`; the pointers in messages are
    // Windows' own, for the time of the message.
    unsafe {
        if let Some(data) = data_of::<WindowData>(hwnd)
            && let Some(result) = data.message(hwnd, msg, wparam, lparam)
        {
            return result;
        }
        keep_data::<WindowData>(hwnd, msg, lparam);
        DefWindowProcW(hwnd, msg, wparam, lparam)
    }
}

impl WindowData {
    /// `None`: Windows' own way.
    ///
    /// # Safety
    /// A message Windows sent to this window.
    unsafe fn message(&self, hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
        match msg {
            // WM_PAINT covers all of it.
            WM_ERASEBKGND => return Some(LRESULT(1)),
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                // SAFETY: the pair every WM_PAINT needs.
                unsafe {
                    let dc = BeginPaint(hwnd, &mut ps);
                    draw(dc, client_size(hwnd), self.shared.screen().picture.as_ref());
                    let _ = EndPaint(hwnd, &ps);
                }
            }
            WM_SIZE => {
                let minimised = wparam.0 as u32 == SIZE_MINIMIZED;
                self.shared.gate.minimised(minimised);
                if !minimised {
                    self.sized(hwnd);
                }
            }
            WM_WINDOWPOSCHANGED => {
                // SAFETY: Windows gives a WINDOWPOS with this message.
                let flags = unsafe { (*(lparam.0 as *const WINDOWPOS)).flags };
                if !(flags.contains(SWP_NOMOVE) && flags.contains(SWP_NOSIZE)) {
                    (self.tell)(Told::Moved);
                }
                // WM_SIZE and WM_MOVE come of it.
                return None;
            }
            // The app sizes it to its monitor; the message has another scale.
            WM_DPICHANGED => {
                self.new_font(hwnd);
                self.place_note(hwnd);
            }
            WM_CLOSE => (self.tell)(Told::Close),
            WM_NOTE => self.say(hwnd),
            WM_DRAWITEM => {
                // SAFETY: Windows gives a DRAWITEMSTRUCT with this message.
                let item = unsafe { &*(lparam.0 as *const DRAWITEMSTRUCT) };
                self.draw_note(hwnd, item.hDC, item.rcItem);
                return Some(LRESULT(1));
            }
            WM_MOUSEMOVE => {
                // (Windows sends one, too, when only the window under it changed.)
                let at = (lparam.0 as i16 as i32, (lparam.0 >> 16) as i16 as i32);
                if self.pointer.replace(Some(at)) != Some(at) {
                    self.pointer_hidden.set(false);
                    // SAFETY: a timer of this window.
                    unsafe { SetTimer(Some(hwnd), POINTER, POINTER_IDLE, None) };
                }
                return None;
            }
            WM_TIMER if wparam.0 == POINTER => {
                self.pointer_hidden.set(true);
                let mut at = POINT::default();
                // SAFETY: plain calls; the pointer is changed only while it is over this window.
                unsafe {
                    let _ = KillTimer(Some(hwnd), POINTER);
                    if GetCursorPos(&mut at).is_ok() && WindowFromPoint(at) == hwnd {
                        SetCursor(None);
                    }
                }
            }
            WM_SETCURSOR if self.pointer_hidden.get() => {
                // SAFETY: a plain call.
                unsafe { SetCursor(None) };
                return Some(LRESULT(1));
            }
            _ => return None,
        }
        Some(LRESULT(0))
    }

    /// The window has its size: the next picture is made for it.
    fn sized(&self, hwnd: HWND) {
        let (w, h) = client_size(hwnd);
        self.shared.screen().size = (w.max(0) as u32, h.max(0) as u32);
        self.shared.gate.now();
        self.shared.screen().repaint();
        self.place_note(hwnd);
    }

    /// Makes the message's text control, empty and hidden. Screen readers know such a
    /// control, and are told to read out what it says anew.
    fn make_note(&self, hwnd: HWND) {
        let style = WS_CHILD.0 | SS_OWNERDRAW.0 | SS_NOPREFIX.0;
        // SAFETY: a child of this thread's window, destroyed with it.
        let note = unsafe {
            CreateWindowExW(
                Default::default(),
                w!("STATIC"),
                PCWSTR::null(),
                WINDOW_STYLE(style),
                0,
                0,
                0,
                0,
                Some(hwnd),
                None,
                None,
                None,
            )
        };
        match note {
            Ok(note) => {
                self.note.set(note);
                if let Err(e) = announce_politely(note) {
                    log!("a dashboard window's messages aren't read out: {}", e.message());
                }
            }
            Err(e) => log!("a dashboard window can't say anything: {}", e.message()),
        }
        self.new_font(hwnd);
    }

    fn new_font(&self, hwnd: HWND) {
        let height = -place::scaled(14, dpi(hwnd));
        // SAFETY: the font is deleted when the next one is made, or with the window.
        unsafe {
            let font = CreateFontW(
                height, 0, 0, 0, FW_NORMAL.0 as i32, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY, 0, w!("Segoe UI"),
            );
            let _ = DeleteObject(self.font.replace(font).into());
        }
    }

    /// Shows what there is to say, in the app's language, or nothing.
    fn say(&self, hwnd: HWND) {
        let (text, over) = {
            let screen = self.shared.screen();
            (screen.note.map(|n| n.text(words::speaks())).unwrap_or_default(), screen.picture.is_some())
        };
        let new = text != self.said.borrow().0;
        if !new && over == self.said.borrow().1 {
            return;
        }
        let shows = !text.is_empty();
        *self.said.borrow_mut() = (text, over);
        let note = self.note.get();
        // First, so one that goes is hidden before Windows draws it without its text.
        self.place_note(hwnd);
        if new {
            // SAFETY: this window's child, on its own thread.
            let _ = unsafe { SetWindowTextW(note, &HSTRING::from(self.said.borrow().0.as_str())) };
        }
        if new && shows {
            // SAFETY: a notification about this window's child.
            unsafe { NotifyWinEvent(EVENT_OBJECT_LIVEREGIONCHANGED, note, OBJID_CLIENT.0, CHILDID_SELF as i32) };
        }
    }

    /// Puts the message where it belongs, at the size of its text, or hides it.
    fn place_note(&self, hwnd: HWND) {
        let note = self.note.get();
        let (text, over) = &*self.said.borrow();
        if text.is_empty() {
            // SAFETY: this window's child, on its own thread.
            let _ = unsafe { ShowWindow(note, SW_HIDE) };
            return;
        }
        let window = client_size(hwnd);
        let dpi = dpi(hwnd);
        let mut size = RECT { right: place::note_width(window.0, dpi), ..Default::default() };
        // SAFETY: the window's own device context, given back; its font is put back.
        unsafe {
            let dc = GetDC(Some(hwnd));
            let before = SelectObject(dc, self.font.get().into());
            write(dc, text, &mut size, DT_CALCRECT);
            SelectObject(dc, before);
            ReleaseDC(Some(hwnd), dc);
        }
        let at = place::note_box(window, (size.right, size.bottom), dpi, *over, taskbar(hwnd)).place;
        // SAFETY: this window's child, on its own thread.
        unsafe {
            let _ = SetWindowPos(note, None, at.x, at.y, at.w, at.h, SWP_NOACTIVATE | SWP_NOZORDER | SWP_SHOWWINDOW);
            let _ = InvalidateRect(Some(note), None, false);
        }
    }

    fn draw_note(&self, hwnd: HWND, dc: HDC, area: RECT) {
        let (text, over) = &*self.said.borrow();
        let (back, colour) = if *over { (NOTE_BACK, NOTE_TEXT) } else { (ALONE_BACK, ALONE_TEXT) };
        let dpi = dpi(hwnd);
        let pad = place::note_box((0, 0), (0, 0), dpi, *over, 0).pad;
        let mut inner = RECT {
            left: area.left + pad.0,
            top: area.top + pad.1,
            right: area.right - pad.0,
            bottom: area.bottom - pad.1,
        };
        // SAFETY: Windows' device context for this drawing, left as it was found.
        unsafe {
            SetDCBrushColor(dc, back);
            FillRect(dc, &area, HBRUSH(GetStockObject(DC_BRUSH).0));
            SetBkMode(dc, TRANSPARENT);
            SetTextColor(dc, colour);
            let before = SelectObject(dc, self.font.get().into());
            write(dc, text, &mut inner, Default::default());
            SelectObject(dc, before);
        }
    }
}

/// Has screen readers read out what the control says anew, when they are done with what
/// they are saying (the page's `role="status"`).
fn announce_politely(note: HWND) -> windows::core::Result<()> {
    const POLITE: i32 = 1;
    // SAFETY: plain COM calls. The main thread's COM is of this kind anyway (tao starts it
    // so with its first window) and stays for as long as the app runs.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let names: IAccPropServices = CoCreateInstance(&CLSID_AccPropServices, None, CLSCTX_INPROC_SERVER)?;
        names.SetHwndProp(note, OBJID_CLIENT.0 as u32, CHILDID_SELF, LiveSetting_Property_GUID, &VARIANT::from(POLITE))
    }
}

/// Writes a message in the middle of `area`, in lines as wide as it; or only finds out
/// how much of `area` it takes (`DT_CALCRECT`).
///
/// # Safety
/// `dc` is a device context the caller may draw on.
unsafe fn write(dc: HDC, text: &str, area: &mut RECT, how: DRAW_TEXT_FORMAT) {
    let mut text: Vec<u16> = text.encode_utf16().collect();
    // (Windows reads the first letter even when it is told that there is none.)
    if !text.is_empty() {
        // SAFETY: the caller's device context; the text's length goes along with it.
        unsafe { DrawTextW(dc, &mut text, area, how | DT_CENTER | DT_WORDBREAK | DT_NOPREFIX) };
    }
}

fn dpi(hwnd: HWND) -> u32 {
    // SAFETY: a plain query (0 for a window that is gone).
    match unsafe { GetDpiForWindow(hwnd) } {
        0 => 96,
        dpi => dpi,
    }
}

fn client_size(hwnd: HWND) -> (i32, i32) {
    let mut area = RECT::default();
    // SAFETY: Windows fills in the rectangle.
    let _ = unsafe { GetClientRect(hwnd, &mut area) };
    (area.right, area.bottom)
}

fn rect_of(r: RECT) -> Rect {
    Rect { x: r.left, y: r.top, w: r.right - r.left, h: r.bottom - r.top }
}

fn window_rect(hwnd: HWND) -> Option<Rect> {
    let mut area = RECT::default();
    // SAFETY: Windows fills in the rectangle.
    unsafe { GetWindowRect(hwnd, &mut area) }.ok()?;
    Some(rect_of(area))
}

/// The monitor most of a window is on.
fn monitor_of(hwnd: HWND) -> Option<MONITORINFOEXW> {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    // SAFETY: Windows fills in the structure, whose size it is told.
    let told = unsafe {
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        GetMonitorInfoW(monitor, (&raw mut info).cast::<MONITORINFO>())
    };
    told.as_bool().then_some(info)
}

/// How much of a window's bottom the taskbar takes, which Windows shows over it while
/// another program is in use.
fn taskbar(hwnd: HWND) -> i32 {
    let (Some(at), Some(monitor)) = (window_rect(hwnd), monitor_of(hwnd)) else { return 0 };
    (at.y + at.h - monitor.monitorInfo.rcWork.bottom).max(0)
}

/// Draws a picture into a window of `size`, whole, with black around it.
fn draw(dc: HDC, size: (i32, i32), picture: Option<&Picture>) {
    let window = (size.0.max(0) as u32, size.1.max(0) as u32);
    let at = picture.map(|p| place::fit(p.size, window)).unwrap_or_default();
    // SAFETY: the caller's device context; the picture has as many pixels as its header
    // says (`Decoder::decode`).
    unsafe {
        let black = HBRUSH(GetStockObject(BLACK_BRUSH).0);
        for r in place::around(at, size) {
            let r = RECT { left: r.x, top: r.y, right: r.x + r.w, bottom: r.y + r.h };
            if r.right > r.left && r.bottom > r.top {
                FillRect(dc, &r, black);
            }
        }
        let Some(p) = picture else {
            return;
        };
        let (w, h) = (p.size.0 as i32, p.size.1 as i32);
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                // Negative: the top row first.
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        // Pixel by pixel; stretched only until the next picture, made for a new size.
        SetStretchBltMode(dc, COLORONCOLOR);
        StretchDIBits(
            dc, at.x, at.y, at.w, at.h, 0, 0, w, h, Some(p.pixels.as_ptr().cast()), &info, DIB_RGB_COLORS, SRCCOPY,
        );
    }
}

/// A window as its thread's [`Feed`] sees it.
struct Painter<'a> {
    shared: &'a Shared,
    decoder: Option<Decoder>,
    /// The picture before the last one: its memory takes the next.
    spare: Vec<u8>,
}

impl Canvas for Painter<'_> {
    fn size(&self) -> (u32, u32) {
        self.shared.screen().size
    }

    fn show(&mut self, jpeg: &[u8]) -> Result<(), String> {
        let window = self.size();
        let decoder = match &self.decoder {
            Some(decoder) => decoder,
            None => self.decoder.insert(Decoder::new()?),
        };
        let fit = |own| {
            let at = place::fit(own, window);
            (at.w as u32, at.h as u32)
        };
        let size = decoder.decode(jpeg, fit, &mut self.spare)?;
        let picture = Picture { size, pixels: std::mem::take(&mut self.spare) };
        let mut screen = self.shared.screen();
        if screen.window().is_none() {
            return Ok(());
        }
        self.spare = screen.picture.replace(picture).map(|p| p.pixels).unwrap_or_default();
        screen.repaint();
        Ok(())
    }

    fn say(&mut self, note: Option<Note>) {
        let mut screen = self.shared.screen();
        if screen.note != note {
            screen.note = note;
            screen.note_changed();
        }
    }

    fn clear(&mut self) {
        let mut screen = self.shared.screen();
        if screen.picture.take().is_some() {
            screen.repaint();
            screen.note_changed();
        }
    }
}

/// A window's thread, until the window is closed.
fn feed(shared: &Shared, screen: &str) {
    let _com = Com::init();
    let mut service = Link::new(|| {
        let (bind, instance) = config::service_endpoint();
        Client::new(&bind, instance)
    });
    let mut painter = Painter { shared, decoder: None, spare: Vec::new() };
    let mut feed = Feed::new(screen);
    let mut pace = Pace::new(Instant::now());
    let mut trouble = None;
    let mut looked: Option<Instant> = None;
    while shared.gate.open() {
        if looked.is_none_or(|at| at.elapsed() >= LOOK_EVERY) {
            let window = shared.screen().window();
            if window.is_some_and(hidden) {
                shared.gate.rest(LOOK_EVERY);
                continue;
            }
            looked = Some(Instant::now());
        }
        let next = feed.turn(&mut service, &mut painter, Instant::now());
        let now = feed.trouble();
        if now != trouble {
            match &now {
                Some(e) => log!("dashboard window {screen}: {e}"),
                None => log!("dashboard window {screen} has pictures again"),
            }
            trouble = now;
        }
        shared.gate.rest(pace.wait(next, Instant::now()));
    }
}

/// Whether nobody can see the window for what is in front of it: it is on another
/// virtual desktop, or one window hides all of it.
fn hidden(hwnd: HWND) -> bool {
    if cloaked(hwnd) {
        return true;
    }
    let Some(place) = window_rect(hwnd) else {
        return false;
    };
    // SAFETY: plain queries; a window that goes meanwhile ends the walk.
    unsafe {
        let active = GetForegroundWindow();
        let mut front = hwnd;
        // (Windows may reorder them meanwhile: no endless walk.)
        for _ in 0..2000 {
            front = match GetWindow(front, GW_HWNDPREV) {
                Ok(next) if !next.is_invalid() => next,
                _ => return false,
            };
            if IsWindowVisible(front).as_bool() && place::hides(&look(front, active), &place) {
                return true;
            }
        }
    }
    false
}

/// What is to be known of a visible window that may hide another.
fn look(hwnd: HWND, active: HWND) -> Front {
    let mut area = RECT::default();
    let mut region = RECT::default();
    // SAFETY: plain queries into this function's own variables.
    unsafe {
        let style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        let has = |styles: u32| style & styles != 0;
        // (Without the invisible borders to resize it by.)
        let place = match attribute(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS, &mut area) {
            true => rect_of(area),
            false => window_rect(hwnd).unwrap_or_default(),
        };
        Front {
            place,
            there: !IsIconic(hwnd).as_bool() && !cloaked(hwnd),
            see_through: has(WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0 | WS_EX_NOREDIRECTIONBITMAP.0)
                || GetWindowRgnBox(hwnd, &mut region) != RGN_ERROR,
            helper: has(WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0),
            topmost: has(WS_EX_TOPMOST.0),
            active: hwnd == active,
        }
    }
}

/// Whether Windows keeps the window off the screen although it is "visible" (another
/// virtual desktop, a suspended app).
fn cloaked(hwnd: HWND) -> bool {
    let mut cloaked = 0u32;
    attribute(hwnd, DWMWA_CLOAKED, &mut cloaked) && cloaked != 0
}

fn attribute<T>(hwnd: HWND, which: DWMWINDOWATTRIBUTE, value: &mut T) -> bool {
    // SAFETY: Windows fills in `value`, whose size it is told.
    unsafe { DwmGetWindowAttribute(hwnd, which, (value as *mut T).cast(), size_of::<T>() as u32) }.is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::win::jpeg::tests::RED_AND_BLUE;
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleDC, CreateDIBSection, DeleteDC, GetPixel, UpdateWindow, WHITE_BRUSH,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, GWL_STYLE, GetWindowTextW, MSG, PM_REMOVE, PeekMessageW, WS_VISIBLE,
    };

    const RED: u32 = 0x0000_00FE;
    const BLUE: u32 = 0x00FE_0000;

    /// The picture, drawn into a window of `size`; the colours at `points` (0x00BBGGRR).
    fn drawn(picture: Option<&Picture>, size: (i32, i32), points: &[(i32, i32)]) -> Vec<u32> {
        painted(size, points, |dc| draw(dc, size, picture))
    }

    /// What `paint` leaves of a white window of `size`: the colours at `points`.
    fn painted(size: (i32, i32), points: &[(i32, i32)], paint: impl FnOnce(HDC)) -> Vec<u32> {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size.0,
                biHeight: -size.1,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        // SAFETY: a bitmap in memory in place of the window, freed again.
        unsafe {
            let dc = CreateCompatibleDC(None);
            let mut bits = std::ptr::null_mut();
            let bitmap = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0).unwrap();
            let before = SelectObject(dc, bitmap.into());
            let white = RECT { right: size.0, bottom: size.1, ..Default::default() };
            FillRect(dc, &white, HBRUSH(GetStockObject(WHITE_BRUSH).0));
            paint(dc);
            let colours = points.iter().map(|&(x, y)| GetPixel(dc, x, y).0).collect();
            SelectObject(dc, before);
            let _ = DeleteObject(bitmap.into());
            let _ = DeleteDC(dc);
            colours
        }
    }

    fn near(a: u32, b: u32) -> bool {
        a.to_le_bytes().iter().zip(b.to_le_bytes()).all(|(a, b)| a.abs_diff(b) < 24)
    }

    #[test]
    fn a_picture_fills_the_window_with_black_beside_it() {
        let _com = Com::init();
        let mut pixels = Vec::new();
        let size = Decoder::new().unwrap().decode(RED_AND_BLUE, |own| own, &mut pixels).unwrap();
        let picture = Picture { size, pixels };
        // Its own shape: the picture from edge to edge.
        let all = drawn(Some(&picture), (32, 16), &[(0, 0), (0, 15), (31, 0), (31, 15)]);
        assert!(near(all[0], RED) && near(all[1], RED) && near(all[2], BLUE) && near(all[3], BLUE), "{all:x?}");
        // A taller window: black above and below.
        let tall = drawn(Some(&picture), (32, 32), &[(0, 0), (31, 7), (0, 8), (31, 23), (0, 24), (31, 31)]);
        assert_eq!([tall[0], tall[1], tall[4], tall[5]], [0; 4], "{tall:x?}");
        assert!(near(tall[2], RED) && near(tall[3], BLUE), "{tall:x?}");
        // Nothing to show: black all over.
        assert_eq!(drawn(None, (20, 10), &[(0, 0), (19, 9), (10, 5)]), [0; 3]);
    }

    /// The window's message as Windows has it; `None` while it is hidden.
    fn message(window: &Dashboard) -> Option<String> {
        // SAFETY: this thread's window and its text control.
        unsafe {
            let note = data_of::<WindowData>(window.hwnd).unwrap().note.get();
            let mut text = [0; 300];
            let len = GetWindowTextW(note, &mut text) as usize;
            let style = GetWindowLongW(note, GWL_STYLE) as u32;
            (style & WS_VISIBLE.0 != 0).then(|| String::from_utf16_lossy(&text[..len]))
        }
    }

    /// Has the window hear and paint what its thread left for it.
    fn settle(window: &Dashboard) {
        let mut msg = MSG::default();
        // SAFETY: this thread's own messages.
        unsafe {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&msg);
            }
            let _ = UpdateWindow(window.hwnd);
        }
    }

    #[test]
    fn a_message_comes_and_goes_again() {
        let owner = Owner::new(|_| {}).unwrap();
        let at = Rect { x: 0, y: 0, w: 400, h: 300 };
        let window = Dashboard::window(&owner, "Side panel – Candela", at, |_| {}).unwrap();
        settle(&window);
        assert_eq!((window.place(), message(&window)), (Some(at), None));
        let mut painter = Painter { shared: &window.shared, decoder: None, spare: Vec::new() };
        for note in [Note::Off, Note::Waiting, Note::Gone] {
            painter.say(Some(note));
            settle(&window);
            assert_eq!(message(&window), Some(note.text(words::speaks())));
            // Taken away again, as when pictures come.
            painter.say(None);
            settle(&window);
            assert_eq!(message(&window), None, "{note:?}");
            // Windows has the control drawn while its text goes, before it is hidden.
            // SAFETY: this window's data, on its own thread.
            let data = unsafe { data_of::<WindowData>(window.hwnd) }.unwrap();
            let area = RECT { right: 40, bottom: 20, ..Default::default() };
            painted((40, 20), &[], |dc| data.draw_note(window.hwnd, dc, area));
        }
    }

    #[test]
    fn a_message_over_a_picture_stays_clear_of_the_taskbar() {
        let owner = Owner::new(|_| {}).unwrap();
        let window = Dashboard::window(&owner, "Side panel – Candela", Rect { w: 400, h: 300, ..Default::default() }, |_| {}).unwrap();
        let monitor = monitor_of(window.hwnd).unwrap().monitorInfo;
        window.fill(rect_of(monitor.rcMonitor));
        window.shared.screen().picture = Some(Picture { size: (1, 1), pixels: vec![0; 4] });
        let mut painter = Painter { shared: &window.shared, decoder: None, spare: Vec::new() };
        painter.say(Some(Note::Waiting));
        settle(&window);
        // SAFETY: this window's data, on its own thread.
        let data = unsafe { data_of::<WindowData>(window.hwnd) }.unwrap();
        assert!(data.said.borrow().1, "it lies over the picture");
        let note = window_rect(data.note.get()).unwrap();
        assert!(note.y + note.h < monitor.rcWork.bottom, "{note:?} {monitor:?}");
        // As a window beside the taskbar has it: at its own bottom.
        window.fill(Rect { x: monitor.rcMonitor.left, y: monitor.rcMonitor.top, w: 400, h: 300 });
        assert_eq!(taskbar(window.hwnd), 0);
    }
}
