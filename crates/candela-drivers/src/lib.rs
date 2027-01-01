//! Native USB HID lighting drivers.
//!
//! Each driver module exposes the same two items:
//! - `pub const SUPPORTED: &[SupportedDevice]`: the devices it handles and how to
//!   recognise the right HID interface,
//! - `pub fn open(api: &HidApi, info: &hidapi::DeviceInfo, entry: &'static SupportedDevice)
//!   -> Result<Box<dyn Device>, String>`: opens one matched interface.
//!
//! and has one [`Descriptor`] in [`DRIVERS`] ([`descriptors`]), which every list of
//! drivers is made from: detection here, the module catalogue, the hardware lists
//! and `candela probe` in the service.
//!
//! Drivers talk to hardware through [`hid_util::HidIo`], so every packet sequence can
//! be unit-tested against [`hid_util::MockIo`] without hardware.
//!
//! Device rules ([`rules`], handed to [`detect`] in [`DetectOptions::rules`]) have a
//! driver open further USB ids as a device it knows, with that device's entry.

pub mod acer_nitro;
pub mod alienfx;
pub mod amd_wraith_prism;
pub mod aorus_laptop;
pub mod arctic_fan_controller;
pub mod aquacomputer;
pub mod asetek;
pub mod asrock_polychrome_usb;
pub mod astro;
pub mod astro_gen5;
pub mod asus_aura_usb;
pub mod asus_laptop_keyboard;
mod asus_omni;
mod asus_port;
pub mod asus_rog_keyboard;
pub mod asus_rog_monitor;
pub mod asus_rog_mouse;
pub mod asus_ryujin;
pub mod bequiet_io;
pub mod cooler_master;
pub mod controllers;
pub mod corsair_axi;
pub mod corsair_commander_core;
mod corsair_guard;
pub mod corsair_hydro;
pub mod corsair_icue_link;
pub mod corsair_lighting_node;
pub mod corsair_peripherals;
pub mod corsair_psu;
pub mod creative_g6;
pub mod das_keyboard;
pub mod descriptors;
mod device_nodes;
pub mod ducky;
pub mod elgato_wave;
pub mod fractal_adjust;
pub mod gigabyte_aorus_mouse;
pub mod gigabyte_rgb_fusion2;
pub mod gigabyte_waterforce;
pub mod hid_lamparray;
pub mod hid_util;
pub mod hp_omen_30l;
pub mod hp_omen_laptop;
pub mod hyperx;
pub mod hyperx_cloud;
pub mod hyperx_headset;
pub mod hyte_nexus;
pub mod ite_laptop;
pub mod jabra_link;
pub mod keychron_qmk;
mod key_grid;
mod laptop_usb;
pub mod lenovo_legion;
pub mod lianli_edge_hub;
pub mod lianli_flex_usb;
pub mod lianli_galahad2_trinity;
mod lianli_kept;
pub mod lianli_strimer_plus;
pub mod lianli_tl_fan;
pub mod lianli_uni_hub;
pub mod lianli_uni_hub_slinf;
pub mod lianli_wireless;
pub mod listing;
pub mod logitech_centurion;
pub mod logitech_hidpp;
mod logitech_interface;
pub mod logitech_wheel;
pub mod logitech_x56;
pub mod moza_wheel;
pub mod msi_coreliquid;
pub mod msi_laptop_keyboard;
pub mod msi_mystic_light;
pub mod msi_psu;
pub mod nzxt;
pub mod nzxt_e_psu;
pub mod own_lighting;
pub mod phanteks_nexlinq;
pub mod poly_dongle;
mod qmk_guard;
pub mod razer;
pub mod razer_fan_controller;
mod read_only;
mod rev_lights;
pub mod roccat;
pub mod rules;
pub mod serial_port;
pub mod sony_playstation;
pub mod steelseries;
pub mod turtle_beach_kp7;
pub mod usb_audio;
pub mod thermaltake;
pub mod usbxpress;
pub mod via;
mod via_keymap;
pub mod virpil_vpc;
pub mod wooting;
pub mod lg_monitor;
pub mod msi_monitor;
pub mod cooler_master_monitor;

pub use descriptors::{Control, DRIVERS, Descriptor, Open, OpenHid, Opened, UsbPart};
pub use listing::{Driven, listed};
pub use read_only::{MakersApp, MakersApps, on_makers_program};

use candela_core::Device;
use hidapi::HidApi;
use std::collections::HashSet;

/// The vendor id of an entry for any maker's devices: the driver of a standard
/// (HID LampArray) matches a device by what it is, its usage page and usage, not
/// by its USB ids. Such a driver leaves alone every device that a maker's own
/// driver or a device rule claims ([`claimed`]).
pub const ANY_VENDOR: u16 = 0;

/// The drivers that only read the fans of a device whose lamps, a HID collection of
/// their own, belong to the LampArray driver: both open the device, each its own
/// collection, and neither keeps the other from it.
pub(crate) const BESIDE_LAMPS: &[&str] = &[phanteks_nexlinq::DRIVER, fractal_adjust::DRIVER];

/// How to recognise one supported device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SupportedDevice {
    /// Driver module name, e.g. `"corsair_lighting_node"`.
    pub driver: &'static str,
    pub vendor: &'static str,
    pub name: &'static str,
    pub vid: u16,
    /// `None` matches any product id from this vendor (filter with usage page instead).
    pub pid: Option<u16>,
    /// Only this HID interface number, if set.
    pub interface: Option<i32>,
    /// Only this HID usage page, if set (needs a backend that reports usage pages).
    pub usage_page: Option<u16>,
    /// Only this HID usage, if set.
    pub usage: Option<u16>,
    /// Only this top-level collection, if set. On Windows every collection of an
    /// interface is a device of its own, `…&col03…` in its path; elsewhere the whole
    /// interface is one device, and this doesn't apply.
    pub collection: Option<u8>,
    /// Untested on real hardware: only opened when experimental drivers are enabled.
    pub experimental: bool,
}

impl SupportedDevice {
    /// Whether this entry matches an enumerated HID interface.
    pub fn matches(&self, info: &hidapi::DeviceInfo) -> bool {
        self.matches_interface(&Interface::of(info))
    }

    /// Whether this entry matches a HID interface described by its parts (see
    /// [`Interface::new`]), as [`detect`] matches them.
    pub fn matches_interface(&self, i: &Interface) -> bool {
        (self.any_vendor() || i.vid == self.vid)
            && self.pid.is_none_or(|p| p == i.pid)
            && self.interface.is_none_or(|n| n == i.number)
            && self.usage_page.is_none_or(|u| u == i.usage_page)
            && self.usage.is_none_or(|u| u == i.usage)
            && self
                .collection
                .is_none_or(|c| i.collection.is_none_or(|p| p == c))
            // Such a device's lamps are never this driver's, nor those of a device
            // this driver leaves to the LampArray driver (its `open` refuses such a
            // device).
            && !((BESIDE_LAMPS.contains(&self.driver)
                || laptop_usb::LEAVE_LAMP_ARRAYS.contains(&self.driver))
                && i.lamps())
            // Nor a LampArray collection a maker's entry happens to fit only because
            // it names no usage page (hid-lamparray.md, 8.6).
            && !(self.blind_to_pages() && i.lamps())
    }

    /// A maker's entry that names no usage page: it would fit any collection of its
    /// interface, a LampArray one too, which is never what it means.
    fn blind_to_pages(&self) -> bool {
        !self.any_vendor() && self.usage_page.is_none()
    }

    /// An entry for any maker's devices (see [`ANY_VENDOR`]).
    pub fn any_vendor(&self) -> bool {
        self.vid == ANY_VENDOR
    }

    /// Whether this entry is the one for an enumerated HID interface: it matches,
    /// and an entry for any maker's devices only where no other driver or device
    /// rule claims the device ([`claimed`]).
    pub fn takes(&self, info: &hidapi::DeviceInfo, rules: &[rules::DeviceRule]) -> bool {
        self.matches(info)
            && !(self.any_vendor() && claimed(info.vendor_id(), info.product_id(), rules))
    }
}

/// Whether a driver for one maker's hardware lists the USB ids `vid:pid` (or every
/// product of `vid`), or a device rule names them: drivers for any maker's devices
/// ([`ANY_VENDOR`]) leave such a device to that driver, even where it also speaks
/// their standard. The drivers of laptops' own lighting (and the Omen 30L's) claim
/// nothing: they leave a device that speaks LampArray to that standard's driver
/// (`laptop_usb.rs`). Those
/// of [`BESIDE_LAMPS`] claim nothing either: they and that driver share a device.
pub fn claimed(vid: u16, pid: u16, rules: &[rules::DeviceRule]) -> bool {
    supported_devices()
        .into_iter()
        .any(|e| {
            !e.any_vendor()
                && e.vid == vid
                && e.pid.is_none_or(|p| p == pid)
                && !laptop_usb::LEAVE_LAMP_ARRAYS.contains(&e.driver)
                && !BESIDE_LAMPS.contains(&e.driver)
        })
        || rules.iter().any(|r| (r.usb.vid, r.usb.pid) == (vid, pid))
}

/// The maker and name to show for a device that `entry` matched, as hidapi lists
/// it: the entry's own, or for an entry of any maker's devices, which can't name
/// them, the device's USB strings.
pub fn found_names(entry: &SupportedDevice, info: &hidapi::DeviceInfo) -> (String, String) {
    if !entry.any_vendor() {
        return (entry.vendor.to_string(), entry.name.to_string());
    }
    let text = |s: Option<&str>| {
        s.map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    };
    (
        text(info.manufacturer_string())
            .unwrap_or_else(|| format!("USB vendor {:04x}", info.vendor_id())),
        text(info.product_string()).unwrap_or_else(|| entry.name.to_string()),
    )
}

/// What entries match an enumerated HID interface on, apart from `hidapi`: so the
/// matching can be tested without hardware, and a caller that lists interfaces
/// itself (`candela probe`) matches exactly as detection does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Interface {
    pub vid: u16,
    pub pid: u16,
    /// The USB interface number; -1 where the platform doesn't tell.
    pub number: i32,
    pub usage_page: u16,
    pub usage: u16,
    /// The top-level collection its Windows path names (see
    /// [`SupportedDevice::collection`]).
    pub collection: Option<u8>,
}

impl Interface {
    /// An interface as hidapi lists it, with its HID `path` (which names the
    /// top-level collection on Windows).
    pub fn new(vid: u16, pid: u16, number: i32, usage_page: u16, usage: u16, path: &str) -> Self {
        Self {
            vid,
            pid,
            number,
            usage_page,
            usage,
            collection: hid_util::path_collection(path),
        }
    }

    /// A LampArray collection.
    fn lamps(&self) -> bool {
        (self.usage_page, self.usage) == (0x59, 0x01)
    }

    pub fn of(info: &hidapi::DeviceInfo) -> Self {
        Self::with_path(info, &info.path().to_string_lossy())
    }

    fn with_path(info: &hidapi::DeviceInfo, path: &str) -> Self {
        Self::new(
            info.vendor_id(),
            info.product_id(),
            info.interface_number(),
            info.usage_page(),
            info.usage(),
            path,
        )
    }
}

/// What detection opens at most once per driver, and leaves alone while it runs: the
/// physical device `info` belongs to (`key`: [`hid_util::physical_key`]), or, on a
/// device that two drivers share ([`BESIDE_LAMPS`], the ROG Omni receiver), its lamps
/// or its keyboard apart from the rest,
/// so one half can be opened again while the other runs. (Where both halves are one
/// Linux node, the paths don't tell them apart, and it stays with the whole device.)
pub fn part_key(info: &hidapi::DeviceInfo, key: String) -> String {
    part_key_of(&Interface::of(info), key)
}

fn part_key_of(i: &Interface, key: String) -> String {
    let shared = i.lamps()
        && supported_devices().into_iter().any(|e| {
            BESIDE_LAMPS.contains(&e.driver) && (e.vid, e.pid) == (i.vid, Some(i.pid))
        });
    let keyboard =
        (i.vid, i.pid, i.usage_page) == (0x0B05, asus_omni::PID, asus_omni::KEYBOARD_PAGE);
    match (shared, keyboard) {
        (true, _) => format!("{key}#lamps"),
        (_, true) => format!("{key}#keyboard"),
        _ => key,
    }
}

/// Detection settings.
#[derive(Clone, Debug, Default)]
pub struct DetectOptions {
    /// Also open devices whose driver entry is marked experimental.
    pub experimental: bool,
    /// Driver module names to skip entirely.
    pub disabled_drivers: Vec<String>,
    /// Device rules ([`rules`]): further USB ids that a supported device's driver
    /// opens as that device. They are tried after every built-in entry, and only
    /// with `experimental` on, as their devices are always experimental.
    pub rules: Vec<rules::DeviceRule>,
    /// HID paths of devices the caller drives already ([`Detected::path`]):
    /// detection leaves them alone, and every other interface of the same physical
    /// device ([`hid_util::physical_key`]), so a rescan never opens a running
    /// device a second time, even when a twin of the same model is to be opened.
    pub skip_paths: Vec<String>,
}

/// The outcome for one matched HID interface.
pub struct Detected {
    /// The entry it matched. For a device a rule matched, the rule's
    /// ([`rules::DeviceRule::entry`]: the rule's ids and names, experimental).
    pub supported: &'static SupportedDevice,
    /// HID path of the matched interface.
    pub path: String,
    /// The ids its driver may give it, by its serial number and by its port: what the
    /// settings may know it by, also when it couldn't be opened. (A few drivers make
    /// theirs another way.)
    pub ids: [String; 2],
    pub result: Result<Box<dyn Device>, String>,
    /// The device rule that matched it, if one did: the driver then opened it as
    /// the known device, so the device names itself after that one.
    pub rule: Option<RuleMatch>,
    /// What the user should know about it even when it opened, such as parts of
    /// it that are left alone (a device on an iCUE LINK hub with no layout).
    pub notes: Vec<String>,
}

/// A device opened through a device rule.
#[derive(Clone, Debug, PartialEq)]
pub struct RuleMatch {
    /// The rule, as loaded.
    pub rule: rules::DeviceRule,
    /// The supported device whose driver opened it, and the entry it was opened
    /// with (`rule.known()`).
    pub known: &'static SupportedDevice,
}

/// The driver called `id` ([`descriptors::find`]).
pub fn descriptor(id: &str) -> Option<&'static Descriptor> {
    descriptors::find(id)
}

/// Every device the native drivers know about, for the UI's hardware list: the
/// HID devices, then the ones [`detect`] doesn't find: on raw USB (the Lian Li
/// wireless controller, the FLEX fans' own USB cable, the Elgato Wave devices and
/// Corsair's older Asetek-made coolers, [`lianli_wireless::detect`],
/// [`lianli_flex_usb::detect`], [`elgato_wave::detect`] and [`asetek::detect`]) and
/// on USB serial ports ([`serial_port::detect`]).
pub fn supported_devices() -> Vec<&'static SupportedDevice> {
    let raw_usb = DRIVERS
        .iter()
        .filter(|d| matches!(d.open, Open::Usb | Open::SerialPort(_)))
        .flat_map(|d| d.devices);
    hid_devices().into_iter().chain(raw_usb).collect()
}

/// The HID drivers' devices, which [`detect`] looks for in the HID device list.
pub(crate) fn hid_devices() -> Vec<&'static SupportedDevice> {
    DRIVERS
        .iter()
        .filter(|d| matches!(d.open, Open::Hid(_)))
        .flat_map(|d| d.devices)
        .collect()
}

/// Opens one matched interface with its driver: the device or why not, and the
/// driver's notes about it.
fn open_with(api: &HidApi, info: &hidapi::DeviceInfo, entry: &'static SupportedDevice) -> Opened {
    match descriptor(entry.driver).map(|d| d.open) {
        Some(Open::Hid(open)) => open(api, info, entry),
        _ => (Err(format!("no driver named {}", entry.driver)), Vec::new()),
    }
}

/// What a driver's `open` gave; if it crashed, that device wasn't opened, and the others
/// are found all the same.
fn guarded(open: impl FnOnce() -> Opened) -> Opened {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(open))
        .unwrap_or_else(|_| (Err("its driver crashed while it was opened".into()), Vec::new()))
}

/// Whether opening a device takes it from a program that runs it: Corsair's hubs leave
/// their hardware mode, or the mode that program put them in, before they say what is
/// connected to them, and go back to hardware mode when that fails. The other drivers
/// leave a device as it is while they open it.
pub fn opening_takes(driver: &str) -> bool {
    [corsair_icue_link::DRIVER, corsair_commander_core::DRIVER].contains(&driver)
}

/// Whether an opening that failed for `why` was given up because another program uses the
/// keyboard (the reason the drivers of VIA, Vial and Keychron give then): nothing was
/// sent, and it may be opened soon.
pub fn opens_later(why: &str) -> bool {
    why.contains(qmk_guard::OPENS_LATER)
}

/// A device rule ready for matching.
#[derive(Clone, Copy, Debug)]
struct RuleEntry<'a> {
    rule: &'a rules::DeviceRule,
    /// Its detection entry (kept for the program's life).
    entry: &'static SupportedDevice,
    /// The supported device it copies.
    known: &'static SupportedDevice,
}

/// The rules that can be used, in order. A rule that no longer checks out (its
/// known device dropped, or its ids now supported) is left out, so a rule handed
/// over unchecked can't take a device from its own driver either.
fn rule_entries(rules: &[rules::DeviceRule]) -> Vec<RuleEntry<'_>> {
    rules
        .iter()
        .filter_map(|rule| {
            if let Err(e) = rule.validate() {
                tracing::debug!("device rule {}: {e}", rule.id);
                return None;
            }
            Some(RuleEntry {
                rule,
                entry: rule.kept_entry()?,
                known: rule.known()?,
            })
        })
        .collect()
}

/// What an enumerated interface matched.
#[derive(Clone, Copy, Debug)]
pub struct Match<'a> {
    /// The entry that matched: a built-in one or a rule's.
    pub entry: &'static SupportedDevice,
    /// The entry its driver opens it with: `entry` itself, or the known device of
    /// the rule.
    pub open_as: &'static SupportedDevice,
    /// The device rule whose entry matched.
    pub rule: Option<&'a rules::DeviceRule>,
}

/// The entry an interface matches: the first built-in one for its maker, else the
/// first rule's, else the first for any maker's devices ([`ANY_VENDOR`]).
fn find_match<'a>(
    table: &[&'static SupportedDevice],
    rules: &[RuleEntry<'a>],
    iface: &Interface,
) -> Option<Match<'a>> {
    let built_in = |any_vendor: bool| {
        let e = table
            .iter()
            .copied()
            .find(|e| e.any_vendor() == any_vendor && e.matches_interface(iface))?;
        Some(Match {
            entry: e,
            open_as: e,
            rule: None,
        })
    };
    if let Some(m) = built_in(false) {
        return Some(m);
    }
    rules
        .iter()
        .find(|r| r.entry.matches_interface(iface))
        .map(|r| Match {
            entry: r.entry,
            open_as: r.known,
            rule: Some(r.rule),
        })
        .or_else(|| built_in(true))
}

/// What becomes of a match.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Admit {
    Open,
    /// Its entry is experimental (every rule's is) and experimental drivers are off.
    Experimental,
    /// The driver that would open it is disabled.
    Disabled,
}

fn admit(m: &Match<'_>, opts: &DetectOptions) -> Admit {
    if m.entry.experimental && !opts.experimental {
        Admit::Experimental
    } else if opts.disabled_drivers.iter().any(|d| d == m.open_as.driver) {
        Admit::Disabled
    } else {
        Admit::Open
    }
}

/// Matches HID interfaces to drivers exactly as [`detect`] does, opening nothing:
/// the first built-in entry that matches, else the first device rule's (of the
/// rules that still check out), else one for any maker's devices.
pub struct Matcher<'a> {
    table: Vec<&'static SupportedDevice>,
    rules: Vec<RuleEntry<'a>>,
    /// The rules as given, for the devices they claim ([`claimed`]).
    claims: &'a [rules::DeviceRule],
}

impl<'a> Matcher<'a> {
    pub fn new(rules: &'a [rules::DeviceRule]) -> Self {
        Self {
            table: hid_devices(),
            rules: rule_entries(rules),
            claims: rules,
        }
    }

    /// What `iface` matches, if anything. A device that a maker's driver or a
    /// device rule claims is theirs, even where it also speaks a standard that a
    /// driver for any maker's devices knows: there that driver matches nothing.
    pub fn find(&self, iface: &Interface) -> Option<Match<'a>> {
        find_match(&self.table, &self.rules, iface)
            .filter(|m| !(m.entry.any_vendor() && claimed(iface.vid, iface.pid, self.claims)))
    }
}

/// HID usage pages of devices no device rule opens: a security key (F1D0), a bar
/// code scanner (8C) and a card reader (8E). Packages never get them, and a capture
/// keeps nothing they send.
pub const PRIVATE_PAGES: [u16; 3] = [0xF1D0, 0x8C, 0x8E];

/// What detection opens of the `listed` interfaces (each with its interface and
/// path), in list order: those that match, that `opts` admits and whose physical
/// device (`key`) has no interface at one of `opts.skip_paths`, at most one per
/// physical device and driver (the first that matches), so devices exposing
/// several matching collections are not opened twice. A rule's match on a
/// physical device with a collection on one of [`PRIVATE_PAGES`] isn't opened.
fn plan<'l, 'r, I: Copy>(
    listed: &'l [(I, Interface, String)],
    key: impl Fn(I) -> String,
    matcher: &Matcher<'r>,
    opts: &DetectOptions,
) -> Vec<(I, Match<'r>, &'l str)> {
    let skipped: HashSet<String> = listed
        .iter()
        .filter(|(_, _, path)| opts.skip_paths.contains(path))
        .map(|&(item, _, _)| key(item))
        .collect();
    let closed: HashSet<String> = listed
        .iter()
        .filter(|(_, iface, _)| PRIVATE_PAGES.contains(&iface.usage_page))
        .map(|&(item, _, _)| key(item))
        .collect();
    let mut seen: HashSet<(&'static str, String)> = HashSet::new();
    let mut out = Vec::new();
    for (item, iface, path) in listed {
        let Some(m) = matcher.find(iface) else {
            continue;
        };
        match admit(&m, opts) {
            Admit::Open => {}
            Admit::Experimental => {
                tracing::info!(
                    "{} {} found but its driver is experimental; enable experimental drivers to use it",
                    m.entry.vendor,
                    m.entry.name
                );
                continue;
            }
            Admit::Disabled => continue,
        }
        let physical = key(*item);
        if let Some(rule) = m.rule
            && closed.contains(&physical)
        {
            tracing::info!("device rule {}: not opened, the device is a security key, scanner or card reader", rule.id);
            continue;
        }
        if skipped.contains(&physical) || !seen.insert((m.open_as.driver, physical)) {
            continue;
        }
        out.push((*item, m, path.as_str()));
    }
    out
}

/// Enumerates HID devices and opens every supported one, then every one a device
/// rule in `opts` describes (with the known device's driver, as that device),
/// leaving alone the devices at `opts.skip_paths`.
///
/// At most one interface is opened per physical device and driver (the first that
/// matches), so devices exposing several matching collections are not opened twice.
pub fn detect(api: &HidApi, opts: &DetectOptions) -> Vec<Detected> {
    let matcher = Matcher::new(&opts.rules);
    let listed: Vec<(&hidapi::DeviceInfo, Interface, String)> = api
        .device_list()
        .map(|info| {
            let path = info.path().to_string_lossy().into_owned();
            (info, Interface::with_path(info, &path), path)
        })
        .collect();
    let mut out = Vec::new();
    for (info, m, path) in plan(&listed, |i| part_key(i, hid_util::physical_key(i)), &matcher, opts) {
        let (result, mut notes) = guarded(|| open_with(api, info, m.open_as));
        // Only Windows has Dynamic Lighting: elsewhere nothing else drives those lamps.
        if result.is_ok() && cfg!(windows) {
            let beside = lamps_beside(&listed, hid_util::physical_key, info, &m, &notes);
            notes.extend(beside);
        }
        out.push(Detected {
            supported: m.entry,
            path: path.to_string(),
            ids: detected_ids(api, info, m.open_as.driver),
            result,
            rule: m.rule.map(|rule| RuleMatch {
                rule: rule.clone(),
                known: m.open_as,
            }),
            notes,
        });
    }
    out
}

/// The note for a device a maker's driver opened while the HID list shows a LampArray
/// collection on the same physical device (`key`): Windows may drive the same lights
/// (hid-lamparray.md, 8.6). None for the LampArray driver, for the drivers that share
/// a device with it ([`BESIDE_LAMPS`]), and where the driver's own `notes` say so.
fn lamps_beside<I: Copy>(
    listed: &[(I, Interface, String)],
    key: impl Fn(I) -> String,
    opened: I,
    m: &Match<'_>,
    notes: &[String],
) -> Option<String> {
    let said = notes.iter().any(|n| n.contains("Dynamic Lighting"));
    if m.entry.any_vendor() || BESIDE_LAMPS.contains(&m.open_as.driver) || said {
        return None;
    }
    let here = key(opened);
    let lamps = listed.iter().any(|(item, i, _)| i.lamps() && key(*item) == here);
    lamps.then(|| {
        format!(
            "{} {}: Windows' Dynamic Lighting may drive the same lights.",
            m.entry.vendor, m.entry.name
        )
    })
}

/// The collection a driver names a device after when detection matched another.
type NamedAfter = fn(&HidApi, &hidapi::DeviceInfo) -> hidapi::DeviceInfo;

/// The drivers that may name a device after another of its collections than the one
/// detection matched, each with the one it names it after.
const NAMED_AFTER: &[(&str, NamedAfter)] = &[
    (roccat::DRIVER, roccat::named_after),
    // The collection `laptop_usb::open_lighting` opens.
    (logitech_x56::DRIVER, logitech_x56::named_after),
    (creative_g6::DRIVER, creative_g6::named_after),
    (lenovo_legion::DRIVER, lenovo_legion::named_after),
    (alienfx::DRIVER, alienfx::named_after),
    (asus_laptop_keyboard::DRIVER, asus_laptop_keyboard::named_after),
];

/// The ids a matched interface's device may have in the settings ([`Detected::ids`]):
/// those of the interface itself, or of the collection its driver names the device
/// after where that is another ([`NAMED_AFTER`]).
fn detected_ids(api: &HidApi, info: &hidapi::DeviceInfo, driver: &str) -> [String; 2] {
    let named;
    let info = match NAMED_AFTER.iter().find(|(d, _)| *d == driver) {
        Some((_, after)) => {
            named = after(api, info);
            &named
        }
        None => info,
    };
    [hid_util::device_id(driver, info), hid_util::port_id(driver, info)]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn iface(vid: u16, pid: u16, number: i32) -> Interface {
        Interface {
            vid,
            pid,
            number,
            usage_page: 0xFF72,
            usage: 0xA1,
            collection: None,
        }
    }

    /// The ASUS Aura LED controller 0b05:19af, a lighting device a rule may name.
    fn aura() -> &'static SupportedDevice {
        rules::known_hid(rules::UsbId {
            vid: 0x0B05,
            pid: 0x19AF,
        })
        .unwrap()
    }

    /// A rule for `0cf2:<pid>` like the Aura controller. (It used to be like a UNI
    /// HUB SL-INF, whose driver runs fans: a rule can't name that any more, see
    /// `a_rule_like_a_fan_hub_opens_nothing`.)
    fn hub_rule(pid: &str) -> rules::DeviceRule {
        let json = serde_json::json!({
            "id": format!("test.hub_{pid}"), "name": format!("Hub {pid}"),
            "usb": { "vid": "0cf2", "pid": pid }, "like": { "vid": "0b05", "pid": "19af" }
        });
        rules::DeviceRule::parse(&json.to_string()).unwrap()
    }

    #[test]
    fn a_driver_that_crashes_only_loses_its_own_device() {
        let (result, notes) = guarded(|| panic!("half-way through"));
        assert_eq!(result.err().as_deref(), Some("its driver crashed while it was opened"));
        assert!(notes.is_empty());
        let (result, notes) = guarded(|| (Err("no answer".into()), vec!["a note".into()]));
        assert_eq!((result.err().as_deref(), notes.len()), (Some("no answer"), 1));
    }

    #[test]
    fn interfaces_match_like_hidapi_infos() {
        let hub = lianli_uni_hub_slinf::SUPPORTED[0];
        let mut i = iface(hub.vid, hub.pid.unwrap(), hub.interface.unwrap_or(0));
        i.usage_page = hub.usage_page.unwrap_or(0);
        i.usage = hub.usage.unwrap_or(0);
        assert!(hub.matches_interface(&i));
        assert!(!hub.matches_interface(&Interface { pid: 0xA1FF, ..i }));
        // A collection only counts where the path names one (Windows).
        let collection = SupportedDevice {
            collection: Some(2),
            ..hub
        };
        assert!(collection.matches_interface(&i));
        assert!(collection.matches_interface(&Interface {
            collection: Some(2),
            ..i
        }));
        assert!(!collection.matches_interface(&Interface {
            collection: Some(3),
            ..i
        }));
    }

    #[test]
    fn rules_match_after_the_built_in_entries() {
        let table = hid_devices();
        let known = aura();
        let (a, b) = (hub_rule("a1f0"), hub_rule("a1f1"));
        let rules_in = [a.clone(), b];
        let rules = rule_entries(&rules_in);
        assert_eq!(rules.len(), 2);
        let like = |pid: u16| Interface {
            pid,
            number: known.interface.unwrap_or(0),
            usage_page: known.usage_page.unwrap_or(0),
            usage: known.usage.unwrap_or(0),
            ..iface(0x0CF2, 0, 0)
        };
        // The known device itself: its own entry, no rule.
        let m = find_match(&table, &rules, &Interface { vid: known.vid, ..like(0x19AF) }).unwrap();
        assert!(std::ptr::eq(m.entry, known) && std::ptr::eq(m.open_as, known) && m.rule.is_none());
        // The rule's ids: the rule's entry, opened as the known device.
        let m = find_match(&table, &rules, &like(0xA1F0)).unwrap();
        assert_eq!(
            (m.entry.pid, m.entry.name, m.entry.experimental),
            (Some(0xA1F0), "Hub a1f0", true)
        );
        assert!(std::ptr::eq(m.open_as, known));
        assert_eq!(m.rule, Some(&a));
        assert_eq!(
            find_match(&table, &rules, &like(0xA1F1))
                .unwrap()
                .entry
                .name,
            "Hub a1f1"
        );
        // The known device's interface filters apply to the new ids too.
        let other_interface = Interface {
            usage_page: known.usage_page.map_or(1, |u| u ^ 1),
            number: known.interface.map_or(0, |n| n + 1),
            ..like(0xA1F0)
        };
        assert!(find_match(&table, &rules, &other_interface).is_none());
        assert!(find_match(&table, &rules, &like(0xA1F2)).is_none());
        // Without rules, nothing but the built-in entries.
        assert!(find_match(&table, &[], &like(0xA1F0)).is_none());
    }

    #[test]
    fn a_rule_never_takes_a_device_a_driver_supports() {
        // A rule for ids a driver handles doesn't pass its checks, so it is left out.
        let node = corsair_lighting_node::SUPPORTED[1];
        let mut rule = hub_rule("a1f0");
        rule.usb = rules::UsbId {
            vid: node.vid,
            pid: node.pid.unwrap(),
        };
        assert!(rule.validate().is_err());
        assert!(rule_entries(std::slice::from_ref(&rule)).is_empty());
        // Were it used all the same, the built-in entry would still win the device.
        let forced = RuleEntry {
            rule: &rule,
            entry: rule.kept_entry().unwrap(),
            known: rule.known().unwrap(),
        };
        // On the interface of the device the rule names (the Aura controller's).
        let i = iface(node.vid, node.pid.unwrap(), forced.known.interface.unwrap_or(1));
        assert!(forced.entry.matches_interface(&i));
        let m = find_match(&hid_devices(), &[forced], &i).unwrap();
        assert_eq!(m.entry.driver, corsair_lighting_node::DRIVER);
        assert!(m.rule.is_none());
    }

    /// A rule like the UNI HUB SL-INF, whose driver runs fans, as it would come from
    /// a file written before such rules were refused, or handed over unchecked:
    /// detection matches nothing with it, experimental drivers on, and no driver
    /// for any maker takes its device either (the rule still claims it).
    #[test]
    fn a_rule_like_a_fan_hub_opens_nothing() {
        let hub = lianli_uni_hub_slinf::SUPPORTED[0];
        let rule = rules::DeviceRule {
            like: rules::UsbId {
                vid: hub.vid,
                pid: hub.pid.unwrap(),
            },
            ..hub_rule("a1f0")
        };
        assert!(rule.validate().unwrap_err().contains("runs fans, a pump or power"));
        assert!(rule_entries(std::slice::from_ref(&rule)).is_empty());
        let rules_in = [rule];
        let matcher = Matcher::new(&rules_in);
        let at = |usage_page, usage| {
            Interface::new(0x0CF2, 0xA1F0, hub.interface.unwrap(), usage_page, usage, "/dev/hidraw7")
        };
        let listed = vec![
            (0, at(hub.usage_page.unwrap(), hub.usage.unwrap()), "hub".to_string()),
            (1, at(0x59, 0x01), "lamps".to_string()),
        ];
        for (_, i, _) in &listed {
            assert!(matcher.find(i).is_none(), "{i:?}");
        }
        let opts = DetectOptions {
            experimental: true,
            rules: rules_in.to_vec(),
            ..Default::default()
        };
        assert!(plan(&listed, |i: usize| i.to_string(), &matcher, &opts).is_empty());
        // The hub itself is still its driver's.
        let own = Interface {
            pid: hub.pid.unwrap(),
            ..listed[0].1
        };
        assert_eq!(matcher.find(&own).unwrap().entry.driver, lianli_uni_hub_slinf::DRIVER);
    }

    /// The UNI HUB SL-INF's entry as a device that isn't experimental (every HID
    /// driver is, for now).
    static TRUSTED: SupportedDevice = SupportedDevice {
        experimental: false,
        ..lianli_uni_hub_slinf::SUPPORTED[0]
    };

    #[test]
    fn rule_devices_open_only_with_experimental_drivers() {
        let table = hid_devices();
        let rules_in = [hub_rule("a1f0")];
        let rules = rule_entries(&rules_in);
        let known = rules[0].known;
        let i = Interface {
            pid: 0xA1F0,
            number: known.interface.unwrap_or(0),
            usage_page: known.usage_page.unwrap_or(0),
            usage: known.usage.unwrap_or(0),
            ..iface(0x0CF2, 0, 0)
        };
        let m = find_match(&table, &rules, &i).unwrap();
        let off = DetectOptions::default();
        assert_eq!(admit(&m, &off), Admit::Experimental);
        let on = DetectOptions {
            experimental: true,
            ..Default::default()
        };
        assert_eq!(admit(&m, &on), Admit::Open);
        // A rule's device needs experimental drivers even when the device it copies
        // doesn't.
        let trusted = Match {
            open_as: &TRUSTED,
            ..m
        };
        assert_eq!(admit(&trusted, &off), Admit::Experimental);
        let own = Match {
            entry: &TRUSTED,
            open_as: &TRUSTED,
            rule: None,
        };
        assert_eq!(admit(&own, &off), Admit::Open);
        // The known device's driver is the one that counts as disabled.
        let disabled = DetectOptions {
            experimental: true,
            disabled_drivers: vec![known.driver.to_string()],
            ..Default::default()
        };
        assert_eq!(admit(&m, &disabled), Admit::Disabled);
    }

    /// A NexLinq hub: its fans and its lamps are two drivers', side by side.
    #[test]
    fn a_shared_device_is_opened_by_both_drivers_and_each_half_again_alone() {
        let hub = phanteks_nexlinq::SUPPORTED[1];
        let part = |page, usage, col: &str| {
            Interface::new(hub.vid, hub.pid.unwrap(), 2, page, usage, &format!("x&col{col}#1"))
        };
        let listed = [
            (0, part(0xFF00, 1, "01"), "fans".to_string()),
            (1, part(0x59, 1, "02"), "lamps".to_string()),
        ];
        let key = |i: usize| part_key_of(&listed[i].1, "hub".into());
        let matcher = Matcher::new(&[]);
        let opened = |skip: &[&str]| {
            let opts = DetectOptions {
                experimental: true,
                skip_paths: skip.iter().map(|s| s.to_string()).collect(),
                ..Default::default()
            };
            plan(&listed, key, &matcher, &opts)
                .into_iter()
                .map(|(_, m, path)| (m.entry.driver, path.to_string()))
                .collect::<Vec<_>>()
        };
        let fans = (phanteks_nexlinq::DRIVER, "fans".to_string());
        let lamps = (hid_lamparray::DRIVER, "lamps".to_string());
        assert_eq!(opened(&[]), [fans.clone(), lamps.clone()]);
        assert_eq!(opened(&["fans"]), [lamps]);
        assert_eq!(opened(&["lamps"]), [fans]);
        assert!(!claimed(hub.vid, hub.pid.unwrap(), &[]));
        // Any other device stays one, lamps or not.
        let other = Interface { pid: 0x0001, ..listed[1].1 };
        assert_eq!(part_key_of(&other, "k".into()), "k");
    }

    /// Two UNI HUB SL-INF hubs of one model: interfaces 0 and 1 of hub `a`, and
    /// interface 1 of hub `b`, with their physical-device keys (items index them).
    /// Like every UNI hub, both report one serial number (`6243168001` on the units
    /// seen so far): only where they are plugged in tells them apart.
    fn twin_hubs() -> (Vec<(usize, Interface, String)>, [String; 3]) {
        let hub = lianli_uni_hub_slinf::SUPPORTED[0];
        let lighting = Interface::new(
            hub.vid,
            hub.pid.unwrap(),
            1,
            hub.usage_page.unwrap(),
            hub.usage.unwrap(),
            "",
        );
        let other = Interface {
            number: 0,
            usage_page: 0x0001,
            ..lighting
        };
        let listed = vec![
            (0, other, "a-if0".to_string()),
            (1, lighting, "a-if1".to_string()),
            (2, lighting, "b-if1".to_string()),
        ];
        let key = |usb: &str, path: &str| {
            hid_util::physical_key_of(hub.vid, hub.pid.unwrap(), Some("6243168001"), Some(usb), path)
        };
        let (a, b) = ("usb-0000:00:14.0-4.2", "usb-0000:00:14.0-4.3");
        (listed, [key(a, "a-if0"), key(a, "a-if1"), key(b, "b-if1")])
    }

    #[test]
    fn detection_opens_each_physical_device_once_and_leaves_skipped_ones_alone() {
        let (listed, keys) = twin_hubs();
        let matcher = Matcher::new(&[]);
        let opts = DetectOptions {
            experimental: true,
            ..Default::default()
        };
        let paths = |opts: &DetectOptions| -> Vec<String> {
            plan(&listed, |i: usize| keys[i].clone(), &matcher, opts)
                .into_iter()
                .map(|(_, m, path)| {
                    assert_eq!(m.entry.driver, lianli_uni_hub_slinf::DRIVER);
                    path.to_string()
                })
                .collect()
        };
        assert_eq!(paths(&opts), ["a-if1", "b-if1"]);
        // Hub a runs: its twin is opened alone. Any of a's paths stands for all of it.
        for running in ["a-if1", "a-if0"] {
            let skip = DetectOptions {
                skip_paths: vec![running.to_string()],
                ..opts.clone()
            };
            assert_eq!(paths(&skip), ["b-if1"], "{running}");
        }
        let both = DetectOptions {
            skip_paths: vec!["a-if1".into(), "b-if1".into()],
            ..opts.clone()
        };
        assert!(paths(&both).is_empty());
        // A path that isn't listed (a device unplugged meanwhile) skips nothing.
        let gone = DetectOptions {
            skip_paths: vec!["c-if1".into()],
            ..opts.clone()
        };
        assert_eq!(paths(&gone).len(), 2);
        // Experimental drivers off: nothing is opened, skipped or not.
        assert!(paths(&DetectOptions::default()).is_empty());
    }

    #[test]
    fn the_matcher_is_detections_own() {
        let rules_in = [hub_rule("a1f0")];
        let matcher = Matcher::new(&rules_in);
        let known = matcher.rules[0].known;
        let iface = |vid: u16, pid: u16| {
            Interface::new(
                vid,
                pid,
                known.interface.unwrap_or(1),
                known.usage_page.unwrap_or(0xFF72),
                known.usage.unwrap_or(0xA1),
                "/dev/hidraw3",
            )
        };
        let m = matcher.find(&iface(known.vid, known.pid.unwrap())).unwrap();
        assert!(std::ptr::eq(m.entry, known) && m.rule.is_none());
        let m = matcher.find(&iface(0x0CF2, 0xA1F0)).unwrap();
        assert_eq!(
            (m.entry.name, m.rule.map(|r| r.id.as_str())),
            ("Hub a1f0", Some("test.hub_a1f0"))
        );
        assert!(matcher.find(&iface(0x0CF2, 0xA1F1)).is_none());
        // Every HID driver's devices, and only those, in the drivers' order.
        let want: Vec<&str> = DRIVERS
            .iter()
            .filter(|d| matches!(d.open, Open::Hid(_)))
            .flat_map(|d| d.devices.iter().map(|e| e.name))
            .collect();
        assert_eq!(
            matcher.table.iter().map(|e| e.name).collect::<Vec<_>>(),
            want
        );
        // The hardware list adds the raw-USB and serial devices after them.
        let all = supported_devices();
        let raw = [
            lianli_wireless::DRIVER,
            lianli_flex_usb::DRIVER,
            elgato_wave::DRIVER,
            hyte_nexus::DRIVER,
            moza_wheel::DRIVER,
            asetek::DRIVER,
            corsair_axi::DRIVER,
        ];
        assert_eq!(
            all.len(),
            want.len()
                + lianli_wireless::SUPPORTED.len()
                + lianli_flex_usb::SUPPORTED.len()
                + elgato_wave::SUPPORTED.len()
                + hyte_nexus::SUPPORTED.len()
                + moza_wheel::SUPPORTED.len()
                + asetek::SUPPORTED.len()
                + corsair_axi::SUPPORTED.len()
        );
        assert!(all[want.len()..].iter().all(|e| raw.contains(&e.driver)));
    }

    #[test]
    fn interfaces_read_their_collection_from_the_path() {
        let windows = Interface::new(
            0x0B05,
            0x1AD0,
            2,
            0xFF01,
            1,
            r"\\?\hid#vid_0b05&pid_1ad0&mi_02&col03#8&2a1b3c&0&0002#{4d1e55b2}",
        );
        assert_eq!(windows.collection, Some(3));
        assert_eq!(
            Interface::new(1, 2, 0, 0, 0, "/dev/hidraw0").collection,
            None
        );
        let receiver = asus_rog_mouse::SUPPORTED
            .iter()
            .find(|e| e.collection.is_some())
            .unwrap();
        let i = Interface {
            vid: receiver.vid,
            pid: receiver.pid.unwrap(),
            collection: receiver.collection,
            ..windows
        };
        assert!(receiver.matches_interface(&i));
    }

    #[test]
    fn a_mouse_and_a_keyboard_on_one_omni_receiver_are_two_devices() {
        let half = |page, collection: &str| {
            let path = format!(r"\\?\hid#vid_0b05&pid_1ace&mi_02&col{collection}#8&1&0&0#");
            (Interface::new(0x0B05, asus_omni::PID, 2, page, 1, &path), path)
        };
        let listed: Vec<_> = [
            half(0xFF02, "01"),
            half(asus_omni::KEYBOARD_PAGE, "02"),
            half(asus_omni::MOUSE_PAGE, "03"),
        ]
        .into_iter()
        .enumerate()
        .map(|(i, (part, path))| (i, part, path))
        .collect();
        let key = |i: usize| part_key_of(&listed[i].1, "receiver".into());
        let matcher = Matcher::new(&[]);
        let opened = |skip: &[usize]| {
            let opts = DetectOptions {
                experimental: true,
                skip_paths: skip.iter().map(|&i| listed[i].2.clone()).collect(),
                ..Default::default()
            };
            plan(&listed, key, &matcher, &opts)
                .into_iter()
                .map(|(i, m, _)| (i, m.entry.driver))
                .collect::<Vec<_>>()
        };
        let (keyboard, mouse) = (
            (1, asus_rog_keyboard::DRIVER),
            (2, asus_rog_mouse::DRIVER),
        );
        assert_eq!(opened(&[]), [keyboard, mouse]);
        assert_eq!(opened(&[1]), [mouse]);
        assert_eq!(opened(&[2]), [keyboard]);
    }

    #[test]
    fn a_rule_opens_no_security_key_scanner_or_card_reader() {
        let rules_in = [hub_rule("a1f0"), hub_rule("a1f1")];
        let matcher = Matcher::new(&rules_in);
        let opts = DetectOptions {
            experimental: true,
            rules: rules_in.to_vec(),
            ..Default::default()
        };
        let known = aura();
        let like = |pid: u16| Interface {
            pid,
            number: known.interface.unwrap_or(0),
            usage_page: known.usage_page.unwrap_or(0),
            usage: known.usage.unwrap_or(0),
            ..iface(0x0CF2, 0, 0)
        };
        for page in [0xF1D0, 0x8C, 0x8E] {
            // Two devices a rule names; the first has a second collection on `page`.
            let listed = vec![
                (0, like(0xA1F0), "a".to_string()),
                (0, Interface::new(0x0CF2, 0xA1F0, 9, page, 1, ""), "a-closed".to_string()),
                (1, like(0xA1F1), "b".to_string()),
            ];
            let planned: Vec<&str> = plan(&listed, |i: usize| i.to_string(), &matcher, &opts)
                .into_iter()
                .map(|(_, _, path)| path)
                .collect();
            assert_eq!(planned, ["b"], "page {page:04x}");
        }
    }

    #[test]
    fn a_driver_for_any_maker_takes_only_what_no_other_driver_claims() {
        // LampArray collections on an unknown maker's keyboard, on a Keychron
        // keyboard (Keychron's driver claims all of Keychron's products) and on a
        // device a rule names.
        let lighting = |vid, pid| Interface::new(vid, pid, 1, 0x59, 0x01, "");
        let listed = vec![
            (0, lighting(0x1234, 0x5678), "unknown".to_string()),
            (1, lighting(0x3434, 0x0B10), "keychron".to_string()),
            (2, lighting(0x0CF2, 0xA1F0), "ruled".to_string()),
        ];
        let rules_in = [hub_rule("a1f0")];
        let matcher = Matcher::new(&rules_in);
        let opts = DetectOptions {
            experimental: true,
            rules: rules_in.to_vec(),
            ..Default::default()
        };
        let planned: Vec<&str> = plan(&listed, |i: usize| i.to_string(), &matcher, &opts)
            .into_iter()
            .map(|(_, m, path)| {
                assert_eq!(m.entry.driver, hid_lamparray::DRIVER);
                path
            })
            .collect();
        assert_eq!(planned, ["unknown"]);
        assert!(
            matcher.find(&listed[1].1).is_none(),
            "the device report sees it as detection does"
        );
        assert!(claimed(0x3434, 0x0B10, &[]) && !claimed(0x1234, 0x5678, &[]));
        assert!(claimed(0x0CF2, 0xA1F0, &rules_in) && !claimed(0x0CF2, 0xA1F0, &[]));
        // Off unless experimental drivers are on.
        let off = DetectOptions {
            rules: rules_in.to_vec(),
            ..Default::default()
        };
        assert!(plan(&listed, |i: usize| i.to_string(), &matcher, &off).is_empty());

        // An interface a maker's entry and the LampArray entry both match is the
        // maker's, whatever the order; a rule's comes before any maker's too. A maker's
        // entry matches a LampArray collection only by naming its page: until the
        // other-software check, one without a page did too (hid-lamparray.md, 8.6).
        static LAMP_PAGE: SupportedDevice = SupportedDevice {
            usage_page: Some(0x59),
            usage: None,
            interface: None,
            ..lianli_uni_hub_slinf::SUPPORTED[0]
        };
        static ANY_USAGE: SupportedDevice = SupportedDevice {
            usage_page: None,
            ..LAMP_PAGE
        };
        let lamp_array = &hid_lamparray::SUPPORTED[0];
        let i = lighting(LAMP_PAGE.vid, LAMP_PAGE.pid.unwrap());
        let m = find_match(&[lamp_array, &LAMP_PAGE], &[], &i).unwrap();
        assert_eq!(m.entry.driver, lianli_uni_hub_slinf::DRIVER);
        let m = find_match(&[&ANY_USAGE, lamp_array], &[], &i).unwrap();
        assert!(m.entry.any_vendor());
        // A rule's entry comes before one for any maker's devices on an interface
        // both match. The rule here is like a device whose entry names no usage
        // page, so it is a maker's entry without one too: it doesn't take the
        // LampArray collection of its own ids (8.6), which stays nobody's, as the
        // rule claims the ids (`planned` above).
        static ANY_MAKER: SupportedDevice = SupportedDevice {
            usage_page: None,
            usage: None,
            ..hid_lamparray::SUPPORTED[0]
        };
        let rules = rule_entries(&rules_in);
        let ruled = Interface {
            number: rules[0].known.interface.unwrap_or(1),
            usage_page: rules[0].known.usage_page.unwrap_or(0xFF72),
            usage: rules[0].known.usage.unwrap_or(0xA1),
            ..lighting(0x0CF2, 0xA1F0)
        };
        assert!(ANY_MAKER.any_vendor() && ANY_MAKER.matches_interface(&ruled));
        let m = find_match(&[&ANY_MAKER], &rules, &ruled).unwrap();
        assert!(m.rule.is_some());
        let lamps = Interface {
            number: ruled.number,
            ..lighting(0x0CF2, 0xA1F0)
        };
        assert!(rules[0].known.usage_page.is_some() || !rules[0].entry.matches_interface(&lamps));
        assert!(find_match(&[lamp_array], &rules, &i).is_some_and(|m| m.entry.any_vendor()));
    }

    /// hid-lamparray.md, 8.6, recommendation 1, over every entry of the tables.
    #[test]
    fn a_maker_entry_without_a_usage_page_never_takes_a_lamp_array() {
        let matcher = Matcher::new(&[]);
        let mut blind = 0;
        for e in hid_devices() {
            let id = format!("{} {:04x}:{:04x?}", e.driver, e.vid, e.pid);
            let lamps = Interface {
                vid: e.vid,
                pid: e.pid.unwrap_or(0x1234),
                number: e.interface.unwrap_or(0),
                usage_page: 0x59,
                usage: 0x01,
                collection: e.collection,
            };
            let own = Interface {
                usage_page: e.usage_page.unwrap_or(0xFF00),
                usage: e.usage.unwrap_or(0x01),
                ..lamps
            };
            assert!(e.matches_interface(&own), "{id} still matches its own collection");
            if e.blind_to_pages() {
                blind += 1;
                assert!(!e.matches_interface(&lamps), "{id}");
            } else if e.usage_page == Some(0x59) {
                // Untouched: the LampArray driver, and any entry that names the page.
                assert_eq!(e.matches_interface(&lamps), e.usage.is_none_or(|u| u == 1), "{id}");
            }
            // Nothing relied on the old way: no LampArray collection at any id of the
            // tables goes to a maker's entry without a page, whichever comes first.
            let taken = matcher.find(&lamps);
            assert!(taken.is_none_or(|m| !m.entry.blind_to_pages()), "{id}");
        }
        assert!(blind > 0);
    }

    #[test]
    fn the_aura_board_with_dynamic_lighting_leaves_the_lamp_array_alone() {
        let aura = asus_aura_usb::SUPPORTED.iter().find(|e| e.pid == Some(0x19AF)).unwrap();
        let on_its_interface = |page, usage| Interface::new(0x0B05, 0x19AF, 2, page, usage, "");
        let own = on_its_interface(0xFF72, 0x00A1);
        let lamps = on_its_interface(0x59, 0x01);
        assert!(aura.matches_interface(&own));
        assert!(!aura.matches_interface(&lamps));
        // In detection too: ASUS's driver claims the board, so the LampArray driver
        // leaves its lamps alone as well.
        let matcher = Matcher::new(&[]);
        assert_eq!(matcher.find(&own).map(|m| m.entry.driver), Some(asus_aura_usb::DRIVER));
        assert!(matcher.find(&lamps).is_none());
    }

    #[test]
    fn a_maker_driver_beside_a_lamp_array_says_windows_may_drive_the_lights() {
        // A board with Dynamic Lighting on, a second one without, and a NexLinq hub,
        // whose lamps the LampArray driver takes.
        let listed = vec![
            (0, Interface::new(0x0B05, 0x19AF, 2, 0xFF72, 0x00A1, ""), "a2".to_string()),
            (1, Interface::new(0x0B05, 0x19AF, 3, 0x59, 0x01, ""), "a3".to_string()),
            (2, Interface::new(0x0B05, 0x19AF, 2, 0xFF72, 0x00A1, ""), "b2".to_string()),
        ];
        let key = |i: usize| if i < 2 { "a" } else { "b" }.to_string();
        let matcher = Matcher::new(&[]);
        let aura = matcher.find(&listed[0].1).unwrap();
        assert_eq!(
            lamps_beside(&listed, key, 0, &aura, &[]).as_deref(),
            Some("ASUS Aura LED controller (motherboard): Windows' Dynamic Lighting may drive the same lights.")
        );
        assert_eq!(lamps_beside(&listed, key, 2, &aura, &[]), None);
        // Said once: the Gigabyte driver has a note of its own.
        let own = ["This controller's firmware also has Windows Dynamic Lighting.".to_string()];
        assert_eq!(lamps_beside(&listed, key, 0, &aura, &own), None);
        // The LampArray driver itself, and a driver that shares the device with it.
        let lamp_array = matcher.find(&Interface::new(0x1234, 0x5678, 0, 0x59, 0x01, "")).unwrap();
        assert_eq!(lamps_beside(&listed, key, 1, &lamp_array, &[]), None);
        let hub = Match {
            entry: &phanteks_nexlinq::SUPPORTED[0],
            open_as: &phanteks_nexlinq::SUPPORTED[0],
            rule: None,
        };
        assert_eq!(lamps_beside(&listed, key, 0, &hub, &[]), None);
    }

    #[test]
    fn an_entry_without_a_driver_is_not_opened() {
        // Opening goes through the descriptor; a driver that isn't HID can't be.
        static ODD: SupportedDevice = SupportedDevice {
            driver: lianli_wireless::DRIVER,
            ..lianli_uni_hub_slinf::SUPPORTED[0]
        };
        assert!(matches!(
            descriptor(ODD.driver).map(|d| d.open),
            Some(Open::Usb)
        ));
        assert!(descriptor("nope").is_none());
    }
}
