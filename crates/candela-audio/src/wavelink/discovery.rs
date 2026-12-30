//! Finding Wave Link 3: the ports to try.
//!
//! Wave Link 3 writes the port it listens on, which changes at each launch, to
//! `ws-info.json` (`{"port": 1884}`) in its app package's folder,
//! `%LOCALAPPDATA%\Packages\Elgato.WaveLink_g54w8ztgkx496\LocalState`. The file is
//! read again before every connection; its port comes first, then the range the
//! sources fall back to, 1884 to 1893. Neither is trusted: a port is used only once
//! it answers as Wave Link (`client.rs`). Without a Wave Link package folder Wave
//! Link 3 isn't installed for this user, and no port is tried at all, so Candela
//! doesn't knock on other programs' ports for nothing.
//!
//! Ported from wavelink-ts (<https://github.com/Raphiiko/wavelink-ts>, commit
//! 5fef568416, MIT, see `mod.rs` for the licence): `PROTOCOL.md` ("Connection
//! Details", "Connection Errors") and `src/client.ts` (`getDefaultWsInfoPath`,
//! `getInitialPort`). From WaveLinkAdapter
//! (<https://github.com/Nekit678/WaveLinkAdapter>, commit 13856f7556, MIT):
//! `src/wavelink_adapter/client.py` (`discover_ports`, `_candidate_ws_info_paths`:
//! other `Elgato.WaveLink*` packages too, a port that must be a whole number from 1
//! to 65535 and not `true`, each port once). From WaveLink-Bridge
//! (<https://github.com/kickfireice/WaveLink-Bridge>, commit 2194043131, MIT):
//! `src/WaveLinkBridgeUnofficial/WaveLink/WaveLinkClient.cs` (`DiscoverPortAsync`:
//! the file's port is a hint that has to answer, read again for every connection).

use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};

/// Wave Link 3's app package (the release).
pub const PACKAGE: &str = "Elgato.WaveLink_g54w8ztgkx496";
/// What every Wave Link package's folder name starts with (a beta's too).
const PACKAGE_PREFIX: &str = "elgato.wavelink";
/// The file Wave Link writes its port to, in its package's folder.
const PORT_FILE: [&str; 2] = ["LocalState", "ws-info.json"];
/// The ports the sources try when the file doesn't help.
pub const FALLBACK_PORTS: RangeInclusive<u16> = 1884..=1893;

/// Where to look for Wave Link.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Discovery {
    /// The user's app packages (`%LOCALAPPDATA%\Packages`), if known.
    pub packages: Option<PathBuf>,
    /// The ports tried after the file's, in order.
    pub fallback: Vec<u16>,
}

impl Discovery {
    /// This PC's: the signed-in user's app packages and Wave Link 3's ports
    /// (Windows; elsewhere there is nothing to find).
    pub fn system() -> Discovery {
        let packages = if cfg!(windows) {
            std::env::var_os("LOCALAPPDATA").filter(|d| !d.is_empty()).map(|d| PathBuf::from(d).join("Packages"))
        } else {
            None
        };
        Discovery { packages, fallback: FALLBACK_PORTS.collect() }
    }

    /// Wave Link's package folders: the release's first, then any other
    /// `Elgato.WaveLink*`, each once (names compared as Windows does, ignoring case).
    pub fn package_dirs(&self) -> Vec<PathBuf> {
        let Some(root) = &self.packages else {
            return Vec::new();
        };
        let mut dirs = Vec::new();
        let release = root.join(PACKAGE);
        if release.is_dir() {
            dirs.push(release);
        }
        let mut others: Vec<PathBuf> = std::fs::read_dir(root)
            .map(|entries| {
                entries
                    .flatten()
                    .filter(|e| e.file_name().to_string_lossy().to_lowercase().starts_with(PACKAGE_PREFIX))
                    .map(|e| e.path())
                    .filter(|p| p.is_dir())
                    .collect()
            })
            .unwrap_or_default();
        others.sort();
        for dir in others {
            if !dirs.iter().any(|d| same_name(d, &dir)) {
                dirs.push(dir);
            }
        }
        dirs
    }

    /// Whether Wave Link 3 is installed for this user (its package folder exists).
    pub fn installed(&self) -> bool {
        !self.package_dirs().is_empty()
    }

    /// Whether Wave Link 3 is on this PC for this user: one of its package folders
    /// holds the port file it writes at each launch, so it has run here. Only
    /// whether the file exists: nothing is read from it and nothing connects (the
    /// Modules page points the Wave Link module out with it).
    pub fn present(&self) -> bool {
        self.package_dirs().iter().any(|dir| port_file(dir).is_file())
    }

    /// The ports to try, in order: the port files' (read now), then the fallback
    /// range, each once. None when Wave Link isn't installed.
    pub fn candidates(&self) -> Vec<u16> {
        let dirs = self.package_dirs();
        if dirs.is_empty() {
            return Vec::new();
        }
        let mut ports = Vec::new();
        for dir in &dirs {
            if let Some(port) = read_port(&port_file(dir))
                && !ports.contains(&port)
            {
                ports.push(port);
            }
        }
        for &port in &self.fallback {
            if !ports.contains(&port) {
                ports.push(port);
            }
        }
        ports
    }
}

/// Where a Wave Link package folder has its port file.
fn port_file(dir: &Path) -> PathBuf {
    PORT_FILE.iter().fold(dir.to_path_buf(), |p, part| p.join(part))
}

/// Whether two folders have the same name, ignoring case.
fn same_name(a: &Path, b: &Path) -> bool {
    a.file_name().map(|n| n.to_string_lossy().to_lowercase()) == b.file_name().map(|n| n.to_string_lossy().to_lowercase())
}

/// The port in a `ws-info.json`: `{"port": N}` with N a whole number from 1 to
/// 65535 (not `true`, not text). `None` for a missing, unreadable or malformed file.
pub fn read_port(path: &Path) -> Option<u16> {
    let text = std::fs::read_to_string(path).ok()?;
    let value: serde_json::Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()?;
    let port = value.get("port")?.as_u64()?;
    u16::try_from(port).ok().filter(|&p| p != 0)
}
