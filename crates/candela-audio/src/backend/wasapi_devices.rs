//! Windows: the devices and apps for the source picker, with their levels.
//!
//! - Devices: the active output and input endpoints with their friendly names
//!   (MMDevice API) and which is the default.
//! - Apps: the audio sessions on the output devices (system sounds left out),
//!   by program file, the processes an app started counted as the app.
//! - Levels: output devices' and apps' from the system's own peak meters
//!   (`IAudioMeterInformation`; nothing is recorded). An input's meter shows only
//!   while something records from it, so inputs are opened (shared, read and
//!   thrown away) while their levels are asked for, and closed after.

use super::wasapi::{Process, Stream, device_id, device_name, processes, take_pwstr};
use crate::devices::{AudioApp, AudioDevice, DeviceList, Inputs, Lister, meter};
use crate::hardware::{Hardware, bluetooth_in, usb_id_in};
use std::collections::{BTreeMap, HashMap};
use windows::Win32::Foundation::{PROPERTYKEY, S_OK};
use windows::Win32::Media::Audio::Endpoints::IAudioMeterInformation;
use windows::Win32::Media::Audio::{
    AudioSessionStateActive, DEVICE_STATE_ACTIVE, EDataFlow, IAudioSessionControl2,
    IAudioSessionManager2, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator, eCapture, eConsole,
    eRender,
};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, STGM_READ};
use windows::core::{GUID, Interface};

pub(crate) struct WasapiLister {
    enumerator: Option<IMMDeviceEnumerator>,
    /// Peak meters by source key: output devices' and apps' sessions.
    meters: Vec<(String, IAudioMeterInformation)>,
    /// Input devices by id, for opening them when their levels are asked for.
    /// Each input with whether it is on Bluetooth.
    input_devices: Vec<(String, IMMDevice, bool)>,
    /// Inputs opened for their levels.
    open_inputs: HashMap<String, Stream>,
    scratch: Vec<f32>,
}

impl WasapiLister {
    pub(crate) fn new() -> Self {
        // SAFETY: COM was joined on this thread (the monitor's).
        let enumerator = unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }.ok();
        Self {
            enumerator,
            meters: Vec::new(),
            input_devices: Vec::new(),
            open_inputs: HashMap::new(),
            scratch: Vec::new(),
        }
    }
}

/// An active device: its id, name and interface.
pub(crate) type Endpoint = (String, String, IMMDevice);

/// An endpoint's device path (`{1}.USB\VID_1038&PID_12AD&MI_00\…`): the
/// property `{b3f8fa53-0004-438e-9003-51a46e139bfc},2` of its property store.
const DEVICE_PATH: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0xb3f8fa53_0004_438e_9003_51a46e139bfc),
    pid: 2,
};

/// The hardware behind an endpoint: the USB ids in its device path, and whether
/// it names a Bluetooth device.
pub(crate) fn hardware(device: &IMMDevice) -> Hardware {
    // SAFETY: COM calls on a valid interface; the PROPVARIANT frees itself.
    let path = unsafe {
        device
            .OpenPropertyStore(STGM_READ)
            .ok()
            .and_then(|store| store.GetValue(&DEVICE_PATH).ok())
            .map(|v| v.to_string())
    };
    Hardware {
        usb: path.as_deref().and_then(usb_id_in),
        usb_path: None,
        bluetooth: path.as_deref().is_some_and(bluetooth_in),
    }
}

/// The active devices of one kind, and the default's id.
pub(crate) fn endpoints(
    enumerator: &IMMDeviceEnumerator,
    flow: EDataFlow,
) -> Result<(Vec<Endpoint>, Option<String>), String> {
    // SAFETY: COM calls on valid interfaces.
    unsafe {
        let all = enumerator
            .EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE)
            .map_err(|e| format!("listing the sound devices: {e}"))?;
        let count = all.GetCount().unwrap_or(0);
        let mut out = Vec::new();
        for i in 0..count {
            let Ok(device) = all.Item(i) else { continue };
            let Some(id) = device_id(&device) else {
                continue;
            };
            let name = device_name(&device).unwrap_or_else(|| id.clone());
            out.push((id, name, device));
        }
        let default = enumerator
            .GetDefaultAudioEndpoint(flow, eConsole)
            .ok()
            .and_then(|d| device_id(&d));
        Ok((out, default))
    }
}

/// "Spotify" for `spotify.exe`.
pub(crate) fn app_name(exe: &str) -> String {
    crate::apps::app_name(exe)
}

/// The program a process runs: a browser's helper processes run the browser's
/// program too, so they count as the browser (capture listens to the whole tree).
fn program(procs: &[Process], pid: u32) -> Option<String> {
    procs.iter().find(|p| p.pid == pid).map(|p| p.exe.clone())
}

impl Lister for WasapiLister {
    fn list(&mut self) -> Result<DeviceList, String> {
        let Some(enumerator) = &self.enumerator else {
            return Err("the sound devices can't be opened".into());
        };
        let (outputs, out_default) = endpoints(enumerator, eRender)?;
        let (inputs, in_default) = endpoints(enumerator, eCapture)?;
        self.meters.clear();
        let mut apps: BTreeMap<String, AudioApp> = BTreeMap::new();
        let procs = processes();
        for (id, _, device) in &outputs {
            // SAFETY: COM calls on valid interfaces.
            unsafe {
                if let Ok(m) = device.Activate::<IAudioMeterInformation>(CLSCTX_ALL, None) {
                    self.meters.push((format!("output:{id}"), m));
                }
                let Ok(manager) = device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else {
                    continue;
                };
                let Ok(sessions) = manager.GetSessionEnumerator() else {
                    continue;
                };
                for i in 0..sessions.GetCount().unwrap_or(0) {
                    let Ok(session) = sessions.GetSession(i) else {
                        continue;
                    };
                    let Ok(s2) = session.cast::<IAudioSessionControl2>() else {
                        continue;
                    };
                    if s2.IsSystemSoundsSession() == S_OK {
                        continue;
                    }
                    let Some(exe) = s2.GetProcessId().ok().and_then(|pid| program(&procs, pid))
                    else {
                        continue;
                    };
                    let playing = session.GetState().ok() == Some(AudioSessionStateActive);
                    let shown = session
                        .GetDisplayName()
                        .ok()
                        .and_then(take_pwstr)
                        .filter(|n| !n.is_empty() && !n.starts_with('@'));
                    if let Ok(m) = session.cast::<IAudioMeterInformation>() {
                        self.meters.push((format!("app:{exe}"), m));
                    }
                    let entry = apps.entry(exe.clone()).or_insert_with(|| AudioApp {
                        name: app_name(&exe),
                        exe,
                        playing: false,
                    });
                    entry.playing |= playing;
                    if let Some(n) = shown {
                        entry.name = n;
                    }
                }
            }
        }
        let devices = |list: &[Endpoint], default: &Option<String>| {
            list.iter()
                .map(|(id, name, device)| AudioDevice {
                    default: default.as_deref() == Some(id.as_str()),
                    id: id.clone(),
                    name: name.clone(),
                    hardware: hardware(device),
                })
                .collect::<Vec<_>>()
        };
        let list = DeviceList {
            outputs: devices(&outputs, &out_default),
            inputs: devices(&inputs, &in_default),
            apps: apps.into_values().collect(),
            app_capture: true,
        };
        self.input_devices = inputs
            .into_iter()
            .map(|(id, _, d)| {
                let bluetooth = hardware(&d).bluetooth;
                (id, d, bluetooth)
            })
            .collect();
        self.open_inputs
            .retain(|id, _| self.input_devices.iter().any(|(i, _, _)| i == id));
        Ok(list)
    }

    fn levels(&mut self, inputs: &Inputs, out: &mut BTreeMap<String, f32>) {
        for (key, m) in &self.meters {
            // SAFETY: a COM call on a valid interface.
            let peak = unsafe { m.GetPeakValue() }.unwrap_or(0.0);
            let level = meter(peak);
            let slot = out.entry(key.clone()).or_insert(0.0);
            *slot = slot.max(level);
        }
        // Those no longer asked for close.
        let wanted = |id: &str, devices: &[(String, IMMDevice, bool)]| {
            devices.iter().any(|(i, _, bt)| i == id && inputs.wants(i, *bt))
        };
        let devices = &self.input_devices;
        self.open_inputs.retain(|id, _| wanted(id, devices));
        for (id, device, bluetooth) in &self.input_devices {
            if !inputs.wants(id, *bluetooth) {
                continue;
            }
            if !self.open_inputs.contains_key(id) {
                match Stream::open_device(device, false, false, id.clone()) {
                    Ok(s) => {
                        self.open_inputs.insert(id.clone(), s);
                    }
                    Err(e) => {
                        tracing::debug!("measuring input {id:?}: {e:?}");
                        continue;
                    }
                }
            }
            let Some(stream) = self.open_inputs.get_mut(id) else {
                continue;
            };
            self.scratch.clear();
            if stream.drain(&mut self.scratch).is_err() {
                self.open_inputs.remove(id);
                continue;
            }
            let peak = self.scratch.iter().fold(0.0f32, |m, x| m.max(x.abs()));
            out.insert(format!("input:{id}"), meter(peak));
        }
    }
}
