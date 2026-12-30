//! Push tokens for `http_push` adapters whose file sets none.
//!
//! Pushes must always carry a token (`POST /api/adapters/{id}/push`), so another
//! program, account or computer can't feed an adapter made-up game data. An
//! adapter file may set its own `token`; otherwise Candela makes a random one
//! the first time the adapter loads and keeps it in `.push-tokens.json` in the
//! adapters folder (a hidden file the loader skips), by adapter id. Kept there
//! rather than written into the adapter file, it stays the same when the file is
//! edited, or replaced by a newer version, so the game's own
//! configuration keeps working.

use crate::files;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The file, in the adapters folder.
pub(crate) const FILE: &str = ".push-tokens.json";

/// The token every example used to have; still accepted when a file sets it, but
/// worth replacing.
pub(crate) const WELL_KNOWN: &str = "candela";

/// The stored tokens, read once per load.
pub(crate) struct Tokens {
    path: PathBuf,
    map: BTreeMap<String, String>,
    changed: bool,
}

impl Tokens {
    /// Reads the tokens kept in `dir` (none when the file is missing).
    pub(crate) fn load(dir: &Path) -> Self {
        let path = dir.join(FILE);
        let map = match files::read_text(&path, 1 << 20) {
            Ok(text) => serde_json::from_str(&text).unwrap_or_else(|e| {
                tracing::warn!(
                    "{} is unreadable ({e}); push adapters without a token get new ones",
                    path.display()
                );
                BTreeMap::new()
            }),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => BTreeMap::new(),
            Err(e) => {
                tracing::warn!("cannot read {}: {e}", path.display());
                BTreeMap::new()
            }
        };
        Self {
            path,
            map,
            changed: false,
        }
    }

    /// The token of adapter `id`, made now if it has none yet.
    pub(crate) fn get_or_make(&mut self, id: &str) -> Result<String, String> {
        if let Some(t) = self.map.get(id) {
            return Ok(t.clone());
        }
        let token = random_token()?;
        self.map.insert(id.to_string(), token.clone());
        self.changed = true;
        Ok(token)
    }

    /// Writes the tokens back if one was made.
    pub(crate) fn save(&mut self) {
        if !self.changed {
            return;
        }
        let text = serde_json::to_string_pretty(&self.map).unwrap_or_default() + "\n";
        match files::write(&self.path, text.as_bytes()) {
            Ok(()) => self.changed = false,
            Err(e) => tracing::warn!(
                "cannot keep the push tokens in {}: {e}; they change when Candela restarts",
                self.path.display()
            ),
        }
    }
}

/// 128 random bits from the system, as 32 hexadecimal digits.
pub(crate) fn random_token() -> Result<String, String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|e| format!("cannot make a random push token: {e}"))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_are_random_and_kept() {
        let dir = std::env::temp_dir().join(format!("candela-tokens-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut t = Tokens::load(&dir);
        let a = t.get_or_make("cs2").unwrap();
        let b = t.get_or_make("dota2").unwrap();
        assert_eq!(a.len(), 32);
        assert!(a.bytes().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(a, b);
        assert_eq!(t.get_or_make("cs2").unwrap(), a, "the same until saved");
        t.save();
        let mut again = Tokens::load(&dir);
        assert_eq!(again.get_or_make("cs2").unwrap(), a, "kept in the file");
        assert!(!again.changed);
        // A broken file is replaced by new tokens rather than stopping the adapters.
        std::fs::write(dir.join(FILE), "{ broken").unwrap();
        let mut broken = Tokens::load(&dir);
        assert_ne!(broken.get_or_make("cs2").unwrap(), a);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
