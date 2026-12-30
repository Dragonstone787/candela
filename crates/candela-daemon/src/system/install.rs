//! Installing a dependency from Settings → This PC on a thread of its own: with its
//! maker's own installer, which Candela downloads and checks itself
//! ([`super::official`]), and with winget, Windows' package manager, as the
//! fallback. Only the dependencies [`super::deps`] offers can be installed, one job
//! per dependency at a time; the page follows the job's step and progress.
//!
//! winget checks the package against the hash in its manifest and asks Windows
//! for administrator rights when the installer needs them. It is only ever started
//! while Candela has no administrator rights: winget is the App Installer's alias
//! in a folder of the user's that the user's programs can change, so with
//! Candela's rights it, and what it installs, would run with them too. And it only
//! follows when the direct way failed before anything ran ([`run`]).

// The winget parts run on Windows only; they are tested everywhere.
#![cfg_attr(not(windows), allow(dead_code))]

use super::official::DirectError;
use crate::state::lock;
use serde::Serialize;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How long an install may take, including the time the Windows prompt waits.
pub const TIMEOUT: Duration = Duration::from_secs(15 * 60);
/// How long a finished job's outcome stays on the page.
const KEEP: Duration = Duration::from_secs(10 * 60);
/// Why winget isn't used while Candela has administrator rights.
pub const ELEVATED: &str = "winget isn't used while Candela has administrator rights (it would run with them \
    too); Candela installs with the makers' own installers instead.";

/// A way to install a dependency.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Method {
    /// Its maker's own installer, which Candela downloads and checks.
    Direct,
    /// winget, Windows' package manager.
    Winget,
}

/// The ways to install a dependency, in the order they are tried: its maker's own
/// installer when Candela pins one (`pinned`), then winget, only while Candela has
/// no administrator rights (`admin`) and winget can install (`winget`).
pub fn methods(admin: Option<bool>, pinned: bool, winget: bool) -> Vec<Method> {
    let mut out = Vec::new();
    if pinned {
        out.push(Method::Direct);
    }
    if winget && admin != Some(true) {
        out.push(Method::Winget);
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum JobState {
    Running,
    Done,
    Failed,
}

/// What a running job is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    /// Downloading the maker's installer.
    Downloading,
    /// Checking the download: its size, its SHA-256 and its signature.
    Checking,
    /// Waiting for the user to answer the Windows prompt for administrator rights.
    Prompt,
    /// The installer (or winget) runs.
    Installing,
}

/// A job as the page shows it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct JobView {
    pub state: JobState,
    /// While it runs: what it is doing.
    pub step: Option<Step>,
    /// The way it installs, or installed.
    pub method: Option<Method>,
    /// While downloading: how far, from 0 to 1.
    pub progress: Option<f32>,
    pub message: String,
    /// Seconds since it started.
    pub elapsed_s: u64,
}

struct Job {
    state: JobState,
    step: Option<Step>,
    method: Option<Method>,
    progress: Option<f32>,
    message: String,
    started: Instant,
    finished: Option<Instant>,
}

/// The install jobs, by dependency id.
#[derive(Default)]
pub struct Jobs {
    jobs: Mutex<BTreeMap<String, Job>>,
}

/// How a running job tells the page what it is doing.
#[derive(Clone)]
pub struct Report {
    jobs: Arc<Jobs>,
    id: String,
}

impl Report {
    fn update(&self, change: impl FnOnce(&mut Job)) {
        if let Some(job) = lock(&self.jobs.jobs).get_mut(&self.id)
            && job.state == JobState::Running
        {
            change(job);
        }
    }

    /// The job is at `step`, the way `method`, and the page says `message`.
    pub fn step(&self, method: Method, step: Step, message: impl Into<String>) {
        let message = message.into();
        self.update(|job| {
            job.method = Some(method);
            job.step = Some(step);
            job.progress = None;
            job.message = message;
        });
    }

    /// How far the download is (0 to 1), and what the page says.
    pub fn progress(&self, fraction: f32, message: impl Into<String>) {
        let message = message.into();
        self.update(|job| {
            job.progress = Some(fraction.clamp(0.0, 1.0));
            job.message = message;
        });
    }
}

impl Jobs {
    /// The job of dependency `id`: running, or finished within [`KEEP`].
    pub fn view(&self, id: &str) -> Option<JobView> {
        let jobs = lock(&self.jobs);
        let job = jobs.get(id)?;
        if job.finished.is_some_and(|f| f.elapsed() > KEEP) {
            return None;
        }
        Some(JobView {
            state: job.state,
            step: job.step,
            method: job.method,
            progress: job.progress,
            message: job.message.clone(),
            elapsed_s: job.finished.unwrap_or_else(Instant::now).duration_since(job.started).as_secs(),
        })
    }

    /// Runs `work` for dependency `id` on a thread of its own, unless a job for it
    /// runs already (`Err`). `work` tells the page what it does through its
    /// [`Report`] and returns what to tell the user; `after` runs once it is done,
    /// with whether it succeeded.
    pub fn start(
        self: &Arc<Self>,
        id: &str,
        what: &str,
        work: impl FnOnce(&Report) -> Result<String, String> + Send + 'static,
        after: impl FnOnce(bool) + Send + 'static,
    ) -> Result<(), String> {
        {
            let mut jobs = lock(&self.jobs);
            if jobs.get(id).is_some_and(|j| j.state == JobState::Running) {
                return Err(format!("{what} is being installed already"));
            }
            jobs.insert(
                id.to_string(),
                Job {
                    state: JobState::Running,
                    step: None,
                    method: None,
                    progress: None,
                    message: format!("Starting to install {what}…"),
                    started: Instant::now(),
                    finished: None,
                },
            );
        }
        let report = Report {
            jobs: Arc::clone(self),
            id: id.to_string(),
        };
        let key = id.to_string();
        let what = what.to_string();
        std::thread::Builder::new()
            .name(format!("install {id}"))
            .spawn(move || {
                let result = work(&report);
                let ok = result.is_ok();
                match &result {
                    Ok(m) => tracing::info!("installing {what}: {m}"),
                    Err(e) => tracing::warn!("installing {what} failed: {e}"),
                }
                if let Some(job) = lock(&report.jobs.jobs).get_mut(&report.id) {
                    job.state = if ok { JobState::Done } else { JobState::Failed };
                    job.step = None;
                    job.progress = None;
                    job.message = result.unwrap_or_else(|e| e);
                    job.finished = Some(Instant::now());
                }
                after(ok);
            })
            .map(drop)
            .map_err(|e| {
                lock(&self.jobs).remove(&key);
                format!("cannot start the install: {e}")
            })
    }
}

/// What the page asked to install, and the ways to do it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    /// The dependency's name, for messages.
    pub what: String,
    /// The ways, in the order they are tried ([`methods`]).
    pub methods: Vec<Method>,
}

/// Installs the way `plan` says. The maker's own installer comes first (`direct`);
/// winget (`winget`) follows only when it is in the plan, and only when the direct
/// way failed before anything ran ([`DirectError::may_fall_back`]). The message
/// says which way installed it, and why winget did. `direct` and `winget` do the
/// work: the real ones in the install route, the tests' own here.
pub fn run(
    plan: &Plan,
    report: &Report,
    direct: impl FnOnce(&Report) -> Result<String, DirectError>,
    winget: impl FnOnce(&Report) -> Result<String, String>,
) -> Result<String, String> {
    let with_winget = plan.methods.contains(&Method::Winget);
    let mut direct_failed = None;
    if plan.methods.first() == Some(&Method::Direct) {
        match direct(report) {
            Ok(done) => return Ok(done),
            Err(e) if with_winget && e.may_fall_back() => {
                tracing::warn!("installing {}: {} Trying winget.", plan.what, e.text());
                direct_failed = Some(e);
            }
            Err(e) if e.may_fall_back() => {
                return Err(format!("{} Install it from its website instead.", e.text()));
            }
            Err(e) => return Err(e.text()),
        }
    }
    if !with_winget {
        return Err(format!("{} can't be installed from here.", plan.what));
    }
    report.step(
        Method::Winget,
        Step::Installing,
        format!("winget is installing {}… Windows may ask for permission.", plan.what),
    );
    let why = direct_failed
        .as_ref()
        .map(|e| format!(", because the direct way failed. {}", e.text()))
        .unwrap_or_else(|| ".".to_string());
    match winget(report) {
        Ok(done) => Ok(format!("{done} Candela used winget{why}")),
        Err(e) => Err(match &direct_failed {
            Some(first) => format!("{} winget couldn't install it either: {e}", first.text()),
            None => e,
        }),
    }
}

/// The arguments of a winget run for `package`: silent, without questions, from
/// the winget community source only, with the package's and the source's
/// agreements accepted (the page's Install button is that acceptance).
pub fn winget_args(package: &str, update: bool) -> Vec<String> {
    [
        if update { "upgrade" } else { "install" },
        "--id",
        package,
        "--exact",
        "--source",
        "winget",
        "--silent",
        "--accept-package-agreements",
        "--accept-source-agreements",
        "--disable-interactivity",
    ]
    .map(String::from)
    .to_vec()
}

/// The last lines of winget's output that say something: no progress bars or
/// spinners, at most `n`.
pub fn output_tail(text: &str, n: usize) -> Vec<String> {
    let lines: Vec<String> = text
        .split(['\r', '\n'])
        .map(str::trim)
        .filter(|l| l.chars().any(char::is_alphanumeric))
        // Progress lines: "██████▒▒▒  1.20 MB / 2.40 MB", "  45%".
        .filter(|l| !l.contains('█') && !l.contains('▒') && !l.ends_with('%'))
        .map(String::from)
        .collect();
    let mut tail: Vec<String> = Vec::new();
    for l in lines.into_iter().rev() {
        if tail.len() == n {
            break;
        }
        if !tail.contains(&l) {
            tail.push(l);
        }
    }
    tail.reverse();
    tail
}

/// Installs (or updates) `package` with winget and waits for it, at most
/// [`TIMEOUT`]. `Ok` holds what to tell the user. Never while Candela has
/// administrator rights.
#[cfg(windows)]
pub fn winget(package: &str, update: bool) -> Result<String, String> {
    if crate::winctl::is_admin() == Some(true) {
        return Err(ELEVATED.to_string());
    }
    let exe = super::win::winget().ok_or_else(|| {
        "winget isn't available on this PC: install App Installer from the Microsoft Store, or \
         download the program from its website."
            .to_string()
    })?;
    let (code, tail) = run_winget(&exe, &winget_args(package, update))?;
    outcome(code, &tail)
}

/// Runs winget with `args`, waits for it (at most [`TIMEOUT`]) and returns its exit
/// code and the end of its output.
#[cfg(windows)]
fn run_winget(exe: &std::path::Path, args: &[String]) -> Result<(u32, Vec<String>), String> {
    use std::io::Read;
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let mut child = Command::new(exe)
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("cannot start winget: {e}"))?;
    let read = |pipe: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            if let Some(p) = pipe {
                let _ = p.take(1 << 20).read_to_end(&mut bytes);
            }
            String::from_utf8_lossy(&bytes).into_owned()
        })
    };
    let out = read(child.stdout.take().map(|p| Box::new(p) as Box<dyn Read + Send>));
    let err = read(child.stderr.take().map(|p| Box::new(p) as Box<dyn Read + Send>));
    let deadline = Instant::now() + TIMEOUT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(250)),
            Ok(None) => {
                let _ = child.kill();
                return Err("winget did not finish within 15 minutes, so Candela stopped it.".into());
            }
            Err(e) => return Err(format!("waiting for winget: {e}")),
        }
    };
    let text = format!("{}\n{}", out.join().unwrap_or_default(), err.join().unwrap_or_default());
    // winget's codes are HRESULTs; the exit code carries their bits.
    let code = status.code().unwrap_or(-1) as u32;
    Ok((code, output_tail(&text, 3)))
}

/// What winget's exit `code` means for the user; `tail` is the end of its output,
/// added to failures it doesn't explain.
pub fn outcome(code: u32, tail: &[String]) -> Result<String, String> {
    let said = if tail.is_empty() {
        String::new()
    } else {
        format!(" winget said: {}", tail.join(" / "))
    };
    match code {
        0 => Ok("Installed.".into()),
        codes::UPDATE_NOT_APPLICABLE => Ok("Already up to date.".into()),
        codes::PACKAGE_ALREADY_INSTALLED => Ok("Already installed.".into()),
        codes::INSTALL_ALREADY_INSTALLED => Ok("Another version of it is installed already.".into()),
        codes::INSTALL_REBOOT_REQUIRED_TO_FINISH => Ok("Installed. Restart Windows to finish.".into()),
        codes::INSTALL_REBOOT_REQUIRED_FOR_INSTALL => {
            Err("Windows needs a restart before this can be installed; restart and try again.".into())
        }
        codes::INSTALL_CANCELLED_BY_USER | codes::HRESULT_CANCELLED => {
            Err("The installation was cancelled: the Windows prompt was declined or closed.".into())
        }
        codes::INSTALL_NO_NETWORK | codes::DOWNLOAD_FAILED => {
            Err(format!("The download failed: is this PC online?{said}"))
        }
        codes::SOURCE_OPEN_FAILED | codes::FAILED_TO_OPEN_ALL_SOURCES => {
            Err(format!("winget couldn't reach its package list: is this PC online?{said}"))
        }
        codes::INSTALL_BLOCKED_BY_POLICY | codes::BLOCKED_BY_POLICY => {
            Err("A policy on this PC blocks installing it.".into())
        }
        codes::INSTALLER_FAILED => Err(format!("Its installer reported an error.{said}")),
        codes::NO_APPLICATIONS_FOUND => Err(format!("winget doesn't know the package.{said}")),
        codes::INSTALLER_HASH_MISMATCH => Err(
            "The download didn't match the package's checksum, so winget didn't run it. Try again \
             later, or download it from its website."
                .into(),
        ),
        codes::INSTALL_IN_PROGRESS => Err("Another installation is running; try again once it is done.".into()),
        codes::COMMAND_REQUIRES_ADMIN => Err("winget needs administrator rights for this; run Candela with them and try again.".into()),
        codes::INSTALLER_PROHIBITS_ELEVATION => Err(
            "Its installer refuses to run with administrator rights, which Candela has: install it from \
             its website instead."
                .into(),
        ),
        codes::PACKAGE_AGREEMENTS_NOT_ACCEPTED | codes::SOURCE_AGREEMENTS_NOT_ACCEPTED => {
            Err(format!("winget wanted its agreements accepted in a window.{said}"))
        }
        codes::INVALID_CL_ARGUMENTS => Err(
            "This winget is too old for Candela's install: update App Installer from the Microsoft Store, \
             or install it from its website."
                .into(),
        ),
        other => Err(format!("winget stopped with code 0x{other:08X}.{said}")),
    }
}

/// winget's exit codes (HRESULTs), from its documented list of return codes
/// (`doc/windows/package-manager/winget/returnCodes.md` in microsoft/winget-cli).
pub mod codes {
    pub const INVALID_CL_ARGUMENTS: u32 = 0x8A15_0002;
    /// "Running ShellExecute failed": the installer ended with an error.
    pub const INSTALLER_FAILED: u32 = 0x8A15_0006;
    pub const DOWNLOAD_FAILED: u32 = 0x8A15_0008;
    pub const INSTALLER_HASH_MISMATCH: u32 = 0x8A15_0011;
    pub const NO_APPLICATIONS_FOUND: u32 = 0x8A15_0014;
    pub const COMMAND_REQUIRES_ADMIN: u32 = 0x8A15_0019;
    pub const UPDATE_NOT_APPLICABLE: u32 = 0x8A15_002B;
    pub const BLOCKED_BY_POLICY: u32 = 0x8A15_003A;
    pub const PACKAGE_AGREEMENTS_NOT_ACCEPTED: u32 = 0x8A15_0041;
    pub const SOURCE_OPEN_FAILED: u32 = 0x8A15_0045;
    pub const SOURCE_AGREEMENTS_NOT_ACCEPTED: u32 = 0x8A15_0046;
    pub const FAILED_TO_OPEN_ALL_SOURCES: u32 = 0x8A15_004B;
    pub const INSTALLER_PROHIBITS_ELEVATION: u32 = 0x8A15_0056;
    pub const PACKAGE_ALREADY_INSTALLED: u32 = 0x8A15_0061;
    pub const INSTALL_IN_PROGRESS: u32 = 0x8A15_0102;
    pub const INSTALL_NO_NETWORK: u32 = 0x8A15_0107;
    pub const INSTALL_REBOOT_REQUIRED_TO_FINISH: u32 = 0x8A15_0109;
    pub const INSTALL_REBOOT_REQUIRED_FOR_INSTALL: u32 = 0x8A15_010A;
    pub const INSTALL_CANCELLED_BY_USER: u32 = 0x8A15_010C;
    pub const INSTALL_ALREADY_INSTALLED: u32 = 0x8A15_010D;
    pub const INSTALL_BLOCKED_BY_POLICY: u32 = 0x8A15_010F;
    /// `HRESULT_FROM_WIN32(ERROR_CANCELLED)`: a declined Windows prompt.
    pub const HRESULT_CANCELLED: u32 = 0x8007_04C7;
}

#[cfg(not(windows))]
pub fn winget(_package: &str, _update: bool) -> Result<String, String> {
    Err("Installing is possible on Windows only.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wait_for(jobs: &Jobs, id: &str) -> JobView {
        let until = Instant::now() + Duration::from_secs(30);
        loop {
            let v = jobs.view(id).unwrap();
            if v.state != JobState::Running || Instant::now() > until {
                return v;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn a_job_runs_once_at_a_time_and_keeps_its_outcome() {
        let jobs = Arc::new(Jobs::default());
        assert!(jobs.view("pawnio").is_none());
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        let (done_tx, done_rx) = std::sync::mpsc::channel::<bool>();
        jobs.start("pawnio", "PawnIO", move |_| {
            rx.recv().unwrap();
            Ok("PawnIO is installed.".into())
        }, move |ok| done_tx.send(ok).unwrap())
        .unwrap();
        let v = jobs.view("pawnio").unwrap();
        assert_eq!((v.state, v.step, v.method), (JobState::Running, None, None));
        assert!(v.message.contains("Starting to install PawnIO"));
        // A second start while it runs is refused.
        let again = jobs.start("pawnio", "PawnIO", |_| Ok(String::new()), |_| {});
        assert!(again.unwrap_err().contains("already"));
        tx.send(()).unwrap();
        let v = wait_for(&jobs, "pawnio");
        assert_eq!((v.state, v.message.as_str()), (JobState::Done, "PawnIO is installed."));
        assert!(done_rx.recv_timeout(Duration::from_secs(30)).unwrap());
        // A failure is kept with its message, and the next try may start.
        jobs.start("pawnio", "PawnIO", |_| Err("no network".into()), |_| {}).unwrap();
        let v = wait_for(&jobs, "pawnio");
        assert_eq!((v.state, v.message.as_str()), (JobState::Failed, "no network"));
    }

    #[test]
    fn a_job_shows_its_steps_and_progress() {
        let jobs = Arc::new(Jobs::default());
        let (to_job, job_rx) = std::sync::mpsc::channel::<()>();
        let (job_tx, from_job) = std::sync::mpsc::channel::<()>();
        jobs.start("webview2", "WebView2", move |r| {
            r.step(Method::Direct, Step::Downloading, "Downloading… 0%");
            r.progress(0.5, "Downloading… 50%");
            job_tx.send(()).unwrap();
            job_rx.recv().unwrap();
            r.step(Method::Direct, Step::Prompt, "Waiting for the Windows prompt.");
            job_tx.send(()).unwrap();
            job_rx.recv().unwrap();
            Ok("Installed.".into())
        }, |_| {})
        .unwrap();
        from_job.recv_timeout(Duration::from_secs(30)).unwrap();
        let v = jobs.view("webview2").unwrap();
        assert_eq!((v.step, v.method, v.progress), (Some(Step::Downloading), Some(Method::Direct), Some(0.5)));
        assert_eq!(v.message, "Downloading… 50%");
        to_job.send(()).unwrap();
        from_job.recv_timeout(Duration::from_secs(30)).unwrap();
        let v = jobs.view("webview2").unwrap();
        assert_eq!((v.step, v.progress), (Some(Step::Prompt), None), "a new step drops the progress");
        to_job.send(()).unwrap();
        let v = wait_for(&jobs, "webview2");
        // Finished: no step, the way it took stays.
        assert_eq!((v.state, v.step, v.method), (JobState::Done, None, Some(Method::Direct)));
        let json = serde_json::to_value(&v).unwrap();
        assert_eq!((&json["state"], &json["method"], &json["step"]), (&serde_json::json!("done"), &serde_json::json!("direct"), &serde_json::Value::Null));
    }

    #[test]
    fn the_makers_installer_comes_first_and_winget_never_with_admin_rights() {
        use Method::*;
        assert_eq!(methods(Some(false), true, true), [Direct, Winget]);
        assert_eq!(methods(Some(false), true, false), [Direct]);
        assert_eq!(methods(Some(false), false, true), [Winget]);
        // With administrator rights: the maker's installer only.
        assert_eq!(methods(Some(true), true, true), [Direct]);
        assert!(methods(Some(true), false, true).is_empty());
        assert!(methods(None, false, false).is_empty());
    }

    /// Runs `plan` with stand-ins for both ways and says which ran.
    fn try_plan(
        methods: Vec<Method>,
        direct: Result<String, DirectError>,
        winget: Result<String, String>,
    ) -> (Result<String, String>, Vec<&'static str>) {
        let jobs = Arc::new(Jobs::default());
        let report = Report { jobs, id: "pawnio".into() };
        let plan = Plan { what: "PawnIO".into(), methods };
        let ran = std::cell::RefCell::new(Vec::new());
        let result = run(
            &plan,
            &report,
            |_| {
                ran.borrow_mut().push("direct");
                direct
            },
            |_| {
                ran.borrow_mut().push("winget");
                winget
            },
        );
        (result, ran.into_inner())
    }

    #[test]
    fn winget_follows_only_a_failed_download() {
        use Method::*;
        let installed = || Ok("Installed with PawnIO's own installer 2.2.0, downloaded from GitHub.".to_string());
        let (r, ran) = try_plan(vec![Direct, Winget], installed(), Ok("Installed.".into()));
        assert_eq!((r.unwrap().as_str(), ran), ("Installed with PawnIO's own installer 2.2.0, downloaded from GitHub.", vec!["direct"]));
        // The download failed: winget, and the message says so and why.
        let offline = Err(DirectError::Download("github.com (connection refused)".into()));
        let (r, ran) = try_plan(vec![Direct, Winget], offline.clone(), Ok("Installed.".into()));
        let text = r.unwrap();
        assert_eq!(ran, ["direct", "winget"]);
        assert!(text.starts_with("Installed. Candela used winget, because the direct way failed."), "{text}");
        assert!(text.contains("connection refused"), "{text}");
        let mismatch = Err(DirectError::Mismatch("its SHA-256 is …".into()));
        assert_eq!(try_plan(vec![Direct, Winget], mismatch, Ok("Installed.".into())).1, ["direct", "winget"]);
        // Both failed: both reasons.
        let (r, _) = try_plan(vec![Direct, Winget], offline.clone(), Err("winget doesn't know the package.".into()));
        let text = r.unwrap_err();
        assert!(text.contains("connection refused") && text.contains("winget couldn't install it either"), "{text}");
        // Never after a refused signature, a declined prompt or an installer that ran.
        for e in [
            DirectError::Refused("its certificate was revoked".into()),
            DirectError::Declined,
            DirectError::Failed("PawnIO's setup stopped with code 5.".into()),
        ] {
            let (r, ran) = try_plan(vec![Direct, Winget], Err(e.clone()), Ok("Installed.".into()));
            assert_eq!((r.unwrap_err(), ran), (e.text(), vec!["direct"]));
        }
        // With administrator rights there is no winget in the plan: the website.
        let (r, ran) = try_plan(vec![Direct], offline, Ok("Installed.".into()));
        assert_eq!(ran, ["direct"]);
        assert!(r.unwrap_err().ends_with("Install it from its website instead."));
        // winget alone (no pinned installer).
        let (r, ran) = try_plan(vec![Winget], installed(), Ok("Installed.".into()));
        assert_eq!((r.unwrap().as_str(), ran), ("Installed. Candela used winget.", vec!["winget"]));
        let (r, ran) = try_plan(vec![], installed(), Ok("Installed.".into()));
        assert_eq!((r.unwrap_err().as_str(), ran), ("PawnIO can't be installed from here.", vec![]));
    }

    #[test]
    fn winget_runs_silently_from_its_own_source() {
        let args = winget_args("namazso.PawnIO", false);
        assert_eq!(args[..4], ["install", "--id", "namazso.PawnIO", "--exact"]);
        for flag in ["--silent", "--accept-package-agreements", "--accept-source-agreements", "--disable-interactivity"] {
            assert!(args.iter().any(|a| a == flag), "{flag}");
        }
        assert_eq!(args[args.iter().position(|a| a == "--source").unwrap() + 1], "winget");
        assert_eq!(winget_args("namazso.PawnIO", true)[0], "upgrade");
    }

    #[test]
    fn output_tail_skips_progress_bars() {
        let text = "Found PawnIO [namazso.PawnIO] Version 2.0.1\r\n\
            Downloading https://example/PawnIO_setup.exe\r\n  \
            ██████████▒▒▒▒▒▒  1.20 MB / 2.40 MB\r  ████████████████  2.40 MB / 2.40 MB\r\n\
            Successfully verified installer hash\r\nStarting package install...\r\n  45%\r\n\
            \\ \r| \r\nSuccessfully installed\r\n";
        assert_eq!(
            output_tail(text, 3),
            ["Successfully verified installer hash", "Starting package install...", "Successfully installed"]
        );
        assert!(output_tail("", 3).is_empty());
    }

    #[test]
    fn winget_codes_in_words() {
        assert_eq!(outcome(0, &[]).unwrap(), "Installed.");
        assert_eq!(outcome(codes::PACKAGE_ALREADY_INSTALLED, &[]).unwrap(), "Already installed.");
        assert!(outcome(codes::INSTALL_ALREADY_INSTALLED, &[]).unwrap().contains("Another version"));
        assert!(outcome(codes::INVALID_CL_ARGUMENTS, &[]).unwrap_err().contains("too old"));
        assert!(outcome(codes::INSTALLER_PROHIBITS_ELEVATION, &[]).unwrap_err().contains("website"));
        assert_eq!(outcome(codes::UPDATE_NOT_APPLICABLE, &[]).unwrap(), "Already up to date.");
        assert!(outcome(codes::INSTALL_REBOOT_REQUIRED_TO_FINISH, &[]).unwrap().contains("Restart Windows"));
        assert!(outcome(codes::INSTALL_CANCELLED_BY_USER, &[]).unwrap_err().contains("declined"));
        assert!(outcome(codes::HRESULT_CANCELLED, &[]).unwrap_err().contains("declined"));
        let tail = vec!["No internet".to_string()];
        assert!(outcome(codes::INSTALL_NO_NETWORK, &tail).unwrap_err().contains("online"));
        assert!(outcome(codes::SOURCE_OPEN_FAILED, &tail).unwrap_err().contains("package list"));
        let failed = outcome(codes::INSTALLER_FAILED, &tail).unwrap_err();
        assert!(failed.contains("installer reported an error") && failed.contains("No internet"), "{failed}");
        let other = outcome(0x8A15_0030, &tail).unwrap_err();
        assert!(other.contains("0x8A150030") && other.contains("No internet"), "{other}");
    }
}
