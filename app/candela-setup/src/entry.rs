//! Candela's entry in Windows' "Installed apps" (Settings > Apps):
//! `Software\Microsoft\Windows\CurrentVersion\Uninstall\Candela` under `HKCU` for
//! this user only, or under `HKLM` for all users, with the same values. Setup also
//! notes there which files it put in the folder, for the uninstaller (which reads
//! the list in the folder too: see `removal.rs`).

use crate::folder;

/// The key under `HKEY_CURRENT_USER` or `HKEY_LOCAL_MACHINE`.
pub const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Candela";
/// The uninstaller Setup puts in the program folder.
pub const UNINSTALLER: &str = "uninstall.exe";
/// The tray app, whose icon the entry shows.
pub const APP: &str = "candela-app.exe";

/// Value names of the uninstaller's notes. `CandelaOwnsFolder` told the uninstallers
/// of 0.1.16 and older to delete everything in the folder; it is always 0 now (as
/// the service sets it, too), so such an uninstaller, still in a folder an update
/// brought up to date, deletes only Candela's files.
pub const OWNS_FOLDER: &str = "CandelaOwnsFolder";
pub const FILES: &str = "CandelaFiles";

/// A registry value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    /// `REG_SZ`
    Text(String),
    /// `REG_DWORD`
    Number(u32),
    /// `REG_MULTI_SZ`
    List(Vec<String>),
}

/// What Setup notes for the uninstaller.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Record {
    /// The files Setup put in the folder, this time and before.
    pub files: Vec<String>,
}

/// The names of `previous` and `now`, each once (Windows names ignore case).
pub fn merge_files(previous: &[String], now: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for name in previous.iter().chain(now) {
        if !name.is_empty() && !out.iter().any(|n| n.eq_ignore_ascii_case(name)) {
            out.push(name.clone());
        }
    }
    out
}

/// `20261208` (the format of `InstallDate`).
pub fn install_date(year: u16, month: u16, day: u16) -> String {
    format!("{year:04}{month:02}{day:02}")
}

/// The entry's values for Candela `version` installed in `dir` (a Windows path).
pub fn values(
    dir: &str,
    version: &str,
    size_kib: u32,
    date: &str,
    record: &Record,
) -> Vec<(&'static str, Value)> {
    let text = |s: &str| Value::Text(s.to_string());
    let uninstaller = folder::join(dir, UNINSTALLER);
    vec![
        ("DisplayName", text("Candela")),
        ("DisplayVersion", text(version)),
        ("Publisher", text("Candela")),
        (
            "Comments",
            text("Candela controls the lights, fans and screens in your PC, whichever brands they come from."),
        ),
        ("InstallLocation", text(dir)),
        (
            "DisplayIcon",
            Value::Text(format!("{},0", folder::join(dir, APP))),
        ),
        ("UninstallString", Value::Text(format!("\"{uninstaller}\""))),
        (
            "QuietUninstallString",
            Value::Text(format!("\"{uninstaller}\" --silent")),
        ),
        ("NoModify", Value::Number(1)),
        ("NoRepair", Value::Number(1)),
        ("EstimatedSize", Value::Number(size_kib)),
        ("InstallDate", text(date)),
        (OWNS_FOLDER, Value::Number(0)),
        (FILES, Value::List(record.files.clone())),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn get<'a>(values: &'a [(&'static str, Value)], name: &str) -> &'a Value {
        &values.iter().find(|(n, _)| *n == name).unwrap().1
    }

    #[test]
    fn the_entry_points_at_the_program_folder() {
        let dir = r"C:\Users\Jo Co\AppData\Local\Programs\Candela";
        let record = Record {
            files: vec!["candela.exe".into(), "uninstall.exe".into()],
        };
        let v = values(dir, "0.1.9", 14_000, "20261208", &record);
        let text = |s: &str| Value::Text(s.to_string());
        assert_eq!(get(&v, "DisplayName"), &text("Candela"));
        assert_eq!(get(&v, "DisplayVersion"), &text("0.1.9"));
        assert_eq!(get(&v, "Publisher"), &text("Candela"));
        assert_eq!(get(&v, "InstallLocation"), &text(dir));
        assert_eq!(
            get(&v, "DisplayIcon"),
            &text(r"C:\Users\Jo Co\AppData\Local\Programs\Candela\candela-app.exe,0")
        );
        // Quoted: the path has spaces.
        assert_eq!(
            get(&v, "UninstallString"),
            &text(r#""C:\Users\Jo Co\AppData\Local\Programs\Candela\uninstall.exe""#)
        );
        assert_eq!(
            get(&v, "QuietUninstallString"),
            &text(r#""C:\Users\Jo Co\AppData\Local\Programs\Candela\uninstall.exe" --silent"#)
        );
        assert_eq!(get(&v, "NoModify"), &Value::Number(1));
        assert_eq!(get(&v, "NoRepair"), &Value::Number(1));
        assert_eq!(get(&v, "EstimatedSize"), &Value::Number(14_000));
        assert_eq!(get(&v, "InstallDate"), &text("20261208"));
        // Never 1 any more: an uninstaller of 0.1.16 or older would then delete
        // everything in the folder, the user's files too.
        assert_eq!(get(&v, OWNS_FOLDER), &Value::Number(0));
        assert_eq!(get(&v, FILES), &Value::List(record.files.clone()));
        let mut names: Vec<&str> = v.iter().map(|(n, _)| *n).collect();
        let count = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), count, "each value once");
    }

    #[test]
    fn the_entry_for_all_users_has_the_same_values() {
        // Under HKLM, for Program Files' folder: the same names and meanings, and the
        // log of the part with administrator rights among Setup's files.
        let dir = r"C:\Program Files\Candela";
        let record = Record {
            files: merge_files(
                &["candela.exe".to_string(), "uninstall.exe".to_string()],
                &["setup.log".to_string()],
            ),
        };
        let v = values(dir, "0.1.15", 15_000, "20261209", &record);
        let user = values(
            r"C:\Users\Jo\AppData\Local\Programs\Candela",
            "0.1.15",
            15_000,
            "20261209",
            &record,
        );
        let names = |v: &[(&'static str, Value)]| v.iter().map(|(n, _)| *n).collect::<Vec<_>>();
        assert_eq!(names(&v), names(&user));
        assert_eq!(
            get(&v, "UninstallString"),
            &Value::Text(r#""C:\Program Files\Candela\uninstall.exe""#.into())
        );
        assert_eq!(
            get(&v, "QuietUninstallString"),
            &Value::Text(r#""C:\Program Files\Candela\uninstall.exe" --silent"#.into())
        );
        assert_eq!(
            get(&v, FILES),
            &Value::List(vec![
                "candela.exe".into(),
                "uninstall.exe".into(),
                "setup.log".into()
            ])
        );
    }

    #[test]
    fn file_lists_merge_without_repeats() {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert_eq!(
            merge_files(
                &s(&["candela.exe", "Old.bin"]),
                &s(&["CANDELA.EXE", "new.bin", ""])
            ),
            s(&["candela.exe", "Old.bin", "new.bin"])
        );
        assert_eq!(install_date(2026, 1, 5), "20260105");
    }
}
