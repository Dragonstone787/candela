//! Star Citizen's `actionmaps.xml` (docs/protocols/game-key-files.md, "Star Citizen"):
//! XML that holds only what the player changed. An `action` stands in an `actionmap`,
//! and the same action name stands in several maps, so its id is the pair:
//! `spaceship_movement/v_eject`. Each `rebind` names a device and what is held on it,
//! `kb1_lalt+g`, `js1_button12`; a device with one space after it (`kb1_ `) has nothing
//! for the action, and the defaults of the other devices stay.
//!
//! Keyboard keys and the mouse (written under `kb1_` and `mo1_` alike) are left as the
//! file names them, for the description's table. A stick's and a pad's buttons become
//! words here: "Some Stick button 12", "Pad left shoulder".

use super::read::{Device, Raw, RawAction, RawPart, too_many_actions};
use super::xml::{self, Element};
use super::{KeysError, MAX_ACTIONS};
use std::collections::{BTreeMap, BTreeSet};

/// A stick's name by its instance (`js1`).
type Sticks = BTreeMap<u32, String>;

/// Reads the file in use (`ActionMaps` › `ActionProfiles` › `actionmap`) or an exported
/// layout (`ActionMaps` › `actionmap`).
pub(crate) fn read(text: &str) -> Result<Raw, KeysError> {
    let root = xml::parse(text)?;
    if !root.name.eq_ignore_ascii_case("ActionMaps") {
        return Err(KeysError::new("The file doesn't hold Star Citizen's key bindings.", Some(root.line)));
    }
    let profile = named(&root, "ActionProfiles").next().unwrap_or(&root);
    let sticks = devices(profile, "joystick");
    let mut actions: Vec<RawAction> = Vec::new();
    for map in named(profile, "actionmap") {
        let Some(map_name) = map.attr("name").map(str::trim).filter(|n| !n.is_empty()) else { continue };
        for action in named(map, "action") {
            let Some(name) = action.attr("name").map(str::trim).filter(|n| !n.is_empty()) else { continue };
            let mut bindings: Vec<Vec<RawPart>> = Vec::new();
            let mut on: BTreeSet<Device> = BTreeSet::new();
            let mut said = false;
            for rebind in named(action, "rebind") {
                let Some(input) = rebind.attr("input") else { continue };
                said = true;
                let (devices, mut parts) = binding(input, &sticks);
                on.extend(devices);
                if !parts.is_empty() {
                    parts.extend(how_to_press(rebind).map(RawPart::Words));
                    bindings.push(parts);
                }
            }
            // An action without a rebind says nothing.
            if said {
                if actions.len() >= MAX_ACTIONS {
                    return Err(too_many_actions(action.line));
                }
                actions.push(RawAction {
                    id: format!("{map_name}/{name}"),
                    section: Some(map_name.to_string()),
                    changed: Some(true),
                    bindings,
                    devices: Some(on),
                    line: action.line,
                });
            }
        }
    }
    Ok(Raw { actions, ..Default::default() })
}

/// The child elements of that name (the game writes them in one case; any is taken).
fn named<'a>(parent: &'a Element, name: &'a str) -> impl Iterator<Item = &'a Element> + 'a {
    parent.elements().filter(move |e| e.name.eq_ignore_ascii_case(name))
}

/// The devices of one type the file names (`<options type="joystick" instance="1"
/// Product="Some Stick  {…}"/>`): name by instance, without the `{…}` part. The first of
/// an instance counts.
fn devices(profile: &Element, kind: &str) -> Sticks {
    let mut out = Sticks::new();
    let found = named(profile, "options")
        .filter(|o| o.attr("type").is_some_and(|t| t.eq_ignore_ascii_case(kind)))
        .filter_map(|o| {
            let n: u32 = o.attr("instance")?.trim().parse().ok()?;
            let product = o.attr("Product").or_else(|| o.attr("product")).unwrap_or_default();
            let bare = product.split('{').next().unwrap_or_default();
            let words = bare.split_whitespace().collect::<Vec<_>>().join(" ");
            (!words.is_empty()).then_some((n, words))
        });
    for (n, words) in found {
        out.entry(n).or_insert(words);
    }
    out
}

/// One `rebind`'s input: the devices it speaks of, and its parts.
fn binding(input: &str, sticks: &Sticks) -> (Vec<Device>, Vec<RawPart>) {
    let Some((prefix, rest)) = input.split_once('_') else {
        let whole = input.trim();
        return (Vec::new(), if whole.is_empty() { Vec::new() } else { vec![RawPart::Name(whole.to_string())] });
    };
    let kind = prefix.trim_end_matches(|c: char| c.is_ascii_digit());
    let number: Option<u32> = prefix[kind.len()..].parse().ok();
    let (Some(n), false) = (number, kind.is_empty()) else {
        return (Vec::new(), vec![RawPart::Name(input.trim().to_string())]);
    };
    let kind = kind.to_ascii_lowercase();
    let devices = match kind.as_str() {
        "kb" => vec![Device::Keyboard, Device::Mouse],
        "mo" => vec![Device::Mouse],
        _ => vec![Device::Other],
    };
    let parts = rest.split('+').map(str::trim).filter(|p| !p.is_empty()).map(|p| match kind.as_str() {
        "kb" | "mo" => RawPart::Name(p.to_string()),
        "js" => stick(n, p, sticks).map_or_else(|| RawPart::Name(p.to_string()), RawPart::Words),
        "gp" => pad(n, p).map_or_else(|| RawPart::Name(p.to_string()), RawPart::Words),
        _ => RawPart::Name(format!("{prefix}_{p}")),
    });
    (devices, parts.collect())
}

/// A stick's button, hat or axis in words; `None` for anything else (a keyboard key held
/// with it, `js1_rctrl+button27`).
fn stick(n: u32, part: &str, sticks: &Sticks) -> Option<String> {
    let device = sticks.get(&n).cloned().unwrap_or_else(|| format!("Joystick {n}"));
    let lower = part.to_ascii_lowercase();
    let digits = |s: &str| !s.is_empty() && s.len() <= 4 && s.bytes().all(|b| b.is_ascii_digit());
    let words = if let Some(b) = lower.strip_prefix("button").filter(|b| digits(b)) {
        format!("button {}", b.trim_start_matches('0'))
    } else if let Some((hat, dir)) = lower.strip_prefix("hat").and_then(|h| h.split_once('_'))
        && digits(hat)
        && matches!(dir, "up" | "down" | "left" | "right")
    {
        format!("hat {hat} {dir}")
    } else {
        match lower.as_str() {
            "x" | "y" | "z" => format!("{} axis", lower.to_uppercase()),
            "rotx" | "roty" | "rotz" => format!("{} rotation", lower[3..].to_uppercase()),
            "slider1" | "slider2" => format!("slider {}", &lower[6..]),
            _ => return None,
        }
    };
    Some(format!("{device} {words}"))
}

/// A pad's button or stick in words; `None` for anything else.
fn pad(n: u32, part: &str) -> Option<String> {
    const PAD: &[(&str, &str)] = &[
        ("a", "A"),
        ("b", "B"),
        ("x", "X"),
        ("y", "Y"),
        ("back", "Back"),
        ("start", "Start"),
        ("shoulderl", "left shoulder"),
        ("shoulderr", "right shoulder"),
        ("triggerl_btn", "left trigger button"),
        ("triggerr_btn", "right trigger button"),
        ("triggerl", "left trigger"),
        ("triggerr", "right trigger"),
        ("thumbl", "left stick button"),
        ("thumbr", "right stick button"),
        ("thumblx", "left stick left/right"),
        ("thumbly", "left stick up/down"),
        ("thumbrx", "right stick left/right"),
        ("thumbry", "right stick up/down"),
        ("thumbl_left", "left stick left"),
        ("thumbl_right", "left stick right"),
        ("thumbl_up", "left stick up"),
        ("thumbl_down", "left stick down"),
        ("thumbr_left", "right stick left"),
        ("thumbr_right", "right stick right"),
        ("thumbr_up", "right stick up"),
        ("thumbr_down", "right stick down"),
        ("dpad_up", "up"),
        ("dpad_down", "down"),
        ("dpad_left", "left"),
        ("dpad_right", "right"),
    ];
    let lower = part.to_ascii_lowercase();
    let words = PAD.iter().find(|(name, _)| *name == lower)?.1;
    let device = if n == 1 { "Pad".to_string() } else { format!("Pad {n}") };
    Some(format!("{device} {words}"))
}

/// How the binding is pressed, where it isn't a plain press: words beside the keys.
fn how_to_press(rebind: &Element) -> Option<String> {
    let taps: u32 = rebind.attr("multiTap").and_then(|t| t.trim().parse().ok()).unwrap_or(1);
    let mode = rebind.attr("activationMode").map(str::trim).unwrap_or_default().to_ascii_lowercase();
    let words = match mode.as_str() {
        "" | "press" => None,
        "hold" => Some("held".to_string()),
        "double_tap" => Some("double tap".to_string()),
        other => Some(other.replace('_', " ")),
    };
    match (words, taps) {
        (Some(w), _) if w == "double tap" => Some(w),
        (w, 2) => Some(w.map_or_else(|| "double tap".to_string(), |w| format!("{w}, double tap"))),
        (w, t) if t > 2 && t <= 9 => Some(w.map_or_else(|| format!("{t} taps"), |w| format!("{w}, {t} taps"))),
        (w, _) => w,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rebind_names_its_device_and_its_parts() {
        let sticks = Sticks::from([(1, "Some Stick".to_string())]);
        let name = |s: &str| RawPart::Name(s.into());
        let words = |s: &str| RawPart::Words(s.into());
        assert_eq!(binding("kb1_lalt+g", &sticks), (vec![Device::Keyboard, Device::Mouse], vec![name("lalt"), name("g")]));
        assert_eq!(binding("kb1_ ", &sticks), (vec![Device::Keyboard, Device::Mouse], vec![]));
        assert_eq!(binding("mo1_mouse4", &sticks), (vec![Device::Mouse], vec![name("mouse4")]));
        assert_eq!(binding("js1_rctrl+button27", &sticks), (vec![Device::Other], vec![name("rctrl"), words("Some Stick button 27")]));
        assert_eq!(binding("js2_hat1_up", &sticks).1, vec![words("Joystick 2 hat 1 up")]);
        assert_eq!(binding("js1_rotz", &sticks).1, vec![words("Some Stick Z rotation")]);
        assert_eq!(binding("gp1_shoulderl+a", &sticks).1, vec![words("Pad left shoulder"), words("Pad A")]);
        assert_eq!(binding("xy1_z", &sticks), (vec![Device::Other], vec![name("xy1_z")]));
        assert_eq!(binding("lalt+g", &sticks), (vec![], vec![name("lalt+g")]), "no device: shown as it stands");
        assert_eq!(binding("_x", &sticks), (vec![], vec![name("_x")]));
        assert_eq!(binding("", &sticks), (vec![], vec![]));
    }

    #[test]
    fn how_a_key_is_pressed_is_said_beside_it() {
        let rebind = |attrs: &str| xml::parse(&format!("<rebind input=\"kb1_a\" {attrs}/>")).unwrap();
        assert_eq!(how_to_press(&rebind("")), None);
        assert_eq!(how_to_press(&rebind("activationMode=\"press\"")), None);
        assert_eq!(how_to_press(&rebind("activationMode=\"hold\"")).as_deref(), Some("held"));
        assert_eq!(how_to_press(&rebind("activationMode=\"double_tap\" multiTap=\"2\"")).as_deref(), Some("double tap"));
        assert_eq!(how_to_press(&rebind("multiTap=\"2\"")).as_deref(), Some("double tap"));
        assert_eq!(how_to_press(&rebind("activationMode=\"delayed_press\"")).as_deref(), Some("delayed press"));
    }
}
