//! Finding the player's name in War Thunder's own log files, so kills, hits and
//! deaths work without setting `player_name`. Only when the user turns it on
//! (`find_name_in_logs`, off by default): the logs are the user's files.
//!
//! The game logs each session to `<game folder>/.game_logs/*.clog`, obscured with
//! a fixed 128-byte XOR key (the key other tools publish too, for example
//! ThunderTac, Apache-2.0). After logging in it writes
//! `<name>[<account id>] successfully passed yuplay authorization, …`. Only the
//! name is taken from that line: the rest of it (it carries a login token) and of
//! the log is never kept, logged or sent anywhere.
//!
//! The game folder is found from the usual install places (the Gaijin launcher's
//! folder and every Steam library), never from the running game: reading files
//! on disk does not touch the game process, so this is as safe with anti-cheat
//! as the telemetry server.

use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// The key the logs are XOR-ed with, repeating every 128 bytes.
const KEY: [u8; 128] = [
    0x82, 0x87, 0x97, 0x40, 0x8D, 0x8B, 0x46, 0x0B, 0xBB, 0x73, 0x94, 0x03, 0xE5, 0xB3, 0x83, 0x53,
    0x69, 0x6B, 0x83, 0xDA, 0x95, 0xAF, 0x4A, 0x23, 0x87, 0xE5, 0x97, 0xAC, 0x24, 0x58, 0xAF, 0x36,
    0x4E, 0xE1, 0x5A, 0xF9, 0xF1, 0x01, 0x4B, 0xB1, 0xAD, 0xB6, 0x4C, 0x4C, 0xFA, 0x74, 0x28, 0x69,
    0xC2, 0x8B, 0x11, 0x17, 0xD5, 0xB6, 0x47, 0xCE, 0xB3, 0xB7, 0xCD, 0x55, 0xFE, 0xF9, 0xC1, 0x24,
    0xFF, 0xAE, 0x90, 0x2E, 0x49, 0x6C, 0x4E, 0x09, 0x92, 0x81, 0x4E, 0x67, 0xBC, 0x6B, 0x9C, 0xDE,
    0xB1, 0x0F, 0x68, 0xBA, 0x8B, 0x80, 0x44, 0x05, 0x87, 0x5E, 0xF3, 0x4E, 0xFE, 0x09, 0x97, 0x32,
    0xC0, 0xAD, 0x9F, 0xE9, 0xBB, 0xFD, 0x4D, 0x06, 0x91, 0x50, 0x89, 0x6E, 0xE0, 0xE8, 0xEE, 0x99,
    0x53, 0x00, 0x3C, 0xA6, 0xB8, 0x22, 0x41, 0x32, 0xB1, 0xBD, 0xF5, 0x28, 0x50, 0xE0, 0x72, 0xAE,
];

/// How much of a log is read: the login is near its start.
const MAX_READ: u64 = 16 << 20;
/// How many of the newest logs are searched.
const MAX_LOGS: usize = 3;
/// What follows the account id on the login line.
const LOGIN_MARK: &[u8] = b"] successfully passed yuplay authorization";
/// The folder inside the game folder that holds the logs.
const LOGS: &str = ".game_logs";

/// The player's name from the newest of the logs in `dirs` that has a login.
pub(crate) fn find(dirs: &[PathBuf]) -> Option<String> {
    newest_logs(dirs, MAX_LOGS)
        .into_iter()
        .find_map(|log| match read_name(&log) {
            Ok(name) => name,
            Err(e) => {
                tracing::debug!("War Thunder log {}: {e}", log.display());
                None
            }
        })
}

/// The folders that hold the game's logs: `configured` alone when given (the
/// `game_logs` setting), else those of the usual install places that exist.
pub(crate) fn log_dirs(configured: Option<&Path>) -> Vec<PathBuf> {
    if let Some(dir) = configured {
        return vec![dir.to_path_buf()];
    }
    let mut games: Vec<PathBuf> = Vec::new();
    let env = |name: &str| std::env::var_os(name).map(PathBuf::from);
    let mut steam_roots: Vec<PathBuf> = Vec::new();
    if cfg!(windows) {
        // The Gaijin launcher installs to %LOCALAPPDATA%\WarThunder by default.
        if let Some(local) = env("LOCALAPPDATA") {
            games.push(local.join("WarThunder"));
        }
        for var in ["ProgramFiles(x86)", "ProgramFiles"] {
            if let Some(p) = env(var) {
                steam_roots.push(p.join("Steam"));
            }
        }
    } else {
        let home = env("HOME");
        let config = env("XDG_CONFIG_HOME").or_else(|| home.as_ref().map(|h| h.join(".config")));
        if let Some(c) = config {
            games.push(c.join("WarThunder"));
        }
        if let Some(h) = &home {
            games.push(h.join("WarThunder"));
            steam_roots.push(h.join(".local/share/Steam"));
            steam_roots.push(h.join(".steam/steam"));
        }
    }
    for root in &steam_roots {
        let vdf = root.join("steamapps").join("libraryfolders.vdf");
        let mut libraries = std::fs::read_to_string(&vdf)
            .map(|text| steam_libraries(&text))
            .unwrap_or_default();
        libraries.insert(0, root.clone());
        for lib in libraries {
            games.push(lib.join("steamapps").join("common").join("War Thunder"));
        }
    }
    let mut dirs: Vec<PathBuf> = Vec::new();
    for dir in games.into_iter().map(|g| g.join(LOGS)) {
        if dir.is_dir() && !dirs.contains(&dir) {
            dirs.push(dir);
        }
    }
    dirs
}

/// The library folders listed in Steam's `libraryfolders.vdf` (`"path" "D:\\SteamLibrary"`).
fn steam_libraries(vdf: &str) -> Vec<PathBuf> {
    crate::installed::vdf_paths(vdf)
}

/// The folders War Thunder installs to outside Steam: the Gaijin launcher's
/// (`%LOCALAPPDATA%\WarThunder` on Windows, `~/.config/WarThunder` or
/// `~/WarThunder` on Linux).
pub(crate) fn own_folders() -> Vec<PathBuf> {
    let env = |name: &str| std::env::var_os(name).map(PathBuf::from);
    let mut games = Vec::new();
    if cfg!(windows) {
        games.extend(env("LOCALAPPDATA").map(|l| l.join("WarThunder")));
    } else {
        let home = env("HOME");
        let config = env("XDG_CONFIG_HOME").or_else(|| home.as_ref().map(|h| h.join(".config")));
        games.extend(config.map(|c| c.join("WarThunder")));
        games.extend(home.map(|h| h.join("WarThunder")));
    }
    games
}

/// The newest `.clog` files in `dirs`, newest first.
fn newest_logs(dirs: &[PathBuf], n: usize) -> Vec<PathBuf> {
    let mut logs: Vec<(SystemTime, PathBuf)> = dirs
        .iter()
        .filter_map(|d| std::fs::read_dir(d).ok())
        .flatten()
        .filter_map(Result::ok)
        .filter(|e| {
            e.path()
                .extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("clog"))
        })
        .filter_map(|e| {
            let modified = e.metadata().ok()?.modified().ok()?;
            Some((modified, e.path()))
        })
        .collect();
    logs.sort_by_key(|(modified, _)| std::cmp::Reverse(*modified));
    logs.into_iter().take(n).map(|(_, p)| p).collect()
}

/// The name from the last login in the start of one log.
fn read_name(path: &Path) -> io::Result<Option<String>> {
    let mut data = Vec::new();
    File::open(path)?.take(MAX_READ).read_to_end(&mut data)?;
    Ok(name_in(&data))
}

/// Decodes a log (from its first byte) and finds the name of its last login.
fn name_in(data: &[u8]) -> Option<String> {
    let text: Vec<u8> = data
        .iter()
        .zip(KEY.iter().cycle())
        .map(|(b, k)| b ^ k)
        .collect();
    let mut name = None;
    let mut from = 0;
    while let Some(i) = find_bytes(&text[from..], LOGIN_MARK) {
        let at = from + i;
        if let Some(n) = name_before(&text[..at]) {
            name = Some(n);
        }
        from = at + LOGIN_MARK.len();
    }
    name
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

/// The name in `…<name>[<account id>` (the text just before `]`).
fn name_before(text: &[u8]) -> Option<String> {
    let open = text.iter().rposition(|&b| b == b'[')?;
    let id = &text[open + 1..];
    if id.is_empty() || !id.iter().all(u8::is_ascii_digit) {
        return None;
    }
    let head = &text[..open];
    let start = head
        .iter()
        .rposition(|&b| !is_name_byte(b))
        .map_or(0, |i| i + 1);
    let name = std::str::from_utf8(&head[start..]).ok()?;
    let name = name.trim_matches(|c| c == '.' || c == '-');
    (!name.is_empty() && name.len() <= 64).then(|| name.to_string())
}

/// Bytes a name is made of: letters, digits, `_`, a platform suffix (`@psn`), and
/// any non-ASCII letter (names on the Chinese servers).
fn is_name_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'@' | b'-' | b'.') || b >= 0x80
}

/// A log as the game writes it: XOR-ed from its first byte.
#[cfg(test)]
pub(crate) fn encode(text: &str) -> Vec<u8> {
    text.bytes().zip(KEY.iter().cycle()).map(|(b, k)| b ^ k).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("candela-wt-nick-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    const LOGIN: &str = "[E] 12:00:01.250 Kampfwurst[123456789] successfully passed yuplay authorization, use jwt token eyJhbGciOi.secret.token\n";

    #[test]
    fn the_name_comes_from_the_login_line_only() {
        let log = format!("start\n{}\nloading\n{LOGIN}more lines\n", "x".repeat(300));
        assert_eq!(name_in(&encode(&log)).as_deref(), Some("Kampfwurst"));
        assert_eq!(name_in(&encode("no login here\n")), None);
        assert_eq!(name_in(b""), None);
        // Not decoded: nothing is found.
        assert_eq!(name_in(LOGIN.as_bytes()), None);
    }

    #[test]
    fn the_last_login_wins_and_odd_lines_are_skipped() {
        let log = format!(
            "{LOGIN}x [abc] successfully passed yuplay authorization\nOther_Pilot@psn[42] successfully passed yuplay authorization, use jwt token t\n"
        );
        assert_eq!(name_in(&encode(&log)).as_deref(), Some("Other_Pilot@psn"));
        let chinese = "玩家名字[7] successfully passed yuplay authorization\n";
        assert_eq!(name_in(&encode(chinese)).as_deref(), Some("玩家名字"));
    }

    #[test]
    fn the_newest_log_is_read() {
        let dir = temp_dir("newest");
        std::fs::write(dir.join("2026_12_01.clog"), encode("Old_Account[1] successfully passed yuplay authorization\n")).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(dir.join("2026_12_08.clog"), encode(LOGIN)).unwrap();
        std::fs::write(dir.join("notes.txt"), "Someone[1] successfully passed yuplay authorization").unwrap();
        assert_eq!(find(std::slice::from_ref(&dir)).as_deref(), Some("Kampfwurst"));

        // The newest log has no login yet (the game is starting): the one before it.
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(dir.join("2026_12_09.clog"), encode("starting\n")).unwrap();
        assert_eq!(find(std::slice::from_ref(&dir)).as_deref(), Some("Kampfwurst"));
        assert_eq!(find(&[dir.join("missing")]), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn steam_library_folders_are_read() {
        let vdf = r#""libraryfolders"
{
	"0"
	{
		"path"		"C:\\Program Files (x86)\\Steam"
		"label"		""
	}
	"1"
	{
		"path"		"D:\\SteamLibrary"
	}
}"#;
        assert_eq!(
            steam_libraries(vdf),
            vec![PathBuf::from(r"C:\Program Files (x86)\Steam"), PathBuf::from(r"D:\SteamLibrary")]
        );
    }

    #[test]
    fn a_configured_folder_is_used_alone() {
        let dir = PathBuf::from("/somewhere/.game_logs");
        assert_eq!(log_dirs(Some(&dir)), vec![dir]);
    }
}
