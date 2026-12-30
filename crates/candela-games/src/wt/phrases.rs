//! What the words between the names mean in War Thunder's HUD damage messages.
//!
//! Candela comes with [`BUILT_IN`], the words players have published from the
//! game's own local page (`/hudmsg`) and from tools that read it: all of the
//! English ones and a part of a few other languages. More are read from a file of
//! the user's own, named [`FILE`], next to the configuration file, again at the
//! start of each battle when it changed. What nobody listed still counts by the
//! message's structure (see [`super::hud`]).
//!
//! The game builds each message as `<attacker> (<vehicle>) <phrase> <target>
//! (<vehicle>)` or `<player> (<vehicle>) <phrase>`. `%s` stands for an award's name.

use super::hud::Verb;
use super::limits::read_small;
use regex::Regex;
use serde::Deserialize;
use std::path::Path;

/// The name of the file with more phrases, next to the configuration file.
pub(crate) const FILE: &str = "war-thunder-phrases.json";

/// Most phrases read from the file (the game's 21 languages need about 270), and
/// the longest one, in characters.
const MAX_PHRASES: usize = 600;
const MAX_CHARS: usize = 120;

/// The phrases Candela comes with, by what they mean.
const BUILT_IN: &[(Verb, &[&str])] = &[
    (Verb::Kill, &["shot down", "destroyed", "abgeschossen", "zerstört", "abattu", "détruit", "сбил", "уничтожил", "击落了", "击毁了"]),
    (Verb::Fire, &["set afire", "поджёг", "поджег"]),
    (Verb::Critical, &[
        "critically damaged",
        // Older game versions also wrote "X (Yak-141) damaged Y (BV 238)".
        "damaged",
        "нанёс критическое повреждение",
        "нанес критическое повреждение",
        "críticamente dañado",
        "致命攻击",
    ]),
    (Verb::Severe, &["severely damaged", "нанёс фатальное повреждение", "нанес фатальное повреждение", "重创"]),
    (Verb::Destroyed, &[
        "has crashed.",
        "has been wrecked",
        "shot down by air defense.",
        "разбился",
        "выведен из строя",
        "se ha estrellado.",
        "已坠毁。",
        "は 墜落しました",
    ]),
    (Verb::Achievement, &["has achieved \"%s\""]),
    (Verb::FirstStrike, &["has delivered the first strike!"]),
    (Verb::Other, &[
        "is ready for action.",
        "left the vehicle",
        "has quit the battle.",
        "has disconnected from the game.",
        "потерял связь",
        "se ha desconectado del juego.",
    ]),
];

/// The file: a list for each meaning, every one of them optional.
#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Stored {
    kill: Vec<String>,
    fire: Vec<String>,
    critical: Vec<String>,
    severe: Vec<String>,
    destroyed: Vec<String>,
    award: Vec<String>,
    first_strike: Vec<String>,
    other: Vec<String>,
}

impl Stored {
    fn list(self) -> Vec<(Verb, String)> {
        [
            (Verb::Kill, self.kill),
            (Verb::Fire, self.fire),
            (Verb::Critical, self.critical),
            (Verb::Severe, self.severe),
            (Verb::Destroyed, self.destroyed),
            (Verb::Achievement, self.award),
            (Verb::FirstStrike, self.first_strike),
            (Verb::Other, self.other),
        ]
        .into_iter()
        .flat_map(|(verb, texts)| texts.into_iter().map(move |t| (verb, t)))
        .collect()
    }
}

#[derive(Debug)]
struct Phrase {
    re: Regex,
    verb: Verb,
}

/// The phrases known, as patterns, longest first, so `severely damaged` wins over
/// `damaged` and `shot down by air defense.` over `shot down`.
#[derive(Debug)]
pub(super) struct Phrases {
    /// At the start of the text after the player who acted.
    after: Vec<Phrase>,
    /// The two-party ones (kill, fire, damage) at the end of the text before a
    /// target, for messages whose attacker has no `(vehicle)` to split at (AI
    /// units: `ZSU-23-4V destroyed Name (Tiger E)`).
    before: Vec<Phrase>,
}

impl Default for Phrases {
    fn default() -> Self {
        Self::with(&[])
    }
}

impl Phrases {
    /// The built-in phrases and `more`.
    fn with(more: &[(Verb, String)]) -> Self {
        let mut all: Vec<(Verb, &str)> = BUILT_IN.iter().flat_map(|(verb, texts)| texts.iter().map(|t| (*verb, *t))).collect();
        all.extend(more.iter().map(|(verb, t)| (*verb, t.as_str())));
        all.sort_by_key(|(_, t)| std::cmp::Reverse(t.chars().count()));
        let compile = |list: &[(Verb, &str)], pattern: fn(&str, Verb) -> Option<Regex>| -> Vec<Phrase> {
            list.iter().filter_map(|&(verb, t)| pattern(t, verb).map(|re| Phrase { re, verb })).collect()
        };
        let after = compile(&all, after_subject);
        all.retain(|(verb, _)| !verb.ends_message());
        Self { after, before: compile(&all, before_target) }
    }

    /// The phrases with those of the file at `path`, and what to say about it (for
    /// the game log); the built-in ones alone when there is none or it can't be used.
    pub(super) fn from_file(path: &Path) -> (Self, Option<String>) {
        let alone = |why: String| (Self::default(), Some(format!("{}: {why}; only the built-in phrases are known", path.display())));
        let text = match read_small(path) {
            Ok(Some(text)) => text,
            Ok(None) => return (Self::default(), None),
            Err(e) => return alone(format!("can't be read ({e})")),
        };
        let stored: Stored = match serde_json::from_str(&text) {
            Ok(s) => s,
            Err(e) => return alone(format!("not a list of phrases ({e})")),
        };
        let all = stored.list();
        let given = all.len();
        let good: Vec<(Verb, String)> = all
            .into_iter()
            .filter(|(_, t)| t.chars().any(char::is_alphanumeric) && t.chars().count() <= MAX_CHARS)
            .take(MAX_PHRASES)
            .collect();
        let mut note = format!("{} phrases for HUD messages from {}", good.len(), path.display());
        if good.len() < given {
            note.push_str(&format!("; {} left out (empty, longer than {MAX_CHARS} characters, or past {MAX_PHRASES})", given - good.len()));
        }
        (Self::with(&good), Some(note))
    }

    /// The phrase at the start of `rest`, with the award's name if it has one.
    pub(super) fn after_subject(&self, rest: &str) -> Option<(Verb, Option<String>)> {
        self.after.iter().find_map(|p| {
            p.re.captures(rest).map(|c| (p.verb, c.get(1).map(|m| m.as_str().trim().to_string())))
        })
    }

    /// The two-party phrase that ends `lead`, the text before a target.
    pub(super) fn before_target(&self, lead: &str) -> Option<Verb> {
        let lead = lead.trim_end();
        self.before.iter().find(|p| p.re.is_match(lead)).map(|p| p.verb)
    }
}

/// `phrase` at the end of the text before a target, as a word of its own.
fn before_target(phrase: &str, _: Verb) -> Option<Regex> {
    Regex::new(&format!(r"(?i)(?:^|[\s)]){}$", loose(phrase.trim()))).ok()
}

/// A case-insensitive pattern matching `phrase` at the start of the text after
/// the subject. Spaces in the phrase match any amount of space (CJK texts mark
/// line breaks differently); `%s` captures the award name; phrases that end the
/// message must be followed by nothing but punctuation.
fn after_subject(phrase: &str, verb: Verb) -> Option<Regex> {
    let ends = verb.ends_message();
    let core = if ends { phrase.trim().trim_end_matches(['.', '!', '。', '！', ' ']) } else { phrase.trim() };
    let mut pattern = String::from("(?i)^");
    for (i, part) in core.split("%s").enumerate() {
        if i > 0 {
            pattern.push_str(r"\s*(.+?)\s*");
        }
        pattern.push_str(&loose(part));
    }
    if ends {
        pattern.push_str(r"[\s.!。！]*$");
    }
    Regex::new(&pattern).ok()
}

/// Escapes `s` for a regular expression, letting each run of spaces match any
/// amount of space.
fn loose(s: &str) -> String {
    s.split_whitespace().map(regex::escape).collect::<Vec<_>>().join(r"\s*")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str, text: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("candela-phrases-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(FILE);
        std::fs::write(&path, text).unwrap();
        path
    }

    #[test]
    fn every_built_in_phrase_is_a_pattern_and_the_longest_comes_first() {
        let p = Phrases::default();
        let count = |of: fn(Verb) -> bool| BUILT_IN.iter().filter(|(v, _)| of(*v)).map(|(_, t)| t.len()).sum::<usize>();
        assert_eq!(p.after.len(), count(|_| true));
        assert_eq!(p.before.len(), count(|v| !v.ends_message()));
        assert_eq!(p.after_subject("severely damaged Iwan (T-34)"), Some((Verb::Severe, None)));
        assert_eq!(p.after_subject("shot down by air defense."), Some((Verb::Destroyed, None)));
    }

    #[test]
    fn a_file_adds_phrases_to_the_built_in_ones() {
        // A made-up language.
        let path = file("more", r#"{ "kill": ["vernoxed", "", " "], "award": ["gant \"%s\" ulo"], "destroyed": ["vernoxed itself."] }"#);
        let (p, note) = Phrases::from_file(&path);
        let note = note.unwrap();
        assert!(note.starts_with("3 phrases") && note.contains("2 left out"), "{note}");
        assert_eq!(p.after_subject("vernoxed Iwan (T-34)"), Some((Verb::Kill, None)));
        assert_eq!(p.after_subject("vernoxed itself."), Some((Verb::Destroyed, None)), "the longer one wins");
        assert_eq!(p.after_subject("gant \"Rorvik\" ulo"), Some((Verb::Achievement, Some("Rorvik".into()))));
        assert_eq!(p.before_target("ZSU-23-4V vernoxed"), Some(Verb::Kill));
        assert_eq!(p.after_subject("destroyed Iwan (T-34)"), Some((Verb::Kill, None)), "the built-in ones stay");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn a_file_that_cannot_be_used_leaves_the_built_in_phrases() {
        for (name, text) in [("broken", "{ not json"), ("other", r#"{ "kills": ["x"] }"#)] {
            let path = file(name, text);
            let (p, note) = Phrases::from_file(&path);
            assert!(note.unwrap().contains("not a list of phrases"));
            assert_eq!(p.after_subject("destroyed Iwan (T-34)"), Some((Verb::Kill, None)));
            let _ = std::fs::remove_dir_all(path.parent().unwrap());
        }
        let (_, note) = Phrases::from_file(Path::new("/nowhere/war-thunder-phrases.json"));
        assert!(note.is_none(), "no file is no news");
    }
}
