//! Where Candela goes: the default folder, the folder for all users, what a folder
//! picked in the folder dialog means, folders Setup refuses, comparing Windows paths
//! and pointing a Run entry at another folder (as text, so the rules are tested on
//! every platform).

use crate::words::{Said, problems, say};
use std::fs;
use std::path::{Path, PathBuf};

/// The program folder's name.
pub const FOLDER_NAME: &str = "Candela";

/// `%LOCALAPPDATA%\Programs\Candela`: where Windows keeps programs installed for one
/// user, writable without administrator rights (Candela updates itself there).
pub fn default_dir(local_app_data: &Path) -> PathBuf {
    local_app_data.join("Programs").join(FOLDER_NAME)
}

/// `<Program Files>\Candela`: the folder of the installation for all users, which
/// only administrators can change. `program_files` is Windows' known folder, never
/// `%ProgramFiles%`, which a user can set to a folder of their own.
pub fn all_users_dir(program_files: &Path) -> PathBuf {
    program_files.join(FOLDER_NAME)
}

/// Whether `path` is a full Windows path (`C:\…` or `\\server\…`) below a drive's
/// top folder.
pub fn is_full_folder(path: &str) -> bool {
    let n = normalize(path);
    let absolute = n.starts_with(r"\\")
        || (n.len() >= 3 && n.as_bytes()[1] == b':' && n.as_bytes()[2] == b'\\');
    absolute && n.len() > 3
}

/// The DLL files in `dir`. Setup ships none; one next to it is a file Windows could
/// load into Setup, before any of Setup's own code runs, when it starts itself with
/// administrator rights from there (Downloads, say).
pub fn dlls(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("dll"))
        })
        .collect();
    out.sort();
    out
}

/// The DLLs among `dlls` named like one in Windows' system folder (`in_system`
/// says whether System32 has a DLL of that name): the only ones a program could load
/// from its own folder when it imports nothing but DLLs Windows takes from System32,
/// since Windows' own code asks for its DLLs by those names.
pub fn named_like_system(dlls: &[PathBuf], in_system: impl Fn(&str) -> bool) -> Vec<PathBuf> {
    dlls.iter()
        .filter(|p| p.file_name().is_some_and(|n| in_system(&n.to_string_lossy())))
        .cloned()
        .collect()
}

/// Whether `dir` is missing or empty.
fn empty_or_missing(dir: &Path) -> bool {
    match fs::read_dir(dir) {
        Ok(mut entries) => entries.next().is_none(),
        Err(_) => !dir.exists(),
    }
}

/// The folder to install into when the user asked for `picked`, however it arrived
/// (picked in the folder dialog, typed into the box, or `--dir`): the folder itself
/// when it is empty, already holds Candela (see `package::holds_candela`) or is named
/// "Candela"; otherwise a "Candela" folder inside it, so Candela's files don't end
/// up among other files (`D:\Apps` installs to `D:\Apps\Candela`). Files in a
/// folder named "Candela" that isn't Candela's are safe too: Setup never replaces a
/// file where Candela wasn't installed (see `package::install`).
pub fn from_picked(picked: &Path) -> PathBuf {
    let named = picked
        .file_name()
        .is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(FOLDER_NAME));
    if named || crate::package::holds_candela(picked) || empty_or_missing(picked) {
        picked.to_path_buf()
    } else {
        picked.join(FOLDER_NAME)
    }
}

/// A Windows path made comparable: backslashes, no `\\?\` prefix, no trailing
/// backslash (except a drive's `C:\`), lower case (Windows names ignore case).
pub fn normalize(path: &str) -> String {
    let mut p = path.trim().replace('/', "\\");
    if let Some(rest) = p.strip_prefix(r"\\?\UNC\") {
        p = format!(r"\\{rest}");
    } else if let Some(rest) = p.strip_prefix(r"\\?\") {
        p = rest.to_string();
    }
    while p.ends_with('\\') && !(p.len() == 3 && p.as_bytes()[1] == b':') && p.len() > 1 {
        p.pop();
    }
    p.to_lowercase()
}

/// Whether two Windows paths name the same place.
pub fn same(a: &str, b: &str) -> bool {
    normalize(a) == normalize(b)
}

/// Whether Windows path `path` is `folder` or inside it.
pub fn is_inside(path: &str, folder: &str) -> bool {
    let (p, f) = (normalize(path), normalize(folder));
    if f.is_empty() {
        return false;
    }
    p == f || p.starts_with(&format!("{}\\", f.trim_end_matches('\\')))
}

/// `dir\name` for a Windows path.
pub fn join(dir: &str, name: &str) -> String {
    if dir.ends_with('\\') {
        format!("{dir}{name}")
    } else {
        format!("{dir}\\{name}")
    }
}

/// The folder of a Windows file path (`C:\Apps\x.exe` → `C:\Apps`).
pub fn parent(path: &str) -> Option<String> {
    let at = path.trim_end_matches(['\\', '/']).rfind(['\\', '/'])?;
    let mut dir = path[..at].to_string();
    if dir.ends_with(':') {
        dir.push('\\');
    }
    (!dir.is_empty()).then_some(dir)
}

/// The program a command line starts, as in a Run entry: `"C:\A b\x.exe" --autostart`,
/// or unquoted up to the first `.exe`.
pub fn command_program(command: &str) -> Option<String> {
    split_command(command).map(|(program, _)| program.to_string())
}

/// Whether a command line (a Run entry's) starts a program in folder `dir`.
pub fn command_starts_from(command: &str, dir: &str) -> bool {
    command_program(command)
        .as_deref()
        .and_then(parent)
        .is_some_and(|d| same(&d, dir))
}

/// A command line's program (see [`command_program`]) and what follows it.
fn split_command(command: &str) -> Option<(&str, &str)> {
    let c = command.trim();
    if let Some(rest) = c.strip_prefix('"') {
        let (program, args) = rest.split_once('"').unwrap_or((rest, ""));
        return (!program.is_empty()).then_some((program, args));
    }
    let lower = c.to_ascii_lowercase();
    let end = match lower.find(".exe") {
        Some(at) => at + 4,
        None => c.find(char::is_whitespace).unwrap_or(c.len()),
    };
    (end > 0).then(|| c.split_at(end))
}

/// A Run entry's `command` pointed at the same program in `new_dir`, with the same
/// arguments, when it starts a program in `old_dir`; `None` when it starts something
/// else. Moving Candela to another folder keeps the account's way of starting it.
pub fn repoint(command: &str, old_dir: &str, new_dir: &str) -> Option<String> {
    let (program, args) = split_command(command)?;
    let dir = parent(program).filter(|d| same(d, old_dir))?;
    let name = program[dir.len()..].trim_start_matches(['\\', '/']);
    if name.is_empty() {
        return None;
    }
    Some(format!("\"{}\"{args}", join(new_dir, name)))
}

/// What Setup does about starting with Windows after installing into `dir`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Autostart {
    /// Nothing starts Candela yet: run `candela install --user`.
    SetUp,
    /// Something starts this Candela (or can't be read): leave it as the user set it up.
    Keep,
    /// Only another Candela is started, from this folder.
    Elsewhere(String),
}

/// Decides [`Autostart`] from the program folders of what starts Candela now
/// (`None`: a login task this user may not read).
pub fn autostart(registered: &[Option<String>], dir: &str) -> Autostart {
    if registered.is_empty() {
        Autostart::SetUp
    } else if registered
        .iter()
        .any(|r| r.as_deref().is_none_or(|d| same(d, dir)))
    {
        Autostart::Keep
    } else {
        Autostart::Elsewhere(
            registered
                .iter()
                .flatten()
                .next()
                .cloned()
                .unwrap_or_default(),
        )
    }
}

/// Why Setup won't install into `dir` for this user, or `None`. `protected` are the
/// Windows and Program Files folders: Candela updates itself, so its folder must be
/// one the user can change without administrator rights. (The installation for all
/// users goes to [`all_users_dir`] only.)
pub fn refusal(dir: &str, protected: &[String]) -> Option<Said> {
    if !is_full_folder(dir) {
        let n = normalize(dir);
        if n.len() == 3 && n.ends_with(":\\") {
            return Some(say(&problems::WHOLE_DRIVE).with("dir", dir));
        }
        return Some(say(&problems::NOT_A_FULL_PATH).with("dir", dir));
    }
    if let Some(p) = protected
        .iter()
        .find(|p| !p.trim().is_empty() && is_inside(dir, p))
    {
        return Some(say(&problems::PROTECTED).with("dir", p.as_str()));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::package::tests::temp_dir;

    #[test]
    fn only_dlls_named_like_windows_own_count() {
        let dlls: Vec<PathBuf> = ["WebView2Loader.dll", "version.dll", "candela-chroma64.dll", "DWMAPI.DLL"]
            .iter()
            .map(|n| PathBuf::from(r"C:\Users\Jo\Downloads").join(n))
            .collect();
        let system = ["version.dll", "dwmapi.dll", "kernel32.dll"];
        let found = named_like_system(&dlls, |name| system.iter().any(|s| s.eq_ignore_ascii_case(name)));
        let names: Vec<String> = found.iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
        assert_eq!(names, ["version.dll", "DWMAPI.DLL"], "Candela's own DLLs are left alone");
        assert!(named_like_system(&dlls, |_| false).is_empty());
    }

    #[test]
    fn the_default_folder_is_per_user() {
        let local = Path::new("local");
        assert_eq!(default_dir(local), local.join("Programs").join("Candela"));
    }

    #[test]
    fn the_folder_for_all_users_is_in_program_files() {
        let pf = Path::new("Program Files");
        assert_eq!(all_users_dir(pf), pf.join("Candela"));
        assert!(is_full_folder(r"C:\Program Files"));
        assert!(is_full_folder(r"\\?\C:\Program Files\"));
        assert!(is_full_folder(r"\\server\share"));
        assert!(!is_full_folder(r"C:\"));
        assert!(!is_full_folder(r"C:"));
        assert!(!is_full_folder("Program Files"));
        assert!(!is_full_folder(""));
    }

    #[test]
    fn run_entries_move_with_their_program() {
        let old = r"C:\Users\Jo Co\AppData\Local\Programs\Candela";
        let new = r"C:\Program Files\Candela";
        // The same program and arguments, in the new folder.
        assert_eq!(
            repoint(&format!(r#""{old}\candela-app.exe" --autostart"#), old, new).as_deref(),
            Some(r#""C:\Program Files\Candela\candela-app.exe" --autostart"#)
        );
        assert_eq!(
            repoint(&format!(r#""{old}\candelaw.exe" --background"#), old, new).as_deref(),
            Some(r#""C:\Program Files\Candela\candelaw.exe" --background"#)
        );
        // Folders compare as Windows does; unquoted commands come back quoted.
        assert_eq!(
            repoint(
                r"c:\users\jo co\appdata\local\programs\candela\CANDELAW.EXE --background",
                old,
                new
            )
            .as_deref(),
            Some(r#""C:\Program Files\Candela\CANDELAW.EXE" --background"#)
        );
        assert_eq!(
            repoint(&format!(r"{old}\candela-app.exe"), old, new).as_deref(),
            Some(r#""C:\Program Files\Candela\candela-app.exe""#)
        );
        // Another folder (even one inside the old one) or no program: left alone.
        assert_eq!(repoint(r#""D:\Candela\candelaw.exe" --background"#, old, new), None);
        assert_eq!(
            repoint(&format!(r#""{old}\bin\candelaw.exe""#), old, new),
            None
        );
        assert_eq!(repoint("", old, new), None);
        assert_eq!(repoint(r#""""#, old, new), None);
    }

    #[test]
    fn a_picked_folder_gets_a_candela_folder_unless_it_is_one() {
        let root = temp_dir("picked");
        // Empty: used as it is.
        let empty = root.join("Empty");
        fs::create_dir_all(&empty).unwrap();
        assert_eq!(from_picked(&empty), empty);
        // Other files in it: Candela gets a folder of its own there.
        let apps = root.join("Apps");
        fs::create_dir_all(&apps).unwrap();
        fs::write(apps.join("other.exe"), b"x").unwrap();
        assert_eq!(from_picked(&apps), apps.join("Candela"));
        // Already Candela's, or named Candela: used as it is.
        let old = root.join("Tools");
        fs::create_dir_all(&old).unwrap();
        fs::write(old.join("candela.exe"), b"x").unwrap();
        fs::write(old.join("notes.txt"), b"x").unwrap();
        assert_eq!(from_picked(&old), old);
        // The list of Candela's files without the service (files in use stayed
        // after an uninstall): still Candela's folder.
        let listed = root.join("Listed");
        fs::create_dir_all(&listed).unwrap();
        fs::write(listed.join("candela-files.txt"), b"candela-app.exe\r\n").unwrap();
        fs::write(listed.join("candela-app.exe"), b"x").unwrap();
        assert_eq!(from_picked(&listed), listed);
        // Another program's folder, with files named like Candela's.
        let tools = root.join("Other Tools");
        fs::create_dir_all(&tools).unwrap();
        for name in ["README.txt", "LICENSE.txt", "uninstall.exe"] {
            fs::write(tools.join(name), b"another program's").unwrap();
        }
        assert_eq!(from_picked(&tools), tools.join("Candela"));
        let named = root.join("candela");
        fs::create_dir_all(&named).unwrap();
        fs::write(named.join("photo.jpg"), b"x").unwrap();
        assert_eq!(from_picked(&named), named);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn dlls_next_to_setup_are_found() {
        let dir = temp_dir("dlls");
        fs::write(dir.join("Candela-Setup.exe"), b"x").unwrap();
        fs::write(dir.join("photo.jpg"), b"x").unwrap();
        assert!(dlls(&dir).is_empty());
        fs::write(dir.join("version.dll"), b"x").unwrap();
        fs::write(dir.join("IPHLPAPI.DLL"), b"x").unwrap();
        assert_eq!(
            dlls(&dir),
            vec![dir.join("IPHLPAPI.DLL"), dir.join("version.dll")]
        );
        assert!(dlls(&dir.join("missing")).is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn windows_paths_compare_without_case_or_prefixes() {
        assert_eq!(
            normalize(r"\\?\C:\Users\Jo\AppData\"),
            r"c:\users\jo\appdata"
        );
        assert_eq!(normalize("C:/Apps/Candela/"), r"c:\apps\candela");
        assert_eq!(normalize(r"C:\"), r"c:\");
        assert_eq!(normalize(r"\\?\UNC\server\share\x"), r"\\server\share\x");
        assert!(same(r"C:\Users\JO\Candela", r"c:\users\jo\candela\"));
        assert!(is_inside(r"C:\Program Files\Candela", r"C:\Program Files"));
        assert!(is_inside(r"c:\program files", r"C:\Program Files\"));
        assert!(!is_inside(
            r"C:\Program Files (x86)\Candela",
            r"C:\Program Files"
        ));
        assert!(is_inside(r"D:\x", r"D:\"));
        assert!(!is_inside(r"D:\x", ""));
        assert_eq!(join(r"C:\Apps", "candela.exe"), r"C:\Apps\candela.exe");
        assert_eq!(join(r"C:\", "candela.exe"), r"C:\candela.exe");
        assert_eq!(
            parent(r"C:\Apps\Candela\candela-app.exe").as_deref(),
            Some(r"C:\Apps\Candela")
        );
        assert_eq!(parent(r"C:\x.exe").as_deref(), Some(r"C:\"));
        assert_eq!(parent("x.exe"), None);
    }

    #[test]
    fn programs_are_read_from_run_entries() {
        assert_eq!(
            command_program(
                r#""C:\Users\Jo\AppData\Local\Programs\Candela\candela-app.exe" --autostart"#
            )
            .as_deref(),
            Some(r"C:\Users\Jo\AppData\Local\Programs\Candela\candela-app.exe")
        );
        assert_eq!(
            command_program(r"C:\Tools\My Candela\candelaw.exe --background").as_deref(),
            Some(r"C:\Tools\My Candela\candelaw.exe")
        );
        assert_eq!(
            command_program(r"C:\Tools\run").as_deref(),
            Some(r"C:\Tools\run")
        );
        assert_eq!(command_program(r#""""#), None);
        assert_eq!(command_program("  "), None);
    }

    #[test]
    fn run_entries_are_told_apart_by_their_folder() {
        let dir = r"C:\Users\Jo\AppData\Local\Programs\Candela";
        assert!(command_starts_from(
            r#""C:\Users\Jo\AppData\Local\Programs\Candela\candela-app.exe" --autostart"#,
            dir
        ));
        assert!(command_starts_from(
            r"c:\users\jo\appdata\local\programs\candela\CANDELAW.EXE --background",
            &format!(r"{dir}\")
        ));
        // Another copy's, one in a folder below, or no program at all: not this one's.
        assert!(!command_starts_from(r#""D:\Candela\candelaw.exe" --background"#, dir));
        assert!(!command_starts_from(&format!(r#""{dir}\bin\candelaw.exe""#), dir));
        assert!(!command_starts_from("candelaw.exe --background", dir));
        assert!(!command_starts_from("", dir));
    }

    #[test]
    fn autostart_is_set_up_only_when_nothing_starts_candela() {
        let here = r"C:\Users\Jo\AppData\Local\Programs\Candela";
        assert_eq!(autostart(&[], here), Autostart::SetUp);
        // An update: the user's own setup (a login task, or the Run entries) stays.
        assert_eq!(
            autostart(&[Some(here.to_uppercase())], here),
            Autostart::Keep
        );
        assert_eq!(
            autostart(&[Some(r"D:\Old".into()), None], here),
            Autostart::Keep
        );
        assert_eq!(
            autostart(&[Some(r"D:\Old Candela".into())], here),
            Autostart::Elsewhere(r"D:\Old Candela".into())
        );
    }

    #[test]
    fn system_folders_drives_and_relative_paths_are_refused() {
        let protected = vec![
            r"C:\Windows".to_string(),
            r"C:\Program Files".to_string(),
            r"C:\Program Files (x86)".to_string(),
            String::new(),
        ];
        assert_eq!(
            refusal(r"C:\Users\Jo\AppData\Local\Programs\Candela", &protected),
            None
        );
        assert_eq!(refusal(r"D:\Apps\Candela", &protected), None);
        assert_eq!(refusal(r"\\nas\apps\Candela", &protected), None);
        assert!(
            refusal(r"C:\Program Files\Candela", &protected)
                .unwrap()
                .to_string()
                .contains("administrator")
        );
        assert!(refusal(r"c:\windows\Candela", &protected).is_some());
        assert!(refusal(r"C:\Program Files (x86)", &protected).is_some());
        assert!(refusal(r"D:\", &protected).unwrap().to_string().contains("drive"));
        assert!(
            refusal(r"Candela", &protected)
                .unwrap()
                .to_string()
                .contains("full path")
        );
        assert!(refusal(r"\Candela", &protected).is_some());
    }
}
