//! Device rules (`candela.device/1`): JSON files that have a driver Candela already
//! has open another USB device, a product that speaks a protocol Candela knows under
//! ids it doesn't know yet (a new revision of a hub, a rebadged controller).
//!
//! ```json
//! { "format": "candela.device/1", "id": "asus.aura_rev9",
//!   "name": "Aura LED controller (rev. 9)", "vendor": "ASUS",
//!   "usb": { "vid": "0b05", "pid": "19f9" },
//!   "like": { "vid": "0b05", "pid": "19af" } }
//! ```
//!
//! `like` names a HID device Candela supports. The new device is matched with that
//! device's interface filters and opened by its driver exactly as if it were that
//! device, always as an experimental device (only while experimental drivers are
//! on): a rule can't make a driver do anything it doesn't do for the known device.
//! A rule can't name a device whose driver runs fans, a pump or power
//! ([`may_be_like`]): what runs those is only driven as a public open-source driver
//! drives it, and a device a rule opens is a variant nobody checked. Nor can a
//! rule's `usb` be a device a driver leaves alone on purpose ([`may_take`],
//! [`NEVER_OPEN`]): one updating its firmware, one whose messages would harm it, a
//! product known to speak another protocol.
//! Detection ([`crate::detect`], with the rules in [`crate::DetectOptions::rules`])
//! tries the rules after every device Candela supports, so a rule never takes a
//! device from the driver that handles it.

use crate::{Control, SupportedDevice, corsair_lighting_node};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::HashMap;
use std::sync::Mutex;

/// The format name every rule file carries.
pub const FORMAT: &str = "candela.device/1";

fn d_format() -> String {
    FORMAT.to_string()
}
fn d_version() -> u32 {
    1
}

/// A USB vendor and product id, written as hex strings (`"0cf2"`, `"0x0CF2"`) or
/// numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct UsbId {
    #[serde(serialize_with = "hex_out", deserialize_with = "hex_in")]
    pub vid: u16,
    #[serde(serialize_with = "hex_out", deserialize_with = "hex_in")]
    pub pid: u16,
}

impl std::fmt::Display for UsbId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:04x}:{:04x}", self.vid, self.pid)
    }
}

fn hex_out<S: Serializer>(v: &u16, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str(&format!("{v:04x}"))
}

fn hex_in<'de, D: Deserializer<'de>>(d: D) -> Result<u16, D::Error> {
    use serde::de::Error;
    match serde_json::Value::deserialize(d)? {
        serde_json::Value::Number(n) => n
            .as_u64()
            .and_then(|n| u16::try_from(n).ok())
            .ok_or_else(|| D::Error::custom("a USB id is 0 to 0xffff")),
        serde_json::Value::String(s) => {
            let t = s.trim();
            let t = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")).unwrap_or(t);
            if t.is_empty() || t.len() > 4 {
                return Err(D::Error::custom(format!("{s:?} is not a 4-digit hex USB id")));
            }
            u16::from_str_radix(t, 16).map_err(|_| D::Error::custom(format!("{s:?} is not a hex USB id")))
        }
        _ => Err(D::Error::custom("a USB id is a hex string such as \"0cf2\"")),
    }
}

/// A device rule, as its JSON file has it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DeviceRule {
    #[serde(default = "d_format")]
    pub format: String,
    /// Unique: lower case letters, digits, `.`, `_` and `-`.
    pub id: String,
    /// The product's name, shown instead of the known device's.
    pub name: String,
    #[serde(default)]
    pub vendor: String,
    /// The new device's ids.
    pub usb: UsbId,
    /// The supported device whose driver opens it, as that device.
    pub like: UsbId,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub author: String,
    #[serde(default = "d_version")]
    pub version: u32,
}

fn check_text(what: &str, s: &str, max: usize, required: bool) -> Result<(), String> {
    if required && s.trim().is_empty() {
        return Err(format!("{what} is empty"));
    }
    if s.chars().count() > max {
        return Err(format!("{what} is longer than {max} characters"));
    }
    if s.chars().any(char::is_control) {
        return Err(format!("{what} contains control characters"));
    }
    Ok(())
}

/// The HID device Candela supports with these ids, if any.
pub fn known_hid(id: UsbId) -> Option<&'static SupportedDevice> {
    crate::hid_devices()
        .into_iter()
        .find(|e| e.vid == id.vid && e.pid == Some(id.pid))
}

/// Devices a rule may name although their driver runs fans: their driver gives a
/// device it opens for other ids its lighting only, which the driver's tests prove
/// (`corsair_lighting_node`: no fan channel, no fan or probe command, every fan set
/// refused). By driver and the entry's ids. The Commander Pro's own entries aren't
/// here: a device like one would promise fans.
pub const RULE_GETS_LIGHTING_ONLY: &[(&str, UsbId)] = &[
    // Lighting Node Pro, Lighting Node Core, LS100, LT100 and SPEC-OMEGA RGB.
    (corsair_lighting_node::DRIVER, UsbId { vid: 0x1B1C, pid: 0x0C0B }),
    (corsair_lighting_node::DRIVER, UsbId { vid: 0x1B1C, pid: 0x0C1A }),
    (corsair_lighting_node::DRIVER, UsbId { vid: 0x1B1C, pid: 0x0C1E }),
    (corsair_lighting_node::DRIVER, UsbId { vid: 0x1B1C, pid: 0x0C23 }),
    (corsair_lighting_node::DRIVER, UsbId { vid: 0x1B1C, pid: 0x1D04 }),
];

/// Whether a rule may name `entry` as its `like`: a HID device Candela supports by
/// its exact ids whose driver runs no fans, pump or power, or one of
/// [`RULE_GETS_LIGHTING_ONLY`]. [`DeviceRule::validate`] asks it, and so does the
/// list of devices the service offers a rule.
pub fn may_be_like(entry: &SupportedDevice) -> bool {
    let Some(pid) = entry.pid.filter(|_| !entry.any_vendor()) else {
        return false;
    };
    let Some(d) = crate::descriptor(entry.driver).filter(|d| matches!(d.open, crate::Open::Hid(_))) else {
        return false;
    };
    let id = UsbId { vid: entry.vid, pid };
    ![Control::Fans, Control::Pump, Control::Power].into_iter().any(|c| d.has(c))
        || RULE_GETS_LIGHTING_ONLY.contains(&(entry.driver, id))
}

/// Whether any driver (HID or not) already handles these ids. A model its driver
/// only recognises and never opens (`Driven::Not`, such as the id the EVGA and old
/// NZXT Asetek coolers share) doesn't count when a driver's list of ids it never opens
/// has it: that list gives the reason a rule can't open it.
fn already_supported(id: UsbId) -> bool {
    let never = never_opened().any(|(_, n, _)| n == id);
    crate::supported_devices()
        .into_iter()
        .filter(|e| !(never && crate::listed(e).iter().all(|(_, d)| *d == crate::Driven::Not)))
        .any(|e| e.vid == id.vid && e.pid.is_none_or(|p| p == id.pid))
}

/// One driver's list of the USB ids it leaves alone on purpose, as [`NEVER_OPEN`]
/// collects them: a device whose firmware is being written, one whose messages
/// would harm it or be stored, a product known to speak another protocol.
#[derive(Clone, Copy, Debug)]
pub struct NeverOpen {
    /// The driver whose list it is.
    pub driver: &'static str,
    /// `(vid, pid, why)`.
    pub ids: &'static [(u16, u16, &'static str)],
    /// Ids of `ids` that another driver opens: this driver leaves them to
    /// it, and a rule for them is refused as for any device Candela supports.
    pub elsewhere: &'static [(u16, u16)],
}

impl NeverOpen {
    const fn new(driver: &'static str, ids: &'static [(u16, u16, &'static str)]) -> Self {
        Self { driver, ids, elsewhere: &[] }
    }

    const fn but(self, elsewhere: &'static [(u16, u16)]) -> Self {
        Self { elsewhere, ..self }
    }
}

/// `(pid, why)` of one vendor as `(vid, pid, why)`.
const fn products<const N: usize>(vid: u16, list: &[(u16, &'static str)]) -> [(u16, u16, &'static str); N] {
    let mut out = [(0, 0, ""); N];
    let mut i = 0;
    while i < N {
        out[i] = (vid, list[i].0, list[i].1);
        i += 1;
    }
    out
}

/// Product ids of one vendor that share one reason.
const fn alike_products<const N: usize>(vid: u16, list: &[u16], why: &'static str) -> [(u16, u16, &'static str); N] {
    let mut out = [(0, 0, ""); N];
    let mut i = 0;
    while i < N {
        out[i] = (vid, list[i], why);
        i += 1;
    }
    out
}

/// Ids that share one reason.
const fn alike<const N: usize>(list: &[(u16, u16)], why: &'static str) -> [(u16, u16, &'static str); N] {
    let mut out = [(0, 0, ""); N];
    let mut i = 0;
    while i < N {
        out[i] = (list[i].0, list[i].1, why);
        i += 1;
    }
    out
}

const STEELSERIES: [(u16, u16, &str); crate::steelseries::NEVER_OPEN.len()] =
    products(crate::steelseries::VID, crate::steelseries::NEVER_OPEN);
const STEELSERIES_LEFT_OUT: [(u16, u16, &str); crate::steelseries::LEFT_OUT.len()] =
    products(crate::steelseries::VID, crate::steelseries::LEFT_OUT);
const COOLER_MASTER: [(u16, u16, &str); crate::cooler_master::LEFT_ALONE.len()] =
    products(crate::cooler_master::VID, crate::cooler_master::LEFT_ALONE);
const AORUS_LAPTOP: [(u16, u16, &str); crate::aorus_laptop::LEFT_ALONE.len()] =
    products(crate::aorus_laptop::VID, &crate::aorus_laptop::LEFT_ALONE);
const CENTURION: [(u16, u16, &str); crate::logitech_centurion::NEVER.len()] =
    products(crate::logitech_centurion::VENDOR_ID, crate::logitech_centurion::NEVER);
const HYDRO: [(u16, u16, &str); crate::corsair_hydro::NEVER.len()] = alike_products(
    crate::corsair_hydro::CORSAIR,
    &crate::corsair_hydro::NEVER,
    "an Asetek or CoolIT cooler or a Corsair ONE, which speak another protocol",
);
const MYSTIC_LIGHT: [(u16, u16, &str); crate::msi_mystic_light::NEVER_OPENED.len()] = alike(
    crate::msi_mystic_light::NEVER_OPENED,
    "an MSI board with other reports altogether, or another MSI product with another protocol",
);
const CORSAIR_CLOSED: [(u16, u16, &str); crate::corsair_peripherals::CLOSED.len()] = alike_products(
    crate::corsair_peripherals::VID,
    crate::corsair_peripherals::CLOSED,
    "a Corsair device its description leaves closed: another protocol, or one nobody described",
);
const CORSAIR_FOREIGN: [(u16, u16, &str); crate::corsair_peripherals::FOREIGN.len()] = alike(
    crate::corsair_peripherals::FOREIGN,
    "an id a Corsair headset is seen with in another state, not the headset",
);
const WOOTING: [(u16, u16, &str); crate::wooting::UPDATE_MODE.len()] = alike_products(
    crate::wooting::VID_ATMEL,
    &crate::wooting::UPDATE_MODE,
    "a Wooting keyboard in firmware-update mode",
);
const ELGATO: [(u16, u16, &str); crate::elgato_wave::UPDATE_MODE.len()] = alike_products(
    crate::elgato_wave::VID,
    &crate::elgato_wave::UPDATE_MODE,
    "an Elgato Wave device updating its firmware",
);
const FUSION: [(u16, u16, &str); 1] = alike_products(
    crate::gigabyte_rgb_fusion2::ITE,
    &[crate::gigabyte_rgb_fusion2::UPDATE_MODE],
    "ITE's lighting controller in its update mode",
);
const BOLT: [(u16, u16, &str); 1] = alike_products(
    crate::logitech_hidpp::VENDOR_ID,
    &[crate::logitech_hidpp::BOLT_UPDATE_PID],
    "the Logi Bolt receiver waiting for firmware",
);

/// The ids no rule may take ([`may_take`]): every driver's list of the ids it never
/// opens, as [`crate::DRIVERS`] collects the drivers. Ids one of these drivers
/// leaves to another driver are left out of its list (`elsewhere`).
pub const NEVER_OPEN: &[NeverOpen] = &[
    // The Kraken Elite and its LCD side are `nzxt_kraken_elite`'s, the E-series
    // supplies `nzxt_e_psu`'s.
    NeverOpen::new(crate::nzxt::DRIVER, crate::nzxt::NEVER).but(&[(0x7793, 0x5911), (0x7793, 0x5912), (0x7793, 0x2500)]),
    // The Turtle Beach KP7 is `turtle_beach_kp7`'s.
    NeverOpen::new(crate::roccat::DRIVER, crate::roccat::NEVER_OPEN).but(&[(0x10F5, 0x503A)]),
    // The Cloud Flight is `hyperx_headset`'s.
    NeverOpen::new(crate::hyperx::DRIVER, crate::hyperx::NEVER_OPEN).but(&[(0x0951, 0x16C4), (0x0951, 0x1723)]),
    NeverOpen::new(crate::ducky::DRIVER, crate::ducky::NEVER_OPEN),
    NeverOpen::new(crate::gigabyte_aorus_mouse::DRIVER, crate::gigabyte_aorus_mouse::NEVER_OPEN),
    // An MSI laptop's keyboard is `msi_laptop_keyboard`'s.
    NeverOpen::new(crate::steelseries::DRIVER, &STEELSERIES).but(&[(0x1038, 0x1122)]),
    NeverOpen::new(crate::steelseries::DRIVER, &STEELSERIES_LEFT_OUT),
    // The monitors are `cooler_master_monitor`'s.
    NeverOpen::new(crate::cooler_master::DRIVER, &COOLER_MASTER).but(&[(0x2516, 0x01BB), (0x2516, 0x01BF)]),
    NeverOpen::new(crate::aorus_laptop::DRIVER, &AORUS_LAPTOP),
    // The ASTRO A50 of the 5th generation is `astro_gen5`'s.
    NeverOpen::new(crate::logitech_centurion::DRIVER, &CENTURION).but(&[(0x046D, 0x0B1C)]),
    // Corsair's older Asetek coolers are `asetek`'s.
    NeverOpen::new(crate::corsair_hydro::DRIVER, &HYDRO).but(&[
        (0x1B1C, 0x0C02), (0x1B1C, 0x0C03), (0x1B1C, 0x0C07), (0x1B1C, 0x0C08), (0x1B1C, 0x0C09),
        (0x1B1C, 0x0C0A), (0x1B1C, 0x0C12), (0x1B1C, 0x0C13), (0x1B1C, 0x0C15), (0x1B1C, 0x0C16),
    ]),
    // A monitor is `msi_monitor`'s, a laptop's keyboard `msi_laptop_keyboard`'s.
    NeverOpen::new(crate::msi_mystic_light::DRIVER, &MYSTIC_LIGHT).but(&[(0x1462, 0x3FA4), (0x1038, 0x1122)]),
    NeverOpen::new(crate::corsair_peripherals::DRIVER, &CORSAIR_CLOSED),
    NeverOpen::new(crate::corsair_peripherals::DRIVER, &CORSAIR_FOREIGN),
    NeverOpen::new(crate::wooting::DRIVER, &WOOTING),
    NeverOpen::new(crate::elgato_wave::DRIVER, &ELGATO),
    NeverOpen::new(crate::gigabyte_rgb_fusion2::DRIVER, &FUSION),
    NeverOpen::new(crate::logitech_hidpp::DRIVER, &BOLT),
    NeverOpen::new(crate::asrock_polychrome_usb::DRIVER, &crate::asrock_polychrome_usb::NEVER_OPENED),
];

/// Every id of [`NEVER_OPEN`] that nothing may open, with its driver and why.
pub fn never_opened() -> impl Iterator<Item = (&'static str, UsbId, &'static str)> {
    NEVER_OPEN.iter().flat_map(|list| {
        list.ids
            .iter()
            .filter(|&&(vid, pid, _)| !list.elsewhere.contains(&(vid, pid)))
            .map(|&(vid, pid, why)| (list.driver, UsbId { vid, pid }, why))
    })
}

/// Whether a rule may take a device with these ids as its `usb`: not one a driver
/// supports, nor one a driver leaves alone on purpose ([`NEVER_OPEN`]), so that no
/// rule can hand such a device to any driver. [`DeviceRule::validate`] asks it.
pub fn may_take(id: UsbId) -> Result<(), String> {
    if already_supported(id) {
        return Err(format!("usb {id}: Candela already supports this device"));
    }
    match never_opened().find(|&(_, never, _)| never == id) {
        Some((_, _, why)) => Err(format!("usb {id}: {why}; a rule can't open it")),
        None => Ok(()),
    }
}

/// Strings that must live as long as the program (detection entries hold
/// `&'static str`s), each kept once however often rules are loaded again.
fn intern(s: &str) -> &'static str {
    static KEPT: Mutex<Option<HashMap<String, &'static str>>> = Mutex::new(None);
    let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    let map = kept.get_or_insert_with(HashMap::new);
    if let Some(s) = map.get(s) {
        return s;
    }
    let leaked: &'static str = Box::leak(s.to_string().into_boxed_str());
    map.insert(s.to_string(), leaked);
    leaked
}

impl DeviceRule {
    /// Parses and checks a rule file.
    pub fn parse(json: &str) -> Result<Self, String> {
        let rule: DeviceRule = serde_json::from_str(json).map_err(|e| format!("not a device rule: {e}"))?;
        rule.validate()?;
        Ok(rule)
    }

    /// Checks everything a rule file can get wrong, with a message naming it.
    pub fn validate(&self) -> Result<(), String> {
        if self.format != FORMAT {
            return Err(format!("format {:?}: this version of Candela reads {FORMAT}", self.format));
        }
        let id_ok = (3..=64).contains(&self.id.len())
            && self.id.bytes().next().is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
            && self.id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-".contains(&b));
        if !id_ok {
            return Err(format!(
                "id {:?}: 3 to 64 lower-case letters, digits, '.', '_' or '-', starting with a letter or digit",
                self.id
            ));
        }
        check_text("name", &self.name, 80, true)?;
        check_text("vendor", &self.vendor, 60, false)?;
        check_text("description", &self.description, 600, false)?;
        check_text("author", &self.author, 80, false)?;
        let Some(known) = known_hid(self.like) else {
            return Err(format!("like {}: not a device Candela supports over HID", self.like));
        };
        if !may_be_like(known) {
            return Err(format!(
                "like {}: its driver runs fans, a pump or power; a rule can't open another device with it",
                self.like
            ));
        }
        if self.usb == self.like {
            return Err(format!("usb {}: the same ids as `like`", self.usb));
        }
        may_take(self.usb)
    }

    /// The supported device this rule copies.
    pub fn known(&self) -> Option<&'static SupportedDevice> {
        known_hid(self.like)
    }

    /// The detection entry for the new device: the known device's driver and
    /// interface filters with the rule's ids and names, always experimental.
    /// `None` when `like` is no longer supported.
    pub fn entry(&self) -> Option<SupportedDevice> {
        let known = self.known()?;
        Some(SupportedDevice {
            driver: known.driver,
            vendor: intern(if self.vendor.trim().is_empty() { known.vendor } else { self.vendor.trim() }),
            name: intern(self.name.trim()),
            vid: self.usb.vid,
            pid: Some(self.usb.pid),
            interface: known.interface,
            usage_page: known.usage_page,
            usage: known.usage,
            collection: known.collection,
            experimental: true,
        })
    }

    /// [`DeviceRule::entry`] for as long as the program runs, as detection reports
    /// its entries (`&'static`). Each entry is kept once: loading the same rules
    /// again for every rescan hands out the same one instead of keeping another.
    pub fn kept_entry(&self) -> Option<&'static SupportedDevice> {
        static KEPT: Mutex<Vec<&'static SupportedDevice>> = Mutex::new(Vec::new());
        let entry = self.entry()?;
        let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(e) = kept.iter().copied().find(|e| **e == entry) {
            return Some(e);
        }
        let e: &'static SupportedDevice = Box::leak(Box::new(entry));
        kept.push(e);
        Some(e)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(json: serde_json::Value) -> Result<DeviceRule, String> {
        DeviceRule::parse(&json.to_string())
    }

    /// A rule like the ASUS Aura LED controller 0b05:19af, a lighting device. (It was
    /// a UNI HUB SL-INF, whose driver runs fans: such a rule is refused now, see
    /// `a_rule_never_names_a_device_whose_driver_runs_fans`.)
    fn sample() -> serde_json::Value {
        serde_json::json!({
            "id": "asus.aura_rev2", "name": "Aura LED controller (rev. 2)", "vendor": "ASUS",
            "usb": { "vid": "0b05", "pid": "0x19F1" }, "like": { "vid": 2821, "pid": "19af" }
        })
    }

    #[test]
    fn a_rule_copies_the_known_device() {
        let r = rule(sample()).unwrap();
        assert_eq!(r.usb, UsbId { vid: 0x0b05, pid: 0x19f1 });
        assert_eq!(r.like.pid, 0x19af);
        let known = r.known().unwrap();
        assert_eq!(known.driver, crate::asus_aura_usb::DRIVER);
        let e = r.entry().unwrap();
        assert_eq!((e.vid, e.pid), (0x0b05, Some(0x19f1)));
        assert_eq!((e.driver, e.interface, e.usage_page, e.usage), (known.driver, known.interface, known.usage_page, known.usage));
        assert_eq!(e.name, "Aura LED controller (rev. 2)");
        assert!(e.experimental);
        // Interned: loading the rule again doesn't keep another copy.
        assert!(std::ptr::eq(e.name, r.entry().unwrap().name));
        // Kept once as a whole entry, too; another name is another entry.
        let kept = r.kept_entry().unwrap();
        assert_eq!(*kept, e);
        assert!(std::ptr::eq(kept, rule(sample()).unwrap().kept_entry().unwrap()));
        let mut renamed = r.clone();
        renamed.name = "Aura LED controller (rev. 3)".into();
        assert_eq!(renamed.kept_entry().unwrap().name, "Aura LED controller (rev. 3)");
        assert!(!std::ptr::eq(kept, renamed.kept_entry().unwrap()));
        let text = serde_json::to_string(&r).unwrap();
        assert!(text.contains("\"19f1\"") && text.contains("\"19af\""), "{text}");
        assert_eq!(DeviceRule::parse(&text).unwrap(), r);
    }

    /// The UNI HUB SL-INF's driver runs fans: a rule like it is refused when it is
    /// read, as every rule like a device whose driver runs fans, a pump or power.
    #[test]
    fn a_rule_never_names_a_device_whose_driver_runs_fans() {
        let mut j = sample();
        j["like"] = serde_json::json!({ "vid": "0cf2", "pid": "a102" });
        let e = rule(j).unwrap_err();
        assert_eq!(e, "like 0cf2:a102: its driver runs fans, a pump or power; a rule can't open another device with it");
        // The Lighting Node's Commander Pro (fans) is refused, its Lighting Node Pro
        // (lighting only for another id) isn't.
        let like = |pid: u16| {
            let mut j = sample();
            j["like"] = serde_json::json!({ "vid": "1b1c", "pid": format!("{pid:04x}") });
            rule(j)
        };
        assert!(like(0x0C10).unwrap_err().contains("runs fans"));
        assert!(like(0x1D00).unwrap_err().contains("runs fans"));
        assert!(like(0x0C0B).is_ok());
    }

    /// Every HID driver that runs fans, a pump or power: refused as a rule's
    /// `like`, each of its devices, unless the device is one of
    /// [`RULE_GETS_LIGHTING_ONLY`]. The drivers are named here, so a new one fails
    /// this test until somebody decides about it (refused, or a lighting-only
    /// variant proven by its tests). Every other HID driver's devices with exact
    /// ids may be named.
    #[test]
    fn a_rule_can_name_no_device_of_a_driver_that_runs_fans_a_pump_or_power() {
        const REFUSED: &[&str] = &[
            "corsair_lighting_node",
            "corsair_commander_core",
            "corsair_icue_link",
            "corsair_hydro",
            "arctic_fan_controller",
            "razer_fan_controller",
            "msi_coreliquid",
            "asus_ryujin",
            "corsair_psu",
            "lianli_uni_hub_slinf",
            "lianli_uni_hub",
            "lianli_tl_fan",
            "lianli_galahad2_trinity",
            "nzxt",
            "thermaltake",
            "bequiet_io",
            "aquacomputer",
            "msi_psu",
            "nzxt_e_psu",
        ];
        let runs = |d: &crate::Descriptor| [Control::Fans, Control::Pump, Control::Power].into_iter().any(|c| d.has(c));
        let hid = || crate::DRIVERS.iter().filter(|d| matches!(d.open, crate::Open::Hid(_)));
        let found: Vec<&str> = hid().filter(|d| runs(d)).map(|d| d.id).collect();
        assert_eq!(found, REFUSED, "a HID driver that runs fans, a pump or power came or went: decide about its rules");
        let mut excepted = 0;
        for d in hid() {
            for e in d.devices.iter().filter(|e| e.pid.is_some() && !e.any_vendor()) {
                let like = UsbId { vid: e.vid, pid: e.pid.unwrap() };
                let mut j = sample();
                j["like"] = serde_json::json!({ "vid": format!("{:04x}", like.vid), "pid": format!("{:04x}", like.pid) });
                // Another free id, should the sample's be the device's own.
                j["usb"] = serde_json::json!({ "vid": "0b05", "pid": "19f0" });
                let checked = rule(j);
                // `known_hid` takes the first entry of these ids.
                let first = known_hid(like).unwrap();
                if !runs(crate::descriptor(first.driver).unwrap()) {
                    assert!(may_be_like(first), "{} {}", e.vendor, e.name);
                    assert!(checked.is_ok(), "{} {}: {checked:?}", e.vendor, e.name);
                } else if RULE_GETS_LIGHTING_ONLY.contains(&(first.driver, like)) {
                    excepted += 1;
                    assert!(checked.is_ok(), "{} {}: {checked:?}", e.vendor, e.name);
                } else {
                    assert!(!may_be_like(first), "{} {}", e.vendor, e.name);
                    let e = checked.unwrap_err();
                    assert!(e.contains("runs fans, a pump or power"), "{e}");
                }
            }
        }
        assert_eq!(excepted, RULE_GETS_LIGHTING_ONLY.len(), "every excepted device is a HID device of its driver");
    }

    /// A rule like the sample's Aura controller for the device `usb`.
    fn taking(usb: UsbId) -> Result<DeviceRule, String> {
        let mut j = sample();
        j["usb"] = serde_json::json!({ "vid": format!("{:04x}", usb.vid), "pid": format!("{:04x}", usb.pid) });
        rule(j)
    }

    /// Every id of every driver's list of ids it never opens ([`NEVER_OPEN`]) is
    /// refused as a rule's `usb`, with that driver's reason; the ids such a list
    /// leaves to another driver as devices Candela supports.
    #[test]
    fn no_rule_takes_an_id_a_driver_never_opens() {
        let mut checked = 0;
        for list in NEVER_OPEN {
            assert!(crate::descriptor(list.driver).is_some(), "{}", list.driver);
            for &(vid, pid, why) in list.ids {
                let id = UsbId { vid, pid };
                if list.elsewhere.contains(&(vid, pid)) {
                    assert!(taking(id).unwrap_err().contains("already supports"), "{id}");
                    continue;
                }
                let e = taking(id).unwrap_err();
                // The first list that has the id gives the reason.
                let (_, _, first) = never_opened().find(|&(_, n, _)| n == id).unwrap();
                assert_eq!(e, format!("usb {id}: {first}; a rule can't open it"), "{}", list.driver);
                assert!(!why.is_empty(), "{} {id}", list.driver);
                checked += 1;
            }
            for &(vid, pid) in list.elsewhere {
                assert!(list.ids.iter().any(|&(v, p, _)| (v, p) == (vid, pid)), "{} {vid:04x}:{pid:04x}", list.driver);
            }
        }
        assert!(checked > 200, "{checked}");
        // Ids that aren't on a list stay free.
        assert!(may_take(UsbId { vid: 0x0b05, pid: 0x19f1 }).is_ok());
    }

    /// The id the EVGA and old NZXT Asetek coolers share is in `asetek`'s table only as
    /// recognised: a rule naming it gets `nzxt`'s reason, not "already supports".
    #[test]
    fn a_model_only_recognised_is_refused_with_the_reason_of_the_list_that_never_opens_it() {
        let b200 = UsbId { vid: 0x2433, pid: 0xB200 };
        assert!(crate::supported_devices().iter().any(|e| e.vid == b200.vid && e.pid == Some(b200.pid)));
        assert!(!already_supported(b200));
        let e = may_take(b200).unwrap_err();
        assert!(e.contains("Asetek's id") && e.ends_with("a rule can't open it"), "{e}");
        // Its ten Corsair neighbours are driven, so they are "already supported".
        assert!(may_take(UsbId { vid: 0x1B1C, pid: 0x0C12 }).unwrap_err().contains("already supports"));
    }

    /// The registry holds only ids nothing may open: none a driver of this crate
    /// supports (those a list leaves to another driver are its `elsewhere`, each one
    /// a supported device). The service checks the screens' (`device_rules`).
    #[test]
    fn the_registry_holds_only_ids_nothing_opens() {
        let supported: Vec<String> =
            never_opened().filter(|&(_, id, _)| already_supported(id)).map(|(d, id, _)| format!("{d} {id}")).collect();
        assert!(supported.is_empty(), "opened by a driver, so `elsewhere` of its list: {supported:?}");
        for list in NEVER_OPEN {
            for &(vid, pid) in list.elsewhere {
                let id = UsbId { vid, pid };
                assert!(already_supported(id), "{} {id}: nothing else opens it, so it belongs to the registry", list.driver);
            }
        }
    }

    /// Every list of ids a driver never opens is in the registry: a driver's
    /// constant with such a name is found in the sources, and its driver must be one
    /// of [`NEVER_OPEN`]'s or named here with why its list holds no such ids.
    #[test]
    fn every_drivers_list_of_ids_it_never_opens_is_collected() {
        const NAMES: &[&str] =
            &["NEVER", "NEVER_OPEN", "NEVER_OPENED", "LEFT_ALONE", "LEFT_OUT", "CLOSED", "FOREIGN", "UPDATE_MODE", "UPDATE_PID"];
        const NOT_IDS: &[(&str, &str)] = &[
            // Firmware versions of the monitors' layouts, not USB ids.
            ("msi_monitor", "LEFT_OUT"),
            // The registry itself.
            ("rules", "NEVER_OPEN"),
            // Rims by the model name the wheel base reports, not USB ids.
            ("moza_wheel", "LEFT_ALONE"),
            // The AXi known by name only are in its table, listed as not driven: a
            // rule for them is refused as for any device Candela supports.
            ("corsair_axi", "LEFT_OUT"),
        ];
        let src = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/src"));
        let mut files = vec![src.to_path_buf()];
        let mut found = Vec::new();
        while let Some(path) = files.pop() {
            if path.is_dir() {
                files.extend(std::fs::read_dir(&path).unwrap().map(|e| e.unwrap().path()));
                continue;
            }
            let rel = path.strip_prefix(src).unwrap().to_string_lossy().into_owned();
            if !rel.ends_with(".rs") || rel.contains("tests") {
                continue;
            }
            let driver = rel.split(['/', '\\']).next().unwrap().trim_end_matches(".rs").to_string();
            for line in std::fs::read_to_string(&path).unwrap().lines() {
                let line = line.trim_start();
                let line = ["pub(crate) ", "pub(super) ", "pub "].iter().fold(line, |l, p| l.strip_prefix(p).unwrap_or(l));
                if let Some(name) = NAMES.iter().find(|n| line.starts_with(&format!("const {n}:"))) {
                    found.push((driver.clone(), *name));
                }
            }
        }
        assert!(found.len() >= 20, "{found:?}");
        let collected = |d: &str| NEVER_OPEN.iter().any(|l| l.driver == d);
        for (driver, name) in found {
            assert!(
                collected(&driver) || NOT_IDS.contains(&(driver.as_str(), name)),
                "{driver}::{name}: add it to rules::NEVER_OPEN, or say here why it holds no ids"
            );
        }
    }

    /// How a driver with settings treats a device a rule opened: its `settings_for`,
    /// the checks its `open` makes before anything is opened. `None`: refused; else
    /// whether the device's settings are offered and written.
    type SettingsFor = fn(u16, u16, &SupportedDevice) -> Option<bool>;

    /// Every HID driver with settings ([`Control::Settings`]), by how it opens a
    /// device a rule names as one of its own, and `logitech_hidpp`, whose headsets
    /// have settings its descriptor doesn't name.
    const SETTINGS_FOR_RULES: &[(&str, SettingsFor)] = &[
        // Opened without the settings a headset keeps (`models::find_for_rule`).
        (crate::corsair_peripherals::DRIVER, crate::corsair_peripherals::settings_for),
        // Opened without settings (their `own_ids`).
        (crate::hyperx_cloud::DRIVER, crate::hyperx_cloud::settings_for),
        (crate::hyperx_headset::DRIVER, crate::hyperx_headset::settings_for),
        (crate::steelseries::DRIVER, crate::steelseries::settings_for),
        (crate::logitech_hidpp::DRIVER, crate::logitech_hidpp::settings_for),
        // Refused: only their own listed ids are opened (their `model_of`).
        (crate::logitech_centurion::DRIVER, crate::logitech_centurion::settings_for),
        (crate::astro_gen5::DRIVER, crate::astro_gen5::settings_for),
    ];

    /// HID drivers with settings that a device a rule opened may get, because the
    /// device keeps none of them, with why (from the driver's description).
    const SETTINGS_NOT_KEPT: &[(&str, &str)] = &[(
        crate::astro::DRIVER,
        "the base station applies its settings at once and forgets them when it is \
         unplugged; the save that would keep them is never sent",
    )];

    /// No device a rule opened gets settings it would keep: every HID driver with
    /// settings refuses it, opens it without them, or is named in
    /// [`SETTINGS_NOT_KEPT`]. For each device a rule may name, its own ids get what
    /// the driver gives them, and other ids (another vendor's, another product's of
    /// the vendor) no settings.
    #[test]
    fn a_device_a_rule_opened_gets_no_settings_it_would_keep() {
        let with_settings: Vec<&str> = crate::DRIVERS
            .iter()
            .filter(|d| matches!(d.open, crate::Open::Hid(_)) && d.has(Control::Settings))
            .map(|d| d.id)
            .collect();
        assert!(with_settings.len() >= 7, "{with_settings:?}");
        for id in &with_settings {
            let checked = SETTINGS_FOR_RULES.iter().any(|(d, _)| d == id);
            let not_kept = SETTINGS_NOT_KEPT.iter().any(|(d, _)| d == id);
            assert!(checked != not_kept, "{id}: add it to SETTINGS_FOR_RULES, or to SETTINGS_NOT_KEPT with why");
        }
        for (driver, why) in SETTINGS_NOT_KEPT {
            assert!(with_settings.contains(driver) && !why.is_empty(), "{driver}");
        }
        for &(driver, settings_for) in SETTINGS_FOR_RULES {
            let d = crate::descriptor(driver).unwrap();
            assert!(matches!(d.open, crate::Open::Hid(_)), "{driver}");
            let mut ruled = 0;
            for e in d.devices.iter().filter(|e| may_be_like(e)) {
                let pid = e.pid.unwrap();
                assert!(settings_for(e.vid, pid, e).is_some(), "{driver} {}: its own ids are opened", e.name);
                for (vid, real) in [(0x1234, 0x5678), (e.vid, pid ^ 0x0001), (e.vid ^ 0x0001, pid)] {
                    assert_ne!(
                        settings_for(vid, real, e),
                        Some(true),
                        "{driver} {}: a rule's {vid:04x}:{real:04x} would get settings",
                        e.name
                    );
                    ruled += 1;
                }
            }
            assert!(ruled > 0, "{driver}: no device a rule may name");
        }
        // The drivers that open such a device do so without settings, and the
        // headsets' own ids get them.
        let headset = |driver: &str, pid: u16| {
            let e = crate::descriptor(driver).unwrap().devices.iter().find(|e| e.pid == Some(pid)).unwrap();
            let settings_for = SETTINGS_FOR_RULES.iter().find(|(d, _)| *d == driver).unwrap().1;
            (settings_for(e.vid, pid, e), settings_for(0x1234, 0x5678, e))
        };
        assert_eq!(headset(crate::steelseries::DRIVER, 0x22A1), (Some(true), Some(false)));
        assert_eq!(headset(crate::corsair_peripherals::DRIVER, 0x0A64), (Some(true), Some(false)));
        assert_eq!(headset(crate::logitech_hidpp::DRIVER, 0x0AB5), (Some(true), Some(false)));
    }

    #[test]
    fn mistakes_are_named() {
        let bad = |edit: &dyn Fn(&mut serde_json::Value), needle: &str| {
            let mut j = sample();
            edit(&mut j);
            let e = rule(j).unwrap_err();
            assert!(e.contains(needle), "{e:?} should mention {needle:?}");
        };
        bad(&|j| j["id"] = "Nope Nope".into(), "id");
        bad(&|j| j["name"] = " ".into(), "name is empty");
        bad(&|j| j["like"]["pid"] = "ffff".into(), "not a device Candela supports");
        bad(&|j| j["usb"] = j["like"].clone(), "same ids");
        let node = crate::corsair_lighting_node::SUPPORTED[1];
        bad(
            &|j| j["usb"] = serde_json::json!({ "vid": node.vid, "pid": node.pid.unwrap() }),
            "already supports",
        );
        bad(&|j| j["usb"]["pid"] = "12345".into(), "hex");
        bad(&|j| j["usb"]["vid"] = serde_json::json!(70000), "0 to 0xffff");
        bad(&|j| j["format"] = "candela.device/2".into(), "format");
    }

    /// The page about device rules (`docs/develop/devices/`): its example loads, and it
    /// has a word on every field.
    #[test]
    fn the_documentation_has_every_field_and_its_example_loads() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/develop/devices/device-rules-and-components.md");
        let page = std::fs::read_to_string(path).unwrap();
        let example = page.split("```json rule\n").nth(1).unwrap().split("```").next().unwrap();
        let mut rule = DeviceRule::parse(example).unwrap();
        (rule.description, rule.author) = ("d".into(), "a".into());
        let part = page.split("\n## Device rules").nth(1).unwrap();
        for key in serde_json::to_value(rule).unwrap().as_object().unwrap().keys() {
            assert!(part.contains(&format!("`{key}`")), "no word on `{key}`");
        }
    }
}
