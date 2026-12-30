//! The command line. Setup and the uninstaller are one program: with a package
//! embedded it installs, without one (`uninstall.exe`) it uninstalls.
//!
//! Both also take internal arguments, only ever from a copy of themselves:
//! - `--elevated-install [--login-task]` (Setup) and `--elevated-uninstall
//!   [--keep-chroma]` (the uninstaller): the part of an installation for all users
//!   that needs administrator rights (see `win/elevated.rs`); `--keep-chroma` keeps
//!   every one of Candela's game libraries, not just the one for Razer Chroma;
//! - `--all-users-copy FOLDER` (the uninstaller): its window, run from a copy in
//!   `%TEMP%`, for the installation for all users in FOLDER (see `win/uninstall.rs`).

use std::ffi::OsString;
use std::path::PathBuf;

pub const USAGE: &str = "\
Candela-Setup.exe [--silent] [--all-users | --dir FOLDER] [--no-start]
  Installs Candela for this user (default folder: %LOCALAPPDATA%\\Programs\\Candela),
  or updates it where it is installed (for all users, Windows asks for permission).
  --silent      no windows but Windows' permission prompt; the exit code tells
                whether it worked
  --all-users   install or update Candela for all users of this PC, in Program Files
                (Windows asks for permission); a copy installed only for you moves
                there
  --dir FOLDER  install into FOLDER, for this user only
  --no-start    don't start Candela afterwards

uninstall.exe [--silent] [--remove-settings]
  Removes Candela (the uninstaller in its program folder); for all users when it is
  installed for all users (Windows asks for permission).
  --remove-settings  also delete your settings (%APPDATA%\\candela) and logs";

const ELEVATED_INSTALL: &str = "--elevated-install";
const LOGIN_TASK: &str = "--login-task";
const ELEVATED_UNINSTALL: &str = "--elevated-uninstall";
const KEEP_CHROMA: &str = "--keep-chroma";
const ALL_USERS_COPY: &str = "--all-users-copy";

/// A run that Setup or the uninstaller started itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Internal {
    /// Setup's part of an installation for all users, with administrator rights.
    /// `login_task`: also point this account's login task at the folder.
    Install { login_task: bool },
    /// The uninstaller's part for all users, with administrator rights.
    /// `keep_chroma`: leave every one of Candela's game libraries (for Razer Chroma,
    /// Logitech and LightFX games) in Windows' system folders, and the Logitech one
    /// in the registry (another copy of Candela still uses them).
    Uninstall { keep_chroma: bool },
    /// The uninstaller's window, run from a copy, for the installation for all
    /// users in this folder.
    Copy(PathBuf),
}

impl Internal {
    /// Whether this run has administrator rights (and so shows no window).
    pub fn elevated(&self) -> bool {
        matches!(self, Internal::Install { .. } | Internal::Uninstall { .. })
    }
}

/// What to do.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Args {
    /// Uninstall rather than install.
    pub uninstall: bool,
    /// No windows.
    pub silent: bool,
    /// Install or update the copy for all users, in Program Files.
    pub all_users: bool,
    /// Install here instead of the default or current folder (for this user only).
    pub dir: Option<PathBuf>,
    /// Don't start the tray app after installing.
    pub no_start: bool,
    /// Uninstalling: also delete the settings and logs.
    pub remove_settings: bool,
    /// Show the usage.
    pub help: bool,
    /// Started by Setup or the uninstaller itself.
    pub internal: Option<Internal>,
}

/// Whether the arguments ask for an internal run with administrator rights, which
/// never shows a window, not even for a mistake in them.
pub fn wants_elevated(args: &[OsString]) -> bool {
    args.iter()
        .any(|a| a == ELEVATED_INSTALL || a == ELEVATED_UNINSTALL)
}

/// Parses the arguments after the program name. `installer`: a package is embedded.
pub fn parse(args: impl IntoIterator<Item = OsString>, installer: bool) -> Result<Args, String> {
    let mut out = Args {
        uninstall: !installer,
        ..Args::default()
    };
    let (mut login_task, mut keep_chroma) = (false, false);
    fn set_internal(out: &mut Args, internal: Internal) -> Result<(), String> {
        match out.internal.replace(internal) {
            Some(_) => Err("only one internal run at a time".into()),
            None => Ok(()),
        }
    }
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.to_string_lossy().as_ref() {
            "--silent" => out.silent = true,
            "--all-users" if installer => out.all_users = true,
            "--dir" if installer => {
                let dir = args
                    .next()
                    .filter(|d| !d.is_empty())
                    .ok_or("--dir needs a folder")?;
                out.dir = Some(PathBuf::from(dir));
            }
            "--no-start" if installer => out.no_start = true,
            "--remove-settings" if !installer => out.remove_settings = true,
            ELEVATED_INSTALL if installer => {
                set_internal(&mut out, Internal::Install { login_task: false })?;
            }
            LOGIN_TASK if installer => login_task = true,
            ELEVATED_UNINSTALL if !installer => {
                set_internal(&mut out, Internal::Uninstall { keep_chroma: false })?;
            }
            KEEP_CHROMA if !installer => keep_chroma = true,
            ALL_USERS_COPY if !installer => {
                let dir = args
                    .next()
                    .filter(|d| !d.is_empty())
                    .ok_or("--all-users-copy needs a folder")?;
                set_internal(&mut out, Internal::Copy(PathBuf::from(dir)))?;
            }
            "-h" | "--help" | "/?" => out.help = true,
            other => return Err(format!("unknown option {other}")),
        }
    }
    if out.all_users && out.dir.is_some() {
        return Err(
            "--dir installs for this user only; --all-users always installs in Program Files"
                .into(),
        );
    }
    match &mut out.internal {
        Some(Internal::Install { login_task: on }) => *on = login_task,
        _ if login_task => return Err(format!("{LOGIN_TASK} belongs to {ELEVATED_INSTALL}")),
        _ => {}
    }
    match &mut out.internal {
        Some(Internal::Uninstall { keep_chroma: on }) => *on = keep_chroma,
        _ if keep_chroma => return Err(format!("{KEEP_CHROMA} belongs to {ELEVATED_UNINSTALL}")),
        _ => {}
    }
    // Internal runs take nothing else: what they do never depends on more than
    // their own fixed arguments.
    if out.internal.is_some()
        && (out.silent
            || out.all_users
            || out.dir.is_some()
            || out.no_start
            || out.remove_settings
            || out.help)
    {
        return Err("internal runs take no other options".into());
    }
    Ok(out)
}

/// The arguments for Setup's part with administrator rights.
pub fn elevated_install(login_task: bool) -> String {
    if login_task {
        format!("{ELEVATED_INSTALL} {LOGIN_TASK}")
    } else {
        ELEVATED_INSTALL.to_string()
    }
}

/// The arguments for the uninstaller's part with administrator rights.
pub fn elevated_uninstall(keep_chroma: bool) -> String {
    if keep_chroma {
        format!("{ELEVATED_UNINSTALL} {KEEP_CHROMA}")
    } else {
        ELEVATED_UNINSTALL.to_string()
    }
}

/// The arguments for the uninstaller's copy that works for the installation for all
/// users in `dir`.
pub fn all_users_copy(dir: &std::path::Path) -> [OsString; 2] {
    [ALL_USERS_COPY.into(), dir.as_os_str().to_owned()]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_str(args: &[&str], installer: bool) -> Result<Args, String> {
        parse(args.iter().map(OsString::from), installer)
    }

    /// Parses a parameter string as Windows passes it on (here without quotes).
    fn parse_line(line: &str, installer: bool) -> Result<Args, String> {
        parse(line.split_whitespace().map(OsString::from), installer)
    }

    #[test]
    fn setup_options() {
        assert_eq!(parse_str(&[], true).unwrap(), Args::default());
        let a = parse_str(
            &["--silent", "--dir", r"D:\Apps\Candela", "--no-start"],
            true,
        )
        .unwrap();
        assert!(a.silent && a.no_start && !a.uninstall && !a.all_users);
        assert_eq!(a.dir, Some(PathBuf::from(r"D:\Apps\Candela")));
        assert!(parse_str(&["--dir"], true).unwrap_err().contains("folder"));
        assert!(parse_str(&["--remove-settings"], true).is_err());
        assert!(parse_str(&["--help"], true).unwrap().help);
    }

    #[test]
    fn all_users_goes_only_to_program_files() {
        let a = parse_str(&["--all-users", "--silent", "--no-start"], true).unwrap();
        assert!(a.all_users && a.silent && a.no_start && a.dir.is_none());
        // `--dir` is for installing for this user only.
        let e = parse_str(&["--all-users", "--dir", r"D:\Apps"], true).unwrap_err();
        assert!(e.contains("--dir") && e.contains("Program Files"), "{e}");
        let e = parse_str(&["--dir", r"D:\Apps", "--all-users"], true).unwrap_err();
        assert!(e.contains("--all-users"), "{e}");
        // The uninstaller removes what is installed where it is.
        assert!(parse_str(&["--all-users"], false).is_err());
    }

    #[test]
    fn uninstaller_options() {
        let a = parse_str(&[], false).unwrap();
        assert!(a.uninstall && !a.silent && !a.remove_settings);
        let a = parse_str(&["--silent", "--remove-settings"], false).unwrap();
        assert!(a.uninstall && a.silent && a.remove_settings);
        // The uninstaller never installs anywhere.
        assert!(
            parse_str(&["--dir", r"C:\x"], false)
                .unwrap_err()
                .contains("--dir")
        );
        assert!(parse_str(&["/S"], false).is_err());
    }

    #[test]
    fn the_elevated_parts_read_back_what_their_starter_wrote() {
        for login_task in [false, true] {
            let line = elevated_install(login_task);
            let a = parse_line(&line, true).unwrap();
            assert_eq!(a.internal, Some(Internal::Install { login_task }), "{line}");
            assert!(a.internal.as_ref().unwrap().elevated() && !a.uninstall);
            let raw: Vec<OsString> = line.split_whitespace().map(OsString::from).collect();
            assert!(wants_elevated(&raw));
        }
        for keep_chroma in [false, true] {
            let line = elevated_uninstall(keep_chroma);
            let a = parse_line(&line, false).unwrap();
            assert_eq!(a.internal, Some(Internal::Uninstall { keep_chroma }), "{line}");
            assert!(a.uninstall);
        }
        let dir = PathBuf::from(r"C:\Program Files\Candela");
        let a = parse(all_users_copy(&dir), false).unwrap();
        assert_eq!(a.internal, Some(Internal::Copy(dir)));
        assert!(!a.internal.unwrap().elevated());
        assert!(!wants_elevated(&[OsString::from("--silent")]));
    }

    #[test]
    fn internal_runs_take_nothing_else() {
        // Each belongs to its own program.
        assert!(parse_str(&["--elevated-uninstall"], true).is_err());
        assert!(parse_str(&["--elevated-install"], false).is_err());
        assert!(parse_str(&["--all-users-copy", r"C:\x"], true).is_err());
        // Their flags only go with them.
        assert!(parse_str(&["--login-task"], true).unwrap_err().contains("--elevated-install"));
        assert!(parse_str(&["--keep-chroma"], false).is_err());
        assert!(parse_str(&["--elevated-install", "--keep-chroma"], true).is_err());
        // No user options, and one internal run at a time.
        for extra in ["--silent", "--no-start", "--all-users", "--help"] {
            assert!(parse_str(&["--elevated-install", extra], true).is_err(), "{extra}");
        }
        assert!(parse_str(&["--elevated-install", "--dir", r"D:\x"], true).is_err());
        assert!(parse_str(&["--elevated-uninstall", "--remove-settings"], false).is_err());
        assert!(parse_str(&["--all-users-copy", r"C:\x", "--silent"], false).is_err());
        assert!(
            parse_str(&["--elevated-uninstall", "--all-users-copy", r"C:\x"], false).is_err()
        );
        assert!(parse_str(&["--all-users-copy"], false).unwrap_err().contains("folder"));
    }
}
