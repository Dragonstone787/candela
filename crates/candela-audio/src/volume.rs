//! The system volume: the default output device's master volume and whether it is
//! muted, for the on-screen display's volume layer. Read when asked (four times
//! a second while that layer is on); nothing runs in between. Quick control sets
//! it ([`set_master_volume`], [`set_master_mute`]) and does what a keyboard's volume
//! keys do ([`press_volume`]), only when the user asks.
//!
//! Also a microphone's own level in Windows ([`input_level`],
//! [`set_input_level`]): its endpoint volume in dB with its range, which "Set
//! up by measuring" reads and, when the user applies it, sets.
//!
//! On Windows it comes from the device's `IAudioEndpointVolume`, through the same
//! COM interfaces the capture uses. Elsewhere there is no backend yet.

use std::time::Duration;

/// The master volume now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Volume {
    /// 0..=1, as the volume slider shows it.
    pub level: f32,
    pub muted: bool,
}

/// The keys a keyboard has for the volume.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VolumeKey {
    Up,
    Down,
    /// Muted, or heard again.
    Mute,
}

/// What one press of a volume key changes, as in Windows.
const KEY_STEP: f32 = 0.02;

impl Volume {
    /// The volume after a press of `key`: to the next even percentage. Louder is heard
    /// again; quieter leaves a muted PC muted.
    pub fn after(self, key: VolumeKey) -> Volume {
        // Rounded first: 0.34 / 0.02 is a little less than 17.
        let steps = (self.level / KEY_STEP * 1000.0).round() / 1000.0;
        let to = |steps: f32| (steps * KEY_STEP).clamp(0.0, 1.0);
        match key {
            VolumeKey::Up => Volume { level: to(steps.floor() + 1.0), muted: false },
            VolumeKey::Down => Volume { level: to(steps.ceil() - 1.0), ..self },
            VolumeKey::Mute => Volume { muted: !self.muted, ..self },
        }
    }
}

/// What a PC without an output device gets when its volume is to change.
pub const NO_OUTPUT: &str = "This PC has nothing to play sound on";

/// Does what `key` does, to the default output device's own volume in Windows; how loud
/// it is then.
pub fn press_volume(key: VolumeKey) -> Result<Volume, String> {
    #[cfg(windows)]
    {
        win::press(key)
    }
    #[cfg(not(windows))]
    {
        let _ = key;
        Err(format!("the volume can't be set on {} yet", std::env::consts::OS))
    }
}

/// Whether this platform can read the system volume (Windows for now).
pub fn volume_supported() -> bool {
    cfg!(windows)
}

/// The default output device's volume now; `None` without one, or where there is
/// no backend.
pub fn master_volume() -> Option<Volume> {
    #[cfg(windows)]
    {
        win::read()
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Sets the default output device's volume, 0..=1 as the volume slider shows it.
/// Muted or not stays as it is.
pub fn set_master_volume(level: f32) -> Result<(), String> {
    if !level.is_finite() {
        return Err("not a volume".into());
    }
    let level = level.clamp(0.0, 1.0);
    #[cfg(windows)]
    {
        win::set(|v| {
            // SAFETY: a COM call on a valid interface; no event context (Windows'
            // own volume control follows the change).
            unsafe { v.SetMasterVolumeLevelScalar(level, std::ptr::null()) }
        })
    }
    #[cfg(not(windows))]
    {
        let _ = level;
        Err(format!("the volume can't be set on {} yet", std::env::consts::OS))
    }
}

/// Mutes the default output device, or lets it play again at the volume it has.
pub fn set_master_mute(muted: bool) -> Result<(), String> {
    #[cfg(windows)]
    {
        win::set(|v| {
            // SAFETY: as in `set_master_volume`.
            unsafe { v.SetMute(muted, std::ptr::null()) }
        })
    }
    #[cfg(not(windows))]
    {
        let _ = muted;
        Err(format!("the sound can't be muted on {} yet", std::env::consts::OS))
    }
}

/// A microphone's level in Windows (its endpoint volume, Sound settings' input
/// volume), dB, and its range.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InputLevel {
    pub db: f32,
    pub min_db: f32,
    pub max_db: f32,
    /// The step Windows moves it by (0 when it doesn't say).
    pub step_db: f32,
}

/// Microphone `id`'s level in Windows (an endpoint id); `None` when it can't be
/// read, or where there is no backend.
pub fn input_level(id: &str) -> Option<InputLevel> {
    #[cfg(windows)]
    {
        win::input_level(id)
    }
    #[cfg(not(windows))]
    {
        let _ = id;
        None
    }
}

/// Sets microphone `id`'s level in Windows to `db`, within its range.
pub fn set_input_level(id: &str, db: f32) -> Result<(), String> {
    #[cfg(windows)]
    {
        win::set_input_level(id, db)
    }
    #[cfg(not(windows))]
    {
        let _ = (id, db);
        Err(format!("a microphone's level can't be set on {} yet", std::env::consts::OS))
    }
}

/// A made-up volume for demo mode: a few steps that change every `every`, at
/// `elapsed` since the start, so the volume layer has something to show.
pub fn demo_volume(elapsed: Duration, every: Duration) -> Volume {
    const STEPS: [f32; 6] = [0.40, 0.46, 0.52, 0.52, 0.34, 0.0];
    let n = (elapsed.as_secs_f64() / every.as_secs_f64().max(0.001)) as usize;
    let level = STEPS[n % STEPS.len()];
    Volume {
        level: if level == 0.0 { 0.34 } else { level },
        muted: level == 0.0,
    }
}

#[cfg(windows)]
mod win {
    use super::{InputLevel, NO_OUTPUT, Volume, VolumeKey};
    use crate::mixes::windows::{device, with_enumerator};
    use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
    use windows::Win32::Media::Audio::{IMMDeviceEnumerator, MMDeviceEnumerator, eConsole, eRender};
    use windows::Win32::System::Com::{
        CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
    };

    /// The default output device's endpoint volume.
    fn default_output() -> Option<IAudioEndpointVolume> {
        // SAFETY: COM calls on this thread. COM is initialised in the
        // multithreaded apartment and left so (the calling threads are the
        // service's own, which keep using it); a thread already in another
        // apartment refuses that and the calls below work in that one.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let enumerator: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
            let device = enumerator.GetDefaultAudioEndpoint(eRender, eConsole).ok()?;
            device.Activate(CLSCTX_ALL, None).ok()
        }
    }

    /// Changes the default output device's volume with `f`.
    pub(super) fn set<T>(f: impl FnOnce(&IAudioEndpointVolume) -> windows::core::Result<T>) -> Result<T, String> {
        let v = default_output().ok_or(NO_OUTPUT)?;
        f(&v).map_err(|e| e.message())
    }

    fn volume_of(v: &IAudioEndpointVolume) -> windows::core::Result<Volume> {
        // SAFETY: COM calls on a valid interface.
        unsafe {
            Ok(Volume { level: v.GetMasterVolumeLevelScalar()?.clamp(0.0, 1.0), muted: v.GetMute()?.as_bool() })
        }
    }

    pub(super) fn read() -> Option<Volume> {
        volume_of(&default_output()?).ok()
    }

    pub(super) fn press(key: VolumeKey) -> Result<Volume, String> {
        set(|v| {
            let now = volume_of(v)?;
            let to = now.after(key);
            // SAFETY: as in `set_master_volume`.
            unsafe {
                if to.level != now.level {
                    v.SetMasterVolumeLevelScalar(to.level, std::ptr::null())?;
                }
                if to.muted != now.muted {
                    v.SetMute(to.muted, std::ptr::null())?;
                }
            }
            Ok(to)
        })
    }

    fn endpoint_volume(e: &IMMDeviceEnumerator, id: &str) -> Option<IAudioEndpointVolume> {
        // SAFETY: a COM call on a valid device.
        unsafe { device(e, id)?.Activate(CLSCTX_ALL, None).ok() }
    }

    pub(super) fn input_level(id: &str) -> Option<InputLevel> {
        with_enumerator(|e| {
            let v = endpoint_volume(e, id)?;
            let (mut min_db, mut max_db, mut step_db) = (0f32, 0f32, 0f32);
            // SAFETY: COM calls on a valid interface, into our own floats.
            unsafe {
                v.GetVolumeRange(&mut min_db, &mut max_db, &mut step_db).ok()?;
                let db = v.GetMasterVolumeLevel().ok()?;
                [db, min_db, max_db].iter().all(|x| x.is_finite()).then_some(InputLevel {
                    db,
                    min_db,
                    max_db,
                    step_db: if step_db.is_finite() { step_db.max(0.0) } else { 0.0 },
                })
            }
        })
        .flatten()
    }

    pub(super) fn set_input_level(id: &str, db: f32) -> Result<(), String> {
        with_enumerator(|e| {
            let v = endpoint_volume(e, id).ok_or("the microphone isn't connected")?;
            let (mut min_db, mut max_db, mut step_db) = (0f32, 0f32, 0f32);
            // SAFETY: COM calls on a valid interface, from our own floats; no
            // event context (Windows' own sound settings follow the change).
            unsafe {
                v.GetVolumeRange(&mut min_db, &mut max_db, &mut step_db).map_err(|e| e.message())?;
                let to = if db.is_finite() { db.clamp(min_db.min(max_db), max_db.max(min_db)) } else { return Err("not a level".into()) };
                v.SetMasterVolumeLevel(to, std::ptr::null()).map_err(|e| e.message())
            }
        })
        .unwrap_or_else(|| Err("the sound devices can't be opened".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_demo_volume_steps_and_mutes() {
        let every = Duration::from_secs(10);
        let at = |s: u64| demo_volume(Duration::from_secs(s), every);
        assert_eq!(at(0), at(9), "steady between steps");
        assert_ne!(at(0), at(10));
        assert!(at(50).muted && at(50).level > 0.0, "muted keeps its level");
        assert_eq!(at(60), at(0), "and round again");
        for s in 0..70 {
            assert!((0.0..=1.0).contains(&at(s).level));
        }
    }

    #[test]
    fn a_volume_key_goes_by_two_percent() {
        let level = |percent: f32, key| {
            let after = Volume { level: percent / 100.0, muted: false }.after(key);
            assert!(!after.muted);
            (after.level * 100.0).round() as i32
        };
        use VolumeKey::{Down, Mute, Up};
        let up: Vec<i32> = [0.0, 1.0, 33.0, 34.0, 99.0, 100.0].iter().map(|p| level(*p, Up)).collect();
        assert_eq!(up, [2, 2, 34, 36, 100, 100]);
        let down: Vec<i32> = [100.0, 99.0, 34.0, 33.0, 1.0, 0.0].iter().map(|p| level(*p, Down)).collect();
        assert_eq!(down, [98, 98, 32, 32, 0, 0]);
        // Every step is one, whatever a level in between rounds to.
        let mut v = Volume { level: 0.0, muted: false };
        for step in 1..=50 {
            v = v.after(Up);
            assert_eq!((v.level * 100.0).round() as i32, step * 2);
        }
        for step in (0..50).rev() {
            v = v.after(Down);
            assert_eq!((v.level * 100.0).round() as i32, step * 2);
        }
        let muted = Volume { level: 0.5, muted: true };
        assert_eq!([muted.after(Up).muted, muted.after(Down).muted, muted.after(Mute).muted], [false, true, false]);
        assert_eq!(muted.after(Mute), Volume { level: 0.5, muted: false });
    }

    #[cfg(not(windows))]
    #[test]
    fn elsewhere_there_is_no_volume() {
        assert!(!volume_supported());
        assert_eq!(master_volume(), None);
        assert!(press_volume(VolumeKey::Up).is_err());
        assert_eq!(input_level("{0.0.1.00000000}.{x}"), None);
        assert!(set_input_level("{0.0.1.00000000}.{x}", 0.0).is_err());
        assert!(set_master_volume(0.5).is_err());
        assert!(set_master_volume(f32::NAN).is_err());
        assert!(set_master_mute(true).is_err());
    }
}
