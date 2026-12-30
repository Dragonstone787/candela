//! The default microphones' own mute switch in Windows, for the hotkeys that mute the
//! microphone and that hold it open, and every microphone's, read for the Audio page
//! when it asks. Windows has two defaults, one for calls and one for everything else; on
//! most PCs both are the same microphone.
//!
//! It is the switch in Windows' sound settings, so every program hears nothing, and
//! Windows shows it. Elsewhere there is no backend yet.

use std::collections::BTreeMap;

/// A default microphone, and whether Windows has it muted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Microphone {
    /// Its endpoint id.
    pub id: String,
    pub muted: bool,
}

/// Whether this platform has a microphone switch Candela can turn (Windows for now).
pub fn microphones_supported() -> bool {
    cfg!(windows)
}

/// The default microphones, each once; none when there is none.
pub fn default_microphones() -> Vec<Microphone> {
    #[cfg(windows)]
    {
        win::defaults()
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

/// Whether Windows has each of the microphones `ids` (endpoint ids) muted, read now: for
/// the Audio page when it asks, never in the background. A microphone that isn't
/// connected, or can't be read, is left out; elsewhere all are.
pub fn microphones_muted(ids: &[String]) -> BTreeMap<String, bool> {
    #[cfg(windows)]
    {
        win::muted(ids)
    }
    #[cfg(not(windows))]
    {
        let _ = ids;
        BTreeMap::new()
    }
}

/// Mutes a microphone, or turns it on again.
pub fn mute_microphone(id: &str, muted: bool) -> Result<(), String> {
    #[cfg(windows)]
    {
        win::mute(id, muted)
    }
    #[cfg(not(windows))]
    {
        let _ = (id, muted);
        Err(format!("a microphone can't be muted on {} yet", std::env::consts::OS))
    }
}

#[cfg(windows)]
mod win {
    use super::Microphone;
    use std::collections::BTreeMap;
    use crate::backend::wasapi::device_id;
    use crate::mixes::windows::{device, with_enumerator};
    use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
    use windows::Win32::Media::Audio::{IMMDevice, eCapture, eCommunications, eConsole};
    use windows::Win32::System::Com::CLSCTX_ALL;

    fn switch(device: &IMMDevice) -> windows::core::Result<IAudioEndpointVolume> {
        // SAFETY: a COM call on a valid device.
        unsafe { device.Activate(CLSCTX_ALL, None) }
    }

    pub(super) fn defaults() -> Vec<Microphone> {
        let found = with_enumerator(|e| {
            let mut found: Vec<Microphone> = Vec::new();
            for role in [eCommunications, eConsole] {
                // SAFETY: a COM call on a valid interface.
                let Ok(device) = (unsafe { e.GetDefaultAudioEndpoint(eCapture, role) }) else {
                    continue;
                };
                let Some(id) = device_id(&device).filter(|id| !found.iter().any(|m| m.id == *id)) else {
                    continue;
                };
                // SAFETY: as above.
                if let Ok(muted) = switch(&device).and_then(|s| unsafe { s.GetMute() }) {
                    found.push(Microphone { id, muted: muted.as_bool() });
                }
            }
            found
        });
        found.unwrap_or_default()
    }

    pub(super) fn muted(ids: &[String]) -> BTreeMap<String, bool> {
        let found = with_enumerator(|e| {
            let mut found = BTreeMap::new();
            for id in ids {
                let Some(device) = device(e, id) else {
                    continue;
                };
                // SAFETY: a COM call on a valid interface.
                if let Ok(muted) = switch(&device).and_then(|s| unsafe { s.GetMute() }) {
                    found.insert(id.clone(), muted.as_bool());
                }
            }
            found
        });
        found.unwrap_or_default()
    }

    pub(super) fn mute(id: &str, muted: bool) -> Result<(), String> {
        with_enumerator(|e| {
            let device = device(e, id).ok_or("the microphone isn't connected")?;
            // SAFETY: a COM call on a valid interface; no event context, so Windows' own
            // sound settings follow the change.
            switch(&device).and_then(|s| unsafe { s.SetMute(muted, std::ptr::null()) }).map_err(|e| e.message())
        })
        .unwrap_or_else(|| Err("the sound devices can't be opened".into()))
    }
}

#[cfg(all(test, not(windows)))]
mod tests {
    use super::*;

    #[test]
    fn elsewhere_there_is_no_switch() {
        assert!(!microphones_supported() && default_microphones().is_empty());
        assert!(microphones_muted(&["{0.0.1.00000000}.{x}".to_string()]).is_empty());
        assert!(mute_microphone("{0.0.1.00000000}.{x}", true).is_err());
    }
}
