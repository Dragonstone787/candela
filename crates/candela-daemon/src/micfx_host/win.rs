//! The Windows side of the plugin's host: the machine the jobs run on (the
//! registry under `HKLM`, the plugin's folder, Windows Audio, the check that the
//! plugin processes on a microphone or an output), the elevated helper's entry
//! point, and what the service does as the user (writing settings, reading what
//! the plugin reports, starting a job through Windows' permission prompt).

use super::ids::{Flow, MAX_SETTINGS_BYTES, STATUS_FORMAT, Slot, Status};
use super::plan::{self, Code, Ctx, Endpoint, Grant, Install, Machine, MixFormat, Value, Verified};
use super::{Job, Observed};
use crate::elevation::Elevated;
use sha2::{Digest, Sha256};
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_NO_MORE_ITEMS, ERROR_SERVICE_ALREADY_RUNNING,
    ERROR_SERVICE_NOT_ACTIVE, ERROR_SUCCESS, HANDLE, HLOCAL, LocalFree, WIN32_ERROR,
};
use windows::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_E_DEVICE_IN_USE, AUDCLNT_SHAREMODE_SHARED, ERole, IAudioClient,
    IAudioRenderClient, IMMDeviceEnumerator, MMDeviceEnumerator, PKEY_AudioEndpoint_Disable_SysFx, WAVEFORMATEX,
    eCommunications, eConsole, eMultimedia, eRender,
};
use windows::Win32::Security::Authorization::{
    ConvertStringSidToSidW, EXPLICIT_ACCESS_W, GRANT_ACCESS, GetSecurityInfo, NO_MULTIPLE_TRUSTEE, SE_REGISTRY_KEY,
    SetEntriesInAclW, SetSecurityInfo, TRUSTEE_IS_NAME, TRUSTEE_IS_SID, TRUSTEE_IS_UNKNOWN, TRUSTEE_W,
};
use windows::Win32::Security::{ACL, DACL_SECURITY_INFORMATION, NO_INHERITANCE, PSECURITY_DESCRIPTOR, PSID};
use windows::Win32::Storage::FileSystem::{MOVEFILE_DELAY_UNTIL_REBOOT, MoveFileExW};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, STGM_READ,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_LOCAL_MACHINE, KEY_ENUMERATE_SUB_KEYS, KEY_WOW64_64KEY, REG_SAM_FLAGS,
    REG_OPTION_NON_VOLATILE, REG_VALUE_TYPE, RegCloseKey, RegCreateKeyExW, RegDeleteKeyExW, RegDeleteTreeW,
    RegDeleteValueW, RegEnumKeyExW, RegEnumValueW, RegOpenKeyExW, RegQueryInfoKeyW, RegQueryValueExW, RegSetValueExW,
};
use windows::Win32::System::Services::{
    CloseServiceHandle, ControlService, ENUM_SERVICE_STATUSW, EnumDependentServicesW, OpenSCManagerW, OpenServiceW,
    QueryServiceStatus, SC_HANDLE, SC_MANAGER_CONNECT, SERVICE_ACTIVE, SERVICE_CONTROL_STOP,
    SERVICE_ENUMERATE_DEPENDENTS, SERVICE_QUERY_STATUS, SERVICE_RUNNING, SERVICE_START, SERVICE_STATUS, SERVICE_STOP,
    SERVICE_STOPPED, StartServiceW,
};
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::System::Variant::VT_UI4;
use windows::Win32::UI::Shell::{FOLDERID_ProgramFiles, FOLDERID_Windows, KF_FLAG_DEFAULT, SHGetKnownFolderPath};
use windows::core::{HSTRING, PCWSTR, PWSTR};

/// The plugin as shipped next to `candela.exe`.
const SHIPPED: &str = "candela_apo.dll";
/// The largest registry value Candela reads.
const MAX_VALUE: usize = 1 << 20;
/// Access rights on a key, as `winnt.h` numbers them.
const READ_CONTROL: u32 = 0x0002_0000;
const WRITE_DAC: u32 = 0x0004_0000;
/// The rights the two grants give (section 4.8): query value, set value, notify.
const QUERY_VALUE: u32 = 0x0001;
const SET_VALUE: u32 = 0x0002;
const NOTIFY: u32 = 0x0010;
/// Windows Audio's service name; Audio Endpoint Builder is never stopped.
const AUDIO_SERVICE: &str = "Audiosrv";
const ENDPOINT_BUILDER: &str = "AudioEndpointBuilder";
/// The longest Windows Audio and its dependents may take to stop, in all, and
/// each to start before it is asked again (section 7.6).
const STOP_WITHIN: Duration = Duration::from_secs(30);
const START_WITHIN: Duration = Duration::from_secs(5);
/// How long the check waits for the plugin's report (section 7.5).
const VERIFY_WITHIN: Duration = Duration::from_secs(3);
/// The check's stream buffer: 100 ms, in 100-nanosecond units.
const VERIFY_BUFFER: i64 = 1_000_000;
/// A wave format's tag for the extensible layout, which carries the channel mask.
const EXTENSIBLE: u16 = 0xfffe;

fn message(e: WIN32_ERROR) -> String {
    e.to_hresult().message()
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

/// When Windows started, in milliseconds since 1970.
fn boot_ms() -> u64 {
    // SAFETY: a parameterless query.
    now_ms().saturating_sub(unsafe { GetTickCount64() })
}

/// An open registry key, closed on drop.
struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: a key this process opened.
        unsafe {
            let _ = RegCloseKey(self.0);
        }
    }
}

/// Opens `HKLM\path` (the 64-bit view) with `access`; `Ok(None)` when it isn't
/// there.
fn open(path: &str, access: u32) -> Result<Option<Key>, WIN32_ERROR> {
    let mut key = HKEY::default();
    // SAFETY: the out pointer is valid; the key is closed by `Key`.
    let err = unsafe {
        RegOpenKeyExW(HKEY_LOCAL_MACHINE, &HSTRING::from(path), None, REG_SAM_FLAGS(access) | KEY_WOW64_64KEY, &mut key)
    };
    match err {
        ERROR_SUCCESS => Ok(Some(Key(key))),
        ERROR_FILE_NOT_FOUND => Ok(None),
        e => Err(e),
    }
}

fn open_or(path: &str, access: u32) -> Result<Option<Key>, String> {
    open(path, access).map_err(|e| format!(r"HKLM\{path}: {}", message(e)))
}

/// Value `name` of `key` (`""`: the default value).
fn query(key: &Key, name: &str) -> Result<Option<Value>, String> {
    let wide = HSTRING::from(name);
    let mut size = 0u32;
    let mut kind = REG_VALUE_TYPE::default();
    for _ in 0..4 {
        // SAFETY: the type and size pointers are valid; no data is read.
        let err = unsafe { RegQueryValueExW(key.0, &wide, None, Some(&mut kind), None, Some(&mut size)) };
        match err {
            ERROR_SUCCESS => {}
            ERROR_FILE_NOT_FOUND => return Ok(None),
            e => return Err(message(e)),
        }
        if size as usize > MAX_VALUE {
            return Err(format!("{name} is too big"));
        }
        let mut data = vec![0u8; size as usize];
        let mut got = size;
        // SAFETY: `data` holds `got` bytes.
        let err = unsafe { RegQueryValueExW(key.0, &wide, None, Some(&mut kind), Some(data.as_mut_ptr()), Some(&mut got)) };
        match err {
            ERROR_SUCCESS => {
                data.truncate(got as usize);
                return Ok(Some(Value { kind: kind.0, data }));
            }
            // It grew between the two calls: again.
            ERROR_MORE_DATA => size = got,
            ERROR_FILE_NOT_FOUND => return Ok(None),
            e => return Err(message(e)),
        }
    }
    Err(format!("{name} keeps changing"))
}

/// Every value of `key`.
fn all_values(key: &Key) -> Result<Vec<(String, Value)>, String> {
    let (mut count, mut max_name, mut max_data) = (0u32, 0u32, 0u32);
    // SAFETY: the out pointers are valid.
    let err = unsafe {
        RegQueryInfoKeyW(
            key.0,
            None,
            None,
            None,
            None,
            None,
            None,
            Some(&mut count),
            Some(&mut max_name),
            Some(&mut max_data),
            None,
            None,
        )
    };
    if err != ERROR_SUCCESS {
        return Err(message(err));
    }
    if max_data as usize > MAX_VALUE {
        return Err("a value is too big".into());
    }
    let mut out = Vec::new();
    for index in 0..count {
        let mut name = vec![0u16; max_name as usize + 1];
        let mut name_len = u32::try_from(name.len()).unwrap_or(u32::MAX);
        let mut data = vec![0u8; max_data as usize];
        let mut data_len = max_data;
        let mut kind = 0u32;
        // SAFETY: the buffers hold the lengths given.
        let err = unsafe {
            RegEnumValueW(
                key.0,
                index,
                Some(PWSTR(name.as_mut_ptr())),
                &mut name_len,
                None,
                Some(&mut kind),
                Some(data.as_mut_ptr()),
                Some(&mut data_len),
            )
        };
        match err {
            ERROR_SUCCESS => {
                name.truncate(name_len as usize);
                data.truncate(data_len as usize);
                out.push((String::from_utf16_lossy(&name), Value { kind, data }));
            }
            ERROR_NO_MORE_ITEMS => break,
            e => return Err(message(e)),
        }
    }
    Ok(out)
}

/// The names of `key`'s subkeys.
fn all_subkeys(key: &Key) -> Result<Vec<String>, String> {
    let (mut count, mut max_name) = (0u32, 0u32);
    // SAFETY: the out pointers are valid.
    let err = unsafe {
        RegQueryInfoKeyW(key.0, None, None, None, Some(&mut count), Some(&mut max_name), None, None, None, None, None, None)
    };
    if err != ERROR_SUCCESS {
        return Err(message(err));
    }
    let mut out = Vec::new();
    for index in 0..count {
        let mut name = vec![0u16; max_name as usize + 1];
        let mut len = u32::try_from(name.len()).unwrap_or(u32::MAX);
        // SAFETY: the buffer holds `len` characters.
        let err = unsafe { RegEnumKeyExW(key.0, index, Some(PWSTR(name.as_mut_ptr())), &mut len, None, None, None, None) };
        match err {
            ERROR_SUCCESS => {
                name.truncate(len as usize);
                out.push(String::from_utf16_lossy(&name));
            }
            ERROR_NO_MORE_ITEMS => break,
            e => return Err(message(e)),
        }
    }
    Ok(out)
}

fn set(key: &Key, name: &str, value: &Value) -> Result<(), String> {
    // SAFETY: the data outlives the call.
    let err = unsafe { RegSetValueExW(key.0, &HSTRING::from(name), None, REG_VALUE_TYPE(value.kind), Some(&value.data)) };
    if err == ERROR_SUCCESS { Ok(()) } else { Err(message(err)) }
}

/// A security identifier Windows allocated, freed on drop.
struct LocalSid(PSID);

impl LocalSid {
    fn parse(text: &str) -> Result<LocalSid, String> {
        let mut sid = PSID::default();
        // SAFETY: Windows allocates the identifier, freed by `LocalSid`.
        unsafe { ConvertStringSidToSidW(&HSTRING::from(text), &mut sid) }.map_err(|e| e.message())?;
        Ok(LocalSid(sid))
    }
}

impl Drop for LocalSid {
    fn drop(&mut self) {
        // SAFETY: allocated by ConvertStringSidToSidW.
        unsafe {
            let _ = LocalFree(Some(HLOCAL(self.0.0)));
        }
    }
}

/// Who a grant is for.
enum Who {
    Sid(&'static str),
    Name(&'static str),
}

/// Adds `entries` (each: who, which rights) to the access list of `key`, for that
/// key only (not inherited by keys below it); the rest of its list stays.
fn add_to_access_list(key: &Key, entries: &[(Who, u32)]) -> Result<(), String> {
    let mut sids = Vec::new();
    let mut names = Vec::new();
    for (who, _) in entries {
        match who {
            Who::Sid(text) => sids.push(LocalSid::parse(text)?),
            Who::Name(name) => names.push(HSTRING::from(*name)),
        }
    }
    let (mut sid_at, mut name_at) = (0, 0);
    let mut explicit = Vec::new();
    for (who, rights) in entries {
        let trustee = match who {
            Who::Sid(_) => {
                let sid = &sids[sid_at];
                sid_at += 1;
                TRUSTEE_W {
                    pMultipleTrustee: std::ptr::null_mut(),
                    MultipleTrusteeOperation: NO_MULTIPLE_TRUSTEE,
                    TrusteeForm: TRUSTEE_IS_SID,
                    TrusteeType: TRUSTEE_IS_UNKNOWN,
                    ptstrName: PWSTR(sid.0.0.cast()),
                }
            }
            Who::Name(_) => {
                let name = &names[name_at];
                name_at += 1;
                TRUSTEE_W {
                    pMultipleTrustee: std::ptr::null_mut(),
                    MultipleTrusteeOperation: NO_MULTIPLE_TRUSTEE,
                    TrusteeForm: TRUSTEE_IS_NAME,
                    TrusteeType: TRUSTEE_IS_UNKNOWN,
                    ptstrName: PWSTR(name.as_ptr().cast_mut()),
                }
            }
        };
        explicit.push(EXPLICIT_ACCESS_W {
            grfAccessPermissions: *rights,
            grfAccessMode: GRANT_ACCESS,
            grfInheritance: NO_INHERITANCE,
            Trustee: trustee,
        });
    }
    // SAFETY: the old list belongs to `descriptor`, freed after the new list is
    // made; the new list is freed after it is set; the identifiers and names live
    // until then.
    unsafe {
        let handle = HANDLE(key.0.0);
        let mut old: *mut ACL = std::ptr::null_mut();
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        let err = GetSecurityInfo(
            handle,
            SE_REGISTRY_KEY,
            DACL_SECURITY_INFORMATION,
            None,
            None,
            Some(&mut old),
            None,
            Some(&mut descriptor),
        );
        if err != ERROR_SUCCESS {
            return Err(message(err));
        }
        let mut new: *mut ACL = std::ptr::null_mut();
        let made = SetEntriesInAclW(Some(&explicit), Some(old.cast_const()), &mut new);
        let _ = LocalFree(Some(HLOCAL(descriptor.0)));
        if made != ERROR_SUCCESS {
            return Err(message(made));
        }
        let set = SetSecurityInfo(handle, SE_REGISTRY_KEY, DACL_SECURITY_INFORMATION, None, None, Some(new.cast_const()), None);
        let _ = LocalFree(Some(HLOCAL(new.cast())));
        if set == ERROR_SUCCESS { Ok(()) } else { Err(message(set)) }
    }
}

/// Gives `key` one of the two grants of section 4.8, and nothing else.
fn give(key: &Key, grant: Grant) -> Result<(), String> {
    match grant {
        // The interactive users.
        Grant::SettingsForUsers => add_to_access_list(key, &[(Who::Sid("S-1-5-4"), QUERY_VALUE | SET_VALUE | NOTIFY)]),
        // Windows Audio's service identifier and, in case the engine's token
        // doesn't hold it (open question 6), LOCAL SERVICE.
        Grant::StatusForAudio => {
            let both = [(Who::Name(r"NT SERVICE\Audiosrv"), SET_VALUE), (Who::Sid("S-1-5-19"), SET_VALUE)];
            add_to_access_list(key, &both).or_else(|_| add_to_access_list(key, &[(Who::Sid("S-1-5-19"), SET_VALUE)]))
        }
    }
}

/// A service manager or service handle, closed on drop.
struct Service(SC_HANDLE);

impl Drop for Service {
    fn drop(&mut self) {
        // SAFETY: a handle this process opened.
        unsafe {
            let _ = CloseServiceHandle(self.0);
        }
    }
}

fn open_service(scm: &Service, name: &str, access: u32) -> Result<Service, String> {
    // SAFETY: a valid manager handle; the handle is closed by `Service`.
    unsafe { OpenServiceW(scm.0, &HSTRING::from(name), access) }.map(Service).map_err(|e| format!("{name}: {}", e.message()))
}

fn service_state(service: &Service) -> Option<u32> {
    let mut status = SERVICE_STATUS::default();
    // SAFETY: a valid handle and a plain struct.
    unsafe { QueryServiceStatus(service.0, &mut status) }.ok().map(|()| status.dwCurrentState.0)
}

/// The running services that depend on `service`, in the order to stop them.
fn dependents(service: &Service) -> Result<Vec<String>, String> {
    let (mut needed, mut count) = (0u32, 0u32);
    // SAFETY: a size query first, then a buffer of that size (8-byte aligned).
    unsafe {
        if EnumDependentServicesW(service.0, SERVICE_ACTIVE, None, 0, &mut needed, &mut count).is_ok() {
            return Ok(Vec::new());
        }
        let mut buf = vec![0u64; (needed as usize).div_ceil(8)];
        let size = u32::try_from(buf.len() * 8).unwrap_or(u32::MAX);
        let list = buf.as_mut_ptr().cast::<ENUM_SERVICE_STATUSW>();
        EnumDependentServicesW(service.0, SERVICE_ACTIVE, Some(list), size, &mut needed, &mut count)
            .map_err(|e| e.message())?;
        Ok((0..count as usize).filter_map(|i| (*list.add(i)).lpServiceName.to_string().ok()).collect())
    }
}

/// Stops service `name` and waits (until `deadline`) for it to stop.
fn stop_service(scm: &Service, name: &str, deadline: Instant) -> Result<(), String> {
    let service = open_service(scm, name, SERVICE_STOP | SERVICE_QUERY_STATUS)?;
    let mut status = SERVICE_STATUS::default();
    // SAFETY: a valid handle and a plain struct.
    if let Err(e) = unsafe { ControlService(service.0, SERVICE_CONTROL_STOP, &mut status) }
        && e.code() != ERROR_SERVICE_NOT_ACTIVE.to_hresult()
    {
        return Err(format!("{name}: {}", e.message()));
    }
    while service_state(&service) != Some(SERVICE_STOPPED.0) {
        if Instant::now() >= deadline {
            return Err(format!("{name} didn't stop in time"));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

/// Starts service `name` and waits for it to run; asked again when it hasn't
/// come up after 5 seconds (section 7.6).
fn start_service(scm: &Service, name: &str) -> Result<(), String> {
    let service = open_service(scm, name, SERVICE_START | SERVICE_QUERY_STATUS)?;
    for _ in 0..2 {
        // SAFETY: a valid handle; no arguments.
        if let Err(e) = unsafe { StartServiceW(service.0, None) }
            && e.code() != ERROR_SERVICE_ALREADY_RUNNING.to_hresult()
        {
            return Err(format!("{name}: {}", e.message()));
        }
        let until = Instant::now() + START_WITHIN;
        while Instant::now() < until {
            if service_state(&service) == Some(SERVICE_RUNNING.0) {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    Err(format!("{name} didn't start"))
}

/// Restarts Windows Audio: the services that depend on it stopped first, then it,
/// then all started again in reverse order. Never Audio Endpoint Builder, and
/// Windows Audio is always started again, whatever failed before.
fn restart_audio() -> Result<(), String> {
    // SAFETY: the handle is closed by `Service`.
    let scm = Service(unsafe { OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_CONNECT) }.map_err(|e| e.message())?);
    let audio = open_service(&scm, AUDIO_SERVICE, SERVICE_ENUMERATE_DEPENDENTS | SERVICE_QUERY_STATUS)?;
    let names: Vec<String> = dependents(&audio)?
        .into_iter()
        .filter(|n| !n.eq_ignore_ascii_case(ENDPOINT_BUILDER) && !n.eq_ignore_ascii_case(AUDIO_SERVICE))
        .collect();
    let deadline = Instant::now() + STOP_WITHIN;
    let mut stopped = Vec::new();
    let mut problem = None;
    for name in &names {
        match stop_service(&scm, name, deadline) {
            Ok(()) => stopped.push(name.as_str()),
            Err(e) => {
                problem = Some(e);
                break;
            }
        }
    }
    if problem.is_none()
        && let Err(e) = stop_service(&scm, AUDIO_SERVICE, deadline)
    {
        problem = Some(e);
    }
    let mut started = start_service(&scm, AUDIO_SERVICE);
    for name in stopped.iter().rev() {
        started = started.and(start_service(&scm, name));
    }
    match problem {
        Some(e) => Err(e),
        None => started,
    }
}

/// COM for this thread while it lives. Uninitialised on drop only when this
/// initialised it (or added to the thread's count): a thread already in another
/// apartment keeps it.
pub(super) struct Com(bool);

impl Com {
    pub(super) fn init() -> Com {
        // SAFETY: paired with CoUninitialize in Drop when it worked.
        Com(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok())
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: paired with the CoInitializeEx above that worked.
            unsafe { CoUninitialize() }
        }
    }
}

pub(super) fn enumerator() -> Result<IMMDeviceEnumerator, String> {
    // SAFETY: a COM call (COM is initialised by the caller).
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).map_err(|e| e.message()) }
}

pub(super) fn device(id: &str) -> Result<windows::Win32::Media::Audio::IMMDevice, String> {
    // SAFETY: a COM call on a valid interface.
    unsafe { enumerator()?.GetDevice(&HSTRING::from(id)).map_err(|e| e.message()) }
}

/// The endpoint's "Audio enhancements" switch (EP,5) through its property
/// store (section 10.4 of the capture description, 3.5 of the render one): 1
/// means off; `None` when it has no value (on). Read, never written.
fn effects_switch(id: &str) -> Option<u32> {
    let device = device(id).ok()?;
    // SAFETY: COM calls on valid interfaces; the value is read by its type, then
    // dropped (the windows crate clears it).
    unsafe {
        let store = device.OpenPropertyStore(STGM_READ).ok()?;
        let value = store.GetValue(&PKEY_AudioEndpoint_Disable_SysFx).ok()?;
        let inner = &value.Anonymous.Anonymous;
        (inner.vt == VT_UI4).then(|| inner.Anonymous.ulVal)
    }
}

/// An endpoint's mix format (the shared engine's), as `GetMixFormat` gives it:
/// its rate, channels and, in the extensible layout, its channel mask (0
/// without).
fn mix_format(id: &str) -> Option<MixFormat> {
    let device = device(id).ok()?;
    // SAFETY: COM calls on valid interfaces; the format is read by copying it
    // (the structure is packed), then freed.
    unsafe {
        let client: IAudioClient = device.Activate(CLSCTX_ALL, None).ok()?;
        let format = client.GetMixFormat().ok()?;
        let f: WAVEFORMATEX = std::ptr::read_unaligned(format);
        let (tag, size, rate, channels) = ({ f.wFormatTag }, { f.cbSize }, { f.nSamplesPerSec }, { f.nChannels });
        // The extensible layout: 2 bytes of samples, then the 4-byte mask.
        let mask = if tag == EXTENSIBLE && size >= 22 {
            std::ptr::read_unaligned(format.cast::<u8>().add(20).cast::<u32>())
        } else {
            0
        };
        CoTaskMemFree(Some(format.cast_const().cast()));
        Some(MixFormat { rate, channels: u32::from(channels), mask })
    }
}

/// The ids of the default outputs for each of Windows' three roles (console,
/// multimedia, communications), as far as there are any.
fn default_outputs() -> Vec<String> {
    let Ok(enumerator) = enumerator() else {
        return Vec::new();
    };
    let id_of = |role: ERole| {
        // SAFETY: COM calls on a valid interface; the id is copied, then freed.
        unsafe {
            let id = enumerator.GetDefaultAudioEndpoint(eRender, role).ok()?.GetId().ok()?;
            let text = id.to_string().ok();
            CoTaskMemFree(Some(id.0.cast_const().cast()));
            text
        }
    };
    [eConsole, eMultimedia, eCommunications].into_iter().filter_map(id_of).collect()
}

/// Why a check stream didn't run.
enum Unopened {
    /// The device, or its audio client, isn't there (yet): Windows Audio may
    /// need a moment after its restart.
    NotYet,
    /// Another app holds the device for itself.
    InUse,
    /// Windows refused the stream (`Initialize` or `Start` failed): on an
    /// output, the plugin may break it for every app (render section 7.5).
    Refused,
}

/// A shared-mode stream at the mix format with a 100 ms buffer, as an app opens
/// one (section 7.5 of both descriptions), stopped on drop. A microphone's sound
/// is never read; an output plays silence (render section 7.5), which is
/// inaudible and lights no in-use indicator.
struct Check {
    client: IAudioClient,
    /// An output's: where the silence goes.
    render: Option<IAudioRenderClient>,
    /// The buffer's size in frames.
    frames: u32,
}

impl Check {
    fn open(e: &Endpoint) -> Result<Check, Unopened> {
        let device = device(e.id()).map_err(|_| Unopened::NotYet)?;
        let refused = |err: windows::core::Error| {
            if err.code() == AUDCLNT_E_DEVICE_IN_USE { Unopened::InUse } else { Unopened::Refused }
        };
        // SAFETY: COM calls on valid interfaces; the format is freed after use.
        unsafe {
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None).map_err(|_| Unopened::NotYet)?;
            let format = client.GetMixFormat().map_err(|_| Unopened::NotYet)?;
            let init = client.Initialize(AUDCLNT_SHAREMODE_SHARED, 0, VERIFY_BUFFER, 0, format, None);
            CoTaskMemFree(Some(format.cast_const().cast()));
            init.map_err(refused)?;
            let render = match e.flow() {
                Flow::Capture => None,
                Flow::Render => Some(client.GetService::<IAudioRenderClient>().map_err(refused)?),
            };
            let frames = client.GetBufferSize().map_err(refused)?;
            let check = Check { client, render, frames };
            // An output's buffer is full of silence before it starts.
            check.fill().map_err(refused)?;
            check.client.Start().map_err(refused)?;
            Ok(check)
        }
    }

    /// Fills what the engine has taken from an output's buffer with silence.
    fn fill(&self) -> windows::core::Result<()> {
        let Some(render) = &self.render else {
            return Ok(());
        };
        // SAFETY: COM calls on valid interfaces; the buffer is only marked
        // silent, never written.
        unsafe {
            let free = self.frames.saturating_sub(self.client.GetCurrentPadding()?);
            if free == 0 {
                return Ok(());
            }
            render.GetBuffer(free)?;
            render.ReleaseBuffer(free, AUDCLNT_BUFFERFLAGS_SILENT.0 as u32)
        }
    }
}

impl Drop for Check {
    fn drop(&mut self) {
        // SAFETY: a COM call on a valid interface.
        unsafe {
            let _ = self.client.Stop();
        }
    }
}

/// The plugin's report for the endpoint with GUID `guid`, as the `Status` key of
/// its kind (`flow`) holds it.
fn read_status(flow: Flow, guid: &str) -> Option<Status> {
    let key = open(flow.status_key(), QUERY_VALUE).ok()??;
    let text = query(&key, guid).ok()??.as_text()?;
    Status::parse(&text).filter(|s| s.endpoint.eq_ignore_ascii_case(guid))
}

/// The check on a microphone (capture section 7.5): a stream opened as a
/// recording app opens it, and the plugin's report of a lock within 3 seconds.
fn verify_microphone(endpoint: &Endpoint, since_ms: u64) -> Verified {
    let deadline = Instant::now() + VERIFY_WITHIN;
    let mut check = None;
    let mut opened = false;
    let mut made = false;
    let mut locked = false;
    while Instant::now() < deadline {
        // The stream makes the engine build the microphone's graph; Windows
        // Audio may need a moment after its restart to take it.
        if check.is_none() {
            check = Check::open(endpoint).ok();
            opened |= check.is_some();
        }
        if let Some(s) = read_status(Flow::Capture, endpoint.guid()).filter(|s| s.written_ms >= since_ms) {
            made = true;
            if s.locks > 0 {
                locked = true;
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    drop(check);
    if effects_switch(endpoint.id()) == Some(1) {
        Verified::SwitchedOff
    } else if locked {
        Verified::Loaded
    } else if made {
        Verified::Created
    } else if !opened {
        Verified::NoStream
    } else {
        Verified::NoStatus
    }
}

/// The check on an output (render section 7.5): a stream at the mix format that
/// plays silence for up to 3 seconds, and the plugin's report of a lock on this
/// endpoint at the mix format's rate and channels with its processed blocks
/// going up. Windows refusing the stream is a failure at once: the plugin may be
/// breaking the output for every app. Another app holding the output for itself
/// leaves the check undone (the job then undoes the change too).
fn verify_output(endpoint: &Endpoint, since_ms: u64) -> Verified {
    let deadline = Instant::now() + VERIFY_WITHIN;
    let mix = mix_format(endpoint.id());
    let mut check = None;
    let mut made = false;
    let mut found = None;
    while Instant::now() < deadline {
        if check.is_none() {
            match Check::open(endpoint) {
                Ok(c) => check = Some(c),
                Err(Unopened::NotYet) => {}
                Err(Unopened::InUse) => {
                    found = Some(Verified::NoStream);
                    break;
                }
                Err(Unopened::Refused) => {
                    found = Some(Verified::PlaybackFailed);
                    break;
                }
            }
        }
        if check.as_ref().is_some_and(|c| c.fill().is_err()) {
            found = Some(Verified::PlaybackFailed);
            break;
        }
        if let Some(s) = read_status(Flow::Render, endpoint.guid()).filter(|s| s.written_ms >= since_ms) {
            made = true;
            let format = mix.is_none_or(|m| s.rate == m.rate && s.channels == m.channels);
            // The count starts at 0 at the lock, so a count above 0 in a report
            // written since the restart is a count that went up: the processing
            // call ran on this output after the lock.
            if s.locks > 0 && format && s.blocks > 0 {
                found = Some(Verified::Loaded);
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let opened = check.is_some();
    drop(check);
    if effects_switch(endpoint.id()) == Some(1) {
        return Verified::SwitchedOff;
    }
    match found {
        Some(v) => v,
        None if made => Verified::Created,
        // Never opened in 3 seconds: Windows couldn't play to it.
        None if !opened => Verified::PlaybackFailed,
        None => Verified::NoStatus,
    }
}

/// Whether `bytes` are the plugin this build ships: the SHA-256 recorded when it
/// was built, and a DLL with the plugin's status format in it.
fn verified(bytes: &[u8], pinned: &str) -> bool {
    let hash: String = Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect();
    hash.eq_ignore_ascii_case(pinned)
        && bytes.starts_with(b"MZ")
        && bytes.windows(STATUS_FORMAT.len()).any(|w| w == STATUS_FORMAT.as_bytes())
}

/// The plugin's folder: `<Program Files>\Candela\apo`, which only administrators
/// can change (section 3.3).
fn plugin_dir() -> Result<PathBuf, String> {
    // SAFETY: Windows allocates the folder's path, which is copied, then freed.
    unsafe {
        let path = SHGetKnownFolderPath(&FOLDERID_ProgramFiles, KF_FLAG_DEFAULT, None).map_err(|e| e.message())?;
        let dir = path.to_string();
        CoTaskMemFree(Some(path.0.cast_const().cast()));
        dir.map(|d| PathBuf::from(d).join("Candela").join("apo")).map_err(|e| e.to_string())
    }
}

/// The machine the jobs run on, with administrator rights.
struct Windows;

impl Machine for Windows {
    fn key_exists(&self, path: &str) -> Result<bool, String> {
        match open(path, QUERY_VALUE) {
            Ok(found) => Ok(found.is_some()),
            // There, but not for this account to read.
            Err(ERROR_ACCESS_DENIED) => Ok(true),
            Err(e) => Err(format!(r"HKLM\{path}: {}", message(e))),
        }
    }

    fn subkeys(&self, path: &str) -> Result<Vec<String>, String> {
        match open_or(path, KEY_ENUMERATE_SUB_KEYS.0 | QUERY_VALUE)? {
            Some(key) => all_subkeys(&key),
            None => Ok(Vec::new()),
        }
    }

    fn values(&self, path: &str) -> Result<Vec<(String, Value)>, String> {
        match open_or(path, QUERY_VALUE)? {
            Some(key) => all_values(&key),
            None => Ok(Vec::new()),
        }
    }

    fn read(&self, path: &str, name: &str) -> Result<Option<Value>, String> {
        match open_or(path, QUERY_VALUE)? {
            Some(key) => query(&key, name),
            None => Ok(None),
        }
    }

    fn write(&mut self, path: &str, name: &str, value: &Value) -> Result<(), String> {
        // Query and set value only: what administrators may do in an endpoint's
        // effects key (section 4.3).
        let key = open_or(path, QUERY_VALUE | SET_VALUE)?.ok_or_else(|| format!(r"HKLM\{path} isn't there"))?;
        set(&key, name, value).map_err(|e| format!(r"HKLM\{path} ({name}): {e}"))
    }

    fn delete_value(&mut self, path: &str, name: &str) -> Result<(), String> {
        let Some(key) = open_or(path, QUERY_VALUE | SET_VALUE)? else {
            return Ok(());
        };
        // SAFETY: a valid key.
        match unsafe { RegDeleteValueW(key.0, &HSTRING::from(name)) } {
            ERROR_SUCCESS | ERROR_FILE_NOT_FOUND => Ok(()),
            e => Err(format!(r"HKLM\{path} ({name}): {}", message(e))),
        }
    }

    fn create_key(&mut self, path: &str, grant: Option<Grant>) -> Result<(), String> {
        let access = QUERY_VALUE | if grant.is_some() { READ_CONTROL | WRITE_DAC } else { 0 };
        let mut key = HKEY::default();
        // SAFETY: the out pointer is valid; the key is closed by `Key`. Missing keys
        // above it are made too, with the access lists they inherit.
        let err = unsafe {
            RegCreateKeyExW(
                HKEY_LOCAL_MACHINE,
                &HSTRING::from(path),
                None,
                PCWSTR::null(),
                REG_OPTION_NON_VOLATILE,
                REG_SAM_FLAGS(access) | KEY_WOW64_64KEY,
                None,
                &mut key,
                None,
            )
        };
        if err != ERROR_SUCCESS {
            return Err(format!(r"HKLM\{path}: {}", message(err)));
        }
        let key = Key(key);
        match grant {
            Some(g) => give(&key, g).map_err(|e| format!(r"HKLM\{path}: {e}")),
            None => Ok(()),
        }
    }

    fn delete_tree(&mut self, path: &str) -> Result<(), String> {
        let wide = HSTRING::from(path);
        // SAFETY: a predefined key and a path.
        let err = unsafe { RegDeleteTreeW(HKEY_LOCAL_MACHINE, &wide) };
        if err != ERROR_SUCCESS && err != ERROR_FILE_NOT_FOUND {
            return Err(format!(r"HKLM\{path}: {}", message(err)));
        }
        // The key itself, if only what was below it went.
        // SAFETY: a predefined key and a path.
        match unsafe { RegDeleteKeyExW(HKEY_LOCAL_MACHINE, &wide, KEY_WOW64_64KEY.0, None) } {
            ERROR_SUCCESS | ERROR_FILE_NOT_FOUND => Ok(()),
            e => Err(format!(r"HKLM\{path}: {}", message(e))),
        }
    }

    fn plugin_dir(&self) -> Result<String, String> {
        plugin_dir().map(|d| d.display().to_string())
    }

    fn plugin_files(&self) -> Result<Vec<String>, String> {
        let dir = plugin_dir()?;
        let Ok(entries) = std::fs::read_dir(&dir) else {
            return Ok(Vec::new());
        };
        Ok(entries
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
            .filter_map(|e| e.file_name().into_string().ok())
            .collect())
    }

    fn install_plugin(&mut self, file: &str) -> Result<(), Install> {
        let pinned = super::pinned().ok_or_else(|| Install::NoPlugin("this build of Candela has no audio plugin".into()))?;
        let exe = std::env::current_exe().map_err(|e| Install::NoPlugin(e.to_string()))?;
        let source = exe.with_file_name(SHIPPED);
        let bytes = std::fs::read(&source).map_err(|e| Install::NoPlugin(format!("{}: {e}", source.display())))?;
        if !verified(&bytes, pinned) {
            return Err(Install::NoPlugin(format!("{} isn't the plugin this version of Candela was built with", source.display())));
        }
        let dir = plugin_dir().map_err(Install::Failed)?;
        std::fs::create_dir_all(&dir).map_err(|e| Install::Failed(format!("{}: {e}", dir.display())))?;
        let target = dir.join(file);
        // Only administrators may change the folder, the folders above it and the
        // file: the engine runs what is there inside a service (section 11).
        let unsafe_place = |found: Result<Option<PathBuf>, String>| match found {
            Ok(None) => Ok(()),
            Ok(Some(place)) => Err(Install::Unsafe(place.display().to_string())),
            Err(e) => Err(Install::Failed(format!("Windows couldn't check the folder's rights ({e})"))),
        };
        unsafe_place(crate::elevation::changeable_by_account(&dir, &[]))?;
        if std::fs::read(&target).is_ok_and(|there| there == bytes) {
            return unsafe_place(crate::elevation::changeable_by_account(&dir, std::slice::from_ref(&target)));
        }
        candela_core::files::write_atomic(&target, &bytes, true)
            .map_err(|e| Install::Failed(format!("{}: {e}", target.display())))?;
        unsafe_place(crate::elevation::changeable_by_account(&dir, std::slice::from_ref(&target)))
    }

    fn delete_plugin(&mut self, file: &str) -> Result<bool, String> {
        let path = plugin_dir()?.join(file);
        match std::fs::remove_file(&path) {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(true),
            // In use by the engine: gone at the next restart of Windows.
            Err(_) => {
                // SAFETY: a path; nothing is moved now.
                unsafe { MoveFileExW(&HSTRING::from(path.as_os_str()), PCWSTR::null(), MOVEFILE_DELAY_UNTIL_REBOOT) }
                    .map(|()| false)
                    .map_err(|e| format!("{}: {}", path.display(), e.message()))
            }
        }
    }

    fn remove_plugin_dir(&mut self) -> Result<(), String> {
        let dir = plugin_dir()?;
        // Only when empty; then `Candela` above it, if the plugin was all it held.
        if let Err(e) = std::fs::remove_dir(&dir) {
            if e.kind() == std::io::ErrorKind::NotFound {
                return Ok(());
            }
            // A plugin file the engine still held goes at the next restart of
            // Windows; the folder then too, if nothing else is in it by then
            // (Windows leaves a folder that isn't empty).
            if !dir.is_dir() {
                return Err(e.to_string());
            }
            // SAFETY: a path; nothing is moved now.
            return unsafe { MoveFileExW(&HSTRING::from(dir.as_os_str()), PCWSTR::null(), MOVEFILE_DELAY_UNTIL_REBOOT) }
                .map_err(|e| format!("{}: {}", dir.display(), e.message()));
        }
        if let Some(parent) = dir.parent() {
            let _ = std::fs::remove_dir(parent);
        }
        Ok(())
    }

    fn effects_switch(&self, endpoint: &Endpoint) -> Option<u32> {
        effects_switch(endpoint.id())
    }

    fn restart_audio(&mut self) -> Result<(), String> {
        restart_audio()
    }

    fn verify(&mut self, endpoint: &Endpoint, since_ms: u64) -> Verified {
        match endpoint.flow() {
            Flow::Capture => verify_microphone(endpoint, since_ms),
            Flow::Render => verify_output(endpoint, since_ms),
        }
    }

    fn windows_build(&self) -> Option<u32> {
        let key = open(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion", QUERY_VALUE).ok()??;
        query(&key, "CurrentBuildNumber").ok()??.as_text()?.trim().parse().ok()
    }

    fn now_ms(&self) -> u64 {
        now_ms()
    }

    fn windows_dir(&self) -> Result<String, String> {
        // SAFETY: Windows allocates the folder's path, which is copied, then freed.
        unsafe {
            let path = SHGetKnownFolderPath(&FOLDERID_Windows, KF_FLAG_DEFAULT, None).map_err(|e| e.message())?;
            let dir = path.to_string();
            CoTaskMemFree(Some(path.0.cast_const().cast()));
            dir.map_err(|e| e.to_string())
        }
    }

    fn mix_format(&self, endpoint: &Endpoint) -> Option<MixFormat> {
        mix_format(endpoint.id())
    }

    fn default_outputs(&self) -> Vec<String> {
        default_outputs()
    }
}

/// `candela.exe --micfx-host <job> [<endpoint id>]`, started with administrator
/// rights by the service (see [`run_job`]): does the job and exits with its
/// [`Code`].
pub fn helper(args: &[String]) -> i32 {
    std::panic::catch_unwind(|| helper_job(args)).unwrap_or(Code::Failed) as i32
}

fn helper_job(args: &[String]) -> Code {
    let Some((job, endpoint)) = super::parse_helper_args(args) else {
        return Code::Usage;
    };
    if crate::winctl::is_admin() != Some(true) {
        return Code::Usage;
    }
    let _com = Com::init();
    let file = super::plugin_file();
    let ctx = Ctx::new(file.clone().unwrap_or_default());
    let mut machine = Windows;
    match (job, endpoint, file) {
        (Job::Add | Job::AllowUnsigned, _, None) => Code::NoPlugin,
        (Job::Add, Some(e), Some(_)) => plan::add(&mut machine, &ctx, &e),
        (Job::AllowUnsigned, Some(e), Some(_)) => plan::allow_unsigned(&mut machine, &ctx, &e),
        (Job::Remove, Some(e), _) => plan::remove(&mut machine, &ctx, &e),
        (Job::RemoveAll, None, _) => plan::remove_all(&mut machine, &ctx),
        (Job::Renew, None, None) => Code::NoPlugin,
        (Job::Renew, None, Some(_)) => plan::renew(&mut machine, &ctx, super::older(registered().and_then(|p| super::file_level(&p)))),
        _ => Code::Usage,
    }
}

/// Runs `job` (for microphone or output `endpoint`) with administrator rights:
/// Windows asks the user first. Waits for it; its result.
pub fn run_job(job: Job, endpoint: Option<&Endpoint>) -> Result<Code, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    match crate::winctl::run_elevated(&exe, &super::helper_args(job, endpoint)) {
        Ok(code) => Code::from_exit(code).ok_or_else(|| format!("Candela's helper ended with code {code}")),
        Err(Elevated::Declined) => Err("Windows' permission prompt was declined".into()),
        Err(Elevated::Failed(e)) => Err(e),
    }
}

/// Writes microphone or output `endpoint`'s settings (`candela_micfx::file`'s
/// text) where its plugin reads them, as the user: the add job lets the
/// signed-in users set values in the `Settings` key of the endpoint's kind
/// (`CaptureEffects` or `RenderEffects`). Nothing is written when they are
/// already there.
pub fn write_settings(endpoint: &Endpoint, text: &str) -> Result<(), String> {
    if text.len() > MAX_SETTINGS_BYTES {
        return Err("the settings are too long".into());
    }
    let key = open_or(endpoint.flow().settings_key(), QUERY_VALUE | SET_VALUE)?
        .ok_or("Candela's plugin isn't set up for this kind of device on this PC")?;
    let value = Value::text(text);
    if query(&key, endpoint.guid()).ok().flatten() == Some(value.clone()) {
        return Ok(());
    }
    set(&key, endpoint.guid(), &value)
}

/// Whether Candela's plugin was added to microphone or output `endpoint`: its
/// backup is there (the user may not be allowed to open it; it is there all the
/// same).
pub fn added(endpoint: &Endpoint) -> bool {
    matches!(open(&endpoint.backup(), QUERY_VALUE), Ok(Some(_)) | Err(ERROR_ACCESS_DENIED))
}

/// The machine as the service, the user, may read it: for naming the other
/// program on an output ([`add_on_name`]). It changes nothing: the jobs that do
/// run elevated, in the helper.
struct AsUser;

impl Machine for AsUser {
    fn key_exists(&self, path: &str) -> Result<bool, String> {
        Windows.key_exists(path)
    }

    fn subkeys(&self, path: &str) -> Result<Vec<String>, String> {
        Windows.subkeys(path)
    }

    fn values(&self, path: &str) -> Result<Vec<(String, Value)>, String> {
        Windows.values(path)
    }

    fn read(&self, path: &str, name: &str) -> Result<Option<Value>, String> {
        Windows.read(path, name)
    }

    fn write(&mut self, path: &str, _name: &str, _value: &Value) -> Result<(), String> {
        Err(format!(r"HKLM\{path}: not changed by the service"))
    }

    fn delete_value(&mut self, path: &str, _name: &str) -> Result<(), String> {
        Err(format!(r"HKLM\{path}: not changed by the service"))
    }

    fn create_key(&mut self, path: &str, _grant: Option<Grant>) -> Result<(), String> {
        Err(format!(r"HKLM\{path}: not changed by the service"))
    }

    fn delete_tree(&mut self, path: &str) -> Result<(), String> {
        Err(format!(r"HKLM\{path}: not changed by the service"))
    }

    fn plugin_dir(&self) -> Result<String, String> {
        Windows.plugin_dir()
    }

    fn plugin_files(&self) -> Result<Vec<String>, String> {
        Windows.plugin_files()
    }

    fn install_plugin(&mut self, _file: &str) -> Result<(), Install> {
        Err(Install::Failed("not changed by the service".into()))
    }

    fn delete_plugin(&mut self, _file: &str) -> Result<bool, String> {
        Err("not changed by the service".into())
    }

    fn remove_plugin_dir(&mut self) -> Result<(), String> {
        Err("not changed by the service".into())
    }

    fn effects_switch(&self, endpoint: &Endpoint) -> Option<u32> {
        effects_switch(endpoint.id())
    }

    fn restart_audio(&mut self) -> Result<(), String> {
        Err("not changed by the service".into())
    }

    fn verify(&mut self, _endpoint: &Endpoint, _since_ms: u64) -> Verified {
        Verified::NoStatus
    }

    fn windows_build(&self) -> Option<u32> {
        Windows.windows_build()
    }

    fn now_ms(&self) -> u64 {
        now_ms()
    }

    fn windows_dir(&self) -> Result<String, String> {
        Windows.windows_dir()
    }

    fn mix_format(&self, endpoint: &Endpoint) -> Option<MixFormat> {
        mix_format(endpoint.id())
    }

    fn default_outputs(&self) -> Vec<String> {
        default_outputs()
    }
}

/// The other program whose effects are on output `endpoint`, read as the user
/// after the add job refused the output for them (render variant G), for the
/// window to name; `None` when it can't be read.
pub fn add_on_name(endpoint: &Endpoint) -> Option<String> {
    plan::add_on_name(&AsUser, &Ctx::new(String::new()), endpoint)
}

/// Whether the plugin can be added to `endpoint`, as the user reads it
/// ([`plan::can_add`]): the slot it would try first, or why not.
pub fn can_add(endpoint: &Endpoint) -> Result<Slot, Code> {
    let _com = Com::init();
    plan::can_add(&AsUser, &Ctx::new(String::new()), endpoint)
}

/// The plugin's file as registered, its whole path: every class names the same
/// one (section 7.7), so the first class registered tells.
fn registered() -> Option<String> {
    Flow::BOTH.into_iter().find_map(|flow| {
        let key = open(&plan::server_key(flow.class_text(Slot::Endpoint)), QUERY_VALUE).ok()??;
        query(&key, "").ok()??.as_text().filter(|p| !p.trim().is_empty())
    })
}

/// What the service, as the user, can read about microphone or output
/// `endpoint`: whether the plugin was added to it, whether its effect values
/// still name the plugin and, on an output, whether it is still in its place
/// (when the user may read them), whether an output's offload slots hold
/// objects, whether its "Audio enhancements" are off, and the plugin's last
/// report: the checks render section 7.5 asks for at every start, as the window
/// shows them.
pub fn observe(endpoint: &Endpoint) -> Observed {
    let _com = Com::init();
    let flow = endpoint.flow();
    let added = added(endpoint);
    let values = open(&endpoint.fx(), QUERY_VALUE).ok().flatten().and_then(|key| all_values(&key).ok());
    let ctx = Ctx::new(String::new());
    let named = values.as_ref().filter(|_| added).map(|values| ctx.named_in(flow, values));
    let placed = values.as_ref().filter(|_| added && flow == Flow::Render).and_then(|values| plan::placed(&ctx, values));
    let offload = flow == Flow::Render && values.as_ref().is_some_and(|values| plan::offloaded(values));
    // Older than this build's after an update that changed what the plugin
    // does, until the plugin is added again.
    let outdated = added && super::older(registered().and_then(|path| super::file_level(&path)));
    Observed {
        added,
        named,
        placed,
        offload,
        effect_pack: flow == Flow::Capture && values.as_ref().is_some_and(|values| plan::effect_pack(values)),
        switched_off: added && effects_switch(endpoint.id()) == Some(1),
        status: added.then(|| read_status(flow, endpoint.guid())).flatten(),
        outdated,
        boot_ms: boot_ms(),
        now_ms: now_ms(),
        ..Observed::new(flow)
    }
}
