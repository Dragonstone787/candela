//! `file` adapters: follow a text file a game writes, line by line, such as Elite
//! Dangerous's journal.
//!
//! - `path` may use environment variables (`%USERPROFILE%`), `~` for the home
//!   folder, and `*` or `?` in the file name: then the newest matching file is
//!   followed, and a newer one that appears is switched to (Elite starts a new
//!   journal for every game session). A relative path is relative to the adapters
//!   folder. `%GAME%` is the folder of the adapter's `steam_app`, `%DOCUMENTS%` the
//!   user's Documents folder wherever Windows keeps it.
//! - `path` may also list several files, for a game that writes elsewhere when it's
//!   from another shop: the newest one there is followed.
//! - Lines written before the adapter started are skipped, so old events never
//!   fire. A file that appears later, or one that starts over (truncated, or
//!   replaced by a new file of the same name), is read from its start.
//! - Each line that is JSON goes through the rules as a document; any other line
//!   becomes `{"line": "<text>"}`, for `match` rules on `/line`. Lines are records
//!   (see `rules.rs`): every matching line fires.
//! - `patterns` take such a line apart: the first regular expression that fits gives
//!   the document its name (`/pattern`) and its groups. Groups listed in `keep` stay
//!   in the documents of later lines too, such as the player's own name, which a
//!   combat log says once. For these alone the lines written before are looked at.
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
use crate::def::LineRules;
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
/// How much of the start and of the end of the lines written before is looked at for
/// the values to keep.
const LOOK_BACK: u64 = 1 << 20;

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

/// Which files an adapter may follow.
pub(crate) struct Files {
    /// `path` as written in the adapter file, or the paths of its list.
    pub paths: Vec<String>,
    /// The adapters folder, the base of a relative path.
    pub base: PathBuf,
    /// The game on Steam, for `%GAME%`.
    pub steam_app: Option<u32>,
    pub steam_roots: fn() -> Vec<PathBuf>,
}

impl Files {
    /// The file to follow now: the newest of those that exist, else why the first
    /// one isn't there.
    fn newest(&self) -> Result<PathBuf, String> {
        let mut why = None;
        let mut found: Option<(SystemTime, PathBuf)> = None;
        for path in &self.paths {
            match self.newest_match(path) {
                Ok(file) if found.as_ref().is_none_or(|f| file.0 > f.0) => found = Some(file),
                Ok(_) => {}
                Err(e) => why = why.or(Some(e)),
            }
        }
        found.map(|(_, path)| path).ok_or_else(|| why.unwrap_or_default())
    }

    /// The newest file `path` stands for, and when it was written last.
    fn newest_match(&self, path: &str) -> Result<(SystemTime, PathBuf), String> {
        let path = PathBuf::from(expand(path, |name| self.folder(name))?);
        let path = if path.is_absolute() { path } else { self.base.join(path) };
        let written = |m: &Metadata| m.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if !name.contains(['*', '?']) {
            return match std::fs::metadata(&path) {
                Ok(m) if m.is_file() => Ok((written(&m), path)),
                Ok(_) => Err(format!("{} is not a file", path.display())),
                Err(_) => Err(format!("{} doesn't exist (yet)", path.display())),
            };
        }
        let dir = path.parent().unwrap_or(Path::new("."));
        let entries =
            std::fs::read_dir(dir).map_err(|e| format!("cannot read the folder {}: {e}", dir.display()))?;
        entries
            .filter_map(Result::ok)
            .filter(|e| glob(&name, &e.file_name().to_string_lossy()))
            .filter_map(|e| {
                let meta = e.metadata().ok().filter(Metadata::is_file)?;
                Some((written(&meta), e.path()))
            })
            .max()
            .ok_or_else(|| format!("no file matches {}", path.display()))
    }

    /// The folders Candela finds itself: `None` for any other name.
    fn folder(&self, name: &str) -> Option<Result<PathBuf, String>> {
        let game = || {
            let app = self.steam_app.ok_or("%GAME% needs `steam_app`, the game's number on Steam")?;
            crate::installed::steam_app_folder(app, &(self.steam_roots)())
                .ok_or_else(|| format!("Steam app {app} isn't installed on this PC"))
        };
        match name {
            "GAME" => Some(game()),
            "DOCUMENTS" => Some(self.documents(game().ok())),
            _ => None,
        }
    }

    /// The user's Documents folder, where Windows keeps it now (OneDrive or another
    /// drive, often).
    #[cfg(windows)]
    fn documents(&self, _game: Option<PathBuf>) -> Result<PathBuf, String> {
        use std::os::windows::ffi::OsStringExt;
        use windows_sys::Win32::System::Com::CoTaskMemFree;
        use windows_sys::Win32::UI::Shell::{FOLDERID_Documents, SHGetKnownFolderPath};
        // SAFETY: Windows allocates the path, a string that ends with NUL; it is copied
        // and freed once, also after a failure, as the function's description asks.
        unsafe {
            let mut raw = std::ptr::null_mut();
            let result = SHGetKnownFolderPath(&FOLDERID_Documents, 0, std::ptr::null_mut(), &mut raw);
            let path = (result == 0 && !raw.is_null()).then(|| {
                let len = (0..).take_while(|i| *raw.add(*i) != 0).count();
                PathBuf::from(std::ffi::OsString::from_wide(std::slice::from_raw_parts(raw, len)))
            });
            CoTaskMemFree(raw.cast());
            path.ok_or_else(|| "Windows doesn't say where the Documents folder is".to_string())
        }
    }

    /// The Documents folder of the game's own Windows folders when Steam runs it with
    /// Proton, else the user's.
    #[cfg(not(windows))]
    fn documents(&self, game: Option<PathBuf>) -> Result<PathBuf, String> {
        let proton = game.zip(self.steam_app).and_then(|(game, app)| {
            // steamapps/common/<game>
            let user = game.parent()?.parent()?.join(format!("compatdata/{app}/pfx/drive_c/users/steamuser"));
            ["Documents", "My Documents"].iter().map(|n| user.join(n)).find(|d| d.is_dir())
        });
        match proton {
            Some(dir) => Ok(dir),
            None => home().map(|h| Path::new(&h).join("Documents")),
        }
    }
}

/// Follows a log file.
pub(crate) struct FileSource {
    core: AdapterCore,
    files: Files,
    lines: LineRules,
    /// The last value of each group in `lines.keep`.
    kept: Map<String, Value>,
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
    pub(crate) fn new(core: AdapterCore, files: Files, lines: LineRules, refuse_links: bool) -> Self {
        Self {
            core,
            files,
            lines,
            kept: Map::new(),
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

    /// At the first poll: the file to follow, as it is, so nothing written before
    /// the adapter started fires.
    fn remember_existing(&mut self) {
        let Ok(path) = self.files.newest() else { return };
        if let Some((id, len)) = id_at(&path) {
            self.known = Some(Known { id, pos: len, path });
        }
    }

    /// Opens or switches to the file to follow.
    fn follow(&mut self, now: Instant) {
        let path = match self.files.newest() {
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
        if pos == 0 {
            // Another file: another session, perhaps another character.
            self.kept.clear();
        } else if self.kept.is_empty() && !self.lines.keep.is_empty() {
            self.look_back(&file, pos);
        }
        self.tail = Some(Tail {
            path,
            file,
            id,
            pos,
            partial: Vec::new(),
            skipping: false,
        });
    }

    /// Finds the values to keep in the lines written before `end`: near the start,
    /// where a session begins, and in the latest ones. Nothing fires.
    fn look_back(&mut self, file: &File, end: u64) {
        let last = end.saturating_sub(LOOK_BACK);
        let first = last.min(LOOK_BACK);
        for (from, to) in [(0, first), (last, end)] {
            let mut buf = Vec::new();
            let mut reader = file;
            let read = reader.seek(SeekFrom::Start(from)).and_then(|_| reader.take(to - from).read_to_end(&mut buf));
            if read.is_err() {
                return;
            }
            // A piece may begin and end inside a line, which then fits no pattern or
            // one it shouldn't: only whole lines count.
            let whole = if from == 0 { 0 } else { buf.iter().position(|b| *b == b'\n').map_or(buf.len(), |i| i + 1) };
            for line in buf[whole..].split_inclusive(|b| *b == b'\n').filter(|l| l.ends_with(b"\n") && l.len() <= MAX_LINE_BYTES) {
                if let Some(text) = line_text(line).as_deref() {
                    self.document(text);
                }
            }
        }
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

    /// One whole line.
    fn line(&mut self, bytes: &[u8], now: Instant) {
        let Some(text) = line_text(bytes) else { return };
        let doc = self.document(&text);
        self.last_line = Some(now);
        self.core.document(&doc, now);
    }

    /// A line's document: its JSON, or `{"line": "<text>"}` with what the first
    /// fitting pattern finds in it and the values kept from earlier lines.
    fn document(&mut self, text: &str) -> Value {
        if let Ok(doc @ (Value::Object(_) | Value::Array(_))) = serde_json::from_str::<Value>(text) {
            return doc;
        }
        let mut doc = self.kept.clone();
        doc.insert("line".into(), Value::from(text));
        let Some((name, re, found)) = self.lines.patterns.iter().find_map(|(name, re)| Some((name, re, re.captures(text)?)))
        else {
            return Value::Object(doc);
        };
        doc.insert("pattern".into(), Value::from(name.as_str()));
        for group in re.capture_names().flatten() {
            let Some(value) = found.name(group) else { continue };
            let value = Value::from(value.as_str());
            if self.lines.keep.iter().any(|k| k == group) {
                self.kept.insert(group.to_string(), value.clone());
            }
            doc.insert(group.to_string(), value);
        }
        Value::Object(doc)
    }
}

/// A line without its end, a byte order mark and the space around it; `None` when
/// nothing is left.
fn line_text(bytes: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(bytes);
    let text = text.trim_start_matches('\u{feff}').trim();
    (!text.is_empty()).then(|| text.to_string())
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

/// `path` with `%NAME%` replaced by a folder Candela finds (`folder`) or an
/// environment variable, and a leading `~` by the home folder. A `%` that doesn't
/// start a name stays as it is.
fn expand(pattern: &str, folder: impl Fn(&str) -> Option<Result<PathBuf, String>>) -> Result<String, String> {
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
                let value = match folder(name) {
                    Some(found) => found?.to_string_lossy().into_owned(),
                    None => std::env::var(name).map_err(|_| format!("the environment variable {name} is not set"))?,
                };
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
        out = format!("{}{}", home()?, &out[1..]);
    }
    Ok(out)
}

/// The home folder.
fn home() -> Result<String, String> {
    let var = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    std::env::var(var).map_err(|_| format!("the home folder needs the environment variable {var}, which is not set"))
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
        FileSource::new(core("file", def), files(path, std::env::temp_dir()), LineRules::default(), false)
    }

    fn files(path: &str, base: PathBuf) -> Files {
        Files { paths: vec![path.to_string()], base, steam_app: None, steam_roots: Vec::new }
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
        let mut refused = FileSource::new(core("file", def.clone()), files(log.to_str().unwrap(), dir.clone()), LineRules::default(), true);
        let mut followed = FileSource::new(core("file", def), files(log.to_str().unwrap(), dir.clone()), LineRules::default(), false);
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
            let mut s = FileSource::new(core("file", def.clone()), files(log.to_str().unwrap(), dir.clone()), LineRules::default(), elevated);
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
        let expand = |p: &str| super::expand(p, |_| None);
        // SAFETY (set_var): only this test reads or writes this variable.
        unsafe { std::env::set_var("CANDELA_TEST_GAME_DIR", "/games/elite") };
        assert_eq!(expand("%CANDELA_TEST_GAME_DIR%/Journal.*.log").unwrap(), "/games/elite/Journal.*.log");
        assert_eq!(expand("100% sure/%x").unwrap(), "100% sure/%x");
        assert!(expand("%CANDELA_SURELY_UNSET_VAR%/x").unwrap_err().contains("CANDELA_SURELY_UNSET_VAR"));
        let home = std::env::var(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).unwrap();
        assert_eq!(expand("~/x.log").unwrap(), format!("{home}/x.log"));
        assert_eq!(expand("a~b").unwrap(), "a~b");
        let found = |name: &str| (name == "GAME").then(|| Ok(PathBuf::from("/games/path")));
        assert_eq!(super::expand("%GAME%/logs/Client.txt", found).unwrap(), "/games/path/logs/Client.txt");
    }

    /// A game's folder is where Steam has it, and the newest of several files counts.
    #[test]
    fn the_newest_of_several_files_is_followed() {
        thread_local!(static STEAM: std::cell::RefCell<PathBuf> = std::cell::RefCell::default());
        let dir = temp_dir("several");
        STEAM.set(dir.join("steam"));
        let game = dir.join("steam/steamapps/common/Path of Exile");
        std::fs::create_dir_all(game.join("logs")).unwrap();
        std::fs::write(dir.join("steam/steamapps/appmanifest_238960.acf"), "\"AppState\"\n{\n\t\"installdir\"\t\t\"Path of Exile\"\n}\n").unwrap();
        let other = dir.join("shop").join("Client.txt");
        std::fs::create_dir_all(other.parent().unwrap()).unwrap();
        let files = Files {
            paths: vec!["%GAME%/logs/Client.txt".into(), other.to_str().unwrap().into()],
            base: dir.clone(),
            steam_app: Some(238960),
            steam_roots: || vec![STEAM.with_borrow(Clone::clone)],
        };
        assert!(files.newest().unwrap_err().contains("doesn't exist"));
        append(&game.join("logs/Client.txt"), "a\n");
        assert_eq!(files.newest().unwrap(), game.join("logs/Client.txt"));
        std::thread::sleep(Duration::from_millis(20));
        append(&other, "b\n");
        assert_eq!(files.newest().unwrap(), other);
        let missing = Files { paths: vec!["%GAME%/x.txt".into()], steam_app: Some(1), ..files };
        assert!(missing.newest().unwrap_err().contains("Steam app 1 isn't installed"));
        let none = Files { steam_app: None, ..missing };
        assert!(none.newest().unwrap_err().contains("needs `steam_app`"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_documents_folder_is_found() {
        let files = files("%DOCUMENTS%/EVE/logs/Gamelogs/*.txt", PathBuf::new());
        let folder = files.folder("DOCUMENTS").unwrap().unwrap();
        assert!(folder.is_absolute(), "{}", folder.display());
        #[cfg(not(windows))]
        {
            // A game Proton runs keeps them in Windows folders of its own.
            let dir = temp_dir("proton");
            let own = dir.join("steamapps/compatdata/8500/pfx/drive_c/users/steamuser/Documents");
            std::fs::create_dir_all(&own).unwrap();
            let files = Files { steam_app: Some(8500), ..files };
            assert_eq!(files.documents(Some(dir.join("steamapps/common/EVE Online"))).unwrap(), own);
            assert_eq!(files.documents(None).unwrap(), folder);
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    /// A combat log: who the player is is said once, long before the hits.
    #[test]
    fn patterns_take_lines_apart_and_keep_who_the_player_is() {
        let dir = temp_dir("patterns");
        let log = dir.join("combat.txt");
        let def = json!({ "id": "t", "type": "file", "path": log.to_str().unwrap(),
            "patterns": [ { "name": "zone", "pattern": "^(?<me>\\w+) enters (?<zone>.+)$" },
                          { "name": "hit", "pattern": "^(?<from>\\w+) hits (?<to>\\w+) for (?<damage>\\d+)$" } ],
            "keep": ["me"],
            "signals": [ { "name": "last", "path": "/damage" } ],
            "events": [ { "name": "taken", "path": "/pattern", "on": "match", "pattern": "^hit$", "value": "/damage",
                          "when": { "path": "/to", "equals_path": "/me" } },
                        { "name": "dealt", "path": "/pattern", "on": "match", "pattern": "^hit$", "value": "/damage",
                          "when": { "path": "/from", "equals_path": "/me" } } ] });
        let make = || {
            let parsed = crate::def::parse(&def, None).unwrap();
            let crate::def::Transport::File { lines, .. } = parsed.transport else { panic!() };
            let mut def = def.clone();
            for key in ["id", "type"] {
                def.as_object_mut().unwrap().remove(key);
            }
            FileSource::new(core("file", def), files(log.to_str().unwrap(), dir.clone()), lines, false)
        };
        // The name is behind more than is looked at from the end, near the start.
        append(&log, "Nova enters Tython\nNova hits Rat for 1\n");
        append(&log, &"Rat hits Cat for 1\n".repeat(LOOK_BACK as usize / 19 * 3));
        let mut s = make();
        assert!(s.poll().events.is_empty(), "nothing of before fires");
        append(&log, "Rat hits Nova for 35\nNova hits Rat for 120\nRat hits Cat for 7\nno pattern\n");
        let u = s.poll();
        assert_eq!(names(&u), ["t.taken", "t.dealt"]);
        assert_eq!(u.events.iter().map(|e| e.value).collect::<Vec<_>>(), [Some(35.0), Some(120.0)]);
        // Later lines without a number leave the last one.
        assert_eq!(u.signals, [("t.last".to_string(), 7.0)]);
        // Another character in the same log.
        append(&log, "Luna enters Tython\nRat hits Nova for 1\nRat hits Luna for 2\n");
        assert_eq!(s.poll().events.iter().map(|e| e.value).collect::<Vec<_>>(), [Some(2.0)]);
        // A new log knows nobody until it says so.
        std::fs::write(&log, "").unwrap();
        s.poll();
        s.release();
        s.known = None;
        s.next_scan = Instant::now();
        append(&log, "Rat hits Luna for 2\n");
        assert!(s.poll().events.is_empty());
        let _ = std::fs::remove_dir_all(dir);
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
