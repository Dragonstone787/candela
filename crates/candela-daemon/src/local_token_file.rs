//! The local token's file, `local-token.txt` in the account's local app-data
//! Candela folder (`%LOCALAPPDATA%\candela` on Windows), next to `instance.json`.
//!
//! The service's API answers programs on this PC only when they show the token
//! (see `web/local_auth.rs`): as `Authorization: Bearer <token>`, or in the cookie a
//! browser gets through a one-time ticket. The file holds the token alone, as hex,
//! and only the account can read it (mode 0600 on Unix, an access list of the
//! account alone on Windows), so only the account's own programs can sign in.
//! Unlike the instance file it stays when the service ends, so a browser keeps its
//! cookie across restarts, until a new token is made (Settings › Connections).
//!
//! The service writes it (`local_token.rs`); `candela token`, `candela open`, the
//! tray app and Setup read it. They all include this file (the standard library
//! only).

use std::io;
use std::path::{Path, PathBuf};

/// The file's name in the Candela folder.
pub const FILE: &str = "local-token.txt";

/// The longest file read: a token is 64 hex digits.
const MAX_LEN: u64 = 4096;

/// The file for the account whose local app data is `local_data`.
pub fn path(local_data: &Path) -> PathBuf {
    local_data.join("candela").join(FILE)
}

/// Whether `token` is one the service makes and takes: 32 to 128 hex digits.
pub fn valid(token: &str) -> bool {
    (32..=128).contains(&token.len()) && token.bytes().all(|b| b.is_ascii_hexdigit())
}

/// The token in the file's text (spaces and line ends around it don't count);
/// `None` unless it is a token.
pub fn parse(text: &str) -> Option<String> {
    let token = text.trim();
    valid(token).then(|| token.to_string())
}

/// The token in the file in `local_data`.
pub fn read(local_data: &Path) -> io::Result<String> {
    use std::io::Read;
    let mut text = String::new();
    std::fs::File::open(path(local_data))?
        .take(MAX_LEN)
        .read_to_string(&mut text)?;
    parse(&text).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "the file holds no token"))
}

/// The header line that signs a request in with `token`, for a request written by
/// hand (`Authorization: Bearer …` and its line end).
pub fn header_line(token: &str) -> String {
    format!("Authorization: Bearer {token}\r\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOKEN: &str = "0f1e2d3c4b5a69788796a5b4c3d2e1f00f1e2d3c4b5a69788796a5b4c3d2e1f0";

    #[test]
    fn a_token_is_hex_of_a_fair_length() {
        assert!(valid(TOKEN));
        assert!(valid(&"A".repeat(32)) && valid(&"f".repeat(128)));
        for bad in ["", "0123", &"f".repeat(31), &"f".repeat(129), &format!("{}g", &TOKEN[1..]), &format!("{} ", &TOKEN[1..])] {
            assert!(!valid(bad), "{bad:?}");
        }
        assert_eq!(parse(&format!("  {TOKEN}\r\n")).as_deref(), Some(TOKEN));
        assert_eq!(parse("not a token"), None);
        assert_eq!(header_line("ab"), "Authorization: Bearer ab\r\n");
    }

    #[test]
    fn the_file_is_in_the_candela_folder() {
        let dir = std::env::temp_dir().join(format!("candela-local-token-file-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(path(&dir), dir.join("candela").join("local-token.txt"));
        assert_eq!(read(&dir).unwrap_err().kind(), io::ErrorKind::NotFound);
        std::fs::create_dir_all(dir.join("candela")).unwrap();
        std::fs::write(path(&dir), "damaged").unwrap();
        assert_eq!(read(&dir).unwrap_err().kind(), io::ErrorKind::InvalidData);
        std::fs::write(path(&dir), format!("{TOKEN}\n")).unwrap();
        assert_eq!(read(&dir).unwrap(), TOKEN);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
