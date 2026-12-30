//! One service per account, and where the tray app and `candela open` find it.
//!
//! - **One per account.** The account's own service (the one with the account's
//!   settings file; one started with `--config` for another file is a setup of its
//!   own) holds a claim while it runs: on Windows a private namespace bounded by the
//!   account's security identifier, which only the account's own processes can make
//!   or open, elevated or not, and which counts across the account's sign-in
//!   sessions; elsewhere a lock on `service.lock` in the Candela data folder, which
//!   only the account can open (mode 0600). A second service of the same account
//!   finds it taken and ends, saying so, before it opens anything. Another account
//!   can't take the claim first and so keep Candela from starting, as it could take
//!   a mutex's name (the claim of 0.1.18 and older, `Global\Candela.Service.<SID>`,
//!   which the service still holds when it can, so those versions see the claim) or
//!   lock a lock file others could open.
//! - **Updates.** An update starts the new version while the old one still holds
//!   the claim: it hands the devices back first. So a start after an update
//!   (`--updated-from`, `--wait-pid`) waits longer for the claim, and for as long as
//!   the version it replaces (`--wait-pid`) still runs, then takes the claim over:
//!   it never stops for want of it while that one is ending, which would leave the
//!   account without a service. On Linux the update replaces the process (same
//!   id); the lock file is closed then (opened close-on-exec), so the new program
//!   takes the claim at once.
//! - **Its address.** The default, 127.0.0.1:7733, may be taken: on a PC with
//!   several Windows accounts each runs a service of its own. Then the service
//!   takes the next free port up to 7743. An address set with `--bind` or in the
//!   settings is used as it is, or not at all.
//! - **Its identity.** A random id, chosen at start, which `GET /api/status`
//!   reports; the instance file has it with the address and the process (see
//!   `instance_file.rs`). Anyone may ask for the id, so the file also has a secret
//!   chosen at start, which only the account can read: `GET /api/status?nonce=…`
//!   answers with the proof of it (HMAC-SHA256), and the tray app and `candela
//!   open` trust a service only when that proof is right. Only then do they send
//!   it the local token (`local_token.rs`), which signs them in.
//!
//! The service listens before it opens any device (see `main.rs`), so one that
//! can't listen stops before it touches anything.

use crate::instance_file::{self, Instance};
use std::io::{self, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// The ports tried after the default one, when it is taken (7734 to 7743).
const MORE_PORTS: u16 = 10;
/// How long a `candela open` waits for the service it started.
const OPEN_TIMEOUT: Duration = Duration::from_secs(15);

/// This process's instance id: 32 hex digits, chosen at random on first use.
pub fn id() -> &'static str {
    static ID: OnceLock<String> = OnceLock::new();
    ID.get_or_init(random_id)
}

/// This run's secret, which only the instance file has (see `instance_file.rs`):
/// 256 random bits from the system's random source as hex, chosen on first use.
/// `None` when that source fails: then the file has none, and clients trust the id
/// as they did before there was one.
pub fn secret() -> Option<&'static str> {
    static SECRET: OnceLock<Option<String>> = OnceLock::new();
    SECRET
        .get_or_init(|| {
            let mut bytes = [0u8; 32];
            getrandom::fill(&mut bytes)
                .inspect_err(|e| tracing::warn!("no secret for the instance file: {e}"))
                .ok()?;
            Some(instance_file::hex(&bytes))
        })
        .as_deref()
}

/// The proof of this run's secret for a status request's `nonce` (see
/// `instance_file.rs`); never the secret itself.
pub fn proof(nonce: &str) -> Option<String> {
    Some(instance_file::proof(secret()?, nonce))
}

/// 128 random bits as hex. Every `RandomState` has hash keys of its own, seeded
/// from the system's random source, so its hashes can't be guessed.
fn random_id() -> String {
    use std::hash::{BuildHasher, Hasher, RandomState};
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    (0..2u8)
        .map(|half| {
            let mut h = RandomState::new().build_hasher();
            h.write_u8(half);
            h.write_u32(std::process::id());
            h.write_u128(nanos);
            format!("{:016x}", h.finish())
        })
        .collect()
}

/// The account's Candela data folder (`%LOCALAPPDATA%\candela` on Windows) is in
/// this folder, with the instance file and the claim's lock.
pub fn local_data() -> Option<PathBuf> {
    dirs::data_local_dir()
}

/// Proof that this is the account's one service (see the module notes), held
/// while it runs.
pub struct Claim(#[allow(dead_code)] Option<imp::Lock>);

/// Another service of this account runs.
#[derive(Debug)]
pub struct Taken;

/// Claims being this account's service, waiting up to `wait` for one that is
/// ending (the version an update replaces). Where the claim can't be made at all,
/// the service runs without it, as it did before there was one.
#[cfg(all(test, not(windows)))]
pub fn claim(local_data: Option<&Path>, wait: Duration) -> Result<Claim, Taken> {
    claim_while(local_data, wait, || false)
}

/// Like [`claim`], and beyond `wait` for as long as `ending` says the holder is still
/// ending (the version an update replaces runs still): the claim is taken over the
/// moment it lets go.
fn claim_while(
    local_data: Option<&Path>,
    wait: Duration,
    mut ending: impl FnMut() -> bool,
) -> Result<Claim, Taken> {
    let start = Instant::now();
    imp::lock(local_data, &mut || start.elapsed() < wait || ending()).map(Claim)
}

/// How long a start waits for a claim another service holds: 2 s for an ordinary
/// start (one that is just ending); 30 s after an update's restart, whose replaced
/// version may still be handing its devices back.
pub(crate) fn grace(after_update: bool) -> Duration {
    Duration::from_secs(if after_update { 30 } else { 2 })
}

/// For the account's own service (`own`), its claim (see the module notes); a run
/// with another settings file has none. When another service of the account runs,
/// says so (`Err`: this run ends). An update's restart (`after_update`) waits longer
/// for the version it replaces, and for as long as `replaced_runs` says that one
/// (whose process it was told) still runs.
pub fn claim_own(
    own: bool,
    local_data: Option<&Path>,
    after_update: bool,
    replaced_runs: impl FnMut() -> bool,
) -> Result<Option<Claim>, Taken> {
    if !own {
        return Ok(None);
    }
    claim_while(local_data, grace(after_update), replaced_runs)
        .map(Some)
        .inspect_err(|_| {
            tracing::info!("{}", already_running(local_data));
        })
}

/// What a second service says when the claim is taken: where the first one is,
/// as far as its instance file tells.
pub fn already_running(local_data: Option<&Path>) -> String {
    match local_data.and_then(instance_file::read) {
        Some(i) => format!(
            "Candela already runs for this account at {} (process {}), so this copy stops.",
            crate::desktop::ui_url(&i.addr.to_string()),
            i.pid
        ),
        None => "Candela already runs for this account, so this copy stops.".to_string(),
    }
}

/// The addresses to listen on, first choice first: `bind`, and unless `strict` the
/// next ports after it.
fn candidates(bind: SocketAddr, strict: bool) -> Vec<SocketAddr> {
    let more = if strict { 0 } else { MORE_PORTS };
    (0..=more)
        .filter_map(|n| bind.port().checked_add(n))
        .map(|port| SocketAddr::new(bind.ip(), port))
        .collect()
}

/// Whether binding failed because another program has the port (Windows answers
/// "access denied" when another account's program does).
pub fn taken(e: &io::Error) -> bool {
    matches!(
        e.kind(),
        io::ErrorKind::AddrInUse | io::ErrorKind::PermissionDenied
    )
}

/// Listens on the first of `addrs` that isn't taken.
fn listen_on(addrs: &[SocketAddr]) -> io::Result<TcpListener> {
    let mut last = io::Error::new(io::ErrorKind::AddrNotAvailable, "no address to listen on");
    for (i, addr) in addrs.iter().enumerate() {
        match TcpListener::bind(addr) {
            Ok(listener) => return Ok(listener),
            Err(e) if taken(&e) && i + 1 < addrs.len() => {
                tracing::info!("{addr} is taken ({e}); trying the next port");
                last = e;
            }
            Err(e) => return Err(e),
        }
    }
    Err(last)
}

/// Listens for the control website and the API at `bind`; unless `strict` (an
/// address set with `--bind` or in the settings), on the next free port up to ten
/// further when that one is taken.
pub fn listen(bind: &str, strict: bool) -> anyhow::Result<TcpListener> {
    use anyhow::Context;
    let listener = match bind.parse::<SocketAddr>() {
        Ok(addr) => {
            let addrs = candidates(addr, strict);
            listen_on(&addrs).with_context(|| match addrs.as_slice() {
                [only] => format!("cannot listen on {only}"),
                [first, .., last] => format!(
                    "cannot listen on {first} or the ports up to {}",
                    last.port()
                ),
                [] => format!("cannot listen on {bind}"),
            })?
        }
        // A host name: as it is.
        Err(_) => TcpListener::bind(bind).with_context(|| format!("cannot listen on {bind}"))?,
    };
    listener.set_nonblocking(true)?;
    Ok(listener)
}

/// The address to reach a listener at: a wildcard means this machine.
pub(crate) fn connect_addr(addr: SocketAddr) -> SocketAddr {
    match addr.ip() {
        IpAddr::V4(ip) if ip.is_unspecified() => {
            SocketAddr::new(Ipv4Addr::LOCALHOST.into(), addr.port())
        }
        IpAddr::V6(ip) if ip.is_unspecified() => {
            SocketAddr::new(Ipv6Addr::LOCALHOST.into(), addr.port())
        }
        _ => addr,
    }
}

/// The instance file while this service runs; deleted when it ends, unless
/// another service has written its own since.
pub struct Published {
    path: PathBuf,
}

/// [`publish`] for the account's own service (its `local_data`; none for a run with
/// another settings file); a file that can't be written is logged.
pub fn publish_own(local_data: Option<&Path>, addr: SocketAddr) -> Option<Published> {
    publish(local_data?, addr)
        .inspect_err(|e| tracing::warn!("cannot write the instance file: {e}"))
        .ok()
}

/// Writes the instance file in `local_data` for this service, listening at
/// `addr`. The file is replaced in one step, so a reader never sees half of it, and
/// never through a link while the service has administrator rights (the folder is
/// the account's own, which its other programs can change; see
/// `candela_games::files`). Only the account may read it: it has the secret.
pub fn publish(local_data: &Path, addr: SocketAddr) -> io::Result<Published> {
    let path = instance_file::path(local_data);
    let instance = Instance {
        id: id().to_string(),
        pid: std::process::id(),
        addr: connect_addr(addr),
        secret: secret().map(str::to_string),
    };
    candela_games::files::write_private(&path, instance.to_json().as_bytes())?;
    Ok(Published { path })
}

impl Drop for Published {
    fn drop(&mut self) {
        let ours = candela_games::files::read_text(&self.path, 1 << 16)
            .ok()
            .and_then(|text| Instance::parse(&text))
            .is_some_and(|i| i.id == id());
        if ours {
            let _ = candela_games::files::remove(&self.path);
        }
    }
}

/// `GET /api/status?nonce=<nonce>` at `addr`, when something answers it with JSON.
fn status_at(addr: SocketAddr, timeout: Duration, nonce: &str) -> Option<serde_json::Value> {
    let mut stream = TcpStream::connect_timeout(&addr, timeout).ok()?;
    stream.set_read_timeout(Some(timeout)).ok()?;
    stream.set_write_timeout(Some(timeout)).ok()?;
    let host = match addr {
        SocketAddr::V6(a) => format!("[{}]:{}", a.ip(), a.port()),
        a => a.to_string(),
    };
    let request =
        format!("GET /api/status?nonce={nonce} HTTP/1.0\r\nHost: {host}\r\nConnection: close\r\n\r\n");
    stream.write_all(request.as_bytes()).ok()?;
    let mut reply = Vec::new();
    let _ = stream.take(1 << 20).read_to_end(&mut reply);
    let text = String::from_utf8_lossy(&reply);
    let (head, body) = text.split_once("\r\n\r\n")?;
    let status_line = head.lines().next()?;
    (status_line.starts_with("HTTP/1.") && status_line.contains(" 200 "))
        .then(|| serde_json::from_str(body).ok())
        .flatten()
}

/// This account's service, where its instance file says it listens, when it
/// answers there as that instance: with its id and the proof of its secret for a
/// fresh nonce (see `instance_file.rs`).
pub fn running(local_data: &Path) -> Option<SocketAddr> {
    let instance = instance_file::read(local_data)?;
    let nonce = instance_file::nonce();
    let status = status_at(instance.addr, Duration::from_millis(800), &nonce)?;
    instance.answered_by(&status, &nonce).then_some(instance.addr)
}

/// `candela open` for the account's own service: starts it in the background
/// unless it runs, then opens its website, wherever its instance file says it is.
/// While another service drives this computer's hardware (another account's, see
/// `hardware_claim.rs`), says so instead of starting one that would stop at once.
pub fn open(local_data: &Path) -> anyhow::Result<()> {
    let addr = match running(local_data) {
        Some(addr) => addr,
        None => {
            if let Some(refusal) = crate::hardware_claim::held_elsewhere() {
                anyhow::bail!("{refusal}");
            }
            crate::desktop::spawn_background(None)?;
            let deadline = Instant::now() + OPEN_TIMEOUT;
            loop {
                if let Some(addr) = running(local_data) {
                    break addr;
                }
                anyhow::ensure!(
                    Instant::now() < deadline,
                    "the service did not start within {} s; see the log at {}",
                    OPEN_TIMEOUT.as_secs(),
                    crate::desktop::log_path().display()
                );
                std::thread::sleep(Duration::from_millis(200));
            }
        }
    };
    // Signed in through a one-time ticket (see local_token.rs): this service has
    // proved it is the account's own, so it may see the token.
    crate::desktop::open_url(&crate::local_token::signed_in_url(addr))
}

/// Windows: the access list of the claim's namespace and of the mutex older
/// versions use, as SDDL: everything for the account, elevated or not, and
/// nothing for anyone else (nothing inherited either).
#[cfg(any(windows, test))]
fn only_the_account(sid: &str) -> String {
    format!("D:P(A;;GA;;;{sid})")
}

#[cfg(windows)]
mod imp {
    use super::{Taken, only_the_account};
    use std::path::Path;
    use std::time::Duration;
    use windows::Win32::Foundation::{
        CloseHandle, E_ACCESSDENIED, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HLOCAL, LocalFree,
        WAIT_ABANDONED, WAIT_OBJECT_0, WAIT_TIMEOUT,
    };
    use windows::Win32::Security::Authorization::{
        ConvertStringSecurityDescriptorToSecurityDescriptorW, ConvertStringSidToSidW, SDDL_REVISION_1,
    };
    use windows::Win32::Security::{PSECURITY_DESCRIPTOR, PSID, SECURITY_ATTRIBUTES};
    use windows::Win32::System::Threading::{
        AddSIDToBoundaryDescriptor, ClosePrivateNamespace, CreateBoundaryDescriptorW, CreateMutexW,
        CreatePrivateNamespaceW, DeleteBoundaryDescriptor, PRIVATE_NAMESPACE_FLAG_DESTROY, ReleaseMutex,
        WaitForSingleObject,
    };
    use windows::core::HSTRING;

    /// The account's claim while the service runs: the private namespace it made
    /// (see [`claim_namespace`]), and the mutex older versions count as the claim,
    /// when it could be taken (owned by this thread, `main`'s). Without the
    /// account's identifier, only that mutex, in this sign-in session.
    pub struct Lock {
        mutex: Option<HANDLE>,
        #[allow(dead_code)]
        namespace: Option<Namespace>,
    }

    impl Drop for Lock {
        fn drop(&mut self) {
            // The namespace goes after the mutex (field order).
            if let Some(mutex) = self.mutex {
                // SAFETY: our own handle; releasing fails harmlessly off its thread.
                unsafe {
                    let _ = ReleaseMutex(mutex);
                    let _ = CloseHandle(mutex);
                }
            }
        }
    }

    /// The mutex's name: in the global namespace, so the account's sign-in
    /// sessions share it, after the account's security identifier.
    pub fn name(sid: Option<&str>) -> String {
        match sid {
            Some(sid) => format!("Global\\Candela.Service.{sid}"),
            None => "Local\\Candela.Service".to_string(),
        }
    }

    /// The name of the account's private namespace: with the account's security
    /// identifier, its boundary (see [`claim_namespace`]).
    const BOUNDARY: &str = "Candela.Service";

    /// Claims being the account's service, trying again every 100 ms while
    /// `keep_waiting`. The claim is the account's private namespace; the mutex older
    /// versions use is taken too, so they see it. Without the account's identifier,
    /// that mutex, in this sign-in session, as before.
    pub fn lock(
        _local_data: Option<&Path>,
        keep_waiting: &mut dyn FnMut() -> bool,
    ) -> Result<Option<Lock>, Taken> {
        let Some(sid) = crate::elevation::account_sid() else {
            return session_mutex(keep_waiting).map(|mutex| mutex.map(|m| Lock { mutex: Some(m), namespace: None }));
        };
        let namespace = claim_namespace(BOUNDARY, &sid, keep_waiting)?;
        let mutex = older_versions_mutex(&sid, keep_waiting);
        Ok((namespace.is_some() || mutex.is_some()).then_some(Lock { mutex, namespace }))
    }

    /// An open private namespace of this process's making, destroyed when dropped
    /// (Windows closes it when the process ends, a crash too).
    pub struct Namespace(HANDLE);

    impl Drop for Namespace {
        fn drop(&mut self) {
            // SAFETY: a namespace this process made.
            unsafe {
                let _ = ClosePrivateNamespace(self.0, PRIVATE_NAMESPACE_FLAG_DESTROY);
            }
        }
    }

    /// Claims the private namespace whose boundary is `boundary` and the account's
    /// identifier `sid`, trying again every 100 ms while `keep_waiting`: making it is
    /// the claim, and it lasts as long as the process holds it. Only a process with
    /// that identifier in its token, this account's, may make it; another account
    /// can't make it first (unlike a mutex's name, which anyone can take). Its access
    /// list lets only the account open it, so nobody else can keep it after the
    /// service ends either. Elevated or not, the account's services see each other's.
    /// A namespace that can't be made at all (Windows refuses for another reason) is
    /// logged, and the service runs without it.
    pub fn claim_namespace(
        boundary: &str,
        sid: &str,
        keep_waiting: &mut dyn FnMut() -> bool,
    ) -> Result<Option<Namespace>, Taken> {
        let parts = Boundary::new(boundary, sid).and_then(|b| Descriptor::new(&only_the_account(sid)).map(|d| (b, d)));
        let (bounds, descriptor) = match parts {
            Ok(parts) => parts,
            Err(e) => {
                tracing::warn!("cannot make sure no other Candela runs for this account: {}", e.message());
                return Ok(None);
            }
        };
        let attributes = descriptor.attributes();
        let alias = HSTRING::from(boundary);
        loop {
            // SAFETY: a live boundary descriptor and security attributes; the handle
            // is kept in `Namespace`.
            let handle = unsafe { CreatePrivateNamespaceW(Some(&attributes), bounds.0.0, &alias) };
            if !handle.is_invalid() {
                return Ok(Some(Namespace(handle)));
            }
            // SAFETY: no preconditions; read right after the call that failed.
            let error = unsafe { GetLastError() };
            if error != ERROR_ALREADY_EXISTS {
                tracing::warn!(
                    "cannot make sure no other Candela runs for this account: {}",
                    windows::core::Error::from(error).message()
                );
                return Ok(None);
            }
            if !keep_waiting() {
                return Err(Taken);
            }
            std::thread::sleep(Duration::from_millis(POLL_MS.into()));
        }
    }

    /// A boundary descriptor (a name and the account's identifier), deleted when
    /// dropped.
    struct Boundary(HANDLE);

    impl Boundary {
        fn new(name: &str, sid: &str) -> windows::core::Result<Self> {
            // SAFETY: the descriptor is kept in `Boundary` (deleted in Drop); the
            // identifier Windows allocates is added (copied) and freed.
            unsafe {
                let handle = CreateBoundaryDescriptorW(&HSTRING::from(name), 0);
                if handle.is_invalid() {
                    return Err(windows::core::Error::from_thread());
                }
                let mut boundary = Self(handle);
                let mut id = PSID::default();
                ConvertStringSidToSidW(&HSTRING::from(sid), &mut id)?;
                let added = AddSIDToBoundaryDescriptor(&mut boundary.0, id);
                let _ = LocalFree(Some(HLOCAL(id.0)));
                added?;
                Ok(boundary)
            }
        }
    }

    impl Drop for Boundary {
        fn drop(&mut self) {
            // SAFETY: a descriptor CreateBoundaryDescriptorW made.
            unsafe { DeleteBoundaryDescriptor(self.0) }
        }
    }

    /// A security descriptor made from SDDL text, freed when dropped.
    struct Descriptor(PSECURITY_DESCRIPTOR);

    impl Descriptor {
        fn new(sddl: &str) -> windows::core::Result<Self> {
            let mut descriptor = PSECURITY_DESCRIPTOR::default();
            // SAFETY: SDDL text in, a descriptor Windows allocates out (freed in Drop).
            unsafe {
                ConvertStringSecurityDescriptorToSecurityDescriptorW(
                    &HSTRING::from(sddl),
                    SDDL_REVISION_1,
                    &mut descriptor,
                    None,
                )?;
            }
            Ok(Self(descriptor))
        }

        /// Attributes that give a new object this descriptor (valid while it lives).
        fn attributes(&self) -> SECURITY_ATTRIBUTES {
            SECURITY_ATTRIBUTES {
                nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: self.0.0,
                bInheritHandle: false.into(),
            }
        }
    }

    impl Drop for Descriptor {
        fn drop(&mut self) {
            // SAFETY: memory ConvertStringSecurityDescriptorToSecurityDescriptorW
            // allocated.
            unsafe {
                let _ = LocalFree(Some(HLOCAL(self.0.0)));
            }
        }
    }

    /// The mutex 0.1.18 and older count as the claim ([`name`]): held too when it
    /// can be, so they see this claim (a rollback starts one while this version
    /// ends), and waited for while `keep_waiting` (the version an update replaces
    /// holds it until it ends). Never counted as taken: another account can make a
    /// mutex of that name first, which is why the namespace is the claim now.
    fn older_versions_mutex(sid: &str, keep_waiting: &mut dyn FnMut() -> bool) -> Option<HANDLE> {
        let descriptor = Descriptor::new(&only_the_account(sid)).ok();
        let attributes = descriptor.as_ref().map(Descriptor::attributes);
        let name = HSTRING::from(name(Some(sid)));
        // SAFETY: a named mutex, made with attributes that live until the call
        // returns; the handle is kept in `Lock` or closed here.
        unsafe {
            let handle = CreateMutexW(attributes.as_ref().map(|a| a as *const _), false, &name).ok()?;
            loop {
                let waited = WaitForSingleObject(handle, POLL_MS);
                if waited == WAIT_OBJECT_0 || waited == WAIT_ABANDONED {
                    return Some(handle);
                }
                if waited != WAIT_TIMEOUT || !keep_waiting() {
                    let _ = CloseHandle(handle);
                    return None;
                }
            }
        }
    }

    /// Without the account's identifier: the mutex `Local\Candela.Service`, which
    /// only this sign-in session can reach, as the claim (trying again every 100 ms
    /// while `keep_waiting`). A holder that ended without letting go (a crash, or a
    /// process that ended first) leaves it abandoned, which counts as free.
    fn session_mutex(keep_waiting: &mut dyn FnMut() -> bool) -> Result<Option<HANDLE>, Taken> {
        let name = HSTRING::from(name(None));
        // SAFETY: a named mutex; the handle is kept in `Lock` or closed here.
        unsafe {
            let handle = match CreateMutexW(None, false, &name) {
                Ok(handle) => handle,
                // Held by the account's service with administrator rights while this
                // one has none (or the other way round): not this one's to open.
                Err(e) if e.code() == E_ACCESSDENIED => return Err(Taken),
                Err(e) => {
                    tracing::warn!(
                        "cannot make sure no other Candela runs for this account: {}",
                        e.message()
                    );
                    return Ok(None);
                }
            };
            loop {
                let waited = WaitForSingleObject(handle, POLL_MS);
                if waited == WAIT_OBJECT_0 || waited == WAIT_ABANDONED {
                    return Ok(Some(handle));
                }
                if waited != WAIT_TIMEOUT || !keep_waiting() {
                    let _ = CloseHandle(handle);
                    return Err(Taken);
                }
            }
        }
    }

    /// How often a taken claim is tried again.
    const POLL_MS: u32 = 100;

    #[cfg(test)]
    mod tests {
        use std::time::{Duration, Instant};

        #[test]
        fn the_mutex_is_the_accounts() {
            assert_eq!(
                super::name(Some("S-1-5-21-1-2-3-1001")),
                r"Global\Candela.Service.S-1-5-21-1-2-3-1001"
            );
            assert_eq!(super::name(None), r"Local\Candela.Service");
        }

        /// The namespace of a boundary of the test's own (not a running Candela's):
        /// a second claim is turned away until the first ends.
        #[test]
        fn a_second_claim_of_the_account_is_turned_away() {
            let sid = crate::elevation::account_sid().expect("this account's identifier");
            let boundary = format!("Candela.Test.{}", std::process::id());
            let first = super::claim_namespace(&boundary, &sid, &mut || false).unwrap().expect("made");
            let start = Instant::now();
            let waited = super::claim_namespace(&boundary, &sid, &mut || start.elapsed() < Duration::from_millis(250));
            assert!(waited.is_err(), "taken");
            assert!(start.elapsed() >= Duration::from_millis(250), "waited for it");
            drop(first);
            let again = super::claim_namespace(&boundary, &sid, &mut || false).unwrap();
            assert!(again.is_some(), "free once the first has ended");
        }

        /// Only a process with the identifier in its token may make the namespace:
        /// this test's process can't make one bounded by the system's identifier, so
        /// another account can't make this account's either.
        #[test]
        fn another_accounts_namespace_cant_be_made() {
            let boundary = format!("Candela.Test.Other.{}", std::process::id());
            let made = super::claim_namespace(&boundary, "S-1-5-18", &mut || false);
            assert!(matches!(made, Ok(None)), "refused, not taken");
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use super::Taken;
    use std::fs::{File, OpenOptions, TryLockError};
    use std::path::Path;
    use std::time::Duration;

    /// The lock file's name in the Candela data folder.
    const LOCK: &str = "service.lock";

    /// The open lock file, locked while held. Opened close-on-exec (Rust's way), so
    /// a program that replaces this process (an update) doesn't inherit it.
    pub struct Lock(#[allow(dead_code)] File);

    #[cfg(all(test, target_os = "linux"))]
    impl Lock {
        pub fn file(&self) -> &File {
            &self.0
        }
    }

    /// Takes the lock, trying again every 100 ms while `keep_waiting`.
    pub fn lock(
        local_data: Option<&Path>,
        keep_waiting: &mut dyn FnMut() -> bool,
    ) -> Result<Option<Lock>, Taken> {
        let Some(dir) = local_data.map(|d| d.join("candela")) else {
            return Ok(None);
        };
        let _ = candela_games::files::make_dir(&dir);
        let mut options = OpenOptions::new();
        options.create(true).write(true).truncate(false);
        // Only the account may open it: another account that could would lock it,
        // and this account's service would never start.
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let path = dir.join(LOCK);
        let file = match candela_games::files::create(&path, &mut options) {
            Ok(f) => f,
            Err(e) => {
                tracing::warn!("cannot make sure no other Candela runs for this account: {e}");
                return Ok(None);
            }
        };
        // The file of an older version, which others could open: no longer.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = file.set_permissions(std::fs::Permissions::from_mode(0o600));
        }
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(Some(Lock(file))),
                Err(TryLockError::WouldBlock) if keep_waiting() => {
                    std::thread::sleep(Duration::from_millis(100));
                }
                Err(TryLockError::WouldBlock) => return Err(Taken),
                Err(TryLockError::Error(e)) => {
                    tracing::warn!("cannot make sure no other Candela runs for this account: {e}");
                    return Ok(None);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("candela-instance-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_run_with_other_settings_neither_claims_nor_publishes() {
        assert!(matches!(claim_own(false, None, false, || true), Ok(None)));
        assert!(publish_own(None, SocketAddr::from(([127, 0, 0, 1], 7741))).is_none());
    }

    #[test]
    fn the_id_is_random_and_stays() {
        let a = id();
        assert_eq!(a.len(), 32);
        assert!(a.bytes().all(|b| b.is_ascii_hexdigit()));
        assert_eq!(id(), a, "one id for the whole run");
        assert_ne!(random_id(), random_id());
    }

    #[test]
    fn the_default_port_gives_way_and_a_chosen_one_does_not() {
        let default: SocketAddr = "127.0.0.1:7733".parse().unwrap();
        let ports: Vec<u16> = candidates(default, false)
            .iter()
            .map(|a| a.port())
            .collect();
        assert_eq!(ports, (7733..=7743).collect::<Vec<_>>());
        assert_eq!(candidates(default, true), [default]);
        // Near the top, as far as there are ports.
        assert_eq!(
            candidates("127.0.0.1:65534".parse().unwrap(), false).len(),
            2
        );
    }

    #[test]
    fn a_taken_port_is_passed_over() {
        // Something else listens on one port: the next one is used.
        let other = TcpListener::bind("127.0.0.1:0").unwrap();
        let taken_addr = other.local_addr().unwrap();
        let free = SocketAddr::from(([127, 0, 0, 1], 0));
        let ours = listen_on(&[taken_addr, free]).unwrap();
        assert_ne!(ours.local_addr().unwrap(), taken_addr);
        // Strictly that address: an error, nothing else is tried.
        let e = listen(&taken_addr.to_string(), true).unwrap_err();
        assert!(format!("{e:#}").contains(&taken_addr.to_string()), "{e:#}");
        assert!(listen_on(&[taken_addr]).is_err());
    }

    #[test]
    fn the_instance_file_is_this_runs_while_it_runs() {
        let local = temp_dir("publish");
        let listener = listen("127.0.0.1:0", true).unwrap();
        let addr = listener.local_addr().unwrap();
        let published = publish(&local, addr).unwrap();
        let file = instance_file::read(&local).unwrap();
        assert_eq!(
            (file.id.as_str(), file.pid, file.addr),
            (id(), std::process::id(), addr)
        );
        // The secret, which only the account can read.
        assert_eq!(file.secret.as_deref(), secret());
        assert_eq!(secret().unwrap().len(), 64);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(instance_file::path(&local)).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        drop(published);
        assert!(
            instance_file::read(&local).is_none(),
            "gone with the service"
        );
        // A wildcard listener is reached on this machine's own address.
        let wild = SocketAddr::from(([0, 0, 0, 0], 7740));
        let published = publish(&local, wild).unwrap();
        assert_eq!(
            instance_file::read(&local).unwrap().addr,
            SocketAddr::from(([127, 0, 0, 1], 7740))
        );
        // Another service's file, written since, stays.
        let theirs = Instance {
            id: "another".into(),
            pid: 1,
            addr,
            secret: None,
        };
        std::fs::write(instance_file::path(&local), theirs.to_json()).unwrap();
        drop(published);
        assert_eq!(instance_file::read(&local), Some(theirs));
        let _ = std::fs::remove_dir_all(&local);
    }

    #[test]
    fn nothing_running_where_the_file_points_is_no_instance() {
        let local = temp_dir("running");
        assert_eq!(running(&local), None);
        // A file left by a service that ended: nothing answers at its address.
        let port = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let stale = Instance {
            id: id().into(),
            pid: 1,
            addr: SocketAddr::from(([127, 0, 0, 1], port)),
            secret: secret().map(str::to_string),
        };
        std::fs::create_dir_all(local.join("candela")).unwrap();
        std::fs::write(instance_file::path(&local), stale.to_json()).unwrap();
        assert_eq!(running(&local), None);
        let _ = std::fs::remove_dir_all(&local);
    }

    /// A server at `listener` that answers `GET /api/status?nonce=…` with
    /// `answer(n, nonce)` as JSON, for requests `n` = 0, 1, …, `count` - 1.
    fn status_server(
        listener: TcpListener,
        count: usize,
        answer: impl Fn(usize, &str) -> serde_json::Value + Send + 'static,
    ) -> std::thread::JoinHandle<()> {
        std::thread::spawn(move || {
            for n in 0..count {
                let (mut conn, _) = listener.accept().unwrap();
                let mut head = Vec::new();
                let mut byte = [0u8; 1];
                while !head.ends_with(b"\r\n\r\n") && conn.read(&mut byte).unwrap() == 1 {
                    head.push(byte[0]);
                }
                let head = String::from_utf8(head).unwrap();
                let nonce = head
                    .split_once("nonce=")
                    .and_then(|(_, rest)| rest.split(' ').next())
                    .unwrap_or_default()
                    .to_string();
                let body = answer(n, &nonce).to_string();
                let reply = format!("HTTP/1.0 200 OK\r\nContent-Length: {}\r\n\r\n{body}", body.len());
                conn.write_all(reply.as_bytes()).unwrap();
            }
        })
    }

    /// `candela open` trusts the service its instance file names only when it
    /// proves it knows the file's secret: a program that took the address and
    /// repeats the id (which `/api/status` gives anyone) is not it.
    #[test]
    fn only_a_service_that_knows_the_secret_is_running() {
        let local = temp_dir("proof");
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let mine = Instance {
            id: "mine".into(),
            pid: 1,
            addr,
            secret: Some("0123456789abcdef".repeat(4)),
        };
        std::fs::create_dir_all(local.join("candela")).unwrap();
        std::fs::write(instance_file::path(&local), mine.to_json()).unwrap();
        let secret = mine.secret.clone().unwrap();
        let seen = instance_file::proof(&secret, "00112233445566778899aabbccddeeff");
        let server = status_server(listener, 4, move |n, nonce| {
            // Every request has a fresh nonce.
            assert!(instance_file::valid_nonce(nonce) && nonce != "00112233445566778899aabbccddeeff", "{nonce}");
            let proof = match n {
                // The service itself.
                0 | 1 => Some(instance_file::proof(&secret, nonce)),
                // Another program that took the address since, and knows the id
                // but not the secret: no proof, or one it saw before.
                2 => None,
                _ => Some(seen.clone()),
            };
            serde_json::json!({ "uptime_s": 1, "instance": "mine", "proof": proof })
        });
        assert_eq!(running(&local), Some(addr));
        assert_eq!(running(&local), Some(addr));
        assert_eq!(running(&local), None);
        assert_eq!(running(&local), None);
        server.join().unwrap();
        let _ = std::fs::remove_dir_all(&local);
    }

    // On Windows the claim is the account's real mutex, which a test must not take
    // from a Candela running there; the lock file is the same rule elsewhere.
    #[cfg(not(windows))]
    #[test]
    fn a_second_service_of_the_account_is_turned_away() {
        let local = temp_dir("claim");
        let first = claim(Some(&local), Duration::ZERO).unwrap();
        assert!(claim(Some(&local), Duration::from_millis(150)).is_err());
        assert!(already_running(Some(&local)).contains("already runs for this account"));
        drop(first);
        // Once the first has ended, the next may run.
        assert!(claim(Some(&local), Duration::ZERO).is_ok());
        let _ = std::fs::remove_dir_all(&local);
    }

    #[cfg(not(windows))]
    #[test]
    fn the_claim_waits_for_one_that_is_ending() {
        let local = temp_dir("claim-wait");
        let first = claim(Some(&local), Duration::ZERO).unwrap();
        let ending = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(200));
            drop(first);
        });
        assert!(claim(Some(&local), Duration::from_secs(10)).is_ok());
        ending.join().unwrap();
        let _ = std::fs::remove_dir_all(&local);
    }

    /// An update's restart: the old version holds the claim while it hands its
    /// devices back, which may take longer than any fixed wait. The new version
    /// waits for as long as the old one runs, then takes the claim over: it never
    /// stops early, which would leave the account without a service. A claim held
    /// by another service of the account (not the replaced one) still sends it away.
    #[cfg(not(windows))]
    #[test]
    fn an_update_restart_waits_for_the_version_it_replaces() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, Ordering};
        let local = temp_dir("successor");
        let grace = Duration::from_millis(100);
        let old = claim(Some(&local), Duration::ZERO).unwrap();
        let old_runs = Arc::new(AtomicBool::new(true));
        // The old version lets go well after the grace, then ends.
        let ending = {
            let old_runs = Arc::clone(&old_runs);
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(600));
                drop(old);
                old_runs.store(false, Ordering::SeqCst);
            })
        };
        // A start that doesn't know of it gives up after its grace.
        let start = Instant::now();
        assert!(claim_while(Some(&local), grace, || false).is_err());
        assert!(start.elapsed() < Duration::from_millis(500));
        // The update's restart waits for it, and takes the claim.
        let new = claim_while(Some(&local), grace, || old_runs.load(Ordering::SeqCst));
        assert!(new.is_ok(), "never stops while the old version ends");
        assert!(start.elapsed() >= Duration::from_millis(550), "{:?}", start.elapsed());
        ending.join().unwrap();
        // Once the old version has ended, a claim someone else holds is theirs.
        let start = Instant::now();
        assert!(claim_while(Some(&local), grace, || old_runs.load(Ordering::SeqCst)).is_err());
        assert!(start.elapsed() < Duration::from_millis(500));
        drop(new);
        let _ = std::fs::remove_dir_all(&local);
    }

    /// Another account that could open the lock file could lock it and keep this
    /// account's service from starting: only the account may (mode 0600), also
    /// where an older version left it open to others.
    #[cfg(unix)]
    #[test]
    fn the_lock_file_is_the_accounts_alone() {
        use std::os::unix::fs::PermissionsExt;
        let local = temp_dir("lock-mode");
        let lock = local.join("candela").join("service.lock");
        let mode = || std::fs::metadata(&lock).unwrap().permissions().mode() & 0o777;
        let held = claim(Some(&local), Duration::ZERO).unwrap();
        assert_eq!(mode(), 0o600);
        drop(held);
        std::fs::set_permissions(&lock, std::fs::Permissions::from_mode(0o644)).unwrap();
        let held = claim(Some(&local), Duration::ZERO).unwrap();
        assert_eq!(mode(), 0o600, "an older version's file");
        drop(held);
        let _ = std::fs::remove_dir_all(&local);
    }

    /// Windows: the claim's namespace (and the mutex older versions use) let the
    /// account in, elevated or not, and nobody else.
    #[test]
    fn the_claims_access_list_is_the_accounts() {
        assert_eq!(only_the_account("S-1-5-21-1-2-3-1001"), "D:P(A;;GA;;;S-1-5-21-1-2-3-1001)");
    }

    #[test]
    fn an_update_restart_waits_longer() {
        assert_eq!(grace(false), Duration::from_secs(2));
        assert_eq!(grace(true), Duration::from_secs(30));
    }

    /// On Linux an update replaces the process (exec, same id): the lock file must
    /// close then, so the new program can take the claim at once.
    #[cfg(target_os = "linux")]
    #[test]
    fn the_claim_does_not_outlive_an_exec() {
        use std::os::fd::AsRawFd;
        let local = temp_dir("cloexec");
        let held = claim(Some(&local), Duration::ZERO).unwrap();
        let fd = held.0.as_ref().expect("a lock file").file().as_raw_fd();
        let info = std::fs::read_to_string(format!("/proc/self/fdinfo/{fd}")).unwrap();
        let flags = info
            .lines()
            .find_map(|l| l.strip_prefix("flags:"))
            .and_then(|f| u32::from_str_radix(f.trim(), 8).ok())
            .unwrap();
        assert_ne!(flags & 0o2_000_000, 0, "O_CLOEXEC: {info}");
        drop(held);
        let _ = std::fs::remove_dir_all(&local);
    }
}
