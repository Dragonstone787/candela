//! A package's texts in other languages: `texts/<language>.json`, each English text of the
//! package with its translation.
//!
//! ```json
//! { "Fill the loop": "Kreislauf füllen", "Water": "Wasser" }
//! ```
//!
//! Candela uses them for what the package's own devices say, where it has no translation of
//! its own, and on the package's own page: a package changes no word of Candela's or of
//! another's.

use crate::manifest::check_text;
use std::collections::BTreeMap;

/// Translations by the English text.
pub type Texts = BTreeMap<String, String>;

/// The languages Candela has.
pub const LANGUAGES: [&str; 4] = ["de", "es", "fr", "pt-BR"];
/// Texts in one file, and the longest one.
const MAX_TEXTS: usize = 2000;
const MAX_LEN: usize = 600;
/// Where a number stands, and how many of them one text has at most.
const PLACE: &str = "{n}";
const MAX_PLACES: usize = 4;

/// The file of `language`.
pub fn file_name(language: &str) -> String {
    format!("texts/{language}.json")
}

/// The language of the file `name`, if it is one with texts.
pub fn language_of(name: &str) -> Option<&str> {
    name.strip_prefix("texts/")?.strip_suffix(".json")
}

/// Reads and checks one file.
pub fn read(json: &[u8]) -> Result<Texts, String> {
    let texts: Texts = serde_json::from_slice(json).map_err(|e| e.to_string())?;
    if texts.len() > MAX_TEXTS {
        return Err(format!("more than {MAX_TEXTS} texts"));
    }
    for (english, text) in &texts {
        check_text("an English text", english, MAX_LEN, true)?;
        check_text(&format!("the translation of {english:?}"), text, MAX_LEN, true)?;
        if places(english)? != places(text)? {
            return Err(format!("the translation of {english:?} needs {{n}} as often"));
        }
    }
    Ok(texts)
}

/// What `texts` make of `text`: its own translation, or that of one with numbers (`{n}`)
/// that says it, with the numbers that stand there.
pub fn say(texts: &Texts, text: &str) -> Option<String> {
    if let Some(is) = texts.get(text) {
        return Some(is.clone());
    }
    texts.iter().filter(|(english, _)| english.contains(PLACE)).find_map(|(english, is)| {
        let found = numbers(english, text)?;
        Some(found.iter().fold(is.clone(), |is, n| is.replacen(PLACE, n, 1)))
    })
}

/// The numbers at the places of `pattern`, if it says `text`. Each number is read as far
/// as it goes, so this looks at the text once, whatever a package writes.
fn numbers<'a>(pattern: &str, text: &'a str) -> Option<Vec<&'a str>> {
    let mut parts = pattern.split(PLACE);
    let mut rest = text.strip_prefix(parts.next()?)?;
    let mut found = Vec::new();
    for part in parts {
        let (n, after) = rest.split_at(number(rest));
        rest = after.strip_prefix(part)?;
        found.push((!n.is_empty()).then_some(n)?);
    }
    rest.is_empty().then_some(found)
}

/// How long the number at the start of `text` is: digits, with one `.`, `,` or `–` between
/// two of them.
fn number(text: &str) -> usize {
    let (mut end, mut between) = (0, false);
    for (i, c) in text.char_indices() {
        match c {
            '0'..='9' => (end, between) = (i + 1, false),
            '.' | ',' | '–' if i > 0 && !between => between = true,
            _ => break,
        }
    }
    end
}

/// How many numbers a text has, if `{n}` is all that stands in braces, at most a few times
/// and never twice in a row.
fn places(text: &str) -> Result<usize, String> {
    let parts: Vec<&str> = text.split(PLACE).collect();
    let count = parts.len() - 1;
    if parts.iter().any(|p| p.contains(['{', '}'])) {
        return Err(format!("{text:?}: only {{n}}, a number, can stand in braces"));
    }
    if count > MAX_PLACES || (count > 1 && parts[1..count].iter().any(|p| p.is_empty())) {
        return Err(format!("{text:?}: at most {MAX_PLACES} numbers, with something between them"));
    }
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_is_said_with_its_numbers() {
        let t = read(r#"{ "Water": "Wasser", "Strip {n}": "Streifen {n}", "Takes {n} of {n}.": "Nimmt {n} von {n}." }"#.as_bytes()).unwrap();
        let said = |text| say(&t, text);
        assert_eq!(said("Water").as_deref(), Some("Wasser"));
        assert_eq!(said("Strip 2").as_deref(), Some("Streifen 2"));
        assert_eq!(said("Takes 1.5 of 1,950.").as_deref(), Some("Nimmt 1.5 von 1,950."));
        assert_eq!((said("Strip 1–6").as_deref(), said("Takes 1.. of 2.")), (Some("Streifen 1–6"), None));
        assert_eq!((said("Strip two"), said("Strip "), said("Strip 2 up"), said("water")), (None, None, None, None));
    }

    #[test]
    fn texts_are_read_and_checked() {
        let t = read(r#"{ "Water": "Wasser", "Pump {n}": "Pumpe {n}" }"#.as_bytes()).unwrap();
        assert_eq!(t["Water"], "Wasser");
        for bad in [r#"{ "Water": "" }"#, r#"{ "Pump {n}": "Pumpe" }"#, r#"{ "{who}": "{who}" }"#, r#"{ "{n}{n}": "{n}{n}" }"#, r#"{ "a": 1 }"#, "{ \"a\": \"b\u{202e}\" }", "[]"] {
            assert!(read(bad.as_bytes()).is_err(), "{bad}");
        }
        assert_eq!(language_of("texts/pt-BR.json"), Some("pt-BR"));
        assert_eq!(language_of("practice/de.json"), None);
    }
}
