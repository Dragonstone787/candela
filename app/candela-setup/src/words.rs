//! What Setup and the uninstaller say in their windows, in the website's five
//! languages: the one Windows shows itself in, English for any other. The log and
//! what `--silent` prints are English: so says a [`Said`] that is just printed.
//! What Windows or another program answered is said as it came.
//!
//! - `steps`: what is being done, under the moving bar;
//! - `setup`: Setup's window and what it notes;
//! - `uninstall`: the uninstaller's window and what it notes;
//! - `problems`: why something can't be done.

/// Texts in the five languages by name, and `ALL` of them for the tests and the
/// window's layout.
macro_rules! texts {
    ($($(#[$doc:meta])* $name:ident = [$($text:expr),+ $(,)?];)+) => {
        use crate::language::Text;
        $($(#[$doc])* pub const $name: Text = [$($text),+];)+
        /// Every text here, by its name.
        #[allow(dead_code)]
        pub const ALL: &[(&str, Text)] = &[$((stringify!($name), $name)),+];
    };
}

pub mod problems;
pub mod setup;
pub mod steps;
pub mod uninstall;

pub use crate::language::{Lang, Text};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// The language the windows speak: Windows', or the one `CANDELA_LANGUAGE` names
/// (`de`, `fr`, `es`, `pt`, `en`), to look at another one.
pub fn speaks() -> Lang {
    static LANG: OnceLock<Lang> = OnceLock::new();
    *LANG.get_or_init(|| match std::env::var("CANDELA_LANGUAGE") {
        Ok(tag) if !tag.is_empty() => Lang::of(&tag),
        _ => crate::language::system(),
    })
}

/// Something to say, in any of the languages. Printed as it is, it is English.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Said {
    /// One of the texts, with what goes in its `{places}`.
    Words(Text, Vec<(&'static str, Said)>),
    /// The same in every language: a path, a version, what Windows answered.
    Raw(String),
    /// One after the other, with this between them.
    Several(Vec<Said>, &'static str),
}

/// `text`, with places still to fill in ([`Said::with`]) or none.
pub fn say(text: &Text) -> Said {
    Said::Words(*text, Vec::new())
}

/// Paragraphs, with a blank line between them.
pub fn paragraphs(parts: Vec<Said>) -> Said {
    Said::Several(parts, "\n\n")
}

/// Sentences of one paragraph.
pub fn sentences(parts: Vec<Said>) -> Said {
    Said::Several(parts, " ")
}

impl Said {
    /// With `value` in the place `{name}`.
    pub fn with(mut self, name: &'static str, value: impl Into<Said>) -> Self {
        if let Said::Words(_, values) = &mut self {
            values.push((name, value.into()));
        }
        self
    }

    /// In the language `lang`.
    pub fn to(&self, lang: Lang) -> String {
        match self {
            Said::Words(text, values) => {
                let values: Vec<(&str, String)> = values.iter().map(|(name, v)| (*name, v.to(lang))).collect();
                let values: Vec<(&str, &str)> = values.iter().map(|(name, v)| (*name, v.as_str())).collect();
                lang.say(text, &values)
            }
            Said::Raw(text) => text.clone(),
            Said::Several(parts, between) => {
                parts.iter().map(|p| p.to(lang)).collect::<Vec<_>>().join(between)
            }
        }
    }

    /// In the language the windows speak.
    pub fn here(&self) -> String {
        self.to(speaks())
    }
}

/// In English, for the log and the console.
impl fmt::Display for Said {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to(Lang::En))
    }
}

impl From<Text> for Said {
    fn from(text: Text) -> Self {
        say(&text)
    }
}

impl From<String> for Said {
    fn from(text: String) -> Self {
        Said::Raw(text)
    }
}

impl From<&str> for Said {
    fn from(text: &str) -> Self {
        Said::Raw(text.to_string())
    }
}

impl From<&Path> for Said {
    fn from(path: &Path) -> Self {
        Said::Raw(path.display().to_string())
    }
}

impl From<&PathBuf> for Said {
    fn from(path: &PathBuf) -> Self {
        path.as_path().into()
    }
}

impl From<std::io::Error> for Said {
    fn from(e: std::io::Error) -> Self {
        Said::Raw(e.to_string())
    }
}

/// Exit codes, process numbers and the like.
macro_rules! numbers {
    ($($number:ty),+) => {
        $(impl From<$number> for Said {
            fn from(n: $number) -> Self {
                Said::Raw(n.to_string())
            }
        })+
    };
}
numbers!(i32, u32, u64);

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    /// Every text, by its place in the source.
    fn all() -> Vec<(String, Text)> {
        [("steps", steps::ALL), ("setup", setup::ALL), ("uninstall", uninstall::ALL), ("problems", problems::ALL)]
            .into_iter()
            .flat_map(|(list, texts)| texts.iter().map(move |(name, text)| (format!("{list}::{name}"), *text)))
            .collect()
    }

    #[test]
    fn every_text_is_whole_in_every_language() {
        let places = |t: &str| -> BTreeSet<String> {
            t.split('{').skip(1).filter_map(|p| p.split_once('}')).map(|(name, _)| name.to_string()).collect()
        };
        let texts = all();
        assert!(texts.len() > 100, "{}", texts.len());
        for (name, text) in &texts {
            for (lang, t) in Lang::ALL.into_iter().zip(text) {
                assert!(!t.trim().is_empty() && t.trim() == *t, "{name}, {lang:?}: {t:?}");
                assert_eq!(places(t), places(text[0]), "{name}, {lang:?}: the places");
                assert_eq!(t.matches('\n').count(), text[0].matches('\n').count(), "{name}, {lang:?}: the lines");
                assert_eq!(t.matches('&').count(), text[0].matches('&').count(), "{name}, {lang:?}: the access key");
                assert_eq!(t.ends_with('…'), text[0].ends_with('…'), "{name}, {lang:?}: still going on");
                assert_eq!(t.ends_with('.'), text[0].ends_with('.'), "{name}, {lang:?}: a sentence");
                // Forgotten: still the English one.
                assert!(lang == Lang::En || *t != text[0], "{name} is the same in {lang:?}: {t:?}");
            }
            let french = text[Lang::Fr as usize];
            assert!(![" :", " ?", " ;", " !", "« ", " »"].iter().any(|loose| french.contains(loose)), "{name}: {french:?}");
            assert!(!french.contains('\''), "{name}: {french:?}");
        }
    }

    #[test]
    fn a_text_says_what_it_should_about_settings_rights_and_the_plugin() {
        // What the English says of these, the others say too, each by its own word.
        let words: [(&str, [&str; 4]); 7] = [
            ("settings", ["instellung", "aramètre", "onfiguración", "onfiguraç"]),
            ("administrator rights", ["Administratorrechte", "droits d’administrateur", "permisos de administrador", "direitos de administrador"]),
            ("all users", ["alle Benutzer", "tous les utilisateurs", "todos los usuarios", "todos os usuários"]),
            ("Start menu", ["Startmenü", "menu Démarrer", "menú Inicio", "menu Iniciar"]),
            ("Installed apps", ["„Installierte Apps“", "Applications installées", "Aplicaciones instaladas", "Aplicativos instalados"]),
            ("login task", ["Anmeldeaufgabe", "tâche", "tarea", "tarefa"]),
            ("audio plugin", ["Audio-Plugin", "plugin audio", "plugin de audio", "plugin de áudio"]),
        ];
        for (name, text) in all() {
            for (english, others) in words {
                if !text[0].contains(english) {
                    continue;
                }
                for (i, word) in others.iter().enumerate() {
                    assert!(text[i + 1].contains(word), "{name}: {:?} without {word:?}", text[i + 1]);
                }
            }
        }
    }

    #[test]
    fn it_is_english_where_it_is_printed() {
        let why = say(&problems::IN_USE).with("file", Path::new("x.exe")).with("why", "access denied");
        let said = say(&setup::CANT_INSTALL).with("why", why);
        let english = "Candela can't be installed: x.exe is in use and could not be replaced (access denied). \
                       Quit Candela and try again.";
        assert_eq!(said.to_string(), english);
        // What is inside is said in the same language.
        let german = said.to(Lang::De);
        assert!(german.starts_with("Candela kann nicht installiert werden: x.exe wird gerade benutzt"), "{german}");
        let two = paragraphs(vec![said.clone(), sentences(vec!["a".into(), 7u32.into()])]);
        assert_eq!(two.to(Lang::En), format!("{english}\n\na 7"));
    }
}
