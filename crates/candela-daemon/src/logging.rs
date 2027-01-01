//! The service's log: to the terminal, or in `--background` mode to the log file,
//! plus the last lines in memory for the website (Settings → Expert). The level
//! can be raised to debug while running ("Debug log"), and on Windows a window can
//! show the log live ("Show terminal"): a process of its own, fed through a queue
//! that never makes a thread that logs wait. The log file is capped: at 5 MB it
//! moves on to `candela.1.log`, and three files at most are kept.

use std::collections::VecDeque;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Child;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::{EnvFilter, Registry, fmt, reload};

/// Lines kept for `GET /api/log`.
pub const KEEP_LINES: usize = 2000;
/// The longest line kept (longer ones are cut).
const MAX_LINE: usize = 4000;

/// The level with "Debug log" on: Candela's own crates in detail, the rest as usual.
/// A test checks that every crate of Candela's the service uses is here.
const DEBUG_FILTER: &str = "info,candela=debug,candela_core=debug,candela_drivers=debug,candela_lcd=debug,\
     candela_sensors=debug,candela_smbus=debug,candela_games=debug,candela_screen=debug,candela_audio=debug,\
     candela_gpu=debug,candela_osd=debug,candela_displays=debug,candela_capture=debug,candela_openrgb=debug,candela_net=debug,candela_micfx=debug,\
     candela_gputest=debug,candela_kbd=debug,candela_maker=debug";
const NORMAL_FILTER: &str = "info";

/// The log's recent lines.
static RECENT: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new());
/// The log window is open ("Show terminal").
static CONSOLE: AtomicBool = AtomicBool::new(false);
/// The log window, while it is open.
static WINDOW: Mutex<Option<Window>> = Mutex::new(None);
/// Lines the log window's queue had no room for: the window was paused (Mark,
/// Pause, Ctrl+S or a selection stop a console until they end).
static WINDOW_LEFT_OUT: AtomicU64 = AtomicU64::new(0);
/// Called when the person closes the log window themselves.
static ON_WINDOW_CLOSED: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();
/// Lines that wait for the log window at most; more are left out.
const WINDOW_QUEUE: usize = 2000;
/// The argument that runs `candela` as the log window (see [`log_window`]).
#[cfg(windows)]
pub const LOG_WINDOW_ARG: &str = "--log-window";
/// `RUST_LOG` is set: it decides the level, not the debug switch.
static FROM_ENV: AtomicBool = AtomicBool::new(false);
/// The process had a console of its own at start (run from a terminal).
static IN_TERMINAL: AtomicBool = AtomicBool::new(false);
static FILTER: OnceLock<reload::Handle<EnvFilter, Registry>> = OnceLock::new();
/// The log file, when logging to one.
static FILE: OnceLock<std::path::PathBuf> = OnceLock::new();

/// The log file's cap: past it, the file moves on to `candela.1.log` (that one to
/// `candela.2.log`), so [`LOG_FILES`] files of about 5 MB at most are kept.
const MAX_LOG_FILE: u64 = 5 * 1024 * 1024;
/// The log file and its older parts.
const LOG_FILES: usize = 3;

/// Where log lines go.
struct Sink {
    file: Option<Mutex<LogFile>>,
}

/// The log file, which moves on when it reaches its cap.
struct LogFile {
    path: PathBuf,
    /// None while it can't be opened (at the start, or again after moving on): tried
    /// again at a line after [`OPEN_AGAIN`].
    file: Option<std::fs::File>,
    size: u64,
    max: u64,
    /// When it was last tried, while it is closed.
    tried: Option<Instant>,
}

/// How often a log file that can't be opened is tried again.
const OPEN_AGAIN: Duration = Duration::from_secs(60);

impl LogFile {
    /// Opens the log for appending; one already over the cap moves on first.
    fn open(path: PathBuf, max: u64) -> std::io::Result<Self> {
        if std::fs::metadata(&path).is_ok_and(|m| m.len() >= max) {
            move_on(&path);
        }
        let file = crate::desktop::open_log(&path)?;
        let size = file.metadata().map_or(0, |m| m.len());
        Ok(Self {
            path,
            file: Some(file),
            size,
            max,
            tried: None,
        })
    }

    /// A log that couldn't be opened now: tried again at the lines after
    /// [`OPEN_AGAIN`], so trouble at the start (a full drive) doesn't cost the log.
    fn closed(path: PathBuf, max: u64) -> Self {
        Self {
            path,
            file: None,
            size: 0,
            max,
            tried: Some(Instant::now()),
        }
    }

    /// Writes a line; false while the file isn't open.
    fn write(&mut self, line: &[u8]) -> bool {
        if self.file.is_none() && self.tried.is_none_or(|t| t.elapsed() >= OPEN_AGAIN) {
            self.tried = Some(Instant::now());
            if let Ok(again) = Self::open(self.path.clone(), self.max) {
                *self = again;
            }
        }
        if self.size > 0 && self.size + line.len() as u64 > self.max {
            // Closed first: Windows doesn't move a file that is open.
            self.file = None;
            move_on(&self.path);
            self.file = candela_games::files::append(&self.path, false).ok();
            self.size = self.file.as_ref().and_then(|f| f.metadata().ok()).map_or(0, |m| m.len());
        }
        if let Some(file) = &mut self.file
            && file.write_all(line).is_ok()
        {
            self.size += line.len() as u64;
        }
        if self.file.is_none() && self.tried.is_none() {
            self.tried = Some(Instant::now());
        }
        self.file.is_some()
    }
}

/// `candela.log` → `candela.1.log` → `candela.2.log`; the oldest is dropped. A log
/// that can't be moved (another program holds it, or put a link in its older part's
/// place while Candela has administrator rights, see `candela_games::files`) starts
/// over instead, so it never grows past its cap.
fn move_on(path: &Path) {
    for n in (1..LOG_FILES - 1).rev() {
        let _ = candela_games::files::move_on(&older(path, n), &older(path, n + 1));
    }
    if candela_games::files::move_on(path, &older(path, 1)).is_err() {
        let _ = candela_games::files::append(path, true);
    }
}

/// `candela.<n>.log`, the `n`th older part of the log.
fn older(path: &Path, n: usize) -> PathBuf {
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    match path.extension() {
        Some(ext) => path.with_file_name(format!("{stem}.{n}.{}", ext.to_string_lossy())),
        None => path.with_file_name(format!("{stem}.{n}")),
    }
}

/// The log at `path` with its older parts, the oldest first.
pub fn files(path: &Path) -> Vec<PathBuf> {
    (1..LOG_FILES).rev().map(|n| older(path, n)).chain([path.to_path_buf()]).collect()
}

/// One formatted log event, written when dropped.
struct Line<'a> {
    sink: &'a Sink,
    buf: Vec<u8>,
}

impl Write for Line<'_> {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.buf.extend_from_slice(data);
        Ok(data.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Drop for Line<'_> {
    fn drop(&mut self) {
        if self.buf.is_empty() {
            return;
        }
        let written = self
            .sink
            .file
            .as_ref()
            .is_some_and(|file| file.lock().is_ok_and(|mut f| f.write(&self.buf)));
        if !written {
            let _ = std::io::stdout().write_all(&self.buf);
        }
        if CONSOLE.load(Ordering::Relaxed) {
            to_window(&self.buf);
        }
        remember(&self.buf);
    }
}

impl<'a> fmt::MakeWriter<'a> for Sink {
    type Writer = Line<'a>;
    fn make_writer(&'a self) -> Self::Writer {
        Line {
            sink: self,
            buf: Vec::with_capacity(160),
        }
    }
}

/// Keeps a formatted event's lines (without colour codes) for the website.
fn remember(bytes: &[u8]) {
    let text = String::from_utf8_lossy(bytes);
    let Ok(mut recent) = RECENT.lock() else {
        return;
    };
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        let mut line = strip_ansi(line);
        if line.len() > MAX_LINE {
            let mut cut = MAX_LINE;
            while !line.is_char_boundary(cut) {
                cut -= 1;
            }
            line.truncate(cut);
            line.push('…');
        }
        if recent.len() == KEEP_LINES {
            recent.pop_front();
        }
        recent.push_back(line);
    }
}

/// `line` without ANSI colour sequences (`ESC [ … letter`).
fn strip_ansi(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' && chars.peek() == Some(&'[') {
            chars.next();
            for c in chars.by_ref() {
                if c.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// The last `n` log lines, oldest first.
pub fn recent(n: usize) -> Vec<String> {
    let recent = RECENT.lock().map(|r| r.clone()).unwrap_or_default();
    let skip = recent.len().saturating_sub(n);
    recent.into_iter().skip(skip).collect()
}

/// A line's time: `2026-12-24T10:11:12.123Z`. The three digits also say that the line
/// is from a version that writes names in quotes: older ones had six (`report/log.rs`).
struct Time;

impl fmt::time::FormatTime for Time {
    fn format_time(&self, w: &mut fmt::format::Writer<'_>) -> std::fmt::Result {
        w.write_str(&time_of(time::OffsetDateTime::now_utc()))
    }
}

fn time_of(t: time::OffsetDateTime) -> String {
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z",
        t.year(),
        u8::from(t.month()),
        t.day(),
        t.hour(),
        t.minute(),
        t.second(),
        t.millisecond()
    )
}

/// Sets up logging: to the terminal, or in `background` mode to the log file.
pub fn init(background: bool) {
    let from_env = EnvFilter::try_from_default_env().ok();
    FROM_ENV.store(from_env.is_some(), Ordering::Relaxed);
    IN_TERMINAL.store(has_console(), Ordering::Relaxed);
    let (filter, handle) = reload::Layer::new(from_env.unwrap_or_else(|| EnvFilter::new(NORMAL_FILTER)));
    let _ = FILTER.set(handle);
    let mut file = None;
    if background {
        let path = crate::desktop::log_path();
        match LogFile::open(path.clone(), MAX_LOG_FILE) {
            Ok(f) => {
                file = Some(Mutex::new(f));
                let _ = FILE.set(path);
            }
            Err(e) => {
                eprintln!("cannot open the log {}: {e}; tried again every minute", path.display());
                file = Some(Mutex::new(LogFile::closed(path.clone(), MAX_LOG_FILE)));
                let _ = FILE.set(path);
            }
        }
    }
    let ansi = file.is_none() && !cfg!(windows);
    let layer = fmt::layer().with_ansi(ansi).with_timer(Time).with_writer(Sink { file });
    let _ = tracing_subscriber::registry().with(filter).with(layer).try_init();
}

/// The log file in use, if logging to one.
pub fn file() -> Option<&'static std::path::Path> {
    FILE.get().map(|p| p.as_path())
}

/// Raises the level to debug, or back to normal. No effect when `RUST_LOG` is set.
pub fn set_debug(on: bool) {
    if FROM_ENV.load(Ordering::Relaxed) {
        return;
    }
    if let Some(handle) = FILTER.get() {
        let _ = handle.modify(|f| *f = EnvFilter::new(if on { DEBUG_FILTER } else { NORMAL_FILTER }));
        tracing::info!("debug log {}", if on { "on" } else { "off" });
    }
}

/// What the developer settings can do in this run.
pub fn status() -> serde_json::Value {
    serde_json::json!({
        "level_from_env": FROM_ENV.load(Ordering::Relaxed),
        "console_available": cfg!(windows) && !IN_TERMINAL.load(Ordering::Relaxed),
        "in_terminal": IN_TERMINAL.load(Ordering::Relaxed),
        "console_open": CONSOLE.load(Ordering::Relaxed),
        "log_file": file().map(|p| p.display().to_string()),
    })
}

#[cfg(windows)]
fn has_console() -> bool {
    // SAFETY: a parameterless query.
    !unsafe { windows::Win32::System::Console::GetConsoleWindow() }.is_invalid()
}

#[cfg(not(windows))]
fn has_console() -> bool {
    use std::io::IsTerminal;
    std::io::stdout().is_terminal()
}

/// The log window: `candela --log-window`, a process of its own that shows what it
/// reads in its console. Nothing done in that window reaches the service: Ctrl+C
/// or closing it ends that process only, and while it is paused the lines meant
/// for it are left out instead of making every thread that logs (fan control
/// included) wait.
struct Window {
    id: u64,
    queue: SyncSender<Vec<u8>>,
    child: Arc<Mutex<Child>>,
}

/// Opens (or closes) the log window. Only on Windows, and only when Candela runs
/// without a terminal of its own.
pub fn set_console(on: bool) -> Result<(), String> {
    if !cfg!(windows) || IN_TERMINAL.load(Ordering::Relaxed) {
        return Ok(());
    }
    if !on {
        if let Some(w) = take_window(None) {
            end_window(&w);
        }
        return Ok(());
    }
    if window_alive() {
        return Ok(());
    }
    attach_window(spawn_window()?)
}

/// `f` runs when the person closes the log window themselves (not when the
/// settings do), so the setting can follow.
pub fn on_window_closed(f: impl Fn() + Send + Sync + 'static) {
    let _ = ON_WINDOW_CLOSED.set(Box::new(f));
}

#[cfg(windows)]
fn spawn_window() -> Result<Child, String> {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    /// `CREATE_NEW_CONSOLE`: the window process gets a console window of its own.
    const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
    let exe = std::env::current_exe().map_err(|e| format!("can't open the log window: {e}"))?;
    Command::new(exe)
        .arg(LOG_WINDOW_ARG)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NEW_CONSOLE)
        .spawn()
        .map_err(|e| format!("can't open the log window: {e}"))
}

#[cfg(not(windows))]
fn spawn_window() -> Result<Child, String> {
    Err("the log window is only on Windows".into())
}

/// Starts feeding the log to `child`, the window process, through its standard
/// input: first what was logged so far, then each line as it is written.
fn attach_window(mut child: Child) -> Result<(), String> {
    static NEXT_ID: AtomicU64 = AtomicU64::new(1);
    let Some(pipe) = child.stdin.take() else {
        let _ = child.kill();
        return Err("can't feed the log window".into());
    };
    let (queue, lines) = std::sync::mpsc::sync_channel(WINDOW_QUEUE);
    for line in recent(200) {
        let _ = queue.try_send(format!("{line}\n").into_bytes());
    }
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    let child = Arc::new(Mutex::new(child));
    let process = Arc::clone(&child);
    let alive = move || {
        process
            .lock()
            .is_ok_and(|mut c| matches!(c.try_wait(), Ok(None)))
    };
    WINDOW_LEFT_OUT.store(0, Ordering::Relaxed);
    let old = WINDOW
        .lock()
        .ok()
        .and_then(|mut w| w.replace(Window { id, queue, child }));
    if let Some(old) = old {
        end_window(&old);
    }
    CONSOLE.store(true, Ordering::Relaxed);
    let fed = std::thread::Builder::new()
        .name("log window".into())
        .spawn(move || feed_window(id, pipe, &lines, alive));
    if let Err(e) = fed {
        if let Some(w) = take_window(Some(id)) {
            end_window(&w);
        }
        return Err(format!("can't feed the log window: {e}"));
    }
    Ok(())
}

/// Queues a log line for the window; a full queue leaves it out (counted).
fn to_window(line: &[u8]) {
    let Ok(window) = WINDOW.lock() else {
        return;
    };
    if let Some(w) = window.as_ref()
        && w.queue.try_send(line.to_vec()).is_err()
    {
        WINDOW_LEFT_OUT.fetch_add(1, Ordering::Relaxed);
    }
}

/// Writes the queued lines to the window (`pipe`) until it goes away: closed by
/// the person (its pipe breaks, or `alive` says so while nothing is logged), or by
/// the settings (the queue is dropped).
fn feed_window(id: u64, mut pipe: impl Write, lines: &Receiver<Vec<u8>>, alive: impl Fn() -> bool) {
    loop {
        match lines.recv_timeout(Duration::from_secs(1)) {
            Ok(line) => {
                let left_out = WINDOW_LEFT_OUT.swap(0, Ordering::Relaxed);
                if left_out > 0
                    && writeln!(
                        pipe,
                        "… {left_out} lines left out while the window was paused"
                    )
                    .is_err()
                {
                    break;
                }
                if pipe.write_all(&line).is_err() {
                    break;
                }
            }
            Err(RecvTimeoutError::Disconnected) => return,
            Err(RecvTimeoutError::Timeout) => {
                if !alive() {
                    break;
                }
            }
        }
    }
    // Closed by the person: the setting follows.
    if let Some(w) = take_window(Some(id)) {
        end_window(&w);
        tracing::info!("the log window was closed");
        if let Some(f) = ON_WINDOW_CLOSED.get() {
            f();
        }
    }
}

/// The open log window (only window `id`, when given), no longer open.
fn take_window(id: Option<u64>) -> Option<Window> {
    let mut window = WINDOW.lock().ok()?;
    if id.is_some_and(|id| window.as_ref().is_some_and(|w| w.id != id)) {
        return None;
    }
    let w = window.take();
    CONSOLE.store(false, Ordering::Relaxed);
    w
}

/// Ends the window's process (it may be paused, and wouldn't see its pipe close).
/// Never called with [`WINDOW`] locked: nothing here logs, but [`to_window`] locks it.
fn end_window(w: &Window) {
    if let Ok(mut c) = w.child.lock() {
        let _ = c.kill();
        let _ = c.wait();
    }
}

/// The log window is open and its process runs; one that ended unnoticed (nothing
/// was logged since) is let go, without turning the setting off.
fn window_alive() -> bool {
    let current = WINDOW
        .lock()
        .ok()
        .and_then(|w| w.as_ref().map(|w| (w.id, Arc::clone(&w.child))));
    let Some((id, child)) = current else {
        return false;
    };
    if child
        .lock()
        .is_ok_and(|mut c| matches!(c.try_wait(), Ok(None)))
    {
        return true;
    }
    if let Some(w) = take_window(Some(id)) {
        end_window(&w);
    }
    false
}

/// `candela --log-window`, started by [`set_console`]: shows what comes down its
/// standard input (the log) in its own console window until the pipe closes.
/// Ctrl+C does nothing here, and closing the window ends this process only.
#[cfg(windows)]
pub fn log_window() -> i32 {
    use windows::Win32::Foundation::{GENERIC_READ, GENERIC_WRITE};
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };
    use windows::Win32::System::Console::{
        STD_OUTPUT_HANDLE, SetConsoleCtrlHandler, SetConsoleTitleW, SetStdHandle,
    };
    use windows::core::w;
    // SAFETY: plain console calls on this process's own console. Its standard
    // output is the null device the service passed: point it at the console's
    // screen buffer (`CONOUT$`, a static NUL-terminated name), so Rust's stdout
    // writes there as text.
    unsafe {
        let Ok(out) = CreateFileW(
            w!("CONOUT$"),
            (GENERIC_READ | GENERIC_WRITE).0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_FLAGS_AND_ATTRIBUTES(0),
            None,
        ) else {
            return 1;
        };
        let _ = SetStdHandle(STD_OUTPUT_HANDLE, out);
        let _ = SetConsoleTitleW(w!("Candela log (turn off in Settings → Expert)"));
        // Ctrl+C is a key like any other here (it copies a selection).
        let _ = SetConsoleCtrlHandler(None, true);
    }
    let mut input = std::io::stdin().lock();
    let mut output = std::io::stdout().lock();
    let _ = std::io::copy(&mut input, &mut output);
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    /// "Debug log" shows every crate of Candela's in detail, new ones too.
    #[test]
    fn the_debug_log_covers_every_crate_of_candelas() {
        let manifest = include_str!("../Cargo.toml");
        let crates: Vec<String> = manifest
            .lines()
            .filter_map(|l| l.strip_suffix(".workspace = true"))
            .filter(|name| name.starts_with("candela-"))
            .map(|name| name.replace('-', "_"))
            .collect();
        assert!(crates.len() >= 12, "{crates:?}");
        for name in crates {
            assert!(DEBUG_FILTER.contains(&format!("{name}=debug")), "{name} is missing from DEBUG_FILTER");
        }
    }

    /// The report tells this version's lines from older ones, whose names had no
    /// quotes, by their three digits after the point.
    #[test]
    fn the_time_of_a_line_has_three_digits_after_the_point() {
        let t = time::OffsetDateTime::from_unix_timestamp_nanos(1_798_107_072_004_567_891).unwrap();
        assert_eq!(time_of(t), "2026-12-24T10:11:12.004Z");
        assert_eq!(time_of(t).len(), crate::report::LINE_TIME.len());
    }

    #[test]
    fn colour_codes_are_left_out() {
        assert_eq!(strip_ansi("\u{1b}[2m2026\u{1b}[0m \u{1b}[32m INFO\u{1b}[0m hello"), "2026  INFO hello");
        assert_eq!(strip_ansi("plain"), "plain");
    }

    #[test]
    fn the_last_lines_are_kept() {
        remember(b"first line\nsecond line\n");
        remember("\u{1b}[31mthird\u{1b}[0m".as_bytes());
        let last = recent(3);
        assert_eq!(last.len(), 3);
        assert_eq!(last[2], "third");
        let long = "x".repeat(MAX_LINE + 50);
        remember(long.as_bytes());
        assert!(recent(1)[0].chars().count() <= MAX_LINE + 1);
        for i in 0..KEEP_LINES + 5 {
            remember(format!("line {i}").as_bytes());
        }
        assert_eq!(recent(usize::MAX).len(), KEEP_LINES);
        assert_eq!(recent(1)[0], format!("line {}", KEEP_LINES + 4));
    }

    /// The log window is fed from a thread of its own: a window that stops reading
    /// (paused) never makes the logging wait, and one closed by the person turns
    /// the setting off. `sh` stands in for the window process.
    #[cfg(unix)]
    #[test]
    fn the_log_window_never_holds_up_the_log() {
        use std::process::{Command, Stdio};
        use std::time::Instant;
        let dir = std::env::temp_dir().join(format!("candela-window-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let out = dir.join("window.txt");
        let window = |script: &str| {
            Command::new("sh")
                .arg("-c")
                .arg(script)
                .arg(&out)
                .stdin(Stdio::piped())
                .spawn()
                .unwrap()
        };
        let closed = Arc::new(AtomicU64::new(0));
        let count = Arc::clone(&closed);
        on_window_closed(move || {
            count.fetch_add(1, Ordering::Relaxed);
        });
        let until = |what: &str, done: &dyn Fn() -> bool| {
            let t0 = Instant::now();
            while !done() {
                assert!(t0.elapsed() < Duration::from_secs(5), "timed out: {what}");
                std::thread::sleep(Duration::from_millis(20));
            }
        };

        // Lines reach the window in order.
        attach_window(window(r#"exec cat > "$0""#)).unwrap();
        assert!(CONSOLE.load(Ordering::Relaxed));
        for i in 0..50 {
            to_window(format!("window line {i}\n").as_bytes());
        }
        let read = || std::fs::read_to_string(&out).unwrap_or_default();
        until("the lines in the window", &|| {
            read().contains("window line 49\n")
        });
        let text = read();
        assert!(
            text.find("window line 3\n") < text.find("window line 4\n"),
            "{text}"
        );

        // The person closes it (nothing is logged meanwhile): the setting follows.
        let child = WINDOW
            .lock()
            .unwrap()
            .as_ref()
            .map(|w| Arc::clone(&w.child))
            .unwrap();
        child.lock().unwrap().kill().unwrap();
        until("the window noticed closed", &|| {
            !CONSOLE.load(Ordering::Relaxed)
        });
        until("the setting turned off", &|| {
            closed.load(Ordering::Relaxed) == 1
        });

        // A paused window stops reading: the log goes on, the rest is left out.
        attach_window(window("exec sleep 30")).unwrap();
        let line = format!("{}\n", "x".repeat(200));
        let t0 = Instant::now();
        for _ in 0..20_000 {
            to_window(line.as_bytes());
        }
        assert!(
            t0.elapsed() < Duration::from_secs(2),
            "the log waited {:?}",
            t0.elapsed()
        );
        // (On a busy computer the window's thread may only now have taken its first
        // lines, and the count with them: more lines count again once it is stuck.)
        until("lines left out", &|| {
            for _ in 0..WINDOW_QUEUE {
                to_window(line.as_bytes());
            }
            WINDOW_LEFT_OUT.load(Ordering::Relaxed) > 0
        });

        // Turned off in the settings: the window ends; that isn't the person closing it.
        let w = take_window(None).unwrap();
        end_window(&w);
        drop(w);
        assert!(!CONSOLE.load(Ordering::Relaxed));
        std::thread::sleep(Duration::from_millis(1300));
        assert_eq!(closed.load(Ordering::Relaxed), 1);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn the_log_file_moves_on_at_its_cap() {
        let dir = std::env::temp_dir().join(format!("candela-log-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("candela.log");
        // 20 bytes a line, 100 a file: five lines each.
        let mut log = LogFile::open(path.clone(), 100).unwrap();
        for i in 0..23 {
            log.write(format!("line {i:02} ..........\n").as_bytes());
        }
        let read = |p: PathBuf| std::fs::read_to_string(p).unwrap_or_default();
        let lines = |text: String| -> Vec<String> { text.lines().map(|l| l[5..7].to_string()).collect() };
        assert_eq!(lines(read(path.clone())), ["20", "21", "22"]);
        assert_eq!(lines(read(older(&path, 1))), ["15", "16", "17", "18", "19"]);
        assert_eq!(lines(read(older(&path, 2))), ["10", "11", "12", "13", "14"]);
        assert!(!older(&path, 3).exists(), "three files at most");
        // A log over its cap when the service starts moves on first.
        drop(log);
        std::fs::write(&path, [b'x'; 150]).unwrap();
        let log = LogFile::open(path.clone(), 100).unwrap();
        assert_eq!((log.size, read(older(&path, 1)).len()), (0, 150));
        std::fs::remove_dir_all(&dir).ok();
    }

    /// A log that couldn't be opened at the start is tried again a minute later.
    #[test]
    fn a_log_that_cant_be_opened_is_tried_again() {
        let dir = std::env::temp_dir().join(format!("candela-log-again-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        // A file where the folder should be: nothing can be opened in it.
        std::fs::write(&dir, b"x").unwrap();
        let path = dir.join("candela.log");
        assert!(LogFile::open(path.clone(), 1000).is_err());
        let mut log = LogFile::closed(path.clone(), 1000);
        std::fs::remove_file(&dir).unwrap();
        std::fs::create_dir_all(&dir).unwrap();
        assert!(!log.write(b"too soon\n"), "not before a minute");
        log.tried = Instant::now().checked_sub(OPEN_AGAIN);
        assert!(log.write(b"later\n"));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "later\n");
        std::fs::remove_dir_all(&dir).ok();
    }
}
