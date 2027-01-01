//! Windows: the mixes' engine (docs/protocols/windows-audio-mixes.md). One
//! thread of its own, in COM's multithreaded apartment and in the multimedia
//! class scheduler's "Pro Audio" task, woken every 2 ms by a high-resolution
//! waitable timer and by the captures' packets (sections 7.1 and 8.3):
//!
//! - **Captures** (3.2 to 3.4): a program by process loopback of its root
//!   process's tree (include mode, 48 kHz stereo 32-bit float, or 16-bit PCM when
//!   Windows refuses float), an output by endpoint loopback, an input device by
//!   an ordinary shared-mode capture. Only channels the user made are captured,
//!   never Candela itself. A program that isn't running is looked for every 4
//!   seconds; a device that went is opened again when it is back.
//! - **The ring** (3.8.3, section 4): made in the user's session as
//!   `Local\CandelaMix.<guid>` with the descriptor of 13.3 (step 1); every second
//!   the service also looks for `Global\CandelaMix.<guid>`, the ring the plugin
//!   makes itself when it can't reach the user's session (step 2). It writes
//!   into whichever the plugin reads (its call counter moves), the mix kept 15 ms
//!   ahead of the reader, at the microphone's rate as the plugin reported it;
//!   nothing while nobody reads (no program records the microphone): the
//!   captures run on and their sound is dropped, and a fresh lead of silence
//!   comes first when reading starts again (4.4).
//! - **Into a virtual cable** (`cable_out.rs`): while the stream mix goes into
//!   one, no ring is made; the microphone is captured as one more channel (the
//!   voice, after the effects of the plugin on it, as every program records it)
//!   and the mix is played into the cable's playback end, kept 20 ms ahead, at
//!   the cable's rate and on its clock. A cable that isn't there is looked for
//!   again every 3 seconds.
//! - **Monitor levels** (option A, 3.7.3): a program channel's monitor level is
//!   the program's Windows session level on every output, each change journaled
//!   first; the capture is compensated so the stream level stays its own. A
//!   level the user sets in Windows' Volume Mixer is taken as the new monitor
//!   level, never fought. Every level goes back when its channel goes and when
//!   the engine stops (`journal.rs`).
//! - **Echo rules** (8.5): a program with an active session on the microphone
//!   (it records it) is held out of the stream mix while it does, and so is
//!   a whole output while such a program has a session on it; the microphone
//!   can't be its own channel.
//! - **Resting** (`rest.rs`): after 30 seconds in which nobody hears the mix
//!   (no program records the microphone or the cable's recording end, the
//!   plugin reads no ring, the Mixer's meters aren't asked for), the captures
//!   and the cable's playback close; the recording end is looked at every half
//!   second then, and they open again as soon as a program records. While
//!   Windows' sessions can't be read, they stay open.
//!
//! The log answers the description's open questions a test on Windows needs
//! (section 14): per-app capture on this build (1), what a capture does when its
//! program exits (2), whether the capture follows the session level (3), which
//! way the ring was reached (6), whether the plugin reads while nothing records
//! (11), call audio captured as silence (13), and each channel's clock against
//! the microphone's (14).

use super::cable_out::{self, CableOut, Failure};
use super::guard;
use super::journal::{self, Journal, Sessions, Volume};
use super::levels::{self, Capture, Fader, SAME_LEVEL, SESSION_RAMP_MS};
use super::mixer::{Fifo, MIX_CHANNELS, MIX_RATE, Mixer};
use super::ring::{self, Region, Writer};
use super::rest::{Heard, Rest};
use super::section;
use super::stereo;
use super::{
    CableStatus, ChannelStatus, Engine, EngineStatus, Levels, MixesConfig, Program, RingStatus, Source, lock,
};
use crate::backend::SoundError;
use crate::backend::wasapi::{Com, Event, Process, Stream, app_root, device_id, processes, take_pwstr};
use crate::backend::wasapi_devices::app_name;
use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, GetLastError, HANDLE,
    HLOCAL, INVALID_HANDLE_VALUE, LocalFree, S_OK,
};
use windows::Win32::Media::Audio::Endpoints::IAudioMeterInformation;
use windows::Win32::Media::Audio::{
    AudioSessionStateActive, DEVICE_STATE_ACTIVE, EDataFlow, IAudioSessionControl2,
    IAudioSessionManager2, IMMDevice, IMMDeviceEnumerator, ISimpleAudioVolume, MMDeviceEnumerator,
    eCapture, eRender,
};
use windows::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
};
use windows::Win32::Security::{
    GetTokenInformation, LookupAccountNameW, PSECURITY_DESCRIPTOR, PSID, SECURITY_ATTRIBUTES,
    SID_NAME_USE, TOKEN_QUERY, TOKEN_USER, TokenUser,
};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::Win32::System::Memory::{
    CreateFileMappingW, FILE_MAP, FILE_MAP_READ, FILE_MAP_WRITE, MEM_COMMIT, MEMORY_BASIC_INFORMATION,
    MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile, OpenFileMappingW, PAGE_READWRITE, UnmapViewOfFile,
    VirtualQuery,
};
use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
use windows::Win32::System::Threading::{
    AvRevertMmThreadCharacteristics, AvSetMmThreadCharacteristicsW,
    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CreateWaitableTimerExW, GetCurrentProcess,
    OpenProcessToken, SetWaitableTimer, TIMER_ALL_ACCESS, WaitForMultipleObjects,
};
use windows::core::{GUID, HSTRING, Interface, PCWSTR, PWSTR, w};

/// The voice's channel while the stream mix goes into a cable: the microphone,
/// captured like another input. Channel ids are letters, digits and dashes, so
/// no channel of the user's has it.
const VOICE_ID: &str = "@voice";

/// The event context Candela passes with every session level it sets, so its
/// own changes can be told from the user's (3.5).
const CONTEXT: GUID = GUID::from_u128(0x5c1a_9e37_2b64_4d0f_8e21_7a4c_93d6_b058);
/// Per-app capture works from this build on (2.1); below it, those channels
/// say so and whole outputs and devices still work.
const APP_CAPTURE_BUILD: u32 = 19041;
/// How often the thread wakes without packets: the mix thread's 2 ms (7.1).
const TICK_MS: i32 = 2;
/// Programs' processes are looked at this often (a program that wasn't running
/// may have started; one captured may have exited).
const APP_CHECK: Duration = Duration::from_secs(4);
/// Sessions (levels, new ones, who records the microphone) are looked at this
/// often.
const SESSION_CHECK: Duration = Duration::from_secs(2);
/// A device or capture that failed is tried again after this long.
const RETRY: Duration = Duration::from_secs(3);
/// The status and the meters are handed out this often.
const PUBLISH: Duration = Duration::from_millis(100);
/// Making the ring is tried again this often after a refusal.
const RING_RETRY: Duration = Duration::from_secs(5);
/// The plugin's ring (step 2) is looked for this often.
const GLOBAL_LOOK: Duration = Duration::from_secs(1);
/// A program whose sessions' meters show sound while its capture stays silent
/// this long is marked as one Windows doesn't let Candela record (10.3).
const SILENT_FOR: Duration = Duration::from_secs(2);
/// Windows' meter above this counts as sound; a capture below this as silence.
const METER_SOUND: f32 = 0.01;
const CAPTURE_SILENCE: f32 = 0.000_1;
/// A channel's clock against the microphone's is logged once after this long
/// (open question 14).
const DRIFT_LOG_AFTER: Duration = Duration::from_secs(180);
/// Sound captured in the virtual pace (nobody reads the ring) is dropped
/// after at most this much at once.
const MAX_IDLE_STEP: Duration = Duration::from_millis(100);

/// An error in the status's words: Windows' code and its message.
pub(crate) fn said(e: &windows::core::Error) -> String {
    format!("0x{:08X} {}", e.code().0 as u32, e.message().trim())
}

fn sound_said(e: &SoundError) -> String {
    match e {
        SoundError::Unsupported(m) | SoundError::Lost(m) => m.clone(),
        SoundError::Changed => "the sound devices changed".into(),
    }
}

/// Windows' build number, from the registry (`CurrentBuildNumber`).
pub(crate) fn windows_build() -> Option<u32> {
    let mut buf = [0u16; 32];
    let mut len = (buf.len() * 2) as u32;
    // SAFETY: a buffer of ours with its size in bytes.
    let r = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion"),
            w!("CurrentBuildNumber"),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut len),
        )
    };
    if r != ERROR_SUCCESS {
        return None;
    }
    let n = (len as usize / 2).min(buf.len());
    String::from_utf16_lossy(&buf[..n]).trim_end_matches('\0').trim().parse().ok()
}

/// Why per-app capture isn't offered on `build`, or `None` when it is.
fn app_capture_why(build: Option<u32>) -> Option<String> {
    match build {
        Some(b) if b < APP_CAPTURE_BUILD => Some(format!(
            "one program's sound can be captured from Windows 10 version 2004 on (build {APP_CAPTURE_BUILD}); this is build {b}"
        )),
        _ => None,
    }
}

/// COM for a thread that has none, and the device enumerator.
pub(crate) fn with_enumerator<T>(f: impl FnOnce(&IMMDeviceEnumerator) -> T) -> Option<T> {
    let _com = Com::init();
    // SAFETY: COM is joined on this thread (or was already).
    let e: IMMDeviceEnumerator = unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }.ok()?;
    Some(f(&e))
}

/// An active device by its id.
pub(crate) fn device(enumerator: &IMMDeviceEnumerator, id: &str) -> Option<IMMDevice> {
    let wide = HSTRING::from(id);
    // SAFETY: a terminated id that outlives the calls.
    unsafe {
        let d = enumerator.GetDevice(&wide).ok()?;
        (d.GetState().ok()? == DEVICE_STATE_ACTIVE).then_some(d)
    }
}

/// One program's audio session on an endpoint.
pub(crate) struct SessionRef {
    pub(crate) endpoint: String,
    /// The program file of the process that made it (lower case; "" unknown).
    pub(crate) exe: String,
    pub(crate) pid: u32,
    /// Windows' session identifier: the same for the program across runs.
    pub(crate) identifier: String,
    pub(crate) active: bool,
    pub(crate) name: Option<String>,
    control: IAudioSessionControl2,
}

impl SessionRef {
    pub(crate) fn volume(&self) -> Option<Volume> {
        let v: ISimpleAudioVolume = self.control.cast().ok()?;
        // SAFETY: COM calls on a valid interface.
        unsafe { Some(Volume::new(v.GetMasterVolume().ok()?, v.GetMute().ok()?.as_bool())) }
    }

    /// Sets its level and mute, with Candela's event context.
    pub(crate) fn set_volume(&self, to: Volume) -> windows::core::Result<()> {
        let v: ISimpleAudioVolume = self.control.cast()?;
        // SAFETY: COM calls on a valid interface; the context outlives them.
        unsafe {
            v.SetMasterVolume(to.level.clamp(0.0, 1.0), &CONTEXT)?;
            v.SetMute(to.muted, &CONTEXT)
        }
    }

    pub(crate) fn meter(&self) -> Option<IAudioMeterInformation> {
        self.control.cast().ok()
    }
}

/// The program sessions (system sounds left out) on the active endpoints of
/// `flow`, or on endpoint `only`; `procs` names their programs.
pub(crate) fn list_sessions(
    enumerator: &IMMDeviceEnumerator,
    flow: EDataFlow,
    only: Option<&str>,
    procs: &[Process],
) -> Vec<SessionRef> {
    let mut devices: Vec<(String, IMMDevice)> = Vec::new();
    match only {
        Some(id) => {
            if let Some(d) = device(enumerator, id) {
                devices.push((id.to_string(), d));
            }
        }
        // SAFETY: COM calls on a valid enumerator.
        None => unsafe {
            if let Ok(all) = enumerator.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE) {
                for i in 0..all.GetCount().unwrap_or(0) {
                    let Ok(d) = all.Item(i) else { continue };
                    if let Some(id) = device_id(&d) {
                        devices.push((id, d));
                    }
                }
            }
        },
    }
    let mut out = Vec::new();
    for (endpoint, d) in devices {
        // SAFETY: COM calls on valid interfaces.
        unsafe {
            let Ok(manager) = d.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else {
                continue;
            };
            let Ok(sessions) = manager.GetSessionEnumerator() else {
                continue;
            };
            for i in 0..sessions.GetCount().unwrap_or(0) {
                let Ok(session) = sessions.GetSession(i) else {
                    continue;
                };
                let Ok(control) = session.cast::<IAudioSessionControl2>() else {
                    continue;
                };
                if control.IsSystemSoundsSession() == S_OK {
                    continue;
                }
                let pid = control.GetProcessId().unwrap_or(0);
                let exe = procs.iter().find(|p| p.pid == pid).map(|p| p.exe.clone()).unwrap_or_default();
                let identifier = control.GetSessionIdentifier().ok().and_then(take_pwstr).unwrap_or_default();
                let name = session
                    .GetDisplayName()
                    .ok()
                    .and_then(take_pwstr)
                    .filter(|n| !n.is_empty() && !n.starts_with('@'));
                out.push(SessionRef {
                    endpoint: endpoint.clone(),
                    exe,
                    pid,
                    identifier,
                    active: session.GetState().ok() == Some(AudioSessionStateActive),
                    name,
                    control,
                });
            }
        }
    }
    out
}

/// The programs that record microphone `mic` now (an active session on it),
/// Candela left out.
fn recorders(enumerator: &IMMDeviceEnumerator, mic: &str, procs: &[Process]) -> Vec<String> {
    if mic.is_empty() {
        return Vec::new();
    }
    let mut out: Vec<String> = list_sessions(enumerator, eCapture, Some(mic), procs)
        .into_iter()
        .filter(|s| s.active && !s.exe.is_empty() && guard::check_program(&s.exe, &[]).is_ok())
        .map(|s| s.exe)
        .collect();
    out.sort();
    out.dedup();
    out
}

/// Whether the sessions on device `id` can be read at all (else who records it
/// can't be told).
fn sessions_readable(enumerator: &IMMDeviceEnumerator, id: &str) -> bool {
    let Some(d) = device(enumerator, id) else { return false };
    // SAFETY: COM calls on valid interfaces.
    unsafe { d.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None).and_then(|m| m.GetSessionEnumerator()).is_ok() }
}

/// What a resting capture says.
const RESTING: &str = "No program records the stream mix now; it opens again as soon as one does";
/// How often the recording end is looked at while the captures rest.
const REST_LOOK: Duration = Duration::from_millis(500);
/// How long the Mixer's meters count as somebody listening after they were asked for.
const METERS_HEARD: Duration = Duration::from_secs(5);

/// Windows' sessions for the journal: found by output and identifier.
struct WinSessions<'a> {
    enumerator: &'a IMMDeviceEnumerator,
}

impl Sessions for WinSessions<'_> {
    fn volume(&mut self, endpoint: &str, session: &str) -> Option<Volume> {
        list_sessions(self.enumerator, eRender, Some(endpoint), &[])
            .into_iter()
            .find(|s| s.identifier == session)?
            .volume()
    }

    fn set_volume(&mut self, endpoint: &str, session: &str, volume: Volume) -> Result<(), String> {
        let all: Vec<SessionRef> = list_sessions(self.enumerator, eRender, Some(endpoint), &[])
            .into_iter()
            .filter(|s| s.identifier == session)
            .collect();
        if all.is_empty() {
            return Err("the program's session is gone".into());
        }
        for s in all {
            s.set_volume(volume).map_err(|e| said(&e))?;
        }
        Ok(())
    }
}

/// Puts back the journaled levels `which` picks, through this thread's COM.
fn restore_with(
    enumerator: &IMMDeviceEnumerator,
    journal: &mut Journal,
    which: &dyn Fn(&journal::Entry) -> bool,
) -> journal::Restored {
    journal::restore(journal, &mut WinSessions { enumerator }, which)
}

/// `candela --restore-mixes` and the uninstaller: puts back what the journal in
/// `path` holds, in words.
pub fn restore_journal(path: PathBuf) -> Vec<String> {
    let mut journal = Journal::open(path);
    if journal.entries().is_empty() {
        return vec!["No program's level was changed by Candela's audio mixes.".to_string()];
    }
    let done = with_enumerator(|e| restore_with(e, &mut journal, &|_| true));
    let Some(done) = done else {
        return vec!["The sound devices can't be opened; nothing was put back.".to_string()];
    };
    let mut lines = Vec::new();
    for exe in &done.put_back {
        lines.push(format!("Put back {exe}'s volume."));
    }
    for exe in &done.users_own {
        lines.push(format!("{exe}'s volume was changed since; left as it is."));
    }
    for (exe, e) in &done.failed {
        lines.push(format!("Couldn't put back {exe}'s volume: {e}"));
    }
    for exe in &done.not_running {
        lines.push(format!(
            "NOT RUNNING {exe}: Candela changed its volume; it goes back when {exe} runs and Candela starts, or set it in Windows' Volume mixer"
        ));
    }
    lines
}

/// The thread in the multimedia class scheduler's task, left when dropped.
struct Mmcss(HANDLE);

impl Mmcss {
    fn join(task: &str) -> Option<Mmcss> {
        let mut index = 0u32;
        // SAFETY: a terminated task name and an out value of ours.
        unsafe { AvSetMmThreadCharacteristicsW(&HSTRING::from(task), &mut index) }.ok().map(Mmcss)
    }
}

impl Drop for Mmcss {
    fn drop(&mut self) {
        // SAFETY: the handle the join returned, given back once.
        let _ = unsafe { AvRevertMmThreadCharacteristics(self.0) };
    }
}

/// A periodic waitable timer (high resolution where Windows has it).
struct Timer(HANDLE);

impl Timer {
    fn every(ms: i32) -> Option<Timer> {
        // SAFETY: unnamed timers with all access, closed in Drop.
        let handle = unsafe {
            CreateWaitableTimerExW(None, PCWSTR::null(), CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS.0)
                .or_else(|_| CreateWaitableTimerExW(None, PCWSTR::null(), 0, TIMER_ALL_ACCESS.0))
        }
        .ok()?;
        let timer = Timer(handle);
        let due = -i64::from(ms) * 10_000;
        // SAFETY: our timer; a relative first time, then every `ms`.
        unsafe { SetWaitableTimer(timer.0, &due, ms, None, None, false) }.ok()?;
        Some(timer)
    }
}

impl Drop for Timer {
    fn drop(&mut self) {
        // SAFETY: our handle, closed once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// A security descriptor from its text, freed when dropped.
struct Descriptor(PSECURITY_DESCRIPTOR);

impl Descriptor {
    fn new(sddl: &str) -> windows::core::Result<Descriptor> {
        let mut sd = PSECURITY_DESCRIPTOR::default();
        // SAFETY: a terminated text and an out pointer of ours (revision 1).
        unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(&HSTRING::from(sddl), 1, &mut sd, None)? };
        Ok(Descriptor(sd))
    }
}

impl Drop for Descriptor {
    fn drop(&mut self) {
        // SAFETY: allocated by the conversion with LocalAlloc; freed once.
        unsafe {
            let _ = LocalFree(Some(HLOCAL(self.0.0)));
        }
    }
}

/// A SID's text, its buffer freed.
fn sid_text(sid: PSID) -> Option<String> {
    let mut text = PWSTR::null();
    // SAFETY: a valid SID; the text is LocalAlloc'd and freed here.
    unsafe {
        ConvertSidToStringSidW(sid, &mut text).ok()?;
        let s = text.to_string().ok();
        let _ = LocalFree(Some(HLOCAL(text.0.cast())));
        s
    }
}

/// The SID of the user this process runs as.
fn user_sid() -> Option<String> {
    let mut token = HANDLE::default();
    // SAFETY: our own process's token, for querying, closed below.
    unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) }.ok()?;
    let mut len = 0u32;
    // SAFETY: a size query, then a buffer of that size (u64s, aligned enough
    // for TOKEN_USER), read only when the second call filled it.
    unsafe {
        let _ = GetTokenInformation(token, TokenUser, None, 0, &mut len);
        let mut buf = vec![0u64; (len as usize).div_ceil(8).max(1)];
        let ok = GetTokenInformation(token, TokenUser, Some(buf.as_mut_ptr().cast()), len, &mut len).is_ok();
        let text = ok.then(|| sid_text((*buf.as_ptr().cast::<TOKEN_USER>()).User.Sid)).flatten();
        let _ = CloseHandle(token);
        text
    }
}

/// The SID an account name resolves to (`NT SERVICE\Audiosrv`).
fn account_sid(account: &str) -> Option<String> {
    let name = HSTRING::from(account);
    let (mut sid_len, mut domain_len) = (0u32, 0u32);
    let mut kind = SID_NAME_USE::default();
    // SAFETY: a size query, then buffers of those sizes.
    unsafe {
        let _ = LookupAccountNameW(PCWSTR::null(), &name, None, &mut sid_len, None, &mut domain_len, &mut kind);
        if sid_len == 0 {
            return None;
        }
        let mut sid = vec![0u64; (sid_len as usize).div_ceil(8)];
        let mut domain = vec![0u16; domain_len.max(1) as usize];
        LookupAccountNameW(
            PCWSTR::null(),
            &name,
            Some(PSID(sid.as_mut_ptr().cast())),
            &mut sid_len,
            Some(PWSTR(domain.as_mut_ptr())),
            &mut domain_len,
            &mut kind,
        )
        .ok()?;
        sid_text(PSID(sid.as_mut_ptr().cast()))
    }
}

/// A mapped section of the ring: written as the mix's writer; unmapped and
/// closed when dropped.
struct Section {
    handle: HANDLE,
    view: MEMORY_MAPPED_VIEW_ADDRESS,
    writer: Writer,
    name: String,
    /// The reader's call counter last seen, and when it last moved.
    calls: u64,
    read_at: Option<Instant>,
}

impl Drop for Section {
    fn drop(&mut self) {
        self.writer.set_flags(0);
        // SAFETY: our own view and handle, unmapped and closed once, here.
        unsafe {
            let _ = UnmapViewOfFile(self.view);
            let _ = CloseHandle(self.handle);
        }
    }
}

impl Section {
    /// Maps all of `handle`'s section; `make`: write a new header unless a valid
    /// one is there (the plugin may still hold the service's last ring).
    fn map(handle: HANDLE, name: String, make: bool) -> Result<Section, String> {
        // SAFETY: our open section handle; the whole section.
        let view = unsafe { MapViewOfFile(handle, FILE_MAP(FILE_MAP_READ.0 | FILE_MAP_WRITE.0), 0, 0, 0) };
        let close = |why: String| {
            // SAFETY: our handle (and view, when mapped), released once.
            unsafe {
                if !view.Value.is_null() {
                    let _ = UnmapViewOfFile(view);
                }
                let _ = CloseHandle(handle);
            }
            Err(why)
        };
        if view.Value.is_null() {
            return close(said(&windows::core::Error::from_thread()));
        }
        let mut info = MEMORY_BASIC_INFORMATION::default();
        // SAFETY: the view just mapped; a structure of ours of the size given.
        let got = unsafe { VirtualQuery(Some(view.Value.cast_const()), &mut info, size_of::<MEMORY_BASIC_INFORMATION>()) };
        // Only committed memory is there to read: a section made with SEC_RESERVE
        // has a size but no pages behind it, and touching it ends the process.
        let len = if got == 0 || info.State != MEM_COMMIT { 0 } else { info.RegionSize };
        // SAFETY: the view is `len` bytes, mapped read-write until the section
        // drops; its base is aligned to the allocation granularity.
        let Some(region) = (unsafe { Region::new(view.Value.cast(), len) }) else {
            return close("the section is smaller than a ring".into());
        };
        if make && ring::check(&region).is_err() {
            ring::create_header(&region, ring::CAPACITY);
        }
        match Writer::attach(region) {
            Ok(writer) => Ok(Section { handle, view, writer, name, calls: 0, read_at: None }),
            Err(e) => close(format!("the ring has {}", e.word())),
        }
    }

    /// Notes whether the reader's call counter moved.
    fn look(&mut self, now: Instant) {
        let calls = self.writer.stats().calls;
        if calls != self.calls {
            self.calls = calls;
            self.read_at = Some(now);
        }
    }

    /// The plugin read it within the last [`ring::READER_GONE_MS`].
    fn read_now(&self, now: Instant) -> bool {
        self.read_at.is_some_and(|t| now.duration_since(t) <= Duration::from_millis(ring::READER_GONE_MS))
    }
}

/// The Administrators group: the owner of what an elevated program makes.
const ADMINISTRATORS: &str = "S-1-5-32-544";

/// Step 1: the ring in the user's session, with the descriptor of 13.3. A
/// section of that name that is there already is used only when this account
/// made it (`section.rs`).
fn make_local(endpoint: &str) -> Result<Section, String> {
    let name = ring::local_name(endpoint).ok_or("the microphone's id has no GUID")?;
    let user = user_sid().ok_or("this account's SID can't be read")?;
    let audiosrv = account_sid("NT SERVICE\\Audiosrv");
    if audiosrv.is_none() {
        tracing::warn!("audio mixes: the Windows Audio service's SID can't be looked up; the ring grants Local Service only");
    }
    let descriptor = Descriptor::new(&super::service_sddl(&user, audiosrv.as_deref())).map_err(|e| said(&e))?;
    let attributes = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: descriptor.0.0,
        bInheritHandle: false.into(),
    };
    let bytes = ring::Geometry::STANDARD.bytes() as u32;
    // SAFETY: a section backed by the page file, with our attributes, which
    // outlive the call.
    let handle = unsafe {
        CreateFileMappingW(
            INVALID_HANDLE_VALUE,
            Some(std::ptr::from_ref(&attributes)),
            PAGE_READWRITE,
            0,
            bytes,
            &HSTRING::from(name.as_str()),
        )
    }
    .map_err(|e| said(&e))?;
    // SAFETY: read right after the call that set it.
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        // The plugin may have kept the service's last ring: then this account
        // made it (as an administrator, perhaps). Any other maker took the
        // name first, and would share the mix's memory.
        let own = section::windows::own_sids();
        let mut owners: Vec<&str> = own.iter().map(String::as_str).collect();
        owners.extend([section::SYSTEM, ADMINISTRATORS]);
        if let Err(why) = section::windows::maker(handle).and_then(|m| m.check(Some(&owners))) {
            tracing::warn!("audio mixes: {name} is there already and isn't Candela's: {why}");
            // SAFETY: our handle, closed once.
            unsafe {
                let _ = CloseHandle(handle);
            }
            return Err(why);
        }
        tracing::info!("audio mixes: {name} is there already (the plugin kept it); writing on in it");
    }
    Section::map(handle, name, true)
}

/// Step 2: the plugin's own ring, if it made one. Its maker isn't checked: a
/// section in the global namespace takes a privilege only services and
/// administrators hold (Create Global Objects), and the plugin's descriptor
/// gives users map access only, not the right to read who made it.
fn open_global(endpoint: &str) -> Result<Option<Section>, String> {
    let Some(name) = ring::global_name(endpoint) else {
        return Ok(None);
    };
    // SAFETY: a terminated name; map read and write access only.
    match unsafe { OpenFileMappingW(FILE_MAP_READ.0 | FILE_MAP_WRITE.0, false, &HSTRING::from(name.as_str())) } {
        Ok(handle) => Section::map(handle, name, false).map(Some),
        Err(e) if e.code() == ERROR_FILE_NOT_FOUND.to_hresult() => Ok(None),
        Err(e) => Err(said(&e)),
    }
}

/// The rings for one microphone: the service's own (step 1) and the plugin's
/// (step 2), and which the plugin reads.
struct Rings {
    endpoint: String,
    local: Option<Section>,
    global: Option<Section>,
    local_error: Option<String>,
    next_local: Instant,
    next_global: Instant,
    /// The ring written to now: the local one, the global one, or none.
    route: &'static str,
    /// A fresh lead was written since reading started.
    lead: bool,
}

impl Rings {
    fn new(endpoint: &str) -> Rings {
        let now = Instant::now();
        Rings {
            endpoint: endpoint.to_string(),
            local: None,
            global: None,
            local_error: None,
            next_local: now,
            next_global: now,
            route: "none",
            lead: false,
        }
    }

    /// Makes or finds the rings that aren't there yet, and follows the reader.
    fn look(&mut self, now: Instant) {
        if self.local.is_none() && now >= self.next_local {
            match make_local(&self.endpoint) {
                Ok(s) => {
                    tracing::info!("audio mixes: made the stream mix's ring {} (step 1 of 3.8.3)", s.name);
                    self.local = Some(s);
                    self.local_error = None;
                }
                Err(e) => {
                    if self.local_error.as_deref() != Some(e.as_str()) {
                        tracing::warn!("audio mixes: making the ring in this session: {e}");
                    }
                    self.local_error = Some(e);
                    self.next_local = now + RING_RETRY;
                }
            }
        }
        if self.global.is_none() && now >= self.next_global {
            self.next_global = now + GLOBAL_LOOK;
            match open_global(&self.endpoint) {
                Ok(Some(s)) => {
                    tracing::info!("audio mixes: the plugin made its own ring {} (step 2 of 3.8.3); Candela writes there while the plugin reads it", s.name);
                    self.global = Some(s);
                }
                Ok(None) => {}
                Err(e) => tracing::debug!("audio mixes: opening the plugin's ring: {e}"),
            }
        }
        // A ring whose header went wrong (made anew differently) is let go.
        for (which, slot) in [("local", &mut self.local), ("global", &mut self.global)] {
            if slot.as_ref().is_some_and(|s| !s.writer.valid()) {
                tracing::warn!("audio mixes: the {which} ring's header changed; letting it go");
                *slot = None;
            }
        }
        if let Some(s) = &mut self.local {
            s.look(now);
        }
        if let Some(s) = &mut self.global {
            s.look(now);
        }
        let route = if self.local.as_ref().is_some_and(|s| s.read_now(now)) {
            "local"
        } else if self.global.as_ref().is_some_and(|s| s.read_now(now)) {
            "global"
        } else {
            "none"
        };
        if route != self.route {
            match route {
                "local" => tracing::info!("audio mixes: the plugin reads the ring in this session; the stream mix is added (open question 6: step 1 works)"),
                "global" => tracing::info!("audio mixes: the plugin reads its own ring; the stream mix is added (open question 6: step 2)"),
                _ => tracing::info!("audio mixes: nobody reads the ring now (no program records the microphone, open question 11)"),
            }
            for s in [&self.local, &self.global].into_iter().flatten() {
                s.writer.set_flags(0);
            }
            self.route = route;
            self.lead = false;
        }
    }

    /// The writer of the ring the plugin reads.
    fn writer(&self) -> Option<&Writer> {
        match self.route {
            "local" => self.local.as_ref().map(|s| &s.writer),
            "global" => self.global.as_ref().map(|s| &s.writer),
            _ => None,
        }
    }

    fn status(&self, limiting: bool) -> RingStatus {
        let writer = self.writer();
        let stats = writer.map(Writer::stats).unwrap_or_default();
        let format = writer.and_then(Writer::microphone);
        let name = match self.route {
            "global" => self.global.as_ref(),
            _ => self.local.as_ref(),
        }
        .map(|s| s.name.clone());
        RingStatus {
            route: self.route,
            name,
            error: self.local_error.clone(),
            reading: writer.is_some(),
            rate: format.map(|f| f.0),
            channels: format.map(|f| f.1),
            limiting: writer.is_some() && limiting,
            underruns: stats.underruns,
            jumps: stats.jumps,
        }
    }
}

/// A test of open question 3 under way: the level before a session change.
struct Probe {
    at: Instant,
    from: f32,
    to: f32,
    before: f32,
}

/// One channel on the engine's thread.
struct Chan {
    cfg: super::Channel,
    stream: Option<Stream>,
    capture: Option<Capture>,
    gains: Vec<(f32, f32)>,
    fifo: Option<Arc<Fifo>>,
    pid: Option<u32>,
    state: &'static str,
    why: Option<String>,
    retry_at: Instant,
    /// The program's session level the compensation divides by.
    session: Option<f32>,
    from_windows: Option<Fader>,
    /// Its program records the microphone, or (an output) a program that does
    /// plays on it: out of the stream mix.
    held: bool,
    /// The program an output is held out for.
    held_for: Option<String>,
    /// The loudest captured sample (before any gain) since the last look, and
    /// the last 2 seconds of them, a tenth of a second each.
    raw_peak: f32,
    history: VecDeque<f32>,
    meters: Vec<IAudioMeterInformation>,
    silent_since: Option<Instant>,
    opened_at: Option<Instant>,
    heard: bool,
    running_since: Option<Instant>,
    drift_said: bool,
    probe: Option<Probe>,
}

impl Chan {
    fn new(cfg: super::Channel) -> Chan {
        Chan {
            cfg,
            stream: None,
            capture: None,
            gains: Vec::new(),
            fifo: None,
            pid: None,
            state: "waiting",
            why: None,
            retry_at: Instant::now(),
            session: None,
            from_windows: None,
            held: false,
            held_for: None,
            raw_peak: 0.0,
            history: VecDeque::new(),
            meters: Vec::new(),
            silent_since: None,
            opened_at: None,
            heard: false,
            running_since: None,
            drift_said: false,
            probe: None,
        }
    }

    fn exe(&self) -> Option<&str> {
        match &self.cfg.source {
            Source::App { exe } => Some(exe),
            _ => None,
        }
    }

    /// Closes the capture; `state` and `why` say what now.
    fn close(&mut self, state: &'static str, why: Option<String>) {
        self.stream = None;
        self.fifo = None;
        self.pid = None;
        self.state = state;
        self.why = why;
        self.retry_at = Instant::now() + RETRY;
        self.meters.clear();
        self.silent_since = None;
        self.running_since = None;
    }

    /// The gains into the mixer: the compensation (1 / session level, for a
    /// program) and the stream level (0 while held out).
    fn gains(&self) -> (f32, f32) {
        let compensation = match self.cfg.source {
            Source::App { .. } => self.session.map_or(1.0, |m| levels::capture_gain(Fader::default(), m)),
            _ => 1.0,
        };
        let stream = if self.held || self.state == "held_back" { 0.0 } else { self.cfg.stream.gain() };
        (compensation, stream)
    }
}

/// What the engine's thread hands out.
#[derive(Default)]
struct Published {
    ring: Option<RingStatus>,
    cable: Option<CableStatus>,
    channels: Vec<ChannelStatus>,
    problem: Option<String>,
}

/// Between the service's calls and the engine's thread.
struct Shared {
    cfg: Mutex<MixesConfig>,
    changed: AtomicBool,
    stop: AtomicBool,
    /// Wakes the engine's thread at once (a change, or stop); without it (an
    /// event can't be made) the thread notices within its 2 ms tick.
    wake: Option<Event>,
    journal: Mutex<Journal>,
    published: Mutex<Published>,
    /// The loudest samples since the last read, by channel, and the mix's.
    peaks: Mutex<(BTreeMap<String, f32>, f32)>,
    /// When the Mixer's meters were last asked for.
    meters_asked: Mutex<Option<Instant>>,
}

impl Shared {
    fn wake(&self) {
        if let Some(e) = &self.wake {
            e.set();
        }
    }
}

/// The engine's thread's state.
struct Run {
    shared: Arc<Shared>,
    enumerator: IMMDeviceEnumerator,
    build: Option<u32>,
    cfg: MixesConfig,
    chans: BTreeMap<String, Chan>,
    mixer: Mixer,
    rings: Option<Rings>,
    /// Playing into the cable, while the stream mix goes into one.
    cable: Option<CableOut>,
    cable_state: &'static str,
    cable_why: Option<String>,
    cable_retry: Instant,
    cable_underruns: u64,
    recorders: Vec<String>,
    /// Whether `recorders` could be read.
    recorders_known: bool,
    rest: Rest,
    next_listen: Instant,
    idle_at: Instant,
    idle_frames: f64,
    buf: Vec<f32>,
    scratch: Vec<f32>,
    stereo: Vec<f32>,
    next_apps: Instant,
    next_sessions: Instant,
    next_publish: Instant,
}

impl Run {
    /// Follows the configuration: channels gone are closed (their levels put
    /// back), new ones opened, levels moved.
    fn reconcile(&mut self, cfg: MixesConfig) {
        let gone: Vec<String> =
            self.chans.keys().filter(|id| id.as_str() != VOICE_ID && cfg.channel(id).is_none()).cloned().collect();
        for id in gone {
            if let Some(chan) = self.chans.remove(&id) {
                self.mixer.remove(&id);
                if let Some(exe) = chan.exe() {
                    let exe = exe.to_string();
                    let still = cfg
                        .channels
                        .iter()
                        .any(|c| matches!(&c.source, Source::App { exe: e } if e.eq_ignore_ascii_case(&exe)));
                    if !still {
                        let mut journal = lock(&self.shared.journal);
                        let done = restore_with(&self.enumerator, &mut journal, &|e| e.exe.eq_ignore_ascii_case(&exe));
                        tracing::info!("audio mixes: channel {id:?} removed; levels put back: {:?}", done.put_back);
                    }
                }
            }
        }
        let new_mic = cfg.microphone != self.cfg.microphone;
        // The ring is the microphone's while the stream mix goes out of it.
        let ring_of = |c: &MixesConfig| if c.to_cable().is_some() { String::new() } else { c.microphone.clone() };
        if ring_of(&cfg) != ring_of(&self.cfg) {
            let mic = ring_of(&cfg);
            self.rings = (!mic.is_empty()).then(|| Rings::new(&mic));
        }
        // A new cable (or none) is opened anew.
        let cable_of = |c: &MixesConfig| c.to_cable().map(|c| c.playback.clone());
        if cable_of(&cfg) != cable_of(&self.cfg) {
            self.cable = None;
            self.cable_state = "waiting";
            self.cable_why = None;
            self.cable_retry = Instant::now();
            self.cable_underruns = 0;
        }
        // The voice: the microphone as one more capture, while the mix goes into a cable.
        let voice = cfg.to_cable().filter(|_| !cfg.microphone.is_empty()).map(|_| super::Channel {
            id: VOICE_ID.to_string(),
            name: if cfg.microphone_name.is_empty() { "Your voice".to_string() } else { cfg.microphone_name.clone() },
            source: Source::Input { id: cfg.microphone.clone() },
            stream: Fader::default(),
            monitor: Fader::default(),
        });
        match voice {
            Some(v) => match self.chans.get_mut(VOICE_ID) {
                Some(chan) if chan.cfg.source == v.source => chan.cfg = v,
                Some(chan) => {
                    self.mixer.remove(VOICE_ID);
                    *chan = Chan::new(v);
                }
                None => {
                    self.chans.insert(VOICE_ID.to_string(), Chan::new(v));
                }
            },
            None => {
                if self.chans.remove(VOICE_ID).is_some() {
                    self.mixer.remove(VOICE_ID);
                }
            }
        }
        for c in &cfg.channels {
            match self.chans.get_mut(&c.id) {
                Some(chan) if chan.cfg.source == c.source => chan.cfg = c.clone(),
                Some(chan) => {
                    self.mixer.remove(&c.id);
                    *chan = Chan::new(c.clone());
                }
                None => {
                    self.chans.insert(c.id.clone(), Chan::new(c.clone()));
                }
            }
        }
        if new_mic {
            // An input that is the new microphone goes out; one held back for
            // being the old microphone is tried again (in `open_due`).
            let now = Instant::now();
            for (id, chan) in &mut self.chans {
                if id.as_str() != VOICE_ID && matches!(&chan.cfg.source, Source::Input { id: dev } if *dev == cfg.microphone) {
                    let why = guard::Refusal::TheMicrophone.message(&chan.cfg.name, &cfg.microphone_name);
                    chan.close("held_back", Some(why));
                    self.mixer.remove(id);
                } else if chan.stream.is_none() {
                    chan.retry_at = now;
                }
            }
        }
        self.cfg = cfg;
        self.next_sessions = Instant::now();
    }

    /// Opens the captures that are due.
    fn open_due(&mut self, now: Instant) {
        let mut procs: Option<Vec<Process>> = None;
        let ids: Vec<String> = self.chans.keys().cloned().collect();
        for id in ids {
            let Some(chan) = self.chans.get_mut(&id) else { continue };
            if chan.stream.is_some() || now < chan.retry_at {
                continue;
            }
            chan.retry_at = now + RETRY;
            let name = chan.cfg.name.clone();
            match chan.cfg.source.clone() {
                Source::App { exe } => {
                    if let Err(r) = guard::check_program(&exe, &[]) {
                        chan.close("failed", Some(r.message(&name, &self.cfg.microphone_name)));
                        continue;
                    }
                    if let Some(why) = app_capture_why(self.build) {
                        chan.close("unsupported", Some(why));
                        chan.retry_at = now + Duration::from_secs(3600);
                        continue;
                    }
                    let procs = procs.get_or_insert_with(processes);
                    let Some(pid) = app_root(procs, &exe).filter(|&pid| guard::may_capture(pid)) else {
                        chan.close("waiting", Some(format!("{name} isn't running")));
                        chan.retry_at = now + APP_CHECK;
                        continue;
                    };
                    match Stream::open_app_for_mix(pid, name.clone()) {
                        Ok((stream, float)) => {
                            tracing::info!(
                                "audio mixes: capturing {name:?} ({exe:?}, process {pid}) as {} on Windows build {} (open question 1)",
                                if float { "32-bit float" } else { "16-bit PCM" },
                                self.build.map_or("unknown".to_string(), |b| b.to_string())
                            );
                            chan.capture = Some(if float { Capture::Float } else { Capture::Pcm16 });
                            chan.pid = Some(pid);
                            self.attach(&id, stream, now);
                        }
                        Err(e) => {
                            tracing::warn!("audio mixes: capturing {name:?} ({exe:?}, process {pid}) failed on build {:?}: {} (open question 1)", self.build, sound_said(&e));
                            let state = if matches!(e, SoundError::Unsupported(_)) { "unsupported" } else { "failed" };
                            chan.close(state, Some(sound_said(&e)));
                            chan.retry_at = now + APP_CHECK;
                        }
                    }
                }
                Source::Output { id: dev } | Source::Input { id: dev } => {
                    let output = matches!(chan.cfg.source, Source::Output { .. });
                    let voice = id == VOICE_ID;
                    if !output && !voice && guard::check_input(&dev, &self.cfg.microphone).is_err() {
                        let why = guard::Refusal::TheMicrophone.message(&name, &self.cfg.microphone_name);
                        chan.close("held_back", Some(why));
                        chan.retry_at = now + Duration::from_secs(3600);
                        continue;
                    }
                    if let Err(r) = guard::check_cable(&dev, self.cfg.to_cable()) {
                        chan.close("held_back", Some(r.message(&name, &self.cfg.microphone_name)));
                        chan.retry_at = now + Duration::from_secs(3600);
                        continue;
                    }
                    let Some(d) = device(&self.enumerator, &dev) else {
                        chan.close("waiting", Some(format!("{name} isn't connected")));
                        continue;
                    };
                    match Stream::open_device(&d, output, true, name.clone()) {
                        Ok(stream) => {
                            tracing::info!("audio mixes: capturing {name:?} ({} Hz, {} channels)", stream.rate, stream.channels);
                            self.attach(&id, stream, now);
                        }
                        Err(e) => {
                            tracing::warn!("audio mixes: capturing {name:?}: {}", sound_said(&e));
                            chan.close("failed", Some(sound_said(&e)));
                        }
                    }
                }
            }
        }
    }

    /// Puts an opened capture into its channel and the mixer.
    fn attach(&mut self, id: &str, stream: Stream, now: Instant) {
        let Some(chan) = self.chans.get_mut(id) else { return };
        let fifo = Fifo::new(stream.rate);
        chan.gains = stereo::gains(usize::from(stream.channels), stream.mask);
        chan.stream = Some(stream);
        chan.fifo = Some(Arc::clone(&fifo));
        chan.state = "running";
        chan.why = None;
        chan.opened_at = Some(now);
        chan.heard = false;
        let (compensation, stream_gain) = chan.gains();
        self.mixer.add(id, fifo, compensation, stream_gain);
    }

    /// Takes every packet the captures have into their FIFOs.
    fn capture(&mut self, now: Instant) {
        for (id, chan) in &mut self.chans {
            let Some(stream) = chan.stream.as_mut() else { continue };
            self.scratch.clear();
            match stream.drain(&mut self.scratch) {
                Ok(()) => {
                    if self.scratch.is_empty() {
                        continue;
                    }
                    let peak = self.scratch.iter().fold(0.0f32, |m, v| m.max(v.abs()));
                    chan.raw_peak = chan.raw_peak.max(peak);
                    if !chan.heard && peak > 0.001 {
                        chan.heard = true;
                        let after = chan.opened_at.map_or(0, |t| now.duration_since(t).as_millis());
                        tracing::info!("audio mixes: first sound from {:?} {after} ms after its capture opened (open question 1)", chan.cfg.name);
                    }
                    self.stereo.clear();
                    stereo::down_mix(&self.scratch, &chan.gains, &mut self.stereo);
                    if let Some(fifo) = &chan.fifo {
                        fifo.push(&self.stereo);
                    }
                }
                Err(e) => {
                    tracing::warn!("audio mixes: {id:?}'s capture stopped: {}", sound_said(&e));
                    let why = match &chan.cfg.source {
                        Source::App { .. } => Some(format!("{}'s capture stopped: {}", chan.cfg.name, sound_said(&e))),
                        _ => Some(format!("{} isn't connected", chan.cfg.name)),
                    };
                    chan.close("waiting", why);
                    self.mixer.remove(id);
                }
            }
        }
    }

    /// Every [`APP_CHECK`]: a program captured that exited (or restarted) is
    /// closed, after noting what its capture did (open question 2).
    fn check_apps(&mut self) {
        let procs = processes();
        let mut closed = Vec::new();
        for (id, chan) in &mut self.chans {
            let (Some(exe), Some(pid)) = (chan.exe().map(str::to_string), chan.pid) else { continue };
            let root = app_root(&procs, &exe);
            if root == Some(pid) {
                continue;
            }
            let mut tail = Vec::new();
            let what = match chan.stream.as_mut().map(|s| s.drain(&mut tail)) {
                Some(Err(e)) => format!("its capture reported an error: {}", sound_said(&e)),
                Some(Ok(())) if tail.is_empty() => "its capture delivered nothing more".to_string(),
                Some(Ok(())) => {
                    let peak = tail.iter().fold(0.0f32, |m, v| m.max(v.abs()));
                    format!("its capture still delivered {} samples (peak {peak:.4})", tail.len())
                }
                None => "it had no capture".to_string(),
            };
            tracing::info!("audio mixes: {:?} (process {pid}) exited or restarted; {what} (open question 2)", chan.cfg.name);
            chan.close("waiting", Some(format!("{} isn't running", chan.cfg.name)));
            chan.retry_at = Instant::now();
            closed.push(id.clone());
        }
        for id in closed {
            self.mixer.remove(&id);
        }
    }

    /// Every [`SESSION_CHECK`] and after a change: who records the microphone,
    /// and each program channel's sessions: its monitor level set (journaled
    /// first), a level the user set in Windows taken as the monitor level, the
    /// compensation and the meters.
    fn sessions(&mut self, now: Instant) {
        let procs = processes();
        self.read_recorders(&procs);
        let all = list_sessions(&self.enumerator, eRender, None, &procs);
        for chan in self.chans.values_mut() {
            if let Source::Output { id: dev } = &chan.cfg.source {
                // Everything that plays there is in its capture: a program in a
                // call among them would send the call back to itself (8.5).
                let playing: Vec<&str> = all.iter().filter(|s| s.endpoint.eq_ignore_ascii_case(dev)).map(|s| s.exe.as_str()).collect();
                let held_for = guard::recorder_on_output(&playing, &self.recorders).map(str::to_string);
                if held_for != chan.held_for {
                    match &held_for {
                        Some(exe) => tracing::info!("audio mixes: {exe:?} records the microphone and plays on {:?}; held out of the stream mix (8.5)", chan.cfg.name),
                        None => tracing::info!("audio mixes: nothing that records the microphone plays on {:?} any more; back in the stream mix", chan.cfg.name),
                    }
                }
                chan.held = held_for.is_some();
                chan.held_for = held_for;
                continue;
            }
            let Some(exe) = chan.exe().map(str::to_string) else { continue };
            let held = guard::check_program(&exe, &self.recorders).is_err();
            if held != chan.held {
                if held {
                    tracing::info!("audio mixes: {:?} records {:?}; held out of the stream mix (8.5)", chan.cfg.name, self.cfg.recorded().1);
                } else {
                    tracing::info!("audio mixes: {:?} no longer records {:?}; back in the stream mix", chan.cfg.name, self.cfg.recorded().1);
                }
                chan.held = held;
            }
            let mine: Vec<&SessionRef> = all.iter().filter(|s| s.exe == exe).collect();
            chan.meters = mine.iter().filter_map(|s| s.meter()).collect();
            let capture = chan.capture.unwrap_or(Capture::Float);
            let want = levels::session_level(chan.cfg.monitor, capture);
            let mut level = None;
            chan.from_windows = None;
            for s in &mine {
                let Some(now_vol) = s.volume() else { continue };
                let entry = lock(&self.shared.journal).find(&s.endpoint, &s.identifier).cloned();
                if let Some(e) = &entry
                    && !now_vol.same(e.set)
                    && (e.set.level - want).abs() <= SAME_LEVEL
                    && !e.set.muted
                {
                    // Moved in Windows' Volume Mixer: the user's level is the
                    // monitor level now (3.7.3); Candela doesn't fight it.
                    chan.from_windows = Some(levels::monitor_from_session(now_vol.level, now_vol.muted));
                    level = level.or(Some(if now_vol.muted { 0.0 } else { now_vol.level }));
                    continue;
                }
                let target = Volume::new(want, false);
                if !now_vol.same(target) {
                    let recorded = lock(&self.shared.journal).record(&exe, &s.endpoint, &s.identifier, now_vol, target);
                    if let Err(e) = recorded {
                        tracing::warn!("audio mixes: not changing {:?}'s level, as the change can't be journaled: {e}", chan.cfg.name);
                        chan.why = Some(format!("Candela can't keep a note of {}'s Windows level ({e}), so it leaves it alone", chan.cfg.name));
                        level = level.or(Some(if now_vol.muted { 0.0 } else { now_vol.level }));
                        continue;
                    }
                    match s.set_volume(target) {
                        Ok(()) => {
                            tracing::info!(
                                "audio mixes: {:?}'s Windows level {:.3}{} → {want:.3} (its monitor level)",
                                chan.cfg.name,
                                now_vol.level,
                                if now_vol.muted { " muted" } else { "" }
                            );
                            if chan.stream.is_some() && !now_vol.muted && now_vol.level > 0.0 && chan.probe.is_none() {
                                let before = chan.history.iter().copied().fold(0.0f32, f32::max);
                                chan.probe = Some(Probe { at: now, from: now_vol.level, to: want, before });
                            }
                        }
                        Err(e) => tracing::warn!("audio mixes: setting {:?}'s level: {}", chan.cfg.name, said(&e)),
                    }
                }
                level = level.or(Some(want));
            }
            chan.session = level.or(Some(want));
        }
        for (id, chan) in &self.chans {
            let (compensation, stream) = chan.gains();
            self.mixer.set_gains(id, compensation, SESSION_RAMP_MS, stream);
        }
    }

    fn read_recorders(&mut self, procs: &[Process]) {
        let mic = self.cfg.recorded().0;
        self.recorders_known = !mic.is_empty() && sessions_readable(&self.enumerator, mic);
        self.recorders = recorders(&self.enumerator, mic, procs);
    }

    /// Whether somebody hears the mix: closes the captures after
    /// [`super::rest::REST_AFTER`] without anybody, opens them again when
    /// somebody is there. Returns whether they run.
    fn listen(&mut self, now: Instant) -> bool {
        let was = self.rest.resting();
        if was && now >= self.next_listen {
            self.next_listen = now + REST_LOOK;
            let procs = processes();
            self.read_recorders(&procs);
        }
        if let Some(rings) = &mut self.rings {
            rings.look(now);
        }
        let ring_read = self.rings.as_ref().is_some_and(|r| r.route != "none");
        let meters = lock(&self.shared.meters_asked).is_some_and(|at| now.saturating_duration_since(at) < METERS_HEARD);
        let heard = Heard::of(ring_read, self.recorders_known.then_some(self.recorders.as_slice()), meters);
        let runs = self.rest.step(heard, now);
        if was == runs {
            if was {
                tracing::info!("audio mixes: somebody hears the stream mix again; its captures open");
                for chan in self.chans.values_mut() {
                    if chan.state == "resting" {
                        chan.state = "waiting";
                        chan.why = None;
                        chan.retry_at = now;
                    }
                }
                if self.cable_state == "resting" {
                    self.cable_state = "waiting";
                    self.cable_why = None;
                }
                self.cable_retry = now;
            } else {
                tracing::info!("audio mixes: nobody has heard the stream mix for 30 s; its captures rest");
                for (id, chan) in &mut self.chans {
                    if chan.stream.is_some() || chan.state == "waiting" {
                        chan.close("resting", Some(RESTING.to_string()));
                        self.mixer.remove(id);
                    }
                }
                if self.cfg.to_cable().is_some() {
                    self.cable = None;
                    self.cable_state = "resting";
                    self.cable_why = Some(RESTING.to_string());
                }
                self.next_listen = now + REST_LOOK;
            }
        }
        runs
    }

    /// Writes the mix into the ring the plugin reads, or, while nobody reads,
    /// runs the mixer at the clock's pace and drops its sound.
    fn pump(&mut self, now: Instant) {
        if self.cfg.to_cable().is_some() {
            self.pump_cable(now);
            return;
        }
        let format = self.rings.as_ref().and_then(Rings::writer).and_then(Writer::microphone);
        let Some((rate, _)) = format else {
            self.idle(now);
            return;
        };
        if self.mixer.rate() != rate {
            tracing::info!("audio mixes: the microphone runs at {rate} Hz; mixing at that rate");
            self.remake_mixer(rate);
        }
        let Some(rings) = &mut self.rings else { return };
        let Some(writer) = rings.writer().copied() else { return };
        let lead = ring::frames_in(ring::TARGET_LEAD_MS, rate);
        if !rings.lead {
            writer.set_rate(rate);
            let fill = writer.fill();
            if fill < lead {
                writer.write_silence((lead - fill) as usize);
            }
            rings.lead = true;
        }
        let fill = writer.fill();
        if fill < lead {
            let ms = ring::frames_in(1, rate).max(1);
            let frames = ((lead - fill).div_ceil(ms) * ms).min(writer.room()) as usize;
            self.buf.resize(frames * MIX_CHANNELS, 0.0);
            self.mixer.render(&mut self.buf);
            writer.write(&self.buf);
        }
        let limiting = if self.mixer.limited() { ring::FLAG_LIMITING } else { 0 };
        writer.set_flags(ring::FLAG_RUNNING | limiting);
        self.idle_at = now;
        self.idle_frames = 0.0;
    }

    /// Plays the mix into the cable, kept [`cable_out::LEAD_MS`] ahead of it;
    /// opens the cable when it is due, and runs the mixer at the clock's pace
    /// while it isn't there.
    fn pump_cable(&mut self, now: Instant) {
        if self.cable.is_none() && now >= self.cable_retry {
            self.cable_retry = now + RETRY;
            let Some((id, name)) = self.cfg.to_cable().map(|c| (c.playback.clone(), c.playback_name.clone())) else { return };
            let opened = match device(&self.enumerator, &id) {
                Some(d) => CableOut::open(&d),
                None => Err(Failure::Gone(format!("{name:?} isn't there (is VB-CABLE installed and enabled?)"))),
            };
            match opened {
                Ok(out) => {
                    tracing::info!("audio mixes: playing the stream mix into {name:?} at {} Hz", out.rate);
                    if self.mixer.rate() != out.rate {
                        self.remake_mixer(out.rate);
                    }
                    self.cable = Some(out);
                    self.cable_state = "running";
                    self.cable_why = None;
                }
                Err(Failure::Gone(why)) => {
                    self.cable_state = "waiting";
                    self.cable_why = Some(why);
                }
                Err(Failure::Refused(why)) => {
                    if self.cable_why.as_deref() != Some(why.as_str()) {
                        tracing::warn!("audio mixes: {why}");
                    }
                    self.cable_state = "failed";
                    self.cable_why = Some(why);
                }
            }
        }
        let Some(out) = &mut self.cable else {
            self.idle(now);
            return;
        };
        let rate = out.rate;
        let written = out.padding().and_then(|padding| {
            if out.started() && padding == 0 {
                self.cable_underruns += 1;
            }
            let lead = ring::frames_in(cable_out::LEAD_MS, rate) as u32;
            if padding < lead {
                let ms = (ring::frames_in(1, rate) as u32).max(1);
                let frames = ((lead - padding).div_ceil(ms) * ms).min(out.room(padding)) as usize;
                self.buf.resize(frames * MIX_CHANNELS, 0.0);
                self.mixer.render(&mut self.buf);
                out.write(&self.buf)?;
            }
            Ok(())
        });
        if let Err(f) = written {
            let (state, why) = match f {
                Failure::Gone(why) => ("waiting", why),
                Failure::Refused(why) => ("failed", why),
            };
            tracing::warn!("audio mixes: playing into the cable stopped: {why}");
            self.cable = None;
            self.cable_state = state;
            self.cable_why = Some(why);
            self.cable_retry = now + RETRY;
        }
        self.idle_at = now;
        self.idle_frames = 0.0;
    }

    /// The cable's part of the status, while the stream mix goes into one.
    fn cable_status(&self) -> Option<CableStatus> {
        self.cfg.to_cable()?;
        let (voice, voice_why) = match self.chans.get(VOICE_ID) {
            None => ("none", None),
            Some(v) if v.state == "running" => ("running", None),
            Some(v) => (if v.state == "failed" { "failed" } else { "waiting" }, v.why.clone()),
        };
        Some(CableStatus {
            state: self.cable_state,
            why: self.cable_why.clone(),
            rate: self.cable.as_ref().map(|c| c.rate),
            voice,
            voice_why,
            lead_ms: f64::from(cable_out::LEAD_MS),
            underruns: self.cable_underruns,
        })
    }

    /// Nobody reads: the mixer runs at the clock's pace for the meters, and
    /// its sound goes nowhere.
    fn idle(&mut self, now: Instant) {
        let step = now.duration_since(self.idle_at).min(MAX_IDLE_STEP);
        self.idle_at = now;
        self.idle_frames += step.as_secs_f64() * f64::from(self.mixer.rate());
        let frames = self.idle_frames.floor();
        if frames < 1.0 {
            return;
        }
        self.idle_frames -= frames;
        self.buf.resize(frames as usize * MIX_CHANNELS, 0.0);
        self.mixer.render(&mut self.buf);
    }

    /// A mixer at `rate`, with every channel in it again.
    fn remake_mixer(&mut self, rate: u32) {
        self.mixer = Mixer::new(rate);
        for (id, chan) in &self.chans {
            if let Some(fifo) = &chan.fifo {
                fifo.clear();
                let (compensation, stream) = chan.gains();
                self.mixer.add(id, Arc::clone(fifo), compensation, stream);
            }
        }
    }

    /// Hands out the status and the meters; checks the captures against
    /// Windows' meters (open question 13) and the level probes (question 3).
    fn publish(&mut self, now: Instant) {
        let states: BTreeMap<String, super::mixer::InputState> =
            self.mixer.take_states().into_iter().map(|s| (s.id.clone(), s)).collect();
        let mix_peak = self.mixer.take_peak();
        {
            let mut peaks = lock(&self.shared.peaks);
            for (id, s) in &states {
                let p = peaks.0.entry(id.clone()).or_insert(0.0);
                *p = p.max(s.peak);
            }
            peaks.1 = peaks.1.max(mix_peak);
        }
        for chan in self.chans.values_mut() {
            let raw = std::mem::take(&mut chan.raw_peak);
            chan.history.push_back(raw);
            while chan.history.len() > 20 {
                chan.history.pop_front();
            }
            let running = chan.stream.is_some() && states.get(&chan.cfg.id).is_some_and(|s| s.running);
            chan.running_since = if running { chan.running_since.or(Some(now)) } else { None };
            if let (Some(since), Some(s)) = (chan.running_since, states.get(&chan.cfg.id))
                && !chan.drift_said
                && now.duration_since(since) >= DRIFT_LOG_AFTER
            {
                chan.drift_said = true;
                tracing::info!("audio mixes: {:?}'s clock runs {:+.0} ppm against the microphone's (open question 14)", chan.cfg.name, s.ppm);
            }
            // Question 13: Windows' meter shows sound, the capture stays silent.
            if chan.stream.is_some() && !chan.meters.is_empty() {
                // SAFETY: COM calls on valid interfaces.
                let meter = chan.meters.iter().filter_map(|m| unsafe { m.GetPeakValue() }.ok()).fold(0.0f32, f32::max);
                if meter > METER_SOUND && raw < CAPTURE_SILENCE {
                    let since = *chan.silent_since.get_or_insert(now);
                    if now.duration_since(since) >= SILENT_FOR && chan.state != "not_recordable" {
                        tracing::warn!("audio mixes: Windows plays {:?}'s sound but its capture stays silent (a call's audio or protected content; open question 13)", chan.cfg.name);
                        chan.state = "not_recordable";
                        chan.why = Some(format!(
                            "Windows plays {}'s sound but doesn't let Candela record it (a call's audio, or protected content)",
                            chan.cfg.name
                        ));
                    }
                } else if raw >= CAPTURE_SILENCE {
                    chan.silent_since = None;
                    if chan.state == "not_recordable" {
                        chan.state = "running";
                        chan.why = None;
                    }
                }
            }
            if let Some(p) = &chan.probe
                && now.duration_since(p.at) >= Duration::from_millis(1500)
            {
                let after = chan.history.iter().rev().take(10).copied().fold(0.0f32, f32::max);
                if p.before > 0.001 {
                    let ratio = after / p.before;
                    tracing::info!(
                        "audio mixes: {:?}'s Windows level went {:.3} → {:.3} (×{:.3}); its captured peak went {:.4} → {:.4} (×{ratio:.3}). ×{:.3} means the capture is taken after the session level, ×1 before it (open question 3)",
                        chan.cfg.name,
                        p.from,
                        p.to,
                        p.to / p.from,
                        p.before,
                        after,
                        p.to / p.from
                    );
                }
                chan.probe = None;
            }
        }
        let channels = self
            .cfg
            .channels
            .iter()
            .map(|c| {
                let chan = self.chans.get(&c.id);
                let s = states.get(&c.id);
                let mut st = ChannelStatus {
                    id: c.id.clone(),
                    state: chan.map_or("waiting", |ch| ch.state),
                    why: chan.and_then(|ch| ch.why.clone()),
                    capture: chan.and_then(|ch| ch.capture).map(|k| match k {
                        Capture::Float => "float32",
                        Capture::Pcm16 => "pcm16",
                    }),
                    session_level: chan.and_then(|ch| ch.session),
                    monitor_from_windows: chan.and_then(|ch| ch.from_windows),
                    ppm: s.map_or(0.0, |s| s.ppm),
                    fill_ms: s.map_or(0.0, |s| s.fill_ms),
                    underruns: s.map_or(0, |s| s.underruns),
                    dropped: s.map_or(0, |s| s.dropped),
                };
                if let Some(ch) = chan
                    && ch.held
                    && st.state == "running"
                {
                    st.state = "held_back";
                    st.why = Some(match &ch.held_for {
                        Some(program) => guard::output_message(&c.name, program, self.cfg.recorded().1),
                        None => guard::Refusal::RecordsMicrophone.message(&c.name, self.cfg.recorded().1),
                    });
                }
                st
            })
            .collect();
        let ring = self.rings.as_ref().map(|r| r.status(self.mixer.limited()));
        let cable = self.cable_status();
        let mut p = lock(&self.shared.published);
        p.ring = ring;
        p.cable = cable;
        p.channels = channels;
    }
}

/// The engine's thread.
fn run(shared: Arc<Shared>, build: Option<u32>) {
    let _com = Com::init();
    let mmcss = Mmcss::join("Pro Audio");
    if mmcss.is_none() {
        tracing::debug!("audio mixes: the mix thread runs without the multimedia scheduler's Pro Audio task");
    }
    // SAFETY: COM is joined on this thread.
    let enumerator: IMMDeviceEnumerator = match unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) } {
        Ok(e) => e,
        Err(e) => {
            lock(&shared.published).problem = Some(format!("the sound devices can't be opened: {}", said(&e)));
            while !shared.stop.load(Ordering::Acquire) {
                std::thread::sleep(Duration::from_millis(200));
            }
            return;
        }
    };
    // What a crash left changed goes back first, apart from the programs that
    // are still channels (they keep Candela's level and their first note).
    {
        let cfg = lock(&shared.cfg).clone();
        let apps: Vec<String> = cfg
            .channels
            .iter()
            .filter_map(|c| match &c.source {
                Source::App { exe } => Some(exe.to_lowercase()),
                _ => None,
            })
            .collect();
        let mut journal = lock(&shared.journal);
        let done = restore_with(&enumerator, &mut journal, &|e| !apps.contains(&e.exe.to_lowercase()));
        if !done.put_back.is_empty() || !done.users_own.is_empty() {
            tracing::info!("audio mixes: levels left changed by an earlier run: put back {:?}, kept the user's {:?}", done.put_back, done.users_own);
        }
    }
    let timer = Timer::every(TICK_MS);
    if timer.is_none() {
        tracing::warn!("audio mixes: no waitable timer; the mix thread wakes on packets and every 2 ms by timeout");
    }
    let now = Instant::now();
    let mut r = Run {
        shared: Arc::clone(&shared),
        enumerator,
        build,
        cfg: MixesConfig::default(),
        chans: BTreeMap::new(),
        mixer: Mixer::new(MIX_RATE),
        rings: None,
        cable: None,
        cable_state: "waiting",
        cable_why: None,
        cable_retry: now,
        cable_underruns: 0,
        recorders: Vec::new(),
        recorders_known: false,
        rest: Rest::default(),
        next_listen: now,
        idle_at: now,
        idle_frames: 0.0,
        buf: Vec::new(),
        scratch: Vec::new(),
        stereo: Vec::new(),
        next_apps: now + APP_CHECK,
        next_sessions: now,
        next_publish: now,
    };
    shared.changed.store(true, Ordering::Release);
    loop {
        let mut handles: Vec<HANDLE> = shared.wake.as_ref().map(Event::handle).into_iter().collect();
        if let Some(t) = &timer {
            handles.push(t.0);
        }
        handles.extend(r.chans.values().filter_map(|c| c.stream.as_ref()?.ready_handle()));
        handles.truncate(64);
        let resting = r.rest.resting();
        if resting
            && let Some(t) = &timer
        {
            handles.retain(|h| *h != t.0);
        }
        let wait = if resting { REST_LOOK.as_millis() as u32 / 5 } else if timer.is_some() { 20 } else { TICK_MS as u32 };
        if handles.is_empty() {
            std::thread::sleep(Duration::from_millis(u64::from(wait)));
        } else {
            // SAFETY: valid handles owned by the timer, the streams and the shared state.
            let _ = unsafe { WaitForMultipleObjects(&handles, false, wait) };
        }
        if shared.stop.load(Ordering::Acquire) {
            break;
        }
        let now = Instant::now();
        if shared.changed.swap(false, Ordering::AcqRel) {
            let cfg = lock(&shared.cfg).clone();
            r.reconcile(cfg);
        }
        let runs = r.listen(now);
        if runs {
            r.open_due(now);
            r.capture(now);
        }
        if now >= r.next_apps {
            r.next_apps = now + APP_CHECK;
            r.check_apps();
        }
        if now >= r.next_sessions {
            r.next_sessions = now + SESSION_CHECK;
            r.sessions(now);
        }
        if runs {
            r.pump(now);
        }
        if now >= r.next_publish {
            r.next_publish = now + PUBLISH;
            r.publish(now);
        }
    }
    // Stopping: the captures go, then every level Candela set goes back.
    r.chans.clear();
    r.rings = None;
    r.cable = None;
    let mut journal = lock(&shared.journal);
    let done = restore_with(&r.enumerator, &mut journal, &|_| true);
    tracing::info!(
        "audio mixes: stopped; levels put back {:?}, the user's kept {:?}, not running (kept in the journal) {:?}",
        done.put_back,
        done.users_own,
        done.not_running
    );
    drop(mmcss);
}

/// The mixes on Windows.
pub struct WindowsEngine {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
    build: Option<u32>,
    /// The first configuration came (what a crash left is put back then).
    started: bool,
}

impl WindowsEngine {
    pub fn new(journal: Option<PathBuf>) -> WindowsEngine {
        let build = windows_build();
        WindowsEngine {
            shared: Arc::new(Shared {
                cfg: Mutex::new(MixesConfig::default()),
                changed: AtomicBool::new(false),
                stop: AtomicBool::new(false),
                wake: Event::new()
                    .inspect_err(|e| tracing::warn!("audio mixes: creating an event: {}", said(e)))
                    .ok(),
                journal: Mutex::new(journal.map_or_else(Journal::in_memory, Journal::open)),
                published: Mutex::new(Published::default()),
                peaks: Mutex::new((BTreeMap::new(), 0.0)),
                meters_asked: Mutex::new(None),
            }),
            thread: None,
            build,
            started: false,
        }
    }

    fn running(&self) -> bool {
        self.thread.as_ref().is_some_and(|t| !t.is_finished())
    }

    fn start(&mut self) {
        self.shared.stop.store(false, Ordering::Release);
        let shared = Arc::clone(&self.shared);
        let build = self.build;
        match std::thread::Builder::new().name("audio-mixes".into()).spawn(move || run(shared, build)) {
            Ok(t) => self.thread = Some(t),
            Err(e) => lock(&self.shared.published).problem = Some(format!("the mix thread can't start: {e}")),
        }
    }

    fn halt(&mut self) {
        if let Some(t) = self.thread.take() {
            self.shared.stop.store(true, Ordering::Release);
            self.shared.wake();
            let _ = t.join();
        }
        *lock(&self.shared.published) = Published::default();
    }
}

impl Engine for WindowsEngine {
    fn apply(&mut self, cfg: &MixesConfig) {
        *lock(&self.shared.cfg) = cfg.clone();
        self.shared.changed.store(true, Ordering::Release);
        self.shared.wake();
        let first = !self.started;
        self.started = true;
        if !cfg.runs() {
            if self.thread.is_some() {
                self.halt();
            } else if first && !lock(&self.shared.journal).entries().is_empty() {
                // No channels, but an earlier run left levels changed: put back
                // on a thread of its own (COM, and not on the caller's).
                let shared = Arc::clone(&self.shared);
                let _ = std::thread::Builder::new().name("audio-mixes-restore".into()).spawn(move || {
                    let mut journal = lock(&shared.journal);
                    let done = with_enumerator(|e| restore_with(e, &mut journal, &|_| true));
                    tracing::info!("audio mixes: levels left changed by an earlier run: {done:?}");
                });
            }
        } else if !self.running() {
            self.thread = None;
            self.start();
        }
    }

    fn status(&mut self) -> EngineStatus {
        let p = lock(&self.shared.published);
        let cfg = lock(&self.shared.cfg);
        let channels = if self.thread.is_some() {
            p.channels.clone()
        } else {
            cfg.channels.iter().map(|c| ChannelStatus { id: c.id.clone(), state: "waiting", ..ChannelStatus::default() }).collect()
        };
        let why = app_capture_why(self.build);
        EngineStatus {
            backend: "windows",
            app_capture: why.is_none(),
            app_capture_why: why,
            build: self.build,
            ring: p.ring.clone().unwrap_or(RingStatus { route: "none", ..RingStatus::default() }),
            channels,
            problem: p.problem.clone(),
            pipewire: None,
            cable: if self.thread.is_some() {
                p.cable.clone()
            } else {
                cfg.to_cable().map(|_| CableStatus { state: "waiting", voice: "none", ..CableStatus::default() })
            },
        }
    }

    fn levels(&mut self) -> Levels {
        *lock(&self.shared.meters_asked) = Some(Instant::now());
        let mut peaks = lock(&self.shared.peaks);
        let (channels, mix) = std::mem::take(&mut *peaks);
        Levels { channels: channels.into_iter().map(|(id, p)| (id, crate::meter(p))).collect(), mix: crate::meter(mix) }
    }

    fn programs(&mut self) -> Vec<Program> {
        let mic = lock(&self.shared.cfg).recorded().0.to_string();
        with_enumerator(|e| {
            let procs = processes();
            let recording = recorders(e, &mic, &procs);
            let mut out: BTreeMap<String, Program> = BTreeMap::new();
            for s in list_sessions(e, eRender, None, &procs) {
                if s.exe.is_empty() || guard::check_program(&s.exe, &[]).is_err() || !guard::may_capture(s.pid) {
                    continue;
                }
                let p = out.entry(s.exe.clone()).or_insert_with(|| Program {
                    name: app_name(&s.exe),
                    records_microphone: recording.contains(&s.exe),
                    exe: s.exe.clone(),
                    playing: false,
                });
                p.playing |= s.active;
                if let Some(n) = &s.name {
                    p.name = n.clone();
                }
            }
            out.into_values().collect()
        })
        .unwrap_or_default()
    }

    fn monitor_now(&mut self, exe: &str) -> Option<Fader> {
        let exe = exe.to_lowercase();
        with_enumerator(|e| {
            let procs = processes();
            let sessions = list_sessions(e, eRender, None, &procs);
            let s = sessions.iter().filter(|s| s.exe == exe).max_by_key(|s| s.active)?;
            let v = s.volume()?;
            Some(levels::monitor_from_session(v.level, v.muted))
        })
        .flatten()
    }

    fn stop(&mut self) {
        self.halt();
    }
}

impl Drop for WindowsEngine {
    fn drop(&mut self) {
        self.halt();
    }
}
