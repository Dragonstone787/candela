//! VS Code extension packages (`.vsix`, a zip archive), opened with the limits of
//! the plan's section 6.10. A port of T3 Code's `inspectZipDirectory`, `inspectZip`,
//! `readZipText` and `normalizePackagePath` (`apps/web/src/openVsxThemes.ts` at
//! 8d1497d4, MIT, © 2026 T3 Tools Inc.; see THIRD-PARTY-NOTICES.md), with more
//! checks of its own.
//!
//! Before the zip reader sees a package, its central directory is read here:
//!
//! - at most [`MAX_ENTRIES`] entries, [`MAX_UNPACKED`] bytes unpacked and a
//!   compression ratio of [`MAX_RATIO`] (zip bombs);
//! - no ZIP64 and no archives split across disks;
//! - every name is a safe relative path ([`clean_name`]) and no two entries have the
//!   same one, so no entry can be read by two names or two entries by one;
//! - the archive's comment is cut off, so nothing in it can pass for a directory.
//!
//! Entries are only ever read into memory, each up to a limit, never written
//! anywhere; links and folders are never read. Nothing in a package is run.

use std::collections::HashMap;
use std::io::{Cursor, Read};

/// The most entries a package may have.
pub const MAX_ENTRIES: usize = 5_000;
/// The most bytes a package may unpack to, all entries together.
pub const MAX_UNPACKED: u64 = 100 << 20;
/// The most an entry may be compressed, unpacked size to packed size.
pub const MAX_RATIO: u64 = 200;
/// The longest path in a package, in characters.
pub const MAX_PATH: usize = 1_024;

const EOCD: u32 = 0x0605_4b50;
const CENTRAL: u32 = 0x0201_4b50;
const ZIP64_LOCATOR: u32 = 0x0706_4b50;
/// The end-of-directory record's size without its comment, and the farthest it
/// can be from the end (its comment is at most 65,535 bytes).
const EOCD_LEN: usize = 22;
const EOCD_SEARCH: usize = EOCD_LEN + 65_535;

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    b.get(at..at + 2).map(|s| u16::from_le_bytes([s[0], s[1]]))
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    b.get(at..at + 4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

/// An entry as the central directory lists it.
#[derive(Debug)]
struct Entry {
    raw: Vec<u8>,
    size: u64,
    link: bool,
}

/// An opened package.
pub struct Package {
    archive: zip::ZipArchive<Cursor<Vec<u8>>>,
    /// Each file's clean path, to its entry.
    files: HashMap<String, Entry>,
}

impl std::fmt::Debug for Package {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Package").field("files", &self.files.len()).finish()
    }
}

/// A path inside a package without `.` and `..`, with `/` between folders; refused
/// when it is absolute (a leading `/` or `\`, or a drive letter), holds NUL, is over
/// [`MAX_PATH`] characters, or climbs out of the package.
pub fn clean_name(name: &str) -> Result<String, String> {
    check_path(name)?;
    let mut parts: Vec<&str> = Vec::new();
    for part in name.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop().ok_or_else(|| format!("the path {name:?} climbs out of the package"))?;
            }
            p => parts.push(p),
        }
    }
    Ok(parts.join("/"))
}

fn check_path(path: &str) -> Result<(), String> {
    let b = path.as_bytes();
    let drive = b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':';
    if path.chars().count() > MAX_PATH || path.contains('\0') || path.starts_with(['/', '\\']) || drive {
        return Err(format!("{:?} is not a safe relative path in the package", short(path)));
    }
    Ok(())
}

fn short(s: &str) -> String {
    let mut out: String = s.chars().take(80).collect();
    if out.len() < s.len() {
        out.push('…');
    }
    out
}

/// A path a file in the package names (a theme's `path`, `include` or
/// `tokenColors`), relative to the file at `from` ("extension/" for the manifest's
/// own paths), as T3 Code's `normalizePackagePath`: `..` may not climb out of
/// `extension/`, and the result always starts with it.
pub fn resolve(path: &str, from: &str) -> Result<String, String> {
    check_path(path)?;
    let mut parts: Vec<&str> = from.split('/').collect();
    parts.pop(); // the file's own name
    for part in path.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => {
                if parts.len() <= 1 {
                    return Err(format!("the path {:?} climbs out of the extension", short(path)));
                }
                parts.pop();
            }
            p => parts.push(p),
        }
    }
    if parts.first() != Some(&"extension") {
        parts.insert(0, "extension");
    }
    Ok(parts.join("/"))
}

impl Package {
    /// Checks a package's directory and opens it.
    pub fn open(mut bytes: Vec<u8>) -> Result<Self, String> {
        let directory = inspect(&mut bytes)?;
        let mut files = HashMap::new();
        for (name, entry) in directory.files {
            if name.is_empty() {
                continue; // a folder entry for the package's root
            }
            if files.insert(name.clone(), entry).is_some() {
                return Err(format!("the package has two files named {:?}", short(&name)));
            }
        }
        let archive = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|e| format!("the package can't be opened: {e}"))?;
        // The zip reader must see the directory that was checked.
        if archive.len() != directory.entries || archive.offset() != 0 || archive.central_directory_start() != directory.start {
            return Err("the package's zip directory is damaged".into());
        }
        Ok(Self { archive, files })
    }

    /// Whether the package has a file at `path` (a clean path).
    pub fn has(&self, path: &str) -> bool {
        self.files.contains_key(path)
    }

    /// The package's files' paths.
    pub fn paths(&self) -> impl Iterator<Item = &str> {
        self.files.keys().map(String::as_str)
    }

    /// The file at `path` (a clean path), at most `limit` bytes; `what` names it in
    /// errors.
    pub fn read(&mut self, path: &str, limit: u64, what: &str) -> Result<Vec<u8>, String> {
        let entry = self.files.get(path).ok_or_else(|| format!("{what} is missing from the package"))?;
        if entry.link {
            return Err(format!("{what} is a link"));
        }
        if entry.size > limit {
            return Err(format!("{what} is larger than {} KB", limit >> 10));
        }
        let index = self
            .archive
            .index_for_name_raw(&entry.raw)
            .ok_or_else(|| format!("{what} is missing from the package"))?;
        let file = self.archive.by_index(index).map_err(|e| format!("{what} can't be read: {e}"))?;
        if !file.is_file() || file.is_symlink() || file.size() != entry.size {
            return Err(format!("{what} can't be read: the package lists it twice over"));
        }
        let mut out = Vec::with_capacity(entry.size as usize);
        file.take(limit + 1).read_to_end(&mut out).map_err(|e| format!("{what} can't be read: {e}"))?;
        if out.len() as u64 > limit {
            return Err(format!("{what} is larger than {} KB", limit >> 10));
        }
        Ok(out)
    }

    /// A text file (UTF-8, a byte-order mark left out).
    pub fn read_text(&mut self, path: &str, limit: u64, what: &str) -> Result<String, String> {
        let bytes = self.read(path, limit, what)?;
        let text = String::from_utf8(bytes).map_err(|_| format!("{what} is not UTF-8 text"))?;
        Ok(text.strip_prefix('\u{feff}').map(str::to_string).unwrap_or(text))
    }
}

/// The central directory as [`inspect`] read it.
struct Directory {
    /// The files (not folders), by clean name.
    files: Vec<(String, Entry)>,
    /// How many entries it lists, folders too.
    entries: usize,
    /// Where it starts in the archive.
    start: u64,
}

/// Reads the central directory with the limits above and cuts the archive's comment
/// off `bytes`.
fn inspect(bytes: &mut Vec<u8>) -> Result<Directory, String> {
    let invalid = || "the package's zip directory is damaged".to_string();
    let len = bytes.len();
    if len < EOCD_LEN {
        return Err("the file is not a zip archive".into());
    }
    // The last end record whose comment reaches the end of the file and whose
    // directory sits just before it. One inside the comment is passed over, and the
    // comment is cut off below, so the zip reader finds the same record.
    let lowest = len.saturating_sub(EOCD_SEARCH);
    let mut end = len - EOCD_LEN;
    let mut seen = false;
    loop {
        if u32_at(bytes, end) == Some(EOCD) && u16_at(bytes, end + 20).is_some_and(|c| end + EOCD_LEN + c as usize == len) {
            seen = true;
            let (size, offset) = (u32_at(bytes, end + 12).unwrap_or(0), u32_at(bytes, end + 16).unwrap_or(0));
            if u64::from(offset) + u64::from(size) == end as u64 {
                break;
            }
        }
        if end == lowest {
            return Err(if seen { invalid() } else { "the file is not a zip archive".into() });
        }
        end -= 1;
    }
    let field16 = |at: usize| u16_at(bytes, end + at).unwrap_or(0);
    let field32 = |at: usize| u32_at(bytes, end + at).unwrap_or(0);
    if end >= 20 && u32_at(bytes, end - 20) == Some(ZIP64_LOCATOR) {
        return Err("the package is a ZIP64 archive, which Candela doesn't read".into());
    }
    if field16(4) != 0 || field16(6) != 0 || field16(8) != field16(10) {
        return Err("the package is split across several files".into());
    }
    let (count, dir_size, dir_offset) = (field16(10), field32(12), field32(16));
    if count == 0xffff || dir_size == 0xffff_ffff || dir_offset == 0xffff_ffff {
        return Err("the package is a ZIP64 archive, which Candela doesn't read".into());
    }
    let dir_end = end; // the search made sure the directory ends where the record starts
    let mut out = Vec::new();
    let mut unpacked = 0u64;
    let mut entries = 0usize;
    let mut at = dir_offset as usize;
    while at < dir_end {
        if at + 46 > dir_end || u32_at(bytes, at) != Some(CENTRAL) {
            return Err(invalid());
        }
        entries += 1;
        if entries > MAX_ENTRIES {
            return Err(format!("the package has more than {MAX_ENTRIES} files"));
        }
        let made_by = u16_at(bytes, at + 4).ok_or_else(invalid)?;
        let packed = u32_at(bytes, at + 20).ok_or_else(invalid)?;
        let size = u32_at(bytes, at + 24).ok_or_else(invalid)?;
        if packed == 0xffff_ffff || size == 0xffff_ffff {
            return Err("the package is a ZIP64 archive, which Candela doesn't read".into());
        }
        unpacked += u64::from(size);
        if unpacked > MAX_UNPACKED {
            return Err(format!("the package unpacks to more than {} MB", MAX_UNPACKED >> 20));
        }
        if size > 0 && (packed == 0 || u64::from(size) > u64::from(packed) * MAX_RATIO) {
            return Err(format!("a file in the package is compressed more than {MAX_RATIO} to 1"));
        }
        let name_len = u16_at(bytes, at + 28).ok_or_else(invalid)? as usize;
        let extra_len = u16_at(bytes, at + 30).ok_or_else(invalid)? as usize;
        let comment_len = u16_at(bytes, at + 32).ok_or_else(invalid)? as usize;
        let attributes = u32_at(bytes, at + 38).ok_or_else(invalid)?;
        let name_end = at + 46 + name_len;
        if name_end > dir_end {
            return Err(invalid());
        }
        let raw = bytes[at + 46..name_end].to_vec();
        let name = String::from_utf8_lossy(&raw).into_owned();
        // A Unix link: its "contents" are the path it points to.
        let link = made_by >> 8 == 3 && (attributes >> 16) & 0o170_000 == 0o120_000;
        let folder = name.ends_with(['/', '\\']);
        let clean = clean_name(&name)?;
        if !folder {
            out.push((clean, Entry { raw, size: u64::from(size), link }));
        }
        at = name_end + extra_len + comment_len;
    }
    if at != dir_end || entries != count as usize {
        return Err(invalid());
    }
    // The comment goes: whatever it holds can't be mistaken for the directory.
    if field16(20) != 0 {
        bytes.truncate(end + EOCD_LEN);
        bytes[end + 20] = 0;
        bytes[end + 21] = 0;
    }
    Ok(Directory { files: out, entries, start: u64::from(dir_offset) })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    /// A package of `files` (name, contents), deflated.
    pub(crate) fn zip_of(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, data) in files {
            z.start_file(*name, SimpleFileOptions::default()).unwrap();
            z.write_all(data).unwrap();
        }
        z.finish().unwrap().into_inner()
    }

    fn set_u32(b: &mut [u8], at: usize, v: u32) {
        b[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }

    fn eocd(b: &[u8]) -> usize {
        (0..=b.len() - EOCD_LEN).rev().find(|&i| u32_at(b, i) == Some(EOCD)).unwrap()
    }

    #[test]
    fn package_paths_stay_inside() {
        assert_eq!(clean_name("extension/./themes//a.json").unwrap(), "extension/themes/a.json");
        assert_eq!(clean_name("extension\\themes\\a.json").unwrap(), "extension/themes/a.json");
        assert_eq!(clean_name("extension/x/../a.json").unwrap(), "extension/a.json");
        for bad in ["../a", "extension/../../a", "/etc/passwd", "\\a", "C:/a", "c:a", "a\0b", &"a".repeat(1025)] {
            assert!(clean_name(bad).is_err(), "{bad:?}");
        }
        assert_eq!(resolve("./themes/a.json", "extension/").unwrap(), "extension/themes/a.json");
        assert_eq!(resolve("themes/a.json", "extension/").unwrap(), "extension/themes/a.json");
        assert_eq!(resolve("./base.json", "extension/themes/a.json").unwrap(), "extension/themes/base.json");
        assert_eq!(resolve("../base.json", "extension/themes/a.json").unwrap(), "extension/base.json");
        assert_eq!(resolve("..\\b\\c.json", "extension/themes/a.json").unwrap(), "extension/b/c.json");
        for bad in ["../a.json", "../../a.json", "/abs.json", "D:\\a.json", "a\0.json"] {
            assert!(resolve(bad, "extension/").is_err(), "{bad:?}");
        }
        assert!(resolve("../../x.json", "extension/themes/a.json").is_err());
    }

    #[test]
    fn packages_open_and_files_read_with_their_limits() {
        let bytes = zip_of(&[("extension/package.json", b"{}"), ("extension/themes/a.json", b"{\"x\": 1}")]);
        let mut p = Package::open(bytes).unwrap();
        assert!(p.has("extension/package.json"));
        assert_eq!(p.read_text("extension/themes/a.json", 100, "the theme").unwrap(), "{\"x\": 1}");
        assert!(p.read("extension/themes/a.json", 4, "the theme").unwrap_err().contains("larger than"));
        assert!(p.read("extension/nope.json", 100, "the theme").unwrap_err().contains("missing"));
        assert!(Package::open(b"not a zip at all, just words".to_vec()).is_err());
        assert!(Package::open(Vec::new()).is_err());
    }

    #[test]
    fn zip_bombs_and_odd_archives_are_refused() {
        // A file compressed more than 200 to 1.
        let zeros = vec![0u8; 4 << 20];
        let bomb = zip_of(&[("extension/zeros.bin", &zeros)]);
        assert!(Package::open(bomb).unwrap_err().contains("compressed more than"));
        // More than 100 MB unpacked, as the directory says.
        let mut big = zip_of(&[("extension/a.bin", &[1u8; 1000]), ("extension/b.bin", &[2u8; 1000])]);
        let dir = u32_at(&big, eocd(&big) + 16).unwrap() as usize;
        set_u32(&mut big, dir + 24, 60 << 20);
        set_u32(&mut big, dir + 20, 1 << 20);
        let second = dir + 46 + "extension/a.bin".len();
        set_u32(&mut big, second + 24, 60 << 20);
        set_u32(&mut big, second + 20, 1 << 20);
        assert!(Package::open(big).unwrap_err().contains("unpacks to more than"));
        // Too many entries.
        let names: Vec<String> = (0..=MAX_ENTRIES).map(|i| format!("extension/{i}")).collect();
        let files: Vec<(&str, &[u8])> = names.iter().map(|n| (n.as_str(), &b""[..])).collect();
        assert!(Package::open(zip_of(&files)).unwrap_err().contains("more than 5000 files"));
        // ZIP64 sizes.
        let mut z64 = zip_of(&[("extension/a", b"abc")]);
        let dir = u32_at(&z64, eocd(&z64) + 16).unwrap() as usize;
        set_u32(&mut z64, dir + 24, 0xffff_ffff);
        assert!(Package::open(z64).unwrap_err().contains("ZIP64"));
        // Two entries with one name, and names that climb out or are absolute.
        let twice = zip_of(&[("extension/a.json", b"1"), ("extension/./a.json", b"2")]);
        assert!(Package::open(twice).unwrap_err().contains("two files named"));
        for name in ["../evil.json", "/abs.json", "C:/evil.json", "extension/../../evil.json", "extension/a\0.json"] {
            // The writer refuses some of these names itself: write a name of the same
            // length, then swap it in the local header and the directory.
            let stand_in = "q".repeat(name.len());
            let mut b = zip_of(&[(stand_in.as_str(), b"x")]);
            let places: Vec<usize> = (0..=b.len() - name.len()).filter(|&i| b[i..].starts_with(stand_in.as_bytes())).collect();
            assert_eq!(places.len(), 2, "{name}");
            for at in places {
                b[at..at + name.len()].copy_from_slice(name.as_bytes());
            }
            let err = Package::open(b).unwrap_err();
            assert!(err.contains("safe relative path") || err.contains("climbs out"), "{name}: {err}");
        }
        // A damaged directory.
        let mut bad = zip_of(&[("extension/a", b"abc")]);
        let end = eocd(&bad);
        set_u32(&mut bad, end + 16, 3);
        assert!(Package::open(bad).unwrap_err().contains("damaged"));
    }

    #[test]
    fn a_comment_that_looks_like_a_directory_is_cut_off() {
        let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
        z.start_file("extension/package.json", SimpleFileOptions::default()).unwrap();
        z.write_all(b"{}").unwrap();
        // A fake end-of-directory record inside the comment.
        let mut comment = b"PK\x05\x06".to_vec();
        comment.extend_from_slice(&[0u8; 18]);
        z.set_raw_comment(comment.into_boxed_slice()).unwrap();
        let bytes = z.finish().unwrap().into_inner();
        let mut p = Package::open(bytes).unwrap();
        assert_eq!(p.read_text("extension/package.json", 10, "the manifest").unwrap(), "{}");
    }

    #[test]
    fn links_in_a_package_are_never_read() {
        let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
        z.add_symlink("extension/theme.json", "/etc/passwd", SimpleFileOptions::default()).unwrap();
        let bytes = z.finish().unwrap().into_inner();
        let mut p = Package::open(bytes).unwrap();
        assert!(p.read("extension/theme.json", 100, "the theme").unwrap_err().contains("is a link"));
    }
}
