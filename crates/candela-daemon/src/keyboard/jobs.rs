//! The jobs that put a keyboard layout on the PC and take it away. They write Windows'
//! system folders and `HKEY_LOCAL_MACHINE`, so they need administrator rights: the
//! service does them itself when it has those, else `candela.exe --keyboard-layout JOB`
//! does, for which Windows asks first.
//!
//! **What the rights are used for.** A program without them starts the job, so it takes
//! nothing on trust: it is told a [`Recipe`], never bytes or a path. It reads the layout
//! the recipe starts from out of Windows' own folder, moves keys in it and writes the
//! result under a name it picks itself. The most anyone could do with it is offer the
//! user another arrangement of a keyboard Windows has already.
//!
//! **What a layout consists of**, all of it Candela's own:
//!
//! | place | what |
//! |---|---|
//! | `System32\cdl?????.dll`, `SysWOW64\cdl?????.dll` | the layout, for 64-bit and 32-bit programs |
//! | `HKLM\SYSTEM\CurrentControlSet\Control\Keyboard Layouts\a0??????` | its entry in Windows' list of all layouts |
//! | `HKLM\SOFTWARE\Candela\KeyboardLayouts\a0??????` | its file and its recipe |
//!
//! **A change is a new layout.** Windows keeps a layout's file open and its tables in
//! memory while anyone has it in their list, so a changed one gets new names for
//! everything, the user's list goes from the old one to the new, and only then does the
//! old one go. The job waits for that ([`remove`]): the list is the user's part, which
//! the service does meanwhile. So one prompt is enough, and the user always has a
//! layout that works.

// The program that runs a job is Windows'; elsewhere the made-up PC runs them itself.
#![cfg_attr(not(windows), allow(dead_code))]

use super::pc::{Entry, Folder, Made, System};
use super::recipe::{Klid, Recipe};
use candela_kbd::{About, Layout, Target, fingerprint, write};
use serde::Serialize;
use std::time::Duration;

/// `candela.exe --keyboard-layout JOB`, run by the service and by Candela's uninstaller.
pub const ARG: &str = "--keyboard-layout";

/// How long a job waits for a layout to leave the lists of those signed in, and how
/// often it looks.
const LEAVE_WITHIN: Duration = Duration::from_secs(20);
const LOOK_EVERY: Duration = Duration::from_millis(100);

/// What a job does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Job {
    /// Puts a layout on the PC, then takes the ones it replaces away.
    Add { recipe: Box<Recipe>, old: Vec<Klid> },
    Remove(Vec<Klid>),
    /// Takes away every layout Candela made (its uninstaller).
    RemoveAll,
}

/// How a job ended: the program's exit code, and the word the website goes by.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Code {
    Done,
    /// Windows refused something on the way.
    Failed,
    /// The job was started the wrong way.
    Usage,
    /// The layout it starts from isn't on this PC.
    NoBase,
    /// The layout it starts from can't be read or changed (Japanese and Korean ones).
    Unusable,
    /// Someone signed in still has the layout in their list, so it stays.
    StillUsed,
    /// The user said no to Windows' prompt (the service's own, never a job's).
    Declined,
    /// The layout is on the PC, but Windows doesn't load it (the service's own).
    NotTaken,
}

impl Code {
    const ALL: [Code; 8] = [
        Code::Done,
        Code::Failed,
        Code::Usage,
        Code::NoBase,
        Code::Unusable,
        Code::StillUsed,
        Code::Declined,
        Code::NotTaken,
    ];

    pub fn exit_code(self) -> i32 {
        self as i32
    }

    /// From a program's exit code; one no job gives is a failure.
    pub fn from_exit_code(code: u32) -> Code {
        Code::ALL.into_iter().find(|c| *c as u32 == code).unwrap_or(Code::Failed)
    }
}

/// Why a job stopped.
#[derive(Debug, PartialEq, Eq)]
pub struct Trouble {
    pub code: Code,
    pub why: String,
}

impl Trouble {
    pub fn new(code: Code, why: impl Into<String>) -> Trouble {
        Trouble { code, why: why.into() }
    }
}

impl From<String> for Trouble {
    fn from(why: String) -> Trouble {
        Trouble::new(Code::Failed, why)
    }
}

/// The words after [`ARG`] for a job. None of them needs quoting.
pub fn words(job: &Job) -> Vec<String> {
    match job {
        Job::Add { recipe, old } => ["add".to_string(), recipe.word()].into_iter().chain(old.iter().map(Klid::to_string)).collect(),
        Job::Remove(ids) => ["remove".to_string()].into_iter().chain(ids.iter().map(Klid::to_string)).collect(),
        Job::RemoveAll => vec!["remove-all".into()],
    }
}

/// The job those words name.
pub fn parse(words: &[String]) -> Option<Job> {
    let (job, rest) = words.split_first()?;
    let ids = |words: &[String]| words.iter().map(|id| Klid::parse(id)).collect::<Option<Vec<_>>>();
    match (job.as_str(), rest) {
        ("add", [recipe, old @ ..]) => Some(Job::Add { recipe: Box::new(Recipe::from_word(recipe)?), old: ids(old)? }),
        ("remove", [_, ..]) => ids(rest).map(Job::Remove),
        ("remove-all", []) => Some(Job::RemoveAll),
        _ => None,
    }
}

/// Does a job.
pub fn run(job: &Job, system: &dyn System) -> Result<(), Trouble> {
    match job {
        Job::Add { recipe, old } => add(system, recipe, old),
        Job::Remove(ids) => remove(system, ids),
        Job::RemoveAll => remove_all(system),
    }
}

/// Candela's layouts on this PC: its notes whose layout is in Windows' list under the
/// same file. Should another program have taken over an entry, it isn't Candela's.
pub fn own<'a>(entries: &'a [Entry], made: &'a [Made]) -> Vec<(&'a Entry, &'a Made)> {
    let entry = |m: &Made| entries.iter().find(|e| e.id == m.id && e.file.eq_ignore_ascii_case(&m.file));
    made.iter().filter_map(|m| Some((entry(m)?, m))).collect()
}

/// The layout a recipe makes, from Windows' own files.
pub fn build(system: &dyn System, entries: &[Entry], recipe: &Recipe) -> Result<Layout, Trouble> {
    let base = entries.iter().find(|e| e.id == recipe.base);
    let base = base.ok_or_else(|| Trouble::new(Code::NoBase, format!("Windows has no layout {} here", recipe.base)))?;
    let unusable = |why: String| Trouble::new(Code::Unusable, format!("{}: {why}", base.file));
    let file = system.read(Folder::System, &base.file).map_err(unusable)?;
    let mut layout = candela_kbd::read(&file).map_err(|e| unusable(e.to_string()))?;
    recipe.apply(&mut layout).map_err(|e| unusable(e.to_string()))?;
    Ok(layout)
}

fn add(system: &dyn System, recipe: &Recipe, old: &[Klid]) -> Result<(), Trouble> {
    let entries = system.entries()?;
    let made = system.made()?;
    if made.iter().any(|m| m.id == recipe.base) {
        return Err(Trouble::new(Code::NoBase, "a layout of Candela's can't be made from another of them"));
    }
    let layout = build(system, &entries, recipe)?;
    let about = |file| About { file, title: &recipe.name, version: version() };
    // Its names come from what is in it: a changed layout never gets the name of one
    // Windows still has loaded.
    let print = fingerprint(&write(&layout, &about(""), Target::X64));
    let taken = |file: &str| system.exists(Folder::System, file) || system.exists(Folder::Wow, file);
    let file = (0..).map(|n| file_name(print.wrapping_add(n))).find(|f| !taken(f)).unwrap_or_default();
    let entry = Entry {
        id: free_id(&entries, &made, recipe.base.language())?,
        file,
        name: recipe.name.clone(),
        number: Some(free_number(&entries, print)?),
    };
    let note = Made { id: entry.id, file: entry.file.clone(), recipe: Some(recipe.clone()) };
    let put = || {
        for (folder, target) in [(Folder::System, Target::X64), (Folder::Wow, Target::X86)] {
            system.write(folder, &entry.file, &write(&layout, &about(&entry.file), target))?;
        }
        system.add_made(&note)?;
        // Last: once Windows lists it, all of it is there.
        system.add_entry(&entry)
    };
    if let Err(why) = put() {
        // All of it or nothing.
        let _ = take_away(system, &note);
        return Err(why.into());
    }
    remove(system, old)
}

/// Takes layouts off the PC, each once nobody signed in has it in their list. The
/// service takes them out of the user's while this waits. Another account's list is that
/// account's: a layout in it stays.
fn remove(system: &dyn System, ids: &[Klid]) -> Result<(), Trouble> {
    let (entries, made) = (system.entries()?, system.made()?);
    let mut waited = Duration::ZERO;
    let mut trouble = None;
    for id in ids {
        let Some(made) = made.iter().find(|m| m.id == *id) else {
            if entries.iter().any(|e| e.id == *id) {
                trouble = Some(Trouble::new(Code::Usage, format!("layout {id} isn't Candela's")));
            }
            continue;
        };
        while waited < LEAVE_WITHIN && system.listed(*id) {
            system.pause(LOOK_EVERY);
            waited += LOOK_EVERY;
        }
        if system.listed(*id) {
            trouble = Some(Trouble::new(Code::StillUsed, format!("someone signed in has layout {id} in their list")));
        } else if let Err(why) = take_away(system, made) {
            trouble = Some(why.into());
        }
    }
    trouble.map_or(Ok(()), Err)
}

/// The uninstaller's: every layout goes, also those in the list of an account this one
/// can't change. Windows leaves out a layout that is gone.
fn remove_all(system: &dyn System) -> Result<(), Trouble> {
    let mut trouble = None;
    for made in system.made()? {
        if let Err(why) = take_away(system, &made) {
            trouble = Some(why);
        }
    }
    trouble.map_or(Ok(()), |why| Err(why.into()))
}

/// Windows' entry first, so nothing loads the files any more, and Candela's note last, so
/// that what is left after a failure is still known.
fn take_away(system: &dyn System, made: &Made) -> Result<(), String> {
    let entries = system.entries()?;
    if own(&entries, std::slice::from_ref(made)).len() == 1 {
        system.remove_entry(made.id)?;
    }
    // A note naming anything else than a file as this module names them deletes nothing.
    if is_file_name(&made.file) {
        for folder in [Folder::System, Folder::Wow] {
            system.delete(folder, &made.file)?;
        }
    }
    system.remove_made(made.id)
}

const DIGITS: &[u8; 32] = b"0123456789abcdefghijklmnopqrstuv";

/// `cdl2f9kq.dll`: eight characters, as layout files have, after a number.
fn file_name(number: u32) -> String {
    let digit = |i: u32| char::from(DIGITS[(number >> (5 * i)) as usize % DIGITS.len()]);
    format!("cdl{}.dll", (0..5).map(digit).collect::<String>())
}

fn is_file_name(file: &str) -> bool {
    let middle = file.strip_prefix("cdl").and_then(|f| f.strip_suffix(".dll"));
    middle.is_some_and(|m| m.len() == 5 && m.bytes().all(|b| DIGITS.contains(&b)))
}

/// Windows' name for a new layout of `language`: the first free one of those that start
/// with `a0`, which Windows' own never do.
fn free_id(entries: &[Entry], made: &[Made], language: u16) -> Result<Klid, String> {
    let taken = |id: Klid| entries.iter().any(|e| e.id == id) || made.iter().any(|m| m.id == id);
    let mut ids = (0..0x100u32).map(|n| Klid(0xA000_0000 | n << 16 | u32::from(language)));
    ids.find(|id| !taken(*id)).ok_or_else(|| "Windows has no name left for another layout".into())
}

/// The number Windows tells the layout apart by while it is loaded: well above Windows'
/// own, and another for other contents, since a layout that is still loaded somewhere
/// would be taken for the new one with its number.
fn free_number(entries: &[Entry], print: u32) -> Result<u16, String> {
    const FIRST: u32 = 0x200;
    const COUNT: u32 = 0x1000 - FIRST;
    let taken = |n: u16| entries.iter().any(|e| e.number == Some(n));
    let mut numbers = (0..COUNT).map(|n| (FIRST + (print % COUNT + n) % COUNT) as u16);
    numbers.find(|n| !taken(*n)).ok_or_else(|| "Windows has no number left for another layout".into())
}

/// Candela's version, for the file's properties: `0.1.19-beta.25` is 0.1.19.25.
fn version() -> [u16; 4] {
    let mut parts = env!("CARGO_PKG_VERSION").split(['.', '-']).filter_map(|p| p.parse().ok());
    std::array::from_fn(|_| parts.next().unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use super::super::demo::{GERMAN, JAPANESE, MadeUp, US};
    use super::super::pc::Pc;
    use super::*;
    use candela_kbd::Swap;

    fn recipe(name: &str, moves: &[Swap]) -> Recipe {
        Recipe { id: "a1".into(), name: name.into(), base: US, letters: None, swaps: moves.to_vec(), moves: moves.to_vec(), accents_at_once: false }
    }

    const YZ: Swap = Swap(0x15, 0x2C);

    fn add_one(pc: &MadeUp, name: &str, moves: &[Swap]) -> (Entry, Made) {
        let before = pc.made().unwrap();
        run(&Job::Add { recipe: Box::new(recipe(name, moves)), old: vec![] }, pc).unwrap();
        let (entries, made) = (pc.entries().unwrap(), pc.made().unwrap());
        let new = own(&entries, &made).into_iter().find(|(_, m)| !before.contains(m)).unwrap();
        (new.0.clone(), new.1.clone())
    }

    #[test]
    fn a_layout_is_built_from_windows_own_file() {
        let pc = MadeUp::new();
        let (entry, made) = add_one(&pc, "US with German letters", &[YZ]);
        assert_eq!((entry.id, entry.name.as_str()), (Klid(0xA000_0409), "US with German letters"));
        assert!(is_file_name(&entry.file), "{}", entry.file);
        assert!(entry.number.unwrap() >= 0x200);
        assert_eq!(made.recipe.unwrap().moves, [YZ]);
        // Both files hold the US layout with the two keys changed over, and nothing else.
        let mut wanted = candela_kbd::read(&pc.read(Folder::System, "KBDUS.DLL").unwrap()).unwrap();
        wanted.swap(YZ).unwrap();
        for folder in [Folder::System, Folder::Wow] {
            assert_eq!(candela_kbd::read(&pc.read(folder, &entry.file).unwrap()).as_ref(), Ok(&wanted));
        }
    }

    #[test]
    fn layouts_never_share_a_name_or_a_number() {
        let pc = MadeUp::new();
        let (a, _) = add_one(&pc, "One", &[YZ]);
        let (b, _) = add_one(&pc, "Two", &[YZ]);
        // The very same one again: its file is there already, perhaps to be deleted when
        // Windows restarts, so it gets another name.
        let (c, _) = add_one(&pc, "One", &[YZ]);
        assert_eq!([a.id.0, b.id.0, c.id.0], [0xA000_0409, 0xA001_0409, 0xA002_0409]);
        assert!(a.file != b.file && b.file != c.file && a.file != c.file);
        assert!(a.number != b.number && b.number != c.number && a.number != c.number);
    }

    #[test]
    fn a_layout_in_someones_list_goes_once_it_has_left_it() {
        let pc = MadeUp::new();
        let (entry, _) = add_one(&pc, "One", &[YZ]);
        pc.switch_on(0x0409, entry.id).unwrap();
        let left = run(&Job::Remove(vec![entry.id]), &pc).unwrap_err();
        assert_eq!(left.code, Code::StillUsed);
        assert!(pc.entries().unwrap().contains(&entry) && pc.exists(Folder::System, &entry.file), "all of it stays");
        pc.switch_off(0x0409, entry.id).unwrap();
        run(&Job::Remove(vec![entry.id]), &pc).unwrap();
        assert_eq!(pc.leftovers(), Vec::<String>::new());
        // Gone already: nothing to do.
        assert_eq!(run(&Job::Remove(vec![entry.id]), &pc), Ok(()));
    }

    #[test]
    fn a_change_puts_the_new_one_there_before_the_old_one_goes() {
        let pc = MadeUp::new();
        let (old, _) = add_one(&pc, "One", &[YZ]);
        run(&Job::Add { recipe: Box::new(recipe("One", &[Swap(0x10, 0x1E)])), old: vec![old.id] }, &pc).unwrap();
        let made = pc.made().unwrap();
        assert_eq!(made.len(), 1);
        assert_ne!((made[0].id, &made[0].file), (old.id, &old.file));
        // While the old one is still in a list, both are there, and the job says so.
        let new = made[0].clone();
        pc.switch_on(0x0409, new.id).unwrap();
        let job = Job::Add { recipe: Box::new(recipe("One", &[YZ])), old: vec![new.id] };
        assert_eq!(run(&job, &pc).unwrap_err().code, Code::StillUsed);
        assert_eq!(pc.made().unwrap().len(), 2);
    }

    #[test]
    fn a_layout_that_cant_be_put_there_whole_isnt_put_there_at_all() {
        for fails in ["write Wow", "add_made", "add_entry"] {
            let pc = MadeUp::new();
            pc.fail(fails);
            let job = Job::Add { recipe: Box::new(recipe("One", &[YZ])), old: vec![] };
            assert_eq!(run(&job, &pc).unwrap_err().code, Code::Failed, "{fails}");
            assert_eq!(pc.leftovers(), Vec::<String>::new(), "{fails}");
        }
    }

    #[test]
    fn what_isnt_candelas_stays() {
        let pc = MadeUp::new();
        assert_eq!(run(&Job::Remove(vec![GERMAN]), &pc).unwrap_err().code, Code::Usage);
        // Another program took over the entry since: only Candela's own files go.
        let (entry, _) = add_one(&pc, "One", &[YZ]);
        pc.remove_entry(entry.id).unwrap();
        pc.add_entry(&Entry { file: "kbdneo2.dll".into(), ..entry.clone() }).unwrap();
        run(&Job::RemoveAll, &pc).unwrap();
        assert!(pc.entries().unwrap().iter().any(|e| e.file == "kbdneo2.dll"));
        assert!(!pc.exists(Folder::System, &entry.file));
        // A note that names a file of Windows' deletes nothing.
        pc.add_made(&Made { id: Klid(0xA005_0407), file: "KBDGR.DLL".into(), recipe: None }).unwrap();
        run(&Job::RemoveAll, &pc).unwrap();
        assert!(pc.exists(Folder::System, "KBDGR.DLL"));
        for bad in ["cdl12345.dll.dll", r"cdl..\ab.dll", "cdl1234.dll", "cdlABCDE.dll", ""] {
            assert!(!is_file_name(bad), "{bad}");
        }
    }

    #[test]
    fn the_uninstaller_takes_all_of_them_whoever_uses_them() {
        let pc = MadeUp::new();
        let (a, _) = add_one(&pc, "One", &[YZ]);
        add_one(&pc, "Two", &[Swap(0x10, 0x1E)]);
        pc.switch_on(0x0409, a.id).unwrap();
        run(&Job::RemoveAll, &pc).unwrap();
        assert_eq!(pc.leftovers(), Vec::<String>::new());
        assert_eq!(run(&Job::RemoveAll, &pc), Ok(()));
    }

    #[test]
    fn a_recipe_that_doesnt_fit_changes_nothing() {
        let pc = MadeUp::new();
        let bad = |change: fn(&mut Recipe)| {
            let mut r = recipe("One", &[YZ]);
            change(&mut r);
            let code = run(&Job::Add { recipe: Box::new(r), old: vec![] }, &pc).unwrap_err().code;
            assert_eq!(pc.leftovers(), Vec::<String>::new());
            code
        };
        assert_eq!(bad(|r| r.base = Klid(0x0000_040C)), Code::NoBase);
        assert_eq!(bad(|r| r.base = JAPANESE), Code::Unusable);
        // Not a character key.
        assert_eq!(bad(|r| r.moves = vec![Swap(0x1C, 0x15)]), Code::Unusable);
        // One of Candela's own.
        let (entry, _) = add_one(&pc, "One", &[YZ]);
        let mut r = recipe("Two", &[YZ]);
        r.base = entry.id;
        assert_eq!(run(&Job::Add { recipe: Box::new(r), old: vec![] }, &pc).unwrap_err().code, Code::NoBase);
    }

    #[test]
    fn a_job_goes_through_a_command_line() {
        let add = Job::Add { recipe: Box::new(recipe("Zoë's \"US\"", &[YZ])), old: vec![Klid(0xA000_0409)] };
        for job in [add, Job::Remove(vec![Klid(0xA001_0407), Klid(0xA002_0407)]), Job::RemoveAll] {
            let words = words(&job);
            assert!(words.iter().all(|w| !w.is_empty() && !w.contains([' ', '"', '\\'])), "{words:?}");
            assert_eq!(parse(&words), Some(job));
        }
        let parse = |words: &[&str]| parse(&words.iter().map(|w| w.to_string()).collect::<Vec<_>>());
        for bad in [&[][..], &["add"], &["add", "x"], &["remove"], &["remove", "x"], &["remove-all", "x"], &["other"]] {
            assert_eq!(parse(bad), None, "{bad:?}");
        }
        for code in Code::ALL {
            assert_eq!(Code::from_exit_code(code.exit_code() as u32), code);
        }
        assert_eq!(Code::from_exit_code(0xC000_0005), Code::Failed, "it crashed");
    }

    #[test]
    fn the_longest_name_list_still_finds_a_free_one() {
        let entry = |id: u32, number: u16| Entry { id: Klid(id), file: String::new(), name: String::new(), number: Some(number) };
        let full: Vec<Entry> = (0x200..0x1000u32).map(|n| entry(0xA000_0407 | (n % 0x100) << 16, n as u16)).collect();
        assert!(free_number(&full, 7).is_err() && free_id(&full, &[], 0x0407).is_err());
        assert_eq!(free_number(&full[1..], 7), Ok(0x200));
        assert!(free_id(&full, &[], 0x0409).is_ok());
    }
}
