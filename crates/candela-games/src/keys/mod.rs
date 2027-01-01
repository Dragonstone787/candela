//! A game's keys, read from the file the game keeps its key bindings in, for the
//! Keybinds page's Games tab (docs/design/game-keybinds.md). Only reading: nothing here
//! writes, and nothing touches the disk at all. The service finds the file and hands
//! its bytes in; what comes out is each action with its keys.
//!
//! - A game is described by data: one JSON file each, built in ([`builtin`]), with
//!   where its file is, which reader reads it, how the file names keys, and words for
//!   its actions and groups ([`Description`], `describe.rs`).
//! - A reader for each kind of file (`format`): text in, actions with the keys as the
//!   file names them out. `blk` (War Thunder), `sc_actionmaps` (Star Citizen),
//!   `elite_binds` (Elite Dangerous) and `lines` (`name:value` and `name=value`:
//!   Minecraft, Factorio). The XML of two of them goes through a small reader of our
//!   own (`xml.rs`) that refuses what XML can do besides elements and attributes.
//! - Then the names become places, as browsers name them (`KeyJ`, `ControlLeft`;
//!   [`candela_core::keys::places`]): by the description's table where the file names
//!   a key by its place, by a keyboard layout where it names the letter on it
//!   ([`Letters`]). A name Candela doesn't know is never guessed: it is shown as it
//!   stands and counted in [`GameKeys::unknown`].
//! - A file that holds only what the player changed is [`GameKeys::complete`] only
//!   where the description has every default for the preset the file builds on. The
//!   defaults come from the tables of the facts document
//!   (docs/protocols/game-key-files.md), never from a game's packed files.
//!
//! What a key does in a game isn't judged: no clashes inside a game are looked for.

mod blk;
mod describe;
mod elite;
mod layouts;
mod lines;
mod read;
mod sc;
mod xml;

pub use describe::{Account, Description, FOLDER_VARIABLES, FilePattern, Format, Group, Holds, Pick, Record, Root, builtin, by_id, check_description, is_name};
pub use layouts::Letters;

use serde::Serialize;

/// The largest file read, in bytes.
pub const MAX_FILE: u64 = 4 << 20;

// How much one file may hold, by what the games' real files hold (the facts document's
// counts, docs/protocols/game-key-files.md): at least ten times the most seen, so a file
// a game wrote is never refused, and a file made to fill the memory is.

/// Actions in one file. The most seen: 345 (Star Citizen), about 270 (Elite), 234 key
/// lines (a Minecraft modpack), 209 (Factorio).
pub const MAX_ACTIONS: usize = 5000;
/// Bindings of one action. The most seen: 4 (War Thunder's block four times; Factorio's
/// four lines of a control; Star Citizen's rebind per device).
pub const MAX_BINDINGS: usize = 40;
/// Parts of one binding. The most seen: 5 (Elite: three modifiers, the key and "held").
pub const MAX_PARTS: usize = 50;
/// The longest action id, action name or words of a binding in an answer, in
/// characters; longer ones are cut. The longest seen: about 60.
pub const MAX_TEXT: usize = 100;
/// The longest error text in an answer, in characters.
const MAX_ERROR: usize = 200;
/// The longest name from a file quoted in an error, in characters.
const MAX_QUOTED: usize = 40;

/// What was read from a game's file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct GameKeys {
    /// Every action of the game is there with what it has now: the file holds them
    /// all (and doesn't end in the middle of a line, as a file cut off does), or the
    /// description has every default the file doesn't.
    pub complete: bool,
    /// What the file builds on, where it says (War Thunder's `keyboard_shooter_ver3`).
    pub preset: Option<String>,
    /// The keyboard layout the file names (`de-DE`), where it does.
    pub layout: Option<String>,
    /// The groups, in the order to show them: those the description names that have an
    /// action here.
    pub groups: Vec<Group>,
    /// In the file's order within each group.
    pub actions: Vec<Action>,
    /// How many different names of keys Candela didn't know (shown as they stand).
    pub unknown: usize,
    /// Those names, for `candela keys check`.
    #[serde(skip)]
    pub unknown_names: Vec<String>,
}

/// One action of the game and what it is bound to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Action {
    /// As the file names it (`ID_BAILOUT`).
    pub id: String,
    /// From the description, else the id tidied ([`tidy`]).
    pub name: String,
    /// One of the groups' ids.
    pub group: Option<String>,
    /// The player set it; `false` for a default, and where the file doesn't tell.
    pub changed: bool,
    /// Each a set of keys held together; none: the action has no key.
    pub bindings: Vec<Binding>,
    /// A shorter name, for a drawn key where the name doesn't fit ("Gas").
    #[serde(skip_serializing_if = "Option::is_none")]
    pub short: Option<String>,
}

/// Parts held together. Any of them may be a key: War Thunder has Alt and Ctrl, Star
/// Citizen U and Shift.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct Binding {
    pub parts: Vec<Part>,
}

/// One part of a binding.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Part {
    /// A key by its place, as browsers name it (`KeyJ`).
    Key(&'static str),
    /// A mouse button: `left`, `right`, `middle`, `back`, `forward`, `wheel_up`,
    /// `wheel_down`, `wheel_left`, `wheel_right`, or `button4` and up: by its number,
    /// for a button nobody can place (docs/protocols/game-mouse-buttons.md).
    Mouse(String),
    /// Anything else, in words to show: a stick's button, or a key name Candela
    /// doesn't know.
    Other(String),
    /// A stick's or pad's button by its number on the device, 1 first; `device` is its
    /// name, empty where the file doesn't say. The page says it in its own words.
    Stick { device: String, button: u32 },
    /// A stick's axis, by the game's number.
    StickAxis(u32),
    /// A mouse axis, by the game's number.
    MouseAxis(u32),
    /// A key by the game's own number, which Candela can't place.
    Code(u32),
}

impl Part {
    /// What isn't a key or a mouse button, in English words (the page has its own):
    /// "Joystick, button 3", "Key 250". `None` for a key and a mouse button.
    pub fn english(&self) -> Option<String> {
        Some(match self {
            Part::Key(_) | Part::Mouse(_) => return None,
            Part::Other(w) => w.clone(),
            Part::Stick { device, button } if device.is_empty() => format!("Joystick, button {button}"),
            Part::Stick { device, button } => format!("{device}, button {button}"),
            Part::StickAxis(n) => format!("Joystick axis {n}"),
            Part::MouseAxis(n) => format!("Mouse axis {n}"),
            Part::Code(n) => format!("Key {n}"),
        })
    }
}

/// Why a file wasn't understood: in English, with the line where it is known.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct KeysError {
    pub text: String,
    pub line: Option<usize>,
}

impl KeysError {
    /// An error; a text longer than an answer takes is cut.
    pub(crate) fn new(text: impl Into<String>, line: Option<usize>) -> Self {
        KeysError { text: cut(&text.into(), MAX_ERROR), line }
    }
}

/// `text`, cut to `max` characters (the last one then `…`).
pub(crate) fn cut(text: &str, max: usize) -> String {
    match text.char_indices().nth(max.saturating_sub(1)) {
        Some((i, _)) if text[i..].chars().nth(1).is_some() => format!("{}…", &text[..i]),
        _ => text.to_string(),
    }
}

/// A name taken from a file, to quote in an error: cut, without control characters.
pub(crate) fn quoted(name: &str) -> String {
    let clean: String = name.chars().take(MAX_QUOTED + 1).map(|c| if c.is_control() { ' ' } else { c }).collect();
    cut(&clean, MAX_QUOTED)
}

impl std::fmt::Display for KeysError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.line {
            Some(line) => write!(f, "line {line}: {}", self.text),
            None => f.write_str(&self.text),
        }
    }
}

/// Reads a game's file as `desc` describes it. Letters (where the file names them
/// and no layout) are placed by `in_use`, the keyboard layout in use.
pub fn read(desc: &Description, bytes: &[u8], in_use: &Letters) -> Result<GameKeys, KeysError> {
    read::read(desc, bytes, in_use)
}

/// What a description's account file names, and whether its lines all agree (see
/// [`describe::Account`]): War Thunder's account number (`uid:i64=…` in `lastlogin.blk`,
/// digits only), Elite's preset (line 2 of `StartPreset.4.start`, a plain name). It picks
/// whose file counts; it is never shown.
pub fn account_in(text: &str, account: &describe::Account) -> Option<(String, bool)> {
    if let Some(setting) = &account.setting {
        return blk::number_of(text, setting).map(|n| (n, true));
    }
    let lines: Vec<&str> = text.strip_prefix('\u{feff}').unwrap_or(text).lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let word = lines.get(account.line?.checked_sub(1)?).copied().filter(|w| describe::is_name(w))?;
    let agree = lines.iter().all(|l| l.eq_ignore_ascii_case(word));
    Some((word.to_string(), agree))
}

/// The mouse buttons as the API names them; `button4` and up besides.
pub const MOUSE_BUTTONS: [&str; 9] =
    ["left", "right", "middle", "back", "forward", "wheel_up", "wheel_down", "wheel_left", "wheel_right"];

/// Whether `name` is a mouse button as the API names them.
pub fn is_mouse_button(name: &str) -> bool {
    MOUSE_BUTTONS.contains(&name)
        || name.strip_prefix("button").and_then(|n| n.parse::<u32>().ok()).is_some_and(|n| (4..=32).contains(&n))
            && !name["button".len()..].starts_with('0')
}

/// The place named `code`, as [`candela_core::keys::places`] has it.
pub fn place(code: &str) -> Option<&'static str> {
    candela_core::keys::places().find(|p| *p == code)
}

/// An action's id made readable: the description's prefixes dropped, the words split
/// at `_`, `.`, `-` and where a capital follows a small letter, the first word
/// capitalised: `v_toggle_scan_mode` gives "Toggle scan mode", `LandingGearToggle`
/// "Landing gear toggle".
pub fn tidy(id: &str, strip: &[String]) -> String {
    let mut rest = id;
    for prefix in strip {
        if let Some(r) = rest.strip_prefix(prefix.as_str()).filter(|r| !r.is_empty()) {
            rest = r;
            break;
        }
    }
    let mut words: Vec<String> = Vec::new();
    let mut word = String::new();
    let mut last: Option<char> = None;
    for c in rest.chars() {
        if matches!(c, '_' | '.' | '-' | ' ') {
            if !word.is_empty() {
                words.push(std::mem::take(&mut word));
            }
        } else {
            if c.is_uppercase() && last.is_some_and(|l| l.is_lowercase() || l.is_ascii_digit()) && !word.is_empty() {
                words.push(std::mem::take(&mut word));
            }
            word.push(c);
        }
        last = Some(c);
    }
    if !word.is_empty() {
        words.push(word);
    }
    // An id in capitals throughout has no short words in capitals of their own; a
    // mixed one keeps them (`UseFSD`).
    let shouting = !rest.chars().any(char::is_lowercase);
    let mut out = words
        .iter()
        .map(|w| {
            let capitals = w.chars().all(|c| c.is_uppercase() || c.is_ascii_digit());
            if capitals && (shouting || w.chars().count() > 3) { w.to_lowercase() } else { w.clone() }
        })
        .map(|w| if w.chars().count() > 1 && w.chars().next().is_some_and(char::is_uppercase) && w.chars().skip(1).all(|c| !c.is_uppercase()) { w.to_lowercase() } else { w })
        .collect::<Vec<_>>()
        .join(" ");
    if let Some(first) = out.chars().next() {
        let upper: String = first.to_uppercase().collect();
        out.replace_range(..first.len_utf8(), &upper);
    }
    if out.is_empty() { id.to_string() } else { out }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_tidied_into_words() {
        let strip = vec!["v_".to_string(), "ID_".to_string(), "key.".to_string()];
        assert_eq!(tidy("v_toggle_scan_mode", &strip), "Toggle scan mode");
        assert_eq!(tidy("ID_BAILOUT", &strip), "Bailout");
        assert_eq!(tidy("ID_FIRE_MGUNS", &strip), "Fire mguns");
        assert_eq!(tidy("ID_SOMETHING_NEW_SHIP", &strip), "Something new ship");
        assert_eq!(tidy("LandingGearToggle", &strip), "Landing gear toggle");
        assert_eq!(tidy("key.forward", &strip), "Forward");
        assert_eq!(tidy("toggle-map", &[]), "Toggle map");
        assert_eq!(tidy("UseFSD", &[]), "Use FSD");
        assert_eq!(tidy("v_", &strip), "V", "a prefix alone stays");
        assert_eq!(tidy("___", &[]), "___");
    }

    #[test]
    fn long_texts_are_cut() {
        assert_eq!(cut("abc", 3), "abc");
        assert_eq!(cut("abcd", 3), "ab…");
        assert_eq!(cut("äöüß", 3), "äö…");
        assert_eq!(cut("", 3), "");
        assert_eq!(quoted(&"x".repeat(1000)).chars().count(), 40);
        assert_eq!(quoted("a\nb"), "a b");
        assert_eq!(KeysError::new("y".repeat(500), None).text.chars().count(), 200);
    }

    #[test]
    fn mouse_buttons_are_named_as_the_api_names_them() {
        for yes in ["left", "wheel_down", "button4", "button5", "button6", "button12"] {
            assert!(is_mouse_button(yes), "{yes}");
        }
        for no in ["button3", "button1", "button06", "button", "Left", "button99", "wheel"] {
            assert!(!is_mouse_button(no), "{no}");
        }
    }
}
