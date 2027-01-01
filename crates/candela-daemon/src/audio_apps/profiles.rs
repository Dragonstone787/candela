//! Game profiles: a table of programs, each with a headphones effects preset, a
//! microphone effects preset, a ChatMix value and an output, any of them left
//! as it is. While a program of the table is in front (Windows: the window in
//! front, as the on-screen display tells it; elsewhere, where Candela can't
//! tell, while it runs: the first of the table that does), its row applies;
//! with none of them, "everything else" applies if it is set, otherwise what was
//! set before comes back. A change counts after [`SETTLE`], so switching windows
//! for a moment changes nothing.

use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

/// A program in front counts after this long.
pub const SETTLE: Duration = Duration::from_secs(2);
/// The most rows.
pub const MAX_ROWS: usize = 64;
/// The key of "everything else".
pub const EVERYTHING_ELSE: &str = "*";

/// One row of the table.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GameProfile {
    /// The program, as the process list names it (`aces.exe`); empty for
    /// "everything else".
    pub program: String,
    /// What to call it ("War Thunder"); empty: the program's name.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// The headphones' (output's) effects preset (`candela_micfx::OutputPreset`
    /// id); `None`: as it is.
    pub headphones: Option<String>,
    /// The microphone's effects preset (`candela_micfx::Preset` id).
    pub microphone: Option<String>,
    /// The ChatMix value, −100..=100.
    pub chatmix: Option<i32>,
    /// The default output while it applies, by id.
    pub output: Option<String>,
    /// That output's name, to find it again under a new id (another USB port) and to
    /// say which one isn't connected.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub output_name: String,
}

/// The table, as the configuration keeps it (`audio_apps.game_profiles`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GameProfilesConfig {
    /// Switch with the program in front.
    pub enabled: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rows: Vec<GameProfile>,
    /// What applies while none of the rows' programs is in front; `None`: what
    /// was set before comes back.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub everything_else: Option<GameProfile>,
}

impl GameProfilesConfig {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// The row of `key` (a program, or [`EVERYTHING_ELSE`]).
    pub fn row(&self, key: &str) -> Option<&GameProfile> {
        if key == EVERYTHING_ELSE {
            return self.everything_else.as_ref();
        }
        self.rows.iter().find(|r| same_program(&r.program, key))
    }

    /// The row that applies now: the program in front's (`in_front`, `None`
    /// where Candela can't tell), else the first row whose program runs
    /// (`running`, only where it can't tell), else everything else.
    pub fn wanted(&self, in_front: Option<&str>, running: &dyn Fn(&str) -> bool) -> Option<String> {
        if !self.enabled {
            return None;
        }
        let row = match in_front {
            Some(p) => self.rows.iter().find(|r| same_program(&r.program, p)),
            None => self.rows.iter().find(|r| running(&r.program)),
        };
        match row {
            Some(r) => Some(program_key(&r.program)),
            None => self.everything_else.as_ref().map(|_| EVERYTHING_ELSE.to_string()),
        }
    }
}

/// A program as rows compare it: lower case, without `.exe`.
pub fn program_key(name: &str) -> String {
    let lower = name.trim().to_lowercase();
    lower.strip_suffix(".exe").map(str::to_string).unwrap_or(lower)
}

pub fn same_program(a: &str, b: &str) -> bool {
    program_key(a) == program_key(b)
}

/// Which row applies, with [`SETTLE`] before a change counts.
#[derive(Debug, Default)]
pub struct Switcher {
    /// The row applied now.
    pub applied: Option<String>,
    /// A different row wanted, since when.
    pending: Option<(Option<String>, Instant)>,
}

impl Switcher {
    /// One look: `wanted` is the row that applies now. Returns the new row when
    /// the switch is due (`Some(None)`: none, back to what was before).
    pub fn step(&mut self, now: Instant, wanted: Option<String>) -> Option<Option<String>> {
        if wanted == self.applied {
            self.pending = None;
            return None;
        }
        match &self.pending {
            Some((w, since)) if *w == wanted => {
                if now.saturating_duration_since(*since) >= SETTLE {
                    self.pending = None;
                    self.applied = wanted.clone();
                    return Some(wanted);
                }
            }
            _ => self.pending = Some((wanted, now)),
        }
        None
    }

    /// Applies nothing any more (turned off, or the service stopping).
    pub fn reset(&mut self) -> bool {
        self.pending = None;
        self.applied.take().is_some()
    }
}

/// Checks one row: a program (unless it is everything else), known presets, a
/// ChatMix value in range, a sensible output id.
pub fn check_row(row: &GameProfile, everything_else: bool) -> Result<(), String> {
    let what = if everything_else { "everything_else".to_string() } else { format!("the row of {:?}", row.program) };
    if everything_else {
        if !row.program.is_empty() && row.program != EVERYTHING_ELSE {
            return Err("everything_else has no program".into());
        }
    } else if !super::valid_exe(&row.program) {
        return Err(format!("{:?} isn't a program's file name", row.program));
    }
    if row.name.chars().count() > super::MAX_NAME || row.name.chars().any(char::is_control) {
        return Err(format!("{what}: the name is too long or has control characters"));
    }
    if let Some(p) = &row.headphones
        && candela_micfx::OutputPreset::from_id(p).is_none()
    {
        return Err(format!(r#"{what}: headphones must be "flat", "bass_boost", "clear_voices", "night" or null"#));
    }
    if let Some(p) = &row.microphone
        && candela_micfx::Preset::from_id(p).is_none()
    {
        return Err(format!(r#"{what}: microphone must be "off", "clean_voice", "broadcast" or null"#));
    }
    if let Some(v) = row.chatmix
        && !(-100..=100).contains(&v)
    {
        return Err(format!("{what}: chatmix must be from -100 to 100"));
    }
    if let Some(o) = &row.output
        && !super::valid_id(o)
    {
        return Err(format!("{what}: output must be an output's id"));
    }
    Ok(())
}

/// Checks the whole table: at most [`MAX_ROWS`] rows, each program once.
pub fn check(cfg: &GameProfilesConfig) -> Result<(), String> {
    if cfg.rows.len() > MAX_ROWS {
        return Err(format!("at most {MAX_ROWS} game profiles"));
    }
    for (i, r) in cfg.rows.iter().enumerate() {
        check_row(r, false)?;
        if cfg.rows[..i].iter().any(|o| same_program(&o.program, &r.program)) {
            return Err(format!("{:?} has two rows", r.program));
        }
    }
    if let Some(e) = &cfg.everything_else {
        check_row(e, true)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(program: &str) -> GameProfile {
        GameProfile {
            program: program.into(),
            chatmix: Some(-40),
            ..Default::default()
        }
    }

    fn table() -> GameProfilesConfig {
        GameProfilesConfig {
            enabled: true,
            rows: vec![row("aces.exe"), row("cs2")],
            everything_else: None,
        }
    }

    #[test]
    fn the_program_in_front_picks_its_row() {
        let t = table();
        let nothing = |_: &str| false;
        assert_eq!(t.wanted(Some("ACES.EXE"), &nothing).as_deref(), Some("aces"));
        assert_eq!(t.wanted(Some("cs2.exe"), &nothing).as_deref(), Some("cs2"));
        assert_eq!(t.wanted(Some("explorer.exe"), &|_| true), None, "in front decides where it is known");
        // Where the window in front isn't known: the first that runs.
        assert_eq!(t.wanted(None, &|p| p == "cs2").as_deref(), Some("cs2"));
        let mut t = t;
        t.everything_else = Some(GameProfile::default());
        assert_eq!(t.wanted(Some("explorer.exe"), &nothing).as_deref(), Some(EVERYTHING_ELSE));
        assert_eq!(t.row(EVERYTHING_ELSE), t.everything_else.as_ref());
        assert_eq!(t.row("aces").unwrap().program, "aces.exe");
        t.enabled = false;
        assert_eq!(t.wanted(Some("aces.exe"), &nothing), None);
    }

    #[test]
    fn a_switch_counts_after_it_settles() {
        let mut s = Switcher::default();
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        let aces = Some("aces".to_string());
        assert_eq!(s.step(at(0), aces.clone()), None);
        assert_eq!(s.step(at(1000), aces.clone()), None);
        assert_eq!(s.step(at(2000), aces.clone()), Some(aces.clone()));
        assert_eq!(s.applied, aces);
        // A moment on the desktop changes nothing.
        assert_eq!(s.step(at(3000), None), None);
        assert_eq!(s.step(at(4000), aces.clone()), None);
        assert_eq!(s.step(at(4500), None), None);
        assert_eq!(s.step(at(6600), None), Some(None));
        assert!(!s.reset(), "nothing applied");
    }

    #[test]
    fn rows_are_checked() {
        assert!(check(&table()).is_ok());
        let mut t = table();
        t.rows.push(row("ACES"));
        assert!(check(&t).unwrap_err().contains("two rows"));
        for bad in [
            GameProfile { headphones: Some("loud".into()), ..row("a.exe") },
            GameProfile { microphone: Some("flat".into()), ..row("a.exe") },
            GameProfile { chatmix: Some(101), ..row("a.exe") },
            GameProfile { output: Some("".into()), ..row("a.exe") },
            GameProfile { name: "x".repeat(65), ..row("a.exe") },
            row(""),
            row("a/b.exe"),
        ] {
            assert!(check_row(&bad, false).is_err(), "{bad:?}");
        }
        let ok = GameProfile { headphones: Some("bass_boost".into()), microphone: Some("broadcast".into()), output: Some("{0.0.0.00000000}.{x}".into()), ..row("a.exe") };
        assert!(check_row(&ok, false).is_ok());
        assert!(check_row(&GameProfile::default(), true).is_ok());
        assert!(check_row(&row("a.exe"), true).is_err(), "everything else names no program");
        let many = GameProfilesConfig { rows: (0..=MAX_ROWS).map(|i| row(&format!("g{i}.exe"))).collect(), ..table() };
        assert!(check(&many).is_err());
    }
}
