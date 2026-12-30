//! Files with a line for each action, `name:value` (Minecraft's `options.txt`) or
//! `name=value` (Factorio's `config.ini`). What a value holds is the description's to
//! say ([`LinesFormat`]): which lines are actions, what stands between bindings and
//! between keys held together, how "no key" is written, which lines are more bindings of
//! another action, and which actions are used with another action's key held.

use super::describe::{Description, LinesFormat};
use super::read::{Raw, RawAction, RawPart, too_many_actions};
use super::{KeysError, MAX_ACTIONS};
use std::collections::BTreeMap;

/// The longest line read; a longer one is passed over. A key's line is far shorter (the
/// longest seen: about 80 characters); other settings may be longer (Minecraft's list of
/// resource packs).
const MAX_LINE: usize = 4096;

pub(crate) fn read(desc: &Description, text: &str) -> Result<Raw, KeysError> {
    let Some(f) = &desc.lines else { return Err(KeysError::new("The description has no options for its reader.", None)) };
    let mut raw = Raw::default();
    // Where each action is in `raw.actions`, for the lines that add bindings to it.
    let mut at: BTreeMap<String, usize> = BTreeMap::new();
    // Without a section asked for, every line counts.
    let mut in_section = f.section.is_none();
    let mut saw_section = f.section.is_none();
    let mut saw_needed = f.needs.is_none();
    for (i, line) in text.lines().enumerate() {
        let line_no = i + 1;
        if line.len() > MAX_LINE {
            // Passed over; when it is a key's, the file isn't whole for Candela.
            if in_section && is_key_line(f, line) {
                raw.incomplete = true;
            }
            continue;
        }
        let line = line.trim();
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            if let Some(want) = &f.section {
                in_section = name.trim().eq_ignore_ascii_case(want);
                saw_section |= in_section;
            }
            continue;
        }
        if line.is_empty() {
            continue;
        }
        let (body, changed) = match f.unchanged_prefix.as_deref().and_then(|p| line.strip_prefix(p)) {
            Some(rest) => (rest.trim_start(), Some(false)),
            None if f.comment.iter().any(|c| line.starts_with(c.as_str())) => continue,
            None => (line, f.unchanged_prefix.as_ref().map(|_| true)),
        };
        let Some((name, value)) = body.split_once(f.separator.as_str()) else { continue };
        let name = name.trim();
        if f.needs.as_deref().is_some_and(|n| n == name) && changed != Some(false) {
            saw_needed = true;
        }
        if !in_section {
            continue;
        }
        let id = match &f.action_prefix {
            Some(p) => match name.strip_prefix(p.as_str()) {
                Some(id) => id,
                None => continue,
            },
            None => name,
        };
        // A comment that isn't a setting (`; a note about x=y`) has spaces in its name; a
        // mod's action may have them too (`key_Open the Screen`).
        if id.is_empty() || (changed == Some(false) && id.contains(char::is_whitespace)) {
            continue;
        }
        let bindings = bindings(f, value.trim());
        // More bindings of an action: Factorio's `rotate-alternative`.
        let base = f.more.iter().find_map(|m| id.strip_suffix(m.as_str())).filter(|b| !b.is_empty());
        if let Some(base) = base
            && let Some(&i) = at.get(base)
        {
            let a = &mut raw.actions[i];
            a.bindings.extend(bindings);
            a.changed = match (a.changed, changed) {
                (Some(x), Some(y)) => Some(x || y),
                (x, y) => x.or(y),
            };
            continue;
        }
        if raw.actions.len() >= MAX_ACTIONS {
            return Err(too_many_actions(line_no));
        }
        let id = base.unwrap_or(id).to_string();
        at.insert(id.clone(), raw.actions.len());
        raw.actions.push(RawAction { id, changed, bindings, line: line_no, ..Default::default() });
    }
    if !saw_section {
        let want = f.section.as_deref().unwrap_or_default();
        return Err(KeysError::new(format!("The file has no [{want}] part."), None));
    }
    if !saw_needed {
        let need = f.needs.as_deref().unwrap_or_default();
        return Err(KeysError::new(format!("The file has no `{need}` line, so the game doesn't use it."), None));
    }
    if raw.actions.is_empty() {
        return Err(KeysError::new("The file has no key bindings.", None));
    }
    if let Some(h) = &f.held_with {
        let held: Vec<RawPart> = at.get(&h.action).and_then(|&i| raw.actions[i].bindings.first().cloned()).unwrap_or_default();
        if !held.is_empty() {
            for a in &mut raw.actions {
                if a.id.starts_with(h.prefix.as_str()) && a.id != h.action && !h.except.contains(&a.id) {
                    for b in &mut a.bindings {
                        b.splice(0..0, held.iter().cloned());
                    }
                }
            }
        }
    }
    // The games end every line, the last one too: without, the rest may be missing.
    raw.incomplete |= !text.ends_with('\n');
    Ok(raw)
}

/// Whether a line (one too long to read) is an action's, by its name: unchanged or not.
fn is_key_line(f: &LinesFormat, line: &str) -> bool {
    let line = line.trim_start();
    let body = f.unchanged_prefix.as_deref().and_then(|p| line.strip_prefix(p)).unwrap_or(line).trim_start();
    let Some((name, _)) = body.split_once(f.separator.as_str()) else { return false };
    match &f.action_prefix {
        Some(p) => name.trim().starts_with(p.as_str()),
        None => true,
    }
}

/// A value's bindings.
fn bindings(f: &LinesFormat, value: &str) -> Vec<Vec<RawPart>> {
    let alternatives: Vec<&str> = match &f.alternatives {
        Some(sep) => value.split(sep.as_str()).collect(),
        None => vec![value],
    };
    let none = |s: &str| s.is_empty() || f.none.iter().any(|n| n.eq_ignore_ascii_case(s));
    alternatives
        .into_iter()
        .filter_map(|b| {
            // A key held with it, after the key (Forge's `:CONTROL`).
            let (key, held) = match f.held.as_deref().and_then(|sep| b.split_once(sep)) {
                Some((key, held)) => (key.trim(), Some(held.trim()).filter(|h| !none(h))),
                None => (b.trim(), None),
            };
            if none(key) {
                return None;
            }
            let parts: Vec<&str> = match &f.together {
                Some(sep) => key.split(sep.as_str()).map(str::trim).collect(),
                None => vec![key],
            };
            // `+` alone between two separators is a key of its own name, not nothing.
            let mut out: Vec<RawPart> = held.map(|h| RawPart::Name(h.to_string())).into_iter().collect();
            if parts.iter().any(|p| p.is_empty()) {
                out.push(RawPart::Name(key.to_string()));
            } else {
                out.extend(parts.into_iter().map(|p| RawPart::Name(p.to_string())));
            }
            Some(out)
        })
        .collect()
}
