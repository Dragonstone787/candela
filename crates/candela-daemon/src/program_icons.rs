//! Programs' own icons, read by the Windows shell from the program's file as
//! Explorer shows them (`SHDefExtractIconW`), as PNG. Shared by the games'
//! icons (`game_icons.rs`) and the Audio page's program strips
//! (`audio_apps/icons.rs`).
//!
//! An icon belongs to the program's maker: Candela never bundles or downloads
//! one, it only reads it from the user's own PC while it runs. The file's
//! resources are read; the program isn't run. Windows only: elsewhere programs
//! have no icon of their own here and the website shows their initials (the
//! module is only built for Windows).

use std::path::Path;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC,
    DeleteObject, GetDIBits, GetObjectW, HGDIOBJ,
};
use windows::Win32::UI::Shell::SHDefExtractIconW;
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, HICON, ICONINFO};
use windows::core::HSTRING;

/// The icon of `file` (a program or an `.ico`), `size` pixels square, as PNG.
/// The shell reads it from the file's resources; the program isn't run.
pub fn icon_png(file: &Path, size: u32) -> Result<Vec<u8>, String> {
    let path = HSTRING::from(file.as_os_str());
    let mut icon = HICON::default();
    // SAFETY: the path outlives the call; `icon` receives a handle we destroy.
    let hr = unsafe { SHDefExtractIconW(&path, 0, 0, Some(&mut icon), None, size) };
    if hr.is_err() || icon.is_invalid() {
        return Err(format!("no icon ({hr:?})"));
    }
    let rgba = pixels(icon);
    // SAFETY: the handle came from SHDefExtractIconW above.
    let _ = unsafe { DestroyIcon(icon) };
    let (w, h, rgba) = rgba?;
    let frame = candela_lcd::Frame::from_rgba(w, h, rgba).ok_or("odd icon size")?;
    Ok(candela_lcd::encode::encode_png_rgba(&frame, 6))
}

/// The icon's pixels as RGBA, with the mask's transparency for icons without
/// an alpha channel.
fn pixels(icon: HICON) -> Result<(u32, u32, Vec<u8>), String> {
    let mut info = ICONINFO::default();
    // SAFETY: `info` is written by the call; its bitmaps are deleted below.
    unsafe { GetIconInfo(icon, &mut info) }.map_err(|e| e.to_string())?;
    let color = info.hbmColor;
    let mask = info.hbmMask;
    let out = (|| {
        if color.is_invalid() {
            return Err("a monochrome icon".to_string());
        }
        let mut bm = BITMAP::default();
        // SAFETY: `bm` is the size the call is told.
        let n = unsafe { GetObjectW(HGDIOBJ(color.0), size_of::<BITMAP>() as i32, Some((&raw mut bm).cast())) };
        if n == 0 || bm.bmWidth <= 0 || bm.bmHeight <= 0 || bm.bmWidth > 512 || bm.bmHeight > 512 {
            return Err("unreadable icon bitmap".into());
        }
        let (w, h) = (bm.bmWidth as u32, bm.bmHeight as u32);
        let mut bgra = read_bits(color, w, h)?;
        if bgra.chunks_exact(4).all(|p| p[3] == 0) {
            // No alpha: the mask says what is transparent (1 = transparent).
            let m = read_bits(mask, w, h)?;
            for (p, q) in bgra.chunks_exact_mut(4).zip(m.chunks_exact(4)) {
                p[3] = if q[0] == 0 { 255 } else { 0 };
            }
        }
        for p in bgra.chunks_exact_mut(4) {
            p.swap(0, 2);
        }
        Ok((w, h, bgra))
    })();
    // SAFETY: GetIconInfo made these bitmaps for us.
    unsafe {
        let _ = DeleteObject(HGDIOBJ(color.0));
        let _ = DeleteObject(HGDIOBJ(mask.0));
    }
    out
}

/// A bitmap's pixels as 32-bit BGRA rows, top row first.
fn read_bits(bmp: windows::Win32::Graphics::Gdi::HBITMAP, w: u32, h: u32) -> Result<Vec<u8>, String> {
    let mut bi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w as i32,
            biHeight: -(h as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut buf = vec![0u8; (w * h * 4) as usize];
    // SAFETY: a memory DC of our own; `buf` holds `h` rows of `w` 32-bit pixels.
    let rows = unsafe {
        let dc = CreateCompatibleDC(None);
        let rows = GetDIBits(dc, bmp, 0, h, Some(buf.as_mut_ptr().cast()), &mut bi, DIB_RGB_COLORS);
        let _ = DeleteDC(dc);
        rows
    };
    if rows != h as i32 {
        return Err("the icon's pixels could not be read".into());
    }
    Ok(buf)
}

/// The program file process `pid` runs, as Windows names it (the full path);
/// `None` when the process can't be opened (gone, or another user's protected
/// one).
pub fn process_file(pid: u32) -> Option<std::path::PathBuf> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{
        OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    };
    use windows::core::PWSTR;
    if pid == 0 {
        return None;
    }
    let mut buf = vec![0u16; 32 * 1024];
    let mut len = buf.len() as u32;
    // SAFETY: a handle owned here and closed before returning; `buf` holds `len` UTF-16 units.
    let ok = unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let ok = QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len).is_ok();
        let _ = CloseHandle(handle);
        ok
    };
    if !ok || len == 0 {
        return None;
    }
    Some(std::path::PathBuf::from(String::from_utf16_lossy(&buf[..len as usize])))
}
