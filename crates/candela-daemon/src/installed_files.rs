//! The list of Candela's files in its program folder, `candela-files.txt`: what
//! Setup and the updater put there, one name a line. The uninstaller deletes the
//! files named there (and nothing else), then the folder once it is empty, so files
//! of the user's that ended up in the folder stay. Setup writes the list; the
//! updater adds what each update brings ([`record`]).
//!
//! Setup includes this file, and so can the service for its updater (it uses the
//! standard library only).

use std::fs;
use std::io;
use std::path::Path;

/// The list's file name in the program folder.
pub const FILE: &str = "candela-files.txt";

/// The list's first line, for whoever opens it.
const HEADER: &str =
    "# Candela's files in this folder: its uninstaller deletes these, and nothing else.";

/// Whether `name` can be a file in the program folder: a plain file name, not a
/// path, and one Windows allows.
pub fn is_plain_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 255
        && name != "."
        && name != ".."
        && !name.ends_with(['.', ' '])
        && !name
            .chars()
            .any(|c| c.is_control() || r#"\/:*?"<>|"#.contains(c))
}

/// The names in a list's text: one a line; blank lines, `#` lines and anything
/// that isn't a plain file name are skipped, and each name counts once (Windows
/// names ignore case).
pub fn parse(text: &str) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for line in text.lines().map(str::trim) {
        if line.starts_with('#') || !is_plain_name(line) {
            continue;
        }
        if !names.iter().any(|n| n.eq_ignore_ascii_case(line)) {
            names.push(line.to_string());
        }
    }
    names
}

/// The list's text for `names`.
pub fn render(names: &[String]) -> String {
    let mut text = format!("{HEADER}\r\n");
    for name in names {
        text.push_str(name);
        text.push_str("\r\n");
    }
    text
}

/// The names listed in program folder `dir` (none without a list).
pub fn read(dir: &Path) -> Vec<String> {
    fs::read_to_string(dir.join(FILE))
        .map(|text| parse(&text))
        .unwrap_or_default()
}

/// Adds `names` (files just put in program folder `dir`) to its list, which keeps
/// the names it had whose files are still there, and names itself. `write` writes
/// the list: the one writer of Candela's files (`candela-core/src/files.rs`, whole
/// or not at all and never through a link with administrator rights), which the
/// service and Setup each pass in, since this file can't name their crates.
pub fn record<'a>(
    dir: &Path,
    names: impl IntoIterator<Item = &'a str>,
    write: impl FnOnce(&Path, &[u8]) -> io::Result<()>,
) -> io::Result<()> {
    let mut list: Vec<String> = read(dir)
        .into_iter()
        .filter(|n| n.eq_ignore_ascii_case(FILE) || dir.join(n).is_file())
        .collect();
    for name in names.into_iter().chain([FILE]) {
        if is_plain_name(name) && !list.iter().any(|n| n.eq_ignore_ascii_case(name)) {
            list.push(name.to_string());
        }
    }
    write(&dir.join(FILE), render(&list).as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("candela-files-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn only_plain_names_are_listed() {
        let text = "# a comment\r\ncandela.exe\r\n\r\n  candelaw.exe  \r\nCANDELA.EXE\r\n..\\evil.dll\r\n\
                    C:\\Windows\\x.dll\r\nsub/file\r\nstream:x\r\n..\r\ntrailing.\r\nok name.txt\r\n";
        assert_eq!(parse(text), ["candela.exe", "candelaw.exe", "ok name.txt"]);
        assert!(is_plain_name("candela-app.exe") && is_plain_name("README.txt"));
        for bad in [
            "", ".", "..", "a\\b", "a/b", "c:x", "a*", "a?", "a\"", "a<", "a>", "a|", "x ", "x.",
            "tab\tx",
        ] {
            assert!(!is_plain_name(bad), "{bad:?}");
        }
        assert!(!is_plain_name(&"x".repeat(256)));
    }

    #[test]
    fn the_list_reads_back_as_written() {
        let names = vec!["candela.exe".to_string(), "uninstall.exe".to_string()];
        let text = render(&names);
        assert!(text.starts_with("# "), "{text}");
        assert_eq!(parse(&text), names);
    }

    #[test]
    fn recording_keeps_what_is_still_there_and_adds_the_new() {
        let dir = temp_dir("record");
        assert!(read(&dir).is_empty());
        for f in ["candela.exe", "old.dll", "new.dll"] {
            fs::write(dir.join(f), b"x").unwrap();
        }
        // The list as it is written (the programs pass their atomic writer).
        let write = |path: &std::path::Path, bytes: &[u8]| fs::write(path, bytes);
        record(&dir, ["candela.exe", "old.dll", "gone.bin"], write).unwrap();
        assert_eq!(read(&dir), ["candela.exe", "old.dll", "gone.bin", FILE]);
        // The next update: what is gone drops out, what it brings is added once.
        fs::remove_file(dir.join("old.dll")).unwrap();
        record(&dir, ["CANDELA.EXE", "new.dll", "..\\elsewhere.dll"], write).unwrap();
        assert_eq!(read(&dir), ["candela.exe", FILE, "new.dll"]);
        let _ = fs::remove_dir_all(&dir);
    }
}
