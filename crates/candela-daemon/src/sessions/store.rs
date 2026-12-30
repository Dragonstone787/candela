//! The records' two files in the history's folder:
//!
//! - `sessions.jsonl`: each finished record as a line of JSON with the version of its
//!   form (`"v":1`), the oldest first. Every change writes the whole file anew, beside
//!   the old one and then in its place, so a crash leaves one or the other: a line cut
//!   short can only come from outside. Such a line is left out; one of a newer version
//!   of Candela is kept as it is, not shown, for when that version is back.
//! - `sessions-open.json`: what runs now, so it goes on when Candela is started again.
//!
//! A file that can't be read is never written over: the records of this run stay in
//! memory, and the page says why.

use super::track::Tracker;
use super::{DAYS, MOST, Session};
use candela_games::files;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io;
use std::path::{Path, PathBuf};

const FILE: &str = "sessions.jsonl";
const OPEN_FILE: &str = "sessions-open.json";
/// The version of a line's form.
const VERSION: u64 = 1;
/// Largest files read: a thousand records are about half a megabyte.
const MAX_FILE: u64 = 16 << 20;
/// Longest line kept, bytes.
const MAX_LINE: usize = 64 << 10;

/// A line of the file.
#[derive(Clone, Debug, PartialEq)]
enum Line {
    Known(Box<Session>),
    /// Of a newer version, as it is, and when it ended (0 when it doesn't say).
    Newer(String, i64),
}

#[derive(Serialize, Deserialize)]
struct Written<S> {
    v: u64,
    #[serde(flatten)]
    session: S,
}

fn parse(line: &str) -> Option<Line> {
    let value: Value = serde_json::from_str(line).ok()?;
    if value["v"].as_u64()? > VERSION {
        return Some(Line::Newer(line.to_string(), value["end"].as_i64().unwrap_or(0)));
    }
    let session: Session = serde_json::from_value(value).ok()?;
    let fine = !session.id.is_empty() && session.begin <= session.end;
    fine.then(|| Line::Known(Box::new(session)))
}

/// The finished records and their file.
#[derive(Default)]
pub struct Store {
    dir: PathBuf,
    lines: Vec<Line>,
    /// The file is there and can't be read, or couldn't be written.
    error: Option<String>,
    unreadable: bool,
}

impl Store {
    /// Reads both files of `dir`; what is too old is left out.
    pub fn open(dir: &Path, now: i64) -> (Self, Tracker) {
        let mut store = Self { dir: dir.to_path_buf(), ..Self::default() };
        match read(&dir.join(FILE)) {
            Ok(None) => {}
            Ok(Some(text)) => {
                let all = text.lines().filter(|l| !l.trim().is_empty());
                let (mut broken, mut lines) = (0, Vec::new());
                for line in all {
                    match Some(line).filter(|l| l.len() <= MAX_LINE).and_then(parse) {
                        Some(l) => lines.push(l),
                        None => broken += 1,
                    }
                }
                if broken > 0 {
                    tracing::warn!("sessions: {broken} lines of {FILE} can't be read; left out");
                }
                store.lines = lines;
                store.trim(now);
            }
            Err(e) => {
                tracing::warn!("sessions: cannot read {FILE}: {e}");
                store.error = Some(format!("the file with the records can't be read: {e}"));
                store.unreadable = true;
            }
        }
        let mut open = match read(&dir.join(OPEN_FILE)) {
            Ok(None) => Tracker::default(),
            Ok(Some(text)) => Tracker::from_file(&text).unwrap_or_else(|e| {
                tracing::warn!("sessions: {OPEN_FILE} can't be read, starting afresh: {e}");
                Tracker::default()
            }),
            Err(e) => {
                tracing::warn!("sessions: cannot read {OPEN_FILE}: {e}");
                Tracker::default()
            }
        };
        open.without(|id| store.get(id).is_some());
        (store, open)
    }

    /// The records, the newest first.
    pub fn newest_first(&self) -> Vec<&Session> {
        let mut all: Vec<&Session> = self.known().collect();
        all.sort_by_key(|s| std::cmp::Reverse((s.begin, s.end)));
        all
    }

    fn known(&self) -> impl Iterator<Item = &Session> {
        self.lines.iter().filter_map(|l| match l {
            Line::Known(s) => Some(&**s),
            Line::Newer(..) => None,
        })
    }

    pub fn get(&self, id: &str) -> Option<&Session> {
        self.known().find(|s| s.id == id)
    }

    /// Why the records aren't kept, if they aren't.
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// Keeps finished records; the oldest go when there are too many or they are too old.
    pub fn add(&mut self, done: Vec<Session>, now: i64) {
        if done.is_empty() {
            return;
        }
        for mut s in done {
            // The clock set back could give a number twice.
            while self.get(&s.id).is_some() {
                s.id.push('b');
            }
            self.lines.push(Line::Known(Box::new(s)));
        }
        self.trim(now);
        self.write();
    }

    /// Deletes one record; whether it was there.
    pub fn delete(&mut self, id: &str) -> bool {
        let before = self.lines.len();
        self.lines.retain(|l| !matches!(l, Line::Known(s) if s.id == id));
        let found = self.lines.len() < before;
        if found {
            self.write();
        }
        found
    }

    /// Deletes every record, those of a newer version too, and with them a file that
    /// can't be read. Returns how many were known.
    pub fn delete_all(&mut self) -> usize {
        let n = self.known().count();
        self.lines.clear();
        self.unreadable = false;
        self.error = None;
        self.write();
        n
    }

    fn trim(&mut self, now: i64) {
        let oldest = now - DAYS * 86_400_000;
        let end = |l: &Line| match l {
            Line::Known(s) => s.end,
            Line::Newer(_, end) => *end,
        };
        self.lines.retain(|l| end(l) >= oldest || matches!(l, Line::Newer(_, 0)));
        self.lines.sort_by_key(end);
        let extra = self.lines.len().saturating_sub(MOST);
        self.lines.drain(..extra);
    }

    fn write(&mut self) {
        if self.unreadable {
            return;
        }
        let mut text = String::new();
        for l in &self.lines {
            match l {
                Line::Known(s) => match serde_json::to_string(&Written { v: VERSION, session: s }) {
                    Ok(line) => text.push_str(&line),
                    Err(_) => continue,
                },
                Line::Newer(line, _) => text.push_str(line),
            }
            text.push('\n');
        }
        match files::write(&self.dir.join(FILE), text.as_bytes()) {
            Ok(()) => self.error = None,
            Err(e) => {
                tracing::warn!("sessions: cannot write {FILE}: {e}");
                self.error = Some(format!("the records can't be written: {e}"));
            }
        }
    }

    /// Writes what runs now (`Tracker::to_file`); the file goes when nothing does.
    pub fn write_open(&self, open: &str) {
        let path = self.dir.join(OPEN_FILE);
        let done = if open == "[]" {
            files::remove(&path).or_else(|e| if e.kind() == io::ErrorKind::NotFound { Ok(()) } else { Err(e) })
        } else {
            files::write(&path, open.as_bytes())
        };
        if let Err(e) = done {
            // Every minute while something runs: not worth more than a line for who looks.
            tracing::debug!("sessions: cannot write {OPEN_FILE}: {e}");
        }
    }
}

/// A text file; `None` when it isn't there.
fn read(path: &Path) -> io::Result<Option<String>> {
    match files::read_text(path, MAX_FILE) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}
