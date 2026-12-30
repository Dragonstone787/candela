//! The app's own words in the website's five languages: the menu (`words/menu.rs`), its
//! messages (`words/messages.rs`), what a dashboard window says (`words/screen.rs`) and
//! what it says around an alert (`words/alerts.rs`).
//!
//! The service says the language (`alerts.language` of `/api/status`); while none
//! answers it is the last one it said, kept in the app's settings, and before that
//! Windows' own. Raw errors (Windows', the service's answers) are said as they come, and
//! the log is English.

mod alerts;
pub mod menu;
pub mod messages;
pub mod screen;

pub use crate::language::{Lang, Text};
use crate::language;
use std::fmt;
use std::sync::{Mutex, PoisonError};

/// The language the app speaks now.
static SPEAKS: Mutex<Lang> = Mutex::new(Lang::En);

/// The language the app speaks now.
pub fn speaks() -> Lang {
    *SPEAKS.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Lang {
    /// What follows a name: "Pump: …", "Pompe : …".
    pub fn colon(self) -> &'static str {
        if self == Lang::Fr { "\u{a0}:" } else { ":" }
    }
}

/// From now on the app speaks `lang`.
pub fn speak(lang: Lang) {
    *SPEAKS.lock().unwrap_or_else(PoisonError::into_inner) = lang;
}

/// The language to start in: the one last `known` (its tag), else Windows'.
pub fn first(known: Option<&str>) -> Lang {
    known.map_or_else(language::system, Lang::of)
}

/// Why something didn't work: in the app's language for the user, in English for the log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Why {
    pub said: String,
    pub log: String,
}

impl Why {
    /// `text` with its `{placeholders}` filled in.
    pub fn new(text: &Text, values: &[(&str, &str)]) -> Self {
        Self { said: speaks().say(text, values), log: Lang::En.say(text, values) }
    }

    /// With another line for the user under a blank one.
    pub fn and(mut self, more: &str) -> Self {
        if !more.is_empty() {
            self.said = under(&self.said, more);
        }
        self
    }
}

/// A raw error: the same for both.
impl From<String> for Why {
    fn from(e: String) -> Self {
        Self { said: e.clone(), log: e }
    }
}

/// As the log has it.
impl fmt::Display for Why {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.log)
    }
}

/// A message: what happened, and why under it.
pub fn under(what: &str, why: &str) -> String {
    format!("{what}\n\n{why}")
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::collections::BTreeSet;

    /// Each text has something in every language, with the same places to fill in, and
    /// French keeps its marks on the line of their word.
    pub fn whole(texts: &[Text]) {
        for text in texts {
            let places = |t: &str| -> BTreeSet<String> {
                t.split('{').skip(1).filter_map(|p| p.split_once('}')).map(|(name, _)| name.to_string()).collect()
            };
            for t in text {
                assert!(!t.trim().is_empty() && places(t) == places(text[0]), "{t:?} of {text:?}");
            }
            let french = text[Lang::Fr as usize];
            assert!(![" :", " ?", " ;", " !", "« ", " »"].iter().any(|loose| french.contains(loose)), "{french:?}");
        }
    }

    #[test]
    fn it_starts_in_the_language_last_known() {
        assert_eq!(first(Some("pt-BR")), Lang::Pt);
        assert_eq!(first(Some("de")), Lang::De);
        // Never said: Windows' own.
        assert_eq!(first(None), language::system());
    }

    #[test]
    fn a_reason_is_said_and_logged() {
        let why = Why::new(&["{a} is gone", "{a} fehlt", "", "", ""], &[("a", "x")]).and("The log: y");
        assert_eq!((why.log.as_str(), why.to_string().as_str()), ("x is gone", "x is gone"));
        assert!(why.said.ends_with("\n\nThe log: y"));
        let raw = Why::from("access denied".to_string()).and("");
        assert_eq!((raw.said.as_str(), raw.log.as_str()), ("access denied", "access denied"));
    }
}
