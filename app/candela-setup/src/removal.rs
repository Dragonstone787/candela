//! What the uninstaller deletes from the program folder: Candela's files, and
//! nothing else. The folder may have been empty when Candela was installed and
//! have files of the user's in it by now, so it goes only once it is empty.
//!
//! Candela's files are known by name, from:
//! - the list Setup and the updater keep in the folder (`installed_files.rs`);
//! - Setup's notes in the "Installed apps" entry (what Setup put there; all that
//!   Setup 0.1.16 and older left);
//! - the files of this version's package ([`PACKAGE`]);
//!
//! and the updater's and Setup's leftovers of those (`<name>.old`, `<name>.1.old`,
//! and temporary files of writes cut short), the updater's own files (its journal
//! and its write test, [`UPDATER_FILES`]) and their staging folders (`update`,
//! `setup.tmp`), which both empty and delete on every run anyway.

use crate::entry::{self, Record};
use crate::installed_files;
use crate::package::{STAGING, UPDATE_STAGING};
use crate::words::{Said, say, uninstall};
use std::fs;
use std::path::{Path, PathBuf};

/// The files Candela's Windows package puts in the program folder
/// (`windows_files` in scripts/package-release.sh, and the README.txt it adds),
/// and the uninstaller, which Setup adds. A test keeps this in step with the script.
pub const PACKAGE: [&str; 29] = [
    "candela.exe",
    "candelaw.exe",
    "candela-app.exe",
    "WebView2Loader.dll",
    "WebView2Loader-LICENSE.txt",
    "candela-chroma64.dll",
    "candela-chroma32.dll",
    "candela-logiled64.dll",
    "candela-logiled32.dll",
    "candela-lightfx64.dll",
    "candela-lightfx32.dll",
    "candela_apo.dll",
    "SmbusPIIX4.bin",
    "AMDFamily17.bin",
    "IntelMSR.bin",
    "LpcIO.bin",
    "Nvidia.bin",
    "PawnIO-Modules-COPYING.txt",
    "PawnIO-Modules-SOURCE.txt",
    "PawnIO-Modules-source.tar.gz",
    "x870e-lcd-patcher.exe",
    "x870e-lcd-patcher-COPYING.txt",
    "x870e-lcd-patcher-NOTICE.txt",
    "x870e-lcd-patcher-source.tar.gz",
    "THIRD-PARTY-LICENSES.txt",
    "LICENSE.txt",
    "NOTICE.txt",
    "README.txt",
    entry::UNINSTALLER,
];

/// Candela's audio plugin for the audio effects (`crates/candela-apo`), which
/// Windows' audio engine runs on the microphones and outputs the user added it to:
/// the keys under `HKLM`, one for microphones and one for outputs, of which one
/// at least is there while it is set up on this PC, and the job of `candela.exe`
/// that takes it off every microphone and output (with administrator rights),
/// before Candela's files go; and the job that renews it there after an update in
/// an installation for all users (it leaves a plugin that isn't older alone). A test
/// keeps them in step with the service.
pub const AUDIO_PLUGIN_KEYS: [&str; 2] =
    [r"SOFTWARE\Candela\CaptureEffects", r"SOFTWARE\Candela\RenderEffects"];
pub const AUDIO_PLUGIN_REMOVAL: [&str; 2] = ["--micfx-host", "remove-all"];
pub const AUDIO_PLUGIN_RENEWAL: [&str; 2] = ["--micfx-host", "renew"];

/// Whether Candela's audio plugin is set up on this PC, by whether one of its
/// keys is there (`key_exists`, under `HKLM`).
pub fn audio_plugin_set_up(key_exists: impl Fn(&str) -> bool) -> bool {
    AUDIO_PLUGIN_KEYS.into_iter().any(key_exists)
}

/// The uninstaller's note when some of Candela's game libraries stay: these files, or
/// with none, only the registry entry of the one for Logitech games.
pub fn libraries_stay(files: &[String]) -> Said {
    if files.is_empty() {
        return say(&uninstall::LIBRARY_NAMED);
    }
    say(&uninstall::LIBRARIES_STAY).with("files", files.join(", "))
}

/// The command line with which Windows' own `cmd.exe` runs the steps `registry`
/// (arguments of `reg_exe`, Windows' own `reg.exe`), each only once the one before
/// worked, and then deletes `files`.
pub fn libraries_command(reg_exe: &str, registry: &[String], files: &[String]) -> String {
    // "echo off" first: `cmd.exe` would take quotes at the very start and end off.
    let mut line = "/d /c echo off".to_string();
    if !registry.is_empty() {
        let steps: Vec<String> = registry.iter().map(|args| format!("\"{reg_exe}\" {args}")).collect();
        line += &format!(" & {}", steps.join(" && "));
    }
    if !files.is_empty() {
        let quoted: Vec<String> = files.iter().map(|f| format!("\"{f}\"")).collect();
        line += &format!(" & del /f /q {}", quoted.join(" "));
    }
    line
}

/// The keyboard layouts made with Candela (`crates/candela-daemon/src/keyboard.rs`),
/// which are Windows layouts in its system folders: the key under `HKLM` that is there
/// while there is one, and the jobs of `candela.exe` that take them away before
/// Candela's files go: first out of the account's list of keyboards, as the account,
/// then all of them off the PC, with administrator rights. A test keeps them in step
/// with the service.
pub const KEYBOARD_LAYOUTS_KEY: &str = r"SOFTWARE\Candela\KeyboardLayouts";
pub const KEYBOARD_LAYOUTS_OFF: [&str; 2] = ["--keyboard-layout", "switch-off"];
pub const KEYBOARD_LAYOUTS_REMOVAL: [&str; 2] = ["--keyboard-layout", "remove-all"];

/// Where Candela keeps its ids of this start of Windows, under `HKCU` and, once it ran
/// with administrator rights, under `HKLM` (`crates/candela-gpu/src/boot.rs`; there
/// also what the memory sticks' search did in this start, `machine_value`): a key
/// that goes with the start itself, in Candela's own key, which would stay behind
/// empty. A test keeps both in step with the service.
pub const CANDELA_KEY: &str = r"Software\Candela";
pub const BOOT_KEY: &str = r"Software\Candela\Boot";

/// The audio mixes' journal of the programs' Windows volumes Candela changed
/// (their monitor levels, `crates/candela-audio/src/mixes/journal.rs`), in the
/// account's settings folder, and the job of `candela.exe` that puts them back,
/// as the account (the volumes are its own, so without administrator rights),
/// once Candela has stopped and before its files and settings go. A test keeps
/// both in step with the service.
pub const MIXES_JOURNAL: &str = "audio-mixes-journal.json";
pub const MIXES_RESTORE: [&str; 1] = ["--restore-mixes"];

/// The programs whose volume `candela.exe --restore-mixes` couldn't put back
/// because they weren't running (a program's volume can only be reached while it
/// runs), from what it printed: its lines `NOT RUNNING <program>: …`.
pub fn mixes_not_restored(out: &str) -> Vec<String> {
    out.lines()
        .filter_map(|l| l.trim().strip_prefix("NOT RUNNING "))
        .filter_map(|rest| rest.split(':').next())
        .map(|exe| exe.trim().to_string())
        .filter(|exe| !exe.is_empty())
        .collect()
}

/// The uninstaller's note for those programs.
pub fn mixes_note(programs: &[String]) -> Said {
    say(&uninstall::VOLUMES_STAY_OF).with("programs", programs.join(", "))
}

/// `candela.exe --restore-startups`: turns back on what "Stop and keep off" turned
/// off in other programs' start with Windows, by the records in this account's
/// settings; with administrator rights given the settings' file after `--config`.
pub const STARTUPS_RESTORE: &str = "--restore-startups";

/// What `candela.exe --restore-startups` printed as staying off: its lines
/// `FAILED <what>: <why>`, each without the why.
pub fn startups_not_restored(out: &str) -> Vec<String> {
    out.lines()
        .filter_map(|l| l.trim().strip_prefix("FAILED "))
        .map(|rest| rest.rsplit_once(": ").map_or(rest, |(what, _)| what).trim().to_string())
        .filter(|what| !what.is_empty())
        .collect()
}

/// What its exit code says: 2, some entries need administrator rights.
pub const STARTUPS_NEED_RIGHTS: i32 = 2;

/// The last page's note for what stays off (`left`, or none known: `code` said so).
pub fn startups_note(code: i32, left: &[String]) -> Option<Said> {
    match (code, left.is_empty()) {
        (0, true) => None,
        (_, true) => Some(say(&uninstall::STARTUPS_STAY)),
        (_, false) => Some(say(&uninstall::STARTUPS_STAY_OF).with("entries", left.join(", "))),
    }
}

/// For the uninstaller started with administrator rights, which opens none of the
/// account's files and so can't put the volumes back: a plain note that some programs
/// may keep a mix's volume, when the mixes' journal `journal` is there (only looked at).
pub fn mixes_may_stay(journal: Option<&Path>) -> Option<Said> {
    journal
        .is_some_and(|j| j.try_exists().unwrap_or(true))
        .then(|| say(&uninstall::VOLUMES_MAY_STAY))
}

/// The file the updater writes into the program folder to see whether it may, and
/// deletes at once (`update.rs`).
const UPDATER_PROBE: &str = "write-test.old";

/// What the updater keeps in the program folder besides Candela's files: the
/// journal of an update's swap, its claim and an earlier build's new copy of it
/// (`crates/candela-daemon/src/update/journal.rs`), and its write test. A test
/// keeps this in step with the service's names.
pub const UPDATER_FILES: [&str; 4] = [
    "update-journal.json",
    "update-journal.busy",
    "update-journal.new",
    UPDATER_PROBE,
];

/// The arguments of the hidden `cmd.exe` that deletes the uninstaller once it has
/// ended: three tries two seconds apart (`ping` is the usual way to wait in `cmd`),
/// then the program folder if it is empty by then (`rd` without `/s` removes only an
/// empty folder). The paths come from the environment variables
/// `CANDELA_UNINSTALLER` and `CANDELA_FOLDER`, read with delayed expansion (`/v:on`,
/// `!name!`), so their values are never parsed as part of the command; so does
/// `ping`'s, `CANDELA_PING` (System32's `PING.EXE`): the command may run with
/// administrator rights, so nothing in it is looked up in the working folder or
/// `PATH`, which the user's own programs can change (`del` and `rd` are part of
/// `cmd` itself). Plain `&` chains, no blocks: every `cmd` parses that the same way
/// (Wine's too).
pub const SELF_DELETE_COMMAND: &str = concat!(
    r#"/d /v:on /s /c ""#,
    r#""!CANDELA_PING!" -n 3 127.0.0.1 >nul & del /f /q "!CANDELA_UNINSTALLER!" 2>nul & "#,
    r#""!CANDELA_PING!" -n 3 127.0.0.1 >nul & del /f /q "!CANDELA_UNINSTALLER!" 2>nul & "#,
    r#""!CANDELA_PING!" -n 3 127.0.0.1 >nul & del /f /q "!CANDELA_UNINSTALLER!" 2>nul & "#,
    r#"rd "!CANDELA_FOLDER!" 2>nul""#
);

/// `ping`'s file in Windows' system folder, for [`SELF_DELETE_COMMAND`].
pub const PING: &str = "PING.EXE";

/// Candela's file names in a program folder: the folder's list (`listed`), Setup's
/// notes and the package's files, each once (Windows names ignore case).
pub fn candela_names(listed: &[String], record: Option<&Record>) -> Vec<String> {
    let notes = record.map(|r| r.files.as_slice()).unwrap_or_default();
    let package: Vec<String> = PACKAGE.iter().map(|n| n.to_string()).collect();
    entry::merge_files(&entry::merge_files(listed, notes), &package)
}

/// Whether `name` is what the updater or Setup left of one of `names`: `<name>.old`
/// or `<name>.<n>.old`, a temporary file of a write of one of them cut short
/// (`.<name>.<process>-<n>.tmp`, see `candela-core/src/files.rs`), or one of the
/// updater's own files ([`UPDATER_FILES`]) or their temporary files.
pub fn is_leftover_of(name: &str, names: &[String]) -> bool {
    if UPDATER_FILES.iter().any(|f| f.eq_ignore_ascii_case(name)) {
        return true;
    }
    // Candela's files, the updater's, and the list of them (also without a list).
    let written = names
        .iter()
        .map(String::as_str)
        .chain(UPDATER_FILES)
        .chain([installed_files::FILE]);
    if written
        .filter(|n| !n.eq_ignore_ascii_case(UPDATER_PROBE))
        .any(|n| crate::files::is_temporary_of(name, n))
    {
        return true;
    }
    let lower = name.to_ascii_lowercase();
    let Some(rest) = lower.strip_suffix(".old") else {
        return false;
    };
    let base = match rest.rsplit_once('.') {
        Some((base, n)) if !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) => base,
        _ => rest,
    };
    names
        .iter()
        .any(|n| n.eq_ignore_ascii_case(rest) || n.eq_ignore_ascii_case(base))
}

/// Whether an entry of the program folder is Candela's: one of `names` (a file),
/// a leftover of one, a staging folder, or the firmware patcher's folder of a run cut
/// short (`patcher-<process>-<time>`, `candela-daemon`'s `lcd/firmware_patch.rs`).
fn is_candelas(name: &str, is_dir: bool, names: &[String]) -> bool {
    if is_dir {
        UPDATE_STAGING.iter().any(|n| name.eq_ignore_ascii_case(n))
            || name.eq_ignore_ascii_case(STAGING)
            || name.strip_prefix("patcher-").is_some_and(|run| !run.is_empty() && run.bytes().all(|b| b.is_ascii_digit() || b == b'-'))
    } else {
        names.iter().any(|n| n.eq_ignore_ascii_case(name)) || is_leftover_of(name, names)
    }
}

/// The files and folders in `dir` to delete: Candela's (see [`candela_names`] for
/// `names`), except `keep` (the running uninstaller, which a command deletes after
/// it has ended) and the folder's list of Candela's files, which goes last, once
/// everything else is gone (see [`list_file`]), so that a second try after files
/// were in use still knows them.
pub fn removals(dir: &Path, names: &[String], keep: &str) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<PathBuf> = entries
        .flatten()
        .filter(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let is_dir = e.file_type().is_ok_and(|t| t.is_dir());
            !name.eq_ignore_ascii_case(keep)
                && !name.eq_ignore_ascii_case(installed_files::FILE)
                && is_candelas(&name, is_dir, names)
        })
        .map(|e| e.path())
        .collect();
    out.sort();
    out
}

/// The folder's list of Candela's files, to delete once [`removals`] are gone.
pub fn list_file(dir: &Path) -> PathBuf {
    dir.join(installed_files::FILE)
}

/// What is in `dir` besides `keep`: once Candela's files are gone, the files that
/// aren't Candela's and stay, for a note.
pub fn others(dir: &Path, keep: &str) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<PathBuf> = entries
        .flatten()
        .filter(|e| !e.file_name().to_string_lossy().eq_ignore_ascii_case(keep))
        .map(|e| e.path())
        .collect();
    out.sort();
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::package::tests::temp_dir;

    fn names(paths: &[PathBuf]) -> Vec<String> {
        paths
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect()
    }

    fn strings(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    /// A folder Candela was installed into while it was empty, with what the user
    /// put there later.
    fn folder(name: &str) -> PathBuf {
        let dir = temp_dir(name);
        for f in [
            "candela.exe",
            "candela-app.exe",
            "candela.exe.old",
            "candela-app.exe.2.old",
            "SmbusPIIX4.bin",
            "uninstall.exe",
            "new-in-update.dll",
            installed_files::FILE,
            // The updater's journal, and a write of the list cut short.
            "update-journal.json",
            ".candela-files.txt.4242-0.tmp",
            // The user's.
            "notes.txt",
            "notes.old",
            "game.exe",
        ] {
            fs::write(dir.join(f), b"x").unwrap();
        }
        fs::create_dir_all(dir.join("update")).unwrap();
        fs::create_dir_all(dir.join(".candela-update")).unwrap();
        fs::create_dir_all(dir.join("photos")).unwrap();
        // A folder named like one of Candela's files is the user's too.
        fs::create_dir_all(dir.join("README.txt")).unwrap();
        fs::create_dir_all(dir.join("patcher-4242-1766544000")).unwrap();
        fs::create_dir_all(dir.join("patcher-notes")).unwrap();
        dir
    }

    #[test]
    fn only_candelas_files_go_whatever_else_is_in_the_folder() {
        let dir = folder("owned");
        // As Setup 0.1.16 and older noted it, when the folder was empty then.
        let record = Record {
            files: strings(&["candela.exe", "uninstall.exe"]),
        };
        let listed = strings(&["new-in-update.dll", installed_files::FILE]);
        let known = candela_names(&listed, Some(&record));
        assert_eq!(
            names(&removals(&dir, &known, "uninstall.exe")),
            [
                ".candela-files.txt.4242-0.tmp",
                ".candela-update",
                "SmbusPIIX4.bin",
                "candela-app.exe",
                "candela-app.exe.2.old",
                "candela.exe",
                "candela.exe.old",
                "new-in-update.dll",
                "patcher-4242-1766544000",
                "update",
                "update-journal.json"
            ]
        );
        // What stays once they are gone: the user's files, the running uninstaller
        // and the list, which goes last.
        for p in removals(&dir, &known, "uninstall.exe") {
            if p.is_dir() {
                fs::remove_dir_all(p).unwrap();
            } else {
                fs::remove_file(p).unwrap();
            }
        }
        fs::remove_file(list_file(&dir)).unwrap();
        assert_eq!(
            names(&others(&dir, "uninstall.exe")),
            ["README.txt", "game.exe", "notes.old", "notes.txt", "patcher-notes", "photos"]
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn without_notes_or_a_list_the_package_names_its_files() {
        let dir = folder("bare");
        assert_eq!(
            names(&removals(&dir, &candela_names(&[], None), "")),
            [
                ".candela-files.txt.4242-0.tmp",
                ".candela-update",
                "SmbusPIIX4.bin",
                "candela-app.exe",
                "candela-app.exe.2.old",
                "candela.exe",
                "candela.exe.old",
                "patcher-4242-1766544000",
                "uninstall.exe",
                "update",
                "update-journal.json"
            ]
        );
        assert!(removals(&dir.join("missing"), &candela_names(&[], None), "").is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn leftovers_belong_to_their_file() {
        let known = strings(&["candela.exe", "x.y.dll"]);
        for name in [
            "candela.exe.old",
            "CANDELA.EXE.OLD",
            "candela.exe.1.old",
            "candela.exe.17.old",
            "x.y.dll.old",
            "write-test.old",
            "update-journal.json",
            "update-journal.busy",
            "update-journal.new",
            ".update-journal.json.77-3.tmp",
            ".candela.exe.1-0.tmp",
        ] {
            assert!(is_leftover_of(name, &known), "{name}");
        }
        for name in [
            "notes.old",
            "candela.old",
            "candela.exe",
            "candela.exe.x.old",
            "x.old",
            ".old",
            ".notes.txt.1-0.tmp",
            ".write-test.old.1-0.tmp",
        ] {
            assert!(!is_leftover_of(name, &known), "{name}");
        }
    }

    #[test]
    fn the_updaters_files_are_the_services() {
        let source = |path: &str| {
            fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(path)).unwrap()
        };
        let journal = source("../../crates/candela-daemon/src/update/journal.rs");
        let update = source("../../crates/candela-daemon/src/update.rs");
        // Every journal file name the service declares is here...
        let declared: Vec<&str> = journal
            .lines()
            .filter(|l| l.trim_start().starts_with("const ") || l.trim_start().starts_with("pub const "))
            .filter_map(|l| l.split('"').nth(1))
            .filter(|v| v.starts_with("update-journal"))
            .collect();
        assert_eq!(declared.len(), 3, "{declared:?}");
        for name in declared {
            assert!(UPDATER_FILES.contains(&name), "{name} is missing from UPDATER_FILES");
        }
        // ...and so is its write test.
        assert!(update.contains(&format!("const PROBE: &str = \"{UPDATER_PROBE}\";")));
    }

    #[test]
    fn the_mixes_volumes_are_put_back_as_the_service_says() {
        let read = |path: &str| {
            fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(path)).unwrap()
        };
        // The journal's name, the service's argument and its line for a program
        // it couldn't reach.
        let journal = read("../../crates/candela-audio/src/mixes/journal.rs");
        assert!(journal.contains(&format!("pub const FILE_NAME: &str = \"{MIXES_JOURNAL}\";")));
        let main = read("../../crates/candela-daemon/src/main.rs");
        let [arg] = MIXES_RESTORE;
        let job = format!("Some(\"{arg}\") => std::process::exit(mixes::restore_command()),");
        assert!(main.contains(&job));
        let windows = read("../../crates/candela-audio/src/mixes/windows.rs");
        assert!(windows.contains("\"NOT RUNNING {exe}: Candela changed its volume;"));
        let out = "Put back aces.exe's volume.\r\n\
                   NOT RUNNING spotify.exe: Candela changed its volume; it goes back when \
                   spotify.exe runs and Candela starts, or set it in Windows' Volume mixer\r\n\
                   firefox.exe's volume was changed since; left as it is.\r\n\
                   NOT RUNNING discord.exe: …\r\n";
        let left = mixes_not_restored(out);
        assert_eq!(left, strings(&["spotify.exe", "discord.exe"]));
        assert!(mixes_note(&left).to_string().contains(": spotify.exe, discord.exe. Set it"));
        let none = "No program's level was changed by Candela's audio mixes.";
        assert!(mixes_not_restored(none).is_empty());
    }

    #[test]
    fn without_the_rights_to_put_volumes_back_the_last_page_says_they_may_stay() {
        let dir = temp_dir("mixes-may-stay");
        let journal = dir.join(MIXES_JOURNAL);
        assert!(mixes_may_stay(Some(&journal)).is_none(), "no journal, nothing to say");
        assert!(mixes_may_stay(None).is_none());
        fs::write(&journal, b"{}").unwrap();
        let note = mixes_may_stay(Some(&journal)).unwrap().to_string();
        assert!(note.contains("may still have the volume"), "{note}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_audio_plugin_is_taken_off_as_the_service_says() {
        let read = |path: &str| {
            fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(path)).unwrap()
        };
        // The plugin's own keys, for microphones and for outputs, the helper's
        // argument and the job's word.
        let ids = read("../../crates/candela-apo/src/ids.rs");
        let [capture, render] = AUDIO_PLUGIN_KEYS;
        assert!(ids.contains(&format!("pub const OWN_KEY: &str = r\"{capture}\";")));
        assert!(ids.contains(&format!("pub const RENDER_OWN_KEY: &str = r\"{render}\";")));
        // Either one there: set up (an output's alone, too).
        assert!(!audio_plugin_set_up(|_| false));
        assert!(audio_plugin_set_up(|k| k == capture));
        assert!(audio_plugin_set_up(|k| k == render));
        let host = read("../../crates/candela-daemon/src/micfx_host/mod.rs");
        let [arg, job] = AUDIO_PLUGIN_REMOVAL;
        assert!(host.contains(&format!("pub const ARG: &str = \"{arg}\";")));
        assert!(host.contains(&format!("Job::RemoveAll => \"{job}\",")));
        let [same, renew] = AUDIO_PLUGIN_RENEWAL;
        assert_eq!(same, arg);
        assert!(host.contains(&format!("Job::Renew => \"{renew}\",")));
    }

    #[test]
    fn keyboard_layouts_are_taken_away_as_the_service_says() {
        let read = |path: &str| {
            fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(path)).unwrap()
        };
        let win = read("../../crates/candela-daemon/src/keyboard/win.rs");
        assert!(win.contains(&format!("const NOTES: &str = r\"{KEYBOARD_LAYOUTS_KEY}\";")));
        let jobs = read("../../crates/candela-daemon/src/keyboard/jobs.rs");
        let [arg, all] = KEYBOARD_LAYOUTS_REMOVAL;
        assert!(jobs.contains(&format!("pub const ARG: &str = \"{arg}\";")));
        assert!(jobs.contains(&format!("(\"{all}\", []) => Some(Job::RemoveAll),")));
        let service = read("../../crates/candela-daemon/src/keyboard.rs");
        let [same, off] = KEYBOARD_LAYOUTS_OFF;
        assert_eq!(same, arg);
        assert!(service.contains(&format!("[job] if job == \"{off}\" =>")));
    }

    #[test]
    fn the_ids_of_this_start_are_kept_where_the_uninstaller_looks() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../crates/candela-gpu/src/boot.rs");
        let boot = fs::read_to_string(path).unwrap();
        for (name, key) in [("PARENT", CANDELA_KEY), ("KEY", BOOT_KEY)] {
            let line = format!("const {name}: &str = \"{}\";", key.replace('\\', "\\\\"));
            assert!(boot.contains(&line), "{line}");
        }
    }

    #[test]
    fn the_package_list_matches_the_release_script() {
        // Every file scripts/package-release.sh puts in the Windows package is one
        // the uninstaller knows as Candela's.
        let script = fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/package-release.sh"),
        )
        .unwrap();
        let start = script
            .find("windows_files=\"")
            .expect("windows_files in the script")
            + 15;
        let files = &script[start..start + script[start..].find('"').unwrap()];
        let listed: Vec<&str> = files.split_whitespace().collect();
        assert!(listed.contains(&"candela.exe"), "{listed:?}");
        for name in listed {
            assert!(
                PACKAGE.iter().any(|p| p.eq_ignore_ascii_case(name)),
                "{name} is in the package but not in removal::PACKAGE"
            );
        }
        assert!(script.contains("candela/README.txt"));
    }

    #[test]
    fn the_cleanup_command_takes_its_paths_from_the_environment() {
        let c = SELF_DELETE_COMMAND;
        assert!(
            c.starts_with(r#"/d /v:on /s /c ""#) && c.ends_with('"'),
            "{c}"
        );
        // `/s` strips exactly the outer quotes; the paths are quoted inside.
        assert_eq!(c.matches('"').count() % 2, 0);
        assert!(
            !c.contains('%') && !c.contains('(') && !c.contains('^'),
            "{c}"
        );
        assert_eq!(c.matches(r#"del /f /q "!CANDELA_UNINSTALLER!""#).count(), 3);
        assert!(c.contains(r#"& rd "!CANDELA_FOLDER!" 2>nul""#), "{c}");
        // Never a recursive delete: the folder goes only when it is empty.
        assert!(
            !c.contains("rd /s") && !c.contains("rmdir") && !c.contains("/s \"!"),
            "{c}"
        );
        // No program is looked up by name: `ping` is System32's, by its full path.
        assert_eq!(
            c.matches(r#""!CANDELA_PING!" -n 3 127.0.0.1 >nul"#).count(),
            3
        );
        let commands: Vec<&str> = c
            .trim_start_matches(r#"/d /v:on /s /c ""#)
            .split(" & ")
            .map(|part| part.split_whitespace().next().unwrap_or_default())
            .collect();
        assert!(
            commands
                .iter()
                .all(|first| ["\"!CANDELA_PING!\"", "del", "rd"].contains(first)),
            "{commands:?}"
        );
    }

    #[test]
    fn game_libraries_leave_the_registry_before_their_files_go() {
        let reg = r"C:\Windows\System32\reg.exe";
        let dll = r"C:\Windows\System32\CandelaLogitechLed.dll".to_string();
        let steps = ["copy A B /f".to_string(), "delete A /f".to_string()];
        assert_eq!(
            libraries_command(reg, &steps, std::slice::from_ref(&dll)),
            format!(r#"/d /c echo off & "{reg}" copy A B /f && "{reg}" delete A /f & del /f /q "{dll}""#)
        );
        assert_eq!(
            libraries_command(reg, &[], &[dll.clone(), "x".into()]),
            format!(r#"/d /c echo off & del /f /q "{dll}" "x""#)
        );
        assert!(libraries_stay(std::slice::from_ref(&dll)).to_string().contains(&dll));
    }

    #[test]
    fn what_stays_off_of_other_programs_start_is_named_on_the_last_page() {
        let main = fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../crates/candela-daemon/src/main.rs")).unwrap();
        assert!(main.contains(&format!("Some(\"{STARTUPS_RESTORE}\") => std::process::exit(vendor_startup::restore_command(")));
        let out = "FAILED iCUE: service CorsairService: needs administrator rights: restart Candela with them (Settings → General)\r\n\
                   FAILED Armoury Crate: task \\ASUS\\Start: it is gone\r\n";
        let left = startups_not_restored(out);
        assert_eq!(left, strings(&["iCUE: service CorsairService: needs administrator rights", "Armoury Crate: task \\ASUS\\Start"]));
        assert!(startups_note(2, &left).unwrap().to_string().contains("Armoury Crate"));
        assert!(startups_note(0, &[]).is_none());
        assert!(startups_note(1, &[]).is_some(), "it failed without saying what");
        assert!(startups_not_restored("Every program's start with Windows that Candela turned off is back.").is_empty());
    }
}
