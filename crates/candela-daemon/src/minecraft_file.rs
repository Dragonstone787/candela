//! `minecraft.json` in the account's local Candela folder (`%LOCALAPPDATA%\candela`
//! on Windows, `~/.local/share/candela` on Linux), next to `instance.json`: where
//! Candela's mod for Minecraft finds the address it pushes the game's state to and
//! the token of the `minecraft` push adapter. Launchers keep their instances in
//! folders of their own (the Minecraft Launcher, CurseForge, Prism), so the mod
//! can't take anything from the instance's folder; this file's place is the same
//! for all of them, and the player types nothing.
//!
//! ```json
//! { "format": "candela.minecraft/1",
//!   "url": "http://127.0.0.1:7733/api/adapters/minecraft/push",
//!   "token": "<32 hex digits>" }
//! ```
//!
//! The account's own service writes it (a run with another settings file has no
//! place for it, as it has no instance file) while the `minecraft` adapter is
//! loaded: after every (re)load of the game integrations it is written, rewritten
//! when the token or the address changed, or removed when the adapter is off,
//! deleted or broken (the push would be refused then). It is removed when the
//! service stops. Only the account can read it (it holds the token): mode 0600 on
//! Unix, an access list of the account alone on Windows, never written through a
//! link while Candela has administrator rights (see `candela_games::files`).

use candela_games::{PushRegistry, files};
use serde_json::json;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// The file's name in the account's Candela folder.
pub const FILE: &str = "minecraft.json";
/// What `format` says: the mod reads files of this format.
pub const FORMAT: &str = "candela.minecraft/1";
/// The push adapter whose address and token the file holds (the Minecraft
/// template's id).
pub const ADAPTER: &str = candela_core::scene::minecraft::ID;
/// Largest file read back when comparing (it is a few hundred bytes).
const MAX_FILE: u64 = 1 << 16;

/// The file of this service: where it goes and the address pushes reach.
#[derive(Default)]
pub struct MinecraftFile {
    place: Mutex<Option<Place>>,
}

#[derive(Clone)]
struct Place {
    path: PathBuf,
    addr: SocketAddr,
}

/// The file for the account whose local app data is `local_data`.
pub fn path(local_data: &Path) -> PathBuf {
    local_data.join("candela").join(FILE)
}

/// The file's text for pushes to `addr` with `token`.
pub fn text(addr: SocketAddr, token: &str) -> String {
    let doc = json!({
        "format": FORMAT,
        "url": format!("http://{addr}/api/adapters/{ADAPTER}/push"),
        "token": token,
    });
    serde_json::to_string_pretty(&doc).unwrap_or_default() + "\n"
}

impl MinecraftFile {
    /// Sets where the file goes: for the account's own service (its local data
    /// folder; `None` for a run with another settings file, which writes no file),
    /// listening at `addr` (a wildcard is reached at this PC's address).
    pub fn set_place(&self, local_data: Option<&Path>, addr: SocketAddr) {
        *crate::state::lock(&self.place) = local_data.map(|dir| Place {
            path: path(dir),
            addr: crate::instance::connect_addr(addr),
        });
    }

    /// Writes the file while the `minecraft` push adapter is loaded (`push` has its
    /// inbox), unless it already says the same; removes it otherwise. Called after
    /// every (re)load of the integrations. A file that can't be written is logged.
    pub fn sync(&self, push: &PushRegistry) {
        let Some(place) = crate::state::lock(&self.place).clone() else { return };
        match push.token(ADAPTER) {
            Some(token) => write(&place.path, &text(place.addr, &token)),
            None => remove(&place.path),
        }
    }

    /// Removes the file (the service stops).
    pub fn remove(&self) {
        if let Some(place) = crate::state::lock(&self.place).clone() {
            remove(&place.path);
        }
    }
}

fn write(path: &Path, text: &str) {
    if files::read_text(path, MAX_FILE).is_ok_and(|now| now == text) {
        return;
    }
    match files::write_private(path, text.as_bytes()) {
        Ok(()) => tracing::info!("Minecraft finds Candela through {}", path.display()),
        Err(e) => tracing::warn!("cannot write {} for Minecraft's mod: {e}", path.display()),
    }
}

fn remove(path: &Path) {
    match files::remove(path) {
        Ok(()) => tracing::info!("removed {}: no Minecraft data source runs", path.display()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => tracing::warn!("cannot remove {}: {e}", path.display()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("candela-minecraft-file-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn read(dir: &Path) -> Option<Value> {
        std::fs::read_to_string(path(dir)).ok().map(|t| serde_json::from_str(&t).unwrap())
    }

    #[test]
    fn the_file_follows_the_minecraft_adapter() {
        let local = temp_dir("sync");
        let file = MinecraftFile::default();
        let push = PushRegistry::new();
        // No place (another settings file): nothing is written.
        push.register(ADAPTER, Some("a".repeat(32)));
        file.sync(&push);
        assert!(read(&local).is_none());

        file.set_place(Some(&local), SocketAddr::from(([0, 0, 0, 0], 7734)));
        file.sync(&push);
        let v = read(&local).expect("written while the adapter is loaded");
        assert_eq!(v["format"], FORMAT);
        // A wildcard address is reached at this PC's.
        assert_eq!(v["url"], "http://127.0.0.1:7734/api/adapters/minecraft/push");
        assert_eq!(v["token"], "a".repeat(32));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(path(&local)).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600, "only the account reads the token");
        }

        // A new token (the adapter's file set one) is written over the old one.
        push.register(ADAPTER, Some("b".repeat(32)));
        file.sync(&push);
        assert_eq!(read(&local).unwrap()["token"], "b".repeat(32));
        // Deleted by hand: back at the next sync.
        std::fs::remove_file(path(&local)).unwrap();
        file.sync(&push);
        assert!(read(&local).is_some());

        // Other push adapters don't count; without Minecraft's the file goes.
        push.unregister(ADAPTER);
        push.register("cs2", Some("c".repeat(32)));
        file.sync(&push);
        assert!(read(&local).is_none());
        file.sync(&push);

        push.register(ADAPTER, Some("d".repeat(32)));
        file.sync(&push);
        assert!(read(&local).is_some());
        file.remove();
        assert!(read(&local).is_none(), "gone when the service stops");
        let _ = std::fs::remove_dir_all(&local);
    }

    #[test]
    fn addresses_are_written_as_urls() {
        let token = "0123456789abcdef0123456789abcdef";
        let v4: Value = serde_json::from_str(&text(SocketAddr::from(([127, 0, 0, 1], 7733)), token)).unwrap();
        assert_eq!(v4, json!({
            "format": "candela.minecraft/1",
            "url": "http://127.0.0.1:7733/api/adapters/minecraft/push",
            "token": token,
        }));
        let v6: Value = serde_json::from_str(&text("[::1]:7740".parse().unwrap(), token)).unwrap();
        assert_eq!(v6["url"], "http://[::1]:7740/api/adapters/minecraft/push");
    }
}
