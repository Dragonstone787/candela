//! **Browse…**: Windows' folder dialog.

use crate::elevation::why;
use crate::words::{say, setup};
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::{ERROR_CANCELLED, HWND};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree};
use windows::Win32::UI::Shell::{
    FOS_FORCEFILESYSTEM, FOS_PATHMUSTEXIST, FOS_PICKFOLDERS, FileOpenDialog, IFileOpenDialog,
    IShellItem, SHCreateItemFromParsingName, SIGDN_FILESYSPATH,
};
use windows::core::HSTRING;

/// Asks for a folder, starting at `start` (or the nearest folder above it that
/// exists). `Ok(None)`: the dialog was cancelled. The caller's thread is in a
/// single-threaded COM apartment.
pub fn pick_folder(owner: HWND, start: &Path) -> Result<Option<PathBuf>, String> {
    // SAFETY: COM calls on interfaces created here; the returned string is freed.
    unsafe {
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)
            .map_err(|e| why(&e))?;
        let options = dialog.GetOptions().map_err(|e| why(&e))?;
        dialog
            .SetOptions(options | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST)
            .map_err(|e| why(&e))?;
        let _ = dialog.SetTitle(&HSTRING::from(say(&setup::PICK_FOLDER).here()));
        if let Some(existing) = start.ancestors().find(|p| p.is_dir()) {
            let item: windows::core::Result<IShellItem> =
                SHCreateItemFromParsingName(&HSTRING::from(existing.as_os_str()), None);
            if let Ok(item) = item {
                let _ = dialog.SetFolder(&item);
            }
        }
        match dialog.Show(Some(owner)) {
            Ok(()) => {}
            Err(e) if e.code() == ERROR_CANCELLED.to_hresult() => return Ok(None),
            Err(e) => return Err(why(&e)),
        }
        let item = dialog.GetResult().map_err(|e| why(&e))?;
        let name = item
            .GetDisplayName(SIGDN_FILESYSPATH)
            .map_err(|e| why(&e))?;
        let path = name.to_string().map_err(|e| e.to_string());
        CoTaskMemFree(Some(name.0 as *const _));
        path.map(|p| Some(PathBuf::from(p)))
    }
}
