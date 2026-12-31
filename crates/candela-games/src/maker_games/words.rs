//! How the names a game gives itself and what happens in it become Candela's: ids of
//! small letters and digits, labels people read. Everything a game says is checked here
//! before it is kept or logged.

use crate::corsair::split_words;

/// The longest name kept as a game spells it, in bytes.
pub const LONGEST_NAME: usize = 64;
/// The longest a game may call itself, in bytes.
pub const LONGEST_GAME: usize = 48;

/// A name as a game sent it, made safe to keep and to log: without control characters,
/// trimmed and cut to `longest` bytes. `None` when nothing is left that an id could be
/// made of.
pub fn checked(name: &str, longest: usize) -> Option<String> {
    let clean: String = name.chars().filter(|c| !c.is_control()).collect();
    let clean = clip(clean.trim(), longest).trim_end();
    clean.bytes().any(|b| b.is_ascii_alphanumeric()).then(|| clean.to_string())
}

/// `s` cut to at most `max` bytes, on a character's border.
pub fn clip(s: &str, max: usize) -> &str {
    let mut end = s.len().min(max);
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

/// A game's id part: small letters and digits only (`Far Cry New Dawn` is
/// `farcrynewdawn`). `None` when it has neither.
pub fn game_part(calls_itself: &str) -> Option<String> {
    let part: String = clip(calls_itself, LONGEST_GAME).chars().filter(char::is_ascii_alphanumeric).collect();
    (!part.is_empty()).then(|| part.to_ascii_lowercase())
}

/// A name's id part: small letters, digits and `_`, anything else one `_`
/// (`SDKL_BloodSplatter` is `sdkl_bloodsplatter`).
pub fn name_part(name: &str) -> Option<String> {
    let mut part = String::with_capacity(name.len());
    for c in clip(name, LONGEST_NAME).chars() {
        if c.is_ascii_alphanumeric() {
            part.push(c.to_ascii_lowercase());
        } else if !part.ends_with('_') {
            part.push('_');
        }
    }
    let part = part.trim_matches('_');
    (!part.is_empty()).then(|| part.to_string())
}

/// A label for a name, from its words without the game's mark in front
/// (`FC6_MenuMain` is `Menu main`, `SDKL_PulseRed` `Pulse red`).
pub fn label(name: &str) -> String {
    let rest = match name.split_once('_') {
        // A mark is short and in capitals and digits.
        Some((mark, rest)) if mark.len() <= 6 && mark.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit()) && !rest.is_empty() => rest,
        _ => name,
    };
    let words = split_words(rest);
    let text = words.join(" ");
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => name.to_string(),
    }
}

/// A title for a game that gave none: its words (`TheDivision2` is `The Division 2`).
pub fn title(calls_itself: &str) -> String {
    let words = split_words(calls_itself);
    if words.is_empty() {
        return calls_itself.to_string();
    }
    let cap = |w: &String| {
        let mut c = w.chars();
        c.next().map(|f| f.to_uppercase().chain(c).collect::<String>()).unwrap_or_default()
    };
    // Games that call themselves in capitals keep them.
    if calls_itself.chars().all(|c| !c.is_lowercase()) {
        return calls_itself.trim().to_string();
    }
    words.iter().map(cap).collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_become_ids_of_small_letters_digits_and_lines() {
        assert_eq!(game_part("FarCry6").as_deref(), Some("farcry6"));
        assert_eq!(game_part("Far Cry New Dawn").as_deref(), Some("farcrynewdawn"));
        assert_eq!(game_part("PHOGS!").as_deref(), Some("phogs"));
        assert_eq!(game_part("ÄÖ !"), None);
        assert_eq!(name_part("SDKL_BloodSplatter").as_deref(), Some("sdkl_bloodsplatter"));
        assert_eq!(name_part("  a--b  c ").as_deref(), Some("a_b_c"));
        assert_eq!(name_part("__"), None);
    }

    #[test]
    fn what_a_game_sends_is_checked_before_it_is_kept() {
        assert_eq!(checked(" FC6_Spotted\n", LONGEST_NAME).as_deref(), Some("FC6_Spotted"));
        assert_eq!(checked("\u{1b}[31mRed", LONGEST_NAME).as_deref(), Some("[31mRed"));
        assert_eq!(checked("é", LONGEST_NAME), None);
        let long = "é".repeat(100);
        assert_eq!(checked(&format!("a{long}"), LONGEST_NAME).map(|s| s.len()), Some(63));
    }

    #[test]
    fn labels_leave_the_games_mark_out() {
        assert_eq!(label("FC6_MenuMain"), "Menu main");
        assert_eq!(label("SDKL_PulseRed"), "Pulse red");
        assert_eq!(label("KILL"), "Kill");
        assert_eq!(label("Scene_snow"), "Scene snow");
        assert_eq!(title("TheDivision2"), "The Division 2");
        assert_eq!(title("CSGO"), "CSGO");
    }
}
