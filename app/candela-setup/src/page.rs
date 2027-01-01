//! What the pages of Setup's window say (`win/window.rs` shows them): the options for
//! what is installed and chosen, the heading while it works, and how it ended. Plain
//! functions, so every page is tested in every language on every platform.

use crate::scope::{Existing, Found, Job};
use crate::version;
use crate::words::{Lang, Said, Text, paragraphs, say, sentences, setup};
use std::cmp::Ordering;
use std::path::{Path, PathBuf};

/// The options page for one state of its checkbox.
pub struct Options {
    pub heading: Said,
    /// What stands over the folder.
    pub label: Text,
    /// The button that starts it.
    pub button: Said,
    /// Under the options; an empty one says nothing.
    pub note: Said,
    /// The folder can be typed and browsed for.
    pub editable: bool,
}

/// What an installation did.
pub struct Done {
    /// Candela ran from the folder before Setup stopped it.
    pub ran: bool,
    pub heading: Text,
    pub dir: PathBuf,
    pub all_users: bool,
    /// The account's own copy that was moved to all users.
    pub moved_from: Option<PathBuf>,
    /// `candela install --user` set up starting with Windows.
    pub autostart: bool,
    pub notes: Vec<Said>,
}

fn nothing() -> Said {
    "".into()
}

/// "Candela 0.1.14", or "Candela" when its version isn't known.
fn named(version: Option<&str>) -> String {
    version.map_or_else(|| "Candela".to_string(), |v| format!("Candela {v}"))
}

/// The options page of a Setup with version `new`; `all`: for all users is chosen.
pub fn options(new: &str, all: bool, found: &Found) -> Options {
    let install = |note: Said, editable: bool| Options {
        heading: say(&setup::INSTALL_HEADING).with("version", new),
        label: setup::FOLDER,
        button: setup::INSTALL.into(),
        note,
        editable,
    };
    let update = |copy: &Existing, here: &Text| {
        let old = copy.version.as_deref();
        let (heading, button, what) = match old.and_then(|o| version::compare(new, o)) {
            Some(Ordering::Equal) => (setup::REINSTALL_HEADING, say(&setup::REINSTALL), say(&setup::REPLACES)),
            Some(Ordering::Less) => (
                setup::INSTALL_HEADING,
                say(&setup::INSTALL_OLDER).with("version", new),
                say(&setup::NEWER).with("version", new),
            ),
            _ => (setup::UPDATE_HEADING, say(&setup::UPDATE), say(&setup::REPLACES)),
        };
        Options {
            heading: say(&heading).with("version", new),
            label: setup::FOLDER_IS,
            button,
            note: sentences(vec![say(here).with("name", named(old)), what]),
            editable: false,
        }
    };
    match (all, &found.user, &found.all_users) {
        (true, Some(mine), _) => Options {
            heading: setup::MOVE_HEADING.into(),
            label: setup::FOLDER_MOVE,
            button: setup::MOVE.into(),
            note: say(&setup::MOVES).with("dir", &mine.dir),
            editable: false,
        },
        (true, None, Some(theirs)) => update(theirs, &setup::HERE_ALL),
        (true, None, None) => install(nothing(), false),
        (false, Some(mine), _) => update(mine, &setup::HERE),
        (false, None, _) => install(setup::ONLY_YOU.into(), true),
    }
}

/// The heading while it works on `job`.
pub fn working(job: Job, found: &Found) -> Text {
    match job {
        Job::User if found.user.is_some() => setup::UPDATING,
        Job::User => setup::INSTALLING,
        Job::AllUsers { move_from_user: true } => setup::MOVING,
        Job::AllUsers { .. } if found.all_users.is_some() => setup::UPDATING,
        Job::AllUsers { .. } => setup::INSTALLING_FOR_ALL,
    }
}

/// The last page's text after `done`; `will_open`: its "Open Candela now" box is
/// offered.
pub fn finished(version: &str, done: &Done, will_open: bool) -> Said {
    let mut parts = vec![say(&setup::IS_IN).with("version", version).with("dir", &done.dir)];
    if let Some(old) = &done.moved_from {
        parts.push(say(&setup::OWN_REMOVED).with("dir", old));
    }
    let next: Vec<Said> = [
        (done.autostart, setup::STARTS),
        (!will_open, setup::OPEN_FROM_MENU),
        (done.all_users, setup::OTHERS),
    ]
    .into_iter()
    .filter(|(say_it, _)| *say_it)
    .map(|(_, text)| text.into())
    .collect();
    if !next.is_empty() {
        parts.push(sentences(next));
    }
    parts.extend(done.notes.iter().cloned());
    paragraphs(parts)
}

/// The last page's text when installing failed with `error`, with where Setup's logs
/// are.
pub fn failed(error: &Said, logs: &[PathBuf]) -> Said {
    let mut parts = vec![error.clone()];
    match logs {
        [] => {}
        [log] => parts.push(say(&setup::LOG).with("log", log)),
        [log, other, ..] => parts.push(say(&setup::LOGS).with("log", log).with("other", other)),
    }
    paragraphs(parts)
}

/// Every way the pages can go for what is installed and may be done: what the
/// window has to have room for.
pub struct Ways {
    pub options: Vec<Options>,
    pub headings: Vec<Said>,
    /// How it usually ends: without notes, or declined at Windows' prompt.
    pub results: Vec<Said>,
}

/// The ways for `jobs`, with this account's folder and the one for all users.
pub fn ways(new: &str, jobs: &[Job], found: &Found, user: Option<&Path>, all_users: Option<&Path>) -> Ways {
    let headings = vec![setup::NOT_INSTALLED.into(), setup::TERMS_HEADING.into()];
    let mut ways = Ways { options: Vec::new(), headings, results: Vec::new() };
    for job in jobs {
        let all = matches!(job, Job::AllUsers { .. });
        let options = options(new, all, found);
        ways.headings.extend([options.heading.clone(), working(*job, found).into()]);
        ways.headings.extend([setup::INSTALLED, setup::UPDATED].map(Said::from));
        ways.options.push(options);
        let moved = found.user.as_ref().filter(|_| *job == Job::AllUsers { move_from_user: true });
        let done = Done {
            ran: false,
            heading: setup::INSTALLED,
            dir: (if all { all_users } else { user }).unwrap_or(Path::new("")).to_path_buf(),
            all_users: all,
            moved_from: moved.map(|m| m.dir.clone()),
            autostart: true,
            notes: Vec::new(),
        };
        ways.results.push(finished(new, &done, false));
        if all {
            ways.headings.push(setup::INSTALLED_FOR_ALL.into());
            let mut declined = vec![say(&setup::DECLINED)];
            declined.extend(moved.map(|m| say(&setup::OWN_STAYS).with("dir", &m.dir)));
            ways.results.push(sentences(declined));
        }
    }
    ways
}

/// What installing Candela means accepting: the terms in `lang`, then the licence.
pub fn terms(lang: Lang) -> String {
    format!("{}\n\n\n{}", lang.of_text(&setup::TERMS_TEXT), flowing(include_str!("../../../LICENSE")))
}

/// `text` with each paragraph on one line, for a box that breaks the lines itself.
fn flowing(text: &str) -> String {
    let mut out = String::new();
    for line in text.lines().map(str::trim) {
        if line.is_empty() {
            if !out.is_empty() && !out.ends_with("\n\n") {
                out.push_str("\n\n");
            }
            continue;
        }
        if !out.is_empty() && !out.ends_with('\n') {
            out.push(' ');
        }
        out.push_str(line);
    }
    out.trim_end().to_string()
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::scope::{Scope, choices};

    pub const MINE: &str = r"C:\Users\Robin\AppData\Local\Programs\Candela";
    pub const THEIRS: &str = r"C:\Program Files\Candela";
    pub const NEW: &str = "0.2.0-beta.12";

    fn copy(dir: &str, version: Option<&str>, scope: Scope) -> Option<Existing> {
        Some(Existing { dir: dir.into(), version: version.map(str::to_string), scope })
    }

    /// What may be installed when Setup starts, each with what can be done then.
    pub fn states() -> Vec<(Found, Vec<Job>)> {
        let versions = [Some("0.1.14"), Some(NEW), Some("0.2.0"), None];
        let mut found = vec![Found::default()];
        for v in versions {
            let (mine, theirs) = (copy(MINE, v, Scope::User), copy(THEIRS, v, Scope::AllUsers));
            found.push(Found { user: mine.clone(), all_users: None });
            found.push(Found { user: None, all_users: theirs.clone() });
            found.push(Found { user: mine, all_users: theirs });
        }
        found
            .into_iter()
            .map(|f| {
                let jobs = choices(f.user.is_some(), f.all_users.is_some(), false, true);
                (f, jobs)
            })
            .collect()
    }

    #[test]
    fn the_terms_have_the_whole_licence_after_them() {
        let words = |t: &str| t.split_whitespace().collect::<Vec<_>>().join(" ");
        let licence = words(include_str!("../../../LICENSE"));
        for lang in Lang::ALL {
            let text = terms(lang);
            let (own, theirs) = text.split_once("\n\n\n").unwrap();
            assert_eq!(own, lang.of_text(&setup::TERMS_TEXT));
            assert_eq!(words(theirs), licence);
            // The sections the terms name are there, each paragraph on a line of its own.
            assert!(theirs.contains("\n\n7. Disclaimer of Warranty. Unless required by applicable law or agreed to in"));
            assert!(theirs.contains("\n\n8. Limitation of Liability. In no event"));
            assert!(!theirs.contains('\r') && !theirs.replace("\n\n", "").contains('\n'));
        }
    }

    #[test]
    fn the_options_say_what_happens() {
        let said = |f: &Found, all: bool| {
            let o = options(NEW, all, f);
            (o.heading.to_string(), o.button.to_string(), o.note.to_string(), o.editable)
        };
        let none = Found::default();
        let (heading, button, note, editable) = said(&none, false);
        assert_eq!((heading.as_str(), button.as_str(), editable), ("Install Candela 0.2.0-beta.12", "&Install", true));
        assert!(note.contains("without administrator rights"));
        assert_eq!(said(&none, true).2, "");
        // An older one is updated, the same one put there again, a newer one replaced.
        for (old, heading, button, note) in [
            (Some("0.1.14"), "Update Candela to 0.2.0-beta.12", "&Update", "Candela 0.1.14 is installed here. Setup replaces"),
            (Some(NEW), "Reinstall Candela 0.2.0-beta.12", "&Reinstall", "your settings stay as they are."),
            (Some("0.2.0"), "Install Candela 0.2.0-beta.12", "&Install 0.2.0-beta.12", "That is newer than this setup"),
            (None, "Update Candela to 0.2.0-beta.12", "&Update", "Candela is installed here."),
        ] {
            let found = Found { user: copy(MINE, old, Scope::User), all_users: None };
            let is = said(&found, false);
            assert_eq!((is.0.as_str(), is.1.as_str(), is.3), (heading, button, false));
            assert!(is.2.contains(note), "{is:?}");
            // For all users the account's own copy moves there.
            let moves = said(&found, true);
            assert_eq!(moves.1, "&Move");
            assert!(moves.2.contains(MINE) && moves.2.contains("Your settings stay"), "{moves:?}");
        }
    }

    #[test]
    fn the_end_says_where_it_is_and_what_is_next() {
        let mut done = Done {
            ran: false,
            heading: setup::INSTALLED,
            dir: MINE.into(),
            all_users: false,
            moved_from: None,
            autostart: true,
            notes: Vec::new(),
        };
        let text = finished(NEW, &done, true).to_string();
        assert_eq!(text, format!("Candela {NEW} is in:\n{MINE}\n\nIt starts when you sign in to Windows."));
        done = Done { dir: THEIRS.into(), all_users: true, moved_from: Some(MINE.into()), autostart: false, ..done };
        done.notes = vec!["a note".into()];
        let text = finished(NEW, &done, false);
        let english = text.to_string();
        assert!(english.contains(&format!("Your own copy in {MINE} was removed; your settings stay.")), "{english}");
        assert!(english.contains("Open it from the Start menu: Candela. Other Windows accounts"), "{english}");
        assert!(english.ends_with("\n\na note"), "{english}");
        for lang in Lang::ALL {
            assert_eq!(text.to(lang).split("\n\n").count(), 4, "{lang:?}");
        }
        let why: Said = "no".into();
        assert_eq!(failed(&why, &[]).to_string(), "no");
        assert_eq!(failed(&why, &["a".into()]).to_string(), "no\n\nSetup's log: a");
        assert_eq!(failed(&why, &["a".into(), "b".into()]).to_string(), "no\n\nSetup's logs: a and b");
    }
}
