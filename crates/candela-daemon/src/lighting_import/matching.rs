//! Which Candela device another program's device is (description 5), as a
//! suggestion: `sure` only when the ids say so (a serial, USB ids with the
//! name, an I2C address); a guess from names or kinds is marked for the user
//! to check; with nothing to go on, no suggestion and the user picks.

use super::model::{Hint, Target};
use candela_core::device::DeviceKind;
use serde::Serialize;

/// A suggestion.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub(super) struct Match {
    /// The Candela device's id.
    pub device: Option<String>,
    pub name: Option<String>,
    pub sure: bool,
    /// Why it is only a guess, or why there is none.
    pub why: Option<String>,
    /// More Candela devices that go with `device`: the other memory sticks, for an
    /// entry that names the memory as a whole (Aura lights the sticks as one).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub also: Vec<String>,
}

/// Letters and digits only, lower case.
fn plain(s: &str) -> String {
    s.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_ascii_lowercase()
}

/// The words of a name, lower case.
fn words(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_ascii_lowercase).collect()
}

/// A Candela device's USB ids: from its id (`driver:vvvv:pppp:…`) or a
/// Windows HID path in its location.
pub(super) fn usb_of(t: &Target) -> Option<(u16, u16)> {
    let parts: Vec<&str> = t.info.id.split(':').collect();
    if parts.len() >= 3 {
        let hex = |s: &str| (s.len() == 4).then(|| u16::from_str_radix(s, 16).ok()).flatten();
        if let (Some(v), Some(p)) = (hex(parts[1]), hex(parts[2])) {
            return Some((v, p));
        }
    }
    super::openrgb::usb_in(&t.info.location)
}

fn same_vendor(h: &Hint, t: &Target) -> bool {
    h.vendor.as_deref().is_none_or(|v| {
        let (a, b) = (plain(v), plain(&t.info.vendor));
        !a.is_empty() && !b.is_empty() && (a.contains(&b) || b.contains(&a))
    })
}

/// G HUB's model prefix without the wireless and variant suffixes (5.3):
/// `g502wireless` → `g502`, `g502x-lightspeed` → `g502x`.
fn model_of_prefix(prefix: &str) -> String {
    let head = prefix.split('-').next().unwrap_or(prefix).to_ascii_lowercase();
    for tail in ["wireless", "lightspeed", "hero", "wired"] {
        if let Some(h) = head.strip_suffix(tail).filter(|h| !h.is_empty()) {
            return h.to_string();
        }
    }
    head
}

/// Whether `t` is the device `h` names: the same name, with or without its
/// maker's name in front ("Corsair Commander Pro" is Candela's "Commander Pro").
fn same_name(h: &Hint, t: &Target) -> bool {
    let (theirs, ours) = (plain(&h.name), plain(&t.info.name));
    let maker = plain(&t.info.vendor);
    !ours.is_empty() && (theirs == ours || theirs == format!("{maker}{ours}") || ours == format!("{maker}{theirs}"))
}

/// Whether `t` is another model than the one `h` names, as far as their USB ids
/// tell.
fn other_model(h: &Hint, t: &Target) -> bool {
    h.usb.zip(usb_of(t)).is_some_and(|(a, b)| a != b)
}

fn found(t: &Target, sure: bool, why: Option<String>) -> Match {
    Match { device: Some(t.info.id.clone()), name: Some(t.info.name.clone()), sure, why, also: Vec::new() }
}

/// The best Candela device for `h` among `here` (5.1 to 5.6).
pub(super) fn suggest(h: &Hint, here: &[Target]) -> Match {
    let kind_ok = |t: &Target| h.kind.is_none_or(|k| k == t.info.kind);
    // (1) The same serial and kind of device.
    if let Some(serial) = h.serial.as_deref().filter(|s| !s.is_empty()) {
        let hits: Vec<&Target> = here.iter().filter(|t| t.info.serial.as_deref().is_some_and(|s| s.trim().eq_ignore_ascii_case(serial)) && kind_ok(t)).collect();
        if hits.len() == 1 {
            return found(hits[0], true, None);
        }
    }
    // (2) USB ids (with the name where the file has a real one).
    if let Some(ids) = h.usb {
        let hits: Vec<&Target> = here.iter().filter(|t| usb_of(t) == Some(ids)).collect();
        match hits.len() {
            1 => return found(hits[0], true, None),
            n if n > 1 => {
                return found(hits[0], false, Some(format!("{n} devices of this model: check which one")));
            }
            _ => {}
        }
    }
    // (3) An I2C address and the kind.
    if let Some(addr) = h.i2c.as_deref() {
        let hits: Vec<&Target> = here.iter().filter(|t| kind_ok(t) && t.info.location.to_ascii_lowercase().contains(addr)).collect();
        if hits.len() == 1 {
            return found(hits[0], true, None);
        }
    }
    // G HUB: the model prefix in a Logitech device's name (5.3).
    if let Some(prefix) = h.prefix.as_deref() {
        let model = model_of_prefix(prefix);
        let hits: Vec<&Target> = here.iter().filter(|t| plain(&t.info.vendor).contains("logitech") && words(&t.info.name).iter().any(|w| *w == model || plain(w) == plain(prefix))).collect();
        return match hits.len() {
            0 => Match { why: Some(format!("no Logitech device called {} here: choose the device", model.to_uppercase())), ..Match::default() },
            1 => found(hits[0], false, Some(format!("by its model name {}: check", model.to_uppercase()))),
            n => found(hits[0], false, Some(format!("{n} devices could be {}: check", model.to_uppercase()))),
        };
    }
    // (4) Name and maker, only when exactly one device fits. The kind isn't
    // asked: programs file the same controller under different kinds.
    if !h.template && !h.name.is_empty() {
        let hits: Vec<&Target> = here.iter().filter(|t| same_name(h, t) && same_vendor(h, t) && !other_model(h, t)).collect();
        if hits.len() == 1 {
            return found(hits[0], false, Some("by name only: check".into()));
        }
    }
    // Templates and kinds (iCUE exports, Aura): the model text preselects,
    // else the only device of that kind by that maker.
    if let Some(kind) = h.kind {
        let hits: Vec<&Target> = here.iter().filter(|t| t.info.kind == kind && same_vendor(h, t)).collect();
        // The memory as a whole: every stick, as the program lights them as one.
        if kind == DeviceKind::Memory && h.template && hits.len() > 1 {
            let mut m = found(hits[0], false, Some(format!("all {} memory sticks: check", hits.len())));
            m.also = hits[1..].iter().map(|t| t.info.id.clone()).collect();
            return m;
        }
        if let Some(model) = h.model.as_deref() {
            let m = plain(model);
            if let Some(t) = hits.iter().find(|t| !m.is_empty() && (plain(&t.info.name).contains(&m) || m.contains(&plain(&t.info.name)))) {
                return found(t, false, Some(format!("by its model {model}: check")));
            }
        }
        if hits.len() == 1 && !h.template && other_model(h, hits[0]) {
            // Another model of the same maker (a Lighting Node Pro for a Commander
            // Pro): not offered, whatever its kind.
            return Match {
                why: Some(format!("no {} here ({} is another model): choose one, or skip it", h.name, hits[0].info.name)),
                ..Match::default()
            };
        }
        if hits.len() == 1 {
            return found(hits[0], false, Some("the only device of this kind by this maker: check".into()));
        }
        if hits.len() > 1 {
            return Match { why: Some(format!("{} devices of this kind: choose one", hits.len())), ..Match::default() };
        }
    }
    Match { why: Some("no device here matches: choose one, or skip it".into()), ..Match::default() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use candela_core::DeviceInfo;
    use candela_core::device::DeviceKind;

    fn t(id: &str, name: &str, vendor: &str, kind: DeviceKind, serial: Option<&str>) -> Target {
        Target {
            info: DeviceInfo {
                id: id.into(),
                name: name.into(),
                vendor: vendor.into(),
                kind,
                driver: "x".into(),
                location: String::new(),
                serial: serial.map(str::to_string),
                firmware: None,
                product: None,
            },
            zones: Vec::new(),
        }
    }

    #[test]
    fn serials_and_usb_ids_are_sure_names_and_kinds_are_checked() {
        let here = vec![
            t("razer:1532:0203:a", "BlackWidow Chroma", "Razer", DeviceKind::Keyboard, None),
            t("lg:046d:c33f", "G815", "Logitech", DeviceKind::Keyboard, Some("ABC")),
            t("lg:046d:c53f", "G600 MMO Gaming Mouse", "Logitech", DeviceKind::Mouse, None),
        ];
        let by_usb = suggest(&Hint { usb: Some((0x1532, 0x0203)), ..Hint::default() }, &here);
        assert_eq!((by_usb.device.as_deref(), by_usb.sure), (Some("razer:1532:0203:a"), true));
        let by_serial = suggest(&Hint { serial: Some("abc".into()), kind: Some(DeviceKind::Keyboard), ..Hint::default() }, &here);
        assert!(by_serial.sure);
        let by_prefix = suggest(&Hint { prefix: Some("g600".into()), ..Hint::default() }, &here);
        assert_eq!((by_prefix.device.as_deref(), by_prefix.sure), (Some("lg:046d:c53f"), false));
        assert_eq!(model_of_prefix("g502x-lightspeed"), "g502x");
        assert_eq!(model_of_prefix("g502wireless"), "g502");
        let none = suggest(&Hint { prefix: Some("g910".into()), ..Hint::default() }, &here);
        assert_eq!(none.device, None);
        let template = suggest(&Hint { kind: Some(DeviceKind::Keyboard), vendor: Some("Corsair".into()), template: true, ..Hint::default() }, &here);
        assert_eq!(template.device, None, "no Corsair keyboard: the user chooses");
    }

    /// The beta.19 test VM: OpenRGB's "Corsair Commander Pro" (an LED strip to
    /// it) was offered Candela's Lighting Node Pro, while Candela's Commander Pro
    /// (a controller) is the same device.
    #[test]
    fn the_same_model_wins_over_another_model_of_the_same_maker() {
        let node = t("corsair_lighting_node:1b1c:0c0b:a", "Lighting Node Pro", "Corsair", DeviceKind::LedStrip, None);
        let cpro = t("corsair_lighting_node:1b1c:0c10:b", "Commander Pro", "Corsair", DeviceKind::Controller, None);
        let theirs = Hint {
            name: "Corsair Commander Pro".into(),
            vendor: Some("Corsair".into()),
            kind: Some(DeviceKind::LedStrip),
            usb: Some((0x1b1c, 0x0c10)),
            ..Hint::default()
        };
        let both = vec![node.clone(), cpro.clone()];
        let m = suggest(&theirs, &both);
        assert_eq!((m.device.as_deref(), m.sure), (Some("corsair_lighting_node:1b1c:0c10:b"), true));
        // Without USB ids: by its name, to check.
        let by_name = Hint { usb: None, ..theirs.clone() };
        let m = suggest(&by_name, &both);
        assert_eq!((m.device.as_deref(), m.sure), (Some("corsair_lighting_node:1b1c:0c10:b"), false));
        // Only the other model here: none offered.
        let m = suggest(&theirs, &[node]);
        assert_eq!(m.device, None, "{m:?}");
        assert!(m.why.unwrap().contains("another model"));
    }
}
