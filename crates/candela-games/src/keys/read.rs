//! From a file's bytes to [`GameKeys`]: the reader of the description's format gives the
//! actions with keys as the file names them ([`Raw`]); here the names become places,
//! actions get their words and groups, and the defaults fill in what a file of changes
//! leaves out.

use super::describe::{Description, Format, Holds, KeysBy, Target, target};
use super::layouts::Letters;
use super::{Action, Binding, GameKeys, Group, KeysError, MAX_ACTIONS, MAX_BINDINGS, MAX_FILE, MAX_PARTS, MAX_TEXT, Part, cut};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// What a reader found, keys still named as in the file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Raw {
    pub preset: Option<String>,
    pub layout: Option<String>,
    pub actions: Vec<RawAction>,
    /// Not all of the file could be taken: it ends in the middle of a line (cut off), or
    /// a key's line was passed over. Then actions may be missing.
    pub incomplete: bool,
}

/// One action as the file has it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct RawAction {
    pub id: String,
    /// The part of the file it stands in (an action map), for its group.
    pub section: Option<String>,
    /// Whether the player set it; `None` where the file doesn't tell.
    pub changed: Option<bool>,
    pub bindings: Vec<Vec<RawPart>>,
    /// Where the file binds by device (Star Citizen): the devices it says something
    /// about for this action. Their defaults give way; the others' stay.
    pub devices: Option<BTreeSet<Device>>,
    /// The line it starts on, for an error; 0 where not known.
    pub line: usize,
}

impl RawAction {
    fn line(&self) -> Option<usize> {
        (self.line > 0).then_some(self.line)
    }
}

/// The error for a file with more actions than [`MAX_ACTIONS`], at the line of the first
/// one too many. The readers stop there.
pub(crate) fn too_many_actions(line: usize) -> KeysError {
    KeysError::new(format!("The file holds more than {MAX_ACTIONS} actions."), (line > 0).then_some(line))
}

/// Refuses a file that holds more than a game's file does (see [`MAX_ACTIONS`]).
fn within_limits(raw: &Raw) -> Result<(), KeysError> {
    if let Some(a) = raw.actions.get(MAX_ACTIONS) {
        return Err(too_many_actions(a.line));
    }
    for a in &raw.actions {
        if a.bindings.len() > MAX_BINDINGS {
            return Err(KeysError::new(format!("An action has more than {MAX_BINDINGS} bindings."), a.line()));
        }
        if a.bindings.iter().any(|b| b.len() > MAX_PARTS) {
            return Err(KeysError::new(format!("A binding has more than {MAX_PARTS} keys held together."), a.line()));
        }
    }
    Ok(())
}

/// A preset as an answer may name it: letters, digits, `_`, `-` and `.`, 64 at most
/// (never a path, which would hold the user's name).
fn is_preset(p: &str) -> bool {
    (1..=64).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
}

/// A keyboard layout's tag (`de-DE`, `es-419`): letters, digits and `-`, 16 at most.
fn is_layout(t: &str) -> bool {
    (2..=16).contains(&t.len()) && t.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// A device a binding is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Device {
    Keyboard,
    Mouse,
    Other,
}

/// A part as the file names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum RawPart {
    /// A key or button by the file's own name, to look up in the description.
    Name(String),
    /// Words to show as they are (a stick's button), not counted as unknown.
    Words(String),
    /// A part as it is (a stick's button by its number), not counted as unknown.
    Part(Part),
    /// A key by the game's number: looked up as `Key {n}`; unknown, it stays a number.
    KeyNumber(u32),
}

/// Reads `bytes` as `desc` says.
pub(crate) fn read(desc: &Description, bytes: &[u8], in_use: &Letters) -> Result<GameKeys, KeysError> {
    if bytes.len() as u64 > MAX_FILE {
        return Err(KeysError::new(format!("The file is larger than {} MB.", MAX_FILE >> 20), None));
    }
    // Gaijin's packed form starts with no letter, and is no text.
    if desc.format == Format::Blk && !bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes).trim_ascii_start().first().is_some_and(u8::is_ascii_alphabetic) {
        return Err(KeysError::new("The file is in the game's packed form, which Candela doesn't read.", None));
    }
    let text = decode(bytes)?;
    let mut raw = match desc.format {
        Format::Lines => super::lines::read(desc, &text)?,
        Format::Blk => super::blk::read(&text)?,
        Format::ScActionmaps => super::sc::read(&text)?,
        Format::EliteBinds => super::elite::read(&text)?,
    };
    within_limits(&raw)?;
    for a in &mut raw.actions {
        if let Some(new) = desc.renamed.get(&a.id) {
            a.id.clone_from(new);
        }
    }
    // What the file says it builds on and its layout are tags; anything else is taken
    // as if the file didn't say.
    raw.preset = raw.preset.filter(|p| is_preset(p));
    raw.layout = raw.layout.filter(|l| is_layout(l));
    Ok(build(desc, raw, in_use))
}

/// The file's text: UTF-8 (with or without its mark), or UTF-16 with its mark.
fn decode(bytes: &[u8]) -> Result<String, KeysError> {
    let utf16 = |le: bool, rest: &[u8]| {
        if !rest.len().is_multiple_of(2) {
            return Err(KeysError::new("The file ends in the middle of a character.", None));
        }
        let units: Vec<u16> =
            rest.chunks_exact(2).map(|c| if le { u16::from_le_bytes([c[0], c[1]]) } else { u16::from_be_bytes([c[0], c[1]]) }).collect();
        String::from_utf16(&units).map_err(|_| KeysError::new("The file isn't text.", None))
    };
    match bytes {
        [0xFF, 0xFE, rest @ ..] => utf16(true, rest),
        [0xFE, 0xFF, rest @ ..] => utf16(false, rest),
        _ => {
            let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
            String::from_utf8(bytes.to_vec()).map_err(|e| {
                let line = bytes[..e.utf8_error().valid_up_to()].iter().filter(|&&b| b == b'\n').count() + 1;
                KeysError::new("The file isn't text in UTF-8.", Some(line))
            })
        }
    }
}

/// Names to places, words and groups, defaults.
fn build(desc: &Description, raw: Raw, in_use: &Letters) -> GameKeys {
    // The file's layout, else the description's, else the one in use.
    let layout = raw.layout.as_deref().or(desc.keys.layout.as_deref());
    let letters = Letters::for_file(layout, in_use);
    let tag = layout.or(in_use.language()).unwrap_or_default();
    let signs = desc.layouts.iter().find(|(t, _)| t.eq_ignore_ascii_case(tag)).map(|(_, table)| table);
    let mut unknown: BTreeSet<String> = BTreeSet::new();
    let mut part = |p: &RawPart| -> Part {
        match p {
            RawPart::Words(w) => Part::Other(w.clone()),
            RawPart::Part(p) => p.clone(),
            RawPart::KeyNumber(n) => {
                let name = format!("Key {n}");
                name_to_part(desc, &name, letters.as_deref(), signs).unwrap_or_else(|| {
                    unknown.insert(name);
                    Part::Code(*n)
                })
            }
            RawPart::Name(name) => match name_to_part(desc, name, letters.as_deref(), signs) {
                Some(p) => p,
                None => {
                    unknown.insert(name.clone());
                    Part::Other(name.clone())
                }
            },
        }
    };
    let defaults = match desc.holds {
        Holds::All => None,
        Holds::Changes => {
            let preset = raw.preset.as_deref();
            desc.defaults.iter().find(|d| d.preset.is_some() && d.preset.as_deref() == preset).or_else(|| desc.defaults.iter().find(|d| d.preset.is_none()))
        }
    };
    // An action twice in a file: the later one counts, in its place, as a game reading
    // the file in order would leave it. The earlier one's place is left empty.
    let mut actions: Vec<Option<Action>> = Vec::with_capacity(raw.actions.len());
    let mut seen: HashMap<&str, usize> = HashMap::with_capacity(raw.actions.len());
    for a in &raw.actions {
        if let Some(before) = seen.insert(a.id.as_str(), actions.len()) {
            actions[before] = None;
        }
        let mut bindings: Vec<Binding> =
            a.bindings.iter().map(|b| Binding { parts: b.iter().map(&mut part).collect() }).collect();
        let changed = a.changed.unwrap_or(desc.holds == Holds::Changes);
        // A file that binds by device keeps the defaults of the devices it says nothing of.
        if let (Some(devices), Some(d)) = (&a.devices, defaults)
            && let Some(default) = d.actions.get(&a.id)
        {
            for b in default_bindings(default) {
                if !b.parts.iter().any(|p| devices.contains(&device_of(p))) {
                    bindings.push(b);
                }
            }
        }
        actions.push(Some(Action {
            name: desc.name_of(&a.id),
            group: desc.group_of(&a.id, a.section.as_deref()),
            id: a.id.clone(),
            changed,
            bindings,
            short: desc.short_of(&a.id),
        }));
    }
    let mut actions: Vec<Action> = actions.into_iter().flatten().collect();
    if let Some(d) = defaults {
        for (id, default) in &d.actions {
            if !seen.contains_key(id.as_str()) {
                actions.push(Action {
                    name: desc.name_of(id),
                    group: desc.group_of(id, None),
                    id: id.clone(),
                    changed: false,
                    bindings: default_bindings(default),
                    short: desc.short_of(id),
                });
            }
        }
    }
    let shows_whole = desc.complete_with.is_empty() || raw.actions.iter().any(|a| desc.complete_with.contains(&a.id));
    let complete = !raw.incomplete
        && shows_whole
        && match desc.holds {
            Holds::All => true,
            Holds::Changes => defaults.is_some_and(|d| d.complete),
        };
    // Groups in the description's order; the actions in the file's order within each.
    let mut groups: Vec<Group> = Vec::new();
    let mut ordered: Vec<Action> = Vec::with_capacity(actions.len());
    for g in &desc.groups {
        let mine: Vec<Action> = actions.iter().filter(|a| a.group.as_deref() == Some(g.id.as_str())).cloned().collect();
        if !mine.is_empty() {
            groups.push(Group { id: g.id.clone(), name: g.name.clone() });
            ordered.extend(mine);
        }
    }
    ordered.extend(actions.into_iter().filter(|a| a.group.is_none()));
    // Texts from the file go into answers no longer than these.
    for a in &mut ordered {
        a.id = cut(&a.id, MAX_TEXT);
        a.name = cut(&a.name, MAX_TEXT);
        for p in a.bindings.iter_mut().flat_map(|b| b.parts.iter_mut()) {
            if let Part::Other(w) = p {
                *w = cut(w, MAX_TEXT);
            }
        }
    }
    let unknown_names: Vec<String> = unknown.iter().map(|n| cut(n, MAX_TEXT)).collect();
    GameKeys { complete, preset: raw.preset, layout: raw.layout, groups, actions: ordered, unknown: unknown.len(), unknown_names }
}

/// A default's bindings, as the description writes them (checked when it was loaded).
fn default_bindings(default: &[Vec<String>]) -> Vec<Binding> {
    default
        .iter()
        .map(|b| Binding {
            parts: b
                .iter()
                .filter_map(|p| match target(p).ok()? {
                    Target::Key(k) => Some(Part::Key(k)),
                    Target::Mouse(m) => Some(Part::Mouse(m)),
                    Target::Words(w) => Some(Part::Other(w)),
                })
                .collect(),
        })
        .collect()
}

/// The device a part is on.
fn device_of(p: &Part) -> Device {
    match p {
        Part::Key(_) => Device::Keyboard,
        Part::Mouse(_) => Device::Mouse,
        Part::Other(_) | Part::Stick { .. } | Part::StickAxis(_) | Part::MouseAxis(_) | Part::Code(_) => Device::Other,
    }
}

/// What a name in the file stands for: the description's table first, then, for a file
/// that names letters, the names of signs in the file's layout and the layout's key for a
/// single sign. `None`: Candela doesn't know it.
fn name_to_part(desc: &Description, name: &str, letters: Option<&Letters>, signs: Option<&BTreeMap<String, String>>) -> Option<Part> {
    let any_case = desc.keys.any_case;
    let strip = |p: &str| {
        let head = name.get(..p.len())?;
        let fits = if any_case { head.eq_ignore_ascii_case(p) } else { head == p };
        fits.then(|| &name[p.len()..])
    };
    let bare = desc.keys.prefix.as_deref().and_then(strip).unwrap_or(name);
    let look = |table: &BTreeMap<String, String>, n: &str| if any_case { table.get(&n.to_lowercase()) } else { table.get(n) }.cloned();
    let value = look(&desc.names, bare).or_else(|| look(&desc.names, name)).or_else(|| signs.and_then(|t| look(t, bare)));
    if let Some(value) = value {
        return match target(&value).ok()? {
            Target::Key(k) => Some(Part::Key(k)),
            Target::Mouse(m) => Some(Part::Mouse(m)),
            Target::Words(w) => Some(Part::Other(w)),
        };
    }
    if desc.keys.by == KeysBy::Letter {
        return letters?.place_of(bare).map(Part::Key);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_comes_in_utf8_or_utf16_with_its_mark() {
        assert_eq!(decode(b"\xEF\xBB\xBFa=b").unwrap(), "a=b");
        assert_eq!(decode(b"a=b").unwrap(), "a=b");
        assert_eq!(decode(&[0xFF, 0xFE, b'a', 0, b'=', 0, b'b', 0]).unwrap(), "a=b");
        assert_eq!(decode(&[0xFE, 0xFF, 0, b'a']).unwrap(), "a");
        assert!(decode(&[0xFF, 0xFE, b'a']).is_err(), "cut in the middle of a character");
        let e = decode(b"one\ntwo\n\xFF").unwrap_err();
        assert_eq!(e.line, Some(3));
    }
}
