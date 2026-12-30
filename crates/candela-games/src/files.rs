//! Reading, writing and deleting Candela's files in the user's folders: the
//! configuration, adapters, components, captures and the like.
//!
//! The folders can be changed by any program of the user. While Candela has
//! administrator rights (or runs as root), such a program could replace a folder,
//! or a file in it, with a link (a symbolic link or, on Windows, a junction or any
//! other reparse point) and so make Candela read, write or delete files it can't
//! reach itself. So then:
//!
//! - the folder and the folders above it, up to Candela's own, must not be links;
//! - files are opened without following a link in their last component
//!   (`FILE_FLAG_OPEN_REPARSE_POINT` and the file's own attributes on Windows,
//!   `O_NOFOLLOW` on Unix), so swapping a file for a link between a check and the
//!   open doesn't help;
//! - on Windows, the opened file's own path (`GetFinalPathNameByHandleW`) must be
//!   the one asked for: a link in any folder of the path, swapped in at any time
//!   before the open, makes them differ;
//! - files are written whole through a new temporary file of their own (created
//!   exclusively, so a link planted under its name is never written through),
//!   flushed to disk and renamed into place: [`candela_core::files::write_atomic`],
//!   the one writer every file of Candela's goes through;
//! - a log that moves on to its older part ([`move_on`]) is copied between two files
//!   opened and checked as above, not renamed: a rename goes by names, and either
//!   could be made to lead elsewhere, which would let that program put a file of its
//!   own anywhere.
//!
//! Without those rights links are followed as usual: there is nothing to gain from
//! them, and a folder kept elsewhere (a dotfiles repository, another drive) keeps
//! working.
//!
//! What goes by a name alone (a file deleted or renamed, a folder made) is done while
//! the folder is held in its place ([`in_place`]; Windows). On Unix, as root, a folder
//! swapped for a link between two checks is not caught; that needs a settings folder in
//! a place the user can't change.

use crate::sources::rights::refuse_links;
use candela_core::files::{is_link, link_error};
use std::fs::{File, OpenOptions};
use std::io::{self, Read};
use std::path::Path;

/// At the program's start: tells the crates that can't ask themselves whether links are
/// refused (`candela_core::files::write`, `remove` and `rename`).
pub fn go_by_rights() {
    candela_core::files::refuse_links(refuse_links());
}

/// Whether links are refused now: while Candela has administrator rights (or runs as
/// root). Code that walks folders of its own skips links then.
pub fn links_refused() -> bool {
    refuse_links()
}

/// Checks that `dir` (a folder of Candela's files) and its parent are not links,
/// when links are refused. A folder that doesn't exist yet is fine.
pub fn check_dir(dir: &Path) -> io::Result<()> {
    check_dir_with(dir, refuse_links())
}

fn check_dir_with(dir: &Path, refuse: bool) -> io::Result<()> {
    candela_core::files::check_dir(dir, refuse)
}

/// Opens a file for reading; when links are refused, the file itself must not be
/// one (checked on the opened file, so it can't be swapped in between).
pub fn open(path: &Path) -> io::Result<File> {
    open_with(path, refuse_links())
}

pub(crate) fn open_with(path: &Path, refuse: bool) -> io::Result<File> {
    if !refuse {
        return File::open(path);
    }
    if let Some(dir) = path.parent() {
        check_dir_with(dir, true)?;
    }
    let mut options = OpenOptions::new();
    options.read(true);
    open_no_follow(path, &mut options)
}

/// Opens `path` with `options` without following a link in its last component, and
/// checks on the opened file that it is a file, not a link.
fn open_no_follow(path: &Path, options: &mut OpenOptions) -> io::Result<File> {
    open_no_follow_with(path, options, true)
}

/// [`open_no_follow`]; `final_path` also checks, on Windows, that no folder of the
/// path is a link (see [`check_final_path`]).
fn open_no_follow_with(path: &Path, options: &mut OpenOptions, final_path: bool) -> io::Result<File> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;
        // Opens a link itself instead of what it points to.
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // Refuses a symbolic link (ELOOP) instead of following it, and creates
        // nothing through one; a FIFO planted there doesn't block the open either.
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = match options.open(path) {
        Ok(f) => f,
        #[cfg(unix)]
        Err(e) if e.raw_os_error() == Some(libc::ELOOP) => return Err(link_error(path)),
        Err(e) => return Err(e),
    };
    let meta = file.metadata()?;
    if is_link(&meta) {
        return Err(link_error(path));
    }
    if !meta.is_file() {
        return Err(io::Error::other(format!(
            "{} is not a file",
            path.display()
        )));
    }
    #[cfg(windows)]
    if final_path {
        check_final_path(&file, path)?;
    }
    #[cfg(not(windows))]
    let _ = final_path;
    Ok(file)
}

/// Checks on the opened file that the path Windows opened is the one asked for: a
/// junction or symbolic link in any folder of `path` makes them differ. Short
/// (8.3) names in `path` are made long first. The paths are compared as UTF-16,
/// ignoring case the way the file system does (`CompareStringOrdinal`).
#[cfg(windows)]
fn check_final_path(file: &File, path: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Globalization::{CSTR_EQUAL, CompareStringOrdinal};
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_NAME_NORMALIZED, GetFinalPathNameByHandleW, GetLongPathNameW, VOLUME_NAME_DOS,
    };
    let handle = file.as_raw_handle();
    // SAFETY: an open handle of `file`, and a buffer of `len` u16s.
    let opened = wide_path(|buf, len| unsafe {
        GetFinalPathNameByHandleW(handle, buf, len, FILE_NAME_NORMALIZED | VOLUME_NAME_DOS)
    })?;
    let asked: Vec<u16> = std::path::absolute(path)?
        .as_os_str()
        .encode_wide()
        .chain(Some(0))
        .collect();
    // SAFETY: a NUL-terminated path, and a buffer of `len` u16s.
    let asked = wide_path(|buf, len| unsafe { GetLongPathNameW(asked.as_ptr(), buf, len) })?;
    let (a, b) = (comparable(&opened), comparable(&asked));
    let (Ok(a_len), Ok(b_len)) = (i32::try_from(a.len()), i32::try_from(b.len())) else {
        return Err(link_error(path));
    };
    // SAFETY: two buffers of the lengths given.
    let same = unsafe { CompareStringOrdinal(a.as_ptr(), a_len, b.as_ptr(), b_len, 1) } == CSTR_EQUAL;
    if !same {
        return Err(link_error(path));
    }
    Ok(())
}

/// Calls a Windows function that fills a buffer with a path: it returns the
/// length written, or the size needed (with the NUL) when the buffer is too small,
/// or 0 on failure. The path comes back as written, without the NUL.
#[cfg(windows)]
fn wide_path(fill: impl Fn(*mut u16, u32) -> u32) -> io::Result<Vec<u16>> {
    let mut buf = vec![0u16; 260];
    loop {
        let n = fill(buf.as_mut_ptr(), buf.len() as u32) as usize;
        if n == 0 {
            return Err(io::Error::last_os_error());
        }
        if n < buf.len() {
            buf.truncate(n);
            return Ok(buf);
        }
        buf.resize(n + 1, 0);
    }
}

/// A Windows path in one spelling: without the `\\?\` prefix (`\\?\UNC\` becomes
/// `\\`) and without a trailing backslash; the rest as it is.
#[cfg(windows)]
fn comparable(path: &[u16]) -> Vec<u16> {
    let wide = |s: &str| s.encode_utf16().collect::<Vec<u16>>();
    let mut out = if let Some(rest) = path.strip_prefix(wide(r"\\?\UNC\").as_slice()) {
        [wide(r"\\").as_slice(), rest].concat()
    } else {
        path.strip_prefix(wide(r"\\?\").as_slice()).unwrap_or(path).to_vec()
    };
    while out.last() == Some(&(b'\\' as u16)) {
        out.pop();
    }
    out
}

/// Opens a log file to add lines to, creating it (and its folder) when missing;
/// `start_over` empties it first. When links are refused, neither the folder (nor
/// its parent) nor the file may be a link, the file is opened without following
/// one, and it may have no other name (a hard link): the lines never land in a file
/// elsewhere another program pointed the log at, nor is such a file emptied.
pub fn append(path: &Path, start_over: bool) -> io::Result<File> {
    append_with(path, start_over, refuse_links())
}

fn append_with(path: &Path, start_over: bool, refuse: bool) -> io::Result<File> {
    let dir = path
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    candela_core::files::make_dir(dir, refuse)?;
    let mut options = OpenOptions::new();
    options.create(true);
    if start_over {
        options.write(true);
    } else {
        options.append(true);
    }
    if !refuse {
        return options.truncate(start_over).open(path);
    }
    let file = create_with(path, &mut options, true)?;
    if start_over {
        // Emptied only now that it is known to be the log.
        file.set_len(0)?;
    }
    Ok(file)
}

/// Opens or creates a file of Candela's to write to, as `options` say. When links are
/// refused it is held to [`append`]'s rules: nothing is made or opened through a link,
/// nor under a second name of a file elsewhere. (So don't `truncate`: that would empty
/// the file before it is known to be the right one.)
pub fn create(path: &Path, options: &mut OpenOptions) -> io::Result<File> {
    create_with(path, options, refuse_links())
}

fn create_with(path: &Path, options: &mut OpenOptions, refuse: bool) -> io::Result<File> {
    if !refuse {
        return options.open(path);
    }
    let file = candela_core::files::in_place(path, true, |path| open_no_follow(path, options))?;
    only_name(&file, path)?;
    Ok(file)
}

/// Moves a log on to its older part: `from`'s lines are then in `to` (what was
/// there is gone), and `from` starts over. When links are refused, the lines are
/// copied between the two files, each opened and checked by [`append`]'s rules;
/// otherwise `from` is renamed.
pub fn move_on(from: &Path, to: &Path) -> io::Result<()> {
    move_on_with(from, to, refuse_links())
}

fn move_on_with(from: &Path, to: &Path, refuse: bool) -> io::Result<()> {
    if !refuse {
        return std::fs::rename(from, to);
    }
    let mut lines = open_with(from, true)?;
    only_name(&lines, from)?;
    io::copy(&mut lines, &mut append_with(to, true, true)?)?;
    drop(lines);
    append_with(from, true, true).map(drop)
}

/// Checks that an open file has no second name (a hard link), through which another
/// program could have put a file from elsewhere in the place of one of Candela's.
fn only_name(file: &File, path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    let names = {
        use std::os::unix::fs::MetadataExt;
        file.metadata()?.nlink()
    };
    #[cfg(windows)]
    let names = {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Storage::FileSystem::{BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle};
        // SAFETY: the handle is `file`'s, open for the call; `info` is a plain
        // struct the call fills in.
        let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
        if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
            return Err(io::Error::last_os_error());
        }
        info.nNumberOfLinks
    };
    #[cfg(not(any(unix, windows)))]
    let names = {
        let _ = file;
        1
    };
    if names > 1 {
        return Err(io::Error::other(format!(
            "{} has a second name elsewhere (a hard link): while Candela runs with administrator \
             rights it doesn't write to such a file",
            path.display()
        )));
    }
    Ok(())
}

/// Reads a whole text file of at most `limit` bytes (see [`open`]); a larger
/// file is an `InvalidData` error.
pub fn read_text(path: &Path, limit: u64) -> io::Result<String> {
    read_text_with(path, limit, refuse_links())
}

fn read_text_with(path: &Path, limit: u64, refuse: bool) -> io::Result<String> {
    let bytes = read_with(path, limit, refuse)?;
    String::from_utf8(bytes).map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "the file is not UTF-8 text"))
}

/// Reads a whole file of at most `limit` bytes (see [`open`]); a larger file is an
/// `InvalidData` error.
pub fn read(path: &Path, limit: u64) -> io::Result<Vec<u8>> {
    read_with(path, limit, refuse_links())
}

fn read_with(path: &Path, limit: u64, refuse: bool) -> io::Result<Vec<u8>> {
    let file = open_with(path, refuse)?;
    let mut bytes = Vec::new();
    file.take(limit.saturating_add(1)).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("the file is larger than {} KiB", limit >> 10),
        ));
    }
    Ok(bytes)
}

/// Reads a whole regular file of at most `limit` bytes, never through a link and
/// never from a FIFO or a device, whether or not links are refused elsewhere: for
/// folders any program of the user may drop files into, whose files Candela reads
/// as untrusted input (themes). The folder itself may be a link, as usual, unless
/// links are refused (see [`check_dir`]). A larger file is an `InvalidData` error.
pub fn read_regular(path: &Path, limit: u64) -> io::Result<Vec<u8>> {
    read_regular_with(path, limit, refuse_links())
}

fn read_regular_with(path: &Path, limit: u64, refuse: bool) -> io::Result<Vec<u8>> {
    if refuse && let Some(dir) = path.parent() {
        check_dir_with(dir, true)?;
    }
    let mut options = OpenOptions::new();
    options.read(true);
    let file = open_no_follow_with(path, &mut options, refuse)?;
    let mut bytes = Vec::new();
    file.take(limit.saturating_add(1)).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("the file is larger than {} KiB", limit >> 10),
        ));
    }
    Ok(bytes)
}

/// Writes a file atomically (see [`candela_core::files::write_atomic`]): a new
/// temporary file next to it, flushed to disk, then renamed over it. The folder is
/// created when missing. When links are refused, neither the folder (nor its
/// parent) nor an existing file of that name may be a link.
pub fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    write_with(path, bytes, refuse_links())
}

fn write_with(path: &Path, bytes: &[u8], refuse: bool) -> io::Result<()> {
    candela_core::files::write_atomic(path, bytes, refuse)
}

/// Writes a file only the user may read, like [`write`]: the configuration (it
/// holds the pairing code and other secrets) and its copies, and the instance
/// file (its secret). See [`candela_core::files::write_atomic_private`]: mode 0600
/// on Unix; on Windows an access list of one entry, full access for the account
/// Candela runs as, nothing inherited from the folder.
pub fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    candela_core::files::write_atomic_private(path, bytes, refuse_links(), &owner_only)
}

/// Gives a new private file (open, nothing in it yet) an access list of the user
/// alone (Windows). A file system without access lists (FAT, exFAT) can't keep one;
/// another failure is logged and the file keeps its folder's, which in the user's
/// own folders are the user's, the system's and the administrators': the settings
/// are still saved. Nothing to do elsewhere (the mode is set when it is created).
fn owner_only(file: &File) -> io::Result<()> {
    #[cfg(windows)]
    if let Err(e) = owner_only_acl(file) {
        tracing::warn!("cannot make a file this account's alone: {e}");
    }
    #[cfg(not(windows))]
    let _ = file;
    Ok(())
}

#[cfg(windows)]
fn owner_only_acl(file: &File) -> io::Result<()> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Foundation::{ERROR_INVALID_FUNCTION, ERROR_NOT_SUPPORTED, ERROR_SUCCESS};
    use windows_sys::Win32::Security::Authorization::{SE_FILE_OBJECT, SetSecurityInfo};
    use windows_sys::Win32::Security::{
        ACL, ACL_REVISION, AddAccessAllowedAce, DACL_SECURITY_INFORMATION, GetLengthSid, InitializeAcl,
        PROTECTED_DACL_SECURITY_INFORMATION, TOKEN_USER,
    };
    use windows_sys::Win32::Storage::FileSystem::FILE_ALL_ACCESS;
    let user = token_user()?;
    // SAFETY: `user` holds a TOKEN_USER (aligned: u64s) whose identifier lies in the
    // same buffer; the list is built in a buffer of the size it needs (u32s, so
    // aligned and a whole number of them), and the handle is `file`'s, opened with
    // WRITE_DAC (`candela_core::files`).
    unsafe {
        let sid = (*user.as_ptr().cast::<TOKEN_USER>()).User.Sid;
        // The list's header, then one ACCESS_ALLOWED_ACE: its header and mask (8
        // bytes) and the identifier.
        let size = std::mem::size_of::<ACL>() + 8 + GetLengthSid(sid) as usize;
        let mut acl = vec![0u32; size.div_ceil(4)];
        let list = acl.as_mut_ptr().cast::<ACL>();
        if InitializeAcl(list, (acl.len() * 4) as u32, ACL_REVISION) == 0
            || AddAccessAllowedAce(list, ACL_REVISION, FILE_ALL_ACCESS, sid) == 0
        {
            return Err(io::Error::last_os_error());
        }
        let done = SetSecurityInfo(
            file.as_raw_handle(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            list,
            std::ptr::null(),
        );
        match done {
            ERROR_SUCCESS | ERROR_NOT_SUPPORTED | ERROR_INVALID_FUNCTION => Ok(()),
            e => Err(io::Error::from_raw_os_error(e as i32)),
        }
    }
}

/// The account this process runs as (`TokenUser`): a TOKEN_USER and the identifier
/// it points to, in one buffer.
#[cfg(windows)]
fn token_user() -> io::Result<Vec<u64>> {
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::Security::{GetTokenInformation, TOKEN_QUERY, TokenUser};
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    // SAFETY: this process's token, asked for its size first and then read into a
    // buffer at least that large, then closed; every pointer refers to a live
    // local value.
    unsafe {
        let mut token: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut len = 0u32;
        GetTokenInformation(token, TokenUser, std::ptr::null_mut(), 0, &mut len);
        let mut buf = vec![0u64; (len as usize).div_ceil(8).max(8)];
        let ok = GetTokenInformation(token, TokenUser, buf.as_mut_ptr().cast(), (buf.len() * 8) as u32, &mut len);
        let error = io::Error::last_os_error();
        CloseHandle(token);
        if ok == 0 {
            return Err(error);
        }
        Ok(buf)
    }
}

/// Deletes a file. When links are refused the folder must not be a link (a link
/// in the file's place is removed itself, never what it points to).
pub fn remove(path: &Path) -> io::Result<()> {
    remove_with(path, refuse_links())
}

fn remove_with(path: &Path, refuse: bool) -> io::Result<()> {
    candela_core::files::in_place(path, refuse, |path| std::fs::remove_file(path))
}

/// Does `act`, which goes by a name; when links are refused the folder is none and
/// stays in its place meanwhile (`candela_core::files::in_place`).
pub fn in_place<T>(path: &Path, act: impl FnOnce(&Path) -> io::Result<T>) -> io::Result<T> {
    candela_core::files::in_place(path, refuse_links(), act)
}

/// Creates `dir` and what is missing above it, through no link when they are refused.
pub fn make_dir(dir: &Path) -> io::Result<()> {
    candela_core::files::make_dir(dir, refuse_links())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("candela-files-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn writes_are_atomic_and_leave_no_temporary_file() {
        let dir = temp_dir("write");
        let path = dir.join("adapters").join("x.json");
        write_with(&path, b"{}\n", true).unwrap();
        write_with(&path, b"{\"a\": 1}\n", true).unwrap();
        assert_eq!(read_text_with(&path, 1024, true).unwrap(), "{\"a\": 1}\n");
        let names: Vec<_> = std::fs::read_dir(path.parent().unwrap())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, ["x.json"], "no temporary file left behind");
        assert!(
            read_text_with(&path, 4, true)
                .unwrap_err()
                .to_string()
                .contains("larger than")
        );
        assert_eq!(read_with(&path, 9, true).unwrap(), b"{\"a\": 1}\n");
        // Bytes that aren't UTF-8 read as bytes, not as text.
        write_with(&path, &[0xff, 0xfe], true).unwrap();
        assert_eq!(read_with(&path, 9, true).unwrap(), [0xff, 0xfe]);
        assert_eq!(
            read_text_with(&path, 9, true).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        remove_with(&path, true).unwrap();
        assert!(!path.exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn private_files_are_written_whole_and_the_users_alone() {
        let dir = temp_dir("private");
        let path = dir.join("settings").join("config.json");
        write_private(&path, b"{}").unwrap();
        write_private(&path, b"{\"token\": \"x\"}").unwrap();
        assert_eq!(read_text_with(&path, 1024, false).unwrap(), "{\"token\": \"x\"}");
        let names: Vec<_> = std::fs::read_dir(path.parent().unwrap())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, ["config.json"], "no temporary file left behind");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A private file's access list on Windows: one entry, full access for this
    /// account, nothing inherited from the folder.
    #[cfg(windows)]
    #[test]
    fn private_files_have_an_access_list_of_the_user_alone() {
        use std::os::windows::io::AsRawHandle;
        use std::ptr::null_mut;
        use windows_sys::Win32::Foundation::{ERROR_SUCCESS, LocalFree};
        use windows_sys::Win32::Security::Authorization::{GetSecurityInfo, SE_FILE_OBJECT};
        use windows_sys::Win32::Security::{
            ACCESS_ALLOWED_ACE, ACL, DACL_SECURITY_INFORMATION, EqualSid, GetAce, GetSecurityDescriptorControl,
            PSECURITY_DESCRIPTOR, SE_DACL_PROTECTED, TOKEN_USER,
        };
        use windows_sys::Win32::Storage::FileSystem::FILE_ALL_ACCESS;
        let dir = temp_dir("private-acl");
        let path = dir.join("config.json");
        // One written as before, with the folder's access list.
        std::fs::write(&path, "{}").unwrap();
        write_private(&path, b"{\"token\": \"x\"}").unwrap();
        let file = File::open(&path).unwrap();
        let user = token_user().unwrap();
        // SAFETY: the file's own access list, read through its open handle into
        // memory Windows allocates (freed below); the entry read is within it.
        unsafe {
            let mut dacl: *mut ACL = null_mut();
            let mut sd: PSECURITY_DESCRIPTOR = null_mut();
            let got = GetSecurityInfo(
                file.as_raw_handle(),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION,
                null_mut(),
                null_mut(),
                &mut dacl,
                null_mut(),
                &mut sd,
            );
            assert_eq!(got, ERROR_SUCCESS);
            let (mut control, mut revision) = (0u16, 0u32);
            assert_ne!(GetSecurityDescriptorControl(sd, &mut control, &mut revision), 0);
            assert_ne!(control & SE_DACL_PROTECTED, 0, "nothing inherited from the folder");
            assert_eq!((*dacl).AceCount, 1, "one entry");
            let mut ace = null_mut();
            assert_ne!(GetAce(dacl, 0, &mut ace), 0);
            let ace = &*ace.cast::<ACCESS_ALLOWED_ACE>();
            assert_eq!(ace.Header.AceType, 0, "ACCESS_ALLOWED_ACE_TYPE");
            assert_eq!(ace.Mask, FILE_ALL_ACCESS);
            let sid = (&ace.SidStart as *const u32).cast_mut().cast();
            assert_ne!(EqualSid(sid, (*user.as_ptr().cast::<TOKEN_USER>()).User.Sid), 0, "this account");
            LocalFree(sd);
        }
        drop(file);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn links_are_refused_only_when_asked() {
        use std::os::unix::fs::symlink;
        let dir = temp_dir("links");
        let real = dir.join("real");
        std::fs::create_dir_all(&real).unwrap();
        std::fs::write(real.join("secret.json"), "{\"secret\": 1}").unwrap();

        // A file in the adapters folder that links elsewhere.
        let adapters = dir.join("adapters");
        std::fs::create_dir_all(&adapters).unwrap();
        symlink(real.join("secret.json"), adapters.join("x.json")).unwrap();
        let e = read_text_with(&adapters.join("x.json"), 1024, true).unwrap_err();
        assert!(e.to_string().contains("is a link"), "{e}");
        assert_eq!(
            read_text_with(&adapters.join("x.json"), 1024, false).unwrap(),
            "{\"secret\": 1}"
        );
        // Writing over the link is refused; the file it points to stays as it was.
        assert!(write_with(&adapters.join("x.json"), b"{}", true).is_err());
        assert_eq!(
            std::fs::read_to_string(real.join("secret.json")).unwrap(),
            "{\"secret\": 1}"
        );
        // The adapters folder itself as a link.
        let linked = dir.join("linked");
        symlink(&real, &linked).unwrap();
        let e = check_dir_with(&linked, true).unwrap_err();
        assert!(e.to_string().contains("is a link"), "{e}");
        assert!(check_dir_with(&linked, false).is_ok());
        assert!(read_text_with(&linked.join("secret.json"), 1024, true).is_err());
        assert!(write_with(&linked.join("new.json"), b"{}", true).is_err());
        assert!(!real.join("new.json").exists());
        assert!(remove_with(&linked.join("secret.json"), true).is_err());
        assert!(real.join("secret.json").exists());
        // A folder that doesn't exist yet is fine.
        assert!(check_dir_with(&dir.join("missing"), true).is_ok());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A junction for a folder anywhere above the file, even one put there after
    /// the folder checks, is caught on the opened file. The temporary folder of CI's
    /// runner has a short (8.3) name in it, which must not count as a link.
    #[cfg(windows)]
    #[test]
    fn a_junction_anywhere_in_the_path_is_refused() {
        let dir = temp_dir("junction");
        let real = dir.join("real").join("game").join("saves");
        std::fs::create_dir_all(&real).unwrap();
        std::fs::write(real.join("state.json"), "{}").unwrap();
        let junction = dir.join("linked");
        let made = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&junction)
            .arg(dir.join("real"))
            .output()
            .unwrap();
        assert!(made.status.success(), "{made:?}");
        // The folder and its parent are no links; the junction is above them.
        let deep = junction.join("game").join("saves").join("state.json");
        let e = open_with(&deep, true).unwrap_err();
        assert!(e.to_string().contains("is a link"), "{e}");
        assert!(open_with(&deep, false).is_ok(), "followed without the rights");
        assert!(open_with(&real.join("state.json"), true).is_ok());
        let upper = std::path::PathBuf::from(real.join("STATE.JSON").to_string_lossy().to_uppercase());
        assert!(open_with(&upper, true).is_ok(), "case doesn't count");
        let _ = std::fs::remove_dir(&junction);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn logs_are_added_to_or_started_over() {
        use std::io::Write;
        let dir = temp_dir("append");
        let log = dir.join("logs").join("candela.log");
        append_with(&log, false, true).unwrap().write_all(b"one\n").unwrap();
        append_with(&log, false, true).unwrap().write_all(b"two\n").unwrap();
        assert_eq!(std::fs::read_to_string(&log).unwrap(), "one\ntwo\n");
        append_with(&log, true, true).unwrap().write_all(b"three\n").unwrap();
        assert_eq!(std::fs::read_to_string(&log).unwrap(), "three\n");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn logs_never_follow_a_link_when_links_are_refused() {
        use std::os::unix::fs::symlink;
        let dir = temp_dir("append-links");
        let elsewhere = dir.join("elsewhere");
        std::fs::create_dir_all(&elsewhere).unwrap();
        std::fs::write(elsewhere.join("hosts"), "kept").unwrap();
        let logs = dir.join("logs");
        std::fs::create_dir_all(&logs).unwrap();
        // The log as a link to another file: nothing is written there.
        symlink(elsewhere.join("hosts"), logs.join("candela.log")).unwrap();
        let e = append_with(&logs.join("candela.log"), false, true).unwrap_err();
        assert!(e.to_string().contains("is a link"), "{e}");
        assert!(append_with(&logs.join("candela.log"), true, true).is_err());
        assert_eq!(std::fs::read_to_string(elsewhere.join("hosts")).unwrap(), "kept");
        // A link to a file that doesn't exist yet: nothing is created there.
        symlink(elsewhere.join("new.log"), logs.join("game.log")).unwrap();
        assert!(append_with(&logs.join("game.log"), false, true).is_err());
        assert!(!elsewhere.join("new.log").exists());
        // The folder as a link.
        let linked = dir.join("linked");
        symlink(&elsewhere, &linked).unwrap();
        assert!(append_with(&linked.join("candela.log"), false, true).is_err());
        assert!(!elsewhere.join("candela.log").exists());
        // Without the rights links are followed, as before.
        assert!(append_with(&logs.join("candela.log"), false, false).is_ok());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_log_moves_on_to_its_older_part() {
        let dir = temp_dir("move-on");
        let (log, old) = (dir.join("candela.log"), dir.join("candela.1.log"));
        for refuse in [false, true] {
            std::fs::write(&log, "new lines").unwrap();
            std::fs::write(&old, "older lines, longer than the new ones").unwrap();
            move_on_with(&log, &old, refuse).unwrap();
            assert_eq!(std::fs::read_to_string(&old).unwrap(), "new lines", "refuse: {refuse}");
            // Renamed away, or empty: it starts over either way.
            assert!(std::fs::metadata(&log).map_or(0, |m| m.len()) == 0);
            // Nothing to move on.
            let _ = std::fs::remove_file(&log);
            assert!(move_on_with(&log, &old, refuse).is_err());
            assert_eq!(std::fs::read_to_string(&old).unwrap(), "new lines");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Whatever another program puts in a log's place, or in its older part's,
    /// nothing outside the folder is read into the log, moved, emptied or replaced.
    #[cfg(unix)]
    #[test]
    fn a_log_never_moves_on_through_a_link_when_links_are_refused() {
        use std::os::unix::fs::symlink;
        let dir = temp_dir("move-on-links");
        let elsewhere = dir.join("elsewhere");
        std::fs::create_dir_all(&elsewhere).unwrap();
        std::fs::write(elsewhere.join("hosts"), "kept").unwrap();
        std::fs::write(elsewhere.join("candela.log"), "not a log").unwrap();
        let logs = dir.join("logs");
        std::fs::create_dir_all(&logs).unwrap();
        let (log, old) = (logs.join("candela.log"), logs.join("candela.1.log"));
        let hosts = || std::fs::read_to_string(elsewhere.join("hosts")).unwrap();
        type Link = fn(&Path, &Path) -> io::Result<()>;
        let links: [Link; 2] = [|to, at| symlink(to, at), |to, at| std::fs::hard_link(to, at)];
        for link in links {
            // The older part as a link: the file it leads to stays as it is.
            std::fs::write(&log, "lines").unwrap();
            link(&elsewhere.join("hosts"), &old).unwrap();
            assert!(move_on_with(&log, &old, true).is_err());
            assert_eq!((hosts().as_str(), std::fs::read_to_string(&log).unwrap().as_str()), ("kept", "lines"));
            assert!(append_with(&old, true, true).is_err(), "nor is it emptied");
            assert!(append_with(&old, false, true).is_err(), "nor written to");
            assert_eq!(hosts(), "kept");
            std::fs::remove_file(&old).unwrap();
            // The log as a link: what it leads to isn't copied where the user can read it.
            std::fs::remove_file(&log).unwrap();
            link(&elsewhere.join("hosts"), &log).unwrap();
            assert!(move_on_with(&log, &old, true).is_err());
            assert!(!old.exists());
            assert_eq!(hosts(), "kept");
            std::fs::remove_file(&log).unwrap();
        }
        // The folder as a link: the files in the folder it leads to stay where they are.
        let linked = dir.join("linked");
        symlink(&elsewhere, &linked).unwrap();
        assert!(move_on_with(&linked.join("candela.log"), &linked.join("candela.1.log"), true).is_err());
        assert_eq!(std::fs::read_to_string(elsewhere.join("candela.log")).unwrap(), "not a log");
        assert!(!elsewhere.join("candela.1.log").exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn regular_files_are_read_and_links_and_fifos_never_whatever_the_rights() {
        use std::os::unix::fs::symlink;
        let dir = temp_dir("regular");
        let themes = dir.join("themes");
        std::fs::create_dir_all(&themes).unwrap();
        std::fs::write(themes.join("a.json"), "{}").unwrap();
        std::fs::write(dir.join("secret"), "kept").unwrap();
        for refuse in [false, true] {
            assert_eq!(read_regular_with(&themes.join("a.json"), 16, refuse).unwrap(), b"{}");
            assert!(read_regular_with(&themes.join("a.json"), 1, refuse).unwrap_err().to_string().contains("larger than"));
        }
        // A link in place of the file, to a file or to nothing: refused, rights or not.
        symlink(dir.join("secret"), themes.join("b.json")).unwrap();
        symlink(dir.join("missing"), themes.join("c.json")).unwrap();
        for refuse in [false, true] {
            for name in ["b.json", "c.json"] {
                let e = read_regular_with(&themes.join(name), 1024, refuse).unwrap_err();
                assert!(e.to_string().contains("is a link"), "{name}: {e}");
            }
        }
        // A FIFO doesn't block and isn't read.
        let fifo = themes.join("d.json");
        let c = std::ffi::CString::new(fifo.to_string_lossy().as_bytes()).unwrap();
        // SAFETY: a valid NUL-terminated path.
        assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);
        for refuse in [false, true] {
            assert!(read_regular_with(&fifo, 1024, refuse).unwrap_err().to_string().contains("not a file"));
        }
        // A folder in place of the file.
        std::fs::create_dir_all(themes.join("e.json")).unwrap();
        assert!(read_regular_with(&themes.join("e.json"), 1024, false).is_err());
        // The folder as a link: followed without the rights, refused with them.
        let linked = dir.join("linked");
        symlink(&themes, &linked).unwrap();
        assert_eq!(read_regular_with(&linked.join("a.json"), 16, false).unwrap(), b"{}");
        assert!(read_regular_with(&linked.join("a.json"), 16, true).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn fifos_neither_block_nor_count_as_files() {
        let dir = temp_dir("fifo");
        let fifo = dir.join("x.json");
        let c = std::ffi::CString::new(fifo.to_string_lossy().as_bytes()).unwrap();
        // SAFETY: a valid NUL-terminated path.
        assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);
        let e = read_text_with(&fifo, 1024, true).unwrap_err();
        assert!(e.to_string().contains("not a file"), "{e}");
        // Nobody reads it: opening it to write fails at once rather than waiting.
        assert!(append_with(&fifo, false, true).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }
}
