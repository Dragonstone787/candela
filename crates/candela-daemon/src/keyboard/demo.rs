//! A made-up PC with a German and a US keyboard in the user's list, and a few layouts more
//! in Windows: what the demo shows in place of Windows, and what the tests run on. Its
//! layouts are files as Windows' are ([`candela_kbd::sample`]), so everything but Windows
//! itself is the real thing.

use super::jobs::{self, Job};
use super::pc::{Entry, Folder, Language, Listed, Made, NotStarted, OnThread, Pc, Running, System};
use super::recipe::Klid;
use crate::state::lock;
use candela_kbd::{About, Layout, Target, sample, write};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const US: Klid = Klid(0x0000_0409);
pub const GERMAN: Klid = Klid(0x0000_0407);
const INTERNATIONAL: Klid = Klid(0x0002_0409);
const COLEMAK: Klid = Klid(0x0006_0409);
const DVORAK: Klid = Klid(0x0001_0409);
/// A layout whose file Candela can't read.
pub const JAPANESE: Klid = Klid(0x0000_0411);

#[derive(Clone, Default)]
pub struct MadeUp(Arc<Mutex<Inner>>);

#[derive(Default)]
struct Inner {
    entries: Vec<Entry>,
    made: Vec<Made>,
    files: BTreeMap<(Folder, String), Vec<u8>>,
    languages: Vec<Language>,
    /// What the user types with.
    in_use: Option<Listed>,
    /// What another account that is signed in has in its list.
    others: Vec<Klid>,
    /// What the tests have go wrong: the name of a call.
    fails: Option<&'static str>,
    declines: bool,
    /// A job starts and comes to nothing.
    hangs: bool,
}

impl MadeUp {
    pub fn new() -> MadeUp {
        let mut inner = Inner::default();
        let mut add = |id: Klid, file: &str, name: &str, layout: Option<Layout>| {
            let about = About { file, title: name, version: [10, 0, 0, 0] };
            let bytes = layout.map_or(b"MZ".to_vec(), |l| write(&l, &about, Target::X64));
            inner.files.insert((Folder::System, file.to_lowercase()), bytes);
            inner.entries.push(Entry { id, file: file.into(), name: name.into(), number: None });
        };
        add(GERMAN, "KBDGR.DLL", "German", Some(sample::german()));
        add(US, "KBDUS.DLL", "US", Some(sample::us()));
        add(INTERNATIONAL, "KBDUSX.DLL", "United States-International", Some(sample::us_international()));
        add(COLEMAK, "KBDCMK.DLL", "Colemak", Some(sample::colemak()));
        add(DVORAK, "KBDDV.DLL", "United States-Dvorak", Some(sample::dvorak()));
        add(JAPANESE, "KBDJPN.DLL", "Japanese", None);
        inner.languages = vec![
            Language { tag: "de-DE".into(), number: 0x0407, layouts: vec![GERMAN], others: false },
            Language { tag: "en-US".into(), number: 0x0409, layouts: vec![US], others: false },
        ];
        MadeUp(Arc::new(Mutex::new(inner)))
    }

    /// One call, unless it is the one that is to go wrong.
    fn call<T>(&self, name: &str, does: impl FnOnce(&mut Inner) -> T) -> Result<T, String> {
        let mut inner = lock(&self.0);
        match inner.fails {
            Some(fails) if fails == name => Err(format!("made up: {name} fails")),
            _ => Ok(does(&mut inner)),
        }
    }

    fn language(&self, number: u16, does: impl FnOnce(&mut Vec<Klid>)) -> Result<(), String> {
        let mut inner = lock(&self.0);
        let language = inner.languages.iter_mut().find(|l| l.number == number);
        does(&mut language.ok_or("the user doesn't have this language")?.layouts);
        Ok(())
    }
}

#[cfg(test)]
impl MadeUp {
    pub fn fail(&self, call: &'static str) {
        lock(&self.0).fails = Some(call);
    }

    pub fn go_well(&self) {
        lock(&self.0).fails = None;
    }

    /// The user says no to Windows' prompt.
    pub fn decline(&self, declines: bool) {
        lock(&self.0).declines = declines;
    }

    pub fn hang(&self) {
        lock(&self.0).hangs = true;
    }

    /// The language has another way of writing than layouts.
    pub fn has_others(&self, tag: &str) {
        lock(&self.0).languages.iter_mut().filter(|l| l.tag == tag).for_each(|l| l.others = true);
    }

    pub fn another_account_has(&self, id: Klid) {
        lock(&self.0).others.push(id);
    }

    pub fn type_with(&self, language: u16, id: Klid) {
        lock(&self.0).in_use = Some((language, id));
    }

    pub fn in_use(&self) -> Option<Listed> {
        lock(&self.0).in_use
    }

    /// The user's list, as `de-DE: 00000407; en-US: 00000409`.
    pub fn list(&self) -> String {
        let inner = lock(&self.0);
        let layouts = |l: &Language| l.layouts.iter().map(Klid::to_string).collect::<Vec<_>>().join(" ");
        inner.languages.iter().map(|l| format!("{}: {}", l.tag, layouts(l))).collect::<Vec<_>>().join("; ")
    }

    /// Everything Candela has on this PC, in words.
    pub fn leftovers(&self) -> Vec<String> {
        let inner = lock(&self.0);
        let files = inner.files.keys().filter(|(_, f)| f.starts_with("cdl")).map(|(folder, f)| format!("{folder:?} {f}"));
        let entries = inner.entries.iter().filter(|e| e.id.0 >> 28 == 0xA).map(|e| format!("entry {}", e.id));
        files.chain(entries).chain(inner.made.iter().map(|m| format!("note {}", m.id))).collect()
    }
}

impl System for MadeUp {
    fn entries(&self) -> Result<Vec<Entry>, String> {
        self.call("entries", |i| i.entries.clone())
    }

    fn add_entry(&self, entry: &Entry) -> Result<(), String> {
        self.call("add_entry", |i| i.entries.push(entry.clone()))
    }

    fn remove_entry(&self, id: Klid) -> Result<(), String> {
        self.call("remove_entry", |i| i.entries.retain(|e| e.id != id))
    }

    fn made(&self) -> Result<Vec<Made>, String> {
        self.call("made", |i| i.made.clone())
    }

    fn add_made(&self, made: &Made) -> Result<(), String> {
        self.call("add_made", |i| i.made.push(made.clone()))
    }

    fn remove_made(&self, id: Klid) -> Result<(), String> {
        self.call("remove_made", |i| i.made.retain(|m| m.id != id))
    }

    fn read(&self, folder: Folder, file: &str) -> Result<Vec<u8>, String> {
        let bytes = self.call("read", |i| i.files.get(&(folder, file.to_lowercase())).cloned())?;
        bytes.ok_or_else(|| "it isn't there".into())
    }

    fn exists(&self, folder: Folder, file: &str) -> bool {
        lock(&self.0).files.contains_key(&(folder, file.to_lowercase()))
    }

    fn write(&self, folder: Folder, file: &str, bytes: &[u8]) -> Result<(), String> {
        let put = |i: &mut Inner| i.files.insert((folder, file.to_lowercase()), bytes.to_vec());
        self.call(&format!("write {folder:?}"), put).map(drop)
    }

    fn delete(&self, folder: Folder, file: &str) -> Result<(), String> {
        self.call("delete", |i| i.files.remove(&(folder, file.to_lowercase()))).map(drop)
    }

    fn listed(&self, id: Klid) -> bool {
        let inner = lock(&self.0);
        inner.others.contains(&id) || inner.languages.iter().any(|l| l.layouts.contains(&id))
    }

    /// Time passes a hundred times as fast here.
    fn pause(&self, time: Duration) {
        std::thread::sleep(time / 100);
    }
}

impl Pc for MadeUp {
    fn languages(&self) -> Result<Vec<Language>, String> {
        self.call("languages", |i| i.languages.clone())
    }

    fn switch_on(&self, language: u16, id: Klid) -> Result<(), String> {
        self.call("switch_on", |_| ())?;
        self.language(language, |l| {
            if !l.contains(&id) {
                l.push(id);
            }
        })
    }

    fn switch_off(&self, language: u16, id: Klid) -> Result<(), String> {
        self.call("switch_off", |_| ())?;
        self.language(language, |l| l.retain(|k| *k != id))
    }

    fn go_on_with(&self, before: &[Listed], next: Listed) {
        let mut inner = lock(&self.0);
        if inner.in_use.is_some_and(|now| before.contains(&now)) {
            inner.in_use = Some(next);
        }
    }

    fn key_at(&self, language: u16, id: Klid, scan: u8) -> Option<u8> {
        let file = self.call("key_at", |i| {
            let on = i.languages.iter().any(|l| l.number == language && l.layouts.contains(&id));
            i.entries.iter().find(|e| on && e.id == id).map(|e| e.file.clone())
        });
        let file = self.read(Folder::System, &file.ok()??).ok()?;
        candela_kbd::read(&file).ok()?.key_at(scan)
    }

    fn start(&self, job: Job) -> Result<Box<dyn Running>, NotStarted> {
        if lock(&self.0).declines {
            return Err(NotStarted::Declined);
        }
        if lock(&self.0).hangs {
            return Ok(Box::new(OnThread::run(|| loop { std::thread::park() })));
        }
        let pc = self.clone();
        Ok(Box::new(OnThread::run(move || jobs::run(&job, &pc))))
    }
}
