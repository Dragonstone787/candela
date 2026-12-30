//! Programs' own icons for the Audio page's Mixer: `"icon"` of each program in
//! `GET /api/audio/apps`, served by `GET /api/audio/apps/{exe}/icon` (this PC
//! only).
//!
//! A program's icon belongs to its maker, so Candela never bundles or downloads
//! one: it is read, while Candela runs, from the program's file on the user's own
//! PC. On Windows the file is the one a process of the program's sound session
//! runs (by the process id the session list holds, never a path a client sends),
//! and the Windows shell reads its icon as Explorer shows it
//! (`program_icons.rs`, which the games' icons use too). Elsewhere, and in the
//! demo, no program has one, and the website shows its initials.
//!
//! Icons are kept by program file: a found one for an hour, "none" for two
//! minutes (a program may be updated meanwhile), at most [`MAX_KEPT`] of them.

use super::MAX_PROGRAMS;
use crate::state::lock;
use candela_audio::apps::AppSound;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The icon's size in pixels, when Windows makes it from a program.
#[cfg(windows)]
const ICON_SIZE: u32 = 64;
/// The largest icon served (a 64-pixel PNG is a few kB).
pub const MAX_ICON: usize = 256 * 1024;
/// How long a found icon is kept before it is read again.
const KEEP_FOUND: Duration = Duration::from_secs(3600);
/// How long "no icon" is believed.
const KEEP_MISSING: Duration = Duration::from_secs(120);
/// The most programs whose icon (or its absence) is kept.
pub const MAX_KEPT: usize = MAX_PROGRAMS;

/// A program's icon: a PNG and the key its address carries (from its bytes, so a
/// new icon gets a new address).
#[derive(Clone, Debug)]
pub struct Icon {
    pub png: Arc<Vec<u8>>,
    pub key: String,
}

impl Icon {
    /// An icon from PNG bytes; `None` for anything else, or too large.
    pub fn new(png: Vec<u8>) -> Option<Icon> {
        use sha2::{Digest, Sha256};
        if png.len() > MAX_ICON || !png.starts_with(b"\x89PNG\r\n\x1a\n") {
            return None;
        }
        let key = Sha256::digest(&png).iter().take(8).map(|b| format!("{b:02x}")).collect();
        Some(Icon { png: Arc::new(png), key })
    }
}

/// What was found of one program, and when.
struct Look {
    at: Instant,
    icon: Option<Icon>,
}

/// The icons found, by program file.
#[derive(Default)]
pub struct Icons {
    kept: Mutex<HashMap<String, Look>>,
}

impl Icons {
    /// The icon of running program `app`: the one kept while fresh, else read
    /// again from its file when `read` (Windows' own programs; not the demo's).
    /// Blocking.
    pub fn of(&self, app: &AppSound, read: bool) -> Option<Icon> {
        if let Some(l) = lock(&self.kept).get(&app.exe)
            && (!read || l.at.elapsed() < if l.icon.is_some() { KEEP_FOUND } else { KEEP_MISSING })
        {
            return l.icon.clone();
        }
        if !read {
            return None;
        }
        let icon = read_icon(app).and_then(Icon::new);
        self.keep(&app.exe, icon.clone());
        icon
    }

    /// The icon kept of program `exe`, without reading anything (a program that
    /// isn't running now).
    pub fn kept(&self, exe: &str) -> Option<Icon> {
        lock(&self.kept).get(exe).and_then(|l| l.icon.clone())
    }

    /// Keeps what was found of `exe`, making room first.
    fn keep(&self, exe: &str, icon: Option<Icon>) {
        let mut kept = lock(&self.kept);
        if kept.len() >= MAX_KEPT && !kept.contains_key(exe) {
            kept.retain(|_, l| l.icon.is_some() && l.at.elapsed() < KEEP_FOUND);
            if kept.len() >= MAX_KEPT {
                kept.clear();
            }
        }
        kept.insert(exe.to_string(), Look { at: Instant::now(), icon });
    }

    /// Keeps `png` as `exe`'s icon, as if read from its file (tests: no program
    /// has one off Windows).
    #[cfg(test)]
    pub fn put(&self, exe: &str, png: Vec<u8>) {
        self.keep(exe, Icon::new(png));
    }
}

/// Reads the icon of `app`'s program from the file one of its processes runs.
#[cfg(windows)]
fn read_icon(app: &AppSound) -> Option<Vec<u8>> {
    for pid in &app.handles {
        let Some(path) = crate::program_icons::process_file(*pid) else { continue };
        // The id may be another program's by now (a process ended, its id reused).
        if !path.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.eq_ignore_ascii_case(&app.exe)) {
            continue;
        }
        match crate::program_icons::icon_png(&path, ICON_SIZE) {
            Ok(png) => return Some(png),
            Err(e) => tracing::debug!("no icon from {}: {e}", path.display()),
        }
    }
    None
}

/// Programs have no icon of their own here.
#[cfg(not(windows))]
fn read_icon(_app: &AppSound) -> Option<Vec<u8>> {
    None
}

/// `exe` as one part of an address: everything but letters, digits and `-._~`
/// percent-encoded.
pub fn path_part(exe: &str) -> String {
    exe.bytes()
        .map(|b| if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { char::from(b).to_string() } else { format!("%{b:02X}") })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(exe: &str) -> AppSound {
        AppSound { exe: exe.into(), name: exe.into(), playing: true, volume: 1.0, muted: false, plays_on: vec![], chosen: None, handles: vec![42] }
    }

    #[test]
    fn only_small_pngs_are_icons() {
        assert!(Icon::new(b"\x89PNG\r\n\x1a\nrest".to_vec()).is_some());
        assert!(Icon::new(b"<svg onload=alert(1)>".to_vec()).is_none());
        let mut big = b"\x89PNG\r\n\x1a\n".to_vec();
        big.resize(MAX_ICON + 1, 0);
        assert!(Icon::new(big).is_none());
        let a = Icon::new(b"\x89PNG\r\n\x1a\na".to_vec()).unwrap();
        let b = Icon::new(b"\x89PNG\r\n\x1a\nb".to_vec()).unwrap();
        assert_ne!(a.key, b.key, "a new icon, a new address");
        assert_eq!(a.key.len(), 16);
    }

    #[test]
    fn kept_by_program_and_never_more_than_the_most() {
        let icons = Icons::default();
        assert!(icons.of(&app("spotify.exe"), false).is_none(), "nothing read without reading");
        icons.put("spotify.exe", b"\x89PNG\r\n\x1a\nx".to_vec());
        assert!(icons.of(&app("spotify.exe"), false).is_some());
        assert!(icons.kept("spotify.exe").is_some());
        assert!(icons.kept("firefox.exe").is_none());
        for i in 0..MAX_KEPT + 10 {
            icons.put(&format!("p{i}.exe"), b"\x89PNG\r\n\x1a\nx".to_vec());
        }
        assert!(lock(&icons.kept).len() <= MAX_KEPT);
    }

    #[test]
    fn program_files_as_address_parts() {
        assert_eq!(path_part("spotify.exe"), "spotify.exe");
        assert_eq!(path_part("war thunder?#%.exe"), "war%20thunder%3F%23%25.exe");
        assert_eq!(path_part("é.exe"), "%C3%A9.exe");
    }
}
