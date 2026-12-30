//! What a rescan may open, decided without opening anything.
//!
//! Rescans keep the devices that run, so detection must never open one of them a
//! second time: a second handle's start-up queries would land in the middle of the
//! running worker's exchanges, and some drivers hand their device back when such a
//! duplicate is dropped. So a HID scan lists only the ids of interfaces that are to
//! be opened, and detection is told to leave the devices Candela keeps alone
//! (`candela_drivers::DetectOptions::skip_paths`): a running device that shares
//! the ids of a new one (a second hub of the same model) runs on undisturbed.

use std::collections::{BTreeSet, HashSet};

/// One enumerated HID interface, as far as a scan cares.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Iface {
    pub path: String,
    pub vid: u16,
    pub pid: u16,
    /// The physical device it belongs to (`candela_drivers::hid_util::physical_key`;
    /// detection opens one interface per physical device and driver).
    pub key: String,
    /// The same only when it names the USB device itself
    /// (`candela_drivers::hid_util::usb_key`): what hand-backs group by.
    pub usb: Option<String>,
    /// Its serial number, if it reports one.
    pub serial: Option<String>,
    /// A supported entry or a device rule matches it, and it may be opened now
    /// (its driver is installed, and experimental drivers are on if it needs them).
    pub candidate: bool,
}

/// What a HID scan opens.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct HidScope {
    /// The vendor and product ids detection gets to see.
    pub ids: BTreeSet<(u16, u16)>,
}

/// What to open: the candidates that belong to no device Candela keeps (`owned`:
/// the paths of devices running, turned off, given up or still stopping, which
/// detection then skips too) and that this scan wants (`wanted`).
pub(super) fn hid_scope(
    ifaces: &[Iface],
    owned: &HashSet<String>,
    wanted: &dyn Fn(&Iface) -> bool,
) -> HidScope {
    let kept = kept(ifaces, owned);
    let ids: BTreeSet<(u16, u16)> = ifaces
        .iter()
        .filter(|i| i.candidate && !kept.contains(&i.path) && wanted(i))
        .map(|i| (i.vid, i.pid))
        .collect();
    HidScope { ids }
}

/// The paths `owned` with every other interface of the same physical devices: what a scan
/// leaves alone.
pub(super) fn kept(ifaces: &[Iface], owned: &HashSet<String>) -> HashSet<String> {
    let keys: HashSet<&str> = ifaces.iter().filter(|i| owned.contains(&i.path)).map(|i| i.key.as_str()).collect();
    let parts = ifaces.iter().filter(|i| keys.contains(i.key.as_str())).map(|i| i.path.clone());
    parts.chain(owned.iter().cloned()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn iface(path: &str, ids: (u16, u16), key: &str) -> Iface {
        Iface {
            path: path.into(),
            vid: ids.0,
            pid: ids.1,
            key: key.into(),
            usb: Some(key.into()),
            serial: None,
            candidate: true,
        }
    }

    fn set(items: &[&str]) -> HashSet<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    const HUB: (u16, u16) = (0x0cf2, 0xa102);
    const NODE: (u16, u16) = (0x1b1c, 0x0c1a);

    #[test]
    fn nothing_to_open_lists_nothing() {
        let ifaces = [iface("h1", HUB, "hub-a"), iface("n1", NODE, "node")];
        let owned = set(&["h1", "n1"]);
        let s = hid_scope(&ifaces, &owned, &|_| true);
        assert_eq!(s, HidScope::default());
    }

    #[test]
    fn a_new_device_is_listed_by_its_ids_even_when_a_running_twin_shares_them() {
        let ifaces = [
            iface("h1", HUB, "hub-a"),
            iface("h2", HUB, "hub-b"),
            iface("n1", NODE, "node"),
            iface("n2", NODE, "node2"),
        ];
        // The second Lighting Node is new; the first one shares its ids and runs:
        // detection sees both and skips the one Candela keeps (`skip_paths`).
        let owned = set(&["h1", "h2", "n1"]);
        let s = hid_scope(&ifaces, &owned, &|_| true);
        assert_eq!(s.ids, BTreeSet::from([NODE]));
    }

    #[test]
    fn other_interfaces_of_a_kept_device_are_not_opened() {
        // Two collections of one keyboard: the device runs on the first.
        let ifaces = [
            iface("k-col01", (1, 2), "kbd"),
            iface("k-col02", (1, 2), "kbd"),
        ];
        let owned = set(&["k-col01"]);
        assert!(hid_scope(&ifaces, &owned, &|_| true).ids.is_empty());
    }

    #[test]
    fn a_kept_device_is_kept_with_all_its_interfaces() {
        let ifaces = [iface("k-col01", (1, 2), "kbd"), iface("k-col02", (1, 2), "kbd"), iface("h1", HUB, "hub-a")];
        assert_eq!(kept(&ifaces, &set(&["k-col01"])), set(&["k-col01", "k-col02"]));
        // (One that isn't listed now, or no HID device.)
        assert_eq!(kept(&ifaces, &set(&["COM5"])), set(&["COM5"]));
    }

    #[test]
    fn only_wanted_candidates_count() {
        let mut odd = iface("x", (9, 9), "x");
        odd.candidate = false;
        let ifaces = [odd, iface("h1", HUB, "hub-a"), iface("n1", NODE, "node")];
        let s = hid_scope(&ifaces, &HashSet::new(), &|i| i.path != "n1");
        assert_eq!(s.ids, BTreeSet::from([HUB]));
    }
}
