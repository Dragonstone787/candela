//! One boot of the PC, and what Candela keeps about the cards for the rest of
//! that boot: values the driver can't report, which a restart of Candela would
//! otherwise forget while the card still has them.
//!
//! - NVIDIA's core clock limit Candela set (NVML has no call that reads it
//!   back; description 4.1), by card UUID: after Candela restarts in the same
//!   boot the page still shows the card's limit, not "no limit".
//! - NVIDIA's target temperature as first seen in the boot (NVML states no
//!   default): Reset puts that back after the user raised it.
//!
//! The file ([`FILE`]) sits in the folder [`keep_in`] names (the daemon's
//! configuration folder) and holds the boot it belongs to: a file from another
//! boot (or one whose boot can't be compared) is dropped, since a reboot
//! clears the limit and the driver starts from its own target temperature.
//! Without [`keep_in`] (tests, tools) everything stays in memory. A value
//! noted while the GPU service is locked (a driver call reads or sets it) is
//! written once the service lets go ([`later`]): nobody waits for the disk
//! meanwhile, fan control included.
//!
//! Which boot: Linux's boot id. On Windows, ids of Candela's own that live in
//! memory only, so no change of the clock makes a restart of Candela look
//! like a new boot ([`Boot::same`]):
//!
//! - **The sign-in's id** ([`Boot::session`]): a random id in a volatile key
//!   of the user's part of the registry. Windows drops such a key when that
//!   part is unloaded: at sign-out, which every shutdown and restart begins
//!   with, a Fast Startup shutdown included. Sleep and hibernation keep it.
//!   The same id is the same boot, whatever the clock says.
//! - **Another sign-in** is another boot unless the PC only signed the user
//!   out and in again: the PC's own id is the same ([`Boot::machine`], a
//!   volatile key of the machine's part, which a full shutdown or a restart
//!   drops but a Fast Startup shutdown keeps, as the system's own session is
//!   hibernated then; it takes administrator rights to make) and the PC didn't
//!   sleep, hibernate or shut down in between ([`Boot::suspended_ms`], which
//!   grows by the time spent off in a Fast Startup shutdown). So a Fast
//!   Startup shutdown counts as a new boot: the card lost power, and the
//!   driver starts from its own values.
//! - Where an id is missing (a file of an older version, no administrator
//!   rights yet in this boot), when the PC started, from the clock and the
//!   time since start: two boots can't start within [`SAME_BOOT`] of each
//!   other.
//!
//! Other parts of Candela keep text of their own in the machine's key, beside
//! the system's id ([`machine_value`], [`set_machine_value`]): it lives exactly
//! as long as that id, for every account, so it needs no boot to compare.

use serde::{Deserialize, Serialize};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The file, in the folder [`keep_in`] names.
pub const FILE: &str = "gpu-boot-state.json";
/// Two start times of the PC this close are the same boot.
const SAME_BOOT: Duration = Duration::from_secs(5);

/// One boot of the PC.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Boot {
    /// Linux: `/proc/sys/kernel/random/boot_id`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// When the PC started, in ms since 1970: the clock minus the time since start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_ms: Option<u64>,
    /// Windows: the id of this sign-in, kept in a registry key of the user's
    /// that lives in memory only (gone at sign-out, so at every shutdown).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// Windows: the id of this start of the system, kept in a registry key of
    /// the machine's that lives in memory only (gone at a full shutdown or a
    /// restart; a Fast Startup shutdown keeps it). None until Candela ran with
    /// administrator rights in this boot.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<String>,
    /// Windows: how long the PC was asleep, hibernated or off in a Fast Startup
    /// shutdown since the system started, in ms.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suspended_ms: Option<u64>,
}

/// Two readings of [`Boot::suspended_ms`] this close saw no sleep between them.
const SUSPEND_SLACK_MS: u64 = 1000;

impl Boot {
    /// This boot.
    pub fn current() -> Self {
        Self {
            id: boot_id(),
            started_ms: started_ms(),
            session: volatile_id(Hive::User),
            machine: volatile_id(Hive::Machine),
            suspended_ms: suspended_ms(),
        }
    }

    /// Whether `self` and `other` are the same boot; `None` when that can't be
    /// told. Linux: by the boot id. Windows: by the ids kept in memory (see
    /// the module notes), which no change of the clock touches. Otherwise,
    /// and for files written before those ids were kept, by when the PC
    /// started.
    pub fn same(&self, other: &Boot) -> Option<bool> {
        if let (Some(a), Some(b)) = (&self.id, &other.id) {
            return Some(a == b);
        }
        if let (Some(a), Some(b)) = (&self.session, &other.session) {
            if a == b {
                return Some(true);
            }
            // Another sign-in: after a restart or a shutdown, or only a
            // sign-out. The system started anew:
            if let (Some(a), Some(b)) = (&self.machine, &other.machine)
                && a != b
            {
                return Some(false);
            }
            // The PC slept, hibernated or was shut down with Fast Startup in
            // between (or started anew, which starts the count again).
            if let (Some(a), Some(b)) = (self.suspended_ms, other.suspended_ms) {
                if a.abs_diff(b) > SUSPEND_SLACK_MS {
                    return Some(false);
                }
                // Only signed out and in again.
                if self.machine.is_some() && self.machine == other.machine {
                    return Some(true);
                }
            }
        }
        let (a, b) = (self.started_ms?, other.started_ms?);
        Some(a.abs_diff(b) <= SAME_BOOT.as_millis() as u64)
    }
}

/// The part of the registry a volatile id is kept in.
#[derive(Clone, Copy)]
#[cfg_attr(not(windows), allow(dead_code))]
enum Hive {
    /// The signed-in user's (`HKEY_CURRENT_USER`).
    User,
    /// The machine's (`HKEY_LOCAL_MACHINE`).
    Machine,
}

/// Windows: the id kept in memory in `hive`, made when there is none yet (see
/// [`windows_ids`]). Read once: neither changes while the process runs, except
/// the machine's being made by another run of Candela with administrator
/// rights, which the next start sees.
fn volatile_id(hive: Hive) -> Option<String> {
    #[cfg(windows)]
    {
        use std::sync::OnceLock;
        static USER: OnceLock<Option<String>> = OnceLock::new();
        static MACHINE: OnceLock<Option<String>> = OnceLock::new();
        let cell = match hive {
            Hive::User => &USER,
            Hive::Machine => &MACHINE,
        };
        cell.get_or_init(|| windows_ids::id(hive)).clone()
    }
    #[cfg(not(windows))]
    {
        let _ = hive;
        None
    }
}

/// Windows: how long the PC was asleep, hibernated or off in a Fast Startup
/// shutdown since the system started: the time since start that counts those
/// (the tick count) minus the one that doesn't (the unbiased interrupt time).
fn suspended_ms() -> Option<u64> {
    #[cfg(windows)]
    {
        let mut awake_100ns = 0u64;
        // SAFETY: the call fills the one u64 it is handed.
        let ok = unsafe {
            windows_sys::Win32::System::WindowsProgramming::QueryUnbiasedInterruptTime(&mut awake_100ns)
        };
        (ok != 0).then(|| uptime_ms().unwrap_or(0).saturating_sub(awake_100ns / 10_000))
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// The ids Candela keeps in the registry's memory on Windows: a value `id` of
/// the key `Software\Candela\Boot`, created volatile (Windows keeps such a
/// key in memory only and drops it when its part of the registry is unloaded).
/// Its parent is created as an ordinary key first, so nothing else Candela
/// may keep under it has to be volatile.
#[cfg(windows)]
mod windows_ids {
    use super::Hive;
    use std::hash::{BuildHasher, Hasher};
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Foundation::{ERROR_MORE_DATA, ERROR_SUCCESS};
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE,
        REG_OPTION_VOLATILE, REG_SZ, RRF_RT_REG_SZ, RegCloseKey, RegCreateKeyExW, RegGetValueW, RegSetValueExW,
    };

    const PARENT: &str = "Software\\Candela";
    const KEY: &str = "Software\\Candela\\Boot";
    const VALUE: &str = super::ID_VALUE;

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(Some(0)).collect()
    }

    /// The id stored in `root`'s key, if there is one.
    fn read(root: HKEY) -> Option<String> {
        let (key, value) = (wide(KEY), wide(VALUE));
        let mut buf = [0u16; 64];
        let mut size = std::mem::size_of_val(&buf) as u32;
        // SAFETY: the strings end in 0, and `size` is the buffer's size in bytes.
        let got = unsafe {
            RegGetValueW(root, key.as_ptr(), value.as_ptr(), RRF_RT_REG_SZ, null_mut(), buf.as_mut_ptr().cast(), &mut size)
        };
        if got != ERROR_SUCCESS {
            return None;
        }
        let len = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
        let id = String::from_utf16_lossy(&buf[..len]);
        (!id.is_empty()).then_some(id)
    }

    /// A random id: the standard library seeds each of these hashers anew.
    fn new_id() -> String {
        let part = || std::collections::hash_map::RandomState::new().build_hasher().finish();
        format!("{:016x}{:016x}", part(), part())
    }

    /// Creates key `path` of `root` with `options`; closes it again unless
    /// `keep`. The error is Windows' code.
    fn create(root: HKEY, path: &str, options: u32, keep: bool) -> Result<HKEY, u32> {
        let path = wide(path);
        let mut key: HKEY = null_mut();
        // SAFETY: the path ends in 0 and `key` takes the handle.
        let made = unsafe {
            RegCreateKeyExW(
                root,
                path.as_ptr(),
                0,
                null(),
                options,
                KEY_QUERY_VALUE | KEY_SET_VALUE,
                null(),
                &mut key,
                null_mut(),
            )
        };
        if made != ERROR_SUCCESS {
            return Err(made);
        }
        if !keep {
            // SAFETY: the handle was just opened.
            unsafe { RegCloseKey(key) };
        }
        Ok(key)
    }

    /// The id of `hive`, made when there is none (the machine's: only with
    /// administrator rights; without them, none).
    pub fn id(hive: Hive) -> Option<String> {
        let root = match hive {
            Hive::User => HKEY_CURRENT_USER,
            Hive::Machine => HKEY_LOCAL_MACHINE,
        };
        if let Some(id) = read(root) {
            return Some(id);
        }
        create(root, PARENT, REG_OPTION_NON_VOLATILE, false).ok()?;
        let key = create(root, KEY, REG_OPTION_VOLATILE, true).ok()?;
        // Another run of Candela may have stored one meanwhile: that one counts.
        if read(root).is_none() {
            let (value, id) = (wide(VALUE), wide(&new_id()));
            // SAFETY: the value's name and data end in 0; the size is in bytes.
            unsafe {
                RegSetValueExW(key, value.as_ptr(), 0, REG_SZ, id.as_ptr().cast(), (id.len() * 2) as u32);
            }
        }
        // SAFETY: the handle was opened above.
        unsafe { RegCloseKey(key) };
        read(root)
    }

    /// The text value `name` of the machine's key, whatever its length; `None`
    /// when there is none (or no key yet).
    pub fn machine_value(name: &str) -> Option<String> {
        let (key, value) = (wide(KEY), wide(name));
        let mut buf: Vec<u16> = vec![0; 256];
        loop {
            let mut size = (buf.len() * 2) as u32;
            // SAFETY: the strings end in 0, and `size` is the buffer's size in bytes.
            let got = unsafe {
                RegGetValueW(
                    HKEY_LOCAL_MACHINE,
                    key.as_ptr(),
                    value.as_ptr(),
                    RRF_RT_REG_SZ,
                    null_mut(),
                    buf.as_mut_ptr().cast(),
                    &mut size,
                )
            };
            match got {
                ERROR_SUCCESS => {
                    let len = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
                    return Some(String::from_utf16_lossy(&buf[..len]));
                }
                // Too short: `size` is what it needs, in bytes (another write may
                // have made it longer still by the next try).
                ERROR_MORE_DATA => buf.resize((size as usize).div_ceil(2).max(buf.len() * 2), 0),
                _ => return None,
            }
        }
    }

    /// Stores `text` as the value `name` of the machine's key, which is made as
    /// for the id when it is missing.
    pub fn set_machine_value(name: &str, text: &str) -> std::io::Result<()> {
        let error = |code: u32| std::io::Error::from_raw_os_error(code as i32);
        create(HKEY_LOCAL_MACHINE, PARENT, REG_OPTION_NON_VOLATILE, false).map_err(error)?;
        let key = create(HKEY_LOCAL_MACHINE, KEY, REG_OPTION_VOLATILE, true).map_err(error)?;
        let (value, data) = (wide(name), wide(text));
        // SAFETY: the value's name and data end in 0; the size is in bytes.
        let set = unsafe { RegSetValueExW(key, value.as_ptr(), 0, REG_SZ, data.as_ptr().cast(), (data.len() * 2) as u32) };
        // SAFETY: the handle was opened above.
        unsafe { RegCloseKey(key) };
        if set == ERROR_SUCCESS { Ok(()) } else { Err(error(set)) }
    }

    /// Tests: removes the value `name` of the machine's key.
    #[cfg(test)]
    pub fn remove_machine_value(name: &str) -> std::io::Result<()> {
        use windows_sys::Win32::System::Registry::RegDeleteKeyValueW;
        let (key, value) = (wide(KEY), wide(name));
        // SAFETY: the strings end in 0.
        let done = unsafe { RegDeleteKeyValueW(HKEY_LOCAL_MACHINE, key.as_ptr(), value.as_ptr()) };
        if done == ERROR_SUCCESS { Ok(()) } else { Err(std::io::Error::from_raw_os_error(done as i32)) }
    }
}

/// The name of the system's id in the machine's key ([`Boot::machine`]): no other
/// value may take it.
const ID_VALUE: &str = "id";

/// Windows: the text value `name` of the machine's registry key that lives in
/// memory only (`Software\Candela\Boot`, see the module notes), which anyone may
/// read: gone after a restart and a full shutdown, kept over a sign-out, another
/// account's sign-in, a sleep, a hibernation and a shutdown with Fast Startup.
/// `None` when there is none, and on other systems.
pub fn machine_value(name: &str) -> Option<String> {
    #[cfg(windows)]
    {
        windows_ids::machine_value(name)
    }
    #[cfg(not(windows))]
    {
        let _ = name;
        None
    }
}

/// Windows: stores `text` as the value `name` of that key, made as for the
/// system's id when it is missing. Takes administrator rights (without them an
/// error, `PermissionDenied`). The system's id (`id`) is never written here: that
/// name is refused, as is an empty one. On other systems: an error.
pub fn set_machine_value(name: &str, text: &str) -> std::io::Result<()> {
    if name.is_empty() || name.eq_ignore_ascii_case(ID_VALUE) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("the machine's boot key keeps no value of its own named {name:?}"),
        ));
    }
    #[cfg(windows)]
    {
        windows_ids::set_machine_value(name, text)
    }
    #[cfg(not(windows))]
    {
        let _ = text;
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "only Windows keeps values in the machine's boot key",
        ))
    }
}

/// This boot's id (Linux).
fn boot_id() -> Option<String> {
    #[cfg(target_os = "linux")]
    {
        std::fs::read_to_string("/proc/sys/kernel/random/boot_id")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}

/// Milliseconds since the PC started, sleep included.
fn uptime_ms() -> Option<u64> {
    #[cfg(windows)]
    {
        // SAFETY: a query without arguments.
        Some(unsafe { windows_sys::Win32::System::SystemInformation::GetTickCount64() })
    }
    #[cfg(target_os = "linux")]
    {
        let text = std::fs::read_to_string("/proc/uptime").ok()?;
        let secs: f64 = text.split_whitespace().next()?.parse().ok()?;
        Some((secs * 1000.0) as u64)
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        None
    }
}

/// When the PC started, in ms since 1970.
fn started_ms() -> Option<u64> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()?
        .as_millis() as u64;
    now.checked_sub(uptime_ms()?)
}

/// What is kept of one card.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Card {
    /// The core clock limit Candela set, in MHz; none: no limit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    clock_limit_mhz: Option<u32>,
    /// The target temperature when Candela first read it in this boot, in °C.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    temp_target_first_c: Option<u32>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Kept {
    boot: Boot,
    #[serde(default)]
    cards: BTreeMap<String, Card>,
}

struct Store {
    path: Option<PathBuf>,
    kept: Kept,
}

static STORE: Mutex<Option<Store>> = Mutex::new(None);

fn with<T>(f: impl FnOnce(&mut Store) -> T) -> T {
    let out = {
        let mut store = STORE.lock().unwrap_or_else(|e| e.into_inner());
        let store = store.get_or_insert_with(|| Store {
            path: None,
            kept: Kept {
                boot: Boot::current(),
                cards: BTreeMap::new(),
            },
        });
        f(store)
    };
    if !LATER.get() {
        write_unwritten();
    }
    out
}

/// The file as it should be now, not written yet.
struct Unwritten {
    /// Counts up with every change, so an older one never replaces a newer one.
    version: u64,
    path: PathBuf,
    /// None: the file goes.
    bytes: Option<Vec<u8>>,
}

static VERSION: Mutex<u64> = Mutex::new(0);
/// The writers' lock: the version on disk, by file.
static WRITTEN: Mutex<BTreeMap<PathBuf, u64>> = Mutex::new(BTreeMap::new());

thread_local! {
    /// This thread holds the GPU service's lock ([`later`]).
    static LATER: Cell<bool> = const { Cell::new(false) };
    static UNWRITTEN: RefCell<Option<Unwritten>> = const { RefCell::new(None) };
}

/// Notes the file as it should be now; it is written once the store's lock (and
/// the GPU service's, see [`later`]) is let go.
fn save(store: &Store) {
    let Some(path) = &store.path else { return };
    let bytes = match serde_json::to_vec_pretty(&store.kept) {
        Ok(b) => b,
        Err(e) => {
            tracing::warn!("GPU: can't keep this boot's card values in {}: {e}", path.display());
            return;
        }
    };
    note(path, Some(bytes));
}

fn note(path: &Path, bytes: Option<Vec<u8>>) {
    let version = {
        let mut v = VERSION.lock().unwrap_or_else(|e| e.into_inner());
        *v += 1;
        *v
    };
    UNWRITTEN.with(|u| {
        *u.borrow_mut() = Some(Unwritten { version, path: path.to_path_buf(), bytes });
    });
}

fn write_unwritten() {
    let Some(w) = UNWRITTEN.with(|u| u.borrow_mut().take()) else { return };
    let mut written = WRITTEN.lock().unwrap_or_else(|e| e.into_inner());
    let on_disk = written.entry(w.path.clone()).or_default();
    if *on_disk >= w.version {
        return;
    }
    *on_disk = w.version;
    match w.bytes {
        Some(b) => {
            if let Err(e) = candela_core::files::write(&w.path, &b) {
                tracing::warn!("GPU: can't keep this boot's card values in {}: {e}", w.path.display());
            }
        }
        None => {
            if let Err(e) = candela_core::files::remove(&w.path)
                && e.kind() != std::io::ErrorKind::NotFound
            {
                tracing::warn!("GPU: can't remove {}: {e}", w.path.display());
            }
        }
    }
}

/// Held with the GPU service's lock: what is noted meanwhile is written when it
/// is dropped, after the lock (`Service::lock`).
pub(crate) struct Later {
    outermost: bool,
}

pub(crate) fn later() -> Later {
    Later {
        outermost: !LATER.replace(true),
    }
}

impl Drop for Later {
    fn drop(&mut self) {
        if self.outermost {
            LATER.set(false);
            write_unwritten();
        }
    }
}

/// Keeps this boot's card values in `dir` from now on, taking over what an
/// earlier run of Candela kept there in this same boot; a file from another
/// boot is dropped.
pub fn keep_in(dir: &Path) {
    keep_in_boot(dir, Boot::current());
}

fn keep_in_boot(dir: &Path, now: Boot) {
    let path = dir.join(FILE);
    let found = std::fs::read(&path)
        .ok()
        .and_then(|b| serde_json::from_slice::<Kept>(&b).ok())
        .filter(|k| k.boot.same(&now) == Some(true));
    with(|store| {
        let mut cards = found.map(|k| k.cards).unwrap_or_default();
        // Values noted before the folder was known (this run) win.
        if store.kept.boot.same(&now) == Some(true) {
            for (id, c) in std::mem::take(&mut store.kept.cards) {
                cards.insert(id, c);
            }
        }
        store.path = Some(path.clone());
        store.kept = Kept { boot: now, cards };
        if store.kept.cards.is_empty() {
            note(&path, None);
        } else {
            save(store);
        }
    });
}

/// The core clock limit Candela set on card `uuid` in this boot.
pub(crate) fn clock_limit(uuid: &str) -> Option<u32> {
    with(|s| s.kept.cards.get(uuid).and_then(|c| c.clock_limit_mhz))
}

/// Notes the core clock limit Candela set on card `uuid` (`None`: removed).
pub(crate) fn set_clock_limit(uuid: &str, limit: Option<u32>) {
    with(|s| {
        let card = s.kept.cards.entry(uuid.to_string()).or_default();
        if card.clock_limit_mhz == limit {
            return;
        }
        card.clock_limit_mhz = limit;
        save(s);
    });
}

/// Card `uuid`'s target temperature as first read in this boot; `now` (the
/// reading now) becomes it when none is noted yet.
pub(crate) fn first_temp_target(uuid: &str, now: u32) -> u32 {
    with(|s| {
        let card = s.kept.cards.entry(uuid.to_string()).or_default();
        if let Some(first) = card.temp_target_first_c {
            return first;
        }
        card.temp_target_first_c = Some(now);
        save(s);
        now
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn boot(id: Option<&str>, started_ms: Option<u64>) -> Boot {
        Boot {
            id: id.map(str::to_string),
            started_ms,
            ..Boot::default()
        }
    }

    /// A Windows boot as [`Boot::current`] states it there.
    fn win(session: &str, machine: Option<&str>, suspended_ms: u64, started_ms: u64) -> Boot {
        Boot {
            id: None,
            started_ms: Some(started_ms),
            session: Some(session.into()),
            machine: machine.map(str::to_string),
            suspended_ms: Some(suspended_ms),
        }
    }

    #[test]
    fn windows_boots_are_told_apart_without_the_clock() {
        let t = 1_700_000_000_000;
        let hour = 3_600_000;
        let before = win("s1", Some("m1"), 0, t);
        // Candela restarts in the same sign-in after the clock was set an
        // hour back, and after a sleep: the same boot.
        assert_eq!(before.same(&win("s1", Some("m1"), 0, t - hour)), Some(true));
        assert_eq!(before.same(&win("s1", Some("m1"), 8 * hour, t + 40_000)), Some(true));
        assert_eq!(before.same(&win("s1", None, 0, t + hour)), Some(true));
        // A restart or a full shutdown: every id is new.
        assert_eq!(before.same(&win("s2", Some("m2"), 0, t + hour)), Some(false));
        // A Fast Startup shutdown: the system's session was hibernated (its
        // id and its time since start are kept), the user was signed out and
        // the PC was off for a while. A new boot.
        assert_eq!(before.same(&win("s2", Some("m1"), 30_000, t)), Some(false));
        // Signed out and in again while the PC ran: the same boot, whatever
        // the clock did.
        assert_eq!(before.same(&win("s2", Some("m1"), 0, t - hour)), Some(true));
        // Without the machine's id (no administrator rights in this boot):
        // a sleep or shutdown in between is a new boot; otherwise the start
        // time decides, as before.
        assert_eq!(win("s1", None, 0, t).same(&win("s2", None, 30_000, t)), Some(false));
        assert_eq!(win("s1", None, 0, t).same(&win("s2", None, 0, t + 3_000)), Some(true));
        assert_eq!(win("s1", None, 0, t).same(&win("s2", None, 0, t + hour)), Some(false));
        // A file of an older version has the start time only: the old rule.
        let old = boot(None, Some(t));
        assert_eq!(old.same(&win("s1", Some("m1"), 0, t + 4_000)), Some(true));
        assert_eq!(old.same(&win("s1", Some("m1"), 0, t + 40_000)), Some(false));
        assert_eq!(win("s1", Some("m1"), 0, t).same(&old), Some(true));
        // And reads as before.
        let read: Boot = serde_json::from_str(r#"{"started_ms": 1700000000000}"#).unwrap();
        assert_eq!(read, old);
        let json = serde_json::to_value(win("s1", None, 5, t)).unwrap();
        assert_eq!(json, serde_json::json!({"started_ms": t, "session": "s1", "suspended_ms": 5}));
    }

    #[test]
    fn boots_are_told_apart_by_id_or_start_time() {
        assert_eq!(boot(Some("a"), Some(0)).same(&boot(Some("a"), Some(99_000))), Some(true));
        assert_eq!(boot(Some("a"), Some(0)).same(&boot(Some("b"), Some(0))), Some(false));
        let t = 1_700_000_000_000;
        assert_eq!(boot(None, Some(t)).same(&boot(None, Some(t + 4_000))), Some(true));
        assert_eq!(boot(None, Some(t)).same(&boot(None, Some(t + 40_000))), Some(false));
        assert_eq!(boot(None, None).same(&boot(None, Some(t))), None);
        let now = Boot::current();
        if now.id.is_some() || now.started_ms.is_some() {
            assert_eq!(now.same(&Boot::current()), Some(true));
        }
    }

    /// What is noted while the GPU service is locked is written once it lets go,
    /// the newest of it.
    #[test]
    fn noted_under_the_service_lock_and_written_after_it() {
        let dir = std::env::temp_dir().join(format!("candela-gpu-later-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(FILE);
        let card = |mhz| Card { clock_limit_mhz: Some(mhz), ..Card::default() };
        let mut store = Store {
            path: Some(path.clone()),
            kept: Kept { boot: boot(Some("this"), None), cards: BTreeMap::from([("GPU-a".to_string(), card(1800))]) },
        };
        {
            let _locked = later();
            save(&store);
            store.kept.cards.insert("GPU-a".to_string(), card(1700));
            save(&store);
            assert!(!path.exists(), "written while the lock is held");
        }
        let kept: Kept = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(kept.cards["GPU-a"], card(1700));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The limit and the first target temperature outlive a restart of
    /// Candela in the same boot, and go with a reboot. (One test: the store
    /// is the process's.)
    #[test]
    fn kept_for_the_boot_and_dropped_after_a_reboot() {
        let dir = std::env::temp_dir().join(format!("candela-gpu-boot-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let this = boot(Some("this"), None);
        keep_in_boot(&dir, this.clone());
        set_clock_limit("GPU-test", Some(2000));
        assert_eq!(first_temp_target("GPU-test", 83), 83);
        assert_eq!(first_temp_target("GPU-test", 88), 83, "the first stays");
        assert!(dir.join(FILE).exists());
        // Written whole: no temporary file is left next to it.
        let names: Vec<String> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        assert_eq!(names, [FILE]);
        // Candela starts again in the same boot: the file is read.
        with(|s| s.kept.cards.clear());
        keep_in_boot(&dir, this);
        assert_eq!(clock_limit("GPU-test"), Some(2000));
        assert_eq!(first_temp_target("GPU-test", 88), 83);
        set_clock_limit("GPU-test", None);
        assert_eq!(clock_limit("GPU-test"), None);
        set_clock_limit("GPU-test", Some(1950));
        // After a reboot: nothing.
        with(|s| s.kept.cards.clear());
        keep_in_boot(&dir, boot(Some("next"), None));
        assert_eq!(clock_limit("GPU-test"), None);
        assert!(!dir.join(FILE).exists());
        assert_eq!(first_temp_target("GPU-test", 86), 86);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The machine's key keeps no value of its own under the system's id's name, nor
    /// one without a name. Elsewhere than on Windows nothing is read and nothing is
    /// written.
    #[test]
    fn the_machine_key_refuses_the_id_and_only_windows_has_it() {
        for name in ["id", "ID", ""] {
            let refused = set_machine_value(name, "{}").unwrap_err();
            assert_eq!(refused.kind(), std::io::ErrorKind::InvalidInput, "{name:?}");
        }
        #[cfg(not(windows))]
        {
            assert_eq!(machine_value("dram-lighting-boot"), None);
            let refused = set_machine_value("dram-lighting-boot", "{}").unwrap_err();
            assert_eq!(refused.kind(), std::io::ErrorKind::Unsupported);
        }
    }

    /// Windows: a value of the machine's key, under a name of its own with a random
    /// part, is written, read back whole (also when longer than the id's buffer) and
    /// removed again; the system's id stays as it was. Without administrator rights
    /// the write is refused, and the test ends there without failing.
    #[cfg(windows)]
    #[test]
    fn a_machine_value_is_written_read_back_and_removed_and_the_id_stays() {
        use std::hash::{BuildHasher, Hasher};
        let random = std::collections::hash_map::RandomState::new().build_hasher().finish();
        let name = format!("candela-test-{random:016x}");
        let id = windows_ids::machine_value(ID_VALUE);
        let long = format!("{{\"text\": \"{}\u{e9}\"}}", "x".repeat(5000));
        match set_machine_value(&name, &long) {
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                eprintln!("skipped: no administrator rights ({e})");
                assert_eq!(machine_value(&name), None);
                return;
            }
            written => written.unwrap(),
        }
        assert_eq!(machine_value(&name).as_deref(), Some(long.as_str()));
        set_machine_value(&name, "{}").unwrap();
        assert_eq!(machine_value(&name).as_deref(), Some("{}"));
        windows_ids::remove_machine_value(&name).unwrap();
        assert_eq!(machine_value(&name), None);
        assert_eq!(windows_ids::machine_value(ID_VALUE), id, "the system's id is untouched");
    }
}
