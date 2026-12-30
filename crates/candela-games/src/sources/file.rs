//! `file` adapters: follow a text file a game writes, line by line, such as Elite
//! Dangerous's journal.
//!
//! - `path` may use environment variables (`%USERPROFILE%`), `~` for the home
//!   folder, and `*` or `?` in the file name: then the newest matching file is
//!   followed, and a newer one that appears is switched to (Elite starts a new
//!   journal for every game session). A relative path is relative to the adapters
//!   folder.
//! - Lines written before the adapter started are skipped, so old events never
//!   fire. A file that appears later, or one that starts over (truncated, or
//!   replaced by a new file of the same name), is read from its start.
//! - Each line that is JSON goes through the rules as a document; any other line
//!   becomes `{"line": "<text>"}`, for `match` rules on `/line`. Lines are records
//!   (see `rules.rs`): every matching line fires.
//! - With a `process` filter the file is only open while that process runs, and
//!   the adapter counts as running while it runs and the file is found. Without
//!   one it counts as running while lines arrived within `stale_ms`.
//!
//! The file is only read, never written, and nothing is started, so these
//! adapters work while Candela has administrator rights too. But the adapter file
//! is the user's, which any program of theirs can change, and what an adapter reads
//! shows on the Data sources page and in the API. So with those rights Candela reads
//! nothing for it that such a program can't read itself:
//!
//! - the file (and its folder) must not be a link: the folders games write to belong
//!   to the user;
//! - on Windows, the user's account must be allowed to read the file without
//!   administrator rights (`rights::account_may_read`), which every log a game
//!   writes for its player is.

use crate::core::{AdapterCore, MAX_LINE_BYTES};
use candela_core::{EventDesc, GameSource, GameStatus, GameUpdate, SignalDesc, SourceDiagnostics};
use serde_json::{Map, Value};
use std::fs::{File, Metadata};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

/// Poll interval while lines arrive.
const ACTIVE_INTERVAL: Duration = Duration::from_millis(100);
/// Poll interval otherwise.
const IDLE_INTERVAL: Duration = Duration::from_millis(250);
/// Lines arrived within this long count as "arriving".
const ACTIVE_FOR: Duration = Duration::from_secs(2);
/// How often the folder is looked at for a newer file (and the path for a file
/// that replaced the one being read).
const SCAN_INTERVAL: Duration = Duration::from_secs(2);
/// Most bytes read per poll; the rest follows on the next ones.
const MAX_READ: u64 = 1 << 20;

/// What tells two files at the same path apart: the device and inode on Unix; on
/// Windows the volume's serial number and the file's index on it. (Not the
/// creation time: Windows gives a file made under a name that was deleted moments
/// before the old file's creation time, so a log a game deletes and writes anew
/// would look like the same file.)
type FileId = (u64, u64);

/// The identity and length of an open file.
fn id_of(file: &File) -> std::io::Result<(FileId, u64)> {
    let meta = file.metadata()?;
    #[cfg(unix)]
    let id = {
        use std::os::unix::fs::MetadataExt;
        (meta.dev(), meta.ino())
    };
    #[cfg(windows)]
    let id = {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Storage::FileSystem::{BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle};
        // SAFETY: the handle is `file`'s, open for the call; `info` is a plain
        // struct the call fills in.
        let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
        if unsafe { GetFileInformationByHandle(file.as_raw_handle() as _, &mut info) } == 0 {
            return Err(std::io::Error::last_os_error());
        }
        (
            u64::from(info.dwVolumeSerialNumber),
            (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow),
        )
    };
    #[cfg(not(any(unix, windows)))]
    let id = (0, 0);
    Ok((id, meta.len()))
}

/// The identity and length of the file at `path` now; `None` when there is none
/// (or it can't be opened).
fn id_at(path: &Path) -> Option<(FileId, u64)> {
    id_of(&File::open(path).ok()?).ok()
}

/// The file being read.
struct Tail {
    path: PathBuf,
    file: File,
    id: FileId,
    /// Where the next read starts.
    pos: u64,
    /// The start of a line whose end hasn't been written yet.
    partial: Vec<u8>,
    /// Inside a line too long to keep: skipped up to its end.
    skipping: bool,
}

/// Where reading stopped in a file that isn't open: one that existed when the
/// adapter started (its end), or one let go while the game didn't run.
struct Known {
    path: PathBuf,
    id: FileId,
    pos: u64,
}

/// Follows a log file.
pub(crate) struct FileSource {
    core: AdapterCore,
    /// `path` as written in the adapter file.
    pattern: String,
    /// The adapters folder, the base of a relative `path`.
    base_dir: PathBuf,
    tail: Option<Tail>,
    known: Option<Known>,
    /// The files that existed at the start have been looked at.
    started: bool,
    next_scan: Instant,
    last_line: Option<Instant>,
    /// Why no file is being read.
    problem: Option<String>,
    /// Links are refused (see [`crate::files::open`]), and files only an
    /// administrator may read.
    refuse_links: bool,
    /// Whether the user's account may read a file without administrator rights
    /// (`rights::account_may_read`; a test's own answer).
    may_read: fn(&File) -> std::io::Result<bool>,
}

impl FileSource {
    /// `refuse_links`: the file and its folder must not be links, and the user must
    /// be allowed to read it (while Candela has administrator rights).
    pub(crate) fn new(core: AdapterCore, pattern: &str, base_dir: PathBuf, refuse_links: bool) -> Self {
        Self {
            core,
            pattern: pattern.to_string(),
            base_dir,
            tail: None,
            known: None,
            started: false,
            next_scan: Instant::now(),
            last_line: None,
            problem: None,
            refuse_links,
            may_read: super::rights::account_may_read,
        }
    }

    /// The file to follow now: `path` resolved, the newest match for a pattern.
    fn target(&self) -> Result<PathBuf, String> {
        let expanded = expand(&self.pattern)?;
        let path = PathBuf::from(&expanded);
        let path = if path.is_absolute() {
            path
        } else {
            self.base_dir.join(path)
        };
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        if !name.contains(['*', '?']) {
            return match std::fs::metadata(&path) {
                Ok(m) if m.is_file() => Ok(path),
                Ok(_) => Err(format!("{} is not a file", path.display())),
                Err(_) => Err(format!("{} doesn't exist (yet)", path.display())),
            };
        }
        let dir = path.parent().unwrap_or(Path::new("."));
        let entries = std::fs::read_dir(dir)
            .map_err(|e| format!("cannot read the folder {}: {e}", dir.display()))?;
        entries
            .filter_map(Result::ok)
            .filter(|e| glob(&name, &e.file_name().to_string_lossy()))
            .filter_map(|e| {
                let meta = e.metadata().ok().filter(Metadata::is_file)?;
                Some((
                    meta.modified().unwrap_or(SystemTime::UNIX_EPOCH),
                    e.file_name(),
                    e.path(),
                ))
            })
            .max()
            .map(|(_, _, p)| p)
            .ok_or_else(|| format!("no file matches {}", path.display()))
    }

    /// At the first poll: the file to follow, as it is, so nothing written before
    /// the adapter started fires.
    fn remember_existing(&mut self) {
        let Ok(path) = self.target() else { return };
        if let Some((id, len)) = id_at(&path) {
            self.known = Some(Known { id, pos: len, path });
        }
    }

    /// Opens or switches to the file to follow.
    fn follow(&mut self, now: Instant) {
        let path = match self.target() {
            Ok(p) => p,
            Err(why) => {
                // A file being read stays open (it may be gone from the folder but
                // still be written); otherwise say why there is none.
                if self.tail.is_none() {
                    self.problem = Some(why);
                }
                return;
            }
        };
        let id = id_at(&path).map(|(id, _)| id);
        if let Some(t) = &self.tail {
            if t.path == path && Some(t.id) == id {
                return;
            }
            // The rest of the old file first.
            self.read(now);
            let replaced = self.tail.as_ref().is_some_and(|t| t.path == path);
            self.release();
            if replaced {
                self.known = None;
                self.core.diag.log(format!(
                    "{} was replaced; reading the new file from its start",
                    path.display()
                ));
            }
        }
        self.open(path);
    }

    fn open(&mut self, path: PathBuf) {
        let file = match crate::files::open_with(&path, self.refuse_links) {
            Ok(f) => f,
            Err(e) => {
                self.problem = Some(format!("cannot open {}: {e}", path.display()));
                return;
            }
        };
        // Asked of the open file, so it can't be swapped in between.
        if self.refuse_links {
            self.problem = match (self.may_read)(&file) {
                Ok(true) => None,
                Ok(false) => Some(format!(
                    "{} can only be read with administrator rights, which Candela doesn't use for data sources",
                    path.display()
                )),
                Err(e) => Some(format!("cannot tell who may read {}: {e}", path.display())),
            };
            if self.problem.is_some() {
                return;
            }
        }
        let (id, len) = match id_of(&file) {
            Ok(found) => found,
            Err(e) => {
                self.problem = Some(format!("cannot read {}: {e}", path.display()));
                return;
            }
        };
        let pos = match self.known.take() {
            Some(k) if k.path == path && k.id == id && k.pos <= len => k.pos,
            // A file that appeared since the adapter started: all of it is new.
            _ => 0,
        };
        self.core.diag.log(format!(
            "following {}{}",
            path.display(),
            if pos == 0 { " from its start" } else { "" }
        ));
        self.problem = None;
        self.tail = Some(Tail {
            path,
            file,
            id,
            pos,
            partial: Vec::new(),
            skipping: false,
        });
    }

    /// Closes the file, remembering where reading stopped.
    fn release(&mut self) {
        if let Some(t) = self.tail.take() {
            self.known = Some(Known {
                path: t.path,
                id: t.id,
                pos: t.pos,
            });
        }
    }

    /// Reads what was written since the last read and handles every whole line.
    fn read(&mut self, now: Instant) {
        let Some(t) = self.tail.as_mut() else { return };
        let len = match t.file.metadata() {
            Ok(m) => m.len(),
            Err(e) => {
                let msg = format!("cannot read {}: {e}", t.path.display());
                self.tail = None;
                self.problem = Some(msg);
                return;
            }
        };
        if len < t.pos {
            self.core.diag.log(format!(
                "{} started over; reading it from its start",
                t.path.display()
            ));
            t.pos = 0;
            t.partial.clear();
            t.skipping = false;
        }
        if len == t.pos {
            return;
        }
        let mut buf = Vec::new();
        let read = t.file.seek(SeekFrom::Start(t.pos)).and_then(|_| {
            (&t.file)
                .take((len - t.pos).min(MAX_READ))
                .read_to_end(&mut buf)
        });
        if let Err(e) = read {
            self.problem = Some(format!("cannot read {}: {e}", t.path.display()));
            return;
        }
        t.pos += buf.len() as u64;
        let mut lines = Vec::new();
        let mut too_long = false;
        let mut start = 0;
        for (i, b) in buf.iter().enumerate() {
            if *b != b'\n' {
                continue;
            }
            if t.skipping {
                t.skipping = false;
            } else if t.partial.len() + (i - start) > MAX_LINE_BYTES {
                too_long = true;
            } else {
                let mut line = std::mem::take(&mut t.partial);
                line.extend_from_slice(&buf[start..i]);
                lines.push(line);
            }
            t.partial.clear();
            start = i + 1;
        }
        let rest = &buf[start..];
        if !t.skipping {
            if t.partial.len() + rest.len() > MAX_LINE_BYTES {
                t.partial.clear();
                t.skipping = true;
                too_long = true;
            } else {
                t.partial.extend_from_slice(rest);
            }
        }
        if too_long {
            self.core.diag.log(format!(
                "skipped a line longer than {} KiB",
                MAX_LINE_BYTES >> 10
            ));
        }
        for line in lines {
            self.line(&line, now);
        }
    }

    /// One whole line: a JSON document, or `{"line": "<text>"}`.
    fn line(&mut self, bytes: &[u8], now: Instant) {
        let text = String::from_utf8_lossy(bytes);
        let text = text.trim_start_matches('\u{feff}').trim();
        if text.is_empty() {
            return;
        }
        let doc = match serde_json::from_str::<Value>(text) {
            Ok(doc @ (Value::Object(_) | Value::Array(_))) => doc,
            _ => {
                let mut m = Map::new();
                m.insert("line".into(), Value::String(text.to_string()));
                Value::Object(m)
            }
        };
        self.last_line = Some(now);
        self.core.document(&doc, now);
    }
}

impl GameSource for FileSource {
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
        let busy = self.last_line.is_some_and(|t| t.elapsed() < ACTIVE_FOR);
        if last.running && busy {
            ACTIVE_INTERVAL
        } else {
            IDLE_INTERVAL
        }
    }

    fn poll(&mut self) -> GameUpdate {
        let now = Instant::now();
        if !self.started {
            self.started = true;
            self.remember_existing();
        }
        if !self.core.process_ok() {
            // Let go of the file while the game doesn't run.
            self.release();
            let process = self.core.process().unwrap_or_default().to_string();
            self.core
                .diag
                .quiet_error(format!("waiting for {process} to run"));
            return self.core.update(false);
        }
        if self.tail.is_none() || now >= self.next_scan {
            self.next_scan = now + SCAN_INTERVAL;
            self.follow(now);
        }
        self.read(now);
        let running = match self.core.process() {
            Some(_) => self.tail.is_some(),
            None => self.core.fresh(now),
        };
        match (&self.tail, &self.problem) {
            (None, Some(why)) => self.core.diag.quiet_error(why.clone()),
            (Some(t), _) if !running => {
                let msg = format!(
                    "no new lines in {} within {} s",
                    t.path.display(),
                    self.core.stale.as_secs_f32()
                );
                self.core.diag.quiet_error(msg);
            }
            _ => self.core.diag.clear_error(),
        }
        self.core.update(running)
    }

    fn diagnostics(&self) -> SourceDiagnostics {
        self.core.diag.snapshot()
    }
}

/// `path` with `%NAME%` replaced by environment variables and a leading `~` by
/// the home folder. A `%` that doesn't start a variable name stays as it is.
fn expand(pattern: &str) -> Result<String, String> {
    let mut out = String::with_capacity(pattern.len());
    let mut rest = pattern;
    while let Some(i) = rest.find('%') {
        out.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        match after.find('%') {
            Some(j)
                if j > 0
                    && after[..j]
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || "_()".contains(c)) =>
            {
                let name = &after[..j];
                let value = std::env::var(name)
                    .map_err(|_| format!("the environment variable {name} is not set"))?;
                out.push_str(&value);
                rest = &after[j + 1..];
            }
            _ => {
                out.push('%');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    if out == "~" || out.starts_with("~/") || out.starts_with("~\\") {
        let var = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
        let home = std::env::var(var)
            .map_err(|_| format!("`~` needs the environment variable {var}, which is not set"))?;
        out = format!("{home}{}", &out[1..]);
    }
    Ok(out)
}

/// Whether `name` matches `pattern`, where `*` stands for any run of characters
/// and `?` for one; letters match whatever their case.
fn glob(pattern: &str, name: &str) -> bool {
    let p: Vec<char> = pattern.to_lowercase().chars().collect();
    let n: Vec<char> = name.to_lowercase().chars().collect();
    let (mut pi, mut ni) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while ni < n.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == n[ni]) {
            pi += 1;
            ni += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some((pi, ni));
            pi += 1;
        } else if let Some((sp, sn)) = star {
            pi = sp + 1;
            ni = sn + 1;
            star = Some((sp, sn + 1));
        } else {
            return false;
        }
    }
    p[pi..].iter().all(|&c| c == '*')
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::tests::core;
    use serde_json::json;
    use std::io::Write;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("candela-file-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_file_written_anew_under_the_same_name_is_another_file() {
        let dir = temp_dir("identity");
        let path = dir.join("game.log");
        std::fs::write(&path, "one\n").unwrap();
        let (first, len) = id_at(&path).unwrap();
        assert_eq!(len, 4);
        assert_eq!(id_of(&File::open(&path).unwrap()).unwrap().0, first, "the same file, however it is asked");
        // Kept open, so the new file can't take the old one's place on the disk.
        let _old = File::open(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        std::fs::write(&path, "two\n").unwrap();
        assert_ne!(id_at(&path).unwrap().0, first);
        assert!(id_at(&dir.join("none.log")).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn append(path: &Path, text: &str) {
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .unwrap();
        f.write_all(text.as_bytes()).unwrap();
    }

    fn source(path: &str, extra: Value) -> FileSource {
        let mut def = json!({ "path": path,
            "events": [ { "name": "kill", "path": "/event", "on": "match", "pattern": "^Bounty$" },
                        { "name": "error", "path": "/line", "on": "match", "pattern": "(?i)error" } ],
            "signals": [ { "name": "fuel", "path": "/FuelLevel" } ] });
        for (k, v) in extra.as_object().unwrap() {
            def[k] = v.clone();
        }
        FileSource::new(core("file", def), path, std::env::temp_dir(), false)
    }

    fn names(u: &GameUpdate) -> Vec<String> {
        u.events.iter().map(|e| e.name.clone()).collect()
    }

    #[cfg(unix)]
    #[test]
    fn with_links_refused_a_linked_file_is_not_read() {
        let dir = temp_dir("link");
        let secret = dir.join("secret.txt");
        append(&secret, "");
        let log = dir.join("game.log");
        std::os::unix::fs::symlink(&secret, &log).unwrap();
        let def = json!({ "path": log.to_str().unwrap(),
            "events": [ { "name": "error", "path": "/line", "on": "match", "pattern": "." } ] });
        let mut refused = FileSource::new(core("file", def.clone()), log.to_str().unwrap(), dir.clone(), true);
        let mut followed = FileSource::new(core("file", def), log.to_str().unwrap(), dir.clone(), false);
        refused.poll();
        followed.poll();
        append(&secret, "a line of another file\n");
        assert!(refused.poll().events.is_empty());
        let why = refused.diagnostics().last_error.unwrap_or_default();
        assert!(why.contains("link"), "{why}");
        assert_eq!(names(&followed.poll()), ["t.error"], "links are followed otherwise");
    }

    /// With administrator rights, a file the user's own programs can't read isn't
    /// read for an adapter either; without them nobody asks.
    #[test]
    fn with_the_rights_a_file_the_user_cannot_read_is_not_read() {
        let dir = temp_dir("rights");
        let log = dir.join("game.log");
        append(&log, "");
        let def = json!({ "path": log.to_str().unwrap(),
            "events": [ { "name": "error", "path": "/line", "on": "match", "pattern": "." } ] });
        let make = |elevated: bool, may_read: fn(&File) -> std::io::Result<bool>| {
            let mut s = FileSource::new(core("file", def.clone()), log.to_str().unwrap(), dir.clone(), elevated);
            s.may_read = may_read;
            s.poll();
            s
        };
        let mut denied = make(true, |_| Ok(false));
        let mut unsure = make(true, |_| Err(std::io::Error::other("no token")));
        let mut allowed = make(true, |_| Ok(true));
        let mut ordinary = make(false, |_| Ok(false));
        append(&log, "a line\n");
        for (s, why) in [(&mut denied, "only be read with administrator rights"), (&mut unsure, "no token")] {
            assert!(s.poll().events.is_empty());
            let said = s.diagnostics();
            assert!(said.last_error.as_deref().unwrap_or_default().contains(why), "{said:?}");
            assert!(!said.log.iter().any(|l| l.contains("following")), "{said:?}");
        }
        assert_eq!(names(&allowed.poll()), ["t.error"]);
        assert_eq!(names(&ordinary.poll()), ["t.error"]);
        // The real answer for a file of the user's own.
        assert!(super::super::rights::account_may_read(&File::open(&log).unwrap()).unwrap());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn follows_appends_but_not_what_was_there_before() {
        let dir = temp_dir("append");
        let log = dir.join("game.log");
        append(&log, "{\"event\": \"Bounty\"}\nerror: old\n");
        let mut s = source(log.to_str().unwrap(), json!({}));
        let u = s.poll();
        assert!(u.events.is_empty(), "old lines never fire: {u:?}");
        assert!(!u.status.running, "no line yet");
        append(
            &log,
            "{\"event\": \"Bounty\"}\n{\"event\": \"Bounty\", \"FuelLevel\": 12.5}\nERROR: new\n",
        );
        let u = s.poll();
        assert_eq!(
            names(&u),
            ["t.kill", "t.kill", "t.error"],
            "every matching line fires"
        );
        assert_eq!(u.events[2].text.as_deref(), Some("ERROR: new"));
        assert!(u.status.running);
        assert_eq!(u.signals, [("t.fuel".to_string(), 12.5)]);
        // A line written in two parts fires once it is whole.
        append(&log, "{\"event\": ");
        assert!(s.poll().events.is_empty());
        append(&log, "\"Bounty\"}\r\n");
        assert_eq!(names(&s.poll()), ["t.kill"]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_file_that_starts_over_is_read_from_its_start() {
        let dir = temp_dir("truncate");
        let log = dir.join("game.log");
        append(&log, "error: one\nerror: two\n");
        let mut s = source(log.to_str().unwrap(), json!({}));
        s.poll();
        std::fs::write(&log, "error: three\n").unwrap();
        let u = s.poll();
        assert_eq!(names(&u), ["t.error"]);
        assert_eq!(u.events[0].text.as_deref(), Some("error: three"));
        assert!(
            s.diagnostics()
                .log
                .iter()
                .any(|l| l.contains("started over"))
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_newest_matching_file_is_followed() {
        let dir = temp_dir("rotate");
        append(
            &dir.join("Journal.2026-12-07T190000.01.log"),
            "{\"event\": \"Bounty\"}\n",
        );
        std::thread::sleep(Duration::from_millis(20));
        append(
            &dir.join("Journal.2026-12-08T190000.01.log"),
            "{\"event\": \"Bounty\"}\n",
        );
        append(&dir.join("notes.txt"), "error: not a journal\n");
        let pattern = dir.join("Journal.*.log");
        let mut s = source(pattern.to_str().unwrap(), json!({}));
        assert!(s.poll().events.is_empty());
        assert!(
            s.diagnostics().log.iter().any(|l| l.contains("2026-12-08")),
            "{:?}",
            s.diagnostics()
        );
        // A new session starts a new journal: read from its first line.
        std::thread::sleep(Duration::from_millis(20));
        append(
            &dir.join("Journal.2026-12-09T190000.01.log"),
            "{\"event\": \"Bounty\"}\n",
        );
        s.next_scan = Instant::now();
        assert_eq!(names(&s.poll()), ["t.kill"]);
        // Lines the old journal got just before the switch were read too.
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_replaced_file_is_read_from_its_start() {
        let dir = temp_dir("replace");
        let log = dir.join("game.log");
        append(&log, "error: one\nerror: two\nerror: three\n");
        let mut s = source(log.to_str().unwrap(), json!({}));
        s.poll();
        // Rotated: the old file renamed away, a new one (longer than the old
        // position) written in its place.
        std::fs::rename(&log, dir.join("game.log.1")).unwrap();
        append(
            &log,
            "error: four, a line longer than everything before it together\n",
        );
        s.next_scan = Instant::now();
        let u = s.poll();
        assert_eq!(names(&u), ["t.error"]);
        assert!(
            u.events[0]
                .text
                .as_deref()
                .unwrap()
                .starts_with("error: four")
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_file_that_appears_later_is_read_whole() {
        let dir = temp_dir("later");
        let log = dir.join("game.log");
        let mut s = source(log.to_str().unwrap(), json!({}));
        let u = s.poll();
        assert!(!u.status.running);
        assert!(
            s.diagnostics()
                .last_error
                .unwrap()
                .contains("doesn't exist")
        );
        append(&log, "error: first\n");
        s.next_scan = Instant::now();
        assert_eq!(names(&s.poll()), ["t.error"]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_process_filter_lets_go_of_the_file() {
        let dir = temp_dir("process");
        let log = dir.join("game.log");
        append(&log, "error: old\n");
        let mut s = source(
            log.to_str().unwrap(),
            json!({ "process": "surely-not-running-candela-test" }),
        );
        let u = s.poll();
        assert!(!u.status.running && s.tail.is_none());
        assert!(s.diagnostics().last_error.unwrap().contains("waiting for"));
        // What was there when the adapter started is remembered as already read.
        assert_eq!(s.known.as_ref().map(|k| k.pos), Some(11));
    }

    #[test]
    fn overlong_lines_are_skipped() {
        let dir = temp_dir("long");
        let log = dir.join("game.log");
        append(&log, "");
        let mut s = source(log.to_str().unwrap(), json!({}));
        s.poll();
        append(
            &log,
            &format!("{}\nerror: after\n", "x".repeat(MAX_LINE_BYTES + 10)),
        );
        let mut events = Vec::new();
        for _ in 0..4 {
            events.extend(names(&s.poll()));
        }
        assert_eq!(events, ["t.error"]);
        assert!(
            s.diagnostics()
                .log
                .iter()
                .any(|l| l.contains("longer than"))
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn paths_expand_variables_and_home() {
        // SAFETY (set_var): only this test reads or writes this variable.
        unsafe { std::env::set_var("CANDELA_TEST_GAME_DIR", "/games/elite") };
        assert_eq!(
            expand("%CANDELA_TEST_GAME_DIR%/Journal.*.log").unwrap(),
            "/games/elite/Journal.*.log"
        );
        assert_eq!(expand("100% sure/%x").unwrap(), "100% sure/%x");
        assert!(
            expand("%CANDELA_SURELY_UNSET_VAR%/x")
                .unwrap_err()
                .contains("CANDELA_SURELY_UNSET_VAR")
        );
        let home = std::env::var(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).unwrap();
        assert_eq!(expand("~/x.log").unwrap(), format!("{home}/x.log"));
        assert_eq!(expand("a~b").unwrap(), "a~b");
    }

    #[test]
    fn file_name_patterns() {
        assert!(glob("Journal.*.log", "Journal.2026-12-07T192000.01.log"));
        assert!(glob("journal.*.LOG", "Journal.x.log"));
        assert!(glob("game?.log", "game1.log"));
        assert!(!glob("game?.log", "game12.log"));
        assert!(!glob("Journal.*.log", "Journal.2026.txt"));
        assert!(glob("*", "anything"));
        assert!(glob("*.log*", "a.log.1"));
        assert!(!glob("a*b", "acd"));
    }
}
