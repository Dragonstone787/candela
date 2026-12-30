//! Windows: programs' audio sessions, their volume, the output each program plays
//! on, and the default output.
//!
//! - Sessions and volumes: the audio sessions on the active outputs (system
//!   sounds left out), each program's `ISimpleAudioVolume` (the same as the
//!   mixes use, `mixes::windows`).
//! - Held programs ([`HeldApps`]): their sessions kept, each with its meter
//!   (`IAudioMeterInformation`: how loud it plays before its volume; nothing is
//!   recorded).
//! - The output a program plays on: Windows' per-app default output (Settings ›
//!   System › Sound › Volume mixer), kept by Windows per program. It is read and
//!   set through the activation factory of `Windows.Media.Internal.AudioPolicyConfig`
//!   (`SetPersistedDefaultAudioEndpoint`, `GetPersistedDefaultAudioEndpoint`), an
//!   interface Windows doesn't document, whose id changed with build 21390. Ported
//!   from EarTrumpet (`AudioPolicyConfigFactory`, `IAudioPolicyConfigFactory`,
//!   `AudioPolicyConfig.cs`; MIT, see THIRD-PARTY-NOTICES.md): the interface's
//!   layout, its two ids, the device interface path it takes and that it is set for
//!   the multimedia and console roles of every process of the program.
//! - The default output: `IPolicyConfig::SetDefaultEndpoint` (also undocumented,
//!   also as EarTrumpet does), for the multimedia and console roles.
//!
//! Every call joins COM's multithreaded apartment on the calling thread for its
//! length (as the master volume does), so the service can call from any thread.

#![allow(non_snake_case)]

use super::{AppAudio, AppSound, AppsSnapshot, HeldApps, Recording, app_name, combined, endpoint_of_path, interface_path};
use crate::backend::wasapi::{Com, processes};
use crate::backend::wasapi_devices::{endpoints, hardware};
use crate::devices::AudioDevice;
use crate::mixes::Volume;
use crate::mixes::guard;
use crate::mixes::windows::{SessionRef, list_sessions, said, windows_build, with_enumerator};
use std::collections::BTreeMap;
use std::ffi::c_void;
use windows::Win32::Media::Audio::Endpoints::IAudioMeterInformation;
use windows::Win32::Media::Audio::{IMMDeviceEnumerator, eCapture, eRender};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::core::{GUID, HRESULT, HSTRING, IUnknown, PCWSTR, RuntimeName, interface};

/// Windows' roles a default is set for: console and multimedia (`ERole`).
const CONSOLE: i32 = 0;
const MULTIMEDIA: i32 = 1;
/// `EDataFlow::eRender`.
const RENDER: i32 = 0;
/// From this build on the factory has the newer interface id.
const NEW_FACTORY_BUILD: u32 = 21390;

/// The class whose activation factory keeps programs' outputs.
struct AudioPolicyConfig;

impl RuntimeName for AudioPolicyConfig {
    const NAME: &'static str = "Windows.Media.Internal.AudioPolicyConfig";
}

/// The factory's interface (one layout, two ids): IInspectable's three methods,
/// nineteen this code never calls, then the three for programs' outputs.
macro_rules! policy_factory {
    ($name:ident, $iid:literal) => {
        #[interface($iid)]
        unsafe trait $name: IUnknown {
            fn GetIids(&self) -> HRESULT;
            fn GetRuntimeClassName(&self) -> HRESULT;
            fn GetTrustLevel(&self) -> HRESULT;
            fn add_CtxVolumeChange(&self) -> HRESULT;
            fn remove_CtxVolumeChanged(&self) -> HRESULT;
            fn add_RingerVibrateStateChanged(&self) -> HRESULT;
            fn remove_RingerVibrateStateChange(&self) -> HRESULT;
            fn SetVolumeGroupGainForId(&self) -> HRESULT;
            fn GetVolumeGroupGainForId(&self) -> HRESULT;
            fn GetActiveVolumeGroupForEndpointId(&self) -> HRESULT;
            fn GetVolumeGroupsForEndpoint(&self) -> HRESULT;
            fn GetCurrentVolumeContext(&self) -> HRESULT;
            fn SetVolumeGroupMuteForId(&self) -> HRESULT;
            fn GetVolumeGroupMuteForId(&self) -> HRESULT;
            fn SetRingerVibrateState(&self) -> HRESULT;
            fn GetRingerVibrateState(&self) -> HRESULT;
            fn SetPreferredChatApplication(&self) -> HRESULT;
            fn ResetPreferredChatApplication(&self) -> HRESULT;
            fn GetPreferredChatApplication(&self) -> HRESULT;
            fn GetCurrentChatApplications(&self) -> HRESULT;
            fn add_ChatContextChanged(&self) -> HRESULT;
            fn remove_ChatContextChanged(&self) -> HRESULT;
            fn SetPersistedDefaultAudioEndpoint(&self, process: u32, flow: i32, role: i32, device: *mut c_void) -> HRESULT;
            fn GetPersistedDefaultAudioEndpoint(&self, process: u32, flow: i32, role: i32, device: *mut *mut c_void) -> HRESULT;
            fn ClearAllPersistedApplicationDefaultEndpoints(&self) -> HRESULT;
        }
    };
}

policy_factory!(IAudioPolicyConfigFactory, "ab3d4648-e242-459f-b02f-541c70306324");
policy_factory!(IAudioPolicyConfigFactoryDownlevel, "2a59116d-6c4f-45e0-a74f-707e3fef9258");

/// `IPolicyConfig`: ten methods this code never calls, then `SetDefaultEndpoint`.
#[interface("f8679f50-850a-41cf-9c72-430f290290c8")]
unsafe trait IPolicyConfig: IUnknown {
    fn GetMixFormat(&self) -> HRESULT;
    fn GetDeviceFormat(&self) -> HRESULT;
    fn ResetDeviceFormat(&self) -> HRESULT;
    fn SetDeviceFormat(&self) -> HRESULT;
    fn GetProcessingPeriod(&self) -> HRESULT;
    fn SetProcessingPeriod(&self) -> HRESULT;
    fn GetShareMode(&self) -> HRESULT;
    fn SetShareMode(&self) -> HRESULT;
    fn GetPropertyValue(&self) -> HRESULT;
    fn SetPropertyValue(&self) -> HRESULT;
    fn SetDefaultEndpoint(&self, device: PCWSTR, role: i32) -> HRESULT;
}

/// `PolicyConfigClient`, the class that has `IPolicyConfig`.
const POLICY_CONFIG_CLIENT: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);

/// The factory, by the interface this build of Windows has.
enum Factory {
    New(IAudioPolicyConfigFactory),
    Downlevel(IAudioPolicyConfigFactoryDownlevel),
}

impl Factory {
    fn load(build: Option<u32>) -> Result<Factory, String> {
        let why = |e: windows::core::Error| format!("Windows' per-app output can't be reached: {}", said(&e));
        if build.is_none_or(|b| b >= NEW_FACTORY_BUILD) {
            windows::core::factory::<AudioPolicyConfig, IAudioPolicyConfigFactory>().map(Factory::New).map_err(why)
        } else {
            windows::core::factory::<AudioPolicyConfig, IAudioPolicyConfigFactoryDownlevel>()
                .map(Factory::Downlevel)
                .map_err(why)
        }
    }

    /// Plays process `pid`'s sound on `output` (`None`: the default).
    fn set(&self, pid: u32, output: Option<&str>) -> Result<(), String> {
        let path = output.map(|id| HSTRING::from(interface_path(id, true)));
        // An HSTRING is one pointer; null is the empty string, which clears it.
        let raw: *mut c_void = path.as_ref().map_or(std::ptr::null_mut(), |h| {
            // SAFETY: HSTRING is a transparent pointer; `path` outlives the calls.
            unsafe { std::mem::transmute_copy::<HSTRING, *mut c_void>(h) }
        });
        for role in [MULTIMEDIA, CONSOLE] {
            // SAFETY: a COM call on a valid interface with a borrowed HSTRING.
            let hr = unsafe {
                match self {
                    Factory::New(f) => f.SetPersistedDefaultAudioEndpoint(pid, RENDER, role, raw),
                    Factory::Downlevel(f) => f.SetPersistedDefaultAudioEndpoint(pid, RENDER, role, raw),
                }
            };
            hr.ok().map_err(|e| said(&e))?;
        }
        Ok(())
    }

    /// The output process `pid` plays on by choice, if it has one.
    fn get(&self, pid: u32) -> Option<String> {
        let mut raw: *mut c_void = std::ptr::null_mut();
        // SAFETY: a COM call on a valid interface; the HSTRING it hands out is
        // ours and freed when `owned` drops.
        unsafe {
            let hr = match self {
                Factory::New(f) => f.GetPersistedDefaultAudioEndpoint(pid, RENDER, MULTIMEDIA, &mut raw),
                Factory::Downlevel(f) => f.GetPersistedDefaultAudioEndpoint(pid, RENDER, MULTIMEDIA, &mut raw),
            };
            let owned: HSTRING = std::mem::transmute::<*mut c_void, HSTRING>(raw);
            if hr.is_err() {
                return None;
            }
            endpoint_of_path(&String::from_utf16_lossy(&owned))
        }
    }
}

/// Programs' sound on Windows.
pub(crate) struct WindowsApps {
    build: Option<u32>,
}

impl WindowsApps {
    pub(crate) fn new() -> WindowsApps {
        WindowsApps { build: windows_build() }
    }

    /// The program sessions of `exe` on every output.
    fn sessions_of(enumerator: &IMMDeviceEnumerator, exe: &str) -> Vec<SessionRef> {
        list_sessions(enumerator, eRender, None, &processes()).into_iter().filter(|s| s.exe == exe).collect()
    }
}

/// Programs' sessions kept open, with their meters.
struct WindowsHeld {
    sessions: Vec<(SessionRef, Option<IAudioMeterInformation>)>,
    /// COM on the holding thread; dropped after the sessions.
    _com: Option<Com>,
}

impl HeldApps for WindowsHeld {
    fn peak(&mut self, exe: &str) -> f32 {
        self.sessions
            .iter()
            .filter(|(s, _)| s.exe == exe)
            .filter_map(|(_, m)| m.as_ref())
            // SAFETY: a COM call on a valid interface.
            .map(|m| unsafe { m.GetPeakValue() }.unwrap_or(0.0))
            .fold(0.0, f32::max)
    }

    fn volume(&mut self, exe: &str) -> Option<Volume> {
        let volumes: Vec<Volume> = self.sessions.iter().filter(|(s, _)| s.exe == exe).filter_map(|(s, _)| s.volume()).collect();
        (!volumes.is_empty()).then(|| combined(&volumes))
    }

    fn set_volume(&mut self, exe: &str, volume: Volume) -> Result<(), String> {
        for (s, _) in self.sessions.iter().filter(|(s, _)| s.exe == exe) {
            s.set_volume(volume).map_err(|e| said(&e))?;
        }
        Ok(())
    }
}

/// The devices of one kind, with the default marked and their hardware.
fn devices(enumerator: &IMMDeviceEnumerator, output: bool) -> Result<Vec<AudioDevice>, String> {
    let (list, default) = endpoints(enumerator, if output { eRender } else { eCapture })?;
    Ok(list
        .iter()
        .map(|(id, name, device)| AudioDevice {
            default: default.as_deref() == Some(id.as_str()),
            id: id.clone(),
            name: name.clone(),
            hardware: hardware(device),
        })
        .collect())
}

impl AppAudio for WindowsApps {
    fn backend(&self) -> &'static str {
        "windows"
    }

    fn snapshot(&mut self) -> Result<AppsSnapshot, String> {
        let factory = Factory::load(self.build).ok();
        with_enumerator(|e| {
            let outputs = devices(e, true)?;
            let inputs = devices(e, false)?;
            let mut by_exe: BTreeMap<String, Vec<SessionRef>> = BTreeMap::new();
            for s in list_sessions(e, eRender, None, &processes()) {
                if s.exe.is_empty() || guard::check_program(&s.exe, &[]).is_err() {
                    continue;
                }
                by_exe.entry(s.exe.clone()).or_default().push(s);
            }
            let apps = by_exe
                .into_iter()
                .map(|(exe, list)| {
                    let volumes: Vec<Volume> = list.iter().filter_map(SessionRef::volume).collect();
                    let v = combined(&volumes);
                    let mut plays_on: Vec<String> = list.iter().map(|s| s.endpoint.clone()).collect();
                    plays_on.sort();
                    plays_on.dedup();
                    let mut pids: Vec<u32> = list.iter().map(|s| s.pid).filter(|p| *p != 0).collect();
                    pids.sort_unstable();
                    pids.dedup();
                    // The choice counts when every process of it has the same one.
                    let chosen = factory.as_ref().and_then(|f| {
                        let each: Vec<Option<String>> = pids.iter().map(|p| f.get(*p)).collect();
                        let first = each.first()?.clone()?;
                        each.iter().all(|c| c.as_deref() == Some(first.as_str())).then_some(first)
                    });
                    AppSound {
                        name: list.iter().find_map(|s| s.name.clone()).unwrap_or_else(|| app_name(&exe)),
                        playing: list.iter().any(|s| s.active),
                        volume: v.level,
                        muted: v.muted,
                        plays_on,
                        chosen,
                        handles: pids,
                        exe,
                    }
                })
                .collect();
            Ok(AppsSnapshot { outputs, inputs, apps })
        })
        .unwrap_or_else(|| Err("the sound devices can't be opened".into()))
    }

    fn set_volume(&mut self, exe: &str, volume: Volume) -> Result<(), String> {
        with_enumerator(|e| {
            let sessions = Self::sessions_of(e, exe);
            if sessions.is_empty() {
                return Err(format!("{exe:?} has no sound open"));
            }
            for s in sessions {
                s.set_volume(volume).map_err(|e| said(&e))?;
            }
            Ok(())
        })
        .unwrap_or_else(|| Err("the sound devices can't be opened".into()))
    }

    fn set_output(&mut self, exe: &str, output: Option<&str>) -> Result<(), String> {
        let factory = Factory::load(self.build)?;
        with_enumerator(|e| {
            let mut pids: Vec<u32> = Self::sessions_of(e, exe).iter().map(|s| s.pid).filter(|p| *p != 0).collect();
            pids.sort_unstable();
            pids.dedup();
            if pids.is_empty() {
                return Err(format!("{exe:?} has no sound open"));
            }
            for pid in pids {
                factory.set(pid, output)?;
            }
            Ok(())
        })
        .unwrap_or_else(|| Err("the sound devices can't be opened".into()))
    }

    fn can_hold(&self) -> bool {
        true
    }

    fn hold(&mut self, exes: &[String]) -> Result<Box<dyn HeldApps>, String> {
        let com = Com::init();
        let sessions = with_enumerator(|e| {
            list_sessions(e, eRender, None, &processes())
                .into_iter()
                .filter(|s| exes.contains(&s.exe))
                .map(|s| {
                    let meter = s.meter();
                    (s, meter)
                })
                .collect::<Vec<_>>()
        })
        .ok_or("the sound devices can't be opened")?;
        Ok(Box::new(WindowsHeld { sessions, _com: com }))
    }

    fn recordings(&mut self) -> Result<Vec<Recording>, String> {
        with_enumerator(|e| {
            let mut out: Vec<Recording> = Vec::new();
            for s in list_sessions(e, eCapture, None, &processes()) {
                // Active sessions only (a program that has recorded and
                // stopped keeps an inactive one), programs only, Candela's own
                // left out (its test recordings and levels).
                if !s.active || s.exe.is_empty() || guard::check_program(&s.exe, &[]).is_err() {
                    continue;
                }
                match out.iter_mut().find(|r| r.exe == s.exe && r.input == s.endpoint) {
                    Some(r) => {
                        if s.pid != 0 && !r.handles.contains(&s.pid) {
                            r.handles.push(s.pid);
                        }
                    }
                    None => out.push(Recording {
                        name: s.name.clone().unwrap_or_else(|| app_name(&s.exe)),
                        input: s.endpoint.clone(),
                        handles: if s.pid == 0 { Vec::new() } else { vec![s.pid] },
                        exe: s.exe,
                    }),
                }
            }
            Ok(out)
        })
        .unwrap_or_else(|| Err("the sound devices can't be opened".into()))
    }

    fn set_default_output(&mut self, id: &str) -> Result<(), String> {
        let _com = Com::init();
        // SAFETY: COM is joined on this thread; the id outlives the calls.
        unsafe {
            let policy: IPolicyConfig =
                CoCreateInstance(&POLICY_CONFIG_CLIENT, None, CLSCTX_ALL).map_err(|e| said(&e))?;
            let wide = HSTRING::from(id);
            for role in [MULTIMEDIA, CONSOLE] {
                policy.SetDefaultEndpoint(PCWSTR(wide.as_ptr()), role).ok().map_err(|e| said(&e))?;
            }
        }
        Ok(())
    }
}
