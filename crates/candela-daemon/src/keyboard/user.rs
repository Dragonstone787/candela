//! The user's part of a keyboard layout, which needs no administrator rights: starting
//! the job that puts it on the PC ([`jobs`]), and the user's own list of keyboards, which
//! Windows keeps per language.
//!
//! - **First in, then out.** A new layout goes into the list and is looked at (does
//!   Windows have the moved keys where they should be?) before the ones it replaces leave
//!   it. So there is a keyboard that works all the time.
//! - **No language ends up without a keyboard.** Windows would give it one of its own
//!   choice; the layout Candela's was made from goes there instead.
//! - **What Candela took out it puts back**: the layout a new one stands in for
//!   ([`Wanted::instead`]). It takes nothing else out that isn't its own.

use super::jobs::{self, Code, Job, Trouble};
use super::pc::{Entry, Folder, Language, Listed, NotStarted, Pc, Running};
use super::recipe::{Klid, Recipe, TookOut, Wanted};
use candela_kbd::Layout;
use candela_kbd::moves::result;
use std::collections::BTreeSet;
use std::time::Duration;

/// How long Windows has to load a new layout, and how often Candela looks for it.
const LOAD_WITHIN: Duration = Duration::from_secs(2);
const LOOK_EVERY: Duration = Duration::from_millis(50);
/// How many of the moved keys are looked at once Windows has loaded it.
const LOOK_AT: usize = 3;
/// The key looked at where none moved (Q): that there is one says it is loaded.
const ANY: u8 = 0x10;
/// How long a job has to put a layout on the PC, which takes a second or two.
const ARRIVE_WITHIN: Duration = Duration::from_secs(60);

/// A layout of Candela's on this PC.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OnPc {
    pub id: Klid,
    pub recipe: Recipe,
    /// Its files are there. An update of Windows may leave them out.
    pub whole: bool,
}

impl OnPc {
    /// Whether it is what `recipe` makes, under its name.
    pub fn is(&self, recipe: &Recipe) -> bool {
        let same = |r: &Recipe| (r.base, r.name.clone(), r.moves.clone(), r.accents_at_once);
        self.whole && same(&self.recipe) == same(recipe)
    }
}

/// Candela's layouts on this PC, those of other accounts too.
pub fn on_pc(pc: &dyn Pc, entries: &[Entry]) -> Result<Vec<OnPc>, String> {
    let made = pc.made()?;
    let found = jobs::own(entries, &made).into_iter().filter_map(|(entry, made)| {
        let whole = [Folder::System, Folder::Wow].iter().all(|f| pc.exists(*f, &made.file));
        Some(OnPc { id: entry.id, recipe: made.recipe.clone()?, whole })
    });
    Ok(found.collect())
}

/// A layout of Windows', from its file. Candela's own don't count: they are made from
/// Windows'.
pub fn read(pc: &dyn Pc, entries: &[Entry], id: Klid) -> Result<Layout, Trouble> {
    let own = pc.made()?.iter().any(|m| m.id == id);
    let entry = entries.iter().find(|e| e.id == id && !own);
    let entry = entry.ok_or_else(|| Trouble::new(Code::NoBase, format!("Windows has no layout {id} on this PC")))?;
    let unusable = |why: String| Trouble::new(Code::Unusable, format!("Candela can't use the layout {}: {why}", entry.name));
    let file = pc.read(Folder::System, &entry.file).map_err(unusable)?;
    candela_kbd::read(&file).map_err(|e| unusable(e.to_string()))
}

/// The recipe for `wanted` on this PC.
pub fn recipe(pc: &dyn Pc, entries: &[Entry], wanted: &Wanted) -> Result<Recipe, Trouble> {
    let base = read(pc, entries, wanted.base)?;
    let letters = wanted.letters.map(|id| read(pc, entries, id)).transpose()?;
    Recipe::new(wanted, &base, letters.as_ref()).map_err(|e| Trouble::new(Code::Unusable, e.to_string()))
}

/// The language a layout goes under: the one asked for, else where the layout it is made
/// from is listed, else that one's own, else the first.
fn language_for<'a>(languages: &'a [Language], wanted: &Wanted) -> Option<&'a Language> {
    let find = |fits: &dyn Fn(&Language) -> bool| languages.iter().find(|l| fits(l));
    let asked = wanted.language.as_deref();
    find(&|l| Some(l.tag.as_str()) == asked)
        .or_else(|| find(&|l| l.layouts.contains(&wanted.base)))
        .or_else(|| find(&|l| l.number == wanted.base.language()))
        .or_else(|| languages.first())
}

/// What a change does to the user's list. A place is a language's tag and a layout.
#[derive(Default)]
struct Change<'a> {
    /// Goes in there, and out of every other language.
    new: Option<(&'a str, Klid)>,
    /// Go out, wherever they are.
    gone: &'a [Klid],
    /// Goes out there: what the new one stands in for.
    out: Option<(&'a str, Klid)>,
    /// Goes back in there: what Candela took out.
    back: Option<(&'a str, Klid)>,
    /// Goes where a language would have no keyboard left.
    otherwise: Option<Klid>,
}

/// What to put in, and what to take out then.
struct Moves {
    on: Vec<Listed>,
    off: Vec<Listed>,
}

fn moves(languages: &[Language], change: &Change) -> Moves {
    let (mut on, mut off) = (Vec::new(), Vec::new());
    for language in languages {
        let here = |place: Option<(&str, Klid)>| place.filter(|(tag, _)| *tag == language.tag).map(|(_, id)| id);
        let now: BTreeSet<Klid> = language.layouts.iter().copied().collect();
        let mut after = now.clone();
        after.retain(|id| !change.gone.contains(id) && change.new.is_none_or(|(_, new)| new != *id));
        after.extend(here(change.back).into_iter().chain(here(change.new)));
        after.retain(|id| here(change.out) != Some(*id));
        if after.is_empty() && !now.is_empty() && !language.others {
            after.extend(change.otherwise);
        }
        on.extend(after.difference(&now).map(|id| (language.number, *id)));
        off.extend(now.difference(&after).map(|id| (language.number, *id)));
    }
    Moves { on, off }
}

/// Does a change: first what goes in, then, if `fits` says so, what goes out; whoever
/// types with that right now goes on with `next`. If something goes wrong the list is put
/// back as it was.
fn change(pc: &dyn Pc, Moves { on, off }: Moves, next: Option<Listed>, fits: impl FnOnce() -> Result<(), Trouble>) -> Result<(), Trouble> {
    let done = || {
        on.iter().try_for_each(|(language, id)| pc.switch_on(*language, *id))?;
        fits()?;
        if let Some(next) = next {
            pc.go_on_with(&off, next);
        }
        Ok(off.iter().try_for_each(|(language, id)| pc.switch_off(*language, *id))?)
    };
    let done = done();
    if done.is_err() {
        for (language, id) in &off {
            let _ = pc.switch_on(*language, *id);
        }
        for (language, id) in &on {
            let _ = pc.switch_off(*language, *id);
        }
    }
    done
}

/// Puts `wanted` on the PC, in place of what is there of it already, and into the user's
/// list; notes in it where it went and what it stands in for.
pub fn put_on(pc: &dyn Pc, wanted: &mut Wanted) -> Result<(), Trouble> {
    let entries = pc.entries()?;
    let recipe = recipe(pc, &entries, wanted)?;
    let layout = jobs::build(pc, &entries, &recipe)?;
    let languages = pc.languages()?;
    let language = language_for(&languages, wanted).ok_or_else(|| "this account has no language".to_string())?;
    let mut there = on_pc(pc, &entries)?;
    there.retain(|l| l.recipe.id == wanted.id);
    // The same one again needs nobody's permission: only the user's list may change.
    let same = there.iter().find(|l| l.is(&recipe)).map(|l| l.id);
    let gone: Vec<Klid> = there.iter().map(|l| l.id).filter(|id| Some(*id) != same).collect();
    let (new, job) = match same {
        Some(id) => (id, None),
        None => {
            let mut job = pc.start(Job::Add { recipe: Box::new(recipe.clone()), old: gone.clone() })?;
            (arrived(pc, &recipe, &gone, &mut *job)?, Some(job))
        }
    };

    let out = TookOut { language: language.tag.clone(), layout: wanted.base };
    let took = wanted.took_out.take();
    let stays_out = wanted.instead && took.as_ref() == Some(&out);
    let back = took.as_ref().filter(|t| !stays_out && entries.iter().any(|e| e.id == t.layout));
    let change_it = moves(&languages, &Change {
        new: Some((&language.tag, new)),
        gone: &gone,
        out: wanted.instead.then_some((&language.tag, wanted.base)),
        back: back.map(|t| (t.language.as_str(), t.layout)),
        otherwise: Some(wanted.base),
    });
    let goes_out = change_it.off.contains(&(language.number, wanted.base));
    let next = Some((language.number, new));
    let listed = change(pc, change_it, next, || taken(pc, language.number, new, &layout, &recipe));
    wanted.took_out = match &listed {
        Ok(()) => (stays_out || goes_out).then_some(out),
        Err(_) => took,
    };
    wanted.language = Some(language.tag.clone());
    // The job's last part waits for the ones before to leave the list.
    let ended = job.map_or(Code::Done, |job| job.wait());
    listed?;
    done(ended)
}

/// Waits until a job has put its layout on the PC; Windows' name for it.
fn arrived(pc: &dyn Pc, recipe: &Recipe, old: &[Klid], job: &mut dyn Running) -> Result<Klid, Trouble> {
    let mut waited = Duration::ZERO;
    loop {
        // Asked before looking: what it did before it ended is there then.
        let ended = job.ended();
        let there = on_pc(pc, &pc.entries()?)?;
        if let Some(new) = there.iter().find(|l| l.recipe == *recipe && !old.contains(&l.id)) {
            return Ok(new.id);
        }
        match ended {
            Some(Code::Done) => return Err("the job is done, but the layout isn't there".to_string().into()),
            Some(code) => return Err(ended_with(code)),
            None if waited >= ARRIVE_WITHIN => return Err("the layout didn't get onto this PC in time".to_string().into()),
            None => pc.pause(LOOK_EVERY),
        }
        waited += LOOK_EVERY;
    }
}

/// Whether Windows has loaded the layout: some of the keys it moves are where they
/// should be.
fn taken(pc: &dyn Pc, language: u16, id: Klid, layout: &Layout, recipe: &Recipe) -> Result<(), Trouble> {
    let places: Vec<u8> = result(&recipe.moves).into_keys().take(LOOK_AT).chain([ANY]).collect();
    let mut waited = Duration::ZERO;
    while !places.iter().all(|scan| pc.key_at(language, id, *scan) == layout.key_at(*scan)) {
        if waited >= LOAD_WITHIN {
            return Err(Trouble::new(Code::NotTaken, "the layout is on this PC, but Windows doesn't load it"));
        }
        pc.pause(LOOK_EVERY);
        waited += LOOK_EVERY;
    }
    Ok(())
}

/// Takes a layout out of the user's list and off the PC.
pub fn take_off(pc: &dyn Pc, wanted: &Wanted) -> Result<(), Trouble> {
    let there = on_pc(pc, &pc.entries()?)?.into_iter().filter(|l| l.recipe.id == wanted.id);
    let gone: Vec<Klid> = there.map(|l| l.id).collect();
    // Nobody is asked about one that isn't there.
    let job = if gone.is_empty() { None } else { Some(pc.start(Job::Remove(gone.clone()))?) };
    let out = out_of_list(pc, wanted, &gone);
    let ended = job.map_or(Code::Done, |job| job.wait());
    out?;
    done(ended)
}

/// Takes `gone`, which are `wanted` on this PC, out of the user's list, and puts back what
/// they stood in for.
pub fn out_of_list(pc: &dyn Pc, wanted: &Wanted, gone: &[Klid]) -> Result<(), Trouble> {
    let entries = pc.entries()?;
    let known = |id: &Klid| entries.iter().any(|e| e.id == *id);
    let back = wanted.took_out.as_ref().filter(|t| known(&t.layout));
    let languages = pc.languages()?;
    let change_it = moves(&languages, &Change {
        gone,
        back: back.map(|t| (t.language.as_str(), t.layout)),
        otherwise: Some(wanted.base).filter(known),
        ..Change::default()
    });
    // Whoever types with it goes on with the layout it was made from, if they have it.
    let base = |l: &&Language| l.layouts.contains(&wanted.base) || change_it.on.contains(&(l.number, wanted.base));
    let next = languages.iter().find(base).map(|l| (l.number, wanted.base));
    change(pc, change_it, next, || Ok(()))
}

/// Takes every layout of Candela's out of this account's list. `kept`: what the settings
/// know of them.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn switch_all_off(pc: &dyn Pc, kept: &[Wanted]) -> Result<(), Trouble> {
    let mut trouble = Ok(());
    for layout in on_pc(pc, &pc.entries()?)? {
        let wanted = kept.iter().find(|w| w.id == layout.recipe.id).cloned();
        if let Err(why) = out_of_list(pc, &wanted.unwrap_or_else(|| layout.recipe.wanted()), &[layout.id]) {
            trouble = Err(why);
        }
    }
    trouble
}

fn done(ended: Code) -> Result<(), Trouble> {
    if ended == Code::Done { Ok(()) } else { Err(ended_with(ended)) }
}

/// Why a job ended before it was done, as far as its exit code tells.
fn ended_with(code: Code) -> Trouble {
    Trouble::new(code, match code {
        Code::NoBase => "the layout it is made from isn't on this PC",
        Code::Unusable => "Candela can't change the layout it is made from",
        Code::StillUsed => "another account on this PC has the layout in its list, so it stays on the PC",
        _ => "Windows didn't let Candela change its keyboard layouts",
    })
}

impl From<NotStarted> for Trouble {
    fn from(why: NotStarted) -> Trouble {
        match why {
            NotStarted::Declined => Trouble::new(Code::Declined, "Windows' permission prompt was declined"),
            NotStarted::Failed(why) => Trouble::new(Code::Failed, why),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::demo::{GERMAN, MadeUp, US};
    use super::super::pc::System;
    use super::*;
    use candela_kbd::Swap;

    const BEFORE: &str = "de-DE: 00000407; en-US: 00000409";

    /// The US layout with Y and Z where the German one has them.
    fn wanted() -> Wanted {
        Wanted {
            id: "a1".into(),
            name: "US with German letters".into(),
            base: US,
            letters: Some(GERMAN),
            swaps: vec![],
            accents_at_once: false,
            language: None,
            instead: false,
            took_out: None,
        }
    }

    #[test]
    fn a_layout_goes_where_the_one_it_is_made_from_is() {
        let pc = MadeUp::new();
        let mut w = wanted();
        put_on(&pc, &mut w).unwrap();
        assert_eq!(pc.list(), "de-DE: 00000407; en-US: 00000409 a0000409");
        assert_eq!((w.language.as_deref(), &w.took_out), (Some("en-US"), &None));
        // The key left of X is Y there now, in the US layout it is still Z.
        assert_eq!(pc.key_at(0x0409, Klid(0xA000_0409), 0x2C), Some(b'Y'));
        assert_eq!(pc.key_at(0x0409, US, 0x2C), Some(b'Z'));
        take_off(&pc, &w).unwrap();
        assert_eq!(pc.list(), BEFORE);
        assert_eq!(pc.leftovers(), Vec::<String>::new());
    }

    #[test]
    fn the_same_again_asks_nobody() {
        let pc = MadeUp::new();
        let mut w = wanted();
        put_on(&pc, &mut w).unwrap();
        pc.decline(true);
        // Taken out of the list in Windows' settings: it goes back in.
        pc.switch_off(0x0409, Klid(0xA000_0409)).unwrap();
        put_on(&pc, &mut w).unwrap();
        assert_eq!(pc.list(), "de-DE: 00000407; en-US: 00000409 a0000409");
        // Another name is another layout, so Windows has to ask.
        w.name = "Mine".into();
        assert_eq!(put_on(&pc, &mut w).unwrap_err().code, Code::Declined);
        assert_eq!(pc.list(), "de-DE: 00000407; en-US: 00000409 a0000409");
        // So it does for one whose file an update of Windows left out.
        let file = pc.made().unwrap()[0].file.clone();
        pc.delete(Folder::Wow, &file).unwrap();
        assert_eq!(put_on(&pc, &mut wanted()).unwrap_err().code, Code::Declined);
    }

    #[test]
    fn a_change_takes_the_place_of_the_one_before() {
        let pc = MadeUp::new();
        let mut w = wanted();
        put_on(&pc, &mut w).unwrap();
        w.swaps = vec![Swap(0x1A, 0x1B)];
        put_on(&pc, &mut w).unwrap();
        assert_eq!(pc.list(), "de-DE: 00000407; en-US: 00000409 a0010409");
        assert_eq!(pc.made().unwrap().len(), 1, "the one before is gone");
        assert_eq!(pc.key_at(0x0409, Klid(0xA001_0409), 0x1A), pc.key_at(0x0409, US, 0x1B));
    }

    #[test]
    fn a_layout_stands_in_for_the_one_it_is_made_from() {
        let pc = MadeUp::new();
        let mut w = Wanted { instead: true, ..wanted() };
        put_on(&pc, &mut w).unwrap();
        assert_eq!(pc.list(), "de-DE: 00000407; en-US: a0000409");
        assert_eq!(w.took_out, Some(TookOut { language: "en-US".into(), layout: US }));
        // Changed, it still does, and what it stood in for is still known.
        w.swaps = vec![Swap(0x1A, 0x1B)];
        put_on(&pc, &mut w).unwrap();
        assert_eq!(pc.list(), "de-DE: 00000407; en-US: a0010409");
        assert!(w.took_out.is_some());
        // No longer in its place: that one comes back.
        w.instead = false;
        put_on(&pc, &mut w).unwrap();
        assert_eq!((pc.list().as_str(), &w.took_out), ("de-DE: 00000407; en-US: a0010409 00000409", &None));
        w.instead = true;
        put_on(&pc, &mut w).unwrap();
        // So it does when the layout is taken off, or made from another one.
        let mut other = Wanted { base: GERMAN, letters: Some(US), language: Some("de-DE".into()), ..w.clone() };
        put_on(&pc, &mut other).unwrap();
        assert_eq!(pc.list(), "de-DE: a0000407; en-US: 00000409");
        take_off(&pc, &other).unwrap();
        assert_eq!(pc.list(), BEFORE);
    }

    #[test]
    fn typing_goes_on_with_what_takes_a_layouts_place() {
        let pc = MadeUp::new();
        let mut w = wanted();
        pc.type_with(0x0407, GERMAN);
        put_on(&pc, &mut w).unwrap();
        assert_eq!(pc.in_use(), Some((0x0407, GERMAN)), "a new layout waits to be chosen");
        pc.type_with(0x0409, Klid(0xA000_0409));
        w.swaps = vec![Swap(0x1A, 0x1B)];
        put_on(&pc, &mut w).unwrap();
        assert_eq!(pc.in_use(), Some((0x0409, Klid(0xA001_0409))));
        take_off(&pc, &w).unwrap();
        assert_eq!(pc.in_use(), Some((0x0409, US)));
        // In the place of US: for whoever types with that too.
        put_on(&pc, &mut Wanted { instead: true, ..wanted() }).unwrap();
        assert_eq!(pc.in_use(), Some((0x0409, Klid(0xA000_0409))));
    }

    #[test]
    fn a_layout_nobody_had_is_not_put_back() {
        let pc = MadeUp::new();
        // Under German the US layout isn't in the list, so nothing stands in for it.
        let mut w = Wanted { instead: true, language: Some("de-DE".into()), ..wanted() };
        put_on(&pc, &mut w).unwrap();
        assert_eq!((pc.list().as_str(), &w.took_out), ("de-DE: 00000407 a0000409; en-US: 00000409", &None));
        take_off(&pc, &w).unwrap();
        assert_eq!(pc.list(), BEFORE);
    }

    #[test]
    fn no_language_is_left_without_a_keyboard() {
        let pc = MadeUp::new();
        let mut w = wanted();
        put_on(&pc, &mut w).unwrap();
        // The user took the US layout out themselves.
        pc.switch_off(0x0409, US).unwrap();
        // Under another language now: English gets the US layout.
        w.language = Some("de-DE".into());
        put_on(&pc, &mut w).unwrap();
        assert_eq!(pc.list(), "de-DE: 00000407 a0000409; en-US: 00000409");
        pc.switch_off(0x0407, GERMAN).unwrap();
        take_off(&pc, &w).unwrap();
        assert_eq!(pc.list(), "de-DE: 00000409; en-US: 00000409");
        // One that can be written another way needs none.
        put_on(&pc, &mut w).unwrap();
        pc.switch_off(0x0407, US).unwrap();
        pc.has_others("de-DE");
        take_off(&pc, &w).unwrap();
        assert_eq!(pc.list(), "de-DE: ; en-US: 00000409");
    }

    #[test]
    fn a_layout_windows_doesnt_load_leaves_the_list_as_it_was() {
        let pc = MadeUp::new();
        pc.fail("key_at");
        let mut w = Wanted { instead: true, ..wanted() };
        assert_eq!(put_on(&pc, &mut w).unwrap_err().code, Code::NotTaken);
        assert_eq!((pc.list().as_str(), &w.took_out), (BEFORE, &None));
        // It is on the PC all the same, and goes like any other.
        assert!(!pc.leftovers().is_empty());
        take_off(&pc, &w).unwrap();
        assert_eq!(pc.leftovers(), Vec::<String>::new());
    }

    #[test]
    fn a_job_that_fails_says_why_and_changes_no_list() {
        for (fails, code) in [("write System", Code::Failed), ("add_entry", Code::Failed)] {
            let pc = MadeUp::new();
            pc.fail(fails);
            assert_eq!(put_on(&pc, &mut wanted()).unwrap_err().code, code, "{fails}");
            assert_eq!(pc.list(), BEFORE);
        }
        let pc = MadeUp::new();
        let mut gone = Wanted { base: Klid(0x0000_040C), ..wanted() };
        assert_eq!(put_on(&pc, &mut gone).unwrap_err().code, Code::NoBase);
        // One that never ends isn't waited for for ever.
        pc.hang();
        assert_eq!(put_on(&pc, &mut wanted()).unwrap_err().code, Code::Failed);
        assert_eq!(pc.list(), BEFORE);
    }

    #[test]
    fn what_goes_out_comes_back_when_something_fails() {
        let pc = MadeUp::new();
        pc.fail("switch_off");
        let mut w = Wanted { instead: true, ..wanted() };
        assert_eq!(put_on(&pc, &mut w).unwrap_err().code, Code::Failed);
        assert!(pc.list().contains("en-US: 00000409"), "{}", pc.list());
        assert_eq!(w.took_out, None);
        pc.go_well();
        put_on(&pc, &mut w).unwrap();
        assert_eq!(pc.list(), "de-DE: 00000407; en-US: a0000409");
    }

    #[test]
    fn the_uninstaller_leaves_the_list_as_it_was() {
        let pc = MadeUp::new();
        let mut a = Wanted { instead: true, ..wanted() };
        put_on(&pc, &mut a).unwrap();
        let mut b = Wanted { id: "b2".into(), name: "German with US letters".into(), base: GERMAN, letters: Some(US), ..wanted() };
        put_on(&pc, &mut b).unwrap();
        assert_eq!(pc.list(), "de-DE: 00000407 a0000407; en-US: a0000409");
        switch_all_off(&pc, &[a.clone()]).unwrap();
        assert_eq!(pc.list(), BEFORE);
        // Without the settings, a language still gets the layout Candela's was made from.
        put_on(&pc, &mut a).unwrap();
        switch_all_off(&pc, &[]).unwrap();
        assert_eq!(pc.list(), BEFORE);
    }

    #[test]
    fn a_layout_another_account_uses_stays_on_the_pc() {
        let pc = MadeUp::new();
        let mut w = wanted();
        put_on(&pc, &mut w).unwrap();
        pc.another_account_has(Klid(0xA000_0409));
        // Changed: this account has the new one, the other keeps the one before.
        w.swaps = vec![Swap(0x1A, 0x1B)];
        assert_eq!(put_on(&pc, &mut w).unwrap_err().code, Code::StillUsed);
        assert_eq!(pc.list(), "de-DE: 00000407; en-US: 00000409 a0010409");
        assert_eq!(take_off(&pc, &w).unwrap_err().code, Code::StillUsed);
        assert_eq!(pc.list(), BEFORE);
        assert_eq!(pc.made().unwrap().len(), 1);
    }
}
