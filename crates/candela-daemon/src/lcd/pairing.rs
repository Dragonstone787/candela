//! Which screen a device's drawing shows when neither names the other. An ELITE LCD
//! module ("LCD cap") is a USB device of its own beside its COMMANDER CORE: the two
//! share no id, serial number or USB device, and no protocol names the other
//! (`docs/protocols/corsair-commander-core-lcd.md`, section 7.5).
//!
//! A device's drawing names the screens it may have, by id prefix
//! ([`ScreenSpot::pairs_with`]); the Commander CORE's driver only does so with a
//! cooler on its pump port, never for an XT or a DUO. Each such device gets at most
//! one screen, and each screen at most one device:
//!
//! 1. the user's pick, remembered by both serial numbers (or "no screen");
//! 2. among the others, when exactly one such device and one such screen are left,
//!    the two;
//! 3. else a device and a screen on the same USB hub (two ends of one Y cable), when
//!    neither has another of its kind on that hub;
//! 4. else none: the Devices page lets the user pick.
//!
//! The USB hub is a hint, not proof (the two may sit on different buses, or on two
//! headers), which is why it only decides when nothing else could.

use candela_core::products::ScreenSpot;
use candela_lcd::LcdInfo;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};

/// A pairing the user picked on the Devices page: the device's serial number and
/// the screen's, or `None` for no screen at all.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScreenPick {
    pub device: String,
    #[serde(default)]
    pub screen: Option<String>,
}

/// A device whose drawing has a screen to pair.
#[derive(Clone, Debug)]
pub struct Owner {
    pub id: String,
    pub serial: Option<String>,
    /// Where it is (its HID path), for the USB hub.
    pub location: String,
    /// The ids its screen may have, by prefix.
    pub prefixes: Vec<String>,
}

/// A screen that may be one.
#[derive(Clone, Debug)]
pub struct Screen {
    pub id: String,
    pub serial: Option<String>,
    pub location: String,
}

impl Screen {
    pub fn of(info: &LcdInfo) -> Self {
        Self {
            id: info.id.clone(),
            serial: info.serial.clone(),
            location: info.location.clone(),
        }
    }
}

/// The devices with a screen to pair and the user's picks: what [`pair`] needs
/// besides the screens, kept to pair the screens a rescan finds.
#[derive(Clone, Debug, Default)]
pub struct Owners {
    pub owners: Vec<Owner>,
    pub picks: Vec<ScreenPick>,
}

impl Owners {
    /// The owners' screens among `screens`, by owner id, the USB hubs read from
    /// the HID paths.
    pub fn pair(&self, screens: &[Screen]) -> HashMap<String, Pairing> {
        if self.owners.is_empty() {
            return HashMap::new();
        }
        pair(&self.owners, screens, &self.picks, &candela_drivers::hid_util::usb_hub_of_path)
    }
}

/// How a device came by its screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum How {
    /// The user picked it.
    Picked,
    /// It is the only one, with only one such device.
    Only,
    /// It hangs off the same USB hub.
    Hub,
}

/// A device's screen, and how it was found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pairing {
    pub screen: String,
    pub how: How,
}

impl Owner {
    fn takes(&self, screen: &Screen) -> bool {
        self.prefixes.iter().any(|p| screen.id.starts_with(p.as_str()))
    }

    /// The user's pick for it: `Some(None)` for "no screen".
    fn pick<'a>(&self, picks: &'a [ScreenPick]) -> Option<Option<&'a str>> {
        let serial = self.serial.as_deref()?;
        picks.iter().find(|p| p.device == serial).map(|p| p.screen.as_deref())
    }
}

/// The owners' screens, by owner id (see the module docs). `hub_of` finds the USB
/// hub of a location; it is only asked when the hub decides.
pub fn pair(
    owners: &[Owner],
    screens: &[Screen],
    picks: &[ScreenPick],
    hub_of: &dyn Fn(&str) -> Option<String>,
) -> HashMap<String, Pairing> {
    let mut out = HashMap::new();
    let mut taken: Vec<&str> = Vec::new();
    let mut left: Vec<&Owner> = Vec::new();
    // 1. The user's picks.
    for o in owners {
        match o.pick(picks) {
            None => left.push(o),
            Some(None) => {}
            Some(Some(serial)) => {
                let screen = screens
                    .iter()
                    .find(|s| s.serial.as_deref() == Some(serial) && o.takes(s) && !taken.contains(&s.id.as_str()));
                if let Some(s) = screen {
                    taken.push(&s.id);
                    out.insert(o.id.clone(), Pairing { screen: s.id.clone(), how: How::Picked });
                }
            }
        }
    }
    let free: Vec<&Screen> = screens
        .iter()
        .filter(|s| !taken.contains(&s.id.as_str()) && left.iter().any(|o| o.takes(s)))
        .collect();
    // 2. One of each.
    if let ([o], [s]) = (left.as_slice(), free.as_slice()) {
        if o.takes(s) {
            out.insert(o.id.clone(), Pairing { screen: s.id.clone(), how: How::Only });
        }
        return out;
    }
    // 3. The same USB hub, with nothing else of its kind there.
    if left.is_empty() || free.is_empty() {
        return out;
    }
    let owner_hubs: Vec<Option<String>> = left.iter().map(|o| hub_of(&o.location)).collect();
    let screen_hubs: Vec<Option<String>> = free.iter().map(|s| hub_of(&s.location)).collect();
    let mut on_hub: BTreeMap<&str, (Vec<usize>, Vec<usize>)> = BTreeMap::new();
    for (i, h) in owner_hubs.iter().enumerate() {
        if let Some(h) = h {
            on_hub.entry(h.as_str()).or_default().0.push(i);
        }
    }
    for (i, h) in screen_hubs.iter().enumerate() {
        if let Some(h) = h {
            on_hub.entry(h.as_str()).or_default().1.push(i);
        }
    }
    for (o, s) in on_hub.values() {
        if let ([o], [s]) = (o.as_slice(), s.as_slice())
            && left[*o].takes(free[*s])
        {
            out.insert(left[*o].id.clone(), Pairing { screen: free[*s].id.clone(), how: How::Hub });
        }
    }
    out
}

/// Fills in `spot.lcd` from the pairings when the spot is one to pair; spots that
/// name their screen themselves are left alone.
pub fn resolve(spot: &mut ScreenSpot, device: &str, pairs: &HashMap<String, Pairing>) {
    if !spot.pairs_with.is_empty() {
        spot.lcd = pairs.get(device).map(|p| p.screen.clone());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CAP: &str = "corsair_lcd:1b1c:0c33:";
    const CAP2: &str = "corsair_lcd:1b1c:0c39:";

    fn owner(id: &str, serial: &str, location: &str) -> Owner {
        Owner {
            id: id.into(),
            serial: Some(serial.into()),
            location: location.into(),
            prefixes: vec![CAP.into(), CAP2.into()],
        }
    }

    fn screen(id: &str, serial: &str, location: &str) -> Screen {
        Screen {
            id: id.into(),
            serial: Some(serial.into()),
            location: location.into(),
        }
    }

    /// Hubs by location: `"hubA/1"` hangs off `"hubA"`.
    fn hub(location: &str) -> Option<String> {
        location.split_once('/').map(|(h, _)| h.to_string())
    }

    fn pairs(owners: &[Owner], screens: &[Screen], picks: &[ScreenPick]) -> Vec<(String, String, How)> {
        let mut v: Vec<_> = pair(owners, screens, picks, &hub)
            .into_iter()
            .map(|(o, p)| (o, p.screen, p.how))
            .collect();
        v.sort();
        v
    }

    fn pick(device: &str, screen: Option<&str>) -> ScreenPick {
        ScreenPick {
            device: device.into(),
            screen: screen.map(str::to_string),
        }
    }

    #[test]
    fn exactly_one_of_each_belong_together() {
        let o = [owner("core:A", "A", "x/1")];
        let s = [screen(&format!("{CAP}111"), "111", "y/1")];
        assert_eq!(pairs(&o, &s, &[]), [("core:A".to_string(), format!("{CAP}111"), How::Only)]);
        // The second product id too; another make of screen never.
        let s = [screen(&format!("{CAP2}222"), "222", "y/1")];
        assert_eq!(pairs(&o, &s, &[])[0].2, How::Only);
        let s = [screen("lianli_hid_lcd:0416:7391:1", "1", "x/2")];
        assert!(pairs(&o, &s, &[]).is_empty());
        // No screen, no device.
        assert!(pairs(&o, &[], &[]).is_empty());
        assert!(pairs(&[], &[screen(&format!("{CAP}111"), "111", "y/1")], &[]).is_empty());
    }

    #[test]
    fn several_pair_by_hub_only_when_nothing_else_could() {
        let o = [owner("core:A", "A", "hub1/1"), owner("core:B", "B", "hub2/1")];
        let s = [screen(&format!("{CAP}1"), "1", "hub1/2"), screen(&format!("{CAP}2"), "2", "hub2/2")];
        assert_eq!(
            pairs(&o, &s, &[]),
            [
                ("core:A".to_string(), format!("{CAP}1"), How::Hub),
                ("core:B".to_string(), format!("{CAP}2"), How::Hub)
            ]
        );
        // Two of a kind on one hub: that hub decides nothing.
        let s = [screen(&format!("{CAP}1"), "1", "hub1/2"), screen(&format!("{CAP}2"), "2", "hub1/3")];
        assert!(pairs(&o, &s, &[]).is_empty());
        // Different buses (a companion controller), or no hub known: the user picks.
        let s = [screen(&format!("{CAP}1"), "1", "hub3/2"), screen(&format!("{CAP}2"), "2", "nohub")];
        assert!(pairs(&o, &s, &[]).is_empty());
        // One cooler, two caps: only the one on its hub.
        let o = [owner("core:A", "A", "hub1/1")];
        let s = [screen(&format!("{CAP}1"), "1", "hub1/2"), screen(&format!("{CAP}2"), "2", "hub2/2")];
        assert_eq!(pairs(&o, &s, &[]), [("core:A".to_string(), format!("{CAP}1"), How::Hub)]);
    }

    #[test]
    fn the_users_pick_comes_first_and_leaves_the_rest_to_the_rules() {
        let o = [owner("core:A", "A", "hub1/1"), owner("core:B", "B", "hub2/1")];
        let s = [screen(&format!("{CAP}1"), "1", "hub1/2"), screen(&format!("{CAP}2"), "2", "hub1/3")];
        // A picked cap 2 (on its own hub with cap 1): B is left with cap 1 alone.
        assert_eq!(
            pairs(&o, &s, &[pick("A", Some("2"))]),
            [
                ("core:A".to_string(), format!("{CAP}2"), How::Picked),
                ("core:B".to_string(), format!("{CAP}1"), How::Only)
            ]
        );
        // "No screen" for the only cooler: none, though it is the only one.
        let one = [owner("core:A", "A", "hub1/1")];
        let cap = [screen(&format!("{CAP}1"), "1", "hub1/2")];
        assert!(pairs(&one, &cap, &[pick("A", None)]).is_empty());
        // A picked cap that isn't there: none until it is.
        assert!(pairs(&one, &cap, &[pick("A", Some("9"))]).is_empty());
        // Two picks of one cap: the first device keeps it.
        let both = [pick("A", Some("1")), pick("B", Some("1"))];
        assert_eq!(pairs(&o, &s, &both), [("core:A".to_string(), format!("{CAP}1"), How::Picked)]);
        // A pick is by serial number: a device without one can't have one.
        let mut nameless = owner("core:C", "C", "hub1/1");
        nameless.serial = None;
        assert_eq!(pairs(&[nameless], &cap, &[pick("C", None)])[0].2, How::Only);
    }

    #[test]
    fn a_spot_is_filled_in_only_when_it_is_one_to_pair() {
        let mut found = HashMap::new();
        found.insert("core:A".to_string(), Pairing { screen: format!("{CAP}1"), how: How::Only });
        let mut spot = ScreenSpot {
            lcd: None,
            rect_mm: [0.0; 4],
            lcd_match: None,
            pairs_with: vec![CAP.into()],
        };
        resolve(&mut spot, "core:A", &found);
        assert_eq!(spot.lcd.as_deref(), Some(format!("{CAP}1").as_str()));
        resolve(&mut spot, "core:B", &found);
        assert_eq!(spot.lcd, None, "unpaired");
        let mut own = ScreenSpot {
            lcd: Some("lianli_hid_lcd:x".into()),
            rect_mm: [0.0; 4],
            lcd_match: None,
            pairs_with: Vec::new(),
        };
        resolve(&mut own, "core:A", &found);
        assert_eq!(own.lcd.as_deref(), Some("lianli_hid_lcd:x"));
    }
}
