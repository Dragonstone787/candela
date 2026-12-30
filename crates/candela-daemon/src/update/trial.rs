//! A new version's trial: after the service installed an update itself, the old
//! version's files (`<name>.old`) stay until the new version has shown that it
//! works, and if it doesn't the old ones are put back and the old version runs
//! again. Without this, one broken release would break every installation that
//! installs updates on its own.
//!
//! The new version works once it has loaded its settings, listens on its port and
//! answers its own `GET /api/status`. Then it confirms the update: the journal
//! (`journal.rs`) and the `.old` files go. It has [`TRIAL_TIME`] from its start for
//! that. It fails when it doesn't answer in time, stops with an error or a panic
//! before answering, or crashes; then whoever notices first takes the journal (only
//! one process can, see [`journal::claim`]), puts the old files back, records the
//! failed version in the journal (the updater doesn't install it again on its own),
//! and starts the old version in its place:
//!
//! - the new version itself, for a missed deadline, an error or a panic;
//! - on Windows also the helper the old version leaves behind: the old program,
//!   run from its `.old` file as `candela --restart-after-update PID ARGS...`,
//!   which waits for the old process to end, starts the new version with the same
//!   arguments and watches it, so a crash is noticed too ([`helper`]). On Linux the
//!   new version replaces the old process (same PID, which systemd follows), so
//!   there is no helper; a crash is noticed at the next start (systemd's
//!   `Restart=on-failure` starts it again);
//! - the next start, when a new version has started [`TRIAL_STARTS`] times without
//!   answering, and when a swap was cut short (a power cut while files moved).
//!
//! Installs made with `candela update --install` (and so "Install with
//! administrator rights") have no trial: the service that runs next may lack the
//! rights to put files back, so their journal only covers the swap itself.

use super::journal::{self, Journal, Phase, Seen};
use super::{PROGRAM, UPDATED_FROM_ARG, Version};
use crate::state::lock;
use std::ffi::OsString;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// How long a new version has from its start to answer its own status request.
pub const TRIAL_TIME: Duration = Duration::from_secs(60);
/// How many starts a new version gets to answer before the old one is put back:
/// two, since a start can end for other reasons (the PC shuts down).
pub const TRIAL_STARTS: u32 = 2;
/// How long the helper watches a new version at most: its trial time and some.
const HELPER_TIME: Duration = Duration::from_secs(90);
/// How often the trial and the helper look.
const POLL: Duration = Duration::from_millis(250);
/// The service's exit code after it put the old version back and handed over.
pub const EXIT_ROLLED_BACK: i32 = 4;
/// `candela --restart-after-update PID ARGS...`: the helper (see [`helper`]).
pub const HELPER_ARG: &str = "--restart-after-update";

/// Whether `a` and `b` name the same version (`v0.2` is `0.2.0`).
fn same_version(a: &str, b: &str) -> bool {
    match (Version::parse(a), Version::parse(b)) {
        (Some(x), Some(y)) => x == y,
        _ => a.trim() == b.trim(),
    }
}

/// What a start of the service does about an earlier update.
#[derive(Debug, PartialEq, Eq)]
pub enum Start {
    /// Nothing pending (or a journal of versions other than this one, left from
    /// before something else replaced the files): leftovers go.
    Clean,
    /// This is the new version of an update, on trial: this is start `starts`.
    Trial { starts: u32 },
    /// The old files go back (`reason`); `restart`: this process is the new version
    /// and hands over to the old one. `record`: the new version failed, so the
    /// journal stays as the record of it.
    RollBack {
        reason: String,
        restart: bool,
        record: bool,
    },
    /// This is the version an update went back to: the record stays.
    RolledBack,
}

/// What a start of version `me` does, given the program folder's journal.
pub fn on_start(journal: Option<&Journal>, me: &str) -> Start {
    let Some(j) = journal else {
        return Start::Clean;
    };
    let (is_from, is_to) = (same_version(&j.from, me), same_version(&j.to, me));
    match &j.phase {
        Phase::Swapping if is_from || is_to => Start::RollBack {
            reason: format!("the update from {} to {} was cut short", j.from, j.to),
            restart: is_to,
            record: false,
        },
        Phase::Trial { starts } if is_to && *starts >= TRIAL_STARTS => Start::RollBack {
            reason: format!("Candela {} started {starts} times without answering", j.to),
            restart: true,
            record: true,
        },
        Phase::Trial { starts } if is_to => Start::Trial { starts: starts + 1 },
        Phase::RolledBack { .. } if is_from => Start::RolledBack,
        _ => Start::Clean,
    }
}

/// Takes the journal of `dir` if it is the update from `from` to `to` (in phase
/// trial, or swapping), puts the old files back, and records why when `record`
/// (else the journal goes). `false` when it isn't there any more (someone else
/// settled it) or the files couldn't be put back.
fn put_back(dir: &Path, from: &str, to: &str, reason: &str, record: bool) -> bool {
    let Some(claim) = journal::claim(dir) else {
        return false;
    };
    let j = claim.journal.clone();
    let ours = same_version(&j.from, from)
        && same_version(&j.to, to)
        && matches!(j.phase, Phase::Trial { .. } | Phase::Swapping);
    if !ours {
        claim.release();
        return false;
    }
    if let Err(e) = journal::roll_back(dir, &j) {
        tracing::error!("{reason}, and Candela {from} could not be put back: {e}");
        claim.release();
        return false;
    }
    if record {
        let done = Journal {
            phase: Phase::RolledBack {
                reason: reason.to_string(),
            },
            ..j
        };
        if let Err(e) = claim.put(&done) {
            tracing::warn!("{}: {e}", dir.join(journal::FILE).display());
        }
    } else {
        claim.finish();
    }
    tracing::warn!("{reason}: Candela {from} is back");
    true
}

/// The update `dir`'s journal records as being tried: (from, to).
fn trial_of(dir: &Path) -> Option<(String, String)> {
    journal::load(dir)
        .filter(|j| matches!(j.phase, Phase::Trial { .. }))
        .map(|j| (j.from, j.to))
}

/// Whether `dir`'s journal records an update as being tried.
pub fn recorded(dir: &Path) -> bool {
    trial_of(dir).is_some()
}

/// The file an updater's copy is of: `candela.exe` for `candela.exe.old`,
/// `candela.exe.2.old`, `candela.exe.failed.old` and `candela.exe.failed.2.old`.
fn copy_of(file: &str) -> Option<&str> {
    let rest = file.strip_suffix(".old")?;
    let rest = match rest.rsplit_once('.') {
        Some((head, n)) if !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) => head,
        _ => rest,
    };
    Some(rest.strip_suffix(".failed").unwrap_or(rest))
}

/// Deletes what earlier updates left in the program folder: the copies they kept
/// of Candela's files (`<name>.old` and the like, of the files of this version's
/// package or of an update's journal `journal`) and the download folder. Other
/// `.old` files may be someone else's (Candela can live in a folder of other
/// programs) and stay. Files still in use stay until the next start.
pub fn remove_leftovers(dir: &Path, journal: Option<&Journal>) {
    let known = |name: &str| {
        super::PACKAGE_FILES
            .iter()
            .copied()
            .chain(
                journal
                    .into_iter()
                    .flat_map(|j| j.files.iter().map(|m| m.name.as_str())),
            )
            .any(|k| k.eq_ignore_ascii_case(name))
    };
    if let Ok(entries) = std::fs::read_dir(dir) {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.eq_ignore_ascii_case(super::PROBE) || copy_of(&name).is_some_and(known) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
    let _ = std::fs::remove_dir_all(dir.join(super::STAGING));
    if old_staging(dir) {
        let _ = std::fs::remove_dir_all(dir.join(OLD_STAGING));
    }
}

/// The download folder's name before 0.2: a name other programs use too.
const OLD_STAGING: &str = "update";

/// Whether `dir`'s folder [`OLD_STAGING`] is a download folder Candela left: a real
/// folder (not a link) that holds nothing but the package, the unpacked `files`
/// and the error a run with administrator rights left. Anything else is somebody
/// else's, and stays.
fn old_staging(dir: &Path) -> bool {
    let folder = dir.join(OLD_STAGING);
    if !std::fs::symlink_metadata(&folder).is_ok_and(|m| m.is_dir()) {
        return false;
    }
    let Ok(entries) = std::fs::read_dir(&folder) else {
        return false;
    };
    entries.flatten().all(|e| {
        let name = e.file_name().to_string_lossy().into_owned();
        let kind = e.file_type().ok();
        match name.as_str() {
            "files" => kind.is_some_and(|k| k.is_dir()),
            n if n == super::ERROR_FILE || n.starts_with("candela-") && n.ends_with(".zip") => kind.is_some_and(|k| k.is_file()),
            _ => false,
        }
    })
}

/// Starts the old version, whose files are back in `dir`, in this process's place
/// with its arguments `args`: on Linux it replaces this process (and only returns
/// on failure); on Windows it starts and waits for this process to end, which the
/// caller then makes happen.
fn hand_over(dir: &Path, args: &[OsString]) {
    let mut cmd = std::process::Command::new(dir.join(PROGRAM));
    cmd.args(args);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        let e = cmd.exec();
        tracing::error!("the old version could not be started: {e}");
    }
    #[cfg(not(unix))]
    {
        cmd.arg(super::WAIT_PID_ARG)
            .arg(std::process::id().to_string());
        no_window(&mut cmd, args);
        if let Err(e) = cmd.spawn() {
            tracing::error!("the old version could not be started: {e}");
        }
    }
}

/// Windows: a service started without a window (the login task's `--background`)
/// starts the next one without a window too.
fn no_window(cmd: &mut std::process::Command, args: &[OsString]) {
    #[cfg(windows)]
    if args.iter().any(|a| a == "--background") {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP
        cmd.creation_flags(0x0800_0000 | 0x0000_0200);
    }
    #[cfg(not(windows))]
    let _ = (cmd, args);
}

/// This process's trial, while it lasts.
struct Gate {
    dir: PathBuf,
    from: String,
    to: String,
    /// The service's arguments, to start the old version with.
    args: Vec<OsString>,
    /// Where the service listens, once it does.
    serving: Option<SocketAddr>,
    /// Confirmed, or given up.
    settled: bool,
}

static GATE: Mutex<Option<Gate>> = Mutex::new(None);

/// At the service's start (after waiting for the version it replaced): undoes a
/// swap that was cut short, puts the old version back when this new one has
/// started too often without answering, and otherwise starts this version's trial
/// when it is on one, or deletes earlier updates' leftovers. `args`: the service's
/// arguments without the updater's own. `false`: the old version is back and runs
/// instead (on Windows it waits for this process to end), so this process must not
/// run the service.
pub fn starting(dir: &Path, args: Vec<OsString>) -> bool {
    let me = env!("CARGO_PKG_VERSION");
    journal::recover(dir);
    let found = journal::load(dir);
    match on_start(found.as_ref(), me) {
        Start::Clean => {
            if found.is_some() {
                journal::remove(dir);
            }
            remove_leftovers(dir, found.as_ref());
            true
        }
        Start::RolledBack => {
            remove_leftovers(dir, found.as_ref());
            true
        }
        Start::Trial { starts } => {
            let Some(mut j) = found else { return true };
            j.phase = Phase::Trial { starts };
            if let Err(e) = journal::save(dir, &j) {
                tracing::warn!("{}: {e}", dir.join(journal::FILE).display());
            }
            tracing::info!(
                "Candela {} replaced {} and is on trial (start {starts} of {TRIAL_STARTS}): the old files stay \
                 until it answers, at most {} s",
                j.to,
                j.from,
                TRIAL_TIME.as_secs()
            );
            *lock(&GATE) = Some(Gate {
                dir: dir.to_path_buf(),
                from: j.from,
                to: j.to,
                args,
                serving: None,
                settled: false,
            });
            if let Err(e) = std::thread::Builder::new()
                .name("update trial".into())
                .spawn(watch_trial)
            {
                tracing::warn!("update trial: cannot start: {e}");
            }
            true
        }
        Start::RollBack {
            reason,
            restart,
            record,
        } => {
            let Some(j) = found else { return true };
            if !put_back(dir, &j.from, &j.to, &reason, record) {
                return true;
            }
            if !restart {
                remove_leftovers(dir, Some(&j));
                return true;
            }
            hand_over(dir, &args);
            false
        }
    }
}

/// The service listens at `addr` (call once bound): the trial, if there is one,
/// asks it for its status from now on.
pub fn serving(addr: Option<SocketAddr>) {
    if let Some(g) = lock(&GATE).as_mut() {
        g.serving = addr;
    }
}

/// Whether this process is on trial still: no update is installed meanwhile.
pub fn pending() -> bool {
    lock(&GATE).as_ref().is_some_and(|g| !g.settled)
}

/// Marks the trial settled and returns it, unless it was already.
fn settle() -> Option<(PathBuf, String, String, Vec<OsString>)> {
    let mut gate = lock(&GATE);
    let g = gate.as_mut().filter(|g| !g.settled)?;
    g.settled = true;
    Some((g.dir.clone(), g.from.clone(), g.to.clone(), g.args.clone()))
}

/// The trial's thread: asks the service for its status once it listens, and
/// confirms the update when it answers or gives up when [`TRIAL_TIME`] passes.
fn watch_trial() {
    let start = Instant::now();
    loop {
        std::thread::sleep(POLL);
        let serving = match lock(&GATE).as_ref() {
            Some(g) if !g.settled => g.serving,
            _ => return,
        };
        if let Some(addr) = serving
            && crate::desktop::service_running(&addr.to_string())
        {
            confirm();
            return;
        }
        if start.elapsed() >= TRIAL_TIME {
            let me = env!("CARGO_PKG_VERSION");
            // Ends the process unless something else (an error on the main thread)
            // is giving up already, which ends it then.
            if give_up(&format!(
                "Candela {me} did not answer within {} s",
                TRIAL_TIME.as_secs()
            )) {
                std::process::exit(EXIT_ROLLED_BACK);
            }
            return;
        }
    }
}

/// The new version answered: the update stays. The old files go; those still in
/// use (the helper runs from the old program until it sees this) a little later,
/// or at the next start.
fn confirm() {
    let Some((dir, from, to, _)) = settle() else {
        return;
    };
    let Some(claim) = journal::claim(&dir) else {
        return;
    };
    let j = claim.journal.clone();
    if !(matches!(j.phase, Phase::Trial { .. })
        && same_version(&j.from, &from)
        && same_version(&j.to, &to))
    {
        claim.release();
        return;
    }
    claim.finish();
    tracing::info!("Candela {to} works: the update from {from} is confirmed");
    for _ in 0..40 {
        if journal::delete_asides(&dir, &j) == 0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    remove_leftovers(&dir, Some(&j));
}

/// The new version failed its trial (`reason`): the old files go back and the old
/// version starts in its place. On Linux this replaces the process; elsewhere the
/// caller ends it. `false` when the trial was settled already (by another thread).
fn give_up(reason: &str) -> bool {
    let Some((dir, from, to, args)) = settle() else {
        return false;
    };
    if put_back(&dir, &from, &to, reason, true) {
        hand_over(&dir, &args);
    }
    true
}

/// Runs the service (`run`): an error or a panic during this version's trial puts
/// the old version back, which then runs instead.
pub fn guard<T>(run: impl FnOnce() -> anyhow::Result<T>) -> anyhow::Result<T> {
    let me = env!("CARGO_PKG_VERSION");
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(run)) {
        Ok(Ok(v)) => Ok(v),
        Ok(Err(e)) => {
            if pending() {
                give_up(&format!("Candela {me} stopped with an error ({e:#})"));
            }
            Err(e)
        }
        Err(panic) => {
            if pending() {
                give_up(&format!("Candela {me} stopped with a panic"));
            }
            std::panic::resume_unwind(panic)
        }
    }
}

/// After starting the new version failed (`error`), in the old process: puts the
/// old files back, if the update is on trial, and starts the old version again in
/// this process's place. `false` when there was nothing to put back.
pub fn start_failed(dir: &Path, to: &str, args: &[OsString], error: &std::io::Error) -> bool {
    let from = env!("CARGO_PKG_VERSION");
    if !put_back(
        dir,
        from,
        to,
        &format!("Candela {to} could not be started ({error})"),
        true,
    ) {
        return false;
    }
    hand_over(dir, args);
    true
}

/// What the helper does next.
#[derive(Debug, PartialEq, Eq)]
enum Watch {
    Wait,
    /// Settled, or left for the next start.
    Done,
    /// Put the old version back (after stopping the new one when `stop`).
    RollBack {
        reason: String,
        stop: bool,
    },
}

/// The helper's decision, from what it sees of the journal, how the new version
/// ended (`None` while it runs; then its exit code, `None` for a signal) and
/// whether its time is up.
fn watch(seen: Seen, ended: Option<Option<i32>>, overdue: bool, to: &str) -> Watch {
    match (seen, ended) {
        (Seen::Settled, _) => Watch::Done,
        // Ended normally before it answered: stopped on purpose (Quit Candela). The
        // next start goes on with the trial.
        (Seen::Trial, Some(Some(0))) => Watch::Done,
        (Seen::Trial, Some(code)) => Watch::RollBack {
            reason: match code {
                Some(c) => format!("Candela {to} stopped (exit code {c}) before it answered"),
                None => format!("Candela {to} stopped before it answered"),
            },
            stop: false,
        },
        (Seen::Trial, None) if overdue => Watch::RollBack {
            reason: format!(
                "Candela {to} did not answer within {} s",
                HELPER_TIME.as_secs()
            ),
            stop: true,
        },
        // It ended while holding the journal: the next start finishes the job.
        (Seen::Busy, _) if overdue => Watch::Done,
        _ => Watch::Wait,
    }
}

/// `candela --restart-after-update PID ARGS...` (`args` without the first two),
/// run from the old program's `.old` file by the old service as it hands over to
/// an update on Windows: waits for process `pid` (that service) to end, starts the
/// new version with the service's arguments `ARGS` and watches its trial. It puts
/// the old version back and starts it again when the new one crashes or exits with
/// an error before answering, or doesn't answer within its time. Returns the exit
/// code.
pub fn helper(args: &[OsString]) -> i32 {
    let Some(pid) = args
        .first()
        .and_then(|p| p.to_str())
        .and_then(|p| p.parse::<u32>().ok())
    else {
        eprintln!("usage: candela {HELPER_ARG} PID [ARGS...]");
        return 2;
    };
    let service_args = &args[1..];
    crate::logging::init(service_args.iter().any(|a| a == "--background"));
    let Some(dir) = super::program_dir() else {
        return 1;
    };
    let me = env!("CARGO_PKG_VERSION");
    super::wait_for_exit(pid, Duration::from_secs(60));
    let trial = trial_of(&dir).filter(|(from, _)| same_version(from, me));
    let old_runs = super::process_alive(pid);
    let mut cmd = std::process::Command::new(dir.join(PROGRAM));
    cmd.args(new_version_args(service_args, me, old_runs.then_some(pid)));
    no_window(&mut cmd, service_args);
    let mut child = match cmd.spawn() {
        Ok(child) => child,
        Err(e) => {
            tracing::error!("the new version could not be started: {e}");
            if let Some((_, to)) = trial
                && put_back(
                    &dir,
                    me,
                    &to,
                    &format!("Candela {to} could not be started ({e})"),
                    true,
                )
            {
                start_again(&dir, service_args);
            }
            return 1;
        }
    };
    let Some((_, to)) = trial else {
        // Nothing to watch (an install without a trial).
        return 0;
    };
    tracing::info!(
        "watching Candela {to} (process {}) until it answers",
        child.id()
    );
    let mut started = Instant::now();
    let mut old_runs = old_runs;
    loop {
        std::thread::sleep(POLL);
        // While the old version still runs, the new one waits for it (it holds the
        // account's claim, see `instance.rs`): its time starts once that one ended.
        if old_runs {
            old_runs = super::process_alive(pid);
            started = Instant::now();
        }
        let ended = child.try_wait().ok().flatten().map(|status| status.code());
        let seen = journal::peek(&dir, me, &to);
        match watch(seen, ended, started.elapsed() >= HELPER_TIME, &to) {
            Watch::Wait => {}
            Watch::Done => return 0,
            Watch::RollBack { reason, stop } => {
                if stop {
                    let _ = child.kill();
                    let _ = child.wait();
                }
                if put_back(&dir, me, &to, &reason, true) {
                    start_again(&dir, service_args);
                }
                return 0;
            }
        }
    }
}

/// The arguments the helper starts the new version with: the service's, the version
/// it replaces, and that version's process while it still runs (`old`), which the
/// new one then waits for rather than finding the account's claim taken and
/// stopping.
fn new_version_args(service_args: &[OsString], me: &str, old: Option<u32>) -> Vec<OsString> {
    let mut args = service_args.to_vec();
    args.extend([UPDATED_FROM_ARG.into(), me.into()]);
    if let Some(pid) = old {
        args.extend([super::WAIT_PID_ARG.into(), pid.to_string().into()]);
    }
    args
}

/// The helper starts the old version, back in `dir`, with the service's arguments.
fn start_again(dir: &Path, args: &[OsString]) {
    let mut cmd = std::process::Command::new(dir.join(PROGRAM));
    cmd.args(args);
    no_window(&mut cmd, args);
    if let Err(e) = cmd.spawn() {
        tracing::error!("the old version could not be started again: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::update::journal::Moved;

    fn journal(from: &str, to: &str, phase: Phase) -> Journal {
        Journal {
            from: from.into(),
            to: to.into(),
            phase,
            files: vec![Moved {
                name: PROGRAM.into(),
                aside: Some(format!("{PROGRAM}.old")),
            }],
        }
    }

    #[test]
    fn a_start_finds_what_an_update_left() {
        assert_eq!(on_start(None, "0.2.0"), Start::Clean);
        let j = |phase| journal("0.1.0", "0.2.0", phase);

        // The new version's first and second start are its trial; the third puts the
        // old one back.
        assert_eq!(
            on_start(Some(&j(Phase::Trial { starts: 0 })), "0.2.0"),
            Start::Trial { starts: 1 }
        );
        assert_eq!(
            on_start(Some(&j(Phase::Trial { starts: 1 })), "v0.2"),
            Start::Trial { starts: 2 }
        );
        let Start::RollBack {
            reason,
            restart,
            record,
        } = on_start(Some(&j(Phase::Trial { starts: 2 })), "0.2.0")
        else {
            panic!("rolled back after {TRIAL_STARTS} starts");
        };
        assert!(restart && record && reason.contains("2 times"), "{reason}");

        // A swap cut short is undone, by either version; only the new one hands
        // over, and the update isn't held against the new version.
        assert_eq!(
            on_start(Some(&j(Phase::Swapping)), "0.2.0"),
            Start::RollBack {
                reason: "the update from 0.1.0 to 0.2.0 was cut short".into(),
                restart: true,
                record: false
            }
        );
        assert!(matches!(
            on_start(Some(&j(Phase::Swapping)), "0.1.0"),
            Start::RollBack {
                restart: false,
                record: false,
                ..
            }
        ));

        // The version that came back keeps the record.
        let rolled = j(Phase::RolledBack {
            reason: "it crashed".into(),
        });
        assert_eq!(on_start(Some(&rolled), "0.1.0"), Start::RolledBack);

        // Any other version: the folder changed since (Setup installed one), so the
        // journal is out of date and goes.
        for phase in [
            Phase::Swapping,
            Phase::Trial { starts: 1 },
            Phase::RolledBack {
                reason: String::new(),
            },
        ] {
            assert_eq!(
                on_start(Some(&j(phase.clone())), "0.3.0"),
                Start::Clean,
                "{phase:?}"
            );
        }
        assert_eq!(
            on_start(Some(&j(Phase::Trial { starts: 1 })), "0.1.0"),
            Start::Clean,
            "the old version itself"
        );
        assert_eq!(
            on_start(Some(&rolled), "0.2.0"),
            Start::Clean,
            "the failed version installed again"
        );
    }

    /// The helper starts the new version as an update's restart; while the old
    /// version still runs (slow to hand its devices back), with its process, so the
    /// new one waits for it instead of finding the account's claim taken.
    #[test]
    fn the_helper_starts_the_new_version_waiting_for_an_old_one_still_running() {
        let service: Vec<OsString> = vec!["--background".into()];
        let text = |args: Vec<OsString>| -> Vec<String> {
            args.into_iter().map(|a| a.into_string().unwrap()).collect()
        };
        assert_eq!(
            text(new_version_args(&service, "0.1.16", None)),
            ["--background", "--updated-from", "0.1.16"]
        );
        assert_eq!(
            text(new_version_args(&service, "0.1.16", Some(4242))),
            ["--background", "--updated-from", "0.1.16", "--wait-pid", "4242"]
        );
    }

    #[test]
    fn the_helper_decides_from_the_journal_and_the_new_version() {
        let to = "0.2.0";
        assert_eq!(
            watch(Seen::Trial, None, false, to),
            Watch::Wait,
            "still starting"
        );
        assert_eq!(
            watch(Seen::Settled, None, false, to),
            Watch::Done,
            "it answered"
        );
        assert_eq!(
            watch(Seen::Settled, Some(Some(EXIT_ROLLED_BACK)), false, to),
            Watch::Done,
            "it rolled back itself"
        );
        assert_eq!(
            watch(Seen::Trial, Some(Some(0)), false, to),
            Watch::Done,
            "stopped on purpose"
        );
        assert_eq!(
            watch(Seen::Trial, Some(Some(-1_073_741_819)), false, to),
            Watch::RollBack {
                reason: "Candela 0.2.0 stopped (exit code -1073741819) before it answered".into(),
                stop: false
            },
            "crashed"
        );
        assert!(matches!(
            watch(Seen::Trial, Some(None), false, to),
            Watch::RollBack { stop: false, .. }
        ));
        assert!(
            matches!(
                watch(Seen::Trial, None, true, to),
                Watch::RollBack { stop: true, .. }
            ),
            "hangs"
        );
        assert_eq!(
            watch(Seen::Busy, None, false, to),
            Watch::Wait,
            "it is confirming or rolling back"
        );
        assert_eq!(watch(Seen::Busy, Some(Some(1)), true, to), Watch::Done);
    }

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("candela-trial-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_failed_version_is_put_back_once_and_recorded() {
        let dir = temp_dir("put-back");
        std::fs::write(dir.join(PROGRAM), b"new").unwrap();
        std::fs::write(dir.join(format!("{PROGRAM}.old")), b"old").unwrap();
        journal::save(&dir, &journal("0.1.0", "0.2.0", Phase::Trial { starts: 1 })).unwrap();
        assert!(
            !put_back(&dir, "0.1.0", "0.3.0", "no", true),
            "another update's journal"
        );
        assert_eq!(
            trial_of(&dir),
            Some(("0.1.0".into(), "0.2.0".into())),
            "left alone"
        );

        assert!(put_back(&dir, "0.1.0", "0.2.0", "it crashed", true));
        assert_eq!(std::fs::read(dir.join(PROGRAM)).unwrap(), b"old");
        assert_eq!(
            journal::load(&dir).unwrap().phase,
            Phase::RolledBack {
                reason: "it crashed".into()
            }
        );
        assert!(
            !put_back(&dir, "0.1.0", "0.2.0", "again", true),
            "only once"
        );
        assert_eq!(std::fs::read(dir.join(PROGRAM)).unwrap(), b"old");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_swap_cut_short_is_undone_at_the_start_of_the_old_version() {
        let dir = temp_dir("cut-short");
        std::fs::write(dir.join(format!("{PROGRAM}.old")), b"old").unwrap();
        std::fs::write(dir.join(format!("{PROGRAM}.3.old")), b"").unwrap();
        std::fs::write(dir.join("notes.old"), b"someone else's").unwrap();
        let me = env!("CARGO_PKG_VERSION");
        journal::save(&dir, &journal(me, "99.0.0", Phase::Swapping)).unwrap();
        assert!(starting(&dir, Vec::new()), "the old version runs on");
        assert_eq!(std::fs::read(dir.join(PROGRAM)).unwrap(), b"old");
        assert!(journal::load(&dir).is_none(), "not held against 99.0.0");
        assert!(
            !dir.join(format!("{PROGRAM}.3.old")).exists(),
            "leftovers go"
        );
        assert!(dir.join("notes.old").exists(), "other files stay");
        assert!(!pending());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn leftovers_stay_while_the_record_of_a_failed_version_is_kept() {
        let dir = temp_dir("record");
        let me = env!("CARGO_PKG_VERSION");
        let rolled = journal(
            me,
            "99.0.0",
            Phase::RolledBack {
                reason: "it crashed".into(),
            },
        );
        journal::save(&dir, &rolled).unwrap();
        std::fs::write(dir.join(format!("{PROGRAM}.failed.old")), b"new").unwrap();
        assert!(starting(&dir, Vec::new()));
        assert_eq!(journal::load(&dir), Some(rolled), "the record stays");
        assert!(!dir.join(format!("{PROGRAM}.failed.old")).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_copies_of_candelas_files_are_leftovers() {
        assert_eq!(copy_of("candela.exe.old"), Some("candela.exe"));
        assert_eq!(copy_of("candela.exe.12.old"), Some("candela.exe"));
        assert_eq!(copy_of("candela.exe.failed.old"), Some("candela.exe"));
        assert_eq!(copy_of("candela.exe.failed.2.old"), Some("candela.exe"));
        assert_eq!(copy_of("notes.old"), Some("notes"));
        assert_eq!(copy_of("candela.exe"), None);

        let dir = temp_dir("leftovers");
        let names = [
            format!("{PROGRAM}.old"),
            "THIRD-PARTY-LICENSES.txt.1.old".to_string(),
            "added.dll.failed.old".to_string(),
            super::super::PROBE.to_string(),
            "notes.old".to_string(),
            "candela.old.txt".to_string(),
        ];
        for n in &names {
            std::fs::write(dir.join(n), b"").unwrap();
        }
        std::fs::create_dir_all(dir.join(super::super::STAGING)).unwrap();
        let mut j = journal("1.0.0", "2.0.0", Phase::Trial { starts: 1 });
        j.files.push(Moved {
            name: "added.dll".into(),
            aside: None,
        });
        remove_leftovers(&dir, Some(&j));
        let left: Vec<bool> = names.iter().map(|n| dir.join(n).exists()).collect();
        assert_eq!(left, [false, false, false, false, true, true], "{names:?}");
        assert!(!dir.join(super::super::STAGING).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// In a folder of everybody's (`~/.local/bin`) a folder or link `update` is
    /// somebody else's, unless it holds only what an old version's update left.
    #[test]
    fn a_folder_called_update_goes_only_when_candela_left_it() {
        let left = |name: &str, fill: &dyn Fn(&Path)| {
            let dir = temp_dir(name);
            fill(&dir);
            remove_leftovers(&dir, None);
            let there = std::fs::symlink_metadata(dir.join("update")).is_ok();
            let _ = std::fs::remove_dir_all(&dir);
            there
        };
        let candelas = left("update-candelas", &|d| {
            std::fs::create_dir_all(d.join("update/files")).unwrap();
            std::fs::write(d.join("update/files/candela"), b"").unwrap();
            std::fs::write(d.join("update/candela-linux-x64.zip"), b"").unwrap();
            std::fs::write(d.join("update").join(super::super::ERROR_FILE), b"").unwrap();
        });
        let someones = left("update-someones", &|d| {
            std::fs::create_dir_all(d.join("update")).unwrap();
            std::fs::write(d.join("update/my-script.sh"), b"").unwrap();
        });
        let file = left("update-file", &|d| std::fs::write(d.join("update"), b"#!/bin/sh\n").unwrap());
        #[cfg(unix)]
        let link = left("update-link", &|d| {
            std::fs::create_dir_all(d.join("elsewhere/files")).unwrap();
            std::os::unix::fs::symlink(d.join("elsewhere"), d.join("update")).unwrap();
        });
        #[cfg(not(unix))]
        let link = true;
        assert_eq!((candelas, someones, file, link), (false, true, true, true));
    }
}
