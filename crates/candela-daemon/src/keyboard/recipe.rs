//! What a keyboard layout of the user's is made from: as the settings keep it
//! ([`Wanted`]), and as the job with administrator rights is told and Windows' registry
//! remembers it ([`Recipe`]).

// The command line and the registry are Windows'.
#![cfg_attr(not(windows), allow(dead_code))]

use base64::Engine;
use base64::prelude::BASE64_URL_SAFE_NO_PAD;
use candela_kbd::moves::tidy;
use candela_kbd::{CantMove, Layout, Swap, places};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;

/// The most characters a layout's name has: Windows' list shows it on one line.
pub const MAX_NAME: usize = 60;
/// More swaps than any keyboard has keys to move are no layout.
const MAX_SWAPS: usize = 200;

/// Windows' name for a layout: eight hex digits, of which the last four are the language
/// (`00000407`, German). Those another program than Windows brought start with `a`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Klid(pub u32);

impl Klid {
    pub fn parse(text: &str) -> Option<Klid> {
        let hex = text.len() == 8 && text.bytes().all(|b| b.is_ascii_hexdigit());
        hex.then(|| u32::from_str_radix(text, 16).ok().map(Klid)).flatten()
    }

    /// The language's number (`0x0407`).
    pub fn language(self) -> u16 {
        (self.0 & 0xFFFF) as u16
    }
}

impl fmt::Display for Klid {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{:08x}", self.0)
    }
}

impl Serialize for Klid {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Klid {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Klid, D::Error> {
        let text = String::deserialize(d)?;
        Klid::parse(&text).ok_or_else(|| serde::de::Error::custom(format!("{text:?} is no keyboard layout: eight hex digits, such as 00000409")))
    }
}

/// Swaps as pairs of the browsers' names for the places: `[["KeyY", "KeyZ"]]`.
pub mod pairs {
    use super::*;

    pub fn serialize<S: Serializer>(swaps: &[Swap], s: S) -> Result<S::Ok, S::Error> {
        let code = |scan: u8| places::by_scan(scan).map_or("", |p| p.code);
        s.collect_seq(swaps.iter().map(|Swap(a, b)| [code(*a), code(*b)]))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Swap>, D::Error> {
        let scan = |code: &str| {
            let place = places::by_code(code);
            place.map(|p| p.scan).ok_or_else(|| serde::de::Error::custom(format!("no key that types a character is called {code:?}")))
        };
        let list = Vec::<[String; 2]>::deserialize(d)?;
        if list.len() > MAX_SWAPS {
            return Err(serde::de::Error::custom("too many swapped keys"));
        }
        list.iter().map(|[a, b]| Ok(Swap(scan(a)?, scan(b)?))).collect()
    }
}

/// A layout of the user's, as the settings keep it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Wanted {
    pub id: String,
    /// Its name in Windows' list.
    pub name: String,
    /// The layout it is made from.
    pub base: Klid,
    /// The layout whose places its letters have; none: they stay where `base` has them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub letters: Option<Klid>,
    /// Keys changed over by hand, after the letters.
    #[serde(default, with = "pairs", skip_serializing_if = "Vec::is_empty")]
    pub swaps: Vec<Swap>,
    /// The accent keys (`´`, `^`) type their own sign at once instead of waiting for the
    /// next letter.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub accents_at_once: bool,
    /// The language of the user's it is listed under (`en-US`); none: `base`'s own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    /// `base` goes out of the user's list while this layout is in it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub instead: bool,
    /// What Candela took out of the user's list for it, so what it puts back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub took_out: Option<TookOut>,
}

/// A layout that was in the user's list under a language.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TookOut {
    pub language: String,
    pub layout: Klid,
}

/// Keyboard layouts in the settings (`keyboard`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct KeyboardConfig {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub layouts: Vec<Wanted>,
}

impl KeyboardConfig {
    pub fn is_empty(&self) -> bool {
        self.layouts.is_empty()
    }
}

/// What a layout on the PC is made from: all the job needs, and enough to list it again
/// when the settings don't know it (another account's, or settings started anew).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recipe {
    pub id: String,
    pub name: String,
    pub base: Klid,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub letters: Option<Klid>,
    #[serde(default, with = "pairs", skip_serializing_if = "Vec::is_empty")]
    pub swaps: Vec<Swap>,
    /// Every key that changes places in `base`, the letters' swaps and the user's own
    /// together, in the shortest way: this is what the layout is built by.
    #[serde(with = "pairs")]
    pub moves: Vec<Swap>,
    /// Never set where `base` has no accent keys.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub accents_at_once: bool,
}

impl Recipe {
    /// The recipe for `wanted`, given the layouts it names.
    pub fn new(wanted: &Wanted, base: &Layout, letters: Option<&Layout>) -> Result<Recipe, CantMove> {
        Ok(Recipe {
            id: wanted.id.clone(),
            name: wanted.name.clone(),
            base: wanted.base,
            letters: wanted.letters,
            swaps: wanted.swaps.clone(),
            moves: moves(base, letters, &wanted.swaps)?,
            accents_at_once: wanted.accents_at_once && base.has_accents(),
        })
    }

    /// Whether the layout would be its base again, under another name.
    pub fn changes_nothing(&self) -> bool {
        self.moves.is_empty() && !self.accents_at_once
    }

    /// Makes the layout out of its base.
    pub fn apply(&self, base: &mut Layout) -> Result<(), CantMove> {
        base.swap_all(&self.moves)?;
        if self.accents_at_once {
            base.accents_at_once();
        }
        Ok(())
    }

    /// The layout as the settings would keep it.
    pub fn wanted(&self) -> Wanted {
        Wanted {
            id: self.id.clone(),
            name: self.name.clone(),
            base: self.base,
            letters: self.letters,
            swaps: self.swaps.clone(),
            accents_at_once: self.accents_at_once,
            language: None,
            instead: false,
            took_out: None,
        }
    }

    /// The recipe as JSON, as the PC's registry has it.
    pub fn text(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    pub fn from_text(text: &str) -> Option<Recipe> {
        serde_json::from_str(text).ok().filter(Recipe::is_sound)
    }

    /// The recipe as one word for a command line: no space, no quote, whatever is in the
    /// name. Short even when every key moves, since Windows' prompt for administrator
    /// rights isn't said to take a long one.
    pub fn word(&self) -> String {
        let scans = |swaps: &[Swap]| swaps.iter().map(|Swap(a, b)| format!("{a:02x}{b:02x}")).collect::<String>();
        let parts = (&self.id, &self.name, self.base, self.letters, scans(&self.swaps), scans(&self.moves), self.accents_at_once);
        BASE64_URL_SAFE_NO_PAD.encode(serde_json::to_vec(&parts).unwrap_or_default())
    }

    pub fn from_word(word: &str) -> Option<Recipe> {
        type Parts = (String, String, Klid, Option<Klid>, String, String, bool);
        let bytes = BASE64_URL_SAFE_NO_PAD.decode(word).ok()?;
        let (id, name, base, letters, swaps, moves, accents_at_once): Parts = serde_json::from_slice(&bytes).ok()?;
        let digit = |d: u8| char::from(d).to_digit(16);
        let place = |high: u8, low: u8| places::by_scan((digit(high)? << 4 | digit(low)?) as u8).map(|p| p.scan);
        let swaps_of = |text: String| {
            let (pairs, rest) = text.as_bytes().as_chunks::<4>();
            let swaps = pairs.iter().map(|[a, b, c, d]| Some(Swap(place(*a, *b)?, place(*c, *d)?)));
            swaps.collect::<Option<Vec<_>>>().filter(|s| rest.is_empty() && s.len() <= MAX_SWAPS)
        };
        let recipe = Recipe { id, name, base, letters, swaps: swaps_of(swaps)?, moves: swaps_of(moves)?, accents_at_once };
        recipe.is_sound().then_some(recipe)
    }

    fn is_sound(&self) -> bool {
        check_name(&self.name).is_ok() && valid_id(&self.id)
    }
}

/// Every key that changes places in `base`: first the letters, to where `letters` has
/// them, then the user's own swaps. In the shortest way.
pub fn moves(base: &Layout, letters: Option<&Layout>, swaps: &[Swap]) -> Result<Vec<Swap>, CantMove> {
    let mut all = letters.map(|like| base.letters_as(like)).unwrap_or_default();
    all.extend(swaps);
    base.clone().swap_all(&all)?;
    Ok(tidy(&all))
}

/// Why a name can't be a layout's, in words.
pub fn check_name(name: &str) -> Result<(), String> {
    if name.trim().is_empty() {
        return Err("the layout needs a name".into());
    }
    if name.chars().count() > MAX_NAME {
        return Err(format!("the name is too long: at most {MAX_NAME} characters"));
    }
    if name.chars().any(char::is_control) || name != name.trim() {
        return Err("the name has characters Windows' list can't show".into());
    }
    Ok(())
}

/// A layout's id: letters, digits and dashes, as [`new_id`] makes them.
pub fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 40 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// A new layout's id. Random, since the PC's other accounts make layouts too, and theirs
/// are on the same list.
pub fn new_id() -> Result<String, String> {
    let mut bytes = [0u8; 6];
    getrandom::fill(&mut bytes).map_err(|e| format!("no random numbers for an id: {e}"))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use candela_kbd::sample::{german, us, us_international};
    use serde_json::json;

    fn wanted() -> Wanted {
        serde_json::from_value(json!({ "id": "a1", "name": "US with German letters", "base": "00000409", "letters": "00000407" })).unwrap()
    }

    #[test]
    fn a_layouts_name_is_eight_hex_digits() {
        assert_eq!(Klid::parse("00020409").map(|k| (k.0, k.language(), k.to_string())), Some((0x20409, 0x0409, "00020409".into())));
        assert_eq!(Klid::parse("A0000407").unwrap().to_string(), "a0000407");
        for bad in ["", "409", "0000040g", "+0000409", "000000409"] {
            assert_eq!(Klid::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn the_settings_name_keys_as_browsers_do() {
        let mut w = wanted();
        w.swaps = vec![Swap(0x1A, 0x1B)];
        let v = serde_json::to_value(&w).unwrap();
        assert_eq!(v["swaps"], json!([["BracketLeft", "BracketRight"]]));
        assert!(v.get("instead").is_none() && v.get("language").is_none(), "{v}");
        assert_eq!(serde_json::from_value::<Wanted>(v).unwrap(), w);
        for bad in [json!([["KeyY", "Enter"]]), json!([["KeyY"]]), json!([["KeyY", "KeyZ", "KeyX"]])] {
            let v = json!({ "id": "a1", "name": "x", "base": "00000409", "swaps": bad });
            assert!(serde_json::from_value::<Wanted>(v).is_err());
        }
    }

    #[test]
    fn a_recipe_holds_every_move_in_the_shortest_way() {
        let plain = Recipe::new(&wanted(), &us(), Some(&german())).unwrap();
        assert_eq!(plain.moves, [Swap(0x15, 0x2C)]);
        // The letters' swap taken back by hand: nothing moves any more.
        let mut w = wanted();
        w.swaps = vec![Swap(0x2C, 0x15)];
        assert_eq!(Recipe::new(&w, &us(), Some(&german())).unwrap().moves, []);
        w.letters = None;
        assert_eq!(Recipe::new(&w, &us(), None).unwrap().moves, [Swap(0x15, 0x2C)]);
        // A key the base doesn't have.
        w.swaps = vec![Swap(0x73, 0x15)];
        assert!(Recipe::new(&w, &us(), None).is_err());
    }

    #[test]
    fn accents_at_once_are_a_change_where_there_are_accents() {
        let mut w = wanted();
        (w.letters, w.accents_at_once) = (None, true);
        assert!(Recipe::new(&w, &us(), None).unwrap().changes_nothing());
        let recipe = Recipe::new(&w, &german(), None).unwrap();
        assert!(recipe.accents_at_once && !recipe.changes_nothing());
        let mut layout = german();
        recipe.apply(&mut layout).unwrap();
        assert!(!layout.has_accents());
    }

    #[test]
    fn a_recipe_goes_through_a_command_line_whole() {
        let mut w = wanted();
        w.name = "US \"für\" Zoë & Co %PATH%".into();
        w.accents_at_once = true;
        let recipe = Recipe::new(&w, &us_international(), Some(&german())).unwrap();
        let word = recipe.word();
        assert!(word.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'), "{word}");
        assert_eq!(Recipe::from_word(&word), Some(recipe.clone()));
        let mut back = recipe.wanted();
        back.language = w.language.clone();
        assert_eq!(back, w);
        assert_eq!(Recipe::from_text(&recipe.text()), Some(recipe.clone()));
        for bad in ["", "%%%", "e30"] {
            assert_eq!(Recipe::from_word(bad), None, "{bad}");
        }
        let with = |swaps: &str| {
            let parts = ("a1", "x", "00000409", None::<Klid>, "", swaps, false);
            Recipe::from_word(&BASE64_URL_SAFE_NO_PAD.encode(serde_json::to_vec(&parts).unwrap()))
        };
        assert_eq!(with("152c").unwrap().moves, [Swap(0x15, 0x2C)]);
        for bad in ["152", "15zz", "151c", "+5+5"] {
            assert_eq!(with(bad), None, "{bad}");
        }
        // Every key moved, under the longest name.
        let all: Vec<Swap> = places::PLACES.windows(2).map(|p| Swap(p[0].scan, p[1].scan)).collect();
        let most = Recipe { name: "\u{10437}".repeat(MAX_NAME), swaps: all.clone(), moves: all, ..recipe.clone() };
        assert!(most.word().len() < 1100, "{}", most.word().len());
        assert_eq!(Recipe::from_word(&most.word()), Some(most));
        for name in ["", " x", "a\nb", &"x".repeat(MAX_NAME + 1)] {
            let bad = Recipe { name: name.into(), ..recipe.clone() };
            assert_eq!(Recipe::from_word(&bad.word()), None, "{name:?}");
        }
    }

    #[test]
    fn ids_are_random_and_plain() {
        let (a, b) = (new_id().unwrap(), new_id().unwrap());
        assert!(a != b && valid_id(&a) && valid_id(&b));
        assert!(!valid_id("") && !valid_id("a b") && !valid_id(r"..\x"));
    }
}
