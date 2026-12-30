//! Which key types a letter: for files that name keys by the letter on them (Elite
//! Dangerous' `Key_Z`). The file's own layout decides where it names one, else the
//! layout in use. On a German keyboard Z is the key beside T, `KeyY` by its place.
//!
//! The tables here are the layouts' unshifted signs, place by place; the service builds
//! the one in use from Windows itself. A layout that is neither here nor the one in use
//! places no letter: those names are then shown as they stand, never guessed.

/// The places with a character key, in the order of the tables' signs: the number row,
/// the three letter rows, the key between Shift and Z of European keyboards before Z.
const ROW: [&str; 48] = [
    "Backquote", "Digit1", "Digit2", "Digit3", "Digit4", "Digit5", "Digit6", "Digit7", "Digit8", "Digit9", "Digit0",
    "Minus", "Equal", "KeyQ", "KeyW", "KeyE", "KeyR", "KeyT", "KeyY", "KeyU", "KeyI", "KeyO", "KeyP", "BracketLeft",
    "BracketRight", "KeyA", "KeyS", "KeyD", "KeyF", "KeyG", "KeyH", "KeyJ", "KeyK", "KeyL", "Semicolon", "Quote",
    "Backslash", "IntlBackslash", "KeyZ", "KeyX", "KeyC", "KeyV", "KeyB", "KeyN", "KeyM", "Comma", "Period", "Slash",
];

/// No key's sign (an American keyboard has no key between Shift and Z).
const NONE: char = '\0';

/// A layout: its language tag, its signs in the order of [`ROW`], then signs that stand
/// on a key besides (French keyboards' digits, typed with Shift).
type Table = (&'static str, &'static str, &'static [(char, &'static str)]);

/// Each layout Candela has a table of.
const TABLES: &[Table] = &[
    ("en-US", "`1234567890-=qwertyuiop[]asdfghjkl;'\\\0zxcvbnm,./", &[]),
    ("en-GB", "`1234567890-=qwertyuiop[]asdfghjkl;'#\\zxcvbnm,./", &[]),
    ("de-DE", "^1234567890ß´qwertzuiopü+asdfghjklöä#<yxcvbnm,.-", &[]),
    (
        "fr-FR",
        "²&é\"'(-è_çà)=azertyuiop^$qsdfghjklmù*<wxcvbn,;:!",
        &[
            ('1', "Digit1"), ('2', "Digit2"), ('3', "Digit3"), ('4', "Digit4"), ('5', "Digit5"),
            ('6', "Digit6"), ('7', "Digit7"), ('8', "Digit8"), ('9', "Digit9"), ('0', "Digit0"),
        ],
    ),
    ("es-ES", "º1234567890'¡qwertyuiop`+asdfghjklñ´ç<zxcvbnm,.-", &[]),
    ("it-IT", "\\1234567890'ìqwertyuiopè+asdfghjklòàù<zxcvbnm,.-", &[]),
];

/// The keys of one keyboard layout by the sign they type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Letters {
    language: Option<String>,
    pairs: Vec<(char, &'static str)>,
}

impl Letters {
    /// An American keyboard: where Candela can't ask for the layout in use (elsewhere
    /// than on Windows, and in tests).
    pub fn american() -> Letters {
        Letters::named("en-US").expect("the American table is there")
    }

    /// The layout with this language tag (`de-DE`), where Candela has a table of it.
    pub fn named(tag: &str) -> Option<Letters> {
        let (language, signs, more) = TABLES.iter().find(|(t, ..)| t.eq_ignore_ascii_case(tag))?;
        let mut pairs: Vec<(char, &'static str)> =
            signs.chars().zip(ROW).filter(|(c, _)| *c != NONE).collect();
        debug_assert_eq!(signs.chars().count(), ROW.len(), "{language}");
        pairs.extend(more.iter().copied());
        Some(Letters { language: Some((*language).to_string()), pairs })
    }

    /// A layout from what each place types (the service asks Windows); `language` is its
    /// tag where known. Only places Candela knows are taken.
    pub fn new(language: Option<String>, typed: impl IntoIterator<Item = (char, &'static str)>) -> Letters {
        let pairs = typed.into_iter().filter(|(_, place)| super::place(place).is_some()).collect();
        Letters { language, pairs }
    }

    /// Its language tag, where known.
    pub fn language(&self) -> Option<&str> {
        self.language.as_deref()
    }

    /// The place of the key that types `name`, a single sign (case is ignored).
    pub fn place_of(&self, name: &str) -> Option<&'static str> {
        let mut chars = name.chars();
        let (Some(c), None) = (chars.next(), chars.next()) else { return None };
        let small = |c: char| c.to_lowercase().next().unwrap_or(c);
        let c = small(c);
        self.pairs.iter().find(|(sign, _)| small(*sign) == c).map(|(_, place)| *place)
    }

    /// The layout to place a file's letters by: the one the file names (`named`), with
    /// Candela's table of it or as the one in use when that is it; else the one in use.
    /// `None` when the file names a layout Candela has no table of.
    pub fn for_file<'a>(named: Option<&str>, in_use: &'a Letters) -> Option<std::borrow::Cow<'a, Letters>> {
        let Some(tag) = named.map(str::trim).filter(|t| !t.is_empty()) else {
            return Some(std::borrow::Cow::Borrowed(in_use));
        };
        if in_use.language().is_some_and(|l| l.eq_ignore_ascii_case(tag)) {
            return Some(std::borrow::Cow::Borrowed(in_use));
        }
        Letters::named(tag).map(std::borrow::Cow::Owned)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_table_has_a_sign_for_each_place() {
        for (tag, signs, more) in TABLES {
            assert_eq!(signs.chars().count(), ROW.len(), "{tag}");
            let l = Letters::named(tag).unwrap();
            for (_, place) in &l.pairs {
                assert!(crate::keys::place(place).is_some(), "{tag}: {place}");
            }
            // No sign on two keys.
            let mut seen: Vec<char> = Vec::new();
            for c in signs.chars().filter(|c| *c != NONE).chain(more.iter().map(|(c, _)| *c)) {
                assert!(!seen.contains(&c), "{tag}: {c} twice");
                seen.push(c);
            }
        }
    }

    #[test]
    fn letters_are_placed_by_the_layout() {
        let us = Letters::american();
        let de = Letters::named("de-de").unwrap();
        let fr = Letters::named("fr-FR").unwrap();
        assert_eq!((us.place_of("Z"), de.place_of("Z"), fr.place_of("Z")), (Some("KeyZ"), Some("KeyY"), Some("KeyW")));
        assert_eq!((us.place_of("y"), de.place_of("y")), (Some("KeyY"), Some("KeyZ")));
        assert_eq!((de.place_of("ß"), de.place_of("Ö"), de.place_of("-")), (Some("Minus"), Some("Semicolon"), Some("Slash")));
        assert_eq!((fr.place_of("A"), fr.place_of("q"), fr.place_of("m")), (Some("KeyQ"), Some("KeyA"), Some("Semicolon")));
        assert_eq!((fr.place_of("1"), fr.place_of("&")), (Some("Digit1"), Some("Digit1")));
        assert_eq!(us.place_of("ß"), None);
        assert_eq!(us.place_of("AB"), None);
        assert_eq!(us.place_of(""), None);
        assert_eq!(Letters::named("xx-XX"), None);
    }

    #[test]
    fn a_file_s_layout_comes_before_the_one_in_use() {
        let us = Letters::american();
        assert_eq!(Letters::for_file(None, &us).unwrap().place_of("Z"), Some("KeyZ"));
        assert_eq!(Letters::for_file(Some("de-DE"), &us).unwrap().place_of("Z"), Some("KeyY"));
        assert!(Letters::for_file(Some("sv-SE"), &us).is_none(), "no table, and not the one in use");
        let swedish = Letters::new(Some("sv-SE".into()), [('z', "KeyZ"), ('ö', "Semicolon"), ('?', "NoSuchPlace")]);
        assert_eq!(Letters::for_file(Some("SV-se"), &swedish).unwrap().place_of("Ö"), Some("Semicolon"));
        assert_eq!(swedish.place_of("?"), None, "a place Candela doesn't know is left out");
    }
}
