//! How the parts of Setup and the uninstaller that run with administrator rights
//! report back: their exit code. They show no window and write nothing in the
//! user's profile, so the code is all the part that started them hears; it turns
//! the code into the messages on its pages and points to their log, `setup.log` in
//! the program folder for all users.
//!
//! - `0`: done.
//! - `16` to `31`: a [`Failure`]: nothing was installed or uninstalled.
//! - `128` to `191`: done, with the [`Problems`] in the low six bits.
//! - Anything else ended it unexpectedly (`1`, or `101` for a panic).

use crate::removal;
use crate::words::{Said, problems, say, sentences, setup, uninstall};
use std::path::Path;

/// Why the part with administrator rights did nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Failure {
    /// It ran without administrator rights.
    NotElevated = 16,
    /// Windows didn't say where Program Files is.
    NoFolder = 17,
    /// The package in this setup is damaged.
    Damaged = 18,
    /// The files could not be put in place (and the old ones were put back).
    Files = 19,
    /// The uninstaller is not the one of the installation for all users.
    NotInstalled = 20,
    /// Another Setup or uninstaller is working on the installation for all users.
    Busy = 21,
    /// A manufacturer's package writes a device's firmware: Candela was left as it is.
    Firmware = 22,
}

const FAILURES: [Failure; 7] = [
    Failure::NotElevated,
    Failure::NoFolder,
    Failure::Damaged,
    Failure::Files,
    Failure::NotInstalled,
    Failure::Busy,
    Failure::Firmware,
];

/// What went wrong in a job that was still done: bits of the exit code.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Problems(u8);

impl Problems {
    /// The "Installed apps" entry could not be written (or deleted).
    pub const ENTRY: Self = Self(1);
    /// The Start-menu shortcuts for all users could not be created (or deleted).
    pub const SHORTCUTS: Self = Self(2);
    /// Installing: this account's login task could not be pointed at the folder.
    /// Uninstalling: some accounts' login tasks stay.
    pub const LOGIN_TASK: Self = Self(4);
    /// A Candela program from the folder kept running (another account's, say).
    pub const RUNNING: Self = Self(8);
    /// Uninstalling: some of Candela's game libraries (for Razer Chroma, Logitech or
    /// LightFX games) stay in Windows' system folders, or in the registry.
    pub const CHROMA: Self = Self(16);
    /// Uninstalling: files in use stay, and with them the entry and the
    /// uninstaller, for another try after a restart.
    pub const FILES_LEFT: Self = Self(32);

    const ALL: u8 = 63;

    pub fn insert(&mut self, other: Self) {
        self.0 |= other.0;
    }

    pub fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }
}

const PROBLEMS: u8 = 128;

/// How a part with administrator rights ended, read from its exit code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Done(Problems),
    Failed(Failure),
    /// A code it never gives: it ended unexpectedly.
    Unexpected(u32),
}

/// The exit code for `result`.
pub fn code(result: Result<Problems, Failure>) -> u8 {
    match result {
        Ok(p) if p.is_empty() => 0,
        Ok(p) => PROBLEMS | (p.0 & Problems::ALL),
        Err(f) => f as u8,
    }
}

/// Reads an exit code.
pub fn decode(code: u32) -> Outcome {
    if code == 0 {
        return Outcome::Done(Problems::default());
    }
    if let Some(f) = FAILURES.iter().find(|f| **f as u32 == code) {
        return Outcome::Failed(*f);
    }
    if (u32::from(PROBLEMS)..=u32::from(PROBLEMS | Problems::ALL)).contains(&code) {
        return Outcome::Done(Problems((code - u32::from(PROBLEMS)) as u8));
    }
    Outcome::Unexpected(code)
}

/// Why the part with administrator rights did nothing, in a sentence.
fn failure_text(failure: Failure, log: &Path) -> Said {
    say(match failure {
        Failure::NotElevated => &problems::PART_WITHOUT_RIGHTS,
        Failure::NoFolder => &problems::NO_PROGRAM_FILES,
        Failure::Damaged => &problems::PACKAGE_DAMAGED,
        Failure::Files => return say(&problems::FILES_KEPT).with("log", log),
        Failure::NotInstalled => &problems::WRONG_UNINSTALLER,
        Failure::Busy => &problems::BUSY,
        Failure::Firmware => &problems::FIRMWARE,
    })
}

/// Why an installation for all users failed (`Done` doesn't fail).
pub fn install_failure(outcome: Outcome, log: &Path) -> Option<Said> {
    match outcome {
        Outcome::Done(_) => None,
        Outcome::Failed(f) => Some(failure_text(f, log)),
        Outcome::Unexpected(code) => Some(say(&setup::PART_STOPPED).with("code", code).with("log", log)),
    }
}

/// The notes for an installation for all users that was done with `problems`.
pub fn install_notes(problems: Problems, dir: &Path, log: &Path) -> Vec<Said> {
    [
        (Problems::RUNNING, say(&setup::KEPT_RUNNING)),
        (Problems::ENTRY, say(&setup::ENTRY_FAILED_LOG).with("log", log)),
        (Problems::SHORTCUTS, say(&setup::SHORTCUTS_FAILED).with("dir", dir)),
        (Problems::LOGIN_TASK, say(&setup::TASK_NOT_MOVED)),
    ]
    .into_iter()
    .filter(|(problem, _)| problems.contains(*problem))
    .map(|(_, note)| note)
    .collect()
}

/// What the uninstaller's part for all users did, from its outcome: whether every
/// program file is gone, whether nothing at all was removed, and the notes.
/// `libraries`: the copies of Candela's game libraries that stay, as their starter
/// finds them.
pub fn uninstall_report(outcome: Outcome, dir: &Path, log: &Path, libraries: &[String]) -> (bool, bool, Vec<Said>) {
    let problems = match outcome {
        Outcome::Done(p) => p,
        Outcome::Failed(f) => {
            let stays = sentences(vec![failure_text(f, log), say(&uninstall::STAYS_INSTALLED)]);
            return (false, true, vec![stays]);
        }
        Outcome::Unexpected(code) => {
            let stopped = say(&uninstall::PART_STOPPED).with("code", code).with("log", log);
            return (false, false, vec![stopped]);
        }
    };
    let notes = [
        (Problems::FILES_LEFT, say(&uninstall::IN_USE_LOG).with("dir", dir).with("log", log)),
        (Problems::RUNNING, say(&uninstall::KEPT_RUNNING)),
        (Problems::ENTRY, say(&uninstall::ENTRY_STAYS)),
        (Problems::SHORTCUTS, say(&uninstall::SHORTCUTS_STAY)),
        (Problems::LOGIN_TASK, say(&uninstall::TASKS_STAY)),
        (Problems::CHROMA, removal::libraries_stay(libraries)),
    ]
    .into_iter()
    .filter(|(problem, _)| problems.contains(*problem))
    .map(|(_, note)| note)
    .collect();
    (!problems.contains(Problems::FILES_LEFT), false, notes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn every_problem() -> Vec<Problems> {
        vec![
            Problems::ENTRY,
            Problems::SHORTCUTS,
            Problems::LOGIN_TASK,
            Problems::RUNNING,
            Problems::CHROMA,
            Problems::FILES_LEFT,
        ]
    }

    #[test]
    fn codes_read_back_as_written() {
        assert_eq!(code(Ok(Problems::default())), 0);
        assert_eq!(decode(0), Outcome::Done(Problems::default()));
        for f in FAILURES {
            let c = code(Err(f));
            assert!((16..32).contains(&c), "{f:?}");
            assert_eq!(decode(u32::from(c)), Outcome::Failed(f));
        }
        let mut all = Problems::default();
        for p in every_problem() {
            let c = code(Ok(p));
            assert!((128..192).contains(&c), "{p:?}");
            assert_eq!(decode(u32::from(c)), Outcome::Done(p));
            all.insert(p);
        }
        assert_eq!(code(Ok(all)), 191);
        assert_eq!(decode(191), Outcome::Done(all));
        assert!(every_problem().iter().all(|p| all.contains(*p)));
    }

    #[test]
    fn other_codes_are_unexpected_ends() {
        // A plain failure, a panic, a crash, and codes Setup itself uses.
        for c in [1, 2, 3, 15, 23, 64, 101, 127, 192, 255, 0xC000_0005] {
            assert_eq!(decode(c), Outcome::Unexpected(c), "{c}");
        }
    }

    #[test]
    fn the_starter_explains_each_outcome() {
        let dir = Path::new(r"C:\Program Files\Candela");
        let log = dir.join("setup.log");
        assert_eq!(install_failure(Outcome::Done(Problems::ENTRY), &log), None);
        for f in FAILURES {
            let text = install_failure(Outcome::Failed(f), &log).unwrap();
            assert!(!text.to_string().is_empty(), "{f:?}");
        }
        assert!(
            install_failure(Outcome::Failed(Failure::Files), &log)
                .unwrap()
                .to_string()
                .contains("setup.log")
        );
        let text = install_failure(Outcome::Unexpected(101), &log).unwrap().to_string();
        assert!(text.contains("101") && text.contains("setup.log"), "{text}");

        assert!(install_notes(Problems::default(), dir, &log).is_empty());
        let mut all = Problems::default();
        for p in [
            Problems::ENTRY,
            Problems::SHORTCUTS,
            Problems::LOGIN_TASK,
            Problems::RUNNING,
        ] {
            assert_eq!(install_notes(p, dir, &log).len(), 1, "{p:?}");
            all.insert(p);
        }
        assert_eq!(install_notes(all, dir, &log).len(), 4);
    }

    #[test]
    fn the_uninstaller_tells_complete_from_partial() {
        let dir = Path::new(r"C:\Program Files\Candela");
        let log = dir.join("setup.log");
        let (complete, nothing, notes) =
            uninstall_report(Outcome::Done(Problems::default()), dir, &log, &[]);
        assert!(complete && !nothing && notes.is_empty());
        // Files in use: partly uninstalled, try again after a restart.
        let (complete, nothing, notes) =
            uninstall_report(Outcome::Done(Problems::FILES_LEFT), dir, &log, &[]);
        assert!(!complete && !nothing);
        let note = notes[0].to_string();
        assert!(note.contains("Restart") && note.contains("setup.log"));
        // The game libraries name their files.
        let stays = [r"C:\Windows\System32\RzChromaSDK64.dll".to_string()];
        let (complete, _, notes) =
            uninstall_report(Outcome::Done(Problems::CHROMA), dir, &log, &stays);
        assert!(complete && notes[0].to_string().contains("RzChromaSDK64.dll"));
        // Without files, it is the registry entry that stays.
        let (_, _, notes) = uninstall_report(Outcome::Done(Problems::CHROMA), dir, &log, &[]);
        assert!(notes[0].to_string().contains("registry"), "{notes:?}");
        // A failure removed nothing.
        for f in FAILURES {
            let (complete, nothing, notes) =
                uninstall_report(Outcome::Failed(f), dir, &log, &[]);
            assert!(!complete && nothing && notes.len() == 1, "{f:?}");
        }
        // An unexpected end may have removed some of it.
        let (complete, nothing, notes) =
            uninstall_report(Outcome::Unexpected(101), dir, &log, &[]);
        assert!(!complete && !nothing && notes[0].to_string().contains("101"));
        let (_, _, notes) = uninstall_report(decode(191), dir, &log, &stays);
        assert_eq!(notes.len(), 6);
    }
}
