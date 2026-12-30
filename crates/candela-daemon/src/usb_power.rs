//! USB power saving of the Corsair hubs that stop taking output reports with it
//! on (Windows only).
//!
//! The Lighting Node Pro (1b1c:0c0b) hangs on Windows a minute or two after it is
//! driven: it takes no more HID output reports until its USB connection is reset.
//! Corsair's own service works around this for that hub and the Commander Pro
//! (1b1c:0c10): in each of their USB device instances' `Device Parameters`
//! (`HKLM\SYSTEM\CurrentControlSet\Enum\USB\VID_1B1C&PID_0C0B\<instance>`), the
//! four values of [`VALUES`] are turned off: a REG_DWORD above 0 is set to 0, a
//! REG_BINARY is deleted and written again as REG_DWORD 0, a missing value is left
//! alone. Windows reads them when the device starts, so they apply after a replug
//! or a restart of the PC. The controllers built into two cases, the Obsidian
//! 1000D's Commander Pro (1b1c:1d00) and the SPEC-OMEGA RGB's Lighting Node Pro
//! (1b1c:1d04), are the same controllers under ids of their own
//! (docs/protocols/corsair-lighting-node.md, section 2), so they count too.
//!
//! For every other device the values are only read, and only written to Candela's
//! log when one of its writes times out ([`log_values`]), with its hub and port and
//! the hub's own values.
//!
//! Power saving isn't the whole cause: the Lighting Node Pro hung a third time with
//! all four values at 0 (2026-12-23). So the message of a hung hub speaks of it only
//! when it is on, or was changed since the hub last started ([`hint`]).
//!
//! Candela does the same, only when the user asks (`POST
//! /api/devices/{id}/usb-power-saving`), for the one hub they ask it for (all its
//! instances: one per USB port it has been plugged into). Writing under `Enum`
//! needs administrator rights: a service that has them writes directly; one that
//! hasn't runs `candela.exe --usb-power-saving-off 1b1c:0c0b` with them, through
//! the usual Windows prompt ([`HELPER_ARG`]), as Settings › This PC does for the
//! login task.
//!
//! The rules (which values are on, what to write) are plain code over the
//! [`Registry`] trait, tested everywhere with a fake; the registry itself is
//! Windows-only. Elsewhere the feature doesn't apply (`usb_power_saving: null`).

use crate::devices::DeviceSnapshot;
use crate::state::lock;
use candela_core::DeviceInfo;
use serde_json::{Value as Json, json};
use std::collections::HashMap;
use std::sync::Mutex;

/// The driver of the hubs.
pub const DRIVER: &str = "corsair_lighting_node";

/// The hubs whose power saving Candela offers to turn off: the Lighting Node Pro
/// and the Commander Pro, on their own and built into a case, by USB vendor and
/// product id.
pub const HUBS: [(u16, u16); 4] = [(0x1b1c, 0x0c0b), (0x1b1c, 0x0c10), (0x1b1c, 0x1d00), (0x1b1c, 0x1d04)];

/// The values in an instance's `Device Parameters` that keep its power saving on.
pub const VALUES: [&str; 4] = [
    "DeviceSelectiveSuspended",
    "EnhancedPowerManagementEnabled",
    "SelectiveSuspendEnabled",
    "AllowIdleIrpInD3",
];

/// `candela.exe --usb-power-saving-off VID:PID`: the one-shot helper the service
/// runs with administrator rights (Windows asks first) when it hasn't them.
pub const HELPER_ARG: &str = "--usb-power-saving-off";

/// A registry value as the rules see it.
#[derive(Clone, Debug, PartialEq)]
pub enum RegValue {
    Dword(u32),
    Binary(Vec<u8>),
    /// Any other type: never on, never changed.
    Other,
}

impl RegValue {
    /// Whether it keeps power saving on: a REG_DWORD above 0, or a REG_BINARY
    /// with any byte that isn't 0.
    pub fn is_on(&self) -> bool {
        match self {
            Self::Dword(n) => *n > 0,
            Self::Binary(bytes) => bytes.iter().any(|&b| b != 0),
            Self::Other => false,
        }
    }

    /// What turning it off writes, as Corsair's service does: `None` for a
    /// REG_DWORD already 0 and any other type.
    pub fn fix(&self) -> Option<Fix> {
        match self {
            Self::Dword(n) if *n > 0 => Some(Fix::SetZero),
            Self::Binary(_) => Some(Fix::Replace),
            _ => None,
        }
    }
}

/// A change to one value.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fix {
    /// Set the REG_DWORD to 0.
    SetZero,
    /// Delete the REG_BINARY, then write a REG_DWORD 0 of the same name.
    Replace,
}

/// Why the registry refused.
#[derive(Clone, Debug, PartialEq)]
pub enum RegError {
    /// Access denied: administrator rights are needed.
    Denied,
    Failed(String),
}

/// The registry under `HKLM\SYSTEM\CurrentControlSet\Enum\USB`. `device` is a
/// device's key there (`VID_1B1C&PID_0C0B`), `params` an instance's `Device
/// Parameters` key relative to it (`VID_1B1C&PID_0C0B\<instance>\Device Parameters`).
pub trait Registry {
    /// The instance keys under `device` (empty when it has none).
    fn instances(&self, device: &str) -> Result<Vec<String>, RegError>;
    /// A value of `params`; `None` when it (or the key) is missing.
    fn value(&self, params: &str, name: &str) -> Result<Option<RegValue>, RegError>;
    /// Writes `name` as REG_DWORD 0.
    fn set_zero(&mut self, params: &str, name: &str) -> Result<(), RegError>;
    /// Deletes `name` (missing already: fine).
    fn delete(&mut self, params: &str, name: &str) -> Result<(), RegError>;
}

/// A USB device's key under `Enum\USB`.
pub fn device_key((vid, pid): (u16, u16)) -> String {
    format!("VID_{vid:04X}&PID_{pid:04X}")
}

fn params_of(device: &str, instance: &str) -> String {
    format!(r"{device}\{instance}\Device Parameters")
}

/// Whether power saving is on for hub `id`: any of [`VALUES`] on in any of its
/// instances.
pub fn is_on(reg: &dyn Registry, id: (u16, u16)) -> Result<bool, RegError> {
    let device = device_key(id);
    for instance in reg.instances(&device)? {
        let params = params_of(&device, &instance);
        for name in VALUES {
            if reg.value(&params, name)?.is_some_and(|v| v.is_on()) {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

/// Turns power saving off for every instance of hub `id`, as [`RegValue::fix`]
/// says; missing values are left alone. Returns how many values changed.
pub fn turn_off(reg: &mut dyn Registry, id: (u16, u16)) -> Result<usize, RegError> {
    let device = device_key(id);
    let mut changed = 0;
    for instance in reg.instances(&device)? {
        let params = params_of(&device, &instance);
        for name in VALUES {
            let Some(fix) = reg.value(&params, name)?.and_then(|v| v.fix()) else {
                continue;
            };
            if fix == Fix::Replace {
                reg.delete(&params, name)?;
            }
            reg.set_zero(&params, name)?;
            changed += 1;
        }
    }
    Ok(changed)
}

/// The keys under `Enum\USB` of the device behind a HID path
/// (`\\?\HID#VID_1B1C&PID_0C1C&MI_00&Col01#7&…#{…}`): the USB device's, and for one
/// interface of a composite device (`&MI_00`) that interface's too.
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn keys_of_path(path: &str) -> Vec<String> {
    let id = path.split('#').nth(1).unwrap_or_default().to_ascii_uppercase();
    let part = |p: &str| id.split('&').find(|s| s.starts_with(p)).map(str::to_string);
    let (Some(vid), Some(pid)) = (part("VID_"), part("PID_")) else {
        return Vec::new();
    };
    let device = format!("{vid}&{pid}");
    let interface = part("MI_").map(|mi| format!("{device}&{mi}"));
    std::iter::once(device).chain(interface).collect()
}

/// The values of [`VALUES`] that `device` has, instance by instance: `"VID_1B1C&…:
/// SelectiveSuspendEnabled = 1; no values"`. Instances aren't named (their names may
/// hold serial numbers).
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn describe(reg: &dyn Registry, device: &str) -> String {
    let instances = match reg.instances(device) {
        Ok(i) => i,
        Err(e) => return format!("{device}: can't be read ({e:?})"),
    };
    let each: Vec<String> = instances.iter().map(|instance| values_of(reg, device, instance)).collect();
    format!("{device}: {}", if each.is_empty() { "no instance".into() } else { each.join("; ") })
}

/// One instance's values: `"SelectiveSuspendEnabled = 1"`, or `"no values"`.
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn values_of(reg: &dyn Registry, device: &str, instance: &str) -> String {
    let params = params_of(device, instance);
    let values: Vec<String> = VALUES
        .iter()
        .filter_map(|name| match reg.value(&params, name) {
            Ok(None) => None,
            Ok(Some(RegValue::Dword(n))) => Some(format!("{name} = {n}")),
            Ok(Some(RegValue::Binary(b))) => Some(format!("{name} = {b:02x?}")),
            Ok(Some(RegValue::Other)) => Some(format!("{name} = (another type)")),
            Err(e) => Some(format!("{name}: can't be read ({e:?})")),
        })
        .collect();
    if values.is_empty() { "no values".into() } else { values.join(", ") }
}

/// `USB\VID_1B1C&PID_0C0B\<instance>` as its key under `Enum\USB` and its instance.
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn split_id(id: &str) -> Option<(&str, &str)> {
    let rest = id.get(..4).filter(|p| p.eq_ignore_ascii_case(r"USB\")).and_then(|_| id.get(4..))?;
    rest.split_once('\\').filter(|(d, i)| !d.is_empty() && !i.is_empty() && !i.contains('\\'))
}

/// Where a device is and its hub's own values: `on port 3 of USB\…; that hub: no
/// values`.
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn describe_place(reg: &dyn Registry, hub: Option<&str>, port: Option<u32>) -> String {
    let port = port.map_or("an unknown port".into(), |p| format!("port {p}"));
    match hub {
        None => format!("on {port} of an unknown hub"),
        Some(hub) => {
            let values = split_id(hub).map_or("not on USB".into(), |(d, i)| values_of(reg, d, i));
            format!("on {port} of {hub}; that hub: {values}")
        }
    }
}

/// What a hung hub's message says of its power saving.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
pub enum Saving {
    Off,
    On,
    /// Off, but its settings changed after the hub last started, so it may still run
    /// with the old ones.
    NotApplied,
}

/// Settings written this much later than the hub arrived (in 100 ns, as Windows
/// counts) were changed after it started: what Windows writes itself while the hub
/// starts comes within moments.
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
const AFTER_START: u64 = 60 * 10_000_000;

/// The state for `on` (any value on), the time its settings were last `written`
/// and the time the hub last `arrived` (both as Windows' FILETIME).
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn saving(on: bool, written: Option<u64>, arrived: Option<u64>) -> Saving {
    match (on, written, arrived) {
        (true, ..) => Saving::On,
        (false, Some(w), Some(a)) if w > a.saturating_add(AFTER_START) => Saving::NotApplied,
        _ => Saving::Off,
    }
}

/// What to add to the message of a hung hub, if anything.
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn saving_text(saving: Saving) -> &'static str {
    match saving {
        Saving::Off => "",
        Saving::On => " Its USB power saving is on, which can cause this: turn it off on this page.",
        Saving::NotApplied => {
            " Its USB power settings changed after it last started: they apply once it is plugged in again or the PC restarts."
        }
    }
}

/// What the message of a hung device says of its USB power saving: something only
/// for a hub of [`HUBS`] on Windows whose saving is on, or whose settings don't
/// apply yet. Only reads.
pub fn hint(info: &DeviceInfo) -> &'static str {
    #[cfg(windows)]
    {
        let Some(hub) = hub_of(info) else { return "" };
        let place = candela_drivers::hid_util::usb_place_of_path(&info.location);
        let unit = place.as_ref().and_then(|p| split_id(&p.device).map(|s| (p.device.as_str(), s)));
        let state = match unit {
            Some((id, (device, instance))) => {
                let params = params_of(device, instance);
                let on = VALUES
                    .iter()
                    .any(|v| win::WinRegistry.value(&params, v).ok().flatten().is_some_and(|v| v.is_on()));
                saving(on, win::written(&params), crate::usb_reset::win::arrived(id))
            }
            None => saving(is_on(&win::WinRegistry, hub).unwrap_or(false), None, None),
        };
        saving_text(state)
    }
    #[cfg(not(windows))]
    {
        let _ = info;
        ""
    }
}

/// Writes the USB power values of the device behind the HID path `path` to the log,
/// once for each device in a run: one of its writes timed out, and its power saving
/// may be why. Its hub and port, and the hub's own values, each time. Only reads.
#[cfg(windows)]
pub fn log_values(path: &str) {
    static LOGGED: Mutex<Vec<String>> = Mutex::new(Vec::new());
    for key in keys_of_path(path) {
        let mut logged = lock(&LOGGED);
        if !logged.contains(&key) {
            tracing::info!("USB power values of {}", describe(&win::WinRegistry, &key));
            logged.push(key);
        }
    }
    if let Some(p) = candela_drivers::hid_util::usb_place_of_path(path) {
        let place = describe_place(&win::WinRegistry, p.hub.as_deref(), p.port);
        tracing::info!("the device whose write timed out is {place}");
    }
}

/// The hub a device is, when its driver is the hubs' and its USB id is one of
/// [`HUBS`] (read from its id, `corsair_lighting_node:1b1c:0c0b:<serial>`).
pub fn hub_of(info: &DeviceInfo) -> Option<(u16, u16)> {
    if info.driver != DRIVER {
        return None;
    }
    let mut parts = info.id.split(':').skip(1);
    let vid = u16::from_str_radix(parts.next()?, 16).ok()?;
    let pid = u16::from_str_radix(parts.next()?, 16).ok()?;
    HUBS.contains(&(vid, pid)).then_some((vid, pid))
}

/// `1b1c:0c0b` as a hub of [`HUBS`] (the helper's argument); anything else `None`.
pub fn parse_hub(arg: &str) -> Option<(u16, u16)> {
    let (vid, pid) = arg.split_once(':')?;
    let id = (u16::from_str_radix(vid, 16).ok()?, u16::from_str_radix(pid, 16).ok()?);
    HUBS.contains(&id).then_some(id)
}

/// Why turning it off failed.
#[derive(Debug, PartialEq)]
pub enum OffError {
    /// The Windows prompt for administrator rights was declined.
    Declined,
    Failed(String),
}

/// Runs the helper with administrator rights (Windows asks first).
pub type Elevate = Box<dyn Fn((u16, u16)) -> Result<(), OffError> + Send + Sync>;

/// What a device's view showed last, kept until it is opened again.
struct Cached {
    index: usize,
    reconnects: u32,
    on: Option<bool>,
}

/// The service's side: the registry (none where the feature doesn't apply), how
/// administrator rights are asked for, and the state last read for each hub
/// device, so the device list doesn't read the registry on every poll. A device's
/// state is read again when it is opened again (another index or another
/// reconnect) and after a change.
pub struct UsbPower {
    reg: Option<Mutex<Box<dyn Registry + Send>>>,
    /// This process has administrator rights.
    elevated: bool,
    elevate: Elevate,
    cache: Mutex<HashMap<String, Cached>>,
}

impl Default for UsbPower {
    /// Windows' registry on Windows; elsewhere nothing applies.
    fn default() -> Self {
        #[cfg(windows)]
        {
            Self {
                reg: Some(Mutex::new(Box::new(win::WinRegistry))),
                elevated: crate::winctl::is_admin() == Some(true),
                elevate: Box::new(win::elevate),
                cache: Mutex::default(),
            }
        }
        #[cfg(not(windows))]
        {
            Self {
                reg: None,
                elevated: false,
                elevate: Box::new(|_| Err(OffError::Failed("Windows only".into()))),
                cache: Mutex::default(),
            }
        }
    }
}

impl UsbPower {
    /// With another registry (tests).
    #[cfg(test)]
    pub fn with(reg: Box<dyn Registry + Send>, elevated: bool, elevate: Elevate) -> Self {
        Self { reg: Some(Mutex::new(reg)), elevated, elevate, cache: Mutex::default() }
    }

    /// The hub a device is, where the feature applies (Windows).
    pub fn hub(&self, info: &DeviceInfo) -> Option<(u16, u16)> {
        self.reg.as_ref().and_then(|_| hub_of(info))
    }

    /// A device's `usb_power_saving`: `{"on": bool}` for a hub of [`HUBS`] on
    /// Windows, else `null` (also when the registry can't be read).
    pub fn view(&self, d: &DeviceSnapshot) -> Json {
        let (Some(reg), Some(hub)) = (&self.reg, hub_of(&d.info)) else {
            return Json::Null;
        };
        let fresh = |c: &Cached| c.index == d.index && c.reconnects == d.status.reconnects;
        let cached = lock(&self.cache).get(&d.info.id).filter(|c| fresh(c)).map(|c| c.on);
        let on = match cached {
            Some(on) => on,
            None => {
                let on = is_on(&**lock(reg), hub).ok();
                lock(&self.cache)
                    .insert(d.info.id.clone(), Cached { index: d.index, reconnects: d.status.reconnects, on });
                on
            }
        };
        on.map_or(Json::Null, |on| json!({ "on": on }))
    }

    /// Turns power saving off for hub `hub` (every instance): directly with
    /// administrator rights, else through the helper run with them. Returns
    /// whether it is still on, read again afterwards.
    pub fn turn_off(&self, hub: (u16, u16)) -> Result<bool, OffError> {
        let Some(reg) = &self.reg else {
            return Err(OffError::Failed("USB power saving is changed here on Windows only".into()));
        };
        let done = turn_off(&mut **lock(reg), hub);
        let done = match done {
            Ok(n) => {
                tracing::info!("USB power saving of {}: {n} values turned off", device_key(hub));
                Ok(())
            }
            Err(RegError::Denied) if !self.elevated => {
                tracing::info!("USB power saving of {}: asking for administrator rights", device_key(hub));
                (self.elevate)(hub)
            }
            Err(RegError::Denied) => Err(OffError::Failed("Windows refused the change".into())),
            Err(RegError::Failed(e)) => Err(OffError::Failed(e)),
        };
        lock(&self.cache).clear();
        done?;
        is_on(&**lock(reg), hub).map_err(|e| match e {
            RegError::Denied => OffError::Failed("its state can't be read".into()),
            RegError::Failed(e) => OffError::Failed(e),
        })
    }
}

/// `candela.exe --usb-power-saving-off VID:PID`, run with administrator rights:
/// turns it off for that hub, which must be one of [`HUBS`]. Exit code 0 when done.
#[cfg(windows)]
pub fn helper_command(args: &[String]) -> i32 {
    let Some(hub) = args.first().and_then(|a| parse_hub(a)) else {
        eprintln!("error: not one of the hubs whose USB power saving Candela turns off");
        return 2;
    };
    match turn_off(&mut win::WinRegistry, hub) {
        Ok(_) => 0,
        Err(e) => {
            eprintln!("error: {e:?}");
            1
        }
    }
}

#[cfg(windows)]
mod win {
    use super::{OffError, RegError, RegValue, Registry};
    use windows::Win32::Foundation::{
        ERROR_ACCESS_DENIED, ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_SUCCESS, FILETIME, WIN32_ERROR,
    };
    use windows::Win32::System::Registry::{
        HKEY, HKEY_LOCAL_MACHINE, KEY_ENUMERATE_SUB_KEYS, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_BINARY, REG_DWORD,
        REG_SAM_FLAGS, REG_VALUE_TYPE, RegCloseKey, RegDeleteValueW, RegEnumKeyExW, RegOpenKeyExW,
        RegQueryInfoKeyW, RegQueryValueExW, RegSetValueExW,
    };
    use windows::core::{HSTRING, PWSTR};

    const ENUM_USB: &str = r"SYSTEM\CurrentControlSet\Enum\USB";

    /// The PC's registry.
    pub struct WinRegistry;

    /// An open key, closed when dropped.
    struct Key(HKEY);

    impl Drop for Key {
        fn drop(&mut self) {
            // SAFETY: opened by `open`, closed once.
            let _ = unsafe { RegCloseKey(self.0) };
        }
    }

    fn error(rc: WIN32_ERROR) -> RegError {
        if rc == ERROR_ACCESS_DENIED {
            RegError::Denied
        } else {
            RegError::Failed(format!("Windows error {}", rc.0))
        }
    }

    /// `Ok(None)` when the key is missing.
    fn open(path: &str, access: REG_SAM_FLAGS) -> Result<Option<Key>, RegError> {
        let mut key = HKEY::default();
        let path = HSTRING::from(format!(r"{ENUM_USB}\{path}"));
        // SAFETY: `key` receives the opened key, closed by `Key`.
        let rc = unsafe { RegOpenKeyExW(HKEY_LOCAL_MACHINE, &path, None, access, &mut key) };
        match rc {
            ERROR_SUCCESS => Ok(Some(Key(key))),
            ERROR_FILE_NOT_FOUND => Ok(None),
            rc => Err(error(rc)),
        }
    }

    /// When a value of `params` was last written (a FILETIME as one number).
    pub fn written(params: &str) -> Option<u64> {
        let key = open(params, KEY_QUERY_VALUE).ok()??;
        let mut at = FILETIME::default();
        // SAFETY: an open key; only the time is asked for, into a local.
        let rc = unsafe {
            RegQueryInfoKeyW(key.0, None, None, None, None, None, None, None, None, None, None, Some(&mut at))
        };
        (rc == ERROR_SUCCESS).then(|| u64::from(at.dwHighDateTime) << 32 | u64::from(at.dwLowDateTime))
    }

    fn open_to_write(params: &str) -> Result<Key, RegError> {
        open(params, KEY_QUERY_VALUE | KEY_SET_VALUE)?
            .ok_or_else(|| RegError::Failed(format!("{params} is gone")))
    }

    impl Registry for WinRegistry {
        fn instances(&self, device: &str) -> Result<Vec<String>, RegError> {
            let Some(key) = open(device, KEY_ENUMERATE_SUB_KEYS)? else {
                return Ok(Vec::new());
            };
            let mut out = Vec::new();
            let mut buf = [0u16; 256];
            for index in 0..1024u32 {
                let mut len = buf.len() as u32;
                // SAFETY: `buf` holds `len` characters.
                let rc = unsafe {
                    RegEnumKeyExW(key.0, index, Some(PWSTR(buf.as_mut_ptr())), &mut len, None, None, None, None)
                };
                if rc == ERROR_MORE_DATA {
                    continue;
                }
                if rc != ERROR_SUCCESS {
                    break;
                }
                out.push(String::from_utf16_lossy(&buf[..len as usize]));
            }
            Ok(out)
        }

        fn value(&self, params: &str, name: &str) -> Result<Option<RegValue>, RegError> {
            let Some(key) = open(params, KEY_QUERY_VALUE)? else {
                return Ok(None);
            };
            let name = HSTRING::from(name);
            let mut kind = REG_VALUE_TYPE::default();
            let mut len = 0u32;
            // SAFETY: asking for the size only.
            let rc = unsafe { RegQueryValueExW(key.0, &name, None, Some(&mut kind), None, Some(&mut len)) };
            if rc == ERROR_FILE_NOT_FOUND {
                return Ok(None);
            }
            if rc != ERROR_SUCCESS && rc != ERROR_MORE_DATA {
                return Err(error(rc));
            }
            let mut buf = vec![0u8; len as usize];
            // SAFETY: the buffer holds `len` bytes.
            let rc = unsafe {
                RegQueryValueExW(key.0, &name, None, Some(&mut kind), Some(buf.as_mut_ptr()), Some(&mut len))
            };
            if rc == ERROR_FILE_NOT_FOUND {
                return Ok(None);
            }
            if rc != ERROR_SUCCESS {
                return Err(error(rc));
            }
            buf.truncate(len as usize);
            Ok(Some(match kind {
                REG_DWORD if buf.len() >= 4 => RegValue::Dword(u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]])),
                REG_BINARY => RegValue::Binary(buf),
                _ => RegValue::Other,
            }))
        }

        fn set_zero(&mut self, params: &str, name: &str) -> Result<(), RegError> {
            let key = open_to_write(params)?;
            // SAFETY: an open key; the bytes outlive the call.
            let rc = unsafe { RegSetValueExW(key.0, &HSTRING::from(name), None, REG_DWORD, Some(&0u32.to_le_bytes())) };
            if rc == ERROR_SUCCESS { Ok(()) } else { Err(error(rc)) }
        }

        fn delete(&mut self, params: &str, name: &str) -> Result<(), RegError> {
            let key = open_to_write(params)?;
            // SAFETY: an open key.
            let rc = unsafe { RegDeleteValueW(key.0, &HSTRING::from(name)) };
            match rc {
                ERROR_SUCCESS | ERROR_FILE_NOT_FOUND => Ok(()),
                rc => Err(error(rc)),
            }
        }
    }

    /// Runs `candela.exe --usb-power-saving-off VID:PID` with administrator rights
    /// (Windows asks first) and waits for it.
    pub fn elevate((vid, pid): (u16, u16)) -> Result<(), OffError> {
        use crate::winctl::{Elevated, run_elevated};
        let exe = std::env::current_exe().map_err(|e| OffError::Failed(e.to_string()))?;
        match run_elevated(&exe, &format!("{} {vid:04x}:{pid:04x}", super::HELPER_ARG)) {
            Ok(0) => Ok(()),
            Ok(code) => Err(OffError::Failed(format!("the change with administrator rights failed (exit code {code})"))),
            Err(Elevated::Declined) => Err(OffError::Declined),
            Err(Elevated::Failed(e)) => Err(OffError::Failed(e)),
        }
    }
}

#[cfg(test)]
pub mod fake {
    //! A registry in memory, for tests.

    use super::{RegError, RegValue, Registry};
    use std::collections::BTreeMap;
    use std::sync::{Arc, Mutex};

    #[derive(Default)]
    pub struct Keys {
        /// Instance names by device key.
        pub instances: BTreeMap<String, Vec<String>>,
        /// Values by (`Device Parameters` key, name).
        pub values: BTreeMap<(String, String), RegValue>,
        /// Writes are refused, as without administrator rights.
        pub read_only: bool,
        /// Every write, in order: `set path name` or `delete path name`.
        pub writes: Vec<String>,
        /// How often instances were listed.
        pub reads: usize,
    }

    /// A handle on shared keys, so a test can look at them after a change.
    #[derive(Clone, Default)]
    pub struct FakeRegistry(pub Arc<Mutex<Keys>>);

    impl FakeRegistry {
        /// Adds an instance of `device` with `values` in its `Device Parameters`.
        pub fn instance(&self, device: &str, instance: &str, values: &[(&str, RegValue)]) {
            let mut k = self.0.lock().unwrap();
            k.instances.entry(device.into()).or_default().push(instance.into());
            let params = format!(r"{device}\{instance}\Device Parameters");
            for (name, v) in values {
                k.values.insert((params.clone(), (*name).into()), v.clone());
            }
        }

        pub fn get(&self, params: &str, name: &str) -> Option<RegValue> {
            self.0.lock().unwrap().values.get(&(params.into(), name.into())).cloned()
        }
    }

    impl Registry for FakeRegistry {
        fn instances(&self, device: &str) -> Result<Vec<String>, RegError> {
            let mut k = self.0.lock().unwrap();
            k.reads += 1;
            Ok(k.instances.get(device).cloned().unwrap_or_default())
        }
        fn value(&self, params: &str, name: &str) -> Result<Option<RegValue>, RegError> {
            Ok(self.get(params, name))
        }
        fn set_zero(&mut self, params: &str, name: &str) -> Result<(), RegError> {
            let mut k = self.0.lock().unwrap();
            if k.read_only {
                return Err(RegError::Denied);
            }
            k.writes.push(format!("set {params} {name}"));
            k.values.insert((params.into(), name.into()), RegValue::Dword(0));
            Ok(())
        }
        fn delete(&mut self, params: &str, name: &str) -> Result<(), RegError> {
            let mut k = self.0.lock().unwrap();
            if k.read_only {
                return Err(RegError::Denied);
            }
            k.writes.push(format!("delete {params} {name}"));
            k.values.remove(&(params.to_string(), name.to_string()));
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::FakeRegistry;
    use super::*;
    use candela_core::DeviceKind;

    const NODE: (u16, u16) = (0x1b1c, 0x0c0b);
    const NODE_KEY: &str = "VID_1B1C&PID_0C0B";

    fn info(id: &str, driver: &str) -> DeviceInfo {
        DeviceInfo {
            id: id.into(),
            name: "Lighting Node Pro".into(),
            vendor: "Corsair".into(),
            kind: DeviceKind::Controller,
            driver: driver.into(),
            location: String::new(),
            serial: None,
            firmware: None,
            product: None,
        }
    }

    #[test]
    fn a_value_is_on_above_zero_or_with_any_byte_set() {
        assert!(RegValue::Dword(1).is_on());
        assert!(!RegValue::Dword(0).is_on());
        assert!(RegValue::Binary(vec![0, 0, 1, 0]).is_on());
        assert!(!RegValue::Binary(vec![0, 0, 0, 0]).is_on());
        assert!(!RegValue::Binary(vec![]).is_on());
        assert!(!RegValue::Other.is_on());
    }

    #[test]
    fn dwords_are_set_to_zero_binaries_replaced_and_the_rest_left() {
        assert_eq!(RegValue::Dword(1).fix(), Some(Fix::SetZero));
        assert_eq!(RegValue::Dword(0).fix(), None);
        assert_eq!(RegValue::Binary(vec![1, 0, 0, 0]).fix(), Some(Fix::Replace));
        assert_eq!(RegValue::Binary(vec![0, 0, 0, 0]).fix(), Some(Fix::Replace));
        assert_eq!(RegValue::Other.fix(), None);
    }

    #[test]
    fn only_the_hubs_of_the_hubs_driver_count() {
        assert_eq!(hub_of(&info("corsair_lighting_node:1b1c:0c0b:ABC", DRIVER)), Some(NODE));
        assert_eq!(hub_of(&info("corsair_lighting_node:1b1c:0c10:usb-1-2", DRIVER)), Some((0x1b1c, 0x0c10)));
        // The same two built into a case.
        assert_eq!(hub_of(&info("corsair_lighting_node:1b1c:1d00:ABC", DRIVER)), Some((0x1b1c, 0x1d00)));
        assert_eq!(hub_of(&info("corsair_lighting_node:1b1c:1d04:ABC", DRIVER)), Some((0x1b1c, 0x1d04)));
        // The Lighting Node Core and the LS100: not on Corsair's list.
        assert_eq!(hub_of(&info("corsair_lighting_node:1b1c:0c1a:ABC", DRIVER)), None);
        assert_eq!(hub_of(&info("corsair_lighting_node:1b1c:0c1e:ABC", DRIVER)), None);
        assert_eq!(hub_of(&info("other:1b1c:0c0b:ABC", "other")), None);
        assert_eq!(hub_of(&info("corsair_lighting_node:zz", DRIVER)), None);
        assert_eq!(parse_hub("1b1c:0c0b"), Some(NODE));
        assert_eq!(parse_hub("1B1C:0C10"), Some((0x1b1c, 0x0c10)));
        assert_eq!(parse_hub("1b1c:0c1a"), None);
        assert_eq!(parse_hub("nonsense"), None);
        assert_eq!(device_key(NODE), NODE_KEY);
    }

    #[test]
    fn a_devices_values_are_described_for_the_log_and_nothing_is_written() {
        let path = r"\\?\HID#VID_1B1C&PID_0C1C&MI_00&Col01#7&1a2b&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";
        let keys = keys_of_path(path);
        assert_eq!(keys, ["VID_1B1C&PID_0C1C", "VID_1B1C&PID_0C1C&MI_00"]);
        assert_eq!(keys_of_path(r"\\?\hid#vid_1b1c&pid_0c0b#7&1#{4d}"), [NODE_KEY]);
        assert!(keys_of_path("/dev/hidraw3").is_empty());
        let reg = FakeRegistry::default();
        reg.instance(
            &keys[1],
            "SERIAL",
            &[("SelectiveSuspendEnabled", RegValue::Binary(vec![1, 0])), ("AllowIdleIrpInD3", RegValue::Dword(1))],
        );
        reg.instance(&keys[1], "B", &[]);
        assert_eq!(
            describe(&reg, &keys[1]),
            "VID_1B1C&PID_0C1C&MI_00: SelectiveSuspendEnabled = [01, 00], AllowIdleIrpInD3 = 1; no values"
        );
        assert_eq!(describe(&reg, &keys[0]), "VID_1B1C&PID_0C1C: no instance");
        assert!(reg.0.lock().unwrap().writes.is_empty());
    }

    #[test]
    fn a_hung_hubs_hub_and_port_are_described() {
        let reg = FakeRegistry::default();
        reg.instance("VID_05E3&PID_0608", r"5&1A&0&4", &[("SelectiveSuspendEnabled", RegValue::Dword(1))]);
        assert_eq!(
            describe_place(&reg, Some(r"USB\VID_05E3&PID_0608\5&1A&0&4"), Some(3)),
            r"on port 3 of USB\VID_05E3&PID_0608\5&1A&0&4; that hub: SelectiveSuspendEnabled = 1"
        );
        assert_eq!(
            describe_place(&reg, Some(r"USB\ROOT_HUB30\4&1&0&0"), None),
            r"on an unknown port of USB\ROOT_HUB30\4&1&0&0; that hub: no values"
        );
        assert_eq!(describe_place(&reg, None, Some(2)), "on port 2 of an unknown hub");
        assert_eq!(split_id(r"HID\VID_1B1C&PID_0C0B\9&1"), None);
        assert_eq!(split_id(r"USB\VID_1B1C&PID_0C0B\a\b"), None);
        assert_eq!(split_id("USB"), None);
    }

    #[test]
    fn a_hung_hubs_message_speaks_of_power_saving_only_when_it_may_matter() {
        let minute = 60 * 10_000_000;
        assert_eq!(saving(true, None, None), Saving::On);
        assert_eq!(saving(true, Some(1), Some(100 * minute)), Saving::On);
        assert_eq!(saving(false, None, None), Saving::Off);
        assert_eq!(saving(false, Some(5 * minute), Some(100 * minute)), Saving::Off, "applied when it started");
        assert_eq!(saving(false, Some(100 * minute + 5), Some(100 * minute)), Saving::Off, "Windows' own, at its start");
        assert_eq!(saving(false, Some(110 * minute), Some(100 * minute)), Saving::NotApplied);
        assert_eq!(saving_text(Saving::Off), "");
        assert!(saving_text(Saving::On).contains("turn it off"));
        assert!(!saving_text(Saving::NotApplied).contains("turn it off"));
        #[cfg(not(windows))]
        assert_eq!(hint(&info("corsair_lighting_node:1b1c:0c0b:ABC", DRIVER)), "");
    }

    #[test]
    fn on_when_any_value_of_any_instance_is_on() {
        let reg = FakeRegistry::default();
        assert!(!is_on(&reg, NODE).unwrap(), "no instance");
        reg.instance(NODE_KEY, "A", &[("SelectiveSuspendEnabled", RegValue::Dword(0))]);
        assert!(!is_on(&reg, NODE).unwrap());
        reg.instance(NODE_KEY, "B", &[("AllowIdleIrpInD3", RegValue::Binary(vec![0, 1]))]);
        assert!(is_on(&reg, NODE).unwrap());
        // Another hub's values don't count.
        let other = FakeRegistry::default();
        other.instance("VID_1B1C&PID_0C10", "A", &[("SelectiveSuspendEnabled", RegValue::Dword(1))]);
        assert!(!is_on(&other, NODE).unwrap());
    }

    #[test]
    fn turning_off_writes_what_corsair_writes_in_every_instance() {
        let mut reg = FakeRegistry::default();
        reg.instance(
            NODE_KEY,
            "A",
            &[
                ("DeviceSelectiveSuspended", RegValue::Dword(1)),
                ("EnhancedPowerManagementEnabled", RegValue::Dword(0)),
                ("SelectiveSuspendEnabled", RegValue::Binary(vec![1, 0, 0, 0])),
                ("Unrelated", RegValue::Dword(1)),
            ],
        );
        reg.instance(NODE_KEY, "B", &[("AllowIdleIrpInD3", RegValue::Dword(3))]);
        reg.instance("VID_1B1C&PID_0C10", "C", &[("AllowIdleIrpInD3", RegValue::Dword(1))]);
        assert_eq!(turn_off(&mut reg, NODE).unwrap(), 3);
        let a = r"VID_1B1C&PID_0C0B\A\Device Parameters";
        let b = r"VID_1B1C&PID_0C0B\B\Device Parameters";
        assert_eq!(
            reg.0.lock().unwrap().writes,
            [
                format!("set {a} DeviceSelectiveSuspended"),
                format!("delete {a} SelectiveSuspendEnabled"),
                format!("set {a} SelectiveSuspendEnabled"),
                format!("set {b} AllowIdleIrpInD3"),
            ]
        );
        assert_eq!(reg.get(a, "SelectiveSuspendEnabled"), Some(RegValue::Dword(0)));
        // Missing values stay missing; other values and the other hub are untouched.
        assert_eq!(reg.get(a, "AllowIdleIrpInD3"), None);
        assert_eq!(reg.get(a, "Unrelated"), Some(RegValue::Dword(1)));
        assert_eq!(reg.get(r"VID_1B1C&PID_0C10\C\Device Parameters", "AllowIdleIrpInD3"), Some(RegValue::Dword(1)));
        assert!(!is_on(&reg, NODE).unwrap());
    }

    #[test]
    fn without_rights_the_helper_is_run_and_with_them_it_is_written_directly() {
        let reg = FakeRegistry::default();
        reg.instance(NODE_KEY, "A", &[("SelectiveSuspendEnabled", RegValue::Dword(1))]);
        reg.0.lock().unwrap().read_only = true;
        let asked = std::sync::Arc::new(Mutex::new(Vec::new()));
        let (asked2, reg2) = (asked.clone(), reg.clone());
        let power = UsbPower::with(
            Box::new(reg.clone()),
            false,
            Box::new(move |hub| {
                asked2.lock().unwrap().push(hub);
                // The helper, with the rights, writes.
                let mut r = reg2.clone();
                r.0.lock().unwrap().read_only = false;
                turn_off(&mut r, hub).map(drop).map_err(|e| OffError::Failed(format!("{e:?}")))
            }),
        );
        assert_eq!(power.turn_off(NODE), Ok(false));
        assert_eq!(*asked.lock().unwrap(), [NODE]);

        // Declined.
        let reg = FakeRegistry::default();
        reg.instance(NODE_KEY, "A", &[("SelectiveSuspendEnabled", RegValue::Dword(1))]);
        reg.0.lock().unwrap().read_only = true;
        let power = UsbPower::with(Box::new(reg.clone()), false, Box::new(|_| Err(OffError::Declined)));
        assert_eq!(power.turn_off(NODE), Err(OffError::Declined));

        // With the rights already, Windows refusing is an error, not a prompt.
        let power = UsbPower::with(Box::new(reg), true, Box::new(|_| panic!("no prompt with the rights")));
        assert!(matches!(power.turn_off(NODE), Err(OffError::Failed(_))));
    }
}
