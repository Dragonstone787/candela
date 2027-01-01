//! Candela's game libraries in Windows' system folders: what is there, and putting
//! them there or taking them away (administrator rights needed, which Candela has in
//! admin mode, see `winctl`). Files without the library's own marker
//! ([`Library::marker`]: Razer's own, or Alienware's) are never touched.
//!
//! Games look for Logitech's library through the registry, so installing Candela's
//! also registers it there, and removing it puts back what was there before
//! ([`logitech_registry`]).
//!
//! Candela's folder is writable by every program of the user, so the service
//! never trusts the library file in it: it only copies a file whose SHA-256 is the
//! one recorded in this program when it was built ([`pinned`]). A file swapped in
//! there is refused, and so the system folders only ever get the library this
//! `candela.exe` was built with.

use super::logitech_registry::{self, Entry, Registry, View};
use super::wire::Library;
use candela_core::LightingSdk;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

/// A library file.
#[derive(Clone, Copy, Debug)]
pub struct Shipped {
    pub library: Library,
    /// The shipped file, next to `candela.exe`.
    pub file: &'static str,
    /// Its name in the system folder. Games load Razer's and Alienware's by it;
    /// Logitech's by the path in the registry.
    pub name: &'static str,
    pub bits: Bits,
}

pub const FILES: [Shipped; 6] = {
    const fn f(library: Library, file: &'static str, name: &'static str, bits: Bits) -> Shipped {
        Shipped { library, file, name, bits }
    }
    [
        f(Library::Razer, "candela-chroma64.dll", "RzChromaSDK64.dll", Bits::X64),
        f(Library::Razer, "candela-chroma32.dll", "RzChromaSDK.dll", Bits::X86),
        f(Library::Logitech, "candela-logiled64.dll", logitech_registry::LIBRARY, Bits::X64),
        f(Library::Logitech, "candela-logiled32.dll", logitech_registry::LIBRARY, Bits::X86),
        f(Library::LightFx, "candela-lightfx64.dll", "LightFX.dll", Bits::X64),
        f(Library::LightFx, "candela-lightfx32.dll", "LightFX.dll", Bits::X86),
    ]
};

/// The files of `sdk`'s library; none for an SDK whose games load none of Candela's.
fn files(sdk: LightingSdk) -> impl Iterator<Item = &'static Shipped> {
    FILES.iter().filter(move |f| candela_games::chroma::source_of(f.library) == sdk)
}

/// How texts call a library, and whose file may be there instead.
fn names(library: Library) -> (&'static str, &'static str) {
    match library {
        Library::Razer => ("Chroma library", "Razer Synapse's"),
        Library::Logitech => ("Logitech library", "Logitech's"),
        Library::LightFx => ("LightFX library", "Alienware's"),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Bits {
    X64,
    X86,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FileState {
    /// Not there.
    Missing,
    /// Candela's, the same as the one shipped.
    Installed,
    /// Candela's, from another version.
    Outdated,
    /// Another program's (Razer's, Alienware's): left alone.
    Foreign,
    /// There, but it can't be read.
    Unreadable,
}

/// The library file next to `candela.exe`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// There, and exactly the file this version was built with.
    Ok,
    /// This build has no library (a development build, or not Windows).
    NotBuilt,
    /// Not in Candela's folder.
    Missing,
    /// There, but not the file this version was built with: refused.
    Changed,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct LibraryFile {
    /// Its name in the system folder (`RzChromaSDK64.dll`).
    pub name: &'static str,
    pub bits: Bits,
    /// Where it goes, on Windows.
    pub path: Option<String>,
    pub state: FileState,
    /// This version of Candela ships the file, checked (`source` is `ok`).
    pub shipped: bool,
    pub source: Source,
}

/// The SHA-256 (hex) of the library this build ships under `file`, recorded
/// when it was built: `scripts/build-windows.sh` builds the libraries first and
/// passes their hashes to the service's build.
fn pinned(file: &str) -> Option<&'static str> {
    match file {
        "candela-chroma64.dll" => option_env!("CANDELA_CHROMA64_SHA256"),
        "candela-chroma32.dll" => option_env!("CANDELA_CHROMA32_SHA256"),
        "candela-logiled64.dll" => option_env!("CANDELA_LOGILED64_SHA256"),
        "candela-logiled32.dll" => option_env!("CANDELA_LOGILED32_SHA256"),
        "candela-lightfx64.dll" => option_env!("CANDELA_LIGHTFX64_SHA256"),
        "candela-lightfx32.dll" => option_env!("CANDELA_LIGHTFX32_SHA256"),
        _ => None,
    }
    .map(str::trim)
    .filter(|h| h.len() == 64)
}

/// Whether `bytes` are Candela's `library` with the SHA-256 `pinned` (hex).
pub fn verified(library: Library, bytes: &[u8], pinned: &str) -> bool {
    let hash: String = Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect();
    hash.eq_ignore_ascii_case(pinned) && bytes.starts_with(b"MZ") && contains(bytes, library.marker())
}

/// The checked library file next to the running program: its bytes when it is
/// exactly the one this build was made with.
fn shipped(f: &Shipped) -> (Source, Option<Vec<u8>>) {
    let Some(pinned) = pinned(f.file) else {
        return (Source::NotBuilt, None);
    };
    let Some(path) = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join(f.file))) else {
        return (Source::Missing, None);
    };
    match std::fs::read(&path) {
        Ok(bytes) if verified(f.library, &bytes, pinned) => (Source::Ok, Some(bytes)),
        Ok(_) => (Source::Changed, None),
        Err(_) => (Source::Missing, None),
    }
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

/// What `installed` (the file at the system path, if any) is, compared with the
/// shipped bytes of `library`.
pub fn classify(library: Library, installed: Option<&[u8]>, shipped: Option<&[u8]>) -> FileState {
    match installed {
        None => FileState::Missing,
        Some(bytes) if !contains(bytes, library.marker()) => FileState::Foreign,
        Some(bytes) if shipped.is_some_and(|s| s == bytes) => FileState::Installed,
        Some(_) => FileState::Outdated,
    }
}

/// The system folder for `bits`: `System32` for 64-bit programs, `SysWOW64`
/// for 32-bit ones.
#[cfg(windows)]
fn system_dir(bits: Bits) -> Option<PathBuf> {
    use windows::Win32::System::SystemInformation::{GetSystemDirectoryW, GetSystemWow64DirectoryW};
    let mut buf = [0u16; 512];
    // SAFETY: the buffer outlives the calls, which write at most its length.
    let n = unsafe {
        match bits {
            Bits::X64 => GetSystemDirectoryW(Some(&mut buf)),
            Bits::X86 => GetSystemWow64DirectoryW(Some(&mut buf)),
        }
    } as usize;
    (n > 0 && n < buf.len()).then(|| PathBuf::from(String::from_utf16_lossy(&buf[..n])))
}

#[cfg(not(windows))]
fn system_dir(_bits: Bits) -> Option<PathBuf> {
    None
}

fn target(name: &str, bits: Bits) -> Option<PathBuf> {
    system_dir(bits).map(|d| d.join(name))
}

fn read_installed(path: &Path) -> Result<Option<Vec<u8>>, ()> {
    match std::fs::read(path) {
        Ok(b) => Ok(Some(b)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(_) => Err(()),
    }
}

/// The state of every file of `sdk`'s library.
pub fn status(sdk: LightingSdk) -> Vec<LibraryFile> {
    files(sdk)
        .map(|f| {
            let (source, shipped) = shipped(f);
            let path = target(f.name, f.bits);
            let state = match path.as_deref().map(read_installed) {
                None => FileState::Missing,
                Some(Err(())) => FileState::Unreadable,
                Some(Ok(installed)) => classify(f.library, installed.as_deref(), shipped.as_deref()),
            };
            LibraryFile {
                name: f.name,
                bits: f.bits,
                path: path.map(|p| p.display().to_string()),
                state,
                shipped: shipped.is_some(),
                source,
            }
        })
        .collect()
}

/// Puts the shipped library of `sdk` into the system folders (replacing older copies
/// of Candela's), and Logitech's into the registry. Returns what happened, one line
/// per file.
pub fn install(sdk: LightingSdk) -> Result<Vec<String>, String> {
    check_rights(sdk)?;
    let mut notes = Vec::new();
    // Candela's copies that are in place now.
    let mut there = Vec::new();
    for f in files(sdk) {
        let (name, bits, (library, owner)) = (f.name, f.bits, names(f.library));
        let file = f.file;
        let bytes = match shipped(f) {
            (_, Some(bytes)) => bytes,
            (Source::Changed, None) => {
                tracing::warn!("{library}: {file} in Candela's folder isn't the one this version was built with; not installed");
                notes.push(format!(
                    "{name}: {file} in Candela's folder isn't the file this version of Candela was built with, so it \
                     wasn't installed; install Candela again"
                ));
                continue;
            }
            _ => {
                notes.push(format!("{name}: this version of Candela doesn't include {file}"));
                continue;
            }
        };
        let Some(path) = target(name, bits) else {
            notes.push(format!("{name}: Windows has no folder for {} programs here", bits_name(bits)));
            continue;
        };
        let installed = read_installed(&path).map_err(|()| format!("cannot read {}", path.display()))?;
        match classify(f.library, installed.as_deref(), Some(&bytes)) {
            FileState::Foreign => {
                notes.push(format!(
                    "{}: another program's file is there ({owner}?); left alone",
                    path.display()
                ));
            }
            FileState::Installed => {
                notes.push(format!("{}: already installed", path.display()));
                there.push((bits, path));
            }
            // Whole or not at all: a game never loads half a library.
            state => match write_over_held(&path, &bytes) {
                Ok(aside) => {
                    notes.push(match aside {
                        None => format!("{}: installed", path.display()),
                        Some(_) => format!(
                            "{}: installed; a running game keeps the one before until it ends",
                            path.display()
                        ),
                    });
                    tracing::info!("{library} installed: {}", path.display());
                    there.push((bits, path));
                }
                Err(e) => {
                    notes.push(format!(
                        "{}: cannot write it ({e}); a game that uses it may be running",
                        path.display()
                    ));
                    if state == FileState::Outdated {
                        there.push((bits, path));
                    }
                }
            },
        }
    }
    let mut any = !there.is_empty();
    if sdk == LightingSdk::Logitech {
        any = false;
        with_registry(|reg| {
            for (bits, path) in &there {
                let (ok, note) = register(reg, *bits, &path.display().to_string());
                any |= ok;
                notes.push(note);
            }
        });
    }
    if any { Ok(notes) } else { Err(notes.join("; ")) }
}

/// Registers the copy at `path` for games of `bits`: whether games find it now, and a
/// line about it.
fn register(reg: &mut impl Registry, bits: Bits, path: &str) -> (bool, String) {
    let (view, programs) = (view(bits), bits_name(bits));
    match logitech_registry::register(reg, view, path) {
        Ok(()) => {
            tracing::info!("Logitech library registered for {programs} games: {path}");
            let before = logitech_registry::before(reg, view).map_or_else(String::new, |p| {
                format!(
                    "; Logitech's software was registered ({p}) and gets no lighting from games while Candela's library \
                     is installed; removing it puts that back"
                )
            });
            (true, format!("{programs} games find Candela's library now{before}"))
        }
        Err(e) => {
            tracing::warn!("Logitech library not registered for {programs} games: {e}");
            (false, format!("{programs} games can't find Candela's library: {e}"))
        }
    }
}

/// Takes Candela's entries for Logitech's library out of the registry and puts back
/// what was there.
fn unregister(reg: &mut impl Registry) -> Result<bool, String> {
    let ops = logitech_registry::removal(reg)?;
    for op in &ops {
        tracing::info!("registry, as reg.exe would: {}", op.reg_exe());
        op.apply(reg)?;
    }
    Ok(!ops.is_empty())
}

/// Takes `sdk`'s library of Candela's out of the system folders, and its registry
/// entries first. A copy a running game holds is removed when Windows next starts.
pub fn remove(sdk: LightingSdk) -> Result<Vec<String>, String> {
    check_rights(sdk)?;
    let mut notes = Vec::new();
    if sdk == LightingSdk::Logitech {
        let mut result = Ok(false);
        with_registry(|reg| result = unregister(reg));
        // The files stay then, as games may still be sent to them; it can be tried
        // again.
        if result.map_err(|e| format!("cannot take Candela's library out of the registry: {e}"))? {
            tracing::info!("Logitech library no longer registered");
            notes.push("games no longer find Candela's library in the registry; what was there before is back".into());
        }
    }
    for f in files(sdk) {
        let Some(path) = target(f.name, f.bits) else {
            continue;
        };
        let Ok(Some(installed)) = read_installed(&path) else {
            continue;
        };
        if !contains(&installed, f.library.marker()) {
            notes.push(format!("{}: not Candela's; left alone", path.display()));
            continue;
        }
        match std::fs::remove_file(&path) {
            Ok(()) => {
                notes.push(format!("{}: removed", path.display()));
                tracing::info!("{} removed: {}", names(f.library).0, path.display());
            }
            // A game holds it: renamed, so its name is free at once (games that start
            // don't find it, and Install puts a new one there), and the renamed file is
            // deleted when Windows restarts.
            Err(e) => notes.push(match set_aside(&path) {
                Ok(_) => format!("{}: removed; a running game keeps its copy until it ends", path.display()),
                Err(_) => match remove_at_restart(&path) {
                    Ok(()) => format!("{}: in use; removed when Windows restarts", path.display()),
                    Err(e2) => format!("{}: cannot remove it ({e}; {e2})", path.display()),
                },
            }),
        }
    }
    Ok(notes)
}

/// Replaces outdated copies of Candela's libraries (after an update), when the
/// service has the rights to. Quiet otherwise.
pub fn refresh() {
    if crate::winctl::is_admin() != Some(true) {
        return;
    }
    for f in &FILES {
        let (library, file) = (names(f.library).0, f.file);
        let (source, bytes) = shipped(f);
        if source == Source::Changed {
            tracing::warn!("{library}: {file} in Candela's folder isn't the one this version was built with; not copied");
        }
        let (Some(bytes), Some(path)) = (bytes, target(f.name, f.bits)) else {
            continue;
        };
        if let Ok(installed) = read_installed(&path)
            && classify(f.library, installed.as_deref(), Some(&bytes)) == FileState::Outdated
        {
            match write_over_held(&path, &bytes) {
                Ok(_) => tracing::info!("{library} updated: {}", path.display()),
                Err(e) => tracing::info!("{library} {} not updated yet: {e}", path.display()),
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RegistryState {
    /// Nothing is registered: games find no Logitech library.
    Missing,
    /// Candela's library.
    Ours,
    /// Another program's (Logitech's own software).
    Foreign,
    Unreadable,
}

/// Which library games find as Logitech's.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct RegistryEntry {
    /// The games it is for.
    pub bits: Bits,
    pub state: RegistryState,
    /// The library's path.
    pub path: Option<String>,
    /// While Candela's is there: the path from before, which removing it puts back.
    pub before: Option<String>,
}

/// Logitech's registry entries, for 64-bit and 32-bit games.
pub fn registry() -> Vec<RegistryEntry> {
    let mut out = Vec::new();
    with_registry(|reg| out = registry_in(reg));
    out
}

fn registry_in(reg: &impl Registry) -> Vec<RegistryEntry> {
    [Bits::X64, Bits::X86]
        .map(|bits| {
            let (state, path) = match logitech_registry::entry(reg, view(bits)) {
                Entry::Missing => (RegistryState::Missing, None),
                Entry::Ours(p) => (RegistryState::Ours, Some(p)),
                Entry::Foreign(p) => (RegistryState::Foreign, p),
                Entry::Unreadable => (RegistryState::Unreadable, None),
            };
            let before = logitech_registry::before(reg, view(bits)).filter(|_| state == RegistryState::Ours);
            RegistryEntry { bits, state, path, before }
        })
        .into()
}

fn view(bits: Bits) -> View {
    match bits {
        Bits::X64 => View::X64,
        Bits::X86 => View::X86,
    }
}

/// Runs `f` with Windows' registry.
#[cfg(windows)]
fn with_registry(f: impl FnOnce(&mut logitech_registry::win::LocalMachine)) {
    f(&mut logitech_registry::win::LocalMachine);
}

/// Elsewhere there is none: an empty one that can't be written.
#[cfg(not(windows))]
fn with_registry(f: impl FnOnce(&mut NoRegistry)) {
    f(&mut NoRegistry);
}

#[cfg(not(windows))]
struct NoRegistry;

#[cfg(not(windows))]
impl Registry for NoRegistry {
    fn read(&self, _key: &str, _name: &str) -> Result<Option<logitech_registry::Value>, String> {
        Ok(None)
    }
    fn contents(&self, _key: &str) -> Result<Option<(u32, u32)>, String> {
        Ok(None)
    }
    fn write(&mut self, _key: &str, _name: &str, _value: &logitech_registry::Value) -> Result<(), String> {
        Err("not on Windows".into())
    }
    fn delete_value(&mut self, _key: &str, _name: &str) -> Result<(), String> {
        Ok(())
    }
    fn delete_key(&mut self, _key: &str) -> Result<(), String> {
        Ok(())
    }
}

fn bits_name(bits: Bits) -> &'static str {
    match bits {
        Bits::X64 => "64-bit",
        Bits::X86 => "32-bit",
    }
}

fn check_rights(sdk: LightingSdk) -> Result<(), String> {
    if files(sdk).next().is_none() {
        return Err("Candela has no library for these games: they need none".into());
    }
    match crate::winctl::is_admin() {
        None => Err("Candela's game libraries are for Windows games".into()),
        Some(false) => Err(
            "installing into Windows' system folders needs administrator rights: use Run with administrator rights (Settings → General, or the Devices page) first"
                .into(),
        ),
        Some(true) => Ok(()),
    }
}

/// Writes `bytes` to `path`, whole or not at all. When a running game holds the
/// file there, it is set aside first ([`set_aside`]): the path of the copy set
/// aside, if one was.
fn write_over_held(path: &Path, bytes: &[u8]) -> Result<Option<PathBuf>, String> {
    match candela_games::files::write(path, bytes) {
        Ok(()) => Ok(None),
        Err(e) if path.exists() => {
            let aside = set_aside(path).map_err(|_| e.to_string())?;
            if let Err(e) = candela_games::files::write(path, bytes) {
                // Not a game's hold then: the library goes back to its name.
                let _ = std::fs::rename(&aside, path);
                return Err(e.to_string());
            }
            Ok(Some(aside))
        }
        Err(e) => Err(e.to_string()),
    }
}

/// Renames the library at `path`, which Windows allows while a game has it loaded,
/// to `<name>.candela-old` (or `-2`, `-3`… while an older one is still held) and
/// has the renamed file deleted when Windows next starts. Its name is free at once.
fn set_aside(path: &Path) -> std::io::Result<PathBuf> {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    for n in 1..=16 {
        let aside = path.with_file_name(if n == 1 { format!("{name}.candela-old") } else { format!("{name}.candela-old-{n}") });
        // One set aside before that no game holds any more goes now.
        if aside.exists() && std::fs::remove_file(&aside).is_err() {
            continue;
        }
        std::fs::rename(path, &aside)?;
        if let Err(e) = remove_at_restart(&aside) {
            tracing::info!("{} is left until it is deleted by hand: {e}", aside.display());
        }
        return Ok(aside);
    }
    Err(std::io::Error::other("too many copies set aside already"))
}

#[cfg(windows)]
fn remove_at_restart(path: &Path) -> Result<(), String> {
    use windows::Win32::Storage::FileSystem::{MOVEFILE_DELAY_UNTIL_REBOOT, MoveFileExW};
    use windows::core::HSTRING;
    // SAFETY: a plain file operation on a path we pass as a string.
    unsafe { MoveFileExW(&HSTRING::from(path.as_os_str()), None, MOVEFILE_DELAY_UNTIL_REBOOT) }
        .map_err(|e| e.message())
}

#[cfg(not(windows))]
fn remove_at_restart(_path: &Path) -> Result<(), String> {
    Err("not on Windows".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chroma::wire;

    #[test]
    fn a_held_library_is_set_aside_and_its_name_free_at_once() {
        let dir = std::env::temp_dir().join(format!("candela-chroma-aside-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("RzChromaSDK64.dll");
        std::fs::write(&path, b"old").unwrap();
        let aside = set_aside(&path).unwrap();
        assert_eq!(aside, dir.join("RzChromaSDK64.dll.candela-old"));
        assert!(!path.exists(), "the name is free: Install puts a new one there");
        assert_eq!(std::fs::read(&aside).unwrap(), b"old");
        // Again: the one set aside before goes when nothing holds it.
        std::fs::write(&path, b"newer").unwrap();
        assert_eq!(set_aside(&path).unwrap(), aside);
        assert_eq!(std::fs::read(&aside).unwrap(), b"newer");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn library_files_are_told_apart() {
        let mut ours = b"MZ....".to_vec();
        ours.extend_from_slice(wire::MARKER);
        let mut older = ours.clone();
        older.push(1);
        assert_eq!(classify(Library::Razer, None, Some(&ours)), FileState::Missing);
        assert_eq!(classify(Library::Razer, Some(&ours), Some(&ours)), FileState::Installed);
        assert_eq!(classify(Library::Razer, Some(&older), Some(&ours)), FileState::Outdated);
        assert_eq!(classify(Library::Razer, Some(&older), None), FileState::Outdated);
        assert_eq!(classify(Library::Razer, Some(b"MZ razer"), Some(&ours)), FileState::Foreign);
        // Each library has a marker of its own.
        assert_eq!(classify(Library::LightFx, Some(&ours), None), FileState::Foreign);
    }

    #[test]
    fn only_the_built_library_is_trusted() {
        let mut ours = b"MZ....".to_vec();
        ours.extend_from_slice(wire::MARKER);
        let hash: String = {
            use sha2::{Digest, Sha256};
            Sha256::digest(&ours).iter().map(|b| format!("{b:02x}")).collect()
        };
        assert!(verified(Library::Razer, &ours, &hash));
        assert!(verified(Library::Razer, &ours, &hash.to_uppercase()));
        // A swapped file with the marker text is refused.
        let mut swapped = ours.clone();
        swapped.push(0x90);
        assert!(!verified(Library::Razer, &swapped, &hash));
        // So is a file without the marker, even with a matching hash.
        let plain = b"MZ plain".to_vec();
        let plain_hash: String = {
            use sha2::{Digest, Sha256};
            Sha256::digest(&plain).iter().map(|b| format!("{b:02x}")).collect()
        };
        assert!(!verified(Library::Razer, &plain, &plain_hash));
        assert!(!verified(Library::Razer, &ours, ""));
        assert!(!verified(Library::Logitech, &ours, &hash), "another library's file");
    }

    #[test]
    fn libraries_need_windows_and_rights() {
        assert!(install(LightingSdk::Corsair).unwrap_err().contains("no library"));
        assert_eq!(status(LightingSdk::Corsair), []);
        if cfg!(not(windows)) {
            for sdk in [LightingSdk::Razer, LightingSdk::Logitech, LightingSdk::LightFx] {
                assert!(install(sdk).unwrap_err().contains("Windows"));
                assert!(remove(sdk).unwrap_err().contains("Windows"));
                let files = status(sdk);
                assert_eq!(files.len(), 2);
                assert!(files.iter().all(|f| f.state == FileState::Missing && f.path.is_none()));
                if option_env!("CANDELA_CHROMA64_SHA256").is_none() {
                    assert!(files.iter().all(|f| f.source == Source::NotBuilt && !f.shipped));
                }
            }
            let entries = registry();
            assert_eq!(entries.len(), 2);
            assert!(entries.iter().all(|e| e.state == RegistryState::Missing && e.path.is_none()));
        }
    }

    /// Installing over Logitech's own software and removing again, against a
    /// registry in memory.
    #[test]
    fn registering_tells_about_logitechs_software_and_is_undone() {
        use logitech_registry::tests::{Fake, GHUB, plain};
        const COPY: &str = r"C:\Windows\System32\CandelaLogitechLed.dll";
        let mut reg: Fake = plain();
        let start = {
            reg.set_text(View::X64.entry(), GHUB);
            reg.clone()
        };
        let (ok, note) = register(&mut reg, Bits::X64, COPY);
        assert!(ok && note.contains(GHUB), "{note}");
        let (ok, note) = register(&mut reg, Bits::X86, COPY);
        assert!(ok && !note.contains("Logitech's software"), "{note}");
        let json = serde_json::to_value(registry_in(&reg)).unwrap();
        assert_eq!(
            json,
            serde_json::json!([
                { "bits": "x64", "state": "ours", "path": COPY, "before": GHUB },
                { "bits": "x86", "state": "ours", "path": COPY, "before": null },
            ])
        );
        assert_eq!(unregister(&mut reg), Ok(true));
        assert_eq!(reg, start);
        assert_eq!(unregister(&mut reg), Ok(false));
        assert_eq!(registry_in(&reg)[0].state, RegistryState::Foreign);
    }
}
