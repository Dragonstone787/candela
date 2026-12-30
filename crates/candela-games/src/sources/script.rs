//! `script` adapters: run a program that writes one JSON object per line.
//!
//! The program is started with piped stdout and stderr. A reader thread per pipe
//! feeds a bounded queue (stdout waits when the queue is full, stderr drops lines),
//! so polls never block. The reader threads end when the program closes its pipes,
//! which happens when it exits or is killed. A program that exits is restarted
//! after 1 s, doubling up to 60 s, and back to 1 s once it has run for a minute.
//! On drop, and when its `process` filter stops matching, the program is killed
//! (on Unix with its whole process group, so shells and their children go too).
//!
//! While Candela has administrator rights the program isn't started at all: it
//! would have them too, and its adapter file is in a folder any program of the
//! user can change (see `rights.rs`). The adapter's status and log say so.

use crate::core::{AdapterCore, MAX_LINE_BYTES};
use crate::def::ScriptSpec;
use candela_core::{EventDesc, GameSource, GameStatus, GameUpdate, SignalDesc, SourceDiagnostics};
use std::io::{self, BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, TryRecvError, TrySendError};
use std::time::{Duration, Instant};

/// Poll interval while data arrives.
const ACTIVE_INTERVAL: Duration = Duration::from_millis(50);
/// Poll interval otherwise.
const IDLE_INTERVAL: Duration = Duration::from_millis(200);
/// First restart delay.
const BACKOFF_MIN: Duration = Duration::from_secs(1);
/// Longest restart delay.
const BACKOFF_MAX: Duration = Duration::from_secs(60);
/// A program that ran this long restarts after [`BACKOFF_MIN`] again.
const RESET_AFTER: Duration = Duration::from_secs(60);
/// Lines of stdout queued between polls before the program has to wait.
const STDOUT_QUEUE: usize = 1024;
/// Lines of stderr queued between polls (more are dropped).
const STDERR_QUEUE: usize = 256;
/// Most stdout lines handled per poll.
const MAX_LINES_PER_POLL: usize = 4096;
/// How long a program gets to end after SIGTERM before it is killed.
#[cfg(unix)]
const TERM_GRACE: Duration = Duration::from_millis(200);
/// Why the program isn't started while Candela has administrator rights, and
/// what to do instead.
const ELEVATED: &str = "This script doesn't run while Candela has administrator rights: its \
    program would get them too. Start the program yourself and have it send its signals and events to \
    Candela's API (POST /api/signals and /api/events, or an http_push or udp_json adapter), or run \
    Candela without administrator rights.";
/// The same in a few words, for the adapter's status.
const ELEVATED_STATUS: &str = "Doesn't run while Candela has administrator rights";

/// A line from the program.
enum Line {
    Text(String),
    /// A line longer than [`MAX_LINE_BYTES`], skipped.
    TooLong,
}

/// The running program.
struct Running {
    child: Child,
    stdout: Receiver<Line>,
    stderr: Receiver<String>,
    started: Instant,
    /// Ends the script's whole process tree when dropped (Windows). Declared last,
    /// so it is dropped after `child` has been killed and waited for.
    #[cfg(windows)]
    _job: Option<super::job::Job>,
}

/// Runs a program and reads its output.
pub(crate) struct ScriptSource {
    core: AdapterCore,
    spec: ScriptSpec,
    /// The adapters folder: the default working directory, and the base of
    /// relative `cwd` and program paths.
    base_dir: PathBuf,
    running: Option<Running>,
    backoff: Duration,
    next_start: Instant,
    /// The program exited and the next start counts as a restart.
    restart_pending: bool,
    /// Candela has administrator rights: the program is never started.
    elevated: bool,
}

impl ScriptSource {
    /// `elevated`: whether Candela has administrator rights, in which case the
    /// program is never started.
    pub(crate) fn new(core: AdapterCore, spec: ScriptSpec, base_dir: PathBuf, elevated: bool) -> Self {
        Self {
            core,
            spec,
            base_dir,
            running: None,
            backoff: BACKOFF_MIN,
            next_start: Instant::now(),
            restart_pending: false,
            elevated,
        }
    }

    /// The program's process id, while it runs.
    #[cfg(all(test, unix))]
    fn pid(&self) -> Option<u32> {
        self.running.as_ref().map(|r| r.child.id())
    }

    fn command(&self) -> Command {
        let cwd = match &self.spec.cwd {
            Some(c) if c.is_absolute() => c.clone(),
            Some(c) => self.base_dir.join(c),
            None => self.base_dir.clone(),
        };
        let program = resolve_program(&self.spec.command[0], &cwd);
        let mut cmd = Command::new(program);
        cmd.args(&self.spec.command[1..])
            .current_dir(&cwd)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        // Python buffers pipes in large blocks; ask for lines as they are written.
        for (key, value) in [("PYTHONUNBUFFERED", "1"), ("PYTHONIOENCODING", "utf-8")] {
            if !self.spec.env.contains_key(key) && std::env::var_os(key).is_none() {
                cmd.env(key, value);
            }
        }
        cmd.envs(&self.spec.env);
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            // Its own process group, so the program and its children can be
            // stopped together.
            cmd.process_group(0);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        cmd
    }

    fn start(&mut self, now: Instant) {
        let mut cmd = self.command();
        let shown = self.spec.command.join(" ");
        match cmd.spawn() {
            Ok(mut child) => {
                // Without a job, only the script itself (not processes it started)
                // can be stopped on Windows; say so, but keep running.
                #[cfg(windows)]
                let job = match super::job::Job::contain(&child) {
                    Ok(job) => Some(job),
                    Err(e) => {
                        self.core.diag.log(format!(
                            "cannot put the script into a job object ({e}); programs it \
                             starts may outlive it"
                        ));
                        None
                    }
                };
                let (out_tx, out_rx) = mpsc::sync_channel(STDOUT_QUEUE);
                let (err_tx, err_rx) = mpsc::sync_channel(STDERR_QUEUE);
                let mut ok = true;
                if let Some(out) = child.stdout.take() {
                    ok &= spawn_reader(&self.core.id, "stdout", out, move |line| {
                        out_tx.send(line).is_ok()
                    });
                }
                if let Some(err) = child.stderr.take() {
                    ok &= spawn_reader(&self.core.id, "stderr", err, move |line| match line {
                        Line::Text(t) => !matches!(err_tx.try_send(t), Err(TrySendError::Disconnected(_))),
                        Line::TooLong => true,
                    });
                }
                if !ok {
                    self.core.diag.error("cannot start the threads that read the script's output");
                    kill(&mut child);
                    self.schedule_restart(now);
                    return;
                }
                if std::mem::take(&mut self.restart_pending) {
                    self.core.diag.restarted();
                }
                self.core.diag.log(format!("started: {shown}"));
                self.running = Some(Running {
                    child,
                    stdout: out_rx,
                    stderr: err_rx,
                    started: now,
                    #[cfg(windows)]
                    _job: job,
                });
            }
            Err(e) => {
                self.core.diag.error(format!("cannot start `{shown}`: {e}"));
                self.restart_pending = true;
                self.schedule_restart(now);
            }
        }
    }

    fn schedule_restart(&mut self, now: Instant) {
        self.next_start = now + self.backoff;
        self.backoff = (self.backoff * 2).min(BACKOFF_MAX);
    }

    /// Handles what the program wrote since the last poll.
    fn drain(&mut self, now: Instant, wait: Option<Duration>) {
        let Some(run) = &self.running else { return };
        let mut lines = Vec::new();
        let mut errors = Vec::new();
        while lines.len() < MAX_LINES_PER_POLL {
            let next = match wait {
                Some(w) => run.stdout.recv_timeout(w).map_err(|e| match e {
                    RecvTimeoutError::Timeout => TryRecvError::Empty,
                    RecvTimeoutError::Disconnected => TryRecvError::Disconnected,
                }),
                None => run.stdout.try_recv(),
            };
            match next {
                Ok(line) => lines.push(line),
                Err(_) => break,
            }
        }
        while let Ok(line) = run.stderr.try_recv() {
            errors.push(line);
        }
        for line in lines {
            match line {
                Line::Text(t) => self.core.line(&t, now),
                Line::TooLong => self.core.diag.log(format!(
                    "ignored a line longer than {} KiB",
                    MAX_LINE_BYTES >> 10
                )),
            }
        }
        for line in errors {
            self.core.diag.log(line);
        }
    }

    /// The program ended by itself.
    fn exited(&mut self, status: ExitStatus, now: Instant) {
        // Lines written just before the exit may still be on their way.
        self.drain(now, Some(Duration::from_millis(50)));
        let Some(mut run) = self.running.take() else { return };
        // Children it left behind in its process group go too.
        kill(&mut run.child);
        let ran = now.saturating_duration_since(run.started);
        if ran >= RESET_AFTER {
            self.backoff = BACKOFF_MIN;
        }
        self.core.diag.error(format!(
            "the script exited ({}) after {:.1} s; restarting in {} s",
            describe(status),
            ran.as_secs_f32(),
            self.backoff.as_secs()
        ));
        self.restart_pending = true;
        self.schedule_restart(now);
    }

    /// Stops the program (its process filter no longer matches).
    fn stop(&mut self, why: &str) {
        if let Some(mut run) = self.running.take() {
            kill(&mut run.child);
            self.core.diag.log(format!("stopped: {why}"));
        }
    }
}

impl Drop for ScriptSource {
    fn drop(&mut self) {
        if let Some(mut run) = self.running.take() {
            kill(&mut run.child);
        }
    }
}

impl GameSource for ScriptSource {
    fn id(&self) -> &str {
        &self.core.id
    }

    fn display_name(&self) -> &str {
        &self.core.name
    }

    fn signals(&self) -> Vec<SignalDesc> {
        self.core.signal_descs()
    }

    fn events(&self) -> Vec<EventDesc> {
        self.core.event_descs()
    }

    fn poll_interval(&self, last: &GameStatus) -> Duration {
        if last.running {
            ACTIVE_INTERVAL
        } else {
            IDLE_INTERVAL
        }
    }

    fn poll(&mut self) -> GameUpdate {
        if self.elevated {
            // Logged once: the problem stays the same.
            self.core.diag.error(ELEVATED);
            let mut update = self.core.update(false);
            update.status.detail = Some(ELEVATED_STATUS.to_string());
            return update;
        }
        let now = Instant::now();
        if !self.core.process_ok() {
            let process = self.core.process().unwrap_or_default().to_string();
            self.stop(&format!("{process} is not running"));
            self.backoff = BACKOFF_MIN;
            self.next_start = now;
            self.restart_pending = false;
            self.core.diag.quiet_error(format!("waiting for {process} to run"));
            return self.core.update(false);
        }
        if self.running.is_none() && now >= self.next_start {
            self.start(now);
        }
        self.drain(now, None);
        let exit = match self.running.as_mut().map(|r| r.child.try_wait()) {
            Some(Ok(Some(status))) => Some(status),
            Some(Err(e)) => {
                self.core.diag.error(format!("cannot check the script: {e}"));
                None
            }
            _ => None,
        };
        if let Some(status) = exit {
            self.exited(status, now);
        }
        let running = self.running.is_some() && self.core.fresh(now);
        if running {
            self.core.diag.clear_error();
        } else if self.running.is_some() && exit.is_none() {
            self.core.diag.quiet_error(format!(
                "the script runs but has sent no data within {} s",
                self.core.stale.as_secs_f32()
            ));
        }
        self.core.update(running)
    }

    fn diagnostics(&self) -> SourceDiagnostics {
        self.core.diag.snapshot()
    }
}

/// A relative program path with a directory part (`./run.sh`, `bin/tool`) is
/// relative to the working directory; a bare name is looked up in `PATH`.
fn resolve_program(program: &str, cwd: &Path) -> PathBuf {
    let p = Path::new(program);
    if p.is_relative() && p.components().count() > 1 {
        cwd.join(p)
    } else {
        p.to_path_buf()
    }
}

/// Starts a thread reading `stream` line by line into `send` until the stream
/// ends or `send` returns false. Returns false when the thread cannot start.
fn spawn_reader(
    id: &str,
    what: &str,
    stream: impl Read + Send + 'static,
    send: impl Fn(Line) -> bool + Send + 'static,
) -> bool {
    std::thread::Builder::new()
        .name(format!("adapter-{id}-{what}"))
        .spawn(move || {
            let mut reader = BufReader::with_capacity(64 * 1024, stream);
            let mut buf = Vec::new();
            loop {
                buf.clear();
                let line = match read_line_limited(&mut reader, &mut buf, MAX_LINE_BYTES) {
                    Ok(None) | Err(_) => return,
                    Ok(Some(true)) => Line::TooLong,
                    Ok(Some(false)) => {
                        let text = String::from_utf8_lossy(&buf);
                        Line::Text(text.trim_end_matches(['\r', '\n']).to_string())
                    }
                };
                if !send(line) {
                    return;
                }
            }
        })
        .is_ok()
}

/// Reads one line (without its newline) into `buf`, keeping at most `max` bytes;
/// the rest of a longer line is skipped. `Ok(None)` at the end of the stream,
/// `Ok(Some(true))` for a line that was too long.
fn read_line_limited(r: &mut impl BufRead, buf: &mut Vec<u8>, max: usize) -> io::Result<Option<bool>> {
    let mut too_long = false;
    let mut any = false;
    loop {
        let available = match r.fill_buf() {
            Ok(b) => b,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        if available.is_empty() {
            return Ok(any.then_some(too_long));
        }
        any = true;
        let newline = available.iter().position(|&b| b == b'\n');
        let take = newline.unwrap_or(available.len());
        if !too_long {
            let room = max.saturating_sub(buf.len());
            if take > room {
                buf.extend_from_slice(&available[..room]);
                too_long = true;
            } else {
                buf.extend_from_slice(&available[..take]);
            }
        }
        let consumed = newline.map_or(take, |i| i + 1);
        r.consume(consumed);
        if newline.is_some() {
            return Ok(Some(too_long));
        }
    }
}

fn describe(status: ExitStatus) -> String {
    if let Some(code) = status.code() {
        return format!("exit code {code}");
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(sig) = status.signal() {
            return format!("signal {sig}");
        }
    }
    status.to_string()
}

/// Stops a program and waits (briefly) for it. On Unix the whole process group
/// gets SIGTERM, a short grace period, then SIGKILL.
fn kill(child: &mut Child) {
    #[cfg(unix)]
    {
        let pgid = child.id() as libc::pid_t;
        if matches!(child.try_wait(), Ok(None)) {
            signal_group(pgid, libc::SIGTERM);
            let deadline = Instant::now() + TERM_GRACE;
            while Instant::now() < deadline && matches!(child.try_wait(), Ok(None)) {
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        signal_group(pgid, libc::SIGKILL);
    }
    let _ = child.kill();
    let deadline = Instant::now() + Duration::from_secs(2);
    while matches!(child.try_wait(), Ok(None)) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Sends `sig` to the process group `pgid` (the script and its children).
#[cfg(unix)]
fn signal_group(pgid: libc::pid_t, sig: libc::c_int) {
    if pgid > 0 {
        // SAFETY: kill(2) takes plain integers and touches no memory of ours. A
        // negative pid addresses a process group; `process_group(0)` made the
        // script the leader of its own group, so its pid is the group id.
        unsafe {
            libc::kill(-pgid, sig);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::tests::core;
    use serde_json::{Value, json};

    fn source(command: &[&str], extra: Value) -> ScriptSource {
        source_with_rights(command, extra, false)
    }

    /// `elevated`: as if Candela had administrator rights.
    fn source_with_rights(command: &[&str], extra: Value, elevated: bool) -> ScriptSource {
        let mut def = extra;
        def["command"] = json!(command);
        let spec = ScriptSpec {
            command: command.iter().map(|s| s.to_string()).collect(),
            cwd: None,
            env: Default::default(),
        };
        ScriptSource::new(core("script", def), spec, std::env::temp_dir(), elevated)
    }

    fn has_python() -> bool {
        Command::new("python3")
            .arg("-c")
            .arg("pass")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    }

    /// Polls until `f` accepts the update.
    fn poll_until(s: &mut ScriptSource, what: &str, f: impl Fn(&GameUpdate, &ScriptSource) -> bool) -> GameUpdate {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let u = s.poll();
            if f(&u, s) {
                return u;
            }
            assert!(Instant::now() < deadline, "timed out waiting for {what}; last {u:?}, {:?}", s.diagnostics());
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn line_reading_limits_length() {
        let data = b"one\r\ntwo\n\nthree-without-newline";
        let mut r = BufReader::with_capacity(4, &data[..]);
        let mut buf = Vec::new();
        let mut lines = Vec::new();
        loop {
            buf.clear();
            match read_line_limited(&mut r, &mut buf, 100).unwrap() {
                None => break,
                Some(too_long) => lines.push((String::from_utf8_lossy(&buf).into_owned(), too_long)),
            }
        }
        assert_eq!(
            lines,
            vec![
                ("one\r".to_string(), false),
                ("two".to_string(), false),
                (String::new(), false),
                ("three-without-newline".to_string(), false)
            ]
        );
        let long = format!("{}\nnext\n", "x".repeat(50));
        let mut r = BufReader::with_capacity(8, long.as_bytes());
        buf.clear();
        assert_eq!(read_line_limited(&mut r, &mut buf, 10).unwrap(), Some(true));
        assert_eq!(buf.len(), 10);
        buf.clear();
        assert_eq!(read_line_limited(&mut r, &mut buf, 10).unwrap(), Some(false));
        assert_eq!(buf, b"next");
    }

    #[test]
    fn programs_resolve_against_the_working_directory() {
        let cwd = Path::new("/adapters");
        assert_eq!(resolve_program("python3", cwd), PathBuf::from("python3"));
        assert_eq!(resolve_program("./run.sh", cwd), PathBuf::from("/adapters/./run.sh"));
        assert_eq!(resolve_program("bin/tool", cwd), PathBuf::from("/adapters/bin/tool"));
    }

    #[cfg(unix)]
    #[test]
    fn shell_scripts_send_signals_events_and_status() {
        let script = r#"echo 'starting'; echo 'oops' >&2
            echo '{"signal": "rpm", "value": 5400}'
            echo '{"event": "kill", "value": 1, "text": "Destroyed a Tiger II"}'
            echo '{"status": {"in_match": true, "detail": "Tiger II"}}'
            exec sleep 30"#;
        let mut s = source(&["sh", "-c", script], json!({}));
        let mut events = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(30);
        let u = loop {
            let u = s.poll();
            events.extend(u.events.iter().cloned());
            let has_oops = s.diagnostics().log.iter().any(|l| l == "oops");
            if u.status.in_match && !events.is_empty() && has_oops {
                break u;
            }
            assert!(Instant::now() < deadline, "timed out: {u:?}, {:?}", s.diagnostics());
            std::thread::sleep(Duration::from_millis(20));
        };
        assert!(u.status.running);
        assert_eq!(u.status.detail.as_deref(), Some("Tiger II"));
        assert!(u.signals.contains(&("t.rpm".to_string(), 5400.0)));
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].name, "t.kill");
        assert_eq!(events[0].text.as_deref(), Some("Destroyed a Tiger II"));
        let d = s.diagnostics();
        assert!(d.log.iter().any(|l| l == "starting"), "{d:?}");
        assert_eq!(d.restarts, 0);
        assert_eq!(s.poll_interval(&u.status), ACTIVE_INTERVAL);
    }

    #[test]
    fn python_scripts_work() {
        if !has_python() {
            eprintln!("python3 not found; skipped");
            return;
        }
        let code = "import json, time\nfor i in range(3):\n    print(json.dumps({'signals': {'n': i}}))\ntime.sleep(30)";
        let mut s = source(&["python3", "-c", code], json!({}));
        let u = poll_until(&mut s, "n = 2", |u, _| u.signals.contains(&("t.n".to_string(), 2.0)));
        assert!(u.status.running);
    }

    #[cfg(unix)]
    #[test]
    fn exited_scripts_restart_with_growing_delays() {
        let mut s = source(&["sh", "-c", "echo '{\"signal\": \"a\", \"value\": 1}'; exit 3"], json!({}));
        poll_until(&mut s, "the first exit", |_, s| s.running.is_none() && s.restart_pending);
        let d = s.diagnostics();
        assert!(d.last_error.as_deref().unwrap_or_default().contains("exit code 3"), "{d:?}");
        assert_eq!(s.backoff, BACKOFF_MIN * 2, "the next delay doubles");
        assert!(s.next_start > Instant::now() + Duration::from_millis(500));
        // Skip the wait instead of sleeping a second.
        s.next_start = Instant::now();
        poll_until(&mut s, "the second exit", |_, s| s.diagnostics().restarts == 1 && s.running.is_none());
        assert_eq!(s.backoff, BACKOFF_MIN * 4);
        for _ in 0..10 {
            s.schedule_restart(Instant::now());
        }
        assert_eq!(s.backoff, BACKOFF_MAX, "delays stop growing at a minute");
    }

    #[test]
    fn with_administrator_rights_nothing_starts_and_the_adapter_says_why() {
        // A program that isn't there would report "cannot start" had it been tried.
        let mut s = source_with_rights(&["candela-no-such-program-xyz"], json!({}), true);
        for _ in 0..3 {
            let u = s.poll();
            assert!(!u.status.running);
            assert_eq!(u.status.detail.as_deref(), Some(ELEVATED_STATUS));
            assert!(u.signals.is_empty() && u.events.is_empty());
        }
        assert!(s.running.is_none() && !s.restart_pending);
        let d = s.diagnostics();
        assert_eq!(d.last_error.as_deref(), Some(ELEVATED));
        assert_eq!(d.log, [ELEVATED], "said once, not on every poll");
        assert_eq!(d.restarts, 0);
        assert!(ELEVATED.contains("Start the program yourself") && ELEVATED.contains("without administrator rights"));
        // A process filter doesn't change that: nothing would ever start.
        let mut s = source_with_rights(&["candela-no-such-program-xyz"], json!({ "process": "surely-not-running-candela-test" }), true);
        s.poll();
        assert_eq!(s.diagnostics().last_error.as_deref(), Some(ELEVATED));
    }

    #[cfg(unix)]
    #[test]
    fn with_administrator_rights_the_program_never_runs() {
        let mark = std::env::temp_dir().join(format!("candela-script-elevated-{}", std::process::id()));
        let _ = std::fs::remove_file(&mark);
        let touch = format!("touch '{}'", mark.display());
        let mut s = source_with_rights(&["sh", "-c", &touch], json!({}), true);
        s.poll();
        s.next_start = Instant::now();
        s.poll();
        std::thread::sleep(Duration::from_millis(200));
        assert!(s.pid().is_none());
        assert!(!mark.exists(), "the program ran");
        // The same adapter without them runs it.
        let mut s = source(&["sh", "-c", &touch], json!({}));
        poll_until(&mut s, "the mark", |_, _| mark.exists());
        let _ = std::fs::remove_file(&mark);
    }

    #[test]
    fn missing_programs_are_reported_and_retried() {
        let mut s = source(&["candela-no-such-program-xyz"], json!({}));
        let u = s.poll();
        assert!(!u.status.running);
        let d = s.diagnostics();
        assert!(d.last_error.unwrap().contains("cannot start"));
        assert!(s.next_start > Instant::now());
    }

    #[cfg(unix)]
    #[test]
    fn dropping_kills_the_script_and_its_children() {
        let mut s = source(&["sh", "-c", "sleep 30 & echo \"$!\"; wait"], json!({}));
        let deadline = Instant::now() + Duration::from_secs(30);
        // The script prints the pid of its own child, which is logged (a number is
        // not a JSON object).
        let grandchild = loop {
            s.poll();
            let log = s.diagnostics().log;
            if let Some(pid) = log.iter().find_map(|l| l.rsplit(' ').next()?.parse::<i32>().ok()) {
                break pid;
            }
            assert!(Instant::now() < deadline, "no pid printed: {:?}", s.diagnostics());
            std::thread::sleep(Duration::from_millis(20));
        };
        let script_pid = s.pid().unwrap() as i32;
        drop(s);
        for pid in [script_pid, grandchild] {
            let deadline = Instant::now() + Duration::from_secs(30);
            // SAFETY: signal 0 only checks whether the process exists.
            while unsafe { libc::kill(pid, 0) } == 0 && !is_zombie(pid) {
                assert!(Instant::now() < deadline, "process {pid} still runs");
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    }

    /// Whether a process has exited but not been reaped yet (it still "exists").
    #[cfg(unix)]
    fn is_zombie(pid: i32) -> bool {
        std::fs::read_to_string(format!("/proc/{pid}/stat"))
            .map(|s| s.rsplit(')').next().is_some_and(|rest| rest.trim_start().starts_with('Z')))
            .unwrap_or(true)
    }

    #[cfg(unix)]
    #[test]
    fn a_process_filter_stops_the_script() {
        let mut s = source(&["sh", "-c", "exec sleep 30"], json!({ "process": "surely-not-running-candela-test" }));
        // While the process is not running nothing starts.
        assert!(!s.poll().status.running);
        assert!(s.pid().is_none());
        assert!(s.diagnostics().last_error.unwrap().contains("waiting for"));
    }

    #[cfg(unix)]
    #[test]
    fn silent_scripts_are_not_running() {
        let mut s = source(&["sh", "-c", "exec sleep 30"], json!({ "stale_ms": 100 }));
        let u = s.poll();
        assert!(!u.status.running);
        assert!(s.pid().is_some());
        std::thread::sleep(Duration::from_millis(50));
        s.poll();
        assert!(s.diagnostics().last_error.unwrap().contains("has sent no data"));
    }
}
