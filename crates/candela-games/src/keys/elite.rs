//! Elite Dangerous' `.binds` (docs/protocols/game-key-files.md, "Elite Dangerous"): XML,
//! `<Root PresetName="Custom" MajorVersion="4" MinorVersion="2">` with every element the
//! game knows as a child, its tag the action's id. A button action has `Primary` and
//! `Secondary`, an axis one `Binding`; an element with neither is a setting, not an
//! action. Each slot is a device and a key, with up to three `Modifier`s held with it.
//!
//! Keyboard keys are named by what they type in the layout of `<KeyboardLayout>`
//! (`Key_Z` is the key beside T on a German keyboard): they go to the description's
//! tables as they stand, with the layout. A stick's and a pad's buttons become words here.

use super::read::{Raw, RawAction, RawPart, too_many_actions};
use super::{KeysError, MAX_ACTIONS};
use super::xml::{self, Element};
use std::collections::BTreeSet;

pub(crate) fn read(text: &str) -> Result<Raw, KeysError> {
    let root = xml::parse(text)?;
    if !root.name.eq_ignore_ascii_case("Root") {
        return Err(KeysError::new("The file doesn't hold Elite Dangerous' key bindings.", Some(root.line)));
    }
    let mut layout: Option<String> = None;
    let mut actions: Vec<RawAction> = Vec::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    for el in root.elements() {
        if el.name.eq_ignore_ascii_case("KeyboardLayout") {
            layout = layout.or_else(|| Some(el.text().trim().to_string()).filter(|t| !t.is_empty()));
            continue;
        }
        let slots: Vec<&Element> = el.elements().filter(|c| ["Primary", "Secondary", "Binding"].iter().any(|n| c.name.eq_ignore_ascii_case(n))).collect();
        // A setting (`<MouseXMode Value="…"/>`), not an action; the game takes the first
        // element of a name where the file has two.
        if slots.is_empty() || !seen.insert(el.name.clone()) {
            continue;
        }
        if actions.len() >= MAX_ACTIONS {
            return Err(too_many_actions(el.line));
        }
        let bindings = slots.iter().filter_map(|s| slot(s)).collect();
        actions.push(RawAction { id: el.name.clone(), section: None, changed: None, bindings, devices: None, line: el.line });
    }
    Ok(Raw { layout, actions, ..Default::default() })
}

/// An attribute, its name in any case (the stock presets write `key=""` too).
fn attr<'a>(el: &'a Element, name: &str) -> Option<&'a str> {
    el.attrs.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
}

/// A slot's binding: its modifiers, its key, and "held" where it is held to be used;
/// `None` for an empty slot.
fn slot(s: &Element) -> Option<Vec<RawPart>> {
    let main = part(attr(s, "Device")?, attr(s, "Key")?)?;
    let mut parts: Vec<RawPart> =
        s.elements().filter(|m| m.name.eq_ignore_ascii_case("Modifier")).filter_map(|m| part(attr(m, "Device")?, attr(m, "Key")?)).collect();
    parts.push(main);
    let held = s.elements().any(|h| h.name.eq_ignore_ascii_case("Hold") && attr(h, "Value").is_some_and(|v| v.trim() == "1"));
    if held {
        parts.push(RawPart::Words("held".into()));
    }
    Some(parts)
}

/// One device's key; `None` for no device or no key.
fn part(device: &str, key: &str) -> Option<RawPart> {
    let (device, key) = (device.trim(), key.trim());
    if key.is_empty() || device.is_empty() || device.eq_ignore_ascii_case("{NoDevice}") {
        return None;
    }
    if device.eq_ignore_ascii_case("Keyboard") || device.eq_ignore_ascii_case("Mouse") {
        return Some(RawPart::Name(key.to_string()));
    }
    if device.eq_ignore_ascii_case("GamePad") || device.eq_ignore_ascii_case("XB360 Pad") {
        return Some(RawPart::Words(pad(key)));
    }
    Some(RawPart::Words(format!("{} {}", stick_name(device), stick_key(key))))
}

/// A stick by its USB ids (`231D0129`: "Stick 231D:0129") or the game's name for it.
fn stick_name(device: &str) -> String {
    if device.len() == 8 && device.bytes().all(|b| b.is_ascii_hexdigit()) {
        format!("Stick {}:{}", device[..4].to_ascii_uppercase(), device[4..].to_ascii_uppercase())
    } else {
        device.to_string()
    }
}

/// Strips a start in any case.
fn strip<'a>(text: &'a str, start: &str) -> Option<&'a str> {
    text.get(..start.len()).filter(|h| h.eq_ignore_ascii_case(start)).map(|_| &text[start.len()..])
}

/// A half axis' sign (`Pos_…`, `Neg_…`) and the rest.
fn half(key: &str) -> (&str, &'static str) {
    if let Some(rest) = strip(key, "Pos_") {
        (rest, " +")
    } else if let Some(rest) = strip(key, "Neg_") {
        (rest, " \u{2212}")
    } else {
        (key, "")
    }
}

/// A stick's key in words: `Joy_5` "button 5", `Joy_POV1Up` "hat 1 up", `Pos_Joy_XAxis`
/// "X axis +"; anything else as it stands.
fn stick_key(key: &str) -> String {
    let (rest, sign) = half(key);
    let Some(name) = strip(rest, "Joy_") else { return key.to_string() };
    let digits = |s: &str| !s.is_empty() && s.len() <= 4 && s.bytes().all(|b| b.is_ascii_digit());
    if digits(name) {
        return format!("button {}{sign}", name.trim_start_matches('0'));
    }
    if let Some(pov) = strip(name, "POV")
        && let Some(n) = pov.get(..1).filter(|n| digits(n))
    {
        let dir = pov[1..].to_ascii_lowercase();
        if matches!(dir.as_str(), "up" | "down" | "left" | "right") {
            return format!("hat {n} {dir}{sign}");
        }
    }
    let axis = match name.to_ascii_uppercase().as_str() {
        "XAXIS" => "X axis",
        "YAXIS" => "Y axis",
        "ZAXIS" => "Z axis",
        "RXAXIS" => "X rotation",
        "RYAXIS" => "Y rotation",
        "RZAXIS" => "Z rotation",
        "UAXIS" => "U axis",
        "VAXIS" => "V axis",
        _ => return key.to_string(),
    };
    format!("{axis}{sign}")
}

/// A pad's key in words ("Pad left bumper"). The face buttons by where they are: which
/// letter each has on a pad isn't known for sure.
fn pad(key: &str) -> String {
    const PAD: &[(&str, &str)] = &[
        ("FaceDown", "lower face button"),
        ("FaceRight", "right face button"),
        ("FaceLeft", "left face button"),
        ("FaceUp", "upper face button"),
        ("LBumper", "left bumper"),
        ("RBumper", "right bumper"),
        ("LTrigger", "left trigger"),
        ("RTrigger", "right trigger"),
        ("LThumb", "left stick button"),
        ("RThumb", "right stick button"),
        ("Back", "Back"),
        ("Start", "Start"),
        ("DPadUp", "up"),
        ("DPadDown", "down"),
        ("DPadLeft", "left"),
        ("DPadRight", "right"),
        ("LStickX", "left stick left/right"),
        ("LStickY", "left stick up/down"),
        ("RStickX", "right stick left/right"),
        ("RStickY", "right stick up/down"),
    ];
    let (rest, sign) = half(key);
    // Old files: `Pad_A` on an `XB360 Pad`.
    if let Some(old) = strip(rest, "Pad_") {
        return format!("Pad {old}{sign}");
    }
    let name = strip(rest, "GamePad_").unwrap_or(rest);
    match PAD.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)) {
        Some((_, words)) => format!("Pad {words}{sign}"),
        None => format!("Pad {key}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sticks_and_pads_are_put_in_words() {
        assert_eq!(stick_name("231d0129"), "Stick 231D:0129");
        assert_eq!(stick_name("T16000M"), "T16000M");
        assert_eq!(stick_key("Joy_5"), "button 5");
        assert_eq!(stick_key("Joy_POV2Left"), "hat 2 left");
        assert_eq!(stick_key("Pos_Joy_RZAxis"), "Z rotation +");
        assert_eq!(stick_key("Neg_Joy_UAxis"), "U axis \u{2212}");
        assert_eq!(stick_key("Joy_Something"), "Joy_Something");
        assert_eq!(stick_key("Weird"), "Weird");
        assert_eq!(pad("GamePad_LBumper"), "Pad left bumper");
        assert_eq!(pad("Pos_GamePad_LTrigger"), "Pad left trigger +");
        assert_eq!(pad("Pad_A"), "Pad A");
        assert_eq!(pad("GamePad_Odd"), "Pad GamePad_Odd");
        assert_eq!(part("{NoDevice}", ""), None);
        assert_eq!(part("Keyboard", ""), None);
        assert_eq!(part("Keyboard", "Key_G"), Some(RawPart::Name("Key_G".into())));
    }
}
