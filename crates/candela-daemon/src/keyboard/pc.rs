//! What the keyboard layouts need of the PC, as two traits: [`System`], what the jobs
//! with administrator rights read and write, and [`Pc`], what the service does as the
//! user. `win.rs` is Windows; `demo.rs` is a made-up PC for the demo and the tests, so
//! the rules over these traits run everywhere.

use super::jobs::{Code, Job, Trouble};
use super::recipe::{Klid, Recipe};
use std::thread::JoinHandle;
use std::time::Duration;

/// Windows' two system folders: its 64-bit programs' (`System32`) and its 32-bit ones'
/// (`SysWOW64`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Folder {
    System,
    Wow,
}

/// A layout in Windows' list of all there are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub id: Klid,
    /// Its file in the system folders.
    pub file: String,
    pub name: String,
    /// The number Windows tells the layouts of a language apart by (`Layout Id`); a
    /// language's first has none.
    pub number: Option<u16>,
}

/// Candela's note of a layout it made, which is how it knows one for its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Made {
    pub id: Klid,
    pub file: String,
    /// `None`: another version of Candela wrote it in a way this one can't read.
    pub recipe: Option<Recipe>,
}

/// A language of the user's, with the keyboard layouts it has in their list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Language {
    /// `en-US`.
    pub tag: String,
    /// Windows' number for it (`0x0409`).
    pub number: u16,
    pub layouts: Vec<Klid>,
    /// It has a way of writing that isn't a layout too (Pinyin), so it can be written
    /// without one.
    pub others: bool,
}

/// A layout in the user's list: the number of the language it is under, and the layout.
pub type Listed = (u16, Klid);

/// The PC's part of a keyboard layout. Writing needs administrator rights.
pub trait System {
    fn entries(&self) -> Result<Vec<Entry>, String>;
    fn add_entry(&self, entry: &Entry) -> Result<(), String>;
    fn remove_entry(&self, id: Klid) -> Result<(), String>;
    fn made(&self) -> Result<Vec<Made>, String>;
    fn add_made(&self, made: &Made) -> Result<(), String>;
    fn remove_made(&self, id: Klid) -> Result<(), String>;
    fn read(&self, folder: Folder, file: &str) -> Result<Vec<u8>, String>;
    fn exists(&self, folder: Folder, file: &str) -> bool;
    fn write(&self, folder: Folder, file: &str, bytes: &[u8]) -> Result<(), String>;
    /// Deletes a file (missing already: fine). One in use goes when Windows restarts.
    fn delete(&self, folder: Folder, file: &str) -> Result<(), String>;
    /// Whether an account that is signed in has the layout in its list.
    fn listed(&self, id: Klid) -> bool;
    fn pause(&self, time: Duration);
}

/// The user's part: their languages and what is in their list.
pub trait Pc: System + Send + Sync {
    fn languages(&self) -> Result<Vec<Language>, String>;
    /// Puts a layout into the user's list, under a language of theirs. It works at once.
    fn switch_on(&self, language: u16, id: Klid) -> Result<(), String>;
    /// Takes it out again, and out of the session.
    fn switch_off(&self, language: u16, id: Klid) -> Result<(), String>;
    /// If the user types with one of `before` right now, they go on with `next`.
    fn go_on_with(&self, before: &[Listed], next: Listed);
    /// The key Windows has at a place in a layout that is on; `None`: it isn't loaded.
    fn key_at(&self, language: u16, id: Klid, scan: u8) -> Option<u8>;
    /// Starts a job with administrator rights. Returns once it runs, after Windows has
    /// asked.
    fn start(&self, job: Job) -> Result<Box<dyn Running>, NotStarted>;
}

/// A job under way.
pub trait Running: Send {
    /// How it ended, once it has.
    fn ended(&mut self) -> Option<Code>;
    /// Waits for its end.
    fn wait(self: Box<Self>) -> Code;
}

/// Why a job didn't start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotStarted {
    /// The user said no to Windows' prompt.
    Declined,
    #[cfg_attr(not(windows), allow(dead_code))]
    Failed(String),
}

/// A job on a thread of its own: Windows' while the service has the rights itself, and
/// the made-up PC's.
pub struct OnThread {
    thread: Option<JoinHandle<Code>>,
    code: Code,
}

impl OnThread {
    pub fn run(job: impl FnOnce() -> Result<(), Trouble> + Send + 'static) -> OnThread {
        let thread = std::thread::spawn(move || match job() {
            Ok(()) => Code::Done,
            Err(trouble) => {
                tracing::warn!("keyboard layouts: {}", trouble.why);
                trouble.code
            }
        });
        OnThread { thread: Some(thread), code: Code::Failed }
    }

    fn join(&mut self) -> Code {
        if let Some(thread) = self.thread.take() {
            // A job that panicked has failed.
            self.code = thread.join().unwrap_or(Code::Failed);
        }
        self.code
    }
}

impl Running for OnThread {
    fn ended(&mut self) -> Option<Code> {
        self.thread.as_ref().is_none_or(JoinHandle::is_finished).then(|| self.join())
    }

    fn wait(mut self: Box<Self>) -> Code {
        self.join()
    }
}
