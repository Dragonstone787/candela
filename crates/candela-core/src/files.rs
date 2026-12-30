//! Writing Candela's files: whole or not at all, and never through a link another
//! program put there while Candela has administrator rights.
//!
//! Every file Candela writes in one go goes through [`write_atomic`]: the
//! service's configuration and the instance file (both [`write_atomic_private`]),
//! adapters, push tokens, components, device captures, the list of its program
//! files, the update journal and the Chroma library (through `candela_games::files`, which knows whether the service has
//! administrator rights), and the tray app's settings and Setup's list of program
//! files (the tray app and Setup include this file as it is: it needs the standard
//! library only).
//!
//! - **Whole or not at all.** The bytes go to a temporary file of this write's own
//!   next to the file (`.<name>.<process>-<n>.tmp`, created exclusively, so never
//!   one that is there already, nor through a link put under that name), are
//!   flushed to the disk, and the temporary file is renamed over the file. On Unix
//!   the folder is flushed too, so the rename survives a power cut. Two writes of
//!   one file at once each have a temporary file of their own and the last rename
//!   wins: a reader sees the old file or a new one, never half of one.
//! - **No links while elevated** (`refuse_links`). The user's folders can be
//!   changed by any program the user runs. While Candela has administrator rights
//!   (or runs as root), such a program could replace a file or a folder with a link
//!   (a symbolic link or, on Windows, a junction or another reparse point) and so
//!   make Candela write where that program itself can't. So then the folder, the
//!   folders above it up to Candela's own (at least one) and an existing file of that
//!   name must not be links. Without
//!   those rights links are followed as usual: nothing is gained by them then, and
//!   a folder kept elsewhere (a dotfiles repository, another drive) keeps working.
//!   On Windows the folder is also held in its place until the file is written,
//!   renamed or deleted ([`in_place`]), and that is done by its real path, so no link
//!   can be swapped in between the check and what goes by the name. A link above
//!   Candela's own folder isn't refused: a whole user profile may be kept on another
//!   drive through one. [`read`] reads a file by the same rule.
//! - **Private files** ([`write_atomic_private`]): a file that holds a token, a
//!   pairing code or a secret is the user's alone from the start. Its temporary
//!   file is made so before a byte goes into it (mode 0600 on Unix; on Windows it is
//!   shared with nobody and gets an access list of the user alone), and the rename
//!   carries that over to the file it replaces.

use std::fs::{File, Metadata, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

/// Windows' `FILE_ATTRIBUTE_REPARSE_POINT`: symbolic links, junctions and the other
/// reparse points.
#[cfg(windows)]
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;

/// How often a rename that Windows refuses for a moment is tried.
const RENAME_TRIES: u32 = 6;

/// What the handle of a private file's temporary file may do on Windows: write
/// (`GENERIC_WRITE`) and read and change its access list (`READ_CONTROL`,
/// `WRITE_DAC`).
#[cfg(windows)]
const PRIVATE_ACCESS: u32 = 0x4000_0000 | 0x0002_0000 | 0x0004_0000;

/// What makes an open file the user's alone, where the standard library can't (an
/// access list on Windows). An error stops the write.
pub type Restrict<'a> = &'a dyn Fn(&File) -> io::Result<()>;

/// Whether an entry is a link, from its own metadata (`symlink_metadata`, or an
/// opened file's when it was opened without following a link).
pub fn is_link(meta: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 || meta.file_type().is_symlink()
    }
    #[cfg(not(windows))]
    {
        meta.file_type().is_symlink()
    }
}

/// The error for a link where none may be. [`is_link_error`] tells it from others
/// by its kind, not by its words.
pub fn link_error(path: &Path) -> io::Error {
    io::Error::other(LinkRefused(format!(
        "{} is a link (a symbolic link or junction): while Candela runs with administrator \
         rights it doesn't follow links in its folders, so another program can't point it at \
         files elsewhere",
        path.display()
    )))
}

/// Whether `e` is [`link_error`]'s.
pub fn is_link_error(e: &io::Error) -> bool {
    e.get_ref().is_some_and(|inner| inner.is::<LinkRefused>())
}

/// What [`link_error`]'s error holds: its words, and a kind of its own.
#[derive(Debug)]
struct LinkRefused(String);

impl std::fmt::Display for LinkRefused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for LinkRefused {}

/// Folder `dir` and those above it that must not be links: up to Candela's own, the one
/// named `candela`, and at least the one above.
fn own_folders(dir: &Path) -> impl Iterator<Item = &Path> {
    let folders = || dir.ancestors().filter(|d| d.file_name().is_some());
    let own = folders().position(|d| d.file_name().is_some_and(|n| n.eq_ignore_ascii_case("candela")));
    folders().take(own.map_or(2, |at| (at + 1).max(2)))
}

/// With `refuse_links`, checks that folder `dir` and the folders above it, up to
/// Candela's own and at least one, are not links. A folder that doesn't exist (yet) is
/// fine.
pub fn check_dir(dir: &Path, refuse_links: bool) -> io::Result<()> {
    if !refuse_links {
        return Ok(());
    }
    for d in own_folders(dir) {
        match std::fs::symlink_metadata(d) {
            Ok(meta) if is_link(&meta) => return Err(link_error(d)),
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

/// Holds a folder in its place for as long as it exists (see [`hold`]).
struct Held {
    /// The folder's path without links (Windows), which stays right meanwhile.
    folder: PathBuf,
    #[cfg(windows)]
    _marker: File,
}

/// Holds folder `dir` in its place, on Windows: puts an empty marker file in it that
/// nobody else can open, delete or rename while it is open, and which goes when it is
/// closed.
/// While there is an open file in a folder, neither that folder nor one above it can be
/// renamed or deleted, and as they aren't empty none can be made a link where it is.
///
/// The marker is then asked where it really is. That must be the folder asked for,
/// through no link in [`own_folders`]: true once, it stays true. Elsewhere this does
/// nothing.
fn hold(dir: &Path) -> io::Result<Held> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        /// `GENERIC_WRITE` and `DELETE`.
        const ACCESS: u32 = 0x4000_0000 | 0x0001_0000;
        /// `FILE_FLAG_DELETE_ON_CLOSE` and `FILE_FLAG_OPEN_REPARSE_POINT`.
        const FLAGS: u32 = 0x0400_0000 | 0x0020_0000;
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        options.access_mode(ACCESS).share_mode(0).custom_flags(FLAGS);
        let (path, marker) = own_file(dir, "candela", &options)?;
        // What is above Candela's folders may be a link: what it leads to counts.
        let asked = std::path::absolute(dir)?;
        let there = match own_folders(&asked).last().and_then(Path::parent) {
            Some(above) => std::fs::canonicalize(above)?.join(asked.strip_prefix(above).unwrap_or(&asked)),
            None => std::fs::canonicalize(&asked)?,
        };
        let really = final_path(&marker)?;
        let lower = |p: &Path| p.to_string_lossy().to_lowercase();
        match really.parent() {
            Some(folder) if lower(&really) == lower(&there.join(path.file_name().unwrap_or_default())) => {
                Ok(Held { folder: folder.to_path_buf(), _marker: marker })
            }
            _ => Err(link_error(dir)),
        }
    }
    #[cfg(not(windows))]
    Ok(Held { folder: dir.to_path_buf() })
}

/// Where an open file really is: its path without links, as `std::fs::canonicalize`
/// writes it.
#[cfg(windows)]
fn final_path(file: &File) -> io::Result<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use std::os::windows::io::{AsRawHandle, RawHandle};
    // Declared here as this file needs the standard library only (see the top), which
    // links kernel32 itself.
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetFinalPathNameByHandleW(file: RawHandle, path: *mut u16, len: u32, flags: u32) -> u32;
    }
    let mut buf = vec![0u16; 512];
    loop {
        // SAFETY: an open handle of `file`, and a buffer of the length given.
        let n = unsafe { GetFinalPathNameByHandleW(file.as_raw_handle(), buf.as_mut_ptr(), buf.len() as u32, 0) } as usize;
        if n == 0 {
            return Err(io::Error::last_os_error());
        }
        if n < buf.len() {
            return Ok(std::ffi::OsString::from_wide(&buf[..n]).into());
        }
        // Too short: `n` is what it needs, with the NUL.
        buf.resize(n + 1, 0);
    }
}

/// Does `act`, which goes by the name of a file or folder (creates, renames or deletes
/// it), and is given its path for that. With `refuse_links` the folder it is in and
/// those above it ([`own_folders`]) must not be links, and on Windows they stay in
/// their place meanwhile; the path given is then the one without links ([`hold`]).
pub fn in_place<T>(path: &Path, refuse_links: bool, act: impl FnOnce(&Path) -> io::Result<T>) -> io::Result<T> {
    let dir = folder_of(path);
    check_dir(dir, refuse_links)?;
    let (true, Some(name)) = (refuse_links, path.file_name()) else {
        return act(path);
    };
    let held = hold(dir)?;
    act(&held.folder.join(name))
}

/// Creates `dir` and what is missing above it; with `refuse_links` nothing is created
/// through a link ([`in_place`]).
pub fn make_dir(dir: &Path, refuse_links: bool) -> io::Result<()> {
    if !refuse_links {
        return std::fs::create_dir_all(dir);
    }
    check_dir(dir, true)?;
    if dir.as_os_str().is_empty() || dir.is_dir() {
        return Ok(());
    }
    if let Some(above) = dir.parent() {
        make_dir(above, true)?;
    }
    in_place(dir, true, |dir| match std::fs::create_dir(dir) {
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists && dir.is_dir() => Ok(()),
        made => made,
    })
}

/// Whether [`write`] refuses links.
static REFUSE_LINKS: AtomicBool = AtomicBool::new(false);

/// Says at the start whether this process has administrator rights, for the parts of
/// Candela that write files and don't know it ([`write`]).
pub fn refuse_links(refuse: bool) {
    REFUSE_LINKS.store(refuse, Ordering::Relaxed);
}

/// [`write_atomic`] for the crates that can't tell whether Candela has administrator
/// rights: it goes by [`refuse_links`], and so do [`remove`] and [`rename`].
pub fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    write_atomic(path, bytes, REFUSE_LINKS.load(Ordering::Relaxed))
}

/// Deletes a file; a link in its place is deleted itself, never what it leads to.
pub fn remove(path: &Path) -> io::Result<()> {
    in_place(path, REFUSE_LINKS.load(Ordering::Relaxed), |path| std::fs::remove_file(path))
}

/// Reads a whole file, with the time it was last written (`None` where the system
/// doesn't tell it). It goes by [`refuse_links`], as [`write`] and [`remove`] do: while
/// links are refused, nothing is read through a link in the file's place, the folder's
/// or one above it up to Candela's own ([`in_place`]).
pub fn read(path: &Path) -> io::Result<(Vec<u8>, Option<SystemTime>)> {
    read_with(path, REFUSE_LINKS.load(Ordering::Relaxed))
}

/// [`read`], with `refuse_links` given.
fn read_with(path: &Path, refuse_links: bool) -> io::Result<(Vec<u8>, Option<SystemTime>)> {
    in_place(path, refuse_links, |path| read_held(path, refuse_links))
}

/// [`read`], with the folder checked and held. With `refuse_links` the file opened
/// must be the entry at `path` itself, not what a link there leads to: on Windows a
/// link is opened as itself and refused; elsewhere the entry is looked at without
/// following a link, and the file opened must be that one (so a link swapped in
/// between is refused too).
fn read_held(path: &Path, refuse_links: bool) -> io::Result<(Vec<u8>, Option<SystemTime>)> {
    use std::io::Read;
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    if refuse_links {
        use std::os::windows::fs::OpenOptionsExt;
        /// `FILE_FLAG_OPEN_REPARSE_POINT`: a link is opened as itself.
        const OPEN_LINK: u32 = 0x0020_0000;
        options.custom_flags(OPEN_LINK);
    }
    #[cfg(unix)]
    let entry = match refuse_links {
        true => Some(std::fs::symlink_metadata(path)?),
        false => None,
    };
    let mut file = options.open(path)?;
    let meta = file.metadata()?;
    #[cfg(windows)]
    if refuse_links && is_link(&meta) {
        return Err(link_error(path));
    }
    #[cfg(unix)]
    if let Some(entry) = entry {
        use std::os::unix::fs::MetadataExt;
        if is_link(&entry) || (entry.dev(), entry.ino()) != (meta.dev(), meta.ino()) {
            return Err(link_error(path));
        }
    }
    #[cfg(not(any(windows, unix)))]
    let _ = refuse_links;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    Ok((bytes, meta.modified().ok()))
}

/// Gives a file another name in the same folder; one another program holds for
/// the moment is tried again a few times (see [`rename_over`]).
pub fn rename(from: &Path, to: &Path) -> io::Result<()> {
    debug_assert_eq!(from.parent(), to.parent());
    let name = to.file_name().unwrap_or_default();
    in_place(from, REFUSE_LINKS.load(Ordering::Relaxed), |from| rename_over(from, &from.with_file_name(name)))
}

/// The folder `path` is in (`.` for a bare file name).
fn folder_of(path: &Path) -> &Path {
    path.parent()
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

/// Writes the file at `path` atomically (see the module notes): creates its folder
/// when missing, and with `refuse_links` (Candela has administrator rights) refuses
/// links in the folder's place, its parent's and the file's.
pub fn write_atomic(path: &Path, bytes: &[u8], refuse_links: bool) -> io::Result<()> {
    write_whole(path, bytes, refuse_links, None)
}

/// Writes a file only the user may read, like [`write_atomic`] (see the module
/// notes): its temporary file is the user's alone before anything is written to it,
/// mode 0600 on Unix whatever the umask, and on Windows shared with nobody until
/// `restrict` has given it its access list (`candela_games::files` has one of the
/// user alone). It replaces a file that others could read.
pub fn write_atomic_private(path: &Path, bytes: &[u8], refuse_links: bool, restrict: Restrict<'_>) -> io::Result<()> {
    write_whole(path, bytes, refuse_links, Some(restrict))
}

fn write_whole(path: &Path, bytes: &[u8], refuse_links: bool, restrict: Option<Restrict<'_>>) -> io::Result<()> {
    let dir = folder_of(path);
    make_dir(dir, refuse_links)?;
    in_place(path, refuse_links, |path| write_held(path, bytes, refuse_links, restrict))
}

/// [`write_whole`], with the folder there and held.
fn write_held(path: &Path, bytes: &[u8], refuse_links: bool, restrict: Option<Restrict<'_>>) -> io::Result<()> {
    if refuse_links
        && let Ok(meta) = std::fs::symlink_metadata(path)
        && is_link(&meta)
    {
        return Err(link_error(path));
    }
    let (tmp, mut file) = temporary(path, restrict.is_some())?;
    let written = restrict
        .map_or(Ok(()), |restrict| restrict(&file))
        .and_then(|()| file.write_all(bytes))
        .and_then(|()| file.sync_all());
    drop(file);
    let renamed = written.and_then(|()| rename_over(&tmp, path));
    if renamed.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    renamed?;
    sync_dir(folder_of(path));
    Ok(())
}

/// Creates a temporary file next to `path` ([`own_file`]). A `private` one is created
/// with mode 0600 (Unix), or shared with nobody and open to have its access list
/// changed (Windows).
fn temporary(path: &Path, private: bool) -> io::Result<(PathBuf, File)> {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    if private {
        private_options(&mut options);
    }
    let (tmp, file) = own_file(folder_of(path), &name, &options)?;
    if private {
        only_the_owners(&file);
    }
    Ok((tmp, file))
}

/// Creates a file in `dir` under a name nobody uses yet, `.<name>.<process>-<n>.tmp`,
/// with `options`: `create_new`, so a file or a link already under that name makes it
/// fail instead of being written through.
fn own_file(dir: &Path, name: &str, options: &OpenOptions) -> io::Result<(PathBuf, File)> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    for _ in 0..16 {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = dir.join(format!(".{name}.{}-{n}.tmp", std::process::id()));
        match options.open(&path) {
            Ok(file) => return Ok((path, file)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::other(format!("cannot create a temporary file in {}", dir.display())))
}

/// Options for a private file's temporary file (see [`temporary`]).
fn private_options(options: &mut OpenOptions) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(0).access_mode(PRIVATE_ACCESS);
    }
    #[cfg(not(any(unix, windows)))]
    let _ = options;
}

/// Makes a new private file's mode exactly 0600 (Unix): the umask can only have
/// taken bits away, and a file system without modes (FAT) keeps its own.
fn only_the_owners(file: &File) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = file.set_permissions(std::fs::Permissions::from_mode(0o600));
    }
    #[cfg(not(unix))]
    let _ = file;
}

/// Renames `tmp` over `path`. Windows refuses to replace a file another program
/// holds open without sharing it for deletion (a virus scanner reading it, say), so
/// a refusal is tried again a few times, a little later each time.
fn rename_over(tmp: &Path, path: &Path) -> io::Result<()> {
    let mut tries = 1;
    loop {
        match std::fs::rename(tmp, path) {
            Err(e) if held_for_now(&e, cfg!(windows)) && tries < RENAME_TRIES => {
                std::thread::sleep(Duration::from_millis(20 * u64::from(tries)));
                tries += 1;
            }
            done => return done,
        }
    }
}

/// Whether `e` says another program holds the file for the moment: access
/// refused, and on Windows (`windows`) a sharing or lock violation (errors 32 and
/// 33, which the standard library leaves without a kind).
fn held_for_now(e: &io::Error, windows: bool) -> bool {
    e.kind() == io::ErrorKind::PermissionDenied || (windows && matches!(e.raw_os_error(), Some(32 | 33)))
}

/// Flushes the folder's entry list, so a rename in it survives a power cut (Unix;
/// Windows' file system journals renames itself).
#[cfg(unix)]
fn sync_dir(dir: &Path) {
    if let Ok(d) = File::open(dir) {
        let _ = d.sync_all();
    }
}

#[cfg(not(unix))]
fn sync_dir(_dir: &Path) {}

/// Whether `file` (a name in the same folder) is a temporary file of a write of the
/// file named `name`: `.<name>.<anything>.tmp` as [`write_atomic`] names them, and
/// `<name>.tmp`, `.<name>.tmp` and `<name>.<anything>.tmp` as earlier versions of
/// Candela did. Names compare without regard to case (Windows').
pub fn is_temporary_of(file: &str, name: &str) -> bool {
    let (file, name) = (file.to_ascii_lowercase(), name.to_ascii_lowercase());
    if name.is_empty() {
        return false;
    }
    let file = file.strip_prefix('.').unwrap_or(&file);
    file.strip_prefix(name.as_str())
        .is_some_and(|rest| rest == ".tmp" || (rest.starts_with('.') && rest.ends_with(".tmp") && rest.len() > 5))
}

/// Deletes the temporary files of writes of `path` (see [`is_temporary_of`]) that
/// ended without cleaning up after themselves (a crash, a power cut), once they are
/// older than `age`, so a write still going on keeps its own.
pub fn remove_stale_temporaries(path: &Path, age: Duration) {
    let Some(name) = path.file_name().map(|n| n.to_string_lossy().into_owned()) else {
        return;
    };
    let Ok(entries) = std::fs::read_dir(folder_of(path)) else {
        return;
    };
    for entry in entries.flatten() {
        let file = entry.file_name().to_string_lossy().into_owned();
        if !is_temporary_of(&file, &name) {
            continue;
        }
        // Its own metadata: a link is removed itself, never followed.
        let old = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|elapsed| elapsed >= age);
        if old {
            let _ = remove(&entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file a virus scanner or a backup holds is tried again: access refused
    /// anywhere, Windows' sharing and lock violations there only.
    #[test]
    fn a_file_held_for_now_is_tried_again() {
        assert!(held_for_now(&io::Error::from(io::ErrorKind::PermissionDenied), false));
        for code in [32, 33] {
            assert!(held_for_now(&io::Error::from_raw_os_error(code), true), "{code}");
            assert!(!held_for_now(&io::Error::from_raw_os_error(code), false), "{code}");
        }
        assert!(!held_for_now(&io::Error::from(io::ErrorKind::NotFound), true));
    }
    use std::sync::Arc;
    use std::time::SystemTime;

    /// A fresh, empty folder of the test's own.
    struct Dir(PathBuf);

    impl Dir {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("candela-core-files-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn names(&self, sub: &str) -> Vec<String> {
            let mut names: Vec<String> = std::fs::read_dir(self.0.join(sub))
                .unwrap()
                .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            names
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_write_replaces_the_file_whole_and_leaves_nothing_behind() {
        let dir = Dir::new("write");
        let path = dir.0.join("settings").join("config.json");
        write_atomic(&path, b"{}\n", true).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"{}\n", "the folder is made");
        write_atomic(&path, b"{\"fps\": 60}\n", true).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"{\"fps\": 60}\n");
        assert_eq!(dir.names("settings"), ["config.json"], "no temporary file left");
    }

    #[test]
    fn private_files_are_the_users_alone_from_the_start() {
        let dir = Dir::new("private");
        let path = dir.0.join("config.json");
        // A file an earlier version left readable by others.
        std::fs::write(&path, b"{}").unwrap();
        #[cfg(unix)]
        let mode = |p: &Path| {
            use std::os::unix::fs::PermissionsExt;
            std::fs::metadata(p).unwrap().permissions().mode() & 0o777
        };
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        }
        let restricted = std::cell::Cell::new(0);
        let restrict = |file: &File| -> io::Result<()> {
            // The new temporary file, nothing in it yet, and the user's alone already.
            assert_eq!(file.metadata()?.len(), 0);
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                assert_eq!(file.metadata()?.permissions().mode() & 0o777, 0o600);
            }
            // On Windows nobody else can open it meanwhile, not even this process.
            #[cfg(windows)]
            for name in dir.names("") {
                if name.ends_with(".tmp") {
                    assert!(File::open(dir.0.join(&name)).is_err(), "{name} is shared");
                }
            }
            restricted.set(restricted.get() + 1);
            Ok(())
        };
        write_atomic_private(&path, b"{\"token\": \"x\"}", true, &restrict).unwrap();
        assert_eq!(restricted.get(), 1);
        assert_eq!(std::fs::read(&path).unwrap(), b"{\"token\": \"x\"}");
        #[cfg(unix)]
        assert_eq!(mode(&path), 0o600, "the file it replaced was 0644");
        assert_eq!(dir.names(""), ["config.json"], "no temporary file left");

        // A new one, in a new folder.
        let new = dir.0.join("data").join("instance.json");
        write_atomic_private(&new, b"{}", true, &restrict).unwrap();
        #[cfg(unix)]
        assert_eq!(mode(&new), 0o600);

        // When the file can't be made private, nothing is written.
        let refuse = |_: &File| -> io::Result<()> { Err(io::Error::other("no access list")) };
        let e = write_atomic_private(&path, b"{\"token\": \"y\"}", true, &refuse).unwrap_err();
        assert!(e.to_string().contains("no access list"), "{e}");
        assert_eq!(std::fs::read(&path).unwrap(), b"{\"token\": \"x\"}");
        assert_eq!(dir.names(""), ["config.json", "data"], "no temporary file left");
    }

    #[test]
    fn writes_of_one_file_at_once_never_mix() {
        let dir = Dir::new("race");
        let path = Arc::new(dir.0.join("adapter.json"));
        // Each writer writes its own letter, many times over: a mixed or half
        // written file would show another letter, or a short file.
        let writers: Vec<_> = (b'a'..b'i')
            .map(|letter| {
                let path = Arc::clone(&path);
                std::thread::spawn(move || {
                    for _ in 0..20 {
                        write_atomic(&path, &[letter; 4096], false).unwrap();
                    }
                })
            })
            .collect();
        let reader = {
            let path = Arc::clone(&path);
            std::thread::spawn(move || {
                for _ in 0..400 {
                    if let Ok(bytes) = std::fs::read(&*path) {
                        assert_eq!(bytes.len(), 4096, "never half a file");
                        assert!(bytes.iter().all(|b| *b == bytes[0]), "never two writes mixed");
                    }
                }
            })
        };
        for w in writers {
            w.join().unwrap();
        }
        reader.join().unwrap();
        assert_eq!(dir.names(""), ["adapter.json"], "no temporary file left");
    }

    #[test]
    fn a_failed_write_leaves_what_was_there_and_no_temporary_file() {
        let dir = Dir::new("failed");
        // A folder with something in it where the file should go: the rename fails.
        let blocked = dir.0.join("library.json");
        std::fs::create_dir_all(blocked.join("inside")).unwrap();
        assert!(write_atomic(&blocked, b"new", false).is_err());
        assert!(blocked.join("inside").is_dir());
        assert_eq!(dir.names(""), ["library.json"], "no temporary file left");
    }

    #[test]
    fn a_link_error_is_told_by_its_kind_not_its_words() {
        let e = link_error(Path::new("folder/file.json"));
        assert!(is_link_error(&e));
        assert!(e.to_string().contains("folder/file.json is a link"), "{e}");
        // Words about links, or a path with "link" in it, don't make one.
        assert!(!is_link_error(&io::Error::other("Steam\\links\\file is a link")));
        assert!(!is_link_error(&io::Error::new(io::ErrorKind::NotFound, "linked")));
        assert!(!is_link_error(&io::Error::from(io::ErrorKind::PermissionDenied)));
    }

    #[cfg(unix)]
    #[test]
    fn links_are_refused_only_when_asked() {
        use std::os::unix::fs::symlink;
        let dir = Dir::new("links");
        let elsewhere = dir.0.join("elsewhere");
        std::fs::create_dir_all(&elsewhere).unwrap();
        std::fs::write(elsewhere.join("secret.json"), "secret").unwrap();

        // A file of the folder that links elsewhere: never written through.
        let settings = dir.0.join("settings");
        std::fs::create_dir_all(&settings).unwrap();
        symlink(elsewhere.join("secret.json"), settings.join("config.json")).unwrap();
        let e = write_atomic(&settings.join("config.json"), b"{}", true).unwrap_err();
        assert!(e.to_string().contains("is a link"), "{e}");
        assert!(is_link_error(&e), "{e}");
        assert_eq!(std::fs::read_to_string(elsewhere.join("secret.json")).unwrap(), "secret");
        // Without the rights the link itself is replaced (never written through).
        write_atomic(&settings.join("config.json"), b"{}", false).unwrap();
        assert_eq!(std::fs::read_to_string(elsewhere.join("secret.json")).unwrap(), "secret");
        assert_eq!(std::fs::read(settings.join("config.json")).unwrap(), b"{}");

        // The folder, or the folder above it, as a link.
        let linked = dir.0.join("linked");
        symlink(&elsewhere, &linked).unwrap();
        assert!(write_atomic(&linked.join("new.json"), b"{}", true).is_err());
        assert!(write_atomic(&linked.join("sub").join("new.json"), b"{}", true).is_err());
        assert!(!elsewhere.join("new.json").exists() && !elsewhere.join("sub").exists());
        assert!(check_dir(&linked, false).is_ok());
        // A folder that doesn't exist yet is fine.
        assert!(check_dir(&dir.0.join("missing"), true).is_ok());

        // A link planted under a temporary file's name makes the creation fail.
        let planted = settings.join(format!(".x.json.{}-0.tmp", std::process::id()));
        symlink(elsewhere.join("secret.json"), &planted).unwrap();
        let e = OpenOptions::new().write(true).create_new(true).open(&planted).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read_to_string(elsewhere.join("secret.json")).unwrap(), "secret");
    }

    /// On every system: a file that isn't a link is read whole, with the time it was
    /// last written, whether links are refused or not (on Windows the file is then
    /// opened as itself, never through a link, and its folder held meanwhile).
    #[test]
    fn a_read_gives_the_whole_file_and_when_it_was_last_written() {
        let dir = Dir::new("read-plain");
        let path = dir.0.join("settings").join("memo.json");
        write_atomic(&path, b"{\"slots\": [1]}", true).unwrap();
        let when = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        File::options().write(true).open(&path).unwrap().set_modified(when).unwrap();
        for refuse in [true, false] {
            assert_eq!(read_with(&path, refuse).unwrap(), (b"{\"slots\": [1]}".to_vec(), Some(when)), "{refuse}");
        }
        assert_eq!(dir.names("settings"), ["memo.json"], "nothing left beside it");
        let missing = read_with(&dir.0.join("settings").join("missing.json"), true).unwrap_err();
        assert_eq!(missing.kind(), io::ErrorKind::NotFound);
    }

    /// A file is read by the rule it is written by: while links are refused, not
    /// through a link in the file's place or the folder's; without the rights links are
    /// followed. The time it was last written comes with it.
    #[cfg(unix)]
    #[test]
    fn a_read_goes_through_no_link_while_links_are_refused() {
        use std::os::unix::fs::symlink;
        let dir = Dir::new("read");
        let elsewhere = dir.0.join("elsewhere");
        std::fs::create_dir_all(&elsewhere).unwrap();
        std::fs::write(elsewhere.join("secret.json"), "secret").unwrap();
        let settings = dir.0.join("settings");
        std::fs::create_dir_all(&settings).unwrap();
        let own = settings.join("own.json");
        std::fs::write(&own, "own").unwrap();
        let when = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        File::options().write(true).open(&own).unwrap().set_modified(when).unwrap();
        assert_eq!(read_with(&own, true).unwrap(), (b"own".to_vec(), Some(when)));
        // A link in the file's place.
        symlink(elsewhere.join("secret.json"), settings.join("config.json")).unwrap();
        let e = read_with(&settings.join("config.json"), true).unwrap_err();
        assert!(e.to_string().contains("is a link"), "{e}");
        assert_eq!(read_with(&settings.join("config.json"), false).unwrap().0, b"secret");
        // The folder as a link.
        let linked = dir.0.join("linked");
        symlink(&elsewhere, &linked).unwrap();
        assert!(read_with(&linked.join("secret.json"), true).is_err());
        assert_eq!(read_with(&linked.join("secret.json"), false).unwrap().0, b"secret");
        // A file that isn't there.
        assert_eq!(read_with(&settings.join("missing.json"), true).unwrap_err().kind(), io::ErrorKind::NotFound);
    }

    /// What another program could do between the check and the rename: nothing while
    /// the folder is held.
    #[cfg(windows)]
    #[test]
    fn a_held_folder_cannot_be_swapped_for_a_link() {
        let dir = Dir::new("held");
        let above = dir.0.join("above");
        let folder = above.join("settings");
        std::fs::create_dir_all(&folder).unwrap();
        let held = hold(&folder).unwrap();
        // It stays usable meanwhile, for others and for a second one who holds it.
        write_atomic(&folder.join("config.json"), b"{}", true).unwrap();
        write_atomic(&folder.join("config.json"), b"{ }", false).unwrap();
        std::fs::rename(folder.join("config.json"), folder.join("old.json")).unwrap();
        // But neither it nor the folder above it can be moved away, and it can't be
        // emptied, which it would have to be to become a link.
        assert!(std::fs::rename(&folder, above.join("moved")).is_err());
        assert!(std::fs::rename(&above, dir.0.join("moved")).is_err());
        assert!(std::fs::remove_dir_all(&folder).is_err());
        let names = dir.names("above/settings");
        let marker = names.iter().find(|n| n.starts_with(".candela.")).unwrap();
        assert!(std::fs::rename(folder.join(marker), dir.0.join("marker")).is_err());
        assert!(std::fs::remove_file(folder.join(marker)).is_err());
        drop(held);
        let _ = std::fs::remove_file(folder.join("old.json"));
        assert!(dir.names("above/settings").is_empty(), "nothing is left behind");
        std::fs::rename(&folder, above.join("moved")).unwrap();
    }

    /// A folder that is a link already, and the one above it: nothing is written,
    /// renamed, deleted or created there. Higher up a link is fine.
    #[cfg(windows)]
    #[test]
    fn nothing_goes_through_a_junction() {
        let junction = |at: &Path, to: &Path| {
            let done = std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(at).arg(to).output().unwrap();
            assert!(done.status.success(), "{done:?}");
        };
        let dir = Dir::new("junction");
        let real = dir.0.join("elsewhere");
        std::fs::create_dir_all(real.join("candela").join("tunes")).unwrap();
        let secret = real.join("candela").join("tunes").join("secret.json");
        std::fs::write(&secret, "secret").unwrap();
        // The folder itself, and the one above.
        junction(&dir.0.join("tunes"), secret.parent().unwrap());
        junction(&dir.0.join("candela"), &real.join("candela"));
        for folder in [dir.0.join("tunes"), dir.0.join("candela").join("tunes")] {
            assert!(hold(&folder).err().unwrap().to_string().contains("is a link"), "{folder:?}");
            assert!(write_atomic(&folder.join("new.json"), b"{}", true).is_err());
            assert!(in_place(&folder.join("secret.json"), true, |p| std::fs::remove_file(p)).is_err());
            assert!(make_dir(&folder.join("new"), true).is_err());
        }
        assert_eq!(std::fs::read_dir(secret.parent().unwrap()).unwrap().count(), 1);
        // Candela's folder is a real one, a folder above it is not.
        junction(&dir.0.join("profile"), &real);
        let through = dir.0.join("profile").join("Candela").join("tunes");
        write_atomic(&through.join("new.json"), b"{}", true).unwrap();
        make_dir(&through.join("new"), true).unwrap();
        assert!(real.join("candela").join("tunes").join("new").is_dir());
        // What goes by a name goes by the real one, wherever the link leads by then.
        in_place(&through.join("new.json"), true, |p| {
            std::fs::remove_dir(dir.0.join("profile")).unwrap();
            std::fs::remove_file(p)
        })
        .unwrap();
        junction(&dir.0.join("profile"), &real);
        // Candela's own folder is a link, further up than the one above.
        std::fs::create_dir_all(real.join("candela").join("a").join("b")).unwrap();
        let deep = dir.0.join("candela").join("a").join("b").join("x.json");
        assert!(write_atomic(&deep, b"{}", true).is_err());
        for link in ["tunes", "candela", "profile"] {
            std::fs::remove_dir(dir.0.join(link)).unwrap();
        }
    }

    #[test]
    fn folders_are_made_and_files_go_in_place() {
        let dir = Dir::new("in-place");
        let folder = dir.0.join("a").join("b").join("c");
        make_dir(&folder, true).unwrap();
        make_dir(&folder, true).unwrap();
        std::fs::write(folder.join("x"), "x").unwrap();
        in_place(&folder.join("x"), true, |x| std::fs::rename(x, x.with_file_name("y"))).unwrap();
        assert_eq!(dir.names("a/b/c"), ["y"]);
        in_place(&folder.join("y"), true, |y| std::fs::remove_file(y)).unwrap();
        assert!(dir.names("a/b/c").is_empty());
        let gone = in_place(&dir.0.join("none").join("x"), true, |x| std::fs::remove_file(x));
        assert_eq!(gone.unwrap_err().kind(), io::ErrorKind::NotFound);
        assert!(make_dir(&folder.join("..").join("d"), true).is_ok());
    }

    #[test]
    fn folders_that_must_not_be_links() {
        let own = |p: &str| own_folders(Path::new(p)).map(|d| d.to_string_lossy().into_owned()).collect::<Vec<_>>();
        assert_eq!(own("/home/me/.config/candela"), ["/home/me/.config/candela", "/home/me/.config"]);
        assert_eq!(own("/me/Candela/gpu/tunes"), ["/me/Candela/gpu/tunes", "/me/Candela/gpu", "/me/Candela"]);
        assert_eq!(own("/candela/of/another/name"), ["/candela/of/another/name", "/candela/of/another", "/candela/of", "/candela"]);
        assert_eq!(own("/some/where/else"), ["/some/where/else", "/some/where"]);
        assert_eq!(own("/candela"), ["/candela"]);
        assert!(own("/").is_empty() && own("").is_empty() && own(".").is_empty());
    }

    #[test]
    fn temporary_files_are_told_apart() {
        for ours in [
            ".config.json.4242-0.tmp",
            ".CONFIG.JSON.1-17.tmp",
            "config.json.tmp",
            ".config.json.tmp",
            "config.json.4242-0.tmp",
        ] {
            assert!(is_temporary_of(ours, "config.json"), "{ours}");
        }
        for other in [
            "config.json",
            "config.json.bak",
            ".config.json.tmp.old",
            "config.jsonx.tmp",
            ".other.json.1-0.tmp",
            "config.json..tmp",
            ".tmp",
        ] {
            assert!(!is_temporary_of(other, "config.json"), "{other}");
        }
        assert!(!is_temporary_of(".x.tmp", ""));
    }

    #[test]
    fn stale_temporary_files_are_removed_and_fresh_ones_kept() {
        let dir = Dir::new("stale");
        let path = dir.0.join("config.json");
        let old = dir.0.join(".config.json.4242-0.tmp");
        let released = dir.0.join("config.json.tmp");
        let recent = dir.0.join(".config.json.4242-1.tmp");
        let other = dir.0.join(".adapters.json.4242-0.tmp");
        for f in [&old, &released, &recent, &other] {
            std::fs::write(f, "{").unwrap();
        }
        for f in [&old, &released] {
            let file = File::options().write(true).open(f).unwrap();
            file.set_modified(SystemTime::now() - Duration::from_secs(3600)).unwrap();
        }
        remove_stale_temporaries(&path, Duration::from_secs(600));
        assert_eq!(
            dir.names(""),
            [".adapters.json.4242-0.tmp", ".config.json.4242-1.tmp"]
        );
    }
}
