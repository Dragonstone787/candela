//! The emergency service ("guard" in the code): a second process, the same program
//! file (`candela --guard`, not for people), that takes over the cooling when the
//! service crashes or freezes, except when it quits after handing its fans back.
//! Many fan and pump controllers keep the last speed Candela set when Candela is
//! gone; a crash at an idle 30 % followed by a game would leave the PC at 30 %.
//!
//! - **Started** by the service right after it holds the hardware claim and before
//!   it opens any device, on every system and however it was started ([`start`]);
//!   never with `--demo` (but for [`DEMO_ARG`], a hidden switch for tests that runs
//!   it on the demo's virtual devices only), never with the hidden [`NO_GUARD_ARG`]
//!   (a debugger: a stopped service would be ended). It gets the service's
//!   `--config`, `--no-hid` and `--experimental`. Windows: no window, a process
//!   group of its own. Unix: a process group of its own (Ctrl+C in the service's
//!   terminal doesn't reach it), and it ignores SIGINT, SIGHUP and SIGTERM (systemd
//!   sends SIGTERM to the whole unit the moment the service crashes; the guard needs
//!   that time). It opens no device and takes no claim while the service lives,
//!   and loads nothing but this (no web server, audio, modules or plug-ins).
//! - **Watched** by the service ([`follow`]): one that can't be started or dies is
//!   logged and started again, at most [`MAX_STARTS`] times an hour; the service
//!   goes on either way. At the limit the log says once that none is started, and
//!   for how long, and every page says that it isn't running ([`down_view`]), as it
//!   does while one can't be started. Not while Windows ends the session: a program
//!   started then fails with an error box. The guard asks to be ended after the service.
//! - **The link** ([`link`]): single bytes on the guard's stdin. A beat about once a
//!   second while fan control is alive (from a thread of its own that looks at
//!   when fan control last finished a round, so a guard that doesn't read never
//!   stalls fan control), and no driver asks for the rescue ([`beat_held`]: a cooler
//!   Silicon Labs' library hasn't reached for a while); "asleep" once the service
//!   handed everything back for sleep; "handed back" when it ends on purpose, after its
//!   fans' hand-back. The pipe closing: the service is gone.
//! - **The records** ([`records`]) say what is rescued, the link says when: the
//!   guard runs the rescue ([`rescue::run`]) when the pipe closes (after "handed
//!   back" too: normally nothing is left then), or when the service gave no sign of
//!   life for [`link::FROZEN_AFTER`] of the guard's own wake-ups: then it ends the
//!   service first (it holds the claim), on Windows with [`FROZEN_EXIT`], which
//!   `candelaw` takes for a crash and starts the service again. Then it ends.
//! - **Standing down**: when a new service follows (an update's restart, the page's
//!   restart with administrator rights, the session's end and a cancelled one), the
//!   service ends its guard itself after the hand-back ([`handed_back`]); the next
//!   start does the rescue. While Setup or the uninstaller stop Candela and replace
//!   or remove its files, they hold a mark ([`files_changing`]): a guard that sees it
//!   ends without doing anything (never fans to full speed in the middle of an
//!   update), and none is started until Setup lets go of it.

pub mod link;
pub mod records;
pub mod rescue;

use crate::config::Overrides;
use crate::state::{AppState, lock};
use link::{Link, Verdict};
use std::cell::Cell;
use std::collections::VecDeque;
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

/// The option the service starts it with (not for people).
pub const ARG: &str = "--guard";
/// The service's process id, for the guard (after [`ARG`]).
const OF_ARG: &str = "--of";
/// Hidden: the service starts no emergency service (for a debugger).
pub const NO_GUARD_ARG: &str = "--no-guard";
/// Hidden, for tests: with `--demo`, the emergency service runs all the same, on
/// the demo's virtual devices only, and the service records those.
pub const DEMO_ARG: &str = "--guard-on-demo";
/// The exit code of a service the guard ended because it stood still (Windows;
/// `bin/candelaw.rs` takes it for a crash).
#[cfg_attr(not(windows), allow(dead_code))]
pub const FROZEN_EXIT: u32 = 102;
/// Starts of the guard per hour at most.
pub const MAX_STARTS: usize = 5;
/// The time [`MAX_STARTS`] counts in.
const HOUR: Duration = Duration::from_secs(3600);
/// How often the guard wakes up, and the service beats.
const WAKE: Duration = Duration::from_secs(1);
/// A round of fan control older than this is no sign of life (the devices' workers
/// run their fans at full speed by then: `devices/worker.rs`).
const ALIVE_WITHIN: Duration = Duration::from_secs(10);
/// While this version is being tried after an update: how long the guard lets the
/// version before it take the fans over first. The update's helper puts that one back
/// within a second or two, and one from before beta.3 stops when it finds the hardware
/// claim taken by a rescue.
const TRIAL_WAIT: Duration = Duration::from_secs(15);
/// How long the guard waits for a service it ended to be gone.
const END_WAIT: Duration = Duration::from_secs(10);
/// Windows: the mark Setup and the uninstaller hold while they stop Candela and
/// replace or remove its files (`app/candela-setup/src/win/procs.rs` has the same
/// name): a mutex one of their threads holds. Everyone's guards see it: the program
/// files are the same for every account.
#[cfg(windows)]
const STAND_DOWN: &str = r"Global\Candela.Guard.StandDown";

/// Whether Setup or the uninstaller works on Candela's files now: their mark is held
/// ([`mark_counts`]). Never elsewhere than on Windows, where no Setup replaces the
/// files.
pub fn files_changing() -> bool {
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::{CloseHandle, ERROR_SUCCESS, HLOCAL, LocalFree};
        use windows::Win32::Security::Authorization::{ConvertSidToStringSidW, GetSecurityInfo, SE_KERNEL_OBJECT};
        use windows::Win32::Security::{OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID};
        use windows::Win32::System::Threading::{OpenMutexW, SYNCHRONIZATION_ACCESS_RIGHTS};
        /// To read who made it, and whether it is held (all Setup lets other
        /// accounts do: without `SYNCHRONIZE` nobody else can take it).
        const READ_CONTROL: u32 = 0x0002_0000;
        const MUTANT_QUERY_STATE: u32 = 0x0001;
        let name = windows::core::HSTRING::from(STAND_DOWN);
        let access = SYNCHRONIZATION_ACCESS_RIGHTS(READ_CONTROL | MUTANT_QUERY_STATE);
        // SAFETY: a handle opened and closed here; the owner Windows reads points into
        // the descriptor it allocates, freed after the owner's text was made from it.
        unsafe {
            // Not there, or one this account may not look at: not Setup's.
            let Ok(handle) = OpenMutexW(access, false, &name) else {
                return false;
            };
            let count = mutex_count(handle);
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
            let mut text = windows::core::PWSTR::null();
            let sid = (read == ERROR_SUCCESS && !owner.0.is_null() && ConvertSidToStringSidW(owner, &mut text).is_ok())
                .then(|| text.to_string().ok())
                .flatten();
            if !text.is_null() {
                let _ = LocalFree(Some(HLOCAL(text.0.cast())));
            }
            if !descriptor.0.is_null() {
                let _ = LocalFree(Some(HLOCAL(descriptor.0)));
            }
            let _ = CloseHandle(handle);
            mark_counts(sid.as_deref(), crate::elevation::account_sid().as_deref(), count)
        }
    }
    #[cfg(not(windows))]
    false
}

/// A mutex's count (`NtQueryMutant`, which has no import library: in `ntdll.dll`
/// since the first Windows NT): 1 when nobody holds it, less while a thread does.
/// `None` when it can't be read.
#[cfg(windows)]
fn mutex_count(handle: windows::Win32::Foundation::HANDLE) -> Option<i32> {
    use std::sync::OnceLock;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
    use windows::core::{s, w};
    /// `MUTANT_BASIC_INFORMATION`.
    #[repr(C)]
    #[derive(Default)]
    struct Basic {
        current_count: i32,
        _owned_by_caller: u8,
        _abandoned_state: u8,
    }
    type NtQueryMutant = unsafe extern "system" fn(HANDLE, u32, *mut Basic, u32, *mut u32) -> i32;
    /// `MutantBasicInformation`.
    const BASIC: u32 = 0;
    static QUERY: OnceLock<Option<NtQueryMutant>> = OnceLock::new();
    let query = QUERY.get_or_init(|| {
        // SAFETY: ntdll.dll from System32 (every process has it loaded), never freed;
        // the function found has the signature above.
        unsafe {
            let library = LoadLibraryExW(w!("ntdll.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
            let found = GetProcAddress(library, s!("NtQueryMutant"))?;
            Some(std::mem::transmute::<unsafe extern "system" fn() -> isize, NtQueryMutant>(found))
        }
    });
    let mut basic = Basic::default();
    // SAFETY: a handle with the right to query the state, read into a struct of the
    // stated size.
    let status = unsafe { query.as_ref()?(handle, BASIC, &raw mut basic, size_of::<Basic>() as u32, std::ptr::null_mut()) };
    (status >= 0).then_some(basic.current_count)
}

/// Whether Setup's mark counts: made by Setup ([`made_by_setup`]: `owner`, the
/// mark's owner, against `own`, this account) and held now (`count`, the mutex's
/// count: 1 when free, less while held), so another account can neither make one
/// nor keep one there after Setup let go of it (or ended) by keeping it open.
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn mark_counts(owner: Option<&str>, own: Option<&str>, count: Option<i32>) -> bool {
    count.is_some_and(|count| count <= 0) && owner.is_some_and(|owner| made_by_setup(owner, own))
}

/// Whether a mark whose owner is `owner` (a SID's text) may be Setup's: Setup run by
/// this account (`own`), or with administrator rights (the administrators own what
/// it makes), or the system.
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn made_by_setup(owner: &str, own: Option<&str>) -> bool {
    const ADMINISTRATORS: &str = "S-1-5-32-544";
    const SYSTEM: &str = "S-1-5-18";
    owner == ADMINISTRATORS || owner == SYSTEM || own.is_some_and(|own| own.eq_ignore_ascii_case(owner))
}

// --- The guard's side --------------------------------------------------------------

/// `candela --guard ...`: watches the service on stdin until it is gone or frozen,
/// then rescues and ends. The exit code.
pub fn command(args: &[String]) -> i32 {
    let (job, demo) = rescue::Job::from_args(args);
    // (Never with a demo, but for the tests' switch; the service doesn't start it so.)
    if demo && !job.demo {
        return 0;
    }
    let of = args
        .iter()
        .position(|a| a == OF_ARG)
        .and_then(|i| args.get(i + 1))
        .and_then(|p| p.parse::<u32>().ok());
    ignore_signals();
    end_after_the_service();
    let service = of.map(Service::open);
    let mut watcher = Watcher::new(std::io::stdin());
    // Whether the service's version is on trial still, as of the last wake-up: once it
    // is gone the helper puts the old one back, and the record of the trial goes.
    let on_trial = Cell::new(crate::update::on_trial());
    let look = || {
        if on_trial.get() {
            on_trial.set(crate::update::on_trial());
        }
        files_changing()
    };
    let Some(verdict) = watcher.watch(WAKE, &look) else {
        // Setup works on the files: the service itself says so in its log.
        return 0;
    };
    let act = act(verdict, files_changing(), &|| job.anything());
    if act == Act::Nothing {
        return 0;
    }
    rescue::hard_stop();
    crate::logging::init(true);
    match act {
        Act::Nothing => return 0,
        Act::StandDown => {
            tracing::info!("emergency service: Setup is replacing or removing Candela's files; it does nothing");
            return 0;
        }
        Act::EndAndRescue => {
            tracing::error!(
                "emergency service: Candela gave no sign of life for {} s: it is ended, and its fans and pumps are rescued",
                link::FROZEN_AFTER
            );
            match &service {
                Some(s) => s.end(),
                None => tracing::error!("emergency service: Candela's process isn't known; it can't be ended"),
            }
            if !watcher.closed_within(END_WAIT) {
                tracing::error!("emergency service: Candela didn't end within {} s", END_WAIT.as_secs());
            }
        }
        Act::Rescue { handed_back: true } => {
            tracing::info!("emergency service: Candela ended; some fans weren't handed back, so they are rescued");
        }
        Act::Rescue { handed_back: false } => {
            tracing::warn!("emergency service: Candela ended without handing its fans back: they are rescued now");
        }
    }
    if cfg!(windows) && on_trial.get() {
        tracing::info!(
            "emergency service: this version was still being tried after an update: the one before it gets {} s to come back and take the fans over",
            TRIAL_WAIT.as_secs()
        );
        std::thread::sleep(TRIAL_WAIT);
    }
    let done = rescue::run(&job, true);
    if done.held_elsewhere {
        tracing::info!("emergency service: another Candela drives the devices now; it does the rescue at its start");
    } else if done.stood_down {
        tracing::info!("emergency service: Setup is replacing or removing Candela's files; it does nothing");
    } else if !done.nothing {
        tracing::info!("emergency service: done ({} fan or pump channel(s) rescued); it ends", done.rescued.len());
    }
    0
}

/// What the guard does once the link said the service is gone or frozen.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Act {
    /// Gone and nothing recorded: it just ends.
    Nothing,
    /// Setup works on the files ([`files_changing`]): it ends without touching
    /// anything, a frozen service included (Setup ends that one).
    StandDown,
    /// Frozen: it ends the service, then rescues.
    EndAndRescue,
    /// Gone with something recorded.
    Rescue { handed_back: bool },
}

/// The guard's choice after `verdict` (`files_changing`: Setup's mark is there;
/// `anything`: whether anything is recorded, asked only when it matters).
fn act(verdict: Verdict, files_changing: bool, anything: &dyn Fn() -> bool) -> Act {
    match verdict {
        _ if files_changing => Act::StandDown,
        Verdict::Frozen => Act::EndAndRescue,
        Verdict::Gone { handed_back } if anything() => Act::Rescue { handed_back },
        Verdict::Gone { .. } | Verdict::Wait => Act::Nothing,
    }
}

/// SIGINT, SIGHUP and SIGTERM are ignored: the guard ends by itself.
fn ignore_signals() {
    #[cfg(target_os = "linux")]
    // SAFETY: setting the disposition of three signals to "ignore", before any
    // thread of this process starts; no handler runs.
    unsafe {
        libc::signal(libc::SIGINT, libc::SIG_IGN);
        libc::signal(libc::SIGHUP, libc::SIG_IGN);
        libc::signal(libc::SIGTERM, libc::SIG_IGN);
    }
}

/// Asks Windows to end this process after the service at a shutdown or a sign-out
/// ([`crate::session_events::GUARD_SHUTDOWN_LEVEL`]; nothing elsewhere).
pub(crate) fn end_after_the_service() {
    #[cfg(windows)]
    {
        use windows::Win32::System::Threading::SetProcessShutdownParameters;
        /// `SHUTDOWN_NORETRY`: ended without asking the user when it takes long.
        const NO_RETRY: u32 = 1;
        // SAFETY: a plain call without pointers. Without it the guard is only ended
        // earlier, which the service notices (`spawn_guard`).
        let _ = unsafe { SetProcessShutdownParameters(crate::session_events::GUARD_SHUTDOWN_LEVEL, NO_RETRY) };
    }
}

/// The link's bytes as they come, read on a thread of their own.
struct Watcher {
    rx: mpsc::Receiver<Option<Vec<u8>>>,
    link: Link,
}

impl Watcher {
    fn new(mut input: impl Read + Send + 'static) -> Self {
        let (tx, rx) = mpsc::channel();
        let _ = std::thread::Builder::new().name("link".into()).spawn(move || {
            let mut buf = [0u8; 256];
            loop {
                match input.read(&mut buf) {
                    Ok(0) | Err(_) => {
                        let _ = tx.send(None);
                        return;
                    }
                    Ok(n) => {
                        if tx.send(Some(buf[..n].to_vec())).is_err() {
                            return;
                        }
                    }
                }
            }
        });
        Self { rx, link: Link::default() }
    }

    /// Wakes up every `wake` until the service is gone or frozen; `None` as soon as
    /// a wake-up finds `stand_down` true.
    fn watch(&mut self, wake: Duration, stand_down: &dyn Fn() -> bool) -> Option<Verdict> {
        loop {
            let until = Instant::now() + wake;
            let mut bytes = Vec::new();
            loop {
                match self.rx.recv_timeout(until.saturating_duration_since(Instant::now())) {
                    Ok(Some(b)) => bytes.extend(b),
                    Ok(None) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                        // What came just before ("handed back", then the end) counts.
                        if !bytes.is_empty() {
                            self.link.woke(&bytes);
                        }
                        return Some(self.link.closed());
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => break,
                }
            }
            if stand_down() {
                return None;
            }
            if self.link.woke(&bytes) == Verdict::Frozen {
                return Some(Verdict::Frozen);
            }
        }
    }

    /// Whether the pipe closed within `limit` (the service it ended is gone).
    fn closed_within(&self, limit: Duration) -> bool {
        let until = Instant::now() + limit;
        loop {
            match self.rx.recv_timeout(until.saturating_duration_since(Instant::now())) {
                Ok(Some(_)) => {}
                Ok(None) | Err(mpsc::RecvTimeoutError::Disconnected) => return true,
                Err(mpsc::RecvTimeoutError::Timeout) => return false,
            }
        }
    }
}

/// The service's process, to end it when it stands still.
struct Service {
    pid: u32,
    /// Windows: opened at the guard's start, while it surely is the service.
    #[cfg(windows)]
    handle: Option<windows::Win32::Foundation::HANDLE>,
}

impl Service {
    fn open(pid: u32) -> Self {
        #[cfg(windows)]
        {
            use windows::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE};
            // SAFETY: a plain call; the handle is kept for the guard's whole run.
            let handle = unsafe { OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, false, pid) }.ok();
            Self { pid, handle }
        }
        #[cfg(not(windows))]
        Self { pid }
    }

    /// Ends it at once.
    fn end(&self) {
        #[cfg(windows)]
        {
            use windows::Win32::System::Threading::TerminateProcess;
            let Some(handle) = self.handle else {
                tracing::error!("emergency service: Candela (process {}) can't be ended", self.pid);
                return;
            };
            // SAFETY: the handle opened at the start, with the right to end it.
            if let Err(e) = unsafe { TerminateProcess(handle, FROZEN_EXIT) } {
                tracing::error!("emergency service: Candela (process {}) can't be ended: {e}", self.pid);
            }
        }
        #[cfg(target_os = "linux")]
        {
            // SAFETY: a plain call. The pipe is still open, so the process is the
            // service (its pid can't have been reused).
            if unsafe { libc::kill(self.pid as libc::pid_t, libc::SIGKILL) } != 0 {
                tracing::error!(
                    "emergency service: Candela (process {}) can't be ended: {}",
                    self.pid,
                    std::io::Error::last_os_error()
                );
            }
        }
        #[cfg(not(any(windows, target_os = "linux")))]
        tracing::error!("emergency service: Candela (process {}) can't be ended on this system", self.pid);
    }
}

// --- The service's side --------------------------------------------------------------

/// The guard the service started, and its link.
struct Running {
    child: Child,
    /// To the thread that writes the guard's stdin.
    tx: mpsc::Sender<u8>,
}

#[derive(Default)]
struct Guard {
    /// What it is started with (none: not started in this run).
    args: Option<Vec<String>>,
    running: Option<Running>,
    /// When it was started, the last hour's.
    starts: VecDeque<Instant>,
    /// Not started because Setup works on the files (said once).
    held_off: bool,
    /// Why none runs, since a start failed or the last hour allows none ([`down_view`]).
    down: Option<Down>,
    /// That the last hour allows no start was logged.
    at_limit: bool,
}

/// Why the emergency service isn't running though this run has one.
#[derive(Clone, Debug, PartialEq)]
enum Down {
    /// It ended [`MAX_STARTS`] times within an hour: none is started before then.
    TooOften { again: Instant },
    /// It can't be started, and why.
    Failed(String),
}

static GUARD: Mutex<Guard> = Mutex::new(Guard {
    args: None,
    running: None,
    starts: VecDeque::new(),
    held_off: false,
    down: None,
    at_limit: false,
});
/// The service said it handed its fans back, or ended its guard: nothing more is
/// sent, and no guard is started again.
static HANDED_BACK: AtomicBool = AtomicBool::new(false);
/// This service ends for another to start in its place ([`new_service_follows`]).
static FOLLOWED: AtomicBool = AtomicBool::new(false);

/// Whether a run with `ov` (`demo`: a demo, by the flag or the settings) has an
/// emergency service: not a demo (but for the tests' switch), not with `--no-guard`.
pub fn wanted(ov: &Overrides, demo: bool) -> bool {
    !ov.no_guard && (!demo || ov.guard_on_demo)
}

/// Starts the emergency service, if this run has one (`config`: the service's
/// configuration file). Called once the hardware claim is held, before any device
/// is opened.
pub fn start(config: &Path, ov: &Overrides, demo: bool) {
    if !wanted(ov, demo) {
        if ov.no_guard {
            tracing::warn!("--no-guard: no emergency service in this run");
        }
        return;
    }
    let mut args = vec![ARG.to_string(), OF_ARG.into(), std::process::id().to_string(), "--config".into()];
    args.push(config.display().to_string());
    for (on, arg) in [(ov.no_hid, "--no-hid"), (ov.experimental, "--experimental"), (demo, "--demo"), (demo && ov.guard_on_demo, DEMO_ARG)] {
        if on {
            args.push(arg.into());
        }
    }
    let mut g = lock(&GUARD);
    g.args = Some(args);
    spawn_guard(&mut g);
}

/// Why no other process of the service's may be started now
/// ([`candela_smbus::card_bus`]): Windows shows an error box for a program started
/// while the session ends, and Setup needs the program files free.
#[cfg(windows)]
pub fn process_may_start() -> Result<(), String> {
    if crate::session_events::shutting_down() {
        return Err("Windows is ending the session".into());
    }
    if files_changing() {
        return Err("Setup is replacing or removing Candela's files".into());
    }
    Ok(())
}

/// Starts the guard with the arguments kept, if the last hour allows, Setup doesn't
/// work on the files and Windows isn't ending the session.
fn spawn_guard(g: &mut Guard) {
    let Some(args) = g.args.clone() else {
        return;
    };
    if crate::session_events::shutting_down() {
        return;
    }
    if files_changing() {
        if !g.held_off {
            tracing::info!("Setup is replacing or removing Candela's files: the emergency service starts once it has finished");
            g.held_off = true;
        }
        return;
    }
    g.held_off = false;
    if !may_start(g, Instant::now()) {
        return;
    }
    let Ok(exe) = std::env::current_exe() else {
        tracing::error!("the emergency service can't be started: this program's file isn't known");
        g.down = Some(Down::Failed("this program's file isn't known".into()));
        return;
    };
    match spawn_detached(&exe, &args) {
        Ok(mut child) => {
            let Some(mut stdin) = child.stdin.take() else {
                let _ = child.kill();
                tracing::error!("the emergency service can't be started: it has no link");
                g.down = Some(Down::Failed("it has no link".into()));
                return;
            };
            let (tx, rx) = mpsc::channel::<u8>();
            let writer = std::thread::Builder::new().name("guard-link".into()).spawn(move || {
                // (Ends with a guard that is gone: while it runs, the pipe stays open
                // until the service ends.)
                for b in rx {
                    if stdin.write_all(&[b]).and_then(|()| stdin.flush()).is_err() {
                        return;
                    }
                }
            });
            if writer.is_err() {
                tracing::error!("the emergency service's link can't be started");
            }
            tracing::info!("emergency service started (process {})", child.id());
            g.running = Some(Running { child, tx });
            g.down = None;
        }
        Err(e) => {
            tracing::error!("the emergency service can't be started: {e}");
            g.down = Some(Down::Failed(e.to_string()));
        }
    }
}

/// Whether the last hour allows another start of the guard at `now` ([`MAX_STARTS`]),
/// counted then. Once it doesn't, the log says so (once), and why none runs is
/// [`Down::TooOften`], unless the last start failed: then that stays the reason.
fn may_start(g: &mut Guard, now: Instant) -> bool {
    while g.starts.front().is_some_and(|t| now.duration_since(*t) > HOUR) {
        g.starts.pop_front();
    }
    if g.starts.len() < MAX_STARTS {
        g.starts.push_back(now);
        g.at_limit = false;
        return true;
    }
    let again = g.starts.front().map_or(now, |first| *first + HOUR);
    if !std::mem::replace(&mut g.at_limit, true) {
        let minutes = again.saturating_duration_since(now).as_secs().div_ceil(60);
        let what = if matches!(g.down, Some(Down::Failed(_))) { "couldn't be started" } else { "ended" };
        tracing::error!(
            "the emergency service {what} {MAX_STARTS} times within an hour: Candela starts no other \
             for {minutes} min, so fans and pumps aren't rescued meanwhile should it crash or freeze"
        );
    }
    if !matches!(g.down, Some(Down::Failed(_))) {
        g.down = Some(Down::TooOften { again });
    }
    false
}

/// Why the emergency service isn't running, for every page (`GET /api/status`): `null`
/// while it runs, and in a run that has none (a demo, `--no-guard`); else `why` is
/// `too_often`, with `again_in_s` until the next one may start, or `failed`, with the
/// `error`.
pub fn down_view() -> serde_json::Value {
    view(lock(&GUARD).down.as_ref(), Instant::now())
}

/// [`down_view`], or while it runs but the channels fan control took over can't be
/// recorded for it (`guard::records`): `why` `records`, with the `error`.
pub fn status_view(state: &AppState) -> serde_json::Value {
    match (down_view(), state.fans.records_trouble()) {
        (serde_json::Value::Null, Some(error)) => serde_json::json!({ "why": "records", "error": error }),
        (down, _) => down,
    }
}

fn view(down: Option<&Down>, now: Instant) -> serde_json::Value {
    match down {
        None => serde_json::Value::Null,
        Some(Down::TooOften { again }) => serde_json::json!({
            "why": "too_often",
            "starts": MAX_STARTS,
            "again_in_s": again.saturating_duration_since(now).as_secs(),
        }),
        Some(Down::Failed(error)) => serde_json::json!({ "why": "failed", "error": error }),
    }
}

/// `exe args` without a window and in a process group of its own, its stdin a pipe.
fn spawn_detached(exe: &Path, args: &[String]) -> std::io::Result<Child> {
    let command = || {
        let mut cmd = Command::new(exe);
        cmd.args(args).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null());
        cmd
    };
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP, and out of a job that would
        // end it with the service (a terminal's), where the job allows.
        const FLAGS: u32 = 0x0800_0000 | 0x0000_0200;
        const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
        match command().creation_flags(FLAGS | CREATE_BREAKAWAY_FROM_JOB).spawn() {
            Ok(child) => Ok(child),
            Err(_) => command().creation_flags(FLAGS).spawn(),
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command().process_group(0).spawn()
    }
    #[cfg(not(any(windows, unix)))]
    command().spawn()
}

/// Follows the service once fan control runs: beats while it is alive, says when it
/// sleeps, and starts the guard again should it end. Also opens the records (after
/// the start's rescue), for fan control to write.
pub fn follow(state: Arc<AppState>) {
    if lock(&GUARD).args.is_none() {
        return;
    }
    let spawned = std::thread::Builder::new().name("guard".into()).spawn(move || {
        let mut beats = Beats::default();
        loop {
            std::thread::sleep(WAKE);
            if HANDED_BACK.load(Ordering::SeqCst) {
                continue;
            }
            let mut g = lock(&GUARD);
            let ended = g.running.as_mut().map(|r| r.child.try_wait());
            match ended {
                Some(Ok(None)) => {}
                Some(Ok(Some(status))) => {
                    if status.success() && files_changing() {
                        tracing::info!("the emergency service stood down: Setup is replacing or removing Candela's files");
                    } else if crate::session_events::shutting_down() {
                        tracing::info!("the emergency service ended with the session ({status})");
                    } else {
                        // (Whether another starts, `spawn_guard` says.)
                        tracing::warn!("the emergency service ended ({status})");
                    }
                    beats.start_anew(&mut g);
                    continue;
                }
                Some(Err(e)) => {
                    tracing::warn!("the emergency service can't be followed ({e})");
                    beats.start_anew(&mut g);
                    continue;
                }
                None => {
                    beats.start_anew(&mut g);
                    continue;
                }
            }
            let asleep = crate::session_events::asleep(&state);
            let alive = || state.fans.last_round().is_some_and(|t| t.elapsed() < ALIVE_WITHIN);
            let wanted = candela_drivers::asetek::rescue_wanted;
            let Some(byte) = beats.next_byte(asleep, alive, wanted) else {
                continue;
            };
            if let Some(r) = &g.running {
                let _ = r.tx.send(byte);
            }
        }
    });
    if let Err(e) = spawned {
        tracing::error!("the emergency service can't be followed: {e}");
    }
}

/// What the guard's thread keeps between its wake-ups.
#[derive(Debug, Default)]
struct Beats {
    /// "Asleep" went out, and no beat since.
    said_asleep: bool,
    /// The beat is held, and the log said why ([`beat_held`]).
    said_held: bool,
    /// The guard running now counts its silent wake-ups: a beat reached it since it
    /// started or since the last "asleep" (`link::Link::woke` counts only after one).
    counted: bool,
}

impl Beats {
    /// The guard ended or can't be followed, or none runs: it is let go of, and another
    /// is started where that may be ([`spawn_guard`]). The new one counts from its first
    /// beat on, whatever its process id (Windows may give it the old one's).
    fn start_anew(&mut self, g: &mut Guard) {
        g.running = None;
        spawn_guard(g);
        self.counted = false;
    }

    /// What this wake-up sends the guard: "asleep" once while the service sleeps; a beat
    /// while fan control is `alive` and no driver asks for the rescue ([`beat_held`]);
    /// otherwise nothing. While the beat is held, one beat still goes out after an
    /// "asleep" and to a guard started anew (`counted` is cleared then): only after a
    /// beat does the guard count the silent wake-ups that end the service, and without
    /// that the rescue would never come.
    fn next_byte(&mut self, asleep: bool, alive: impl FnOnce() -> bool, wanted: impl FnOnce() -> Option<String>) -> Option<u8> {
        if asleep {
            if self.said_asleep {
                return None;
            }
            (self.said_asleep, self.counted) = (true, false);
            return Some(link::ASLEEP);
        }
        if !alive() || (beat_held(wanted(), &mut self.said_held) && self.counted) {
            return None;
        }
        (self.said_asleep, self.counted) = (false, true);
        Some(link::BEAT)
    }
}

/// Whether the beat stops because a driver asks for the emergency service: a device it
/// can't reach any more keeps its fans at their last speeds, and only the emergency
/// service's rescue changes that, once it has ended this service for standing still
/// (`wanted`: [`candela_drivers::asetek::rescue_wanted`], a cooler Silicon Labs' library
/// hasn't reached for 30 s while Candela sets its pump or fans). Said once in the log,
/// before the first beat that doesn't go out.
fn beat_held(wanted: Option<String>, said: &mut bool) -> bool {
    match wanted {
        Some(why) => {
            if !*said {
                tracing::warn!("{why}");
                *said = true;
            }
            true
        }
        None => {
            *said = false;
            false
        }
    }
}

/// The service's start, before it opens any device: the recorded channels an
/// earlier run left (the guard and `candelaw`'s helper may have been ended too)
/// get their rescue, and the records are opened for fan control. Then the guard is
/// followed.
pub fn at_start(state: &Arc<AppState>) {
    let (cfg, ov) = (lock(&state.config).clone(), state.overrides.clone());
    let demo = ov.demo(&cfg);
    // A demo records nothing, and leaves what a real run left alone.
    if !demo || ov.guard_on_demo {
        let job = rescue::Job {
            config: state.config_path.clone(),
            no_hid: ov.no_hid,
            experimental: ov.experimental,
            demo,
        };
        rescue::channels(&job, &cfg, &ov, rescue::RealOpen::next_to(&state.config_path));
        state.fans.open_records(&state.config_path, demo);
    }
    follow(Arc::clone(state));
}

/// This service ends so that another starts in its place (the page's restart with
/// administrator rights): its guard is ended after the hand-back, see
/// [`handed_back`].
#[cfg_attr(not(windows), allow(dead_code))]
pub fn new_service_follows() {
    FOLLOWED.store(true, Ordering::SeqCst);
}

/// The service ends on purpose and has handed its fans back: the records of those
/// that got their exit settings go. When a new service follows (an update's
/// restart, [`new_service_follows`], the session's end, which a cancelled one
/// follows with a new service) the guard is ended now and doesn't outlive this
/// process; the next start rescues what is left. Otherwise (a quit) it hears that
/// the fans are handed back, and rescues what is left once this process is gone.
/// Nothing more is sent, and no guard is started again.
pub fn handed_back(state: &AppState) {
    state.fans.records_after_hand_back(&state.devices.fans_left());
    HANDED_BACK.store(true, Ordering::SeqCst);
    let follows = new_service_comes(state);
    let mut g = lock(&GUARD);
    if follows {
        if let Some(mut r) = g.running.take() {
            stand_down(&mut r.child);
        }
    } else if let Some(r) = &g.running {
        let _ = r.tx.send(link::HANDED_BACK);
    }
}

/// Whether another service starts once this one has ended: an update's restart,
/// [`new_service_follows`], or the session's end (a cancelled one starts a new
/// service; otherwise the PC goes off or the account signs out).
fn new_service_comes(state: &AppState) -> bool {
    FOLLOWED.load(Ordering::SeqCst) || lock(&state.restart).is_some() || state.session.is_ending()
}

/// Ends the guard `child` and waits for it: it never rescues then.
fn stand_down(child: &mut Child) {
    let pid = child.id();
    match child.kill() {
        Ok(()) => {
            let _ = child.wait();
            tracing::info!("the emergency service (process {pid}) is ended: Candela starts again and does the rescue itself");
        }
        // (Already gone.)
        Err(_) => {
            let _ = child.try_wait();
        }
    }
}

#[cfg(test)]
mod tests;
