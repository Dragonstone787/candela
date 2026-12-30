//! The rules that start a program with a game (`games.companions`): "when one of
//! these games or programs starts, start that one; close it again after the last of
//! them". A game is one of the library, which runs when a program in its own folder
//! does; a program goes by its file name alone, wherever it is.
//! Only the settings and their checks; the service does it
//! (`crates/candela-daemon/src/companions.rs`).
//!
//! They name programs on this PC, so they stay on it: never part of an exported
//! setup, and an imported file can't bring any.

use serde::{Deserialize, Serialize};

/// The most rules, and the most games and programs one of them waits for.
pub const MAX_RULES: usize = 64;
pub const MAX_WHEN: usize = 32;
/// The longest path, arguments, file name and label, in characters.
const MAX_PATH: usize = 512;
const MAX_ARGS: usize = 1024;
const MAX_FILE: usize = 128;
const MAX_NAME: usize = 100;

fn d_true() -> bool {
    true
}

/// Start a program when a game or another program starts.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CompanionRule {
    /// Whether the rule is used.
    #[serde(default = "d_true")]
    pub enabled: bool,
    /// What the user calls the program; empty: its file name.
    #[serde(default)]
    pub name: String,
    /// The games that start it, each by its program in `GET /api/programs`
    /// (`process`, `"aces.exe"`): they run when the Games page says so.
    #[serde(default)]
    pub games: Vec<String>,
    /// Other programs that start it: file names, `.exe` optional, any case. Rules
    /// from before `games` have the programs of their games here.
    #[serde(default)]
    pub when: Vec<String>,
    /// The program to start: the full path of an `.exe` or a shortcut (`.lnk`).
    pub program: String,
    /// Its arguments, as typed after a program's name.
    #[serde(default)]
    pub args: String,
    /// Ask it to close after the last of `games` and `when` has ended, if this rule started it.
    #[serde(default)]
    pub close: bool,
}

/// The file name of a Windows path.
pub fn file_name(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

fn too_long(what: &str, text: &str, most: usize) -> Result<(), String> {
    if text.chars().count() > most {
        return Err(format!("{what} is longer than {most} characters"));
    }
    if text.chars().any(char::is_control) {
        return Err(format!("{what} has a line break or another control character"));
    }
    Ok(())
}

impl CompanionRule {
    /// Takes the spaces around each value away.
    pub fn normalize(&mut self) {
        let trim = |s: &mut String| *s = s.trim().to_string();
        for s in [&mut self.name, &mut self.program, &mut self.args].into_iter().chain(&mut self.games).chain(&mut self.when) {
            trim(s);
        }
    }

    /// Whether the program is a shortcut.
    pub fn is_shortcut(&self) -> bool {
        self.program.to_lowercase().ends_with(".lnk")
    }

    /// What is wrong with the rule, if anything.
    pub fn check(&self) -> Result<(), String> {
        too_long("name", &self.name, MAX_NAME)?;
        too_long("args", &self.args, MAX_ARGS)?;
        too_long("program", &self.program, MAX_PATH)?;
        // A drive's path only: "\\server\…" would send this PC's sign-in to another one.
        let b = self.program.as_bytes();
        let absolute = b.len() > 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && matches!(b[2], b'\\' | b'/');
        if !absolute {
            return Err("program must be a full path, such as C:\\Program Files\\App\\app.exe".into());
        }
        if self.program[3..].contains(['<', '>', '"', '|', '?', '*', ':']) {
            return Err("program has a character no path can have".into());
        }
        let file = file_name(&self.program).to_lowercase();
        if !file.strip_suffix(".exe").or(file.strip_suffix(".lnk")).is_some_and(|s| !s.is_empty()) {
            return Err("program must be an .exe or a shortcut (.lnk)".into());
        }
        if self.games.is_empty() && self.when.is_empty() {
            return Err("games and when name no program".into());
        }
        if self.games.len() + self.when.len() > MAX_WHEN {
            return Err(format!("games and when name more than {MAX_WHEN} programs"));
        }
        for (list, w) in self.games.iter().map(|g| ("games", g)).chain(self.when.iter().map(|w| ("when", w))) {
            too_long(&format!("a program in {list}"), w, MAX_FILE)?;
            if crate::process::normalize(w).is_empty() {
                return Err(format!("{list} has an empty program name"));
            }
            if w.contains(['\\', '/', ':', '<', '>', '"', '|', '?', '*']) {
                return Err(format!("{list} takes file names, not paths: {w}"));
            }
            if !self.is_shortcut() && crate::process::normalize(w) == crate::process::normalize(&file) {
                return Err(format!("{w} can't start itself"));
            }
        }
        Ok(())
    }

    /// What tells the rule from the others: its program and arguments.
    pub fn key(&self) -> (String, String) {
        (self.program.trim().to_lowercase(), self.args.trim().to_string())
    }
}

/// Checks all rules: `"rule 2: …"` for the first one with a mistake.
pub fn check_all(rules: &[CompanionRule]) -> Result<(), String> {
    if rules.len() > MAX_RULES {
        return Err(format!("at most {MAX_RULES} rules"));
    }
    for (i, r) in rules.iter().enumerate() {
        r.check().map_err(|e| format!("rule {}: {e}", i + 1))?;
        if let Some(j) = rules[..i].iter().position(|o| o.key() == r.key()) {
            return Err(format!("rule {} starts the same program as rule {}: name all the games in one", i + 1, j + 1));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(program: &str, when: &[&str]) -> CompanionRule {
        CompanionRule {
            enabled: true,
            name: String::new(),
            games: Vec::new(),
            when: when.iter().map(|s| s.to_string()).collect(),
            program: program.into(),
            args: String::new(),
            close: false,
        }
    }

    #[test]
    fn programs_are_full_paths_of_an_exe_or_a_shortcut() {
        for fine in [r"C:\Program Files (x86)\TrackIR5\TrackIR5.exe", r"d:\x\A.EXE", r"C:\Start Menu\TrackIR 5.lnk", "C:/x/a.exe"] {
            assert_eq!(rule(fine, &["aces.exe"]).check(), Ok(()), "{fine}");
        }
        for bad in [
            "", "TrackIR5.exe", r"\TrackIR5.exe", r"C:TrackIR5.exe", r"..\a.exe", r"\\server\share\a.exe", r"\\?\C:\a.exe",
            r"C:\x\a.bat", r"C:\x\a.cmd", r"C:\x\a.ps1", r"C:\x\a.url", r"C:\x\a", r"C:\x\.exe", r"C:\x\", r#"C:\x\"a.exe"#,
            r"C:\x\a.txt:b.exe", "C:\\x\\a\n.exe", "https://example.com/a.exe",
        ] {
            assert!(rule(bad, &["aces.exe"]).check().is_err(), "{bad:?}");
        }
        assert!(rule(&format!(r"C:\{}.exe", "a".repeat(600)), &["aces.exe"]).check().is_err());
    }

    #[test]
    fn when_takes_file_names() {
        let ok = |when: &[&str]| rule(r"C:\x\a.exe", when).check();
        assert_eq!(ok(&["aces.exe", "StarCitizen"]), Ok(()));
        assert_eq!(ok(&[]).unwrap_err(), "games and when name no program");
        for bad in ["", " ", ".exe", r"C:\games\aces.exe", "games/aces.exe", "a\0b", "*.exe"] {
            assert!(ok(&[bad]).is_err(), "{bad:?}");
        }
        assert_eq!(ok(&["A.EXE"]).unwrap_err(), "A.EXE can't start itself");
        assert!(ok(&vec!["g.exe"; MAX_WHEN + 1]).is_err());
        assert!(CompanionRule { args: "-x\n".into(), ..rule(r"C:\x\a.exe", &["g"]) }.check().is_err());
        assert!(CompanionRule { args: "x".repeat(MAX_ARGS + 1), ..rule(r"C:\x\a.exe", &["g"]) }.check().is_err());
        assert!(CompanionRule { name: "x".repeat(MAX_NAME + 1), ..rule(r"C:\x\a.exe", &["g"]) }.check().is_err());
    }

    #[test]
    fn games_are_checked_like_programs_and_count_with_them() {
        let of = |games: &[&str], when: &[&str]| {
            CompanionRule { games: games.iter().map(|s| s.to_string()).collect(), ..rule(r"C:\x\a.exe", when) }.check()
        };
        assert_eq!(of(&["aces.exe"], &[]), Ok(()));
        assert_eq!(of(&[r"C:\games\aces.exe"], &[]).unwrap_err(), r"games takes file names, not paths: C:\games\aces.exe");
        assert!(of(&[" "], &["g.exe"]).is_err() && of(&["a.exe"], &[]).is_err());
        assert_eq!(of(&["g.exe"; MAX_WHEN - 1], &["h.exe"]), Ok(()));
        assert!(of(&["g.exe"; MAX_WHEN], &["h.exe"]).is_err());
    }

    #[test]
    fn one_rule_per_program_and_a_bounded_number() {
        let a = rule(r"C:\x\a.exe", &["g.exe"]);
        let other_args = CompanionRule { args: "-b".into(), ..a.clone() };
        assert_eq!(check_all(&[a.clone(), other_args]), Ok(()));
        let e = check_all(&[a.clone(), rule(r"c:\X\A.exe", &["h.exe"])]).unwrap_err();
        assert!(e.starts_with("rule 2 starts the same program as rule 1"), "{e}");
        assert!(check_all(&[a.clone(), rule("a.exe", &["h.exe"])]).unwrap_err().starts_with("rule 2: program must be"));
        let many: Vec<_> = (0..=MAX_RULES).map(|i| rule(&format!(r"C:\x\{i}.exe"), &["g.exe"])).collect();
        assert!(check_all(&many).is_err());
        assert_eq!(check_all(&many[1..]), Ok(()));
    }

    #[test]
    fn a_rule_reads_with_its_defaults() {
        let r: CompanionRule = serde_json::from_str(r#"{"when":[" aces.exe "],"program":" C:\\a.exe "}"#).unwrap();
        assert!(r.enabled && !r.close && r.games.is_empty() && r.args.is_empty() && r.name.is_empty());
        let mut r = r;
        r.normalize();
        assert_eq!((r.when[0].as_str(), r.program.as_str()), ("aces.exe", r"C:\a.exe"));
    }
}
