//! This PC's appearance, for themes that follow Windows: light or dark apps, the
//! accent colour and high contrast (`GET /api/system/appearance`). A browser on
//! another computer or a phone can follow this PC's mode with it, or its own.
//!
//! On Windows they are read from the user's settings in the registry each time
//! (three small reads): `AppsUseLightTheme`, DWM's `AccentColor` and the high
//! contrast flags. Elsewhere each is `null`: the page follows the browser's
//! `prefers-color-scheme` then.

use serde::Serialize;

/// This PC's appearance; `None` where it is not known.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct SystemAppearance {
    /// Apps in dark mode.
    pub dark: Option<bool>,
    /// The accent colour, `#rrggbbff`.
    pub accent: Option<String>,
    /// High contrast is on.
    pub high_contrast: Option<bool>,
}

/// The accent colour from DWM's `AccentColor` (0xAABBGGRR), opaque.
#[cfg_attr(not(windows), allow(dead_code))]
fn accent_of(abgr: u32) -> String {
    let [r, g, b, _] = abgr.to_le_bytes();
    format!("#{r:02x}{g:02x}{b:02x}ff")
}

#[cfg(windows)]
pub fn read() -> SystemAppearance {
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
    use windows::core::{HSTRING, PCWSTR};

    fn dword(key: &str, value: &str) -> Option<u32> {
        let (key, value) = (HSTRING::from(key), HSTRING::from(value));
        let mut data = 0u32;
        let mut size = 4u32;
        // SAFETY: `data` holds the 4 bytes `size` says; the strings outlive the call.
        let rc = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                &key,
                PCWSTR(value.as_ptr()),
                RRF_RT_REG_DWORD,
                None,
                Some((&mut data as *mut u32).cast()),
                Some(&mut size),
            )
        };
        (rc == ERROR_SUCCESS).then_some(data)
    }

    let dark = dword(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize", "AppsUseLightTheme").map(|v| v == 0);
    let accent = dword(r"Software\Microsoft\Windows\DWM", "AccentColor").map(accent_of);
    // HCF_HIGHCONTRASTON is bit 0 of the flags, kept as text.
    let high_contrast = crate::system::win::reg_string(
        HKEY_CURRENT_USER,
        r"Control Panel\Accessibility\HighContrast",
        Some("Flags"),
    )
    .and_then(|f| f.trim().parse::<u32>().ok())
    .map(|f| f & 1 == 1);
    SystemAppearance { dark, accent, high_contrast }
}

#[cfg(not(windows))]
pub fn read() -> SystemAppearance {
    SystemAppearance::default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_accent_is_read_as_dwm_keeps_it() {
        // Windows' default blue, 0xFFD77800 as DWM stores it (alpha, blue, green, red).
        assert_eq!(accent_of(0xffd7_7800), "#0078d7ff");
        let a = read();
        if cfg!(not(windows)) {
            assert_eq!(a, SystemAppearance::default());
        }
        assert!(a.accent.as_deref().is_none_or(crate::themes::colour::is_kept));
    }
}
