//! The streaming firmware made on this PC, in one go (Windows): ASUS's 0109 (the
//! download of [`super::firmware_download`], or the copy it saved before), the
//! community's patcher run on it, and its output checked, ready for the flash
//! dialog's confirmed update. Described in section 12.1 of
//! [docs/protocols/asus-rog-lcd-firmware.md](../../../../docs/protocols/asus-rog-lcd-firmware.md).
//!
//! The patcher is X870E-LCD-Tool's `x870e-lcd-patcher` (FireRat666, GPL-3.0),
//! built for Windows from a pinned commit by `scripts/build-windows.sh` and shipped
//! beside `candela.exe` as a separate program, unchanged; Candela contains none of
//! its code and only starts it. Where it comes with Candela, its SHA-256 is built
//! in (`CANDELA_X870E_PATCHER_SHA256`) and a program with another one isn't
//! started. Builds without it (development builds, Linux and macOS) have no
//! bundled patcher: the dialog says so and keeps the manual way (the user runs
//! the patcher and picks its file). On Linux the patcher is still only downloaded
//! for the user to run ([`super::firmware_download`]); Candela doesn't run it there.
//!
//! One run, as section 13 gives it: in a new folder of its own inside Candela's
//! downloads folder, a copy of the stock image checked by its SHA-256, then
//! `x870e-lcd-patcher patch ALDR4-S7R7-0109.bin --output ALDR4-S7R7-patched-0109.bin`
//! there, with no console window, standard input closed and a time limit. Exit
//! 0 is success, 1 a refusal or a file error (once retried after a pause when
//! Windows says another program holds the file), 2 a usage error, anything else
//! a failure. Whatever the exit code, the output counts only when its SHA-256 is
//! the pinned one ([`firmware::PATCHER_OUTPUT_SHA256`]), not just when it carries
//! the patch's two markers (section 12.2: they leave the largest changed place
//! unchecked); anything else is deleted. The output is saved as
//! `ALDR4-S7R7-patched-0109.bin` beside ASUS's file, the run's folder deleted.
//!
//! Nothing here reaches the panel: the flash stays Candela's own flasher, run
//! natively by the service after the user's confirmation (never inside Wine or
//! WSL, section 11).

use super::firmware_download::{ASUS_BIN, Fail, Problem, Saved, Stage, fail, sha256_hex};
use candela_lcd::drivers::asus_rog_lcd::firmware::{self, ImageKind};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// The patcher's program as it ships beside `candela.exe`.
pub const PROGRAM: &str = "x870e-lcd-patcher.exe";
/// The name the patched image is saved under, beside ASUS's `ALDR4-S7R7-0109.bin`.
pub const PATCHED_BIN: &str = "ALDR4-S7R7-patched-0109.bin";
/// The community project (the credit's link).
pub const PROJECT: &str = "https://github.com/FireRat666/X870E-LCD-Tool";
/// The SHA-256 of the bundled patcher, built in by `scripts/build-windows.sh`.
const PROGRAM_SHA256: Option<&str> = option_env!("CANDELA_X870E_PATCHER_SHA256");
/// How long a run may take: it reads and writes one 8 MB file (well under a second).
pub const TIME_LIMIT: Duration = Duration::from_secs(60);
/// The pause before the one retry after a sharing violation (section 12.1).
const RETRY_AFTER: Duration = Duration::from_secs(2);
/// The most of its messages kept, per stream.
const MAX_TEXT: u64 = 16 << 10;
/// How often a run is looked at.
const POLL: Duration = Duration::from_millis(50);

/// The patcher this PC has, or why there is none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Bundled {
    /// The program, and the SHA-256 it must have (`None`: a build without one).
    Here { program: PathBuf, sha256: Option<String> },
    /// Not on this system: Candela ships the patcher on Windows only.
    NotThisSystem,
    /// Missing beside `candela.exe` (a development build, or deleted).
    Missing { expected: PathBuf },
}

impl Bundled {
    /// For `GET /api/lcd/firmware/downloads`: whether the one-step way is offered.
    pub fn json(&self) -> serde_json::Value {
        match self {
            Self::Here { program, sha256 } => serde_json::json!({
                "bundled": true, "program": program.display().to_string(), "program_sha256": sha256,
                "problem": null,
            }),
            Self::NotThisSystem => serde_json::json!({
                "bundled": false, "program": null, "program_sha256": null, "problem": "not_this_system",
            }),
            Self::Missing { expected } => serde_json::json!({
                "bundled": false, "program": expected.display().to_string(), "program_sha256": null,
                "problem": "missing",
            }),
        }
    }
}

/// The patcher beside the running program, on Windows.
pub fn bundled() -> Bundled {
    if !cfg!(windows) {
        return Bundled::NotThisSystem;
    }
    let Some(dir) = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)) else {
        return Bundled::Missing { expected: PathBuf::from(PROGRAM) };
    };
    bundled_in(&dir, PROGRAM_SHA256)
}

/// The patcher in `dir` (Candela's program folder), which must have `sha256` when
/// the build names one.
pub fn bundled_in(dir: &Path, sha256: Option<&str>) -> Bundled {
    let program = dir.join(PROGRAM);
    if program.is_file() {
        Bundled::Here { program, sha256: sha256.map(str::to_ascii_lowercase) }
    } else {
        Bundled::Missing { expected: program }
    }
}

/// What a run needs: the program and its SHA-256, and the hashes of its input and
/// of the output it must make (the pinned ones, or a test's).
#[derive(Clone, Debug)]
pub struct Plan {
    pub program: PathBuf,
    pub program_sha256: Option<String>,
    pub stock_sha256: String,
    pub output_sha256: String,
    pub time_limit: Duration,
}

/// The run's folder inside `dir`: new, named after the process and the time, so
/// nothing can be waiting in it.
fn new_work_dir(dir: &Path) -> Result<PathBuf, Fail> {
    let save = |e: std::io::Error| fail(Problem::Save, format!("Couldn't make a folder for the patcher in {}: {e}", dir.display()));
    candela_games::files::make_dir(dir).map_err(save)?;
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let work = dir.join(format!("patcher-{}-{nanos}", std::process::id()));
    // `create_dir`, not `create_dir_all`: fails on anything already there, a link too.
    candela_games::files::in_place(&work, |work| std::fs::create_dir(work)).map_err(save)?;
    Ok(work)
}

/// Deletes the run's folder and the files in it (never through a link: the files
/// are removed themselves, the folder only when it is empty).
fn remove_work_dir(work: &Path) {
    for name in [ASUS_BIN, PATCHED_BIN] {
        let _ = candela_games::files::remove(&work.join(name));
    }
    let _ = candela_games::files::in_place(work, |work| std::fs::remove_dir(work));
}

/// How one run of the patcher ended.
#[derive(Debug)]
struct Ran {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

/// The patcher's command line (section 13), in the run's folder.
pub fn command_line() -> [&'static str; 4] {
    ["patch", ASUS_BIN, "--output", PATCHED_BIN]
}

/// Reads at most [`MAX_TEXT`] of a stream on a thread of its own, so a full pipe
/// never stops the patcher.
fn drain(stream: Option<impl Read + Send + 'static>) -> std::thread::JoinHandle<String> {
    std::thread::spawn(move || {
        let mut text = Vec::new();
        if let Some(s) = stream {
            let mut s = s.take(MAX_TEXT);
            let _ = s.read_to_end(&mut text);
            // The rest is read and dropped, so the patcher can finish writing.
            let _ = std::io::copy(&mut s.into_inner(), &mut std::io::sink());
        }
        String::from_utf8_lossy(&text).into_owned()
    })
}

/// Starts the patcher in `work` and waits for it, at most `limit`.
fn run_once(program: &Path, work: &Path, limit: Duration) -> Result<Ran, Fail> {
    let mut cmd = Command::new(program);
    cmd.args(command_line())
        .current_dir(work)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(crate::desktop::CREATE_NO_WINDOW);
    }
    let mut tries = 0;
    let mut child = loop {
        match cmd.spawn() {
            Ok(c) => break c,
            // A program just written can be busy for a moment (Linux, tests).
            Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy && tries < 5 => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(e) => {
                return Err(fail(Problem::Patcher, format!("Couldn't start the patcher ({}): {e}", program.display())));
            }
        }
    };
    let out = drain(child.stdout.take());
    let err = drain(child.stderr.take());
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if started.elapsed() >= limit => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(fail(
                    Problem::Patcher,
                    format!("The patcher didn't finish within {} s, so Candela stopped it.", limit.as_secs()),
                ));
            }
            Ok(None) => std::thread::sleep(POLL),
            Err(e) => {
                let _ = child.kill();
                return Err(fail(Problem::Patcher, format!("Couldn't follow the patcher: {e}")));
            }
        }
    };
    Ok(Ran { code: status.code(), stdout: out.join().unwrap_or_default(), stderr: err.join().unwrap_or_default() })
}

/// Windows' "another program holds the file" (sharing and lock violations), as the
/// patcher's error shows the system's error number.
fn held_by_another_program(text: &str) -> bool {
    text.contains("os error 32") || text.contains("os error 33")
}

/// The patcher's message for the user: its standard error, else its standard
/// output, shortened.
fn message_of(ran: &Ran) -> String {
    let text = if ran.stderr.trim().is_empty() { &ran.stdout } else { &ran.stderr };
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).take(4).collect();
    lines.join(" ")
}

/// Runs the patcher on `stock` (which must be ASUS's 0109, by SHA-256) and returns
/// the output, which must be the pinned patched image. Leaves nothing behind but
/// the downloads folder itself.
pub fn patch(plan: &Plan, dir: &Path, stock: &[u8]) -> Result<Vec<u8>, Fail> {
    if sha256_hex(stock) != plan.stock_sha256 {
        return Err(fail(Problem::Mismatch, "The patcher's input isn't ASUS's firmware 0109, so it wasn't patched."));
    }
    if let Some(want) = &plan.program_sha256 {
        let bytes = std::fs::read(&plan.program)
            .map_err(|e| fail(Problem::NoPatcher, format!("Couldn't read the patcher ({}): {e}", plan.program.display())))?;
        if sha256_hex(&bytes) != *want {
            return Err(fail(
                Problem::NoPatcher,
                format!(
                    "{} isn't the patcher that came with this Candela (its SHA-256 differs), so it wasn't started. \
                     Install Candela again to get it back.",
                    plan.program.display()
                ),
            ));
        }
    }
    // With administrator rights the patcher has them too, and it writes by name: then it
    // works in the program folder, which only administrators can change. (A program that
    // can change it can change Candela itself, and the login task isn't made there.)
    #[cfg(windows)]
    let dir = match plan.program.parent() {
        Some(program_folder) if crate::elevation::is_elevated() => program_folder,
        _ => dir,
    };
    let work = new_work_dir(dir)?;
    let result = patch_in(plan, &work, stock);
    remove_work_dir(&work);
    result
}

fn patch_in(plan: &Plan, work: &Path, stock: &[u8]) -> Result<Vec<u8>, Fail> {
    let input = work.join(ASUS_BIN);
    let output = work.join(PATCHED_BIN);
    candela_games::files::write(&input, stock)
        .map_err(|e| fail(Problem::Save, format!("Couldn't copy ASUS's file for the patcher: {e}")))?;
    let mut ran = run_once(&plan.program, work, plan.time_limit)?;
    if ran.code == Some(1) && held_by_another_program(&ran.stderr) {
        // Another program (an antivirus scanner) had a file open: once more.
        tracing::info!("the panel firmware patcher found a file in use; trying once more");
        let _ = candela_games::files::remove(&output);
        std::thread::sleep(RETRY_AFTER);
        ran = run_once(&plan.program, work, plan.time_limit)?;
    }
    tracing::info!("the panel firmware patcher exited with {:?}: {}", ran.code, message_of(&ran));
    match ran.code {
        Some(0) => {}
        Some(1) => {
            return Err(fail(
                Problem::Patcher,
                format!("The patcher refused ASUS's file or couldn't write its output (exit code 1): {}", message_of(&ran)),
            ));
        }
        Some(2) => {
            return Err(fail(
                Problem::Patcher,
                format!("The patcher didn't take Candela's command line (exit code 2): {}", message_of(&ran)),
            ));
        }
        Some(code) => {
            return Err(fail(Problem::Patcher, format!("The patcher failed (exit code {code}): {}", message_of(&ran))));
        }
        None => return Err(fail(Problem::Patcher, "The patcher was stopped before it finished.")),
    }
    let bytes = candela_games::files::read(&output, firmware::IMAGE_LEN as u64)
        .map_err(|e| fail(Problem::Patcher, format!("The patcher said it was done, but its output couldn't be read: {e}")))?;
    let got = sha256_hex(&bytes);
    if got != plan.output_sha256 {
        return Err(fail(
            Problem::Mismatch,
            format!(
                "The patcher's output isn't the streaming firmware Candela knows (SHA-256 {got}, expected {}), so it \
                 was deleted and nothing was flashed.",
                plan.output_sha256
            ),
        ));
    }
    // The flasher's own check too: the right size, Sum32, version and patch.
    match firmware::check(bytes.clone()) {
        Ok(img) if img.kind() == ImageKind::Patched0109 => Ok(bytes),
        Ok(_) => Err(fail(Problem::Mismatch, "The patcher's output isn't the patched firmware, so it was deleted.")),
        Err(e) => Err(fail(Problem::Mismatch, format!("The patcher's output fails the image check ({e}), so it was deleted."))),
    }
}

/// The whole step for the downloads job: `stock` (ASUS's image, already checked)
/// patched and saved as [`PATCHED_BIN`] in `dir`.
pub fn make(plan: &Plan, dir: &Path, stock: &[u8], progress: &dyn Fn(Stage, u64, Option<u64>)) -> Result<Saved, Fail> {
    let len = firmware::IMAGE_LEN as u64;
    progress(Stage::Patching, 0, Some(len));
    let out = patch(plan, dir, stock)?;
    progress(Stage::Verifying, len, Some(len));
    let to = dir.join(PATCHED_BIN);
    candela_games::files::write(&to, &out)
        .map_err(|e| fail(Problem::Save, format!("Couldn't save {}: {e}", to.display())))?;
    progress(Stage::Done, len, Some(len));
    Ok(Saved {
        path: to,
        name: PATCHED_BIN.into(),
        version: "0109".into(),
        prerelease: false,
        sha256: plan.output_sha256.clone(),
        checked: "Made from ASUS's firmware 0109 by X870E-LCD-Tool's patcher; its SHA-256 is the one that patcher \
                  makes, which Candela knows."
            .into(),
        release: Some(PROJECT.into()),
    })
}

#[cfg(test)]
#[path = "firmware_patch_tests.rs"]
mod tests;
