//! The stream mix's section on the capture plugin's side (Windows): the mix
//! thread, started at locking with the plugin's other threads (`host.rs`) and
//! joined at unlocking. Until it has a ring, it tries every second the ways of
//! docs/protocols/windows-audio-mixes.md, section 3.8.3, in order, and the status
//! says which worked and the last error (section 10.4):
//!
//! 1. **The service's ring.** The service makes it in the signed-in user's
//!    session (`Local\CandelaMix.<guid>`); the plugin opens it by its
//!    session-qualified name for the active console session
//!    (`Session\<n>\CandelaMix.<guid>`) with map read and write access, and
//!    the right to read who made it: a section a low-integrity program made
//!    under that name is refused (`section.rs`). Nobody needs a privilege. "Not
//!    found" means only that the service isn't mixing for this microphone: the
//!    plugin waits and looks again.
//! 2. **Its own ring.** Any other refusal (the engine can't reach the user's
//!    session): the plugin makes the section itself, named without a prefix,
//!    which in the engine's session 0 is global, with the second security
//!    descriptor of section 13.3 (all access for SYSTEM and Local Service, map
//!    read and write for interactive users, medium integrity with no write-up and
//!    no read-up), writes the header, and the service opens it as
//!    `Global\CandelaMix.<guid>`. A section of that name that is there already
//!    is used only when the engine's account owns it (another instance of the
//!    plugin made it).
//! 3. **Neither:** no stream mix; the microphone passes as the effects leave it.
//!
//! Mapped, the header is checked against the size mapped (`mixring::View`) and
//! published to the processing call (`mixin.rs`); it writes the microphone's
//! rate and channels into the header while nobody else owns the ring. Every
//! second it looks again: a header that stays wrong for a few seconds, or a
//! service ring of a console session that isn't the active one any more (another
//! user signed in), is taken back and the steps start again. At unlocking the
//! owner field is given back, and the section is unmapped only after the
//! processing call is out of it.

use crate::host::{Event, Host};
use crate::mixin::Shared;
use crate::mixring::{self, CAPACITY, Geometry, Region, View, at};
use crate::section::{self, windows::READ_CONTROL};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, ERROR_FILE_NOT_FOUND, GetLastError, HANDLE, HLOCAL, INVALID_HANDLE_VALUE, LocalFree,
};
use windows::Win32::Security::Authorization::{ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW};
use windows::Win32::Security::{
    GetSidSubAuthority, GetSidSubAuthorityCount, GetTokenInformation, IsTokenRestricted, LUID_AND_ATTRIBUTES, LookupPrivilegeNameW,
    PSECURITY_DESCRIPTOR, PSID, SE_PRIVILEGE_ENABLED, SECURITY_ATTRIBUTES, TOKEN_INFORMATION_CLASS, TOKEN_MANDATORY_LABEL,
    TOKEN_PRIVILEGES, TOKEN_QUERY, TOKEN_USER, TokenIntegrityLevel, TokenIsAppContainer, TokenPrivileges, TokenUser,
};
use windows::Win32::System::Memory::{
    CreateFileMappingW, FILE_MAP, FILE_MAP_READ, FILE_MAP_WRITE, MEM_COMMIT, MEMORY_BASIC_INFORMATION, MEMORY_MAPPED_VIEW_ADDRESS,
    MapViewOfFile, OpenFileMappingW, PAGE_READWRITE, UnmapViewOfFile, VirtualQuery,
};
use windows::Win32::System::RemoteDesktop::WTSGetActiveConsoleSessionId;
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::core::{HSTRING, PCWSTR, PWSTR};

/// The second descriptor of section 13.3, for the ring the plugin makes itself:
/// the engine can't know the signed-in user, so interactive users get map read
/// and write (0x6); SYSTEM and Local Service all access (0xF001F).
pub const ENGINE_SDDL: &str = "D:P(A;;0xF001F;;;SY)(A;;0xF001F;;;LS)(A;;0x6;;;IU)S:(ML;;NWNR;;;ME)";
/// How often the thread looks.
const EVERY_MS: u32 = 1000;
/// How long a header may stay wrong before the mapping is let go.
const BAD_FOR: Duration = Duration::from_secs(3);

/// Which step of section 3.8.3 reached the ring.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Route {
    /// Step 1: the service's ring in the user's session.
    Session,
    /// Step 2: the plugin's own ring, opened by the service.
    Engine,
}

impl Route {
    fn word(self) -> &'static str {
        match self {
            Route::Session => "session",
            Route::Engine => "engine",
        }
    }
}

/// An open section and its view; unmapped and closed when dropped (only after
/// the processing call gave it back).
struct Mapping {
    handle: HANDLE,
    address: MEMORY_MAPPED_VIEW_ADDRESS,
    region: Region,
    route: Route,
    /// The console session it was opened for (step 1).
    session: u32,
}

impl Drop for Mapping {
    fn drop(&mut self) {
        // SAFETY: our own view and handle, unmapped and closed once, here.
        unsafe {
            let _ = UnmapViewOfFile(self.address);
            let _ = CloseHandle(self.handle);
        }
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

/// An error in the status's words: Windows' code and its message.
fn said(e: &windows::core::Error) -> String {
    format!("0x{:08X} {}", e.code().0 as u32, e.message().trim())
}

/// The audio engine's token, which open question 6 of the description asks the
/// mix thread to report: its integrity level (the label's last part: 0x4000
/// system, 0x3000 high, 0x2000 medium, 0x1000 low), whether it is an
/// AppContainer or a restricted token, its user and its enabled privileges
/// (without "Se" and "Privilege"). Opened for query only, read once.
fn engine_token() -> String {
    let mut token = HANDLE::default();
    // SAFETY: the process's own pseudo handle; an out value of ours.
    if let Err(e) = unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } {
        return format!("token not readable: {}", said(&e));
    }
    let mut parts = Vec::new();
    let integrity = token_info(token, TokenIntegrityLevel).and_then(|buf| {
        // SAFETY: the buffer holds a TOKEN_MANDATORY_LABEL whose SID lies in it.
        unsafe {
            let sid = (*buf.as_ptr().cast::<TOKEN_MANDATORY_LABEL>()).Label.Sid;
            let count = *GetSidSubAuthorityCount(sid);
            (count > 0).then(|| *GetSidSubAuthority(sid, u32::from(count) - 1))
        }
    });
    parts.push(integrity.map_or_else(|| "integrity unknown".to_string(), |rid| format!("integrity 0x{rid:x}")));
    if let Some(buf) = token_info(token, TokenIsAppContainer) {
        // SAFETY: the buffer holds the DWORD asked for.
        let yes = unsafe { *buf.as_ptr().cast::<u32>() } != 0;
        parts.push(format!("app container {}", if yes { "yes" } else { "no" }));
    }
    // SAFETY: our token; true (Ok) when it has restricting SIDs.
    let restricted = unsafe { IsTokenRestricted(token) }.is_ok();
    parts.push(format!("restricted {}", if restricted { "yes" } else { "no" }));
    if let Some(buf) = token_info(token, TokenUser) {
        // SAFETY: the buffer holds a TOKEN_USER whose SID lies in it.
        let sid = unsafe { (*buf.as_ptr().cast::<TOKEN_USER>()).User.Sid };
        parts.push(format!("user {}", sid_text(sid)));
    }
    if let Some(buf) = token_info(token, TokenPrivileges) {
        let mut names = Vec::new();
        // SAFETY: the buffer holds a TOKEN_PRIVILEGES with `PrivilegeCount`
        // entries after its count; each name goes into a buffer of ours.
        unsafe {
            let list = buf.as_ptr().cast::<TOKEN_PRIVILEGES>();
            let first = std::ptr::addr_of!((*list).Privileges).cast::<LUID_AND_ATTRIBUTES>();
            for i in 0..(*list).PrivilegeCount as usize {
                let p = &*first.add(i);
                if p.Attributes.0 & SE_PRIVILEGE_ENABLED.0 == 0 {
                    continue;
                }
                let mut name = [0u16; 64];
                let mut len = name.len() as u32;
                if LookupPrivilegeNameW(PCWSTR::null(), &p.Luid, Some(PWSTR(name.as_mut_ptr())), &mut len).is_ok() {
                    let text = String::from_utf16_lossy(&name[..(len as usize).min(name.len())]);
                    names.push(text.trim_start_matches("Se").trim_end_matches("Privilege").to_string());
                }
            }
        }
        parts.push(format!("privileges {}", if names.is_empty() { "none".to_string() } else { names.join(",") }));
    }
    // SAFETY: opened above, closed once.
    unsafe {
        let _ = CloseHandle(token);
    }
    parts.join("; ")
}

/// A token's information of `class`, in a buffer aligned for its structures;
/// `None` when it can't be read.
fn token_info(token: HANDLE, class: TOKEN_INFORMATION_CLASS) -> Option<Vec<u64>> {
    let mut len = 0u32;
    // SAFETY: asks for the size only.
    let _ = unsafe { GetTokenInformation(token, class, None, 0, &mut len) };
    if len == 0 || len > 64 * 1024 {
        return None;
    }
    let mut buf = vec![0u64; (len as usize).div_ceil(8)];
    // SAFETY: a buffer of ours, at least `len` bytes.
    unsafe { GetTokenInformation(token, class, Some(buf.as_mut_ptr().cast()), len, &mut len) }.ok()?;
    Some(buf)
}

/// A SID as text (`S-1-5-19`), or `?`.
fn sid_text(sid: PSID) -> String {
    let mut text = PWSTR::null();
    // SAFETY: a SID in a buffer of ours; the text Windows allocates is freed below.
    if unsafe { ConvertSidToStringSidW(sid, &mut text) }.is_err() {
        return "?".to_string();
    }
    // SAFETY: the terminated text Windows gave, freed once.
    unsafe {
        let s = text.to_string().unwrap_or_else(|_| "?".to_string());
        let _ = LocalFree(Some(HLOCAL(text.0.cast())));
        s
    }
}

/// Maps all of `handle`'s section for reading and writing; the region is the
/// view's size as Windows reports it.
fn map(handle: HANDLE, route: Route, session: u32) -> windows::core::Result<Mapping> {
    // SAFETY: our open section handle; the whole section.
    let address = unsafe { MapViewOfFile(handle, FILE_MAP(FILE_MAP_READ.0 | FILE_MAP_WRITE.0), 0, 0, 0) };
    if address.Value.is_null() {
        let e = windows::core::Error::from_thread();
        // SAFETY: our handle, closed once.
        unsafe {
            let _ = CloseHandle(handle);
        }
        return Err(e);
    }
    let mut info = MEMORY_BASIC_INFORMATION::default();
    // SAFETY: the view just mapped; a structure of ours of the size given.
    let got = unsafe { VirtualQuery(Some(address.Value), &mut info, size_of::<MEMORY_BASIC_INFORMATION>()) };
    // Only committed memory is there to read: a section made with SEC_RESERVE has
    // a size but no pages behind it, and touching it ends the process.
    let len = if got == 0 || info.State != MEM_COMMIT { 0 } else { info.RegionSize };
    // SAFETY: the view is `len` bytes, mapped read-write until the mapping drops;
    // its base is aligned to the allocation granularity.
    let region = unsafe { Region::new(address.Value.cast(), len) };
    let Some(region) = region else {
        // SAFETY: as in Mapping's drop.
        unsafe {
            let _ = UnmapViewOfFile(address);
            let _ = CloseHandle(handle);
        }
        return Err(windows::core::Error::new(windows::core::HRESULT(0x8007_0018u32 as i32), "the section is smaller than a ring"));
    };
    Ok(Mapping { handle, address, region, route, session })
}

/// Step 1: the service's ring, by the session-qualified name.
fn open_service(endpoint: &str, session: u32) -> windows::core::Result<Mapping> {
    let name = mixring::session_name(session, endpoint).unwrap_or_default();
    // SAFETY: a terminated name; map read and write access, and the right to
    // read who made it.
    let handle = unsafe { OpenFileMappingW(FILE_MAP_READ.0 | FILE_MAP_WRITE.0 | READ_CONTROL, false, &HSTRING::from(name)) }?;
    // The user's session is where any of the user's programs may have taken
    // the name first. The engine can't know the user, so any owner passes, but
    // not a section a low-integrity program made.
    expected(handle, None)?;
    map(handle, Route::Session, session)
}

/// Closes `handle` and refuses it unless its section's maker is one Candela
/// expects (`section.rs`).
fn expected(handle: HANDLE, owners: Option<&[&str]>) -> windows::core::Result<()> {
    let checked = section::windows::maker(handle).and_then(|m| m.check(owners));
    checked.map_err(|why| {
        // SAFETY: our handle, closed once.
        unsafe {
            let _ = CloseHandle(handle);
        }
        // Access denied, in the refusal's words.
        windows::core::Error::new(windows::core::HRESULT(0x8007_0005u32 as i32), why)
    })
}

/// Step 2: the plugin's own ring, without a prefix, with [`ENGINE_SDDL`]; its
/// header written when the section is new (another instance may have made it).
fn make_own(endpoint: &str) -> windows::core::Result<Mapping> {
    let name = mixring::ring_name(endpoint).unwrap_or_default();
    let descriptor = Descriptor::new(ENGINE_SDDL)?;
    let attributes = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: descriptor.0.0,
        bInheritHandle: false.into(),
    };
    let bytes = Geometry::STANDARD.bytes() as u32;
    // SAFETY: a section backed by the page file, with our attributes, which
    // outlive the call.
    let handle = unsafe { CreateFileMappingW(INVALID_HANDLE_VALUE, Some(&attributes), PAGE_READWRITE, 0, bytes, &HSTRING::from(name)) }?;
    // SAFETY: read right after the call that set it.
    let existed = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    if existed {
        // Another instance of the plugin made it, in the audio engine like this
        // one: owned by the engine's account. Anything else took the name.
        let own = section::windows::own_sids();
        let mut owners: Vec<&str> = own.iter().map(String::as_str).collect();
        owners.extend([section::SYSTEM, section::LOCAL_SERVICE]);
        expected(handle, Some(&owners))?;
    }
    let mapping = map(handle, Route::Engine, 0)?;
    if !existed {
        mixring::create_header(&mapping.region, CAPACITY);
    }
    Ok(mapping)
}

/// The steps in order: the mapping, or the error to report.
fn reach(endpoint: &str) -> Result<Mapping, String> {
    if mixring::ring_name(endpoint).is_none() {
        return Err("the microphone's endpoint has no GUID".to_string());
    }
    // SAFETY: a plain query.
    let session = unsafe { WTSGetActiveConsoleSessionId() };
    if session == u32::MAX {
        return Err("nobody is signed in at the console".to_string());
    }
    let first = match open_service(endpoint, session) {
        Ok(m) => return Ok(m),
        Err(e) => e,
    };
    if first.code() == ERROR_FILE_NOT_FOUND.to_hresult() {
        return Err(format!("{}: Candela isn't mixing for this microphone", said(&first)));
    }
    match make_own(endpoint) {
        Ok(m) => Ok(m),
        Err(second) => Err(format!("opening the service's ring: {}; making one: {}", said(&first), said(&second))),
    }
}

/// Publishes `mapping`'s ring if its header is good; writes the microphone's
/// format while nobody owns it.
fn publish(shared: &Shared, mapping: &Mapping, rate: u32, channels: u32) -> Result<(), String> {
    let view = View::check(mapping.region).map_err(|e| format!("the ring has {}", e.word()))?;
    let r = view.region();
    let owner = r.load64(at::OWNER, Ordering::Acquire);
    if owner == 0 || owner == shared.token {
        r.store32(at::MIC_RATE, rate, Ordering::Relaxed);
        r.store32(at::MIC_CHANNELS, channels, Ordering::Release);
    }
    drop(shared.publish(Box::new(view)));
    Ok(())
}

/// Takes the ring back from the processing call, gives the owner field back and
/// unmaps it.
fn let_go(shared: &Shared, mapping: Mapping) {
    if let Some(view) = shared.withdraw() {
        mixring::release_owner(&view, shared.token);
    }
    drop(mapping);
}

/// The mix thread for a lock of microphone `endpoint` at `rate` with `channels`
/// channels, in `host`.
pub fn spawn(host: &mut Host, shared: Arc<Shared>, endpoint: String, rate: u32, channels: u32) {
    host.spawn("candela-apo mix", move |stop, wake| run(&shared, &endpoint, rate, channels, stop, wake));
}

fn run(shared: &Shared, endpoint: &str, rate: u32, channels: u32, stop: &AtomicBool, wake: Option<&Event>) {
    shared.set_engine(&engine_token());
    let mut mapped: Option<Mapping> = None;
    let mut bad_since: Option<Instant> = None;
    while !stop.load(Ordering::SeqCst) {
        match mapped.take() {
            None => match reach(endpoint) {
                Ok(m) => match publish(shared, &m, rate, channels) {
                    Ok(()) => {
                        shared.set_reach(m.route.word(), "");
                        bad_since = None;
                        mapped = Some(m);
                    }
                    // Not finished yet (another instance is making it), or wrong:
                    // let go, try again.
                    Err(why) => shared.set_reach("none", &why),
                },
                Err(why) => shared.set_reach("none", &why),
            },
            Some(m) => {
                // SAFETY: a plain query.
                let session = unsafe { WTSGetActiveConsoleSessionId() };
                let moved = m.route == Route::Session && session != m.session;
                let bad = View::check(m.region).is_err();
                bad_since = if bad { bad_since.or(Some(Instant::now())) } else { None };
                if moved || bad_since.is_some_and(|t| t.elapsed() >= BAD_FOR) {
                    let why = if moved { "another user signed in at the console" } else { "the ring's header went wrong" };
                    let_go(shared, m);
                    shared.set_reach("none", why);
                    bad_since = None;
                } else {
                    mapped = Some(m);
                }
            }
        }
        match wake {
            Some(w) => {
                w.wait(EVERY_MS);
            }
            None => std::thread::sleep(Duration::from_millis(u64::from(EVERY_MS))),
        }
    }
    if let Some(m) = mapped {
        let_go(shared, m);
    }
}
