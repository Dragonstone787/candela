//! Whether a program records from a microphone.
//!
//! - **Windows**: the active audio sessions on the inputs, which the Audio page lists
//!   too (`candela_audio::apps::AppAudio::recordings`; Candela's own are left out). They
//!   are asked for when Windows' own record of who uses the microphone changes (what
//!   Settings › Privacy shows; [`win::Watch`]), for a while after that, and as long as
//!   one is in use; without a change only every [`FALLBACK`]. That record is seen, not
//!   documented, so it only says when to look, never what is so.
//! - **Linux**: whether one of ALSA's recording streams runs (`/proc/asound`), which
//!   PulseAudio and PipeWire only leave running while something records.
//!
//! Mixers record the microphone all the time to pass it on ([`MIXERS`]): they don't
//! count; a program that records from the mixer's own input does.

use crate::state::AppState;
use std::time::{Duration, Instant};

/// Without a sign that something changed, look this often.
const FALLBACK: Duration = Duration::from_secs(30);
/// After such a sign, look every time for this long: the session follows the record.
const WATCHFUL: Duration = Duration::from_secs(10);

/// Programs that record the microphone as long as they run, to pass it on (lower case,
/// without `.exe`; Wave Link's are in `micfx_who.rs`).
const MIXERS: [&str; 7] = [
    "nvidia broadcast",
    "voicemeeter",
    "voicemeeter_x64",
    "voicemeeterpro",
    "voicemeeterpro_x64",
    "voicemeeter8",
    "voicemeeter8x64",
];

fn is_mixer(exe: &str) -> bool {
    let exe = exe.to_ascii_lowercase();
    crate::micfx_who::is_wave_link(&exe) || MIXERS.contains(&exe.strip_suffix(".exe").unwrap_or(&exe))
}

/// Whether this system tells.
pub fn available(state: &AppState) -> bool {
    cfg!(windows) || state.audio_apps.recordings().is_ok() || (cfg!(target_os = "linux") && alsa().is_some())
}

/// The looks for a microphone in use, one after the other.
#[derive(Default)]
pub struct Look {
    in_use: bool,
    looked: Option<Instant>,
    changed: Option<Instant>,
    #[cfg(windows)]
    watch: Option<win::Watch>,
}

impl Look {
    pub fn in_use(&mut self, state: &AppState, now: Instant) -> bool {
        if self.told() {
            self.changed = Some(now);
        }
        if self.due(now) {
            self.looked = Some(now);
            self.in_use = match state.audio_apps.recordings() {
                Ok(list) => list.iter().any(|r| !is_mixer(&r.exe)),
                Err(_) => alsa().unwrap_or(false),
            };
        }
        self.in_use
    }

    fn due(&self, now: Instant) -> bool {
        let within = |t: Option<Instant>, d: Duration| t.is_some_and(|t| now.saturating_duration_since(t) < d);
        self.in_use || !within(self.looked, FALLBACK) || within(self.changed, WATCHFUL)
    }

    /// Whether something may have changed since this was last asked; always where the
    /// system doesn't say.
    fn told(&mut self) -> bool {
        #[cfg(windows)]
        {
            if self.watch.is_none() {
                self.watch = win::Watch::new().ok();
            }
            self.watch.as_ref().is_none_or(win::Watch::changed)
        }
        #[cfg(not(windows))]
        true
    }
}

/// Whether one of ALSA's recording streams runs; `None` where there is no ALSA.
fn alsa() -> Option<bool> {
    alsa_in(std::path::Path::new("/proc/asound"))
}

/// [`alsa`] from the folder `/proc/asound`: `card0/pcm0c/sub0/status` says
/// `state: RUNNING` while the stream records, and `closed` while nothing has it open.
fn alsa_in(proc: &std::path::Path) -> Option<bool> {
    let inside = |dir: std::path::PathBuf, takes: fn(&str) -> bool| {
        let entries = std::fs::read_dir(dir).into_iter().flatten().flatten();
        entries.filter(move |e| e.file_name().to_str().is_some_and(takes)).map(|e| e.path())
    };
    std::fs::read_dir(proc).ok()?;
    let running = inside(proc.to_path_buf(), |n| n.starts_with("card") && n != "cards")
        .flat_map(|card| inside(card, |n| n.starts_with("pcm") && n.ends_with('c')))
        .flat_map(|pcm| inside(pcm, |n| n.starts_with("sub")))
        .filter_map(|sub| std::fs::read_to_string(sub.join("status")).ok())
        .any(|status| status.lines().any(|l| l.trim() == "state: RUNNING"));
    Some(running)
}

#[cfg(windows)]
mod win {
    use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_NOTIFY, REG_NOTIFY_CHANGE_LAST_SET, RegNotifyChangeKeyValue, RegOpenKeyExW,
    };
    use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
    use windows::core::{Owned, Result, w};

    /// Tells when Windows wrote down that a program began or stopped using the
    /// microphone (as `notifications.rs` of candela-osd does for notifications). Belongs
    /// to the thread that made it.
    pub struct Watch {
        key: Owned<HKEY>,
        change: Owned<HANDLE>,
    }

    impl Watch {
        pub fn new() -> Result<Self> {
            let path = w!("Software\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore\\microphone");
            let mut key = HKEY::default();
            // SAFETY: plain calls; `key` is written by the call and both handles, just
            // made, are closed by their owner here.
            let watch = unsafe {
                let change = Owned::new(CreateEventW(None, false, false, None)?);
                RegOpenKeyExW(HKEY_CURRENT_USER, path, None, KEY_NOTIFY, &mut key).ok()?;
                Self { key: Owned::new(key), change }
            };
            watch.ask()?;
            Ok(watch)
        }

        /// Has Windows tell of the next change (only that one, to this thread).
        fn ask(&self) -> Result<()> {
            // SAFETY: both handles are open as long as `self`.
            unsafe { RegNotifyChangeKeyValue(*self.key, true, REG_NOTIFY_CHANGE_LAST_SET, Some(*self.change), true) }.ok()
        }

        /// Whether something changed since this was last asked.
        pub fn changed(&self) -> bool {
            // SAFETY: the event is open as long as `self`; it isn't waited for.
            let changed = unsafe { WaitForSingleObject(*self.change, 0) } == WAIT_OBJECT_0;
            if changed {
                // If this fails, the look every half minute finds it.
                let _ = self.ask();
            }
            changed
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixers_that_always_record_dont_count() {
        for exe in ["Elgato.WaveLink.exe", "wavelink.exe", "NVIDIA Broadcast.exe", "voicemeeter8x64.exe", "voicemeeterpro.exe"] {
            assert!(is_mixer(exe), "{exe}");
        }
        for exe in ["discord.exe", "cs2.exe", "obs64.exe", "voice.exe", ""] {
            assert!(!is_mixer(exe), "{exe}");
        }
    }

    #[test]
    fn alsa_says_whether_something_records() {
        let dir = std::env::temp_dir().join(format!("candela-asound-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(alsa_in(&dir), None, "no ALSA");
        let status = |stream: &str, text: &str| {
            let sub = dir.join(stream);
            std::fs::create_dir_all(&sub).unwrap();
            std::fs::write(sub.join("status"), text).unwrap();
        };
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("cards"), " 0 [Generic ]\n").unwrap();
        status("card0/pcm0p/sub0", "state: RUNNING\nowner_pid   : 1200\n");
        status("card0/pcm0c/sub0", "closed\n");
        status("card1/pcm0c/sub0", "state: SETUP\n");
        assert_eq!(alsa_in(&dir), Some(false), "playing isn't recording");
        status("card1/pcm0c/sub0", "state: RUNNING\nowner_pid   : 1201\ntrigger_time: 12.5\n");
        assert_eq!(alsa_in(&dir), Some(true));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn it_looks_when_told_and_while_in_use() {
        let t0 = Instant::now();
        let at = |s| t0 + Duration::from_secs(s);
        let mut l = Look::default();
        assert!(l.due(t0), "the first time");
        l.looked = Some(t0);
        assert!(!l.due(at(2)) && !l.due(at(29)));
        assert!(l.due(at(30)), "in case a change was missed");
        l.changed = Some(at(4));
        assert!(l.due(at(6)) && l.due(at(12)) && !l.due(at(14)));
        l.in_use = true;
        assert!(l.due(at(20)), "to see its end");
    }
}
