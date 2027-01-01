//! Draws a value as the tray icon (Settings → System → Tray icon), like HWiNFO's
//! tray icons: the number in Segoe UI Bold, as large as it fits, white on a dark
//! taskbar and near black on a light one, amber while an alert is on. And Candela's
//! own icon as things are (`tray_look.rs`), from the program's resources.

use crate::icon_value::{PLAIN_DPI, icon_pixels, tray_side};
use crate::tray_look::{self, AMBER, AMBER_ON_LIGHT, Look};
use windows::Win32::Foundation::{COLORREF, SIZE};
use windows::Win32::Graphics::Gdi::{
    ANTIALIASED_QUALITY, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CLIP_DEFAULT_PRECIS, CreateCompatibleDC,
    CreateDIBSection, CreateFontW, DEFAULT_CHARSET, DIB_RGB_COLORS, DeleteDC, DeleteObject, FF_SWISS, FW_BOLD,
    GdiFlush, GetTextExtentPoint32W, HDC, HFONT, MONITOR_DEFAULTTOPRIMARY, MonitorFromWindow, OUT_TT_PRECIS,
    SelectObject, SetBkMode, SetTextColor, TRANSPARENT, TextOutW, VARIABLE_PITCH,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, GetSystemMetricsForDpi, MDT_EFFECTIVE_DPI};
use windows::Win32::System::LibraryLoader::{FindResourceW, LoadResource, LockResource, SizeofResource};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, LR_DEFAULTCOLOR, LookupIconIdFromDirectoryEx, RT_GROUP_ICON, RT_ICON, SM_CXSMICON,
};
use windows::core::{PCWSTR, w};

/// The side of a tray icon, in pixels, at the scaling of the monitor with the taskbar
/// (this app follows each monitor's own, so the plain size would be 100 %'s).
pub fn side() -> i32 {
    let dpi = taskbar_dpi();
    // SAFETY: plain values.
    tray_side(unsafe { GetSystemMetricsForDpi(SM_CXSMICON, dpi) }, dpi)
}

/// The scaling of the monitor with the taskbar, the main monitor's without one.
fn taskbar_dpi() -> u32 {
    // SAFETY: a class name Windows has; no window found is a null handle, which
    // MonitorFromWindow takes and answers with the main monitor.
    unsafe {
        let bar = FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()).unwrap_or_default();
        let monitor = MonitorFromWindow(bar, MONITOR_DEFAULTTOPRIMARY);
        let (mut x, mut y) = (0, 0);
        match GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y) {
            Ok(()) if x > 0 => x,
            _ => PLAIN_DPI,
        }
    }
}

/// Candela's icon (the program's icon resource `id`) in `look`; `None` when it can't be
/// read.
pub fn own_icon(id: u16, look: Look) -> Option<tray_icon::Icon> {
    let group = resource(id, RT_GROUP_ICON)?;
    // SAFETY: the group is the program's own, whole and valid for its life.
    let nearest = unsafe { LookupIconIdFromDirectoryEx(group.as_ptr(), true, side(), side(), LR_DEFAULTCOLOR) };
    let (side, rgba) = tray_look::draw(resource(u16::try_from(nearest).ok()?, RT_ICON)?, look)?;
    let side = u32::try_from(side).ok()?;
    tray_icon::Icon::from_rgba(rgba, side, side).ok()
}

/// The bytes of one of the program's resources, by its number.
fn resource(id: u16, kind: PCWSTR) -> Option<&'static [u8]> {
    // SAFETY: a number in place of a name is a plain value; what is found lies in the
    // program's own image, which is there and unchanged for its life.
    unsafe {
        let found = FindResourceW(None, PCWSTR(usize::from(id) as *const u16), kind);
        if id == 0 || found.is_invalid() {
            return None;
        }
        let len = usize::try_from(SizeofResource(None, found)).ok()?;
        let data = LockResource(LoadResource(None, found).ok()?);
        (!data.is_null() && len > 0).then(|| std::slice::from_raw_parts(data.cast::<u8>(), len))
    }
}

/// The icon for `text` ("54"), amber while an `alert` is on; `None` when it can't be drawn.
pub fn icon(text: &str, light_taskbar: bool, alert: bool) -> Option<tray_icon::Icon> {
    let size = usize::try_from(side()).ok()?;
    let coverage = draw(text, size)?;
    let rgb = match (alert, light_taskbar) {
        (false, true) => [0x1C, 0x1C, 0x1C],
        (false, false) => [0xFF, 0xFF, 0xFF],
        (true, true) => AMBER_ON_LIGHT,
        (true, false) => AMBER,
    };
    let rgba = icon_pixels(&coverage, size * 2, size, rgb);
    let side = u32::try_from(size).ok()?;
    tray_icon::Icon::from_rgba(rgba, side, side).ok()
}

/// The text's coverage, white on black, on a canvas twice the icon's size (so
/// nothing is cut before the inked part is centred).
fn draw(text: &str, size: usize) -> Option<Vec<u8>> {
    let canvas = size * 2;
    let side = i32::try_from(canvas).ok()?;
    let wide: Vec<u16> = text.encode_utf16().collect();
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: side,
            // Top-down rows.
            biHeight: -side,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    // SAFETY: a memory DC and a bitmap of our own, each selected out again and
    // deleted once; the pixels are read while the bitmap lives.
    unsafe {
        let dc = CreateCompatibleDC(None);
        if dc.is_invalid() {
            return None;
        }
        let mut bits = std::ptr::null_mut();
        let Ok(bitmap) = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) else {
            let _ = DeleteDC(dc);
            return None;
        };
        let old_bitmap = SelectObject(dc, bitmap.into());
        let font = fitting_font(dc, &wide, size);
        let old_font = SelectObject(dc, font.into());
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, COLORREF(0x00FF_FFFF));
        let mut extent = SIZE::default();
        let _ = GetTextExtentPoint32W(dc, &wide, &mut extent);
        let _ = TextOutW(dc, (side - extent.cx) / 2, (side - extent.cy) / 2, &wide);
        let _ = GdiFlush();
        let coverage = if bits.is_null() {
            None
        } else {
            let px = std::slice::from_raw_parts(bits.cast::<u8>(), canvas * canvas * 4);
            Some(px.chunks_exact(4).map(|p| p[0].max(p[1]).max(p[2])).collect())
        };
        SelectObject(dc, old_font);
        SelectObject(dc, old_bitmap);
        let _ = DeleteObject(font.into());
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(dc);
        coverage
    }
}

/// Segoe UI Bold as large as `text` fits the icon's width.
///
/// # Safety
/// `dc` must be a valid device context.
unsafe fn fitting_font(dc: HDC, text: &[u16], size: usize) -> HFONT {
    let size = i32::try_from(size).unwrap_or(16);
    let mut height = size + size / 4;
    loop {
        // SAFETY: a font of our own, selected only to measure, then kept or deleted.
        unsafe {
            let font = CreateFontW(
                -height,
                0,
                0,
                0,
                FW_BOLD.0 as i32,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_TT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                ANTIALIASED_QUALITY,
                u32::from(VARIABLE_PITCH.0) | u32::from(FF_SWISS.0),
                w!("Segoe UI"),
            );
            let old = SelectObject(dc, font.into());
            let mut extent = SIZE::default();
            let _ = GetTextExtentPoint32W(dc, text, &mut extent);
            SelectObject(dc, old);
            if extent.cx <= size || height <= 8 {
                return font;
            }
            let _ = DeleteObject(font.into());
        }
        height -= 1;
    }
}
