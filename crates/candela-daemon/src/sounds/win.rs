//! The sound Windows has for notifications: the file its sound settings name.

use super::MAX_FILE;
use super::wav::Clip;
use candela_games::files;
use std::path::Path;
use windows::Win32::System::Registry::HKEY_CURRENT_USER;

/// "Notification" among the program events there, as it is now.
const NOTIFICATION: &str = r"AppEvents\Schemes\Apps\.Default\Notification.Default\.Current";

/// It, as loud as every other sound. `None`: the user chose none, or a silent one.
pub fn notification() -> Result<Option<Clip>, String> {
    let file = crate::system::win::reg_string(HKEY_CURRENT_USER, NOTIFICATION, None).unwrap_or_default();
    if file.is_empty() {
        return Ok(None);
    }
    let read = files::read_regular(Path::new(&file), MAX_FILE).map_err(|e| e.to_string());
    let (clip, _) = read.and_then(|bytes| Clip::read(&bytes)).map_err(|e| format!("{file}: {e}"))?;
    Ok(clip.evened())
}
