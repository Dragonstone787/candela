//! War Thunder's `machine.blk` (and an exported controls file): Gaijin's BLK format in
//! its text form (docs/protocols/game-key-files.md, "War Thunder").
//!
//! A block is `name{ … }`, a parameter `name:type=value`, several on one line when each
//! ends with `;`. `//` and `/* */` are comments. Names repeat and their order counts, so
//! a block is an ordered list. An `include` (another file) and the directives that
//! change what came before (`@delete:` and the like) are refused, as is the packed form.
//!
//! The keys are in `controls{ hotkeys{ … } }`: every block in `hotkeys` is one binding
//! of the action it is named after, its `keyboardKey`, `mouseButton` and `joyButton`
//! lines held together; an empty one takes the preset's keys away. The file holds only
//! the actions that differ from the preset `basePresetPaths` names, and an action in it
//! has exactly the file's bindings. A key is a DirectInput code, `Key 57` to the
//! description; a mouse button `Mouse 0`; a stick's button is named by the device it
//! belongs to (`deviceMapping`).

use super::read::{Raw, RawAction, RawPart, too_many_actions};
use super::{KeysError, MAX_ACTIONS, Part, quoted};
use std::collections::{HashMap, HashSet};

/// How deep blocks may stand in each other. `machine.blk` is four deep.
const MAX_DEPTH: usize = 32;
/// Blocks and settings in one file. The largest `machine.blk` seen is 82 KB: at one
/// setting in each line of 12 bytes or more, under 7,000.
const MAX_ITEMS: usize = 100_000;
/// Sticks and pads in `deviceMapping`; each binding's stick button is looked up among
/// them. A player has a few; Star Citizen's files name eight at most.
const MAX_DEVICES: usize = 100;
/// The oldest version of the controls the game reads.
const OLDEST_CONTROLS: i64 = 5;

/// A block: its name, the line it starts on, and what it holds in order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Block {
    pub name: String,
    pub line: usize,
    pub items: Vec<Item>,
}

/// A parameter (its name, type and value as written, text unquoted) or a block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Item {
    Param { name: String, ty: String, value: String, line: usize },
    Block(Block),
}

impl Block {
    fn blocks(&self) -> impl Iterator<Item = &Block> {
        self.items.iter().filter_map(|i| match i {
            Item::Block(b) => Some(b),
            Item::Param { .. } => None,
        })
    }

    fn block(&self, name: &str) -> Option<&Block> {
        self.blocks().find(|b| b.name == name)
    }

    fn params(&self, name: &'static str) -> impl Iterator<Item = (&str, usize)> + '_ {
        self.items.iter().filter_map(move |i| match i {
            Item::Param { name: n, value, line, .. } if n == name => Some((value.as_str(), *line)),
            _ => None,
        })
    }

    fn param(&self, name: &'static str) -> Option<&str> {
        self.params(name).next().map(|(v, _)| v)
    }

    fn number(&self, name: &'static str) -> Option<i64> {
        self.param(name)?.trim().parse().ok()
    }
}

/// Reads a whole text BLK file: its top level as a block without a name.
pub(crate) fn parse(text: &str) -> Result<Block, KeysError> {
    let mut p = Parser { s: text.as_bytes(), at: 0, line: 1, items: 0 };
    let mut top = Block { name: String::new(), line: 1, items: Vec::new() };
    p.items(&mut top, 0)?;
    Ok(top)
}

struct Parser<'a> {
    s: &'a [u8],
    at: usize,
    line: usize,
    /// Blocks and settings read so far.
    items: usize,
}

fn is_name_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_'
}

fn is_name(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

impl Parser<'_> {
    fn peek(&self) -> Option<u8> {
        self.s.get(self.at).copied()
    }

    fn bump(&mut self) -> Option<u8> {
        let b = self.peek()?;
        self.at += 1;
        if b == b'\n' {
            self.line += 1;
        }
        Some(b)
    }

    fn error(&self, text: &str) -> KeysError {
        KeysError::new(text, Some(self.line))
    }

    fn cut(&self, what: &str) -> KeysError {
        KeysError::new(format!("The file ends in the middle of {what}."), Some(self.line))
    }

    /// Space, line ends, `;` between parameters, and comments.
    fn skip_space(&mut self) -> Result<(), KeysError> {
        loop {
            match (self.peek(), self.s.get(self.at + 1).copied()) {
                (Some(b' ' | b'\t' | b'\r' | b'\n' | b';'), _) => {
                    self.bump();
                }
                (Some(b'/'), Some(b'/')) => {
                    while self.peek().is_some_and(|b| b != b'\n') {
                        self.bump();
                    }
                }
                (Some(b'/'), Some(b'*')) => {
                    let line = self.line;
                    self.bump();
                    self.bump();
                    loop {
                        match self.bump() {
                            None => return Err(KeysError::new("The file ends in the middle of a comment.", Some(line))),
                            Some(b'*') if self.peek() == Some(b'/') => {
                                self.bump();
                                break;
                            }
                            Some(_) => {}
                        }
                    }
                }
                _ => return Ok(()),
            }
        }
    }

    fn name(&mut self) -> String {
        let start = self.at;
        while self.peek().is_some_and(is_name) {
            self.bump();
        }
        String::from_utf8_lossy(&self.s[start..self.at]).into_owned()
    }

    /// The items of `block` up to its `}` (or the file's end, at the top).
    fn items(&mut self, block: &mut Block, depth: usize) -> Result<(), KeysError> {
        loop {
            self.skip_space()?;
            let Some(b) = self.peek() else {
                if depth == 0 {
                    return Ok(());
                }
                return Err(KeysError::new(
                    format!("The file ends in the middle of the block `{}` (it starts on line {}).", quoted(&block.name), block.line),
                    Some(self.line),
                ));
            };
            if b == b'}' {
                if depth == 0 {
                    return Err(self.error("A `}` closes no block."));
                }
                self.bump();
                return Ok(());
            }
            if b == b'@' {
                return Err(self.error("The file has a directive (`@`), which Candela doesn't read."));
            }
            if b == b'"' || b == b'\'' {
                return Err(self.error("A name in quotes, which Candela doesn't read."));
            }
            if !is_name_start(b) {
                return Err(self.error("Something that is neither a block nor a setting."));
            }
            self.items += 1;
            if self.items > MAX_ITEMS {
                return Err(self.error(&format!("The file holds more than {MAX_ITEMS} blocks and settings.")));
            }
            let line = self.line;
            let name = self.name();
            // Between a block's name and its `{` there may be space.
            let after = self.at;
            let after_line = self.line;
            while matches!(self.peek(), Some(b' ' | b'\t')) {
                self.bump();
            }
            match self.peek() {
                Some(b'{') => {
                    if depth + 1 >= MAX_DEPTH {
                        return Err(self.error("Blocks stand too deep in each other."));
                    }
                    self.bump();
                    let mut inner = Block { name, line, items: Vec::new() };
                    self.items(&mut inner, depth + 1)?;
                    block.items.push(Item::Block(inner));
                }
                Some(b':') => {
                    self.bump();
                    let ty = self.name();
                    if self.peek() == Some(b'[') {
                        // An array type, `t[]`.
                        self.bump();
                        if self.bump() != Some(b']') {
                            return Err(self.error("A setting of a type Candela doesn't know."));
                        }
                    }
                    if ty.is_empty() {
                        return Err(self.error("A setting without its type."));
                    }
                    while matches!(self.peek(), Some(b' ' | b'\t')) {
                        self.bump();
                    }
                    if self.bump() != Some(b'=') {
                        return Err(if self.peek().is_none() { self.cut("a setting") } else { self.error("A setting without `=`.") });
                    }
                    let value = self.value()?;
                    block.items.push(Item::Param { name, ty, value, line });
                }
                _ if name == "include" => return Err(self.error("The file includes another, which Candela doesn't read.")),
                None => return Err(self.cut("a setting")),
                _ => {
                    self.at = after;
                    self.line = after_line;
                    return Err(self.error("A name that is neither a block nor a setting."));
                }
            }
        }
    }

    /// A value up to the end of its line, a `;` or a `}`: text without its quotes and
    /// with its escapes read; brackets (matrices, arrays) taken whole.
    fn value(&mut self) -> Result<String, KeysError> {
        while matches!(self.peek(), Some(b' ' | b'\t')) {
            self.bump();
        }
        let mut out: Vec<u8> = Vec::new();
        if let Some(q @ (b'"' | b'\'')) = self.peek() {
            let line = self.line;
            self.bump();
            loop {
                match self.bump() {
                    None => return Err(KeysError::new("The file ends in the middle of a text.", Some(line))),
                    Some(b) if b == q => break,
                    Some(b'~') => match self.bump() {
                        Some(b'n') => out.push(b'\n'),
                        Some(b'r') => out.push(b'\r'),
                        Some(b't') => out.push(b'\t'),
                        Some(b) => out.push(b),
                        None => return Err(KeysError::new("The file ends in the middle of a text.", Some(line))),
                    },
                    Some(b) => out.push(b),
                }
            }
            return Ok(String::from_utf8_lossy(&out).into_owned());
        }
        let mut depth = 0usize;
        while let Some(b) = self.peek() {
            match b {
                b'[' => depth += 1,
                b']' => depth = depth.saturating_sub(1),
                b'\n' | b';' | b'}' if depth == 0 => break,
                b'\n' if depth > 0 => {}
                b'/' if depth == 0 && matches!(self.s.get(self.at + 1), Some(b'/' | b'*')) => break,
                _ => {}
            }
            out.push(b);
            self.bump();
        }
        if depth > 0 {
            return Err(self.cut("a value in brackets"));
        }
        Ok(String::from_utf8_lossy(&out).trim().to_string())
    }
}

/// The number of a top-level setting that is all digits (`uid:i64=…` in
/// `lastlogin.blk`): `None` for anything else.
pub(crate) fn number_of(text: &str, name: &str) -> Option<String> {
    let top = parse(text).ok()?;
    top.items.iter().find_map(|i| match i {
        Item::Param { name: n, value, .. } if n == name && !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit()) => {
            Some(value.clone())
        }
        _ => None,
    })
}

/// The keys of a `machine.blk` or an exported controls file.
pub(crate) fn read(text: &str) -> Result<Raw, KeysError> {
    if !text.trim_start().as_bytes().first().is_some_and(|b| b.is_ascii_alphabetic()) {
        return Err(KeysError::new("The file is in the game's packed form, which Candela doesn't read.", None));
    }
    let top = parse(text)?;
    let controls = top
        .block("controls")
        .or_else(|| top.block("content").and_then(|c| c.block("controls")))
        .ok_or_else(|| KeysError::new("The file has no controls.", None))?;
    match controls.number("version") {
        Some(v) if v >= OLDEST_CONTROLS => {}
        Some(v) => {
            return Err(KeysError::new(format!("The controls are of version {v}, which the game no longer reads."), Some(controls.line)));
        }
        None => return Err(KeysError::new("The controls don't say their version.", Some(controls.line))),
    }
    let preset = controls.block("basePresetPaths").and_then(|b| b.param("default")).map(preset_name).filter(|p| !p.is_empty());
    let devices: Vec<Joystick> = match controls.block("deviceMapping") {
        Some(m) => {
            let sticks: Vec<&Block> = m.blocks().filter(|b| b.name == "joystick").collect();
            if let Some(b) = sticks.get(MAX_DEVICES) {
                return Err(KeysError::new(format!("The file names more than {MAX_DEVICES} sticks and pads."), Some(b.line)));
            }
            sticks.into_iter().map(Joystick::of).collect()
        }
        None => Vec::new(),
    };

    let mut raw = Raw { preset, actions: Vec::new(), ..Default::default() };
    // Where each action is in `raw.actions`.
    let mut at: HashMap<&str, usize> = HashMap::new();
    if let Some(hotkeys) = controls.block("hotkeys") {
        for b in hotkeys.blocks() {
            let mut parts: Vec<RawPart> = Vec::new();
            for item in &b.items {
                let Item::Param { name, value, .. } = item else { continue };
                let Ok(n) = value.trim().parse::<i64>() else { continue };
                match name.as_str() {
                    "keyboardKey" => parts.push(u32::try_from(n).map_or_else(|_| RawPart::Name(format!("Key {n}")), RawPart::KeyNumber)),
                    "mouseButton" => parts.push(RawPart::Name(format!("Mouse {n}"))),
                    "joyButton" => parts.push(RawPart::Part(joy_button(&devices, n))),
                    // `gesture`, `activationType` and the like: not a part.
                    _ => {}
                }
            }
            let i = match at.get(b.name.as_str()) {
                Some(&i) => i,
                None => {
                    if raw.actions.len() >= MAX_ACTIONS {
                        return Err(too_many_actions(b.line));
                    }
                    at.insert(&b.name, raw.actions.len());
                    raw.actions.push(RawAction { id: b.name.clone(), changed: Some(true), line: b.line, ..Default::default() });
                    raw.actions.len() - 1
                }
            };
            let action = &mut raw.actions[i];
            // An empty block beside others adds nothing; alone it takes the keys away.
            if !parts.is_empty() {
                action.bindings.push(parts);
            }
        }
    }
    let mut taken: HashSet<&str> = at.keys().copied().collect();
    if let Some(axes) = controls.block("axes") {
        for b in axes.blocks() {
            // An axis is listed for its tuning too: only one with its own stick or mouse
            // axis in the file says what it is bound to.
            let stick = b.number("axisId").filter(|n| *n >= 0);
            let mouse = b.number("mouseAxisId").filter(|n| *n >= 0);
            let mut bindings: Vec<Vec<RawPart>> = Vec::new();
            if let Some(n) = stick {
                bindings.push(vec![RawPart::Part(Part::StickAxis(u32::try_from(n).unwrap_or(u32::MAX)))]);
            }
            if let Some(n) = mouse {
                bindings.push(vec![RawPart::Part(Part::MouseAxis(u32::try_from(n).unwrap_or(u32::MAX)))]);
            }
            if !bindings.is_empty() && taken.insert(&b.name) {
                if raw.actions.len() >= MAX_ACTIONS {
                    return Err(too_many_actions(b.line));
                }
                raw.actions.push(RawAction { id: b.name.clone(), changed: Some(true), bindings, line: b.line, ..Default::default() });
            }
        }
    }
    Ok(raw)
}

/// A preset as the API names it: `config/hotkeys/hotkey.keyboard_shooter_ver3.blk`
/// gives `keyboard_shooter_ver3`.
fn preset_name(path: &str) -> String {
    let p = path.trim();
    let p = p.strip_prefix("wt/").unwrap_or(p);
    let p = p.strip_prefix("config/hotkeys/").unwrap_or(p);
    let p = p.strip_prefix("hotkey.").unwrap_or(p);
    p.strip_suffix(".blk").unwrap_or(p).to_string()
}

/// A stick or pad the game has seen, and the numbers of its buttons.
struct Joystick {
    name: String,
    offset: i64,
    count: i64,
}

impl Joystick {
    fn of(b: &Block) -> Joystick {
        let name: String = b.param("name").unwrap_or_default().chars().filter(|c| !c.is_control()).take(60).collect();
        Joystick { name: name.trim().to_string(), offset: b.number("buttonsOffset").unwrap_or(0), count: b.number("buttonsCount").unwrap_or(0) }
    }
}

/// A stick's button: the device it belongs to (its name, '' where the file names none)
/// and its own number, 1 first.
fn joy_button(devices: &[Joystick], n: i64) -> Part {
    let (device, number) = match devices.iter().find(|d| d.offset <= n && n < d.offset.saturating_add(d.count)) {
        Some(d) => (d.name.clone(), n - d.offset + 1),
        None => (String::new(), n.saturating_add(1)),
    };
    Part::Stick { device, button: u32::try_from(number).unwrap_or(u32::MAX) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_and_settings_are_read_in_order() {
        let text = "version:i=9\r\ncontent{\r\n  a:t=\"x ~\"y~\" z\"; b:i=2\r\n  c:t=word\r\n  /* a\r\n comment */ d:r=1.5 // the rest\r\n  m:m=[[1, 0] [0, 1]]\r\n  e{}\r\n  e{ f:b=yes }\r\n}\r\n";
        let top = parse(text).unwrap();
        assert_eq!(top.number("version"), Some(9));
        let content = top.block("content").unwrap();
        assert_eq!(content.param("a"), Some("x \"y\" z"));
        assert_eq!(content.number("b"), Some(2));
        assert_eq!(content.param("c"), Some("word"));
        assert_eq!(content.param("d"), Some("1.5"));
        assert_eq!(content.param("m"), Some("[[1, 0] [0, 1]]"));
        let es: Vec<&Block> = content.blocks().filter(|b| b.name == "e").collect();
        assert_eq!((es.len(), es[0].items.len(), es[1].param("f")), (2, 0, Some("yes")));
        assert_eq!(content.line, 2);
    }

    #[test]
    fn what_changes_other_files_or_blocks_is_refused() {
        for (text, why) in [
            ("include \"other.blk\"\n", "includes another"),
            ("a{\n  @delete:b{}\n}\n", "directive"),
            ("a{\n", "ends in the middle of the block `a`"),
            ("a:t=\"open\n", "ends in the middle of a text"),
            ("}\n", "closes no block"),
            ("a:i x\n", "without `=`"),
            ("a=1\n", "neither a block nor a setting"),
            ("/* never closed", "middle of a comment"),
        ] {
            let e = parse(text).unwrap_err();
            assert!(e.text.contains(why), "{text:?}: {e}");
        }
    }

    #[test]
    fn the_account_is_a_number_or_nothing() {
        assert_eq!(number_of("uid:i64=123456\n", "uid").as_deref(), Some("123456"));
        assert_eq!(number_of("uid:t=\"../x\"\n", "uid"), None);
        assert_eq!(number_of("other:i=1\n", "uid"), None);
        assert_eq!(number_of("\0\0", "uid"), None);
    }

    #[test]
    fn presets_are_named_without_their_folder() {
        assert_eq!(preset_name("config/hotkeys/hotkey.keyboard_shooter_ver3.blk"), "keyboard_shooter_ver3");
        assert_eq!(preset_name("wt/config/hotkeys/hotkey.keyboard_ver1.blk"), "keyboard_ver1");
        assert_eq!(preset_name("other.blk"), "other");
    }
}
