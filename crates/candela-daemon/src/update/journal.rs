//! The journal of an update's file swap: `update-journal.json` in the program
//! folder, which says what the update put in place and where the files it replaced
//! went (`<name>.old`). It is written before the first file moves and kept until the
//! new version has shown that it works, so that a swap cut short (a power cut, a
//! crash) is undone at the next start and the old version can be put back when the
//! new one fails (see `trial.rs`). After a failed version it stays as the record of
//! which version that was, so the updater doesn't install it again on its own.

use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// The journal in the program folder.
pub const FILE: &str = "update-journal.json";
/// The journal while one process works on it (see [`claim`]).
const BUSY: &str = "update-journal.busy";
/// A new journal, before it replaced the old one, as earlier builds wrote it (now a
/// temporary file of each write's own: see [`write`]). No package may bring it.
const NEW: &str = "update-journal.new";
/// Temporary files of journal writes that ended without cleaning up are this old
/// before a start removes them.
const STALE: std::time::Duration = std::time::Duration::from_secs(600);

/// Whether `name` is one of the journal's files, which no package may bring.
pub fn is_journal(name: &str) -> bool {
    [FILE, BUSY, NEW]
        .iter()
        .any(|n| n.eq_ignore_ascii_case(name))
}

/// What an update did to the program folder.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Journal {
    /// The version the update replaced.
    pub from: String,
    /// The version it put in place.
    pub to: String,
    #[serde(flatten)]
    pub phase: Phase,
    /// Every file the update put into the folder, in the order it did.
    pub files: Vec<Moved>,
}

/// One file of an update.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Moved {
    /// Its name in the program folder.
    pub name: String,
    /// The name the file it replaced got (`candela.exe.old`), in the same folder;
    /// `None` when the update added the file.
    pub aside: Option<String>,
}

/// How far the update is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "phase", rename_all = "snake_case")]
pub enum Phase {
    /// The files are being swapped. Found at a start, the swap was cut short.
    Swapping,
    /// Swapped in: the new version has started `starts` times without showing yet
    /// that it works.
    Trial { starts: u32 },
    /// The new version didn't work (`reason`), so the old files were put back.
    RolledBack { reason: String },
}

impl Journal {
    /// The name the update gave the replaced copy of file `name`.
    pub fn aside_of(&self, name: &str) -> Option<&str> {
        self.files
            .iter()
            .find(|m| m.name.eq_ignore_ascii_case(name))
            .and_then(|m| m.aside.as_deref())
    }
}

fn read(path: &Path) -> Option<Journal> {
    let text = fs::read(path).ok()?;
    match serde_json::from_slice(&text) {
        Ok(j) => Some(j),
        Err(e) => {
            tracing::warn!("{} is unreadable ({e}); it is ignored", path.display());
            None
        }
    }
}

/// Writes `journal` as `FILE` through the one writer of Candela's files: a
/// temporary file of its own, flushed to disk, then renamed over the old journal,
/// so a reader never sees half of it (and with administrator rights never through a
/// link; see `candela_games::files`).
fn write(dir: &Path, journal: &Journal) -> io::Result<()> {
    let bytes = serde_json::to_vec_pretty(journal).map_err(io::Error::other)?;
    candela_games::files::write(&dir.join(FILE), &bytes)
}

/// The journal of `dir`, if there is one (not while a process holds it).
pub fn load(dir: &Path) -> Option<Journal> {
    read(&dir.join(FILE))
}

/// At the service's start, when no other process can be working on the journal:
/// a claim left by a process that ended while holding it becomes the journal again,
/// and temporary files of writes cut short go.
pub fn recover(dir: &Path) {
    candela_core::files::remove_stale_temporaries(&dir.join(FILE), STALE);
    let (file, busy) = (dir.join(FILE), dir.join(BUSY));
    if !busy.exists() {
        return;
    }
    if file.exists() {
        // Written back already; only the claim's removal was missed.
        let _ = fs::remove_file(&busy);
    } else {
        let _ = fs::rename(&busy, &file);
    }
}

/// Writes the journal of `dir`.
pub fn save(dir: &Path, journal: &Journal) -> io::Result<()> {
    write(dir, journal)
}

/// Deletes the journal of `dir`.
pub fn remove(dir: &Path) {
    let _ = fs::remove_file(dir.join(FILE));
}

/// What a process watching a trial sees of the journal, without taking it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seen {
    /// It still says trial for the update from `from` to `to`.
    Trial,
    /// Another process holds it now: confirming the update or rolling it back.
    Busy,
    /// Settled: confirmed (no journal), rolled back, or another update's.
    Settled,
}

/// [`Seen`] for the update from `from` to `to` in `dir`.
pub fn peek(dir: &Path, from: &str, to: &str) -> Seen {
    if dir.join(BUSY).exists() && !dir.join(FILE).exists() {
        return Seen::Busy;
    }
    match read(&dir.join(FILE)) {
        Some(j) if matches!(j.phase, Phase::Trial { .. }) && j.from == from && j.to == to => {
            Seen::Trial
        }
        _ => Seen::Settled,
    }
}

/// The journal, taken for this process alone: renamed to `update-journal.busy`
/// until the claim ends. Of the processes that may act on an update (the new
/// version, the helper watching it, a later start) only the one holding the claim
/// may confirm it or roll it back.
pub struct Claim {
    dir: PathBuf,
    pub journal: Journal,
}

/// Takes the journal of `dir`; `None` when there is none or another process has it.
pub fn claim(dir: &Path) -> Option<Claim> {
    let busy = dir.join(BUSY);
    fs::rename(dir.join(FILE), &busy).ok()?;
    match read(&busy) {
        Some(journal) => Some(Claim {
            dir: dir.to_path_buf(),
            journal,
        }),
        None => {
            let _ = fs::remove_file(&busy);
            None
        }
    }
}

impl Claim {
    /// Puts the journal back as it was.
    pub fn release(self) {
        let _ = fs::rename(self.dir.join(BUSY), self.dir.join(FILE));
    }

    /// Ends the claim with `journal` as the folder's journal.
    pub fn put(self, journal: &Journal) -> io::Result<()> {
        write(&self.dir, journal)?;
        let _ = fs::remove_file(self.dir.join(BUSY));
        Ok(())
    }

    /// Ends the claim and the journal: the update is settled.
    pub fn finish(self) {
        let _ = fs::remove_file(self.dir.join(BUSY));
    }
}

/// Where to move file `name` aside to: `<name>.old`, or while an older one can't be
/// deleted (a program, such as the tray app, still runs from it) `<name>.1.old` and
/// so on, so a second update doesn't fail on the first one's leftovers. `None` when
/// a hundred of them are stuck.
pub fn aside_name(dir: &Path, name: &str) -> Option<PathBuf> {
    std::iter::once(dir.join(format!("{name}.old")))
        .chain((1..100).map(|n| dir.join(format!("{name}.{n}.old"))))
        .find(|path| {
            let _ = fs::remove_file(path);
            !path.exists()
        })
}

/// A name for a file that has to make way while it can't be deleted (a running
/// program): `<name>.<tag>.old`, `<name>.<tag>.1.old`, ..., never one that exists,
/// so no other `.old` file (such as the one being put back) is touched. The next
/// start deletes it like any `.old` file.
fn spare_name(dir: &Path, name: &str, tag: &str) -> Option<PathBuf> {
    std::iter::once(dir.join(format!("{name}.{tag}.old")))
        .chain((1..100).map(|n| dir.join(format!("{name}.{tag}.{n}.old"))))
        .find(|path| !path.exists())
}

/// Removes `path` from its folder: deleted, or (Windows keeps running programs'
/// files) renamed to a spare `.old` name.
fn make_way(dir: &Path, name: &str) -> Result<(), String> {
    let path = dir.join(name);
    if !path.exists() {
        return Ok(());
    }
    if fs::remove_file(&path).is_ok() {
        return Ok(());
    }
    let spare = spare_name(dir, name, "failed")
        .ok_or_else(|| format!("{} can't be moved away", path.display()))?;
    fs::rename(&path, &spare).map_err(|e| format!("{} can't be moved away: {e}", path.display()))
}

/// Swaps unpacked `files` (name, path of the unpacked file) into `dir`, an update
/// from version `from` to `to`. The journal is written first (phase swapping); then
/// each current file is renamed to `<name>.old` (Windows allows renaming a running
/// program, not replacing it) and the new one moved in. On any failure everything
/// already swapped is put back and the journal goes. Returns the journal, still in
/// phase swapping: what comes next is the caller's to say.
pub fn swap_in(
    files: &[(String, PathBuf)],
    dir: &Path,
    from: &str,
    to: &str,
) -> Result<Journal, String> {
    let mut moved = Vec::with_capacity(files.len());
    for (name, _) in files {
        let aside = if dir.join(name).exists() {
            let path = aside_name(dir, name).ok_or_else(|| {
                format!(
                    "{} has too many leftovers of earlier updates",
                    dir.join(name).display()
                )
            })?;
            Some(
                path.file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default(),
            )
        } else {
            None
        };
        moved.push(Moved {
            name: name.clone(),
            aside,
        });
    }
    let journal = Journal {
        from: from.to_string(),
        to: to.to_string(),
        phase: Phase::Swapping,
        files: moved,
    };
    save(dir, &journal).map_err(|e| format!("{}: {e}", dir.join(FILE).display()))?;
    for ((name, staged), m) in files.iter().zip(&journal.files) {
        let target = dir.join(name);
        let step = match &m.aside {
            Some(aside) => fs::rename(&target, dir.join(aside))
                .map_err(|e| format!("{} could not be moved aside: {e}", target.display())),
            None => Ok(()),
        }
        .and_then(|()| {
            fs::rename(staged, &target)
                .map_err(|e| format!("{} could not be replaced: {e}", target.display()))
        });
        if let Err(e) = step {
            match roll_back(dir, &journal) {
                Ok(()) => remove(dir),
                // The journal stays, so the next start finishes putting them back.
                Err(more) => tracing::warn!("putting back the files after a failed update: {more}"),
            }
            return Err(e);
        }
    }
    // The new names on the disk before the caller writes what comes next (the
    // trial's journal): the files' bytes are there already (see `durable.rs`).
    super::durable::sync_moved_in(dir, files.iter().map(|(name, _)| name.as_str()));
    Ok(journal)
}

/// Puts back what `journal` swapped in `dir`: each new file goes (or, while a
/// program still runs from it, is renamed to `<name>.failed.old` for the next start
/// to delete) and the file it replaced returns; files the update added go. Safe to
/// repeat. A file whose `.old` copy isn't there was never moved (a swap cut short)
/// or is back already, and stays as it is. In phase trial every replaced file must
/// still have its copy, or nothing is touched: then the folder changed since (a
/// newer installation), and putting back some of the files would mix two versions.
pub fn roll_back(dir: &Path, journal: &Journal) -> Result<(), String> {
    if matches!(journal.phase, Phase::Trial { .. })
        && let Some(missing) = journal
            .files
            .iter()
            .filter_map(|m| m.aside.as_deref())
            .find(|aside| !dir.join(aside).exists())
    {
        return Err(format!(
            "{} is gone, so Candela {} can't be put back",
            dir.join(missing).display(),
            journal.from
        ));
    }
    let mut errors = Vec::new();
    for m in journal.files.iter().rev() {
        let result = match &m.aside {
            Some(aside) => {
                let aside = dir.join(aside);
                if !aside.exists() {
                    continue;
                }
                make_way(dir, &m.name).and_then(|()| {
                    fs::rename(&aside, dir.join(&m.name))
                        .map_err(|e| format!("{} could not be put back: {e}", aside.display()))
                })
            }
            None => make_way(dir, &m.name),
        };
        if let Err(e) = result {
            errors.push(e);
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("; "))
    }
}

/// Deletes the copies `journal` kept of the replaced files, now that the update is
/// settled. Copies still in use (a program running from one) stay for the next
/// start. Returns how many are left.
pub fn delete_asides(dir: &Path, journal: &Journal) -> usize {
    journal
        .files
        .iter()
        .filter_map(|m| m.aside.as_deref())
        .map(|aside| dir.join(aside))
        .filter(|path| fs::remove_file(path).is_err() && path.exists())
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("candela-journal-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("staged")).unwrap();
        dir
    }

    /// A program folder with version 1 of `a` and `b`, and version 2 of `a`, `b`
    /// and the new `c` unpacked.
    fn folder(name: &str) -> (PathBuf, Vec<(String, PathBuf)>) {
        let dir = temp_dir(name);
        let staged = dir.join("staged");
        for f in ["a", "b"] {
            fs::write(dir.join(f), format!("{f}1")).unwrap();
        }
        let files = ["a", "b", "c"]
            .iter()
            .map(|f| {
                fs::write(staged.join(f), format!("{f}2")).unwrap();
                (f.to_string(), staged.join(f))
            })
            .collect();
        (dir, files)
    }

    fn contents(dir: &Path, name: &str) -> Option<String> {
        fs::read_to_string(dir.join(name)).ok()
    }

    #[test]
    fn a_swap_is_written_down_before_any_file_moves() {
        let (dir, files) = folder("swap");
        let j = swap_in(&files, &dir, "1.0.0", "2.0.0").unwrap();
        assert_eq!(j.phase, Phase::Swapping);
        assert_eq!(
            j.files,
            vec![
                Moved {
                    name: "a".into(),
                    aside: Some("a.old".into())
                },
                Moved {
                    name: "b".into(),
                    aside: Some("b.old".into())
                },
                Moved {
                    name: "c".into(),
                    aside: None
                },
            ]
        );
        assert_eq!(load(&dir), Some(j.clone()), "on disk");
        assert_eq!(
            j.aside_of("A"),
            Some("a.old"),
            "names ignore case, as on Windows"
        );
        for f in ["a", "b", "c"] {
            assert_eq!(contents(&dir, f).unwrap(), format!("{f}2"));
        }
        assert_eq!(contents(&dir, "a.old").as_deref(), Some("a1"));

        // Put back: the old files return and the added one goes.
        roll_back(&dir, &j).unwrap();
        assert_eq!(
            (contents(&dir, "a").unwrap(), contents(&dir, "b").unwrap()),
            ("a1".into(), "b1".into())
        );
        assert!(!dir.join("c").exists() && !dir.join("a.old").exists());
        roll_back(&dir, &j).unwrap();
        assert_eq!(
            contents(&dir, "a").as_deref(),
            Some("a1"),
            "repeating changes nothing"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_failed_swap_puts_everything_back_and_leaves_no_journal() {
        let (dir, mut files) = folder("failed-swap");
        files[2].1 = dir.join("staged").join("missing");
        assert!(
            swap_in(&files, &dir, "1.0.0", "2.0.0")
                .unwrap_err()
                .contains("could not be replaced")
        );
        assert_eq!(
            (contents(&dir, "a").unwrap(), contents(&dir, "b").unwrap()),
            ("a1".into(), "b1".into())
        );
        assert!(!dir.join("c").exists() && !dir.join("a.old").exists() && load(&dir).is_none());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_swap_cut_short_at_any_step_is_undone() {
        // Each step of the swap of `a` and `b`, as a power cut would leave it.
        let steps: [&[(&str, &str)]; 4] = [
            &[("a", "a1"), ("b", "b1")],                  // nothing moved yet
            &[("a.old", "a1"), ("b", "b1")],              // a moved aside
            &[("a.old", "a1"), ("a", "a2"), ("b", "b1")], // a swapped
            &[
                ("a.old", "a1"),
                ("a", "a2"),
                ("b.old", "b1"),
                ("b", "b2"),
                ("c", "c2"),
            ], // all of it
        ];
        for (i, files) in steps.iter().enumerate() {
            let dir = temp_dir(&format!("cut-{i}"));
            for (name, text) in *files {
                fs::write(dir.join(name), text).unwrap();
            }
            let journal = Journal {
                from: "1.0.0".into(),
                to: "2.0.0".into(),
                phase: Phase::Swapping,
                files: vec![
                    Moved {
                        name: "a".into(),
                        aside: Some("a.old".into()),
                    },
                    Moved {
                        name: "b".into(),
                        aside: Some("b.old".into()),
                    },
                    Moved {
                        name: "c".into(),
                        aside: None,
                    },
                ],
            };
            roll_back(&dir, &journal).unwrap();
            assert_eq!(contents(&dir, "a").as_deref(), Some("a1"), "step {i}");
            assert_eq!(contents(&dir, "b").as_deref(), Some("b1"), "step {i}");
            assert!(
                !dir.join("c").exists()
                    && !dir.join("a.old").exists()
                    && !dir.join("b.old").exists(),
                "step {i}"
            );
            let _ = fs::remove_dir_all(&dir);
        }
    }

    #[test]
    fn a_file_in_use_makes_way_under_a_spare_name() {
        let (dir, files) = folder("in-use");
        let j = swap_in(&files, &dir, "1.0.0", "2.0.0").unwrap();
        // The new `a` can't be deleted (here: a folder, as a running program's file
        // is on Windows); it is renamed, never over the copy being put back.
        fs::remove_file(dir.join("a")).unwrap();
        fs::create_dir_all(dir.join("a").join("busy")).unwrap();
        roll_back(&dir, &j).unwrap();
        assert_eq!(contents(&dir, "a").as_deref(), Some("a1"));
        assert!(dir.join("a.failed.old").join("busy").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_trial_is_rolled_back_only_with_every_old_file_there() {
        let (dir, files) = folder("stale");
        let mut j = swap_in(&files, &dir, "1.0.0", "2.0.0").unwrap();
        j.phase = Phase::Trial { starts: 1 };
        fs::remove_file(dir.join("b.old")).unwrap();
        let err = roll_back(&dir, &j).unwrap_err();
        assert!(err.contains("b.old") && err.contains("1.0.0"), "{err}");
        assert_eq!(
            contents(&dir, "a").as_deref(),
            Some("a2"),
            "nothing was touched"
        );
        assert!(dir.join("c").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_one_process_holds_the_journal() {
        let (dir, files) = folder("claim");
        let mut j = swap_in(&files, &dir, "1.0.0", "2.0.0").unwrap();
        j.phase = Phase::Trial { starts: 1 };
        save(&dir, &j).unwrap();
        assert_eq!(peek(&dir, "1.0.0", "2.0.0"), Seen::Trial);
        assert_eq!(
            peek(&dir, "1.0.0", "3.0.0"),
            Seen::Settled,
            "another update"
        );

        let c = claim(&dir).unwrap();
        assert_eq!(c.journal, j);
        assert!(claim(&dir).is_none(), "taken");
        assert_eq!(peek(&dir, "1.0.0", "2.0.0"), Seen::Busy);
        c.release();
        assert_eq!(peek(&dir, "1.0.0", "2.0.0"), Seen::Trial, "given back");

        let c = claim(&dir).unwrap();
        let rolled = Journal {
            phase: Phase::RolledBack {
                reason: "it crashed".into(),
            },
            ..j.clone()
        };
        c.put(&rolled).unwrap();
        assert_eq!(load(&dir), Some(rolled));
        assert_eq!(peek(&dir, "1.0.0", "2.0.0"), Seen::Settled);

        claim(&dir).unwrap().finish();
        assert!(load(&dir).is_none() && claim(&dir).is_none());
        assert_eq!(peek(&dir, "1.0.0", "2.0.0"), Seen::Settled, "confirmed");

        // A claim whose process ended becomes the journal again at the next start.
        save(&dir, &j).unwrap();
        let c = claim(&dir).unwrap();
        std::mem::forget(c);
        assert_eq!(load(&dir), None, "held");
        recover(&dir);
        assert_eq!(load(&dir), Some(j.clone()));
        // One written back, whose claim was left: the journal counts.
        let c = claim(&dir).unwrap();
        fs::copy(dir.join(BUSY), dir.join(FILE)).unwrap();
        std::mem::forget(c);
        recover(&dir);
        assert!(!dir.join(BUSY).exists());
        assert_eq!(load(&dir), Some(j));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_journal_reads_as_it_is_written() {
        let j = Journal {
            from: "0.1.16".into(),
            to: "0.1.17".into(),
            phase: Phase::Trial { starts: 2 },
            files: vec![Moved {
                name: "candela.exe".into(),
                aside: Some("candela.exe.old".into()),
            }],
        };
        let text = serde_json::to_value(&j).unwrap();
        assert_eq!(text["phase"], "trial");
        assert_eq!(text["starts"], 2);
        assert_eq!(serde_json::from_value::<Journal>(text).unwrap(), j);
        assert!(
            is_journal("Update-Journal.json") && is_journal(BUSY) && !is_journal("candela.exe")
        );
    }

    #[test]
    fn leftovers_are_deleted_once_settled() {
        let (dir, files) = folder("settled");
        let j = swap_in(&files, &dir, "1.0.0", "2.0.0").unwrap();
        assert_eq!(delete_asides(&dir, &j), 0);
        assert!(!dir.join("a.old").exists() && !dir.join("b.old").exists());
        assert_eq!(contents(&dir, "a").as_deref(), Some("a2"));
        let _ = fs::remove_dir_all(&dir);
    }
}
