//! Getting an update's files onto the disk before anything counts on them.
//!
//! The system keeps what programs write in memory for a while. Without these
//! flushes, a power cut soon after an update could leave the swapped-in
//! `candela(.exe)` empty (its name on the disk, its bytes not), and the code that
//! puts the old version back is in that file. So each unpacked file is flushed
//! before the swap ([`sync_file`]), and the program folder after it
//! ([`sync_dir`]), before the journal says the update is on trial.
//!
//! Folders: on Unix a folder is opened and flushed like a file. On Windows the
//! standard library can't open a folder at all; one opened with
//! `FILE_FLAG_BACKUP_SEMANTICS` and write access takes `FlushFileBuffers` like a
//! file does, which writes out NTFS's log with the renames in it. Where even
//! that is refused, flushing the files that were moved in does the same: their
//! new names are part of what NTFS writes out for them.

use std::fs::File;
use std::io;
use std::path::Path;

/// Flushes `file` (at `path`) to the disk: its bytes, size and times.
pub fn sync_file(file: &File, path: &Path) -> io::Result<()> {
    file.sync_all()?;
    #[cfg(test)]
    tests::record(Synced::File(path.to_path_buf()));
    let _ = path;
    Ok(())
}

/// Flushes the list of names in folder `dir` (renames, new and deleted files).
pub fn sync_dir(dir: &Path) -> io::Result<()> {
    open_dir(dir)?.sync_all()?;
    #[cfg(test)]
    tests::record(Synced::Dir(dir.to_path_buf(), tests::names(dir)));
    Ok(())
}

/// After files `names` were moved into folder `dir`: flushes the folder, or where
/// a folder can't be flushed (Windows, without write access to it), each of those
/// files. Best effort: a failure is logged, as the files' bytes are on the disk
/// already and the journal undoes a swap cut short.
pub fn sync_moved_in<'a>(dir: &Path, names: impl IntoIterator<Item = &'a str>) {
    let Err(e) = sync_dir(dir) else {
        return;
    };
    if cfg!(windows) {
        tracing::debug!("{} can't be flushed as a folder ({e}); flushing its new files", dir.display());
        for name in names {
            let path = dir.join(name);
            let flushed = std::fs::OpenOptions::new()
                .write(true)
                .open(&path)
                .and_then(|f| sync_file(&f, &path));
            if let Err(e) = flushed {
                tracing::warn!("{} could not be flushed to the disk: {e}", path.display());
            }
        }
    } else {
        tracing::warn!("{} could not be flushed to the disk: {e}", dir.display());
    }
}

#[cfg(unix)]
fn open_dir(dir: &Path) -> io::Result<File> {
    File::open(dir)
}

/// A folder handle that takes `FlushFileBuffers`: write access, and the flag
/// that lets `CreateFileW` open folders.
#[cfg(windows)]
fn open_dir(dir: &Path) -> io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(dir)
}

#[cfg(not(any(unix, windows)))]
fn open_dir(dir: &Path) -> io::Result<File> {
    File::open(dir)
}

/// What was flushed, in order (tests only).
#[cfg(test)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Synced {
    File(std::path::PathBuf),
    /// A folder, with the names in it at that moment.
    Dir(std::path::PathBuf, Vec<String>),
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::cell::RefCell;

    thread_local! {
        static LOG: RefCell<Vec<Synced>> = const { RefCell::new(Vec::new()) };
    }

    pub(super) fn record(s: Synced) {
        LOG.with(|l| l.borrow_mut().push(s));
    }

    pub(super) fn names(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .map(|rd| rd.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect())
            .unwrap_or_default();
        names.sort();
        names
    }

    /// What this thread flushed since the last call.
    pub fn take() -> Vec<Synced> {
        LOG.with(|l| std::mem::take(&mut *l.borrow_mut()))
    }

    #[test]
    fn files_and_folders_are_flushed_or_say_why_not() {
        let dir = std::env::temp_dir().join(format!("candela-durable-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.bin");
        let f = File::create(&path).unwrap();
        take();
        sync_file(&f, &path).unwrap();
        // A folder opens for flushing on every system (on Windows only with the
        // backup flag and write access).
        sync_dir(&dir).unwrap();
        assert_eq!(take(), vec![Synced::File(path.clone()), Synced::Dir(dir.clone(), vec!["a.bin".into()])]);
        assert!(sync_dir(&dir.join("missing")).is_err());
        // Best effort: nothing to report, and nothing flushed for a missing folder.
        sync_moved_in(&dir.join("missing"), ["a.bin"]);
        assert!(take().is_empty());
        drop(f);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
