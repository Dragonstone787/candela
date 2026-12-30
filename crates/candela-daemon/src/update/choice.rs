//! What the user decided about updates: a version to be asked about later, one to
//! skip, and that Candela was taken back to an older version and stays there.
//! `update-choices.json` beside the configuration; not part of it, since it is about
//! this PC and this moment, and no backup or setup file should carry it along.

use super::Version;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// The file beside `config.json`.
pub const FILE: &str = "update-choices.json";
/// How long "Later" waits before the same version is offered again. (A newer one is
/// offered at once.)
pub const LATER_S: u64 = 7 * 24 * 3600;

/// The user's choices.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Choices {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub later: Option<Later>,
    /// This version isn't offered any more; the next one is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skip: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub went_back: Option<WentBack>,
    /// The older version this one went back to didn't work, and this one came back: the
    /// backup of the settings made before that version's went in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings_before: Option<SettingsBefore>,
}

/// "Later" for one version.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Later {
    pub version: String,
    /// Seconds since 1970.
    pub until: u64,
}

/// Candela was taken back from version `from` to `to`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WentBack {
    pub from: String,
    pub to: String,
    /// Installing on its own was on before: it is again once the user goes forward.
    pub auto: bool,
    /// The settings of `to` were put back: the name of the backup made just before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings_before: Option<String>,
}

/// The backup made before the settings of `version` went in, which didn't work.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SettingsBefore {
    pub version: String,
    pub backup: String,
}

/// What the user decided about the version that is available, for the website.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Choice {
    Later { until: u64 },
    Skip,
    /// It isn't newer than the version the user went back from.
    WentBack,
}

fn same(a: &str, b: &str) -> bool {
    matches!((Version::parse(a), Version::parse(b)), (Some(a), Some(b)) if a == b)
}

fn at_most(a: &str, b: &Version) -> bool {
    Version::parse(a).is_none_or(|a| a <= *b)
}

impl Choices {
    pub fn path(config: &Path) -> PathBuf {
        config.with_file_name(FILE)
    }

    /// The choices kept beside the configuration `config`; none when there is no file
    /// or it can't be read (then every version is offered, as without choices).
    pub fn load(config: &Path) -> Self {
        let path = Self::path(config);
        let Ok(bytes) = candela_games::files::read_regular(&path, 64 << 10) else {
            return Self::default();
        };
        serde_json::from_slice(&bytes).unwrap_or_else(|e| {
            tracing::warn!("{} is unreadable ({e}); it is ignored", path.display());
            Self::default()
        })
    }

    pub fn save(&self, config: &Path) -> Result<(), String> {
        let path = Self::path(config);
        let done = if *self == Self::default() {
            match candela_games::files::remove(&path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
                _ => Ok(()),
            }
        } else {
            serde_json::to_vec_pretty(self)
                .map_err(std::io::Error::other)
                .and_then(|bytes| candela_games::files::write(&path, &bytes))
        };
        done.map_err(|e| format!("{}: {e}", path.display()))
    }

    /// What was decided about `version`, when it still counts at `now`.
    pub fn about(&self, version: &str, now: u64) -> Option<Choice> {
        if self.skip.as_deref().is_some_and(|s| same(s, version)) {
            return Some(Choice::Skip);
        }
        if let Some(l) = self.later.as_ref().filter(|l| same(&l.version, version) && now < l.until) {
            return Some(Choice::Later { until: l.until });
        }
        let v = Version::parse(version)?;
        self.went_back
            .as_ref()
            .and_then(|w| Version::parse(&w.from))
            .is_some_and(|from| v <= from)
            .then_some(Choice::WentBack)
    }

    /// At the start of version `me`: forgets what no longer counts. `true` when
    /// installing on its own was switched off by going back and Candela has gone
    /// forward since (or the older version didn't work): it goes on again.
    pub fn starting(&mut self, me: &Version) -> bool {
        // Back on the version that went back (that one didn't work, or the user came
        // forward again): the backup made before going back is kept by name.
        if let Some(w) = &self.went_back
            && Version::parse(&w.from).as_ref() == Some(me)
            && let Some(backup) = &w.settings_before
        {
            self.settings_before = Some(SettingsBefore { version: w.to.clone(), backup: backup.clone() });
        }
        self.skip.take_if(|v| at_most(v, me));
        self.later.take_if(|l| at_most(&l.version, me));
        self.went_back
            .take_if(|w| Version::parse(&w.to).as_ref() != Some(me))
            .is_some_and(|w| w.auto)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(s: &str) -> Version {
        Version::parse(s).unwrap()
    }

    #[test]
    fn a_choice_is_about_one_version() {
        let c = Choices {
            later: Some(Later { version: "0.3.0".into(), until: 100 }),
            skip: Some("0.4.0".into()),
            went_back: None,
            settings_before: None,
        };
        assert_eq!(c.about("0.3.0", 99), Some(Choice::Later { until: 100 }));
        assert_eq!(c.about("0.3.0", 100), None, "asked again");
        assert_eq!(c.about("0.4.0", 100), Some(Choice::Skip));
        assert_eq!(c.about("0.4.1", 0), None, "the next version is offered at once");
    }

    #[test]
    fn after_going_back_only_a_version_newer_than_the_one_left_is_news() {
        let c = Choices {
            went_back: Some(WentBack { from: "0.3.0".into(), to: "0.2.0".into(), auto: true, settings_before: None }),
            ..Default::default()
        };
        assert_eq!(c.about("0.3.0", 0), Some(Choice::WentBack));
        assert_eq!(c.about("0.2.5", 0), Some(Choice::WentBack));
        assert_eq!(c.about("0.3.1", 0), None);
    }

    #[test]
    fn a_start_forgets_what_is_over() {
        let back = || Choices {
            later: Some(Later { version: "0.3.0".into(), until: 100 }),
            skip: Some("0.4.0".into()),
            went_back: Some(WentBack { from: "0.3.0".into(), to: "0.2.0".into(), auto: true, settings_before: None }),
            ..Default::default()
        };
        let mut c = back();
        assert!(!c.starting(&v("0.2.0")), "still there");
        assert_eq!(c, back());
        // Forward again: automatic installs come back, and the version put off is here.
        assert!(c.starting(&v("0.3.0")));
        assert_eq!(c, Choices { skip: Some("0.4.0".into()), ..Default::default() });
        assert!(!c.starting(&v("0.5.0")));
        assert_eq!(c, Choices::default());
        // They were off before going back: they stay off.
        let mut c = back();
        c.went_back.as_mut().unwrap().auto = false;
        assert!(!c.starting(&v("0.3.0")));
    }

    #[test]
    fn the_file_goes_with_the_last_choice() {
        let dir = std::env::temp_dir().join(format!("candela-choices-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let config = dir.join("config.json");
        assert_eq!(Choices::load(&config), Choices::default());
        let c = Choices { skip: Some("0.4.0".into()), ..Default::default() };
        c.save(&config).unwrap();
        assert_eq!(Choices::load(&config), c);
        std::fs::write(dir.join(FILE), "{").unwrap();
        assert_eq!(Choices::load(&config), Choices::default(), "a damaged file counts as none");
        Choices::default().save(&config).unwrap();
        assert!(!dir.join(FILE).exists());
        Choices::default().save(&config).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
