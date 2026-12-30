//! One service per computer drives the hardware.
//!
//! The claim in `instance.rs` keeps an account to one service. But with fast user
//! switching (or a second sign-in on Linux) two accounts can each run a service of
//! their own, and both would drive the same pump, fan hub and lights. So the
//! service that drives the hardware also holds a claim for the whole computer, and
//! a second one, of whatever account, stops before it opens anything, saying which
//! account and process hold it as far as that can be told. It isn't started again
//! by itself: once the other one ends, starting Candela again takes over.
//!
//! - **Windows:** the mutex `Global\Candela.Hardware`, which every sign-in session
//!   shares. Its access list lets everyone wait for it and take it (and read who
//!   made it), nothing more, so the services of other accounts, elevated or not,
//!   can take it when it is free, and nobody can change its access list. It names
//!   the account that made it as its owner, which is how a second service tells who
//!   holds it. A service that ends, a crash too, lets go of it (Windows releases a
//!   mutex whose holder ended: abandoned counts as free).
//! - **Elsewhere:** a lock (`flock`) on `/tmp/candela-hardware.lock`, which every
//!   account can open to read (mode 0644; reading is enough to lock it). The
//!   system lets go of the lock when the process ends, a crash too; the file itself
//!   says nothing and may stay. On Linux the kernel's list of locks
//!   (`/proc/locks`) tells which process holds it, and so which account.
//!
//! Neither is a file of process ids that could outlive its process. Either can be
//! taken first by a program of another account that isn't Candela (the mutex's
//! name, or the lock file made unreadable): then Candela doesn't drive the
//! hardware and says so, which is the safe side. Where the claim can't be made at
//! all (Windows refuses for another reason, `/tmp` can't be written), the service
//! runs without it, as it did before there was one, and logs why.

use std::time::{Duration, Instant};

/// The claim on this computer's hardware, held while the service runs.
pub struct HardwareClaim(#[allow(dead_code)] Option<imp::Lock>);

/// Why this service must not drive the hardware.
#[derive(Debug, Clone, PartialEq)]
pub enum Refused {
    /// Another service holds the claim; who, as far as can be told.
    Held(Holder),
    /// The claim's lock file (or name) is there but can't be used: something else
    /// made it, so it can't be told whether another Candela runs.
    Unusable(String),
}

/// Who holds the claim, as far as the system tells.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Holder {
    /// The account's name (`DOMAIN\name` on Windows).
    pub account: Option<String>,
    /// Whether it is this account.
    pub this_account: bool,
    /// The holder's process.
    pub pid: Option<u32>,
}

/// Claims this computer's hardware for this service, waiting up to `wait` for a
/// service that is ending, and beyond it for as long as `ending` says (the version
/// an update replaces still runs: see `instance::claim_own`). `Err`: another
/// service drives the hardware, and this one must stop before it opens anything.
pub fn claim(wait: Duration, ending: impl FnMut() -> bool) -> Result<HardwareClaim, Refused> {
    claim_at(imp::NAME, wait, ending)
}

fn claim_at(name: &str, wait: Duration, mut ending: impl FnMut() -> bool) -> Result<HardwareClaim, Refused> {
    let start = Instant::now();
    imp::lock(name, &mut || start.elapsed() < wait || ending()).map(HardwareClaim)
}

/// [`claim`] for the service's start: when it is refused, says why in the log. A
/// rescue of the emergency service that holds the claim ([`rescue_runs`]) is waited
/// for, up to [`RESCUE_WAIT`], instead of stopping.
pub fn claim_for_service(after_update: bool, replaced_runs: impl FnMut() -> bool) -> Result<HardwareClaim, Refused> {
    claim_waiting_for_rescue((imp::NAME, imp::RESCUE), crate::instance::grace(after_update), RESCUE_WAIT, replaced_runs)
        .inspect_err(|refused| tracing::warn!("{}", refusal(refused)))
}

fn claim_waiting_for_rescue(
    (name, mark): (&str, &str),
    wait: Duration,
    rescue_wait: Duration,
    mut replaced_runs: impl FnMut() -> bool,
) -> Result<HardwareClaim, Refused> {
    let start = Instant::now();
    let mut said = false;
    let mut rescued = || {
        let runs = start.elapsed() < rescue_wait && rescue_runs_at(mark);
        if runs && !said {
            tracing::info!("Candela's emergency service is rescuing the fans: waiting for it");
            said = true;
        }
        runs
    };
    claim_at(name, wait, || replaced_runs() || rescued())
}

/// Whether another service drives this computer's hardware now, and if so what a
/// new one would say (`candela open`, before it starts one that would stop at
/// once). Takes the claim for a moment when it is free. A rescue of the emergency
/// service isn't a service: a new one waits for it.
pub fn held_elsewhere() -> Option<String> {
    held_elsewhere_at((imp::NAME, imp::RESCUE))
}

fn held_elsewhere_at((name, mark): (&str, &str)) -> Option<String> {
    let refused = claim_at(name, Duration::ZERO, || false).err()?;
    (!rescue_runs_at(mark)).then(|| refusal(&refused))
}

/// How long a starting service waits for a rescue that holds the claim.
pub const RESCUE_WAIT: Duration = Duration::from_secs(120);

/// The mark of a rescue that runs: held while it runs, taken before the claim and
/// let go of after it (drop the claim first), so a service that starts meanwhile
/// waits for it rather than taking it for another service.
pub struct RescueMark(#[allow(dead_code)] Option<imp::Lock>);

/// Marks a rescue as running (another one running meanwhile is waited for, a few
/// seconds at most: then the claim decides). Without the mark (it can't be made),
/// the rescue still runs: a service that starts meanwhile then stops as for another.
pub fn mark_rescue() -> RescueMark {
    mark_rescue_at(imp::RESCUE)
}

fn mark_rescue_at(mark: &str) -> RescueMark {
    let start = Instant::now();
    RescueMark(imp::lock(mark, &mut || start.elapsed() < Duration::from_secs(5)).ok().flatten())
}

/// Whether a rescue holds the mark `mark` now. Takes it for a moment when it is free.
fn rescue_runs_at(mark: &str) -> bool {
    matches!(imp::lock(mark, &mut || false), Err(Refused::Held(_)))
}

/// What a service that may not drive the hardware says.
pub fn refusal(refused: &Refused) -> String {
    const WHY: &str = "two services would fight over the same fans, pumps and lights";
    match refused {
        Refused::Held(holder) => {
            let process = holder.pid.map(|pid| format!(" (process {pid})")).unwrap_or_default();
            let who = match (&holder.account, holder.this_account) {
                (_, true) => format!("Another Candela of this account{process}"),
                (Some(account), false) => format!("Candela of the account {account:?}{process}"),
                (None, false) => format!("Another Candela on this computer{process}, of another account,"),
            };
            format!(
                "{who} already drives this computer's devices, so this copy stops: {WHY}. \
                 Quit it there (or sign that account out), then start Candela again."
            )
        }
        Refused::Unusable(why) => format!(
            "Candela can't make sure it is the only one driving this computer's devices ({why}), \
             so it stops: {WHY}."
        ),
    }
}

#[cfg(windows)]
mod imp {
    use super::{Holder, Refused};
    use windows::Win32::Foundation::{
        CloseHandle, E_ACCESSDENIED, ERROR_SUCCESS, HANDLE, HLOCAL, LocalFree, WAIT_ABANDONED, WAIT_OBJECT_0,
        WAIT_TIMEOUT,
    };
    use windows::Win32::Security::Authorization::{
        ConvertStringSecurityDescriptorToSecurityDescriptorW, ConvertStringSidToSidW, GetSecurityInfo,
        SDDL_REVISION_1, SE_KERNEL_OBJECT,
    };
    use windows::Win32::Security::{
        EqualSid, LookupAccountSidW, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, SECURITY_ATTRIBUTES,
        SID_NAME_USE,
    };
    use windows::Win32::System::Threading::{CreateMutexExW, ReleaseMutex, WaitForSingleObject};
    use windows::core::{HSTRING, PWSTR};

    /// The mutex's name: in the global namespace, which every sign-in session
    /// shares.
    pub const NAME: &str = r"Global\Candela.Hardware";
    /// The rescue's mark ([`super::RescueMark`]), the same way.
    pub const RESCUE: &str = r"Global\Candela.Hardware.Rescue";

    /// What every account may do with the mutex: wait for it (`SYNCHRONIZE`),
    /// release it once held (`MUTEX_MODIFY_STATE`) and read who made it
    /// (`READ_CONTROL`). Not change its access list or owner.
    const ACCESS: u32 = 0x0010_0000 | 0x0000_0001 | 0x0002_0000;

    /// How often a taken claim is tried again.
    const POLL_MS: u32 = 100;

    /// The held mutex (owned by the thread that took it, `main`'s).
    pub struct Lock(HANDLE);

    impl Drop for Lock {
        fn drop(&mut self) {
            // SAFETY: our own handle; releasing fails harmlessly off its thread
            // (Windows then releases it when the process ends).
            unsafe {
                let _ = ReleaseMutex(self.0);
                let _ = CloseHandle(self.0);
            }
        }
    }

    /// Takes the mutex `name`, trying again every 100 ms while `keep_waiting`.
    pub fn lock(name: &str, keep_waiting: &mut dyn FnMut() -> bool) -> Result<Option<Lock>, Refused> {
        let sid = crate::elevation::account_sid();
        let descriptor = Descriptor::new(&super::access_list(sid.as_deref()));
        let descriptor = match descriptor {
            Ok(d) => d,
            Err(e) => {
                tracing::warn!("cannot make sure no other Candela drives this computer's devices: {}", e.message());
                return Ok(None);
            }
        };
        let attributes = descriptor.attributes();
        let name = HSTRING::from(name);
        // SAFETY: a named mutex, made with attributes that live until the call
        // returns; the handle is kept in `Lock` or closed here.
        unsafe {
            let handle = match CreateMutexExW(Some(&attributes), &name, 0, ACCESS) {
                Ok(handle) => handle,
                // Made by a program that doesn't let others in: not Candela's.
                Err(e) if e.code() == E_ACCESSDENIED => {
                    return Err(Refused::Unusable(format!(
                        "another program took the name {NAME} and doesn't let this account use it"
                    )));
                }
                Err(e) => {
                    tracing::warn!(
                        "cannot make sure no other Candela drives this computer's devices: {}",
                        e.message()
                    );
                    return Ok(None);
                }
            };
            loop {
                let waited = WaitForSingleObject(handle, POLL_MS);
                if waited == WAIT_OBJECT_0 || waited == WAIT_ABANDONED {
                    return Ok(Some(Lock(handle)));
                }
                if waited != WAIT_TIMEOUT || !keep_waiting() {
                    let holder = holder(handle, sid.as_deref());
                    let _ = CloseHandle(handle);
                    return Err(Refused::Held(holder));
                }
            }
        }
    }

    /// Who made the mutex (its owner): the account of the service that holds it,
    /// unless that one took it over from another that has ended since.
    fn holder(handle: HANDLE, own_sid: Option<&str>) -> Holder {
        let mut holder = Holder::default();
        // SAFETY: the owner Windows reads points into the descriptor it allocates,
        // which is freed after the owner has been used; buffers of the sizes passed.
        unsafe {
            let mut owner = PSID::default();
            let mut descriptor = PSECURITY_DESCRIPTOR::default();
            let read = GetSecurityInfo(
                handle,
                SE_KERNEL_OBJECT,
                OWNER_SECURITY_INFORMATION,
                Some(&mut owner),
                None,
                None,
                None,
                Some(&mut descriptor),
            );
            if read != ERROR_SUCCESS || owner.0.is_null() {
                return holder;
            }
            if let Some(own) = own_sid {
                let mut own_id = PSID::default();
                if ConvertStringSidToSidW(&HSTRING::from(own), &mut own_id).is_ok() {
                    holder.this_account = EqualSid(owner, own_id).is_ok();
                    let _ = LocalFree(Some(HLOCAL(own_id.0)));
                }
            }
            let mut name = [0u16; 256];
            let mut domain = [0u16; 256];
            let (mut name_len, mut domain_len) = (name.len() as u32, domain.len() as u32);
            let mut kind = SID_NAME_USE::default();
            if LookupAccountSidW(
                None,
                owner,
                Some(PWSTR(name.as_mut_ptr())),
                &mut name_len,
                Some(PWSTR(domain.as_mut_ptr())),
                &mut domain_len,
                &mut kind,
            )
            .is_ok()
            {
                let name = String::from_utf16_lossy(&name[..name_len as usize]);
                let domain = String::from_utf16_lossy(&domain[..domain_len as usize]);
                holder.account = Some(if domain.is_empty() { name } else { format!("{domain}\\{name}") });
            }
            let _ = LocalFree(Some(HLOCAL(descriptor.0)));
        }
        holder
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

    #[cfg(test)]
    mod tests {
        use super::super::Refused;
        use std::time::{Duration, Instant};

        /// A mutex of the test's own (not a running Candela's): a second claim is
        /// turned away, naming this account, until the first ends.
        #[test]
        fn a_second_claim_on_the_computer_is_turned_away() {
            let name = format!(r"Global\Candela.Test.Hardware.{}", std::process::id());
            let first = super::lock(&name, &mut || false).unwrap().expect("made");
            // Taken on another thread, as a second service would (a mutex is the
            // thread's that holds it).
            let second = std::thread::spawn({
                let name = name.clone();
                move || {
                    let start = Instant::now();
                    let refused = super::lock(&name, &mut || start.elapsed() < Duration::from_millis(250)).err();
                    (refused, start.elapsed())
                }
            })
            .join()
            .unwrap();
            match second {
                (Some(Refused::Held(holder)), waited) => {
                    assert!(holder.this_account, "{holder:?}");
                    assert!(waited >= Duration::from_millis(250), "waited for it");
                }
                other => panic!("not refused: {other:?}"),
            }
            drop(first);
            let again = std::thread::spawn(move || super::lock(&name, &mut || false).map(|l| l.is_some()))
                .join()
                .unwrap();
            assert_eq!(again, Ok(true), "free once the first has ended");
        }
    }
}

/// Windows: the mutex's security descriptor as SDDL: owned by the account that
/// makes it (so a second service can tell whose it is; an elevated process would
/// otherwise make the Administrators group its owner), and everyone may wait for
/// it, release it and read it, nothing more (nothing inherited either).
#[cfg(any(windows, test))]
fn access_list(sid: Option<&str>) -> String {
    let owner = sid.map(|sid| format!("O:{sid}")).unwrap_or_default();
    format!("{owner}D:P(A;;0x120001;;;WD)")
}

#[cfg(not(windows))]
mod imp {
    use super::{Holder, Refused};
    use std::fs::{File, OpenOptions, TryLockError};
    use std::io;
    use std::path::Path;
    use std::time::Duration;

    /// The lock file: in `/tmp`, which every account can write to and which is
    /// the same for all of them.
    pub const NAME: &str = "/tmp/candela-hardware.lock";
    /// The rescue's mark ([`super::RescueMark`]), the same way (its name starts with
    /// the claim's, so a test copy with a lock of its own has a mark of its own).
    pub const RESCUE: &str = "/tmp/candela-hardware.lock.rescue";

    /// The open lock file, locked while held. Opened close-on-exec (Rust's way),
    /// so a program that replaces this process (an update) doesn't inherit it.
    pub struct Lock(#[allow(dead_code)] File);

    /// Takes the lock on the file at `path`, trying again every 100 ms while
    /// `keep_waiting`.
    pub fn lock(path: &str, keep_waiting: &mut dyn FnMut() -> bool) -> Result<Option<Lock>, Refused> {
        let path = Path::new(path);
        let file = match open(path) {
            Ok(Some(file)) => file,
            Ok(None) => return Ok(None),
            Err(refused) => return Err(refused),
        };
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(Some(Lock(file))),
                Err(TryLockError::WouldBlock) if keep_waiting() => {
                    std::thread::sleep(Duration::from_millis(100));
                }
                Err(TryLockError::WouldBlock) => return Err(Refused::Held(holder(&file))),
                Err(TryLockError::Error(e)) => {
                    tracing::warn!("cannot make sure no other Candela drives this computer's devices: {e}");
                    return Ok(None);
                }
            }
        }
    }

    /// Opens the lock file to read, making it (readable by everyone) when there is
    /// none. One that is there must be a plain file everyone can read: a link, or
    /// one another account made unreadable, is refused (`Err`), as it would keep
    /// the services from seeing each other. One that can't be made at all (`/tmp`
    /// can't be written): `None`, and the service runs without the claim.
    fn open(path: &Path) -> Result<Option<File>, Refused> {
        // Twice at most: another service may make the file between the two steps.
        for _ in 0..2 {
            match std::fs::symlink_metadata(path) {
                Ok(meta) if !meta.file_type().is_file() => {
                    return Err(Refused::Unusable(format!(
                        "{} is not a plain file{}; an administrator can delete it",
                        path.display(),
                        owned_by(&meta)
                    )));
                }
                Ok(meta) => {
                    // Not made here: opened as it is (Linux refuses to open another
                    // account's file in /tmp with the flag that makes one).
                    return match File::open(path) {
                        Ok(file) => Ok(Some(file)),
                        Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                        Err(e) => Err(Refused::Unusable(format!(
                            "{} can't be opened{}: {e}; an administrator can delete it",
                            path.display(),
                            owned_by(&meta)
                        ))),
                    };
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => {
                    tracing::warn!("cannot make sure no other Candela drives this computer's devices: {e}");
                    return Ok(None);
                }
            }
            let mut options = OpenOptions::new();
            // Never through a link someone put there meanwhile (a new file only).
            options.read(true).write(true).create_new(true);
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o644);
            match options.open(path) {
                Ok(file) => {
                    // Readable by every account, whatever this process's umask.
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::PermissionsExt;
                        let _ = file.set_permissions(std::fs::Permissions::from_mode(0o644));
                    }
                    return Ok(Some(file));
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => {
                    tracing::warn!("cannot make sure no other Candela drives this computer's devices: {e}");
                    return Ok(None);
                }
            }
        }
        tracing::warn!("cannot make sure no other Candela drives this computer's devices: {} keeps changing", path.display());
        Ok(None)
    }

    /// ", which belongs to <account>", when the system tells.
    fn owned_by(meta: &std::fs::Metadata) -> String {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let uid = meta.uid();
            match account_name(uid) {
                Some(name) => format!(", which belongs to {name:?}"),
                None => format!(", which belongs to user {uid}"),
            }
        }
        #[cfg(not(unix))]
        {
            let _ = meta;
            String::new()
        }
    }

    /// Who holds the lock on `file`: on Linux from the kernel's list of locks;
    /// elsewhere unknown.
    fn holder(file: &File) -> Holder {
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::fs::MetadataExt;
            let Ok(meta) = file.metadata() else {
                return Holder::default();
            };
            let pid = std::fs::read_to_string("/proc/locks")
                .ok()
                .and_then(|locks| super::flock_holder(&locks, meta.dev(), meta.ino()));
            let uid = pid.and_then(|pid| std::fs::metadata(format!("/proc/{pid}")).ok()).map(|m| m.uid());
            // This process's own account, as the kernel tells (the account
            // `/proc/self` belongs to).
            let own = std::fs::metadata("/proc/self").ok().map(|m| m.uid());
            Holder {
                account: uid.and_then(account_name),
                this_account: uid.is_some() && uid == own,
                pid,
            }
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = file;
            Holder::default()
        }
    }

    /// The name of the account `uid` from `/etc/passwd`, where it is there.
    fn account_name(uid: u32) -> Option<String> {
        let passwd = std::fs::read_to_string("/etc/passwd").ok()?;
        super::passwd_name(&passwd, uid)
    }
}

/// The process holding the `flock` on the file with device `dev` and inode `ino`,
/// from the text of Linux's `/proc/locks`: lines such as
/// `1: FLOCK  ADVISORY  WRITE 4242 00:1b:1234 0 EOF`, the device as major:minor in
/// hex; a waiting lock's line has `->` after the number and is passed over.
#[cfg(any(target_os = "linux", test))]
fn flock_holder(locks: &str, dev: u64, ino: u64) -> Option<u32> {
    // The kernel's encoding of a device number (major 12 bits and more above,
    // minor 8 bits and more above).
    let major = ((dev >> 8) & 0xfff) | ((dev >> 32) & !0xfff);
    let minor = (dev & 0xff) | ((dev >> 12) & !0xff);
    locks.lines().find_map(|line| {
        let fields: Vec<&str> = line.split_whitespace().collect();
        let [_, kind, _, _, pid, place, ..] = fields.as_slice() else {
            return None;
        };
        if *kind != "FLOCK" {
            return None;
        }
        let mut parts = place.split(':');
        let (maj, min, inode) = (parts.next()?, parts.next()?, parts.next()?);
        let same = u64::from_str_radix(maj, 16).ok()? == major
            && u64::from_str_radix(min, 16).ok()? == minor
            && inode.parse::<u64>().ok()? == ino;
        same.then(|| pid.parse().ok()).flatten().filter(|&pid| pid != 0)
    })
}

/// The name of the account `uid` in the text of `/etc/passwd`.
#[cfg(any(unix, test))]
fn passwd_name(passwd: &str, uid: u32) -> Option<String> {
    passwd.lines().find_map(|line| {
        let mut fields = line.split(':');
        let name = fields.next()?;
        let id = fields.nth(1)?.parse::<u32>().ok()?;
        (id == uid && !name.is_empty()).then(|| name.to_string())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_holder_is_found_in_the_kernels_list_of_locks() {
        // Device 00:1b (major 0, minor 0x1b), inode 1234.
        let dev = 0x1b;
        let locks = "\
1: POSIX  ADVISORY  WRITE 100 00:1b:1234 0 EOF
2: FLOCK  ADVISORY  WRITE 200 00:1c:1234 0 EOF
3: -> FLOCK  ADVISORY  WRITE 300 00:1b:1234 0 EOF
4: FLOCK  ADVISORY  WRITE 4242 00:1b:1234 0 EOF
";
        assert_eq!(flock_holder(locks, dev, 1234), Some(4242));
        assert_eq!(flock_holder(locks, dev, 99), None);
        // A large device number: major 259 (0x103), minor 2.
        let dev = (0x103 << 8) | 2;
        assert_eq!(flock_holder("7: FLOCK  ADVISORY  WRITE 55 103:02:9 0 EOF", dev, 9), Some(55));
    }

    #[test]
    fn account_names_come_from_the_password_file() {
        let passwd = "root:x:0:0:root:/root:/bin/bash\nanna:x:1000:1000:Anna:/home/anna:/bin/sh\n";
        assert_eq!(passwd_name(passwd, 1000).as_deref(), Some("anna"));
        assert_eq!(passwd_name(passwd, 0).as_deref(), Some("root"));
        assert_eq!(passwd_name(passwd, 1001), None);
    }

    #[test]
    fn the_refusal_says_who_and_why() {
        let other = refusal(&Refused::Held(Holder {
            account: Some("anna".into()),
            this_account: false,
            pid: Some(4242),
        }));
        assert!(other.contains(r#"Candela of the account "anna" (process 4242) already drives"#), "{other}");
        assert!(other.contains("this copy stops"), "{other}");
        let own = refusal(&Refused::Held(Holder { this_account: true, ..Default::default() }));
        assert!(own.starts_with("Another Candela of this account already drives"), "{own}");
        let unknown = refusal(&Refused::Held(Holder::default()));
        assert!(unknown.contains("of another account"), "{unknown}");
        let unusable = refusal(&Refused::Unusable("the file is a link".into()));
        assert!(unusable.contains("the file is a link"), "{unusable}");
    }

    /// Windows: the mutex is the account's that made it, and everyone may only
    /// wait for it, release it and read whose it is.
    #[test]
    fn the_mutexs_access_list() {
        assert_eq!(access_list(Some("S-1-5-21-1-2-3-1001")), "O:S-1-5-21-1-2-3-1001D:P(A;;0x120001;;;WD)");
        assert_eq!(access_list(None), "D:P(A;;0x120001;;;WD)");
    }

    #[cfg(not(windows))]
    fn temp_lock(name: &str) -> String {
        let path = std::env::temp_dir().join(format!("candela-hardware-{name}-{}.lock", std::process::id()));
        let _ = std::fs::remove_file(&path);
        path.to_string_lossy().into_owned()
    }

    /// A lock file of the test's own (not `/tmp/candela-hardware.lock`, which a
    /// running Candela may hold): a second claim is turned away, naming this
    /// process on Linux, until the first ends; the file stays, and doesn't keep
    /// the next one out (no stale lock after a crash: the system lets go).
    #[cfg(not(windows))]
    #[test]
    fn a_second_claim_on_the_computer_is_turned_away() {
        let path = temp_lock("second");
        let first = imp::lock(&path, &mut || false).unwrap().expect("made");
        let start = Instant::now();
        let refused = imp::lock(&path, &mut || start.elapsed() < Duration::from_millis(250)).err();
        assert!(start.elapsed() >= Duration::from_millis(250), "waited for it");
        match refused {
            Some(Refused::Held(holder)) => {
                if cfg!(target_os = "linux") {
                    assert_eq!(holder.pid, Some(std::process::id()), "{holder:?}");
                    assert!(holder.this_account, "{holder:?}");
                }
            }
            other => panic!("not refused: {other:?}"),
        }
        drop(first);
        assert!(std::path::Path::new(&path).exists(), "the file stays");
        assert!(imp::lock(&path, &mut || false).unwrap().is_some(), "free once the first has ended");
        let _ = std::fs::remove_file(&path);
    }

    /// The file is readable by every account (so their services can lock it),
    /// whatever the umask, and a link in its place is refused.
    #[cfg(unix)]
    #[test]
    fn the_lock_file_is_everyones_to_read_and_never_a_link() {
        use std::os::unix::fs::PermissionsExt;
        let path = temp_lock("mode");
        let held = imp::lock(&path, &mut || false).unwrap().expect("made");
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o644);
        drop(held);
        let _ = std::fs::remove_file(&path);
        let target = temp_lock("target");
        std::fs::write(&target, b"").unwrap();
        std::os::unix::fs::symlink(&target, &path).unwrap();
        assert!(matches!(imp::lock(&path, &mut || false), Err(Refused::Unusable(_))));
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(&target);
    }

    /// A service that starts while the emergency service rescues (the mark and the
    /// claim held) waits for it instead of stopping; `candela open` doesn't take the
    /// rescue for a service. Another service is still turned away at once.
    #[cfg(not(windows))]
    #[test]
    fn a_rescue_is_waited_for_and_not_taken_for_a_service() {
        let (name, mark) = (temp_lock("rescue-claim"), temp_lock("rescue-mark"));
        let names = (name.as_str(), mark.as_str());
        // A service: refused at once, and said to be one.
        let service = claim_at(&name, Duration::ZERO, || false).unwrap();
        assert!(held_elsewhere_at(names).is_some());
        let start = Instant::now();
        assert!(claim_waiting_for_rescue(names, Duration::ZERO, Duration::from_secs(10), || false).is_err());
        assert!(start.elapsed() < Duration::from_secs(2), "no rescue to wait for");
        drop(service);
        // A rescue: the mark first, then the claim; let go of in the other order.
        let rescue = std::thread::spawn({
            let (name, mark) = (name.clone(), mark.clone());
            move || {
                let mark = mark_rescue_at(&mark);
                let claim = claim_at(&name, Duration::ZERO, || false).unwrap();
                std::thread::sleep(Duration::from_millis(400));
                drop(claim);
                drop(mark);
            }
        });
        std::thread::sleep(Duration::from_millis(100));
        assert!(rescue_runs_at(&mark));
        assert_eq!(held_elsewhere_at(names), None, "a rescue isn't a service");
        let start = Instant::now();
        let claimed = claim_waiting_for_rescue(names, Duration::ZERO, Duration::from_secs(10), || false);
        assert!(claimed.is_ok(), "waited for the rescue");
        assert!(start.elapsed() >= Duration::from_millis(200));
        rescue.join().unwrap();
        assert!(!rescue_runs_at(&mark));
        drop(claimed);
        // A rescue that holds on for longer than the wait: then refused after all.
        let mark_held = mark_rescue_at(&mark);
        let claim_held = claim_at(&name, Duration::ZERO, || false).unwrap();
        assert!(claim_waiting_for_rescue(names, Duration::ZERO, Duration::from_millis(300), || false).is_err());
        drop((claim_held, mark_held));
        let _ = std::fs::remove_file(&name);
        let _ = std::fs::remove_file(&mark);
    }

    /// An update's restart waits for the version it replaces, as for the account's
    /// claim (`instance.rs`).
    #[cfg(not(windows))]
    #[test]
    fn the_claim_waits_for_one_that_is_ending() {
        let path = temp_lock("wait");
        let first = imp::lock(&path, &mut || false).unwrap().expect("made");
        let ending = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(200));
            drop(first);
        });
        let start = Instant::now();
        assert!(imp::lock(&path, &mut || start.elapsed() < Duration::from_secs(10)).unwrap().is_some());
        ending.join().unwrap();
        let _ = std::fs::remove_file(&path);
    }
}
