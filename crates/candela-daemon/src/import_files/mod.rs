//! What the "Import from other programs" readers share: reading another
//! program's file without disturbing it, decoding its text, and a read-only
//! SQLite reader for the databases ([`sqlite`]).
//!
//! The other programs' files are only read, never written, renamed, deleted or
//! locked (each import's description, section 11): a file is opened read-only
//! with full sharing, read whole at once and closed.

pub(crate) mod sqlite;

use std::path::{Path, PathBuf};
use std::time::Duration;

/// Reads a whole file without keeping it open, letting its program read,
/// write and delete it meanwhile. A file over `max` bytes is refused unread;
/// a sharing violation is tried once more after `pause`.
pub(crate) fn read_shared(path: &Path, max: u64, pause: Duration) -> Result<Vec<u8>, String> {
    let once = || -> std::io::Result<Vec<u8>> {
        use std::io::Read;
        let mut opts = std::fs::OpenOptions::new();
        opts.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            // FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE.
            opts.share_mode(0x1 | 0x2 | 0x4);
        }
        let f = opts.open(path)?;
        if f.metadata()?.len() > max {
            return Err(std::io::Error::other(format!("larger than {} MiB: not a settings file", max >> 20)));
        }
        let mut bytes = Vec::new();
        f.take(max + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > max {
            return Err(std::io::Error::other("it grew while it was read"));
        }
        Ok(bytes)
    };
    // ERROR_SHARING_VIOLATION and ERROR_LOCK_VIOLATION.
    let busy = |e: &std::io::Error| cfg!(windows) && matches!(e.raw_os_error(), Some(32 | 33));
    match once() {
        Err(e) if busy(&e) => {
            std::thread::sleep(pause);
            once()
        }
        other => other,
    }
    .map_err(|e| format!("{} can’t be read: {e}", path.display()))
}

/// Windows-1252's characters for the bytes 0x80 to 0x9F (the rest are
/// Latin-1's).
const CP1252_HIGH: [char; 32] = [
    '\u{20AC}', '\u{81}', '\u{201A}', '\u{192}', '\u{201E}', '\u{2026}', '\u{2020}', '\u{2021}', '\u{2C6}', '\u{2030}', '\u{160}', '\u{2039}', '\u{152}', '\u{8D}', '\u{17D}', '\u{8F}',
    '\u{90}', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}', '\u{2022}', '\u{2013}', '\u{2014}', '\u{2DC}', '\u{2122}', '\u{161}', '\u{203A}', '\u{153}', '\u{9D}', '\u{17E}', '\u{178}',
];

/// `bytes` as Windows-1252 text.
pub(crate) fn cp1252(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|&b| match b {
            0x80..=0x9F => CP1252_HIGH[usize::from(b - 0x80)],
            _ => char::from(b),
        })
        .collect()
}

/// Text that is UTF-8 (a byte-order mark dropped), else Windows-1252: the
/// "ANSI" code page Western Windows uses. Line by line, as Equalizer APO
/// decodes its files (device-settings-import.md 4.1); `None` for UTF-16 or
/// binary data (a zero byte).
pub(crate) fn text_lines(bytes: &[u8]) -> Option<Vec<String>> {
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    if bytes.contains(&0) {
        return None;
    }
    Some(
        bytes
            .split(|&b| b == b'\n')
            .map(|line| {
                let line = line.strip_suffix(b"\r").unwrap_or(line);
                std::str::from_utf8(line).map_or_else(|_| cp1252(line), str::to_string)
            })
            .collect(),
    )
}

/// Seconds since 1970 of a file's last change.
pub(crate) fn modified(path: &Path) -> Option<u64> {
    let t = std::fs::metadata(path).ok()?.modified().ok()?;
    Some(t.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs())
}

/// The entries of `dir`, sorted by name (none when it can't be listed).
pub(crate) fn entries(dir: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = std::fs::read_dir(dir).map(|r| r.filter_map(|e| e.ok().map(|e| e.path())).collect()).unwrap_or_default();
    out.sort();
    out
}

pub(crate) fn file_name(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// A path with `tail` added to its name (`database.db-wal`).
pub(crate) fn with_tail(path: &Path, tail: &str) -> PathBuf {
    let mut s = path.as_os_str().to_owned();
    s.push(tail);
    PathBuf::from(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_utf8_else_windows_1252_line_by_line() {
        let lines = text_lines(b"\xEF\xBB\xBFPreamp: -3 dB\r\nDevice: Lautsprecher \xFCber\nDevice: Gro\xC3\x9F").unwrap();
        assert_eq!(lines, ["Preamp: -3 dB", "Device: Lautsprecher über", "Device: Groß"]);
        assert_eq!(cp1252(b"\x80\x99"), "€™");
        assert!(text_lines(b"\xFF\xFEP\0").is_none(), "UTF-16 isn't this text");
    }
}
