//! The package Setup carries: `candela-windows-x64.zip`, the same file the updater
//! installs. Listing it, and putting its files into the program folder the way the
//! updater does (see `crates/candela-daemon/src/update.rs`).

use crate::words::{Said, problems, say};
use std::fs;
use std::io::{self, Cursor};
use std::path::{Path, PathBuf};

/// The program every package contains: the service.
pub const SERVICE: &str = "candela.exe";
/// Where files are unpacked inside the program folder before they are swapped in.
pub const STAGING: &str = "setup.tmp";
/// The updater's download folder in the program folder, and its name before 0.2.
pub const UPDATE_STAGING: [&str; 2] = [".candela-update", "update"];

/// One file of the package.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// Its name in the program folder.
    pub name: String,
    /// Unpacked size in bytes.
    pub size: u64,
    index: usize,
}

fn damaged(why: impl Into<Said>) -> Said {
    say(&problems::DAMAGED).with("why", why)
}

/// The zip can't be read.
fn unreadable(e: impl std::fmt::Display) -> Said {
    damaged(e.to_string())
}

fn not_written(file: &Path, why: impl Into<Said>) -> Said {
    say(&problems::NOT_WRITTEN).with("file", file).with("why", why)
}

/// Whether a file name is an updater leftover (`candela.exe.old`, `candela.exe.1.old`).
pub fn is_leftover(name: &str) -> bool {
    name.to_ascii_lowercase().ends_with(".old")
}

/// The package's files, by the updater's rules: files at the top or in one top
/// folder (`candela/`), nothing deeper; no folders, no `*.old` names, no repeats
/// (Windows names ignore case). Fails without `candela.exe`.
pub fn list(zip: &[u8]) -> Result<Vec<Entry>, Said> {
    let mut archive = zip::ZipArchive::new(Cursor::new(zip)).map_err(unreadable)?;
    let mut files: Vec<Entry> = Vec::new();
    for index in 0..archive.len() {
        let entry = archive.by_index_raw(index).map_err(unreadable)?;
        if entry.is_dir() {
            continue;
        }
        let Some(path) = entry.enclosed_name() else {
            continue;
        };
        let parts: Vec<String> = path
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect();
        let name = match parts.as_slice() {
            [name] | [_, name] => name.clone(),
            _ => continue,
        };
        if name.is_empty()
            || is_leftover(&name)
            || files.iter().any(|f| f.name.eq_ignore_ascii_case(&name))
        {
            continue;
        }
        files.push(Entry {
            name,
            size: entry.size(),
            index,
        });
    }
    if !files.iter().any(|f| f.name.eq_ignore_ascii_case(SERVICE)) {
        return Err(damaged(say(&problems::LACKS).with("file", SERVICE)));
    }
    Ok(files)
}

/// Puts the package's files and the `extra` files (name, contents) into `dir`, which
/// is created if needed; an extra file wins over the package's of the same name
/// (the uninstaller, once packages carry it too, so updates bring it). Everything is
/// unpacked into `dir\setup.tmp` first (the zip's checksums are checked while
/// reading), then swapped in: a file that exists is renamed to `<name>.old` first,
/// since Windows allows renaming a program that runs but not replacing it. If any
/// step fails, the files already swapped are put back. Returns the names put in
/// place.
pub fn install(zip: &[u8], extra: &[(&str, &[u8])], dir: &Path) -> Result<Vec<String>, Said> {
    let entries = list(zip)?;
    // Before anything is written there: whether the folder is Candela's already.
    let candelas = holds_candela(dir);
    fs::create_dir_all(dir).map_err(|e| say(&problems::NOT_CREATED).with("dir", dir).with("why", e))?;
    let staging = dir.join(STAGING);
    let _ = fs::remove_dir_all(&staging);
    fs::create_dir_all(&staging).map_err(|e| not_written(&staging, e))?;
    let result = stage(zip, &entries, extra, &staging).and_then(|staged| {
        swap_in(&staged, dir, candelas)?;
        Ok(staged.into_iter().map(|(name, _)| name).collect::<Vec<String>>())
    });
    let _ = fs::remove_dir_all(&staging);
    // Leftovers are Candela's only where Candela was: in another folder a
    // `README.txt.old` is somebody else's file.
    if let Ok(installed) = &result
        && candelas
    {
        let mut names = crate::removal::candela_names(&crate::installed_files::read(dir), None);
        names.extend(installed.iter().cloned());
        remove_leftovers(dir, &names);
    }
    result
}

/// Whether `dir` holds an installation of Candela: the service or the list of
/// Candela's files is there, or nothing but Candela's uninstaller is (what an
/// uninstall leaves for some seconds, until that program has ended and is deleted).
/// Only in such a folder may files be replaced: anywhere else a file named like one
/// of Candela's (`README.txt`, `LICENSE.txt`, `uninstall.exe`) is another program's.
pub fn holds_candela(dir: &Path) -> bool {
    if dir.join(SERVICE).is_file() || dir.join(crate::installed_files::FILE).is_file() {
        return true;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return false;
    };
    // Setup's own staging folder (of a run cut short) aside.
    let names: Vec<String> = entries
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| !n.eq_ignore_ascii_case(STAGING))
        .collect();
    names.len() == 1
        && names[0].eq_ignore_ascii_case(crate::entry::UNINSTALLER)
        && dir.join(&names[0]).is_file()
}

/// Unpacks the files into `staging`; returns (name, staged path) pairs.
fn stage(
    zip: &[u8],
    entries: &[Entry],
    extra: &[(&str, &[u8])],
    staging: &Path,
) -> Result<Vec<(String, PathBuf)>, Said> {
    let mut archive = zip::ZipArchive::new(Cursor::new(zip)).map_err(unreadable)?;
    let mut staged = Vec::new();
    let is_extra = |name: &str| extra.iter().any(|(n, _)| n.eq_ignore_ascii_case(name));
    for e in entries.iter().filter(|e| !is_extra(&e.name)) {
        let mut file = archive.by_index(e.index).map_err(unreadable)?;
        let out = staging.join(&e.name);
        let mut f = fs::File::create(&out).map_err(|e| not_written(&out, e))?;
        io::copy(&mut file, &mut f).map_err(|err| {
            if err.kind() == io::ErrorKind::InvalidData {
                unreadable(err)
            } else {
                not_written(&out, err)
            }
        })?;
        on_disk(&f, &out)?;
        staged.push((e.name.clone(), out));
    }
    for (name, data) in extra {
        let out = staging.join(name);
        let mut f = fs::File::create(&out).map_err(|e| not_written(&out, e))?;
        io::Write::write_all(&mut f, data).map_err(|e| not_written(&out, e))?;
        on_disk(&f, &out)?;
        staged.push((name.to_string(), out));
    }
    Ok(staged)
}

/// Writes staged file `f` (at `path`) out to the disk before the swap, as the
/// updater does: else a power cut soon after Setup could leave `candela.exe` there
/// by its name but empty, and nothing would start to put it right.
fn on_disk(f: &fs::File, path: &Path) -> Result<(), Said> {
    f.sync_all().map_err(|e| not_written(path, e))?;
    #[cfg(test)]
    tests::SYNCED.with(|s| s.borrow_mut().push(path.to_path_buf()));
    Ok(())
}

/// Swaps staged files into `dir`: each current file becomes `<name>.old` first. On
/// any failure everything already swapped is put back. (The updater's `swap_in`.)
/// `candelas`: the folder held Candela before this run ([`holds_candela`]). In any
/// other folder a file with the name of one of Candela's belongs to something else,
/// so nothing is swapped and the error names those files.
fn swap_in(files: &[(String, PathBuf)], dir: &Path, candelas: bool) -> Result<(), Said> {
    if !candelas {
        let taken: Vec<&str> = files
            .iter()
            .map(|(name, _)| name.as_str())
            .filter(|name| dir.join(name).exists())
            .collect();
        if !taken.is_empty() {
            return Err(say(&problems::NOT_CANDELAS).with("dir", dir).with("files", taken.join(", ")));
        }
    }
    let mut done: Vec<(PathBuf, Option<PathBuf>)> = Vec::new();
    let undo = |done: &[(PathBuf, Option<PathBuf>)]| {
        for (target, old) in done.iter().rev() {
            let _ = fs::remove_file(target);
            if let Some(old) = old {
                let _ = fs::rename(old, target);
            }
        }
    };
    for (name, staged) in files {
        let target = dir.join(name);
        // Only a file that is there goes aside: finding the name to move it to
        // deletes an older `<name>.old`, which is Candela's only next to its file.
        let old = target.exists().then(|| aside_name(dir, name));
        if let Some(old) = &old
            && let Err(e) = fs::rename(&target, old)
        {
            undo(&done);
            return Err(say(&problems::IN_USE).with("file", &target).with("why", e));
        }
        if let Err(e) = fs::rename(staged, &target) {
            if let Some(old) = &old {
                let _ = fs::rename(old, &target);
            }
            undo(&done);
            return Err(not_written(&target, e));
        }
        done.push((target, old));
    }
    Ok(())
}

/// Where to move file `name` aside to: `<name>.old`, or while an older one can't be
/// deleted (a program still runs from it) `<name>.1.old` and so on.
fn aside_name(dir: &Path, name: &str) -> PathBuf {
    let first = dir.join(format!("{name}.old"));
    let candidates =
        std::iter::once(first.clone()).chain((1..100).map(|n| dir.join(format!("{name}.{n}.old"))));
    for path in candidates {
        let _ = fs::remove_file(&path);
        if !path.exists() {
            return path;
        }
    }
    first
}

/// Gives the running uninstaller `exe` another name in its folder, a leftover's, and
/// returns where it is now (still `exe` when that isn't possible): what deletes it once
/// it has ended keeps trying for some seconds, and must not find the uninstaller of a
/// Candela installed again in that time.
pub fn set_aside(exe: &Path) -> PathBuf {
    let (Some(dir), Some(name)) = (exe.parent(), exe.file_name()) else {
        return exe.to_path_buf();
    };
    let aside = aside_name(dir, &name.to_string_lossy());
    match fs::rename(exe, &aside) {
        Ok(()) => aside,
        Err(_) => exe.to_path_buf(),
    }
}

/// Deletes what earlier updates and installs left in `dir` of Candela's files
/// `names` (see `removal::is_leftover_of`): `.old` copies no program runs from any
/// more (the service deletes the rest at its next start), temporary files, and the
/// updater's journal, which no longer describes the folder once Setup has put its
/// files there. Files of the user's stay, `.old` ones too.
pub fn remove_leftovers(dir: &Path, names: &[String]) {
    if let Ok(entries) = fs::read_dir(dir) {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if crate::removal::is_leftover_of(&name, names) && e.path().is_file() {
                let _ = fs::remove_file(e.path());
            }
        }
    }
}

/// The total size of the named files in `dir`, in KiB (for "Installed apps").
pub fn size_kib(dir: &Path, names: &[String]) -> u32 {
    let bytes: u64 = names
        .iter()
        .filter_map(|n| fs::metadata(dir.join(n)).ok())
        .map(|m| m.len())
        .sum();
    u32::try_from(bytes.div_ceil(1024)).unwrap_or(u32::MAX)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::io::Write;

    thread_local! {
        /// The staged files written out to the disk, in order.
        pub static SYNCED: std::cell::RefCell<Vec<PathBuf>> = const { std::cell::RefCell::new(Vec::new()) };
    }

    /// Every staged file is on the disk before any is swapped in.
    #[test]
    fn every_staged_file_is_written_out_to_the_disk_first() {
        let dir = temp_dir("synced");
        let staging = temp_dir("synced-staging");
        let zip = sample();
        let entries = list(&zip).unwrap();
        SYNCED.with(|s| s.borrow_mut().clear());
        let staged = stage(&zip, &entries, &[("uninstall.exe", b"setup")], &staging).unwrap();
        let synced = SYNCED.with(|s| s.borrow().clone());
        let paths: Vec<PathBuf> = staged.iter().map(|(_, p)| p.clone()).collect();
        assert_eq!(synced, paths);
        assert!(paths.iter().any(|p| p.ends_with("candela.exe")) && paths.iter().any(|p| p.ends_with("uninstall.exe")));
        assert_eq!(fs::read(staging.join("uninstall.exe")).unwrap(), b"setup");
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&staging);
    }

    pub fn temp_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("candela-setup-test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A zip with `files` (name, contents); names ending in `/` are folders.
    pub fn zip_of(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default();
        for (name, data) in files {
            if name.ends_with('/') {
                z.add_directory(*name, options).unwrap();
            } else {
                z.start_file(*name, options).unwrap();
                z.write_all(data).unwrap();
            }
        }
        z.finish().unwrap().into_inner()
    }

    /// A package like the release's.
    pub fn sample() -> Vec<u8> {
        zip_of(&[
            ("candela/", b""),
            ("candela/candela.exe", b"service"),
            ("candela/candelaw.exe", b"launcher"),
            ("candela/candela-app.exe", b"app"),
            ("candela/SmbusPIIX4.bin", b"module"),
            ("candela/README.txt", b"readme"),
        ])
    }

    fn names(entries: &[Entry]) -> Vec<&str> {
        entries.iter().map(|e| e.name.as_str()).collect()
    }

    #[test]
    fn the_package_lists_plain_file_names() {
        let zip = zip_of(&[
            ("candela/", b""),
            ("candela/candela.exe", b"service"),
            ("candela/SmbusPIIX4.bin", b"module"),
            ("candela/deep/nested/file.txt", b"skipped"),
            ("../escape.txt", b"skipped"),
            ("candela/candela.exe.old", b"skipped"),
            ("candela/CANDELA.EXE", b"a repeat"),
            ("top.txt", b"at the top"),
        ]);
        let entries = list(&zip).unwrap();
        assert_eq!(
            names(&entries),
            vec!["candela.exe", "SmbusPIIX4.bin", "top.txt"]
        );
        assert_eq!(entries[0].size, 7);
    }

    #[test]
    fn a_package_without_the_service_or_no_zip_is_refused() {
        let e = list(&zip_of(&[("candela/README.txt", b"no program")])).unwrap_err().to_string();
        assert!(e.contains("candela.exe"), "{e}");
        assert!(list(b"not a zip").unwrap_err().to_string().contains("damaged"));
        assert!(list(&[]).is_err());
    }

    #[test]
    fn a_fresh_install_unpacks_everything() {
        let dir = temp_dir("fresh").join("Programs").join("Candela");
        let installed = install(&sample(), &[("uninstall.exe", b"uninstaller")], &dir).unwrap();
        assert_eq!(
            installed,
            vec![
                "candela.exe",
                "candelaw.exe",
                "candela-app.exe",
                "SmbusPIIX4.bin",
                "README.txt",
                "uninstall.exe"
            ]
        );
        assert_eq!(fs::read(dir.join("candela.exe")).unwrap(), b"service");
        assert_eq!(fs::read(dir.join("uninstall.exe")).unwrap(), b"uninstaller");
        assert!(!dir.join(STAGING).exists());
        assert_eq!(size_kib(&dir, &installed), 1);
        let _ = fs::remove_dir_all(dir.parent().unwrap().parent().unwrap());
    }

    #[test]
    fn setups_uninstaller_wins_over_the_packages() {
        // A package that carries the uninstaller (so updates bring it): Setup's own
        // copy goes in once, in its place.
        let dir = temp_dir("uninstaller");
        let zip = zip_of(&[
            ("candela/candela.exe", b"service"),
            ("candela/uninstall.exe", b"packaged uninstaller"),
        ]);
        let installed = install(&zip, &[("uninstall.exe", b"setup's uninstaller")], &dir).unwrap();
        assert_eq!(installed, ["candela.exe", "uninstall.exe"]);
        assert_eq!(fs::read(dir.join("uninstall.exe")).unwrap(), b"setup's uninstaller");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_update_replaces_files_and_keeps_others() {
        let dir = temp_dir("update");
        fs::write(dir.join("candela.exe"), b"old service").unwrap();
        fs::write(dir.join("candela.exe.old"), b"an earlier leftover").unwrap();
        fs::write(dir.join("notes.txt"), b"the user's").unwrap();
        fs::write(dir.join("notes.old"), b"the user's too").unwrap();
        // What the updater left: a journal of the update the service made itself.
        fs::write(dir.join("update-journal.json"), b"{}").unwrap();
        install(&sample(), &[], &dir).unwrap();
        assert_eq!(fs::read(dir.join("candela.exe")).unwrap(), b"service");
        // The replaced file went aside and, not being in use, was deleted.
        assert!(!dir.join("candela.exe.old").exists());
        assert!(!dir.join("update-journal.json").exists(), "it described the old files");
        assert_eq!(fs::read(dir.join("notes.txt")).unwrap(), b"the user's");
        assert_eq!(fs::read(dir.join("notes.old")).unwrap(), b"the user's too");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_module_this_version_adds_comes_with_setup_and_an_older_setup_works_over_it() {
        let dir = temp_dir("new-module");
        let older = sample();
        let newer = zip_of(&[
            ("candela/candela.exe", b"newer service"),
            ("candela/SmbusPIIX4.bin", b"module"),
            ("candela/Nvidia.bin", b"nvidia module"),
        ]);
        let setup = |zip: &[u8]| {
            let installed = install(zip, &[("uninstall.exe", b"uninstaller")], &dir).unwrap();
            crate::installed_files::record(&dir, installed.iter().map(String::as_str), |p, b| fs::write(p, b)).unwrap();
        };
        setup(&older);
        assert!(!dir.join("Nvidia.bin").exists());
        setup(&newer);
        assert_eq!(fs::read(dir.join("Nvidia.bin")).unwrap(), b"nvidia module");
        // Back to the older version: the module stays unused, and any uninstaller still
        // takes it away, since the list in the folder names it.
        setup(&older);
        assert_eq!(fs::read(dir.join("candela.exe")).unwrap(), b"service");
        assert!(crate::installed_files::read(&dir).iter().any(|f| f == "Nvidia.bin"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn files_in_a_folder_without_candela_are_never_replaced() {
        // Another program's folder: files named like Candela's, and an `.old` one.
        let dir = temp_dir("foreign").join("Candela");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("README.txt"), b"another program's readme").unwrap();
        fs::write(dir.join("uninstall.exe"), b"another program's uninstaller").unwrap();
        fs::write(dir.join("README.txt.old"), b"another program's too").unwrap();
        assert!(!holds_candela(&dir));
        let e = install(&sample(), &[("uninstall.exe", b"uninstaller")], &dir).unwrap_err().to_string();
        assert!(e.contains("README.txt") && e.contains("uninstall.exe"), "{e}");
        assert!(e.contains("aren't Candela's"), "{e}");
        assert_eq!(fs::read(dir.join("README.txt")).unwrap(), b"another program's readme");
        assert_eq!(fs::read(dir.join("uninstall.exe")).unwrap(), b"another program's uninstaller");
        assert_eq!(fs::read(dir.join("README.txt.old")).unwrap(), b"another program's too");
        // Nothing of Candela's was left there either.
        assert!(!dir.join("candela.exe").exists());
        assert!(!dir.join(STAGING).exists());

        // Without files of those names Candela goes in, and an `.old` file that was
        // there stays: it can't be a leftover of Candela's.
        fs::remove_file(dir.join("README.txt")).unwrap();
        fs::remove_file(dir.join("uninstall.exe")).unwrap();
        install(&sample(), &[("uninstall.exe", b"uninstaller")], &dir).unwrap();
        assert_eq!(fs::read(dir.join("README.txt")).unwrap(), b"readme");
        assert_eq!(fs::read(dir.join("README.txt.old")).unwrap(), b"another program's too");
        // From now on the folder is Candela's: an update replaces its files.
        assert!(holds_candela(&dir));
        install(&sample(), &[("uninstall.exe", b"uninstaller 2")], &dir).unwrap();
        assert_eq!(fs::read(dir.join("uninstall.exe")).unwrap(), b"uninstaller 2");
        let _ = fs::remove_dir_all(dir.parent().unwrap());
    }

    #[test]
    fn a_folder_is_candelas_by_its_service_its_list_or_a_lone_uninstaller() {
        let root = temp_dir("holds");
        let dir = |name: &str, files: &[&str]| {
            let d = root.join(name);
            fs::create_dir_all(&d).unwrap();
            for f in files {
                fs::write(d.join(f), b"x").unwrap();
            }
            d
        };
        assert!(!holds_candela(&root.join("missing")));
        assert!(!holds_candela(&dir("empty", &[])));
        assert!(holds_candela(&dir("zip", &["candela.exe", "notes.txt"])));
        // The service is gone (in use files stayed after an uninstall), the list isn't.
        assert!(holds_candela(&dir("listed", &["candela-files.txt", "candela-app.exe"])));
        // The uninstaller alone, as it is for a moment after uninstalling.
        assert!(holds_candela(&dir("uninstalled", &["uninstall.exe"])));
        assert!(!holds_candela(&dir("other", &["uninstall.exe", "README.txt"])));
        assert!(!holds_candela(&dir("readme", &["README.txt"])));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_failed_swap_puts_everything_back() {
        let dir = temp_dir("rollback");
        let staged = dir.join("staged");
        fs::create_dir_all(&staged).unwrap();
        fs::write(dir.join("candela.exe"), b"old service").unwrap();
        fs::write(staged.join("candela.exe"), b"new service").unwrap();
        let files = vec![
            ("candela.exe".to_string(), staged.join("candela.exe")),
            ("missing.bin".to_string(), staged.join("missing.bin")),
        ];
        assert!(swap_in(&files, &dir, true).unwrap_err().to_string().contains("missing.bin"));
        assert_eq!(fs::read(dir.join("candela.exe")).unwrap(), b"old service");
        assert!(!dir.join("missing.bin").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_leftover_in_use_gets_a_new_aside_name() {
        let dir = temp_dir("aside");
        fs::write(dir.join("candela.exe"), b"service 2").unwrap();
        fs::write(dir.join("candela-app.exe"), b"app 2").unwrap();
        // A leftover that can't be deleted (here a folder, as a running program's
        // file would be on Windows).
        fs::create_dir_all(dir.join("candela-app.exe.old").join("busy")).unwrap();
        assert_eq!(
            aside_name(&dir, "candela-app.exe"),
            dir.join("candela-app.exe.1.old")
        );
        install(&sample(), &[], &dir).unwrap();
        assert_eq!(fs::read(dir.join("candela-app.exe")).unwrap(), b"app");
        assert!(!dir.join("candela-app.exe.1.old").exists());
        assert!(dir.join("candela-app.exe.old").is_dir());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_damaged_file_stops_the_install_before_anything_changes() {
        let dir = temp_dir("damaged");
        fs::write(dir.join("candela.exe"), b"old service").unwrap();
        let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let stored = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        z.start_file("candela/candela.exe", stored).unwrap();
        z.write_all(b"service service service").unwrap();
        let mut zip = z.finish().unwrap().into_inner();
        // Flip a byte of the stored data: the checksum no longer matches.
        let at = zip.windows(7).position(|w| w == b"service").unwrap();
        zip[at] ^= 0xFF;
        let e = install(&zip, &[], &dir).unwrap_err().to_string();
        assert!(e.contains("damaged"), "{e}");
        assert_eq!(fs::read(dir.join("candela.exe")).unwrap(), b"old service");
        assert!(!dir.join(STAGING).exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_uninstaller_about_to_go_leaves_its_name_to_the_next_one() {
        let dir = temp_dir("uninstaller-aside");
        let exe = dir.join("uninstall.exe");
        fs::write(&exe, b"the old one").unwrap();
        let aside = set_aside(&exe);
        assert_eq!(aside, dir.join("uninstall.exe.old"));
        assert!(!exe.exists());
        // Installed again before the old one is deleted: only the old one goes.
        fs::write(&exe, b"the new one").unwrap();
        fs::remove_file(&aside).unwrap();
        assert_eq!(fs::read(&exe).unwrap(), b"the new one");
        // One that stays (nothing deleted it) is Candela's to the next Setup and uninstaller.
        let name = aside.file_name().unwrap().to_string_lossy().into_owned();
        assert!(crate::removal::is_leftover_of(&name, &["uninstall.exe".to_string()]));
        // Without a file to rename, its place stays as it was.
        assert_eq!(set_aside(&dir.join("gone.exe")), dir.join("gone.exe"));
        fs::remove_dir_all(&dir).unwrap();
    }
}
