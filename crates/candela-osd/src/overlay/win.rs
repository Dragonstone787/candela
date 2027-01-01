//! The overlay windows on Windows: their thread, message loop and the layered-window
//! updates.
//!
//! The thread has a hidden window of its own that holds the tick timer and receives
//! wake-ups; each layer shown gets a layered window, made when the layer first shows
//! and destroyed when it is no longer asked for. Everything the OSD reacts to arrives
//! as a posted message on this thread's queue (the tick timer, a wake-up from
//! [`super::Overlay`]), so the loop handles them itself and the window procedure is
//! the default one.

use super::{Context, HIDDEN_TICK, MonitorInfo, Pauses, Shared, Source, TICK, View, lock};
use crate::render;
use crate::scene;
use crate::place::{self, Bounds, MonitorChoice};

use candela_displays::Name;
use candela_lcd::render::text::Font;
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
    CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject,
    EnumDisplayMonitors, GetMonitorInfoW, HBITMAP, HDC, HGDIOBJ, HMONITOR,
    MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MONITORINFOEXW, MonitorFromPoint, MonitorFromWindow,
    SelectObject,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForMonitor,
    MDT_EFFECTIVE_DPI, SetThreadDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetForegroundWindow,
    GetMessageW, HWND_TOPMOST, KillTimer, MONITORINFOF_PRIMARY, MSG, PostMessageW,
    RegisterClassExW, SW_HIDE, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER,
    SWP_NOSIZE, SetTimer, SetWindowPos, ShowWindow, TranslateMessage, ULW_ALPHA,
    UpdateLayeredWindow, WM_APP, WM_TIMER, WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::{BOOL, PCWSTR, w};

const CLASS: PCWSTR = w!("CandelaOsd");
const TIMER_ID: usize = 1;
/// Posted to make the thread ask its source now (settings changed, or stop).
const WM_WAKE: u32 = WM_APP + 0x4F;
/// How often the window is put back on top of other top-most windows (a game's
/// own, a tool's "always on top").
const RETOP: Duration = Duration::from_secs(1);

/// The default window procedure: the loop below handles the OSD's messages.
unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // SAFETY: passes the window's own message on unchanged.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

/// Makes the current thread per-monitor DPI aware (physical pixels everywhere)
/// and restores what it was on drop.
struct DpiAware(DPI_AWARENESS_CONTEXT);

impl DpiAware {
    fn new() -> Self {
        // SAFETY: plain Win32 call; it returns the previous context (null on failure).
        Self(unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) })
    }
}

impl Drop for DpiAware {
    fn drop(&mut self) {
        if !self.0.0.is_null() {
            // SAFETY: restores the context returned by the earlier call.
            unsafe { SetThreadDpiAwarenessContext(self.0) };
        }
    }
}

/// A window of the OSD's class: the thread's hidden message window (`layered`
/// false), or a layer's click-through, top-most layered window.
fn create_window(layered: bool) -> Result<HWND, String> {
    // SAFETY: plain Win32 calls with a class description and names that are
    // static; the window is destroyed by `Window::close` on this thread.
    unsafe {
        let instance = GetModuleHandleW(PCWSTR::null())
            .map_err(|e| format!("GetModuleHandle: {}", e.message()))?;
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wnd_proc),
            hInstance: instance.into(),
            lpszClassName: CLASS,
            ..Default::default()
        };
        // Once per process; registering it again (a later OSD) fails harmlessly.
        RegisterClassExW(&class);
        let ex = if layered {
            WS_EX_TOPMOST | WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW
        } else {
            WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW
        };
        CreateWindowExW(
            ex,
            CLASS,
            w!("Candela OSD"),
            WS_POPUP,
            0,
            0,
            1,
            1,
            None,
            None,
            Some(instance.into()),
            None,
        )
        .map_err(|e| format!("cannot create the OSD's window: {}", e.message()))
    }
}

/// The thread: creates its message window, then runs the message loop until
/// stopped.
pub(super) fn run(shared: Arc<Shared>, mut source: Source) {
    let _dpi = DpiAware::new();
    let hwnd = match create_window(false) {
        Ok(h) => h,
        Err(e) => {
            tracing::warn!("{e}");
            *lock(&shared.error) = Some(e);
            return;
        }
    };
    shared.hwnd.store(hwnd.0 as isize, Ordering::SeqCst);
    let mut w = Host::new(hwnd);
    let mut pauses = Pauses::new();
    w.guarded_tick(&shared, &mut source, &mut pauses);
    let mut msg = MSG::default();
    while !shared.stop.load(Ordering::SeqCst) {
        // SAFETY: a local MSG; this thread's own queue.
        let got = unsafe { GetMessageW(&mut msg, None, 0, 0) };
        // WM_QUIT (0) or an error (-1).
        if got.0 <= 0 {
            break;
        }
        match msg.message {
            WM_TIMER if msg.wParam.0 == TIMER_ID => w.guarded_tick(&shared, &mut source, &mut pauses),
            WM_WAKE => {
                if !shared.stop.load(Ordering::SeqCst) {
                    w.guarded_tick(&shared, &mut source, &mut pauses);
                }
            }
            _ => {
                // SAFETY: the message just taken from this thread's queue.
                unsafe {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        }
    }
    w.close(&shared);
}

/// Wakes the thread so it asks its source now.
pub(super) fn wake(shared: &Shared) {
    let h = shared.hwnd.load(Ordering::SeqCst);
    if h != 0 {
        // SAFETY: posting to the OSD's window; if it is gone the call just fails.
        let _ = unsafe { PostMessageW(Some(HWND(h as *mut _)), WM_WAKE, WPARAM(0), LPARAM(0)) };
    }
}

/// The thread's state: its message window, and a window per layer.
struct Host {
    hwnd: HWND,
    font: Font,
    /// The layers' windows by layer id.
    layers: HashMap<String, Layer>,
    /// The timer's period now.
    period: Option<Duration>,
}

impl Host {
    fn new(hwnd: HWND) -> Self {
        Self {
            hwnd,
            font: Font::embedded(),
            layers: HashMap::new(),
            period: None,
        }
    }

    /// Ticks every `period` from now on (the timer is set again only when it
    /// changes).
    fn set_period(&mut self, period: Duration) {
        if self.period != Some(period) {
            // SAFETY: (re)sets the timer of the window this thread owns.
            unsafe { SetTimer(Some(self.hwnd), TIMER_ID, period.as_millis() as u32, None) };
            self.period = Some(period);
        }
    }

    /// [`Host::tick`], with a panic caught (it was logged by the hook): the layers'
    /// windows are closed, so that they are built anew, and the next tick waits a
    /// pause that grows with each panic in a row ([`Pauses`]).
    fn guarded_tick(&mut self, shared: &Shared, source: &mut Source, pauses: &mut Pauses) {
        let now = Instant::now();
        if pauses.waits(now) {
            return;
        }
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.tick(shared, source))) {
            Ok(()) => {
                if pauses.ok() {
                    tracing::info!("the on-screen display runs again");
                }
            }
            Err(_) => {
                let wait = pauses.failed(now);
                tracing::error!("the on-screen display failed; trying again in {} s", wait.as_secs());
                for (_, mut layer) in self.layers.drain() {
                    layer.destroy();
                }
                shared.shown.store(false, Ordering::SeqCst);
                lock(&shared.layers).clear();
                self.set_period(wait);
            }
        }
    }

    fn tick(&mut self, shared: &Shared, source: &mut Source) {
        let ctx = Context {
            hidden: shared.hidden.load(Ordering::SeqCst),
        };
        let t = source(&ctx);
        if t.stop {
            shared.stop.store(true, Ordering::SeqCst);
            return;
        }
        // While nothing shows (hidden, waiting for a fullscreen window) it looks once a
        // second.
        self.set_period(if t.views.is_empty() {
            HIDDEN_TICK
        } else {
            t.period.map_or(TICK, |p| p.clamp(TICK, HIDDEN_TICK))
        });
        // Layers no longer asked for go away with their windows.
        let wanted: Vec<&str> = t.views.iter().map(|v| v.key.as_str()).collect();
        self.layers.retain(|key, layer| {
            let keep = wanted.contains(&key.as_str());
            if !keep {
                layer.destroy();
            }
            keep
        });
        for view in t.views {
            if !self.layers.contains_key(&view.key) {
                match create_window(true) {
                    Ok(hwnd) => {
                        self.layers.insert(view.key.clone(), Layer::new(hwnd));
                    }
                    Err(e) => {
                        tracing::warn!("{e}");
                        *lock(&shared.error) = Some(e);
                        continue;
                    }
                }
            }
            if let Some(layer) = self.layers.get_mut(&view.key) {
                layer.show(&mut self.font, view);
            }
        }
        let mut on: Vec<String> = self
            .layers
            .iter()
            .filter(|(_, l)| l.shown)
            .map(|(k, _)| k.clone())
            .collect();
        on.sort();
        shared.shown.store(!on.is_empty(), Ordering::SeqCst);
        *lock(&shared.layers) = on;
    }

    fn close(mut self, shared: &Shared) {
        shared.hwnd.store(0, Ordering::SeqCst);
        for (_, mut layer) in self.layers.drain() {
            layer.destroy();
        }
        shared.shown.store(false, Ordering::SeqCst);
        lock(&shared.layers).clear();
        // SAFETY: the timer and window of this thread, each released once.
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_ID);
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

/// One layer's window.
struct Layer {
    hwnd: HWND,
    painter: Option<Painter>,
    shown: bool,
    /// What is on screen: the view, on which monitor at which DPI.
    last: Option<(View, Bounds, u32)>,
    retopped: Option<Instant>,
}

impl Layer {
    fn new(hwnd: HWND) -> Self {
        Self {
            hwnd,
            painter: Painter::new(),
            shown: false,
            last: None,
            retopped: None,
        }
    }

    fn show(&mut self, font: &mut Font, view: View) {
        let (bounds, dpi) = monitor_of(&view.look.monitor);
        let unchanged = self
            .last
            .as_ref()
            .is_some_and(|(v, b, d)| *v == view && *b == bounds && *d == dpi);
        if !unchanged && !self.draw(font, &view, bounds, dpi) {
            return;
        }
        if !self.shown {
            // SAFETY: shows this layer's window without activating it.
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
            }
            self.shown = true;
        }
        if self.retopped.is_none_or(|t| t.elapsed() >= RETOP) {
            self.retopped = Some(Instant::now());
            // SAFETY: changes only this window's place in the z-order.
            let _ = unsafe {
                SetWindowPos(
                    self.hwnd,
                    Some(HWND_TOPMOST),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
                )
            };
        }
        self.last = Some((view, bounds, dpi));
    }

    /// Draws `view` and puts it on screen; `false` when that failed.
    fn draw(&mut self, font: &mut Font, view: &View, bounds: Bounds, dpi: u32) -> bool {
        let Some(painter) = self.painter.as_mut() else {
            return false;
        };
        let dpi_scale = dpi as f32 / 96.0;
        let look = &view.look;
        let Some((_, picture)) = scene::draw_scene(&view.scene, font, dpi_scale * look.scale) else {
            return false;
        };
        let (w, h) = (picture.width(), picture.height());
        if !painter.paint(picture.data(), w, h) {
            return false;
        }
        let (x, y) = place::position(bounds, (w, h), look.anchor, look.offset, dpi_scale);
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: (look.opacity.clamp(0.0, 1.0) * 255.0).round() as u8,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        let at = POINT { x, y };
        let size = SIZE {
            cx: w as i32,
            cy: h as i32,
        };
        let origin = POINT { x: 0, y: 0 };
        // SAFETY: the DIB selected into the painter's DC holds w×h premultiplied
        // BGRA pixels; the points, size and blend are locals.
        let done = unsafe {
            UpdateLayeredWindow(
                self.hwnd,
                None,
                Some(&raw const at),
                Some(&raw const size),
                Some(painter.dc),
                Some(&raw const origin),
                COLORREF(0),
                Some(&raw const blend),
                ULW_ALPHA,
            )
        };
        if let Err(e) = done {
            // The secure desktop (a UAC prompt, the lock screen) refuses it for a while.
            tracing::debug!("OSD: UpdateLayeredWindow: {}", e.message());
            return false;
        }
        true
    }

    /// Hides and destroys the window.
    fn destroy(&mut self) {
        // SAFETY: this layer's window, destroyed once (the struct is dropped after).
        unsafe {
            if self.shown {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
            let _ = DestroyWindow(self.hwnd);
        }
        self.shown = false;
    }
}

/// A memory DC with a 32-bit top-down DIB the picture is copied into.
struct Painter {
    dc: HDC,
    bitmap: HBITMAP,
    /// The DC's own bitmap, put back before the DC is deleted.
    original: HGDIOBJ,
    bits: *mut u8,
    size: (u32, u32),
}

impl Painter {
    fn new() -> Option<Self> {
        // SAFETY: a memory DC compatible with the screen; deleted on drop.
        let dc = unsafe { CreateCompatibleDC(None) };
        if dc.is_invalid() {
            tracing::warn!("OSD: cannot create a memory DC");
            return None;
        }
        Some(Self {
            dc,
            bitmap: HBITMAP::default(),
            original: HGDIOBJ::default(),
            bits: std::ptr::null_mut(),
            size: (0, 0),
        })
    }

    /// Copies `w`×`h` premultiplied RGBA pixels in, making a new DIB when the
    /// size changed.
    fn paint(&mut self, rgba: &[u8], w: u32, h: u32) -> bool {
        if (w, h) != self.size || self.bits.is_null() {
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w as i32,
                    // Negative: top-down rows, like the picture's.
                    biHeight: -(h as i32),
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            // SAFETY: a DIB section for this painter's DC; the previous one is
            // deselected and deleted only after the new one is selected.
            unsafe {
                let Ok(bitmap) =
                    CreateDIBSection(Some(self.dc), &info, DIB_RGB_COLORS, &mut bits, None, 0)
                else {
                    tracing::warn!("OSD: cannot create a {w}×{h} bitmap");
                    return false;
                };
                if bits.is_null() {
                    let _ = DeleteObject(bitmap.into());
                    return false;
                }
                let previous = SelectObject(self.dc, bitmap.into());
                if self.bitmap.is_invalid() {
                    self.original = previous;
                } else {
                    let _ = DeleteObject(self.bitmap.into());
                }
                self.bitmap = bitmap;
            }
            self.bits = bits.cast();
            self.size = (w, h);
        }
        let len = w as usize * h as usize * 4;
        // SAFETY: the DIB holds exactly w×h 32-bit pixels and nothing else uses
        // its memory while this thread copies into it.
        let out = unsafe { std::slice::from_raw_parts_mut(self.bits, len) };
        render::copy_bgra(rgba, out);
        true
    }
}

impl Drop for Painter {
    fn drop(&mut self) {
        // SAFETY: puts the DC's own bitmap back, then deletes what this painter made.
        unsafe {
            if !self.bitmap.is_invalid() {
                SelectObject(self.dc, self.original);
                let _ = DeleteObject(self.bitmap.into());
            }
            let _ = DeleteDC(self.dc);
        }
    }
}

fn primary() -> HMONITOR {
    // SAFETY: plain Win32 call.
    unsafe { MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) }
}

/// A monitor's device name, rectangle and whether it is the primary one.
fn describe(m: HMONITOR) -> Option<(String, RECT, bool)> {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    // SAFETY: a MONITORINFOEXW with its size set, as GetMonitorInfoW expects.
    let ok = unsafe { GetMonitorInfoW(m, (&raw mut info).cast::<MONITORINFO>()) };
    if !ok.as_bool() {
        return None;
    }
    let len = info
        .szDevice
        .iter()
        .position(|&c| c == 0)
        .unwrap_or(info.szDevice.len());
    let name = String::from_utf16_lossy(&info.szDevice[..len]);
    Some((
        name,
        info.monitorInfo.rcMonitor,
        info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
    ))
}

fn dpi_of(m: HMONITOR) -> u32 {
    let (mut x, mut y) = (96u32, 96u32);
    // SAFETY: writes two locals.
    match unsafe { GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut x, &mut y) } {
        Ok(()) if x > 0 => x,
        _ => 96,
    }
}

unsafe extern "system" fn collect(m: HMONITOR, _: HDC, _: *mut RECT, list: LPARAM) -> BOOL {
    // SAFETY: `list` is the Vec `all_monitors` passed, alive during the enumeration.
    let list = unsafe { &mut *(list.0 as *mut Vec<HMONITOR>) };
    list.push(m);
    true.into()
}

fn all_monitors() -> Vec<HMONITOR> {
    let mut list: Vec<HMONITOR> = Vec::new();
    // SAFETY: the callback only pushes into `list`, which outlives the call.
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(collect), LPARAM(&raw mut list as isize));
    }
    list
}

/// How long the monitors' names are kept while the monitors stay the same.
const NAMES_FOR: Duration = Duration::from_secs(30);

/// What [`by_id`] knew last: the monitors with their numbers, their names, when.
type Known = Option<(Vec<(isize, String)>, Vec<Name>, Instant)>;

/// The monitor `id` means now: a lasting id, or a number (`\\.\DISPLAY2`) as stored
/// before there were lasting ones. Asking Windows for the ids takes a moment, so
/// they are kept while the same monitors are there.
fn by_id(id: &str) -> Option<HMONITOR> {
    thread_local!(static KNOWN: RefCell<Known> = const { RefCell::new(None) });
    let list: Vec<(HMONITOR, String)> = all_monitors().into_iter().filter_map(|m| Some((m, describe(m)?.0))).collect();
    let now: Vec<(isize, String)> = list.iter().map(|(m, device)| (m.0 as isize, device.clone())).collect();
    let device = KNOWN.with_borrow_mut(|known| {
        if !known.as_ref().is_some_and(|(then, _, at)| *then == now && at.elapsed() < NAMES_FOR) {
            *known = Some((now, candela_displays::names(), Instant::now()));
        }
        let (_, names, _) = known.as_ref()?;
        names.iter().find(|n| n.is(id)).map(|n| n.device.clone())
    });
    let device = device.unwrap_or_else(|| id.to_string());
    list.into_iter().find(|(_, d)| d.eq_ignore_ascii_case(&device)).map(|(m, _)| m)
}

/// The monitor the OSD goes on, as its rectangle in physical pixels and its DPI.
fn monitor_of(choice: &MonitorChoice) -> (Bounds, u32) {
    let m = match choice {
        MonitorChoice::Foreground => {
            // SAFETY: plain Win32 calls; the window handle is only passed back.
            unsafe {
                let fg = GetForegroundWindow();
                if fg.is_invalid() {
                    primary()
                } else {
                    MonitorFromWindow(fg, MONITOR_DEFAULTTOPRIMARY)
                }
            }
        }
        MonitorChoice::Primary => primary(),
        MonitorChoice::Device(id) => by_id(id).unwrap_or_else(primary),
    };
    let r = describe(m).map_or(RECT::default(), |(_, r, _)| r);
    let bounds = Bounds {
        left: r.left,
        top: r.top,
        right: r.right,
        bottom: r.bottom,
    };
    (bounds, dpi_of(m))
}

/// The monitors, primary first, in physical pixels.
pub(super) fn monitors() -> Vec<MonitorInfo> {
    let _dpi = DpiAware::new();
    let mut names = candela_displays::names();
    let monitors: Vec<_> = all_monitors().into_iter().filter_map(|m| Some((m, describe(m)?))).collect();
    // One the display configuration doesn't name goes by its number.
    for (_, (device, ..)) in &monitors {
        if !names.iter().any(|n| n.device.eq_ignore_ascii_case(device)) {
            names.push(Name { device: device.clone(), ..Name::default() });
        }
    }
    let labels = candela_displays::labels(&names);
    let mut list: Vec<MonitorInfo> = monitors
        .into_iter()
        .filter_map(|(m, (device, r, primary))| {
            let at = names.iter().position(|n| n.device.eq_ignore_ascii_case(&device))?;
            Some(MonitorInfo {
                id: names[at].id().to_string(),
                name: labels[at].clone(),
                device,
                x: r.left,
                y: r.top,
                width: (r.right - r.left).max(0) as u32,
                height: (r.bottom - r.top).max(0) as u32,
                primary,
                scale: dpi_of(m) as f32 / 96.0,
            })
        })
        .collect();
    list.sort_by_key(|m| (!m.primary, m.x, m.y));
    list
}
