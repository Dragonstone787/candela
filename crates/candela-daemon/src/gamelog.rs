//! The game log: a plain text file of what the game integrations saw and which
//! effects that started, for checking them while or after playing.
//!
//! ```text
//! 2026-12-08 21:04:02.315  War Thunder  battle started; HUD messages about Kampfwurst count as yours
//! 2026-12-08 21:05:40.102  War Thunder  HUD "Kampfwurst (Tiger E) destroyed T-34 (1941)" → wt.kill
//! 2026-12-08 21:05:40.118  effects      wt.kill → flash #ffd700, 0.6 s on all devices
//! 2026-12-08 21:06:12.950  War Thunder  HUD "Biggles (Bf 109) shot down Hans (Yak-3)" → not about you
//! ```
//!
//! It lives next to the service's own log (`game-events.log`, see
//! [`crate::desktop::log_path`]); `candela events` shows it as it grows. Lines are
//! handed to a writer thread, so nobody waits for the disk; the file starts over
//! (keeping one older copy) once it passes [`MAX_BYTES`].

use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime};

/// The log starts over (as `game-events.old.log`) beyond this size.
pub const MAX_BYTES: u64 = 2 * 1024 * 1024;

/// The game log's file, next to the service's log.
pub fn path() -> PathBuf {
    crate::desktop::log_path().with_file_name("game-events.log")
}

/// The local time zone as it was at start, where it can only be read then (the
/// `time` crate refuses to read it later while threads run on Unix).
static START_OFFSET: OnceLock<time::UtcOffset> = OnceLock::new();

/// Reads the local time zone; call it at the start of `main`, before any thread.
pub fn init_local_time() {
    let _ = START_OFFSET.set(time::UtcOffset::current_local_offset().unwrap_or(time::UtcOffset::UTC));
    candela_lcd::clock::set_local_offset(|| local_offset().whole_seconds());
}

pub(crate) fn local_offset() -> time::UtcOffset {
    let start = START_OFFSET.get().copied().unwrap_or(time::UtcOffset::UTC);
    // Windows can always read it, and so follows daylight saving changes.
    if cfg!(windows) {
        return time::UtcOffset::current_local_offset().unwrap_or(start);
    }
    #[cfg(target_os = "linux")]
    return zone::offset(start);
    #[cfg(not(target_os = "linux"))]
    start
}

/// The local time zone on Linux, read again from the C library at each quarter of
/// an hour (summer and winter time and every zone change at one) and after the PC
/// slept, so a service that runs for weeks keeps the right clock.
#[cfg(target_os = "linux")]
mod zone {
    use std::sync::Mutex;
    use std::time::{Instant, SystemTime};

    /// Time zones change at a full quarter of an hour.
    const SLOT_S: i64 = 900;

    /// The zone as last read, and when.
    #[derive(Clone, Copy)]
    pub(super) struct Read {
        pub offset: time::UtcOffset,
        pub wall: SystemTime,
        pub mono: Instant,
    }

    static LAST: Mutex<Option<Read>> = Mutex::new(None);

    // POSIX, in glibc and musl; the `libc` crate of this lock file doesn't have it for Linux.
    unsafe extern "C" {
        fn tzset();
    }

    pub(super) fn offset(start: time::UtcOffset) -> time::UtcOffset {
        let (wall, mono) = (SystemTime::now(), Instant::now());
        let mut last = LAST.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(r) = *last
            && !stale(&r, wall, mono)
        {
            return r.offset;
        }
        let offset = read(wall).unwrap_or_else(|| last.map_or(start, |r| r.offset));
        *last = Some(Read { offset, wall, mono });
        offset
    }

    fn secs(t: SystemTime) -> i64 {
        match t.duration_since(SystemTime::UNIX_EPOCH) {
            Ok(d) => i64::try_from(d.as_secs()).unwrap_or(i64::MAX),
            Err(e) => -i64::try_from(e.duration().as_secs()).unwrap_or(i64::MAX),
        }
    }

    /// Whether the zone read at `r` is to be read again at `wall`/`mono`: another
    /// quarter of an hour began, or the wall clock went further than the monotonic
    /// one (which stands still while the PC sleeps) or back.
    pub(super) fn stale(r: &Read, wall: SystemTime, mono: Instant) -> bool {
        if secs(wall).div_euclid(SLOT_S) != secs(r.wall).div_euclid(SLOT_S) {
            return true;
        }
        let Ok(walked) = wall.duration_since(r.wall) else { return true };
        walked.saturating_sub(mono.saturating_duration_since(r.mono)).as_secs() >= 2
    }

    /// The zone's offset at `at`, as the C library has it now (`tzset` first, so a
    /// changed zone counts too).
    fn read(at: SystemTime) -> Option<time::UtcOffset> {
        let t = libc::time_t::try_from(secs(at)).ok()?;
        // SAFETY: an all-zero `tm` is a valid value of the plain C structure.
        let mut tm: libc::tm = unsafe { std::mem::zeroed() };
        // SAFETY: `tzset` takes no arguments and reads `TZ` and the zone files;
        // `localtime_r` writes only into `tm`, which outlives the call.
        let done = unsafe {
            tzset();
            !libc::localtime_r(&t, &mut tm).is_null()
        };
        if !done {
            return None;
        }
        time::UtcOffset::from_whole_seconds(i32::try_from(tm.tm_gmtoff).ok()?).ok()
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::time::Duration;

        #[test]
        fn the_zone_is_read_again_each_quarter_hour_and_after_sleep() {
            let mono = Instant::now();
            let wall = SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000);
            let r = Read { offset: time::UtcOffset::UTC, wall, mono };
            let at = |s: u64| wall + Duration::from_secs(s);
            assert!(!stale(&r, at(60), mono + Duration::from_secs(60)), "a minute later");
            assert!(stale(&r, at(900), mono + Duration::from_secs(900)), "the next quarter of an hour");
            assert!(stale(&r, at(300), mono + Duration::from_secs(10)), "it slept for most of five minutes");
            assert!(stale(&r, wall - Duration::from_secs(5), mono + Duration::from_secs(1)), "the clock went back");
            assert!(read(SystemTime::now()).is_some_and(|o| o.whole_hours().abs() <= 14));
        }
    }
}

/// The local day of the week and time of day, for auto-profile rules with a
/// `time` window.
pub fn local_now() -> candela_games::LocalTime {
    let t = time::OffsetDateTime::now_utc().to_offset(local_offset());
    candela_games::LocalTime::new(t.weekday().number_days_from_monday(), t.hour(), t.minute())
}

/// `2026-12-08 21:04:02.315`, local time.
pub fn timestamp(at: SystemTime) -> String {
    let t = time::OffsetDateTime::from(at).to_offset(local_offset());
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03}",
        t.year(),
        u8::from(t.month()),
        t.day(),
        t.hour(),
        t.minute(),
        t.second(),
        t.millisecond()
    )
}

/// Where lines go: nowhere until [`GameLog::start`] (tests never write a file).
#[derive(Default)]
pub struct GameLog {
    tx: Mutex<Option<Sender<(SystemTime, String)>>>,
}

impl GameLog {
    /// Starts writing to `path` from a thread of its own.
    pub fn start(&self, path: PathBuf) {
        let (tx, rx) = mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("game-log".into())
            .spawn(move || write_lines(&path, rx));
        match spawned {
            Ok(_) => {
                *self.tx.lock().unwrap_or_else(|e| e.into_inner()) = Some(tx);
                self.line(format!("Candela {} started", env!("CARGO_PKG_VERSION")));
            }
            Err(e) => tracing::warn!("no game log: {e}"),
        }
    }

    /// Adds a line (stamped now), made safe by [`sanitize`]. Does nothing until
    /// the log is started.
    pub fn line(&self, text: impl Into<String>) {
        if let Some(tx) = self.tx.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            let _ = tx.send((SystemTime::now(), sanitize(&text.into())));
        }
    }

    /// `"<source>  <text>"`, the source padded so the texts line up.
    pub fn from(&self, source: &str, text: impl AsRef<str>) {
        self.line(format!("{source:<12} {}", text.as_ref()));
    }
}

/// A line made safe to keep in a file and to show in a terminal. Text from games
/// (players' names, a script adapter's output) could carry line breaks that fake
/// log lines, or terminal escape codes: control characters are shown as
/// `\u{1b}` instead. And web addresses lose their password and query string, where
/// an adapter's URL may carry a key: `https://user:pw@host/x?key=1` is logged as
/// `https://host/x?…`.
pub fn sanitize(line: &str) -> String {
    let safe: String = line
        .chars()
        .map(|c| match c {
            '\t' => " ".to_string(),
            c if c.is_control() => c.escape_unicode().to_string(),
            c => c.to_string(),
        })
        .collect();
    redact_urls(&safe)
}

/// `scheme://user:pw@host/path?query#frag` → `scheme://host/path?…`.
fn redact_urls(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find("://") {
        // The scheme: letters, digits, `+ - .` right before `://`.
        let scheme_start = rest[..i]
            .rfind(|c: char| !(c.is_ascii_alphanumeric() || "+-.".contains(c)))
            .map_or(0, |j| j + 1);
        if scheme_start == i {
            out.push_str(&rest[..i + 3]);
            rest = &rest[i + 3..];
            continue;
        }
        out.push_str(&rest[..i + 3]);
        let after = &rest[i + 3..];
        let end = after
            .find(|c: char| c.is_whitespace() || "\"'<>`".contains(c))
            .unwrap_or(after.len());
        let url = &after[..end];
        let auth_end = url.find(['/', '?', '#']).unwrap_or(url.len());
        let host = &url[..auth_end];
        out.push_str(host.rsplit_once('@').map_or(host, |(_, h)| h));
        let tail = &url[auth_end..];
        match tail.find(['?', '#']) {
            Some(q) => {
                out.push_str(&tail[..q]);
                out.push_str("?…");
            }
            None => out.push_str(tail),
        }
        rest = &after[end..];
    }
    out.push_str(rest);
    out
}

/// The writer thread: appends lines as they come, until every sender is gone.
fn write_lines(path: &Path, rx: Receiver<(SystemTime, String)>) {
    let mut file: Option<File> = None;
    let mut warned = false;
    while let Ok(first) = rx.recv() {
        let mut batch = vec![first];
        batch.extend(rx.try_iter());
        if file.is_none() {
            file = open(path).map_err(|e| {
                if !warned {
                    tracing::warn!("cannot write the game log {}: {e}", path.display());
                    warned = true;
                }
            }).ok();
        }
        let Some(f) = file.as_mut() else {
            continue;
        };
        let mut text = String::new();
        for (at, line) in batch {
            text.push_str(&timestamp(at));
            text.push_str("  ");
            text.push_str(line.trim_end());
            text.push('\n');
        }
        if f.write_all(text.as_bytes()).and_then(|()| f.flush()).is_err() {
            file = None;
            continue;
        }
        if f.metadata().is_ok_and(|m| m.len() > MAX_BYTES) {
            file = None;
            // One that can't move on (see `candela_games::files`) starts over.
            if candela_games::files::move_on(path, &old_path(path)).is_err() {
                let _ = candela_games::files::append(path, true);
            }
        }
    }
}

fn old_path(path: &Path) -> PathBuf {
    path.with_file_name("game-events.old.log")
}

/// Opens the game log to add lines to: never through a link while Candela has
/// administrator rights (the folder is the account's own; see
/// `candela_games::files`).
fn open(path: &Path) -> std::io::Result<File> {
    candela_games::files::append(path, false)
}

/// `candela events`: prints the game log's last `tail` lines (all with `None`) and
/// then new lines as they are written, until Ctrl+C. Follows the file when it
/// starts over.
pub fn show(path: &Path, tail: Option<usize>) -> anyhow::Result<()> {
    let mut out = std::io::stdout().lock();
    writeln!(out, "Game log: {} (Ctrl+C to stop)", path.display())?;
    let mut pos = 0u64;
    if let Ok(f) = File::open(path) {
        let lines: Vec<String> = BufReader::new(&f).lines().map_while(Result::ok).collect();
        let skip = tail.map_or(0, |n| lines.len().saturating_sub(n));
        for l in &lines[skip..] {
            writeln!(out, "{}", sanitize(l))?;
        }
        pos = f.metadata().map(|m| m.len()).unwrap_or(0);
    } else {
        writeln!(out, "(nothing yet: the log appears once the service runs)")?;
    }
    out.flush()?;
    loop {
        std::thread::sleep(Duration::from_millis(250));
        let Ok(mut f) = File::open(path) else {
            continue;
        };
        let len = f.metadata().map(|m| m.len()).unwrap_or(0);
        if len < pos {
            // It started over.
            pos = 0;
        }
        if len == pos {
            continue;
        }
        f.seek(SeekFrom::Start(pos))?;
        let mut new = String::new();
        f.read_to_string(&mut new)?;
        // Only whole lines; the rest comes with the next read.
        let whole = new.rfind('\n').map_or(0, |i| i + 1);
        for l in new[..whole].lines() {
            writeln!(out, "{}", sanitize(l))?;
        }
        out.flush()?;
        pos += whole as u64;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_are_made_safe() {
        // Control characters can't fake lines or reach the terminal.
        assert_eq!(sanitize("a\nfake line\x1b[2Jb\tc"), "a\\u{a}fake line\\u{1b}[2Jb c");
        // Passwords and query strings are left out of addresses.
        assert_eq!(
            sanitize("GET https://me:secret@api.example.com/v1/x?key=abc123&q=1 failed: 401"),
            "GET https://api.example.com/v1/x?… failed: 401"
        );
        assert_eq!(sanitize("connected to http://127.0.0.1:8111"), "connected to http://127.0.0.1:8111");
        assert_eq!(sanitize("(udp://0.0.0.0:5000) and \"http://h/p#frag\""), "(udp://0.0.0.0:5000) and \"http://h/p?…\"");
        assert_eq!(sanitize("no scheme ://here"), "no scheme ://here");
        assert_eq!(sanitize("HUD \"Kampfwurst (Tiger) destroyed T-34\" → wt.kill"), "HUD \"Kampfwurst (Tiger) destroyed T-34\" → wt.kill");
    }

    #[test]
    fn lines_are_stamped_written_and_start_over_when_big() {
        let dir = std::env::temp_dir().join(format!("candela-gamelog-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("game-events.log");
        let log = GameLog::default();
        log.line("dropped: not started");
        log.start(path.clone());
        log.from("War Thunder", "HUD \"A (Tiger) destroyed B\" → wt.kill");
        log.from("effects", "wt.kill → flash #ffd700, 0.6 s on all devices");
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        let text = loop {
            let t = std::fs::read_to_string(&path).unwrap_or_default();
            if t.lines().count() >= 3 || std::time::Instant::now() > deadline {
                break t;
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 3, "{text}");
        assert!(lines[0].ends_with(&format!("Candela {} started", env!("CARGO_PKG_VERSION"))));
        assert!(lines[1].ends_with("War Thunder  HUD \"A (Tiger) destroyed B\" → wt.kill"), "{}", lines[1]);
        // "2026-12-08 21:04:02.315  ..."
        let stamp = &lines[1][..23];
        assert_eq!((stamp.as_bytes()[4], stamp.as_bytes()[10], stamp.as_bytes()[19]), (b'-', b' ', b'.'), "{stamp}");
        // Past the size limit the file starts over, keeping one older copy.
        let big = "x".repeat(64 * 1024);
        for _ in 0..40 {
            log.line(big.clone());
        }
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        while !old_path(&path).exists() && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(old_path(&path).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
