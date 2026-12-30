//! Where a game is installed on this PC, found from the user's own files: Steam's
//! library folders and app manifests, and the usual install places of games
//! that don't come from Steam. The games page shows each game's icon from these
//! files (the game's program, or the art Steam keeps of it in its cache), so no
//! game art is ever bundled with Candela or downloaded.
//!
//! Only files on disk are read, never a running game (anti-cheat): no process is
//! opened, nothing is asked of the game.

use std::fs;
use std::path::{Path, PathBuf};

/// How deep under a game's folder its program is looked for.
const MAX_DEPTH: usize = 4;
/// How many folder entries one search reads at most (a game folder can hold tens of
/// thousands of files deep down; programs sit near the top).
const MAX_ENTRIES: usize = 4000;

/// What tells where a game is: the program it runs and its Steam app id.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GameHints {
    /// The program's file name (`cs2.exe`), as adapters name it in `process`.
    pub process: Option<String>,
    /// Its Steam app id, when it is on Steam.
    pub steam_app: Option<u32>,
    /// Folders the game installs to outside Steam (the Gaijin launcher's).
    pub folders: Vec<PathBuf>,
}

/// The files that show a game, from the most to the least fitting.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GameFiles {
    /// The game's program, found in its install folder (its icon is the game's).
    pub exe: Option<PathBuf>,
    /// The icon Steam keeps of the game in its cache (`appcache/librarycache`).
    pub steam_icon: Option<PathBuf>,
    /// The art of the game's library page Steam keeps in its cache, by kind.
    pub steam_art: SteamArt,
}

/// The library art Steam keeps of a game (see [`steam_art`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SteamArt {
    /// The tall cover of the library grid (600×900).
    pub cover: Option<PathBuf>,
    /// The wide picture at the top of the game's library page (1920×620).
    pub hero: Option<PathBuf>,
    /// The game's logo, to lay over the hero (PNG with transparency).
    pub logo: Option<PathBuf>,
}

/// A kind of library art and the file names Steam gives it, the sharper first.
const ART: [(&str, &[&str]); 3] = [
    ("cover", &["library_600x900_2x.jpg", "library_600x900.jpg"]),
    ("hero", &["library_hero.jpg"]),
    ("logo", &["logo.png"]),
];

/// The game's files in the Steam installs under `steam_roots` and in its own
/// folders.
pub fn find(hints: &GameHints, steam_roots: &[PathBuf]) -> GameFiles {
    let mut out = GameFiles::default();
    let libraries: Vec<PathBuf> = steam_roots.iter().flat_map(|r| steam_libraries(r)).collect();
    let mut folders: Vec<PathBuf> = Vec::new();
    if let Some(app) = hints.steam_app {
        folders.extend(libraries.iter().filter_map(|lib| app_folder(lib, app)));
        out.steam_icon = steam_roots.iter().find_map(|r| steam_icon(r, app));
        out.steam_art = steam_roots
            .iter()
            .map(|r| steam_art(r, app))
            .find(|a| *a != SteamArt::default())
            .unwrap_or_default();
    }
    folders.extend(hints.folders.iter().cloned());
    if let Some(name) = hints.process.as_deref().filter(|n| !n.trim().is_empty()) {
        out.exe = folders.iter().find_map(|f| find_file(f, name));
    }
    out
}

/// Where Steam usually is: `C:\Program Files (x86)\Steam` on Windows (the
/// registry's `SteamPath` comes first, added by the caller), `~/.steam/steam` and
/// `~/.local/share/Steam` (also as a Flatpak) elsewhere. Only those that exist.
pub fn steam_roots() -> Vec<PathBuf> {
    let env = |name: &str| std::env::var_os(name).map(PathBuf::from);
    let mut roots: Vec<PathBuf> = Vec::new();
    if cfg!(windows) {
        for var in ["ProgramFiles(x86)", "ProgramFiles"] {
            if let Some(p) = env(var) {
                roots.push(p.join("Steam"));
            }
        }
    } else if let Some(h) = env("HOME") {
        roots.push(h.join(".steam/steam"));
        roots.push(h.join(".local/share/Steam"));
        roots.push(h.join(".var/app/com.valvesoftware.Steam/.local/share/Steam"));
    }
    let mut out: Vec<PathBuf> = Vec::new();
    for r in roots {
        // `~/.steam/steam` is a link to `~/.local/share/Steam`: once is enough.
        let real = fs::canonicalize(&r).unwrap_or_else(|_| r.clone());
        if r.is_dir() && !out.iter().any(|o| fs::canonicalize(o).unwrap_or_else(|_| o.clone()) == real) {
            out.push(r);
        }
    }
    out
}

/// A Steam install's library folders: itself, and those its
/// `steamapps/libraryfolders.vdf` lists.
pub fn steam_libraries(root: &Path) -> Vec<PathBuf> {
    let mut out = vec![root.to_path_buf()];
    if let Ok(text) = fs::read_to_string(root.join("steamapps").join("libraryfolders.vdf")) {
        for lib in vdf_paths(&text) {
            if !out.contains(&lib) {
                out.push(lib);
            }
        }
    }
    out
}

/// The `"path"` values of `libraryfolders.vdf` (`"path"  "D:\\SteamLibrary"`).
pub(crate) fn vdf_paths(vdf: &str) -> Vec<PathBuf> {
    vdf.lines()
        .filter_map(|line| vdf_value(line, "path"))
        .map(PathBuf::from)
        .collect()
}

/// The value of `"key"  "value"` on one line of a Valve key-value file, with its
/// escapes (`\\`, `\"`) read.
pub(crate) fn vdf_value(line: &str, key: &str) -> Option<String> {
    let rest = line.trim().strip_prefix('"')?;
    let rest = rest.strip_prefix(key)?.strip_prefix('"')?.trim();
    let inner = rest.strip_prefix('"')?.strip_suffix('"')?;
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            out.extend(chars.next());
        } else {
            out.push(c);
        }
    }
    Some(out)
}

/// Where Steam app `app` is installed, in the Steam installs under `steam_roots`.
pub fn steam_app_folder(app: u32, steam_roots: &[PathBuf]) -> Option<PathBuf> {
    steam_roots.iter().flat_map(|r| steam_libraries(r)).find_map(|lib| app_folder(&lib, app))
}

/// The install folder of Steam app `app` in library `lib`, from its manifest
/// (`steamapps/appmanifest_<app>.acf`, `"installdir"`).
pub fn app_folder(lib: &Path, app: u32) -> Option<PathBuf> {
    let apps = lib.join("steamapps");
    let text = fs::read_to_string(apps.join(format!("appmanifest_{app}.acf"))).ok()?;
    let dir = text.lines().find_map(|l| vdf_value(l, "installdir"))?;
    // A folder name, never a way out of the library.
    if dir.is_empty() || dir.contains(['/', '\\']) || dir == ".." {
        return None;
    }
    let folder = apps.join("common").join(dir);
    folder.is_dir().then_some(folder)
}

/// The icon Steam keeps of app `app`: `appcache/librarycache/<app>/<sha1>.jpg` (the
/// layout since 2024), or `<app>_icon.jpg` (the one before).
pub fn steam_icon(root: &Path, app: u32) -> Option<PathBuf> {
    let cache = root.join("appcache").join("librarycache");
    let hashed = fs::read_dir(cache.join(app.to_string()))
        .ok()
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.is_file())
        .find(|p| {
            let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("");
            let ext = p.extension().and_then(|s| s.to_str()).unwrap_or("");
            stem.len() == 40 && stem.bytes().all(|b| b.is_ascii_hexdigit()) && ext.eq_ignore_ascii_case("jpg")
        });
    hashed.or_else(|| Some(cache.join(format!("{app}_icon.jpg"))).filter(|p| p.is_file()))
}

/// The library art Steam keeps of app `app`: in the folder of its own
/// (`appcache/librarycache/<app>/library_600x900.jpg`, since 2024; some art sits one
/// folder further down, in a folder named by its hash), else the flat names of the
/// layout before (`<app>_library_600x900.jpg`). Only the user's own cache is read:
/// Candela never ships or downloads game art.
pub fn steam_art(root: &Path, app: u32) -> SteamArt {
    let cache = root.join("appcache").join("librarycache");
    let own = cache.join(app.to_string());
    // Folders one level down, in name order so the choice is stable.
    let mut nested: Vec<PathBuf> = fs::read_dir(&own)
        .ok()
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| e.path())
        .collect();
    nested.sort();
    let find = |names: &[&str]| {
        names.iter().find_map(|name| {
            std::iter::once(own.join(name))
                .chain(nested.iter().map(|d| d.join(name)))
                .chain(std::iter::once(cache.join(format!("{app}_{name}"))))
                .find(|p| p.is_file())
        })
    };
    let [cover, hero, logo] = ART.map(|(_, names)| find(names));
    SteamArt { cover, hero, logo }
}

/// The kinds of library art, as [`SteamArt::get`] names them.
pub const ART_KINDS: [&str; 3] = ["cover", "hero", "logo"];

impl SteamArt {
    /// The art of `kind` (`"cover"`, `"hero"` or `"logo"`).
    pub fn get(&self, kind: &str) -> Option<&PathBuf> {
        match kind {
            "cover" => self.cover.as_ref(),
            "hero" => self.hero.as_ref(),
            "logo" => self.logo.as_ref(),
            _ => None,
        }
    }
}

/// The first file named `name` (case ignored) in `dir` or below it, looking at the
/// shallowest folders first.
fn find_file(dir: &Path, name: &str) -> Option<PathBuf> {
    let mut level = vec![dir.to_path_buf()];
    let mut read = 0usize;
    for _ in 0..=MAX_DEPTH {
        let mut next = Vec::new();
        for d in &level {
            let Ok(entries) = fs::read_dir(d) else { continue };
            for e in entries.filter_map(Result::ok) {
                read += 1;
                if read > MAX_ENTRIES {
                    return None;
                }
                let Ok(kind) = e.file_type() else { continue };
                if kind.is_file() && e.file_name().to_string_lossy().eq_ignore_ascii_case(name) {
                    return Some(e.path());
                }
                // Links are not followed: they could lead anywhere, or in a circle.
                if kind.is_dir() {
                    next.push(e.path());
                }
            }
        }
        if next.is_empty() {
            break;
        }
        next.sort();
        level = next;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("candela-installed-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    /// A folder as Steam writes it: with its backslashes doubled.
    fn in_steam_s_list(folder: &Path) -> String {
        folder.display().to_string().replace('\\', r"\\")
    }

    #[test]
    fn library_folders_are_read_from_steam_s_list() {
        let vdf = "\"libraryfolders\"\n{\n\t\"0\"\n\t{\n\t\t\"path\"\t\t\"C:\\\\Program Files (x86)\\\\Steam\"\n\t}\n\t\"1\"\n\t{\n\t\t\"path\"\t\t\"D:\\\\Steam \\\"Games\\\"\"\n\t\t\"label\"\t\t\"\"\n\t}\n}";
        assert_eq!(
            vdf_paths(vdf),
            vec![PathBuf::from(r"C:\Program Files (x86)\Steam"), PathBuf::from(r#"D:\Steam "Games""#)]
        );
        assert_eq!(vdf_value("\t\"pathx\"\t\"no\"", "path"), None, "another key");
    }

    #[test]
    fn a_steam_game_is_found_with_its_program_and_icon() {
        let root = temp("steam");
        let lib = temp("library");
        fs::create_dir_all(root.join("steamapps")).unwrap();
        fs::write(
            root.join("steamapps/libraryfolders.vdf"),
            format!("\"libraryfolders\"\n{{\n\"1\" {{ \"path\" \"{}\" }}\n}}\n", in_steam_s_list(&lib)).replace(" { ", "\n{\n").replace(" }", "\n}"),
        )
        .unwrap();
        let apps = lib.join("steamapps");
        fs::create_dir_all(apps.join("common/Counter-Strike Global Offensive/game/bin/win64")).unwrap();
        fs::write(apps.join("appmanifest_730.acf"), "\"AppState\"\n{\n\t\"appid\"\t\t\"730\"\n\t\"installdir\"\t\t\"Counter-Strike Global Offensive\"\n}\n").unwrap();
        let exe = apps.join("common/Counter-Strike Global Offensive/game/bin/win64/CS2.EXE");
        fs::write(&exe, b"MZ").unwrap();
        let cache = root.join("appcache/librarycache/730");
        fs::create_dir_all(&cache).unwrap();
        fs::write(cache.join("header.jpg"), b"x").unwrap();
        let icon = cache.join("d0a5ff9b1c8e3c4e8f7a6b5c4d3e2f1a0b9c8d7e.jpg");
        fs::write(&icon, b"x").unwrap();

        let hints = GameHints { process: Some("cs2.exe".into()), steam_app: Some(730), folders: vec![] };
        let found = find(&hints, std::slice::from_ref(&root));
        assert_eq!(found.exe.as_deref(), Some(exe.as_path()), "case ignored, three folders down");
        assert_eq!(found.steam_icon.as_deref(), Some(icon.as_path()));

        // The cache's older layout.
        fs::remove_dir_all(&cache).unwrap();
        let old = root.join("appcache/librarycache/730_icon.jpg");
        fs::write(&old, b"x").unwrap();
        assert_eq!(find(&hints, std::slice::from_ref(&root)).steam_icon, Some(old));

        // Another app: nothing.
        let other = GameHints { process: Some("cs2.exe".into()), steam_app: Some(440), folders: vec![] };
        assert_eq!(find(&other, std::slice::from_ref(&root)), GameFiles::default());
        let _ = fs::remove_dir_all(&root);
        let _ = fs::remove_dir_all(&lib);
    }

    #[test]
    fn library_art_is_read_from_both_cache_layouts() {
        let root = temp("art");
        let cache = root.join("appcache/librarycache");
        fs::create_dir_all(cache.join("236390/abc123")).unwrap();
        assert_eq!(steam_art(&root, 236_390), SteamArt::default());
        // The layout before 2024: flat names.
        fs::write(cache.join("236390_library_600x900.jpg"), b"x").unwrap();
        fs::write(cache.join("236390_library_hero.jpg"), b"x").unwrap();
        let art = steam_art(&root, 236_390);
        assert_eq!(art.cover, Some(cache.join("236390_library_600x900.jpg")));
        assert_eq!(art.hero, Some(cache.join("236390_library_hero.jpg")));
        assert_eq!(art.logo, None);
        // The folder of its own wins, a sharper cover first, nested folders too.
        fs::write(cache.join("236390/abc123/library_600x900.jpg"), b"x").unwrap();
        assert_eq!(steam_art(&root, 236_390).cover, Some(cache.join("236390/abc123/library_600x900.jpg")));
        fs::write(cache.join("236390/library_600x900.jpg"), b"x").unwrap();
        fs::write(cache.join("236390/logo.png"), b"x").unwrap();
        let art = steam_art(&root, 236_390);
        assert_eq!(art.cover, Some(cache.join("236390/library_600x900.jpg")));
        assert_eq!(art.get("logo"), Some(&cache.join("236390/logo.png")));
        fs::write(cache.join("236390/library_600x900_2x.jpg"), b"x").unwrap();
        assert_eq!(steam_art(&root, 236_390).cover, Some(cache.join("236390/library_600x900_2x.jpg")));
        assert_eq!(art.get("nope"), None);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_manifest_cannot_point_out_of_its_library() {
        let lib = temp("escape");
        fs::create_dir_all(lib.join("steamapps/common")).unwrap();
        fs::write(lib.join("steamapps/appmanifest_1.acf"), "\"installdir\" \"..\"\n").unwrap();
        fs::write(lib.join("steamapps/appmanifest_2.acf"), "\"installdir\" \"../../etc\"\n").unwrap();
        assert_eq!(app_folder(&lib, 1), None);
        assert_eq!(app_folder(&lib, 2), None);
        let _ = fs::remove_dir_all(&lib);
    }

    #[test]
    fn a_game_outside_steam_is_found_in_its_own_folder() {
        let dir = temp("own");
        fs::create_dir_all(dir.join("win64")).unwrap();
        fs::write(dir.join("win64/aces.exe"), b"MZ").unwrap();
        let hints = GameHints { process: Some("aces.exe".into()), steam_app: None, folders: vec![dir.clone()] };
        assert_eq!(find(&hints, &[]).exe, Some(dir.join("win64/aces.exe")));
        assert_eq!(find(&GameHints { process: None, ..hints }, &[]).exe, None, "no program named");
        let _ = fs::remove_dir_all(&dir);
    }
}
