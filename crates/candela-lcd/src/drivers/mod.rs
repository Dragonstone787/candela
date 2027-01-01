//! LCD drivers and detection. All of them are experimental until tested on real
//! hardware, so they are only opened when experimental drivers are enabled.
//!
//! Each driver module exposes `DRIVER`, `SUPPORTED` and an `open` function, like the
//! lighting drivers in `candela-drivers`. A driver whose ids alone don't say enough
//! also decides which matching collections it takes ([`admits`]): DeepCool's
//! displays ([`deepcool_digital`]) by usage page and, for a chip maker's id, by
//! product string; the Arctis Nova Pro bases' screens ([`steelseries_base_screen`])
//! by usage page.
//!
//! A few lighting drivers live here too, found by [`detect_lighting`]: the Galahad II
//! LCD / Vision's pump-head and fan lighting ([`lianli_aio_lighting`]), the
//! HydroShift II LCD's pump and fans ([`lianli_h2_aio`]) and the XC7 ELITE LCD
//! block's LEDs ([`corsair_lcd::xc7`]), because they share the device's USB
//! connection with its screen driver ([`lianli_aio`], [`lianli_usb_link`],
//! [`corsair_lcd::link`]), and the Universal Screen's LED ring
//! ([`lianli_screen_lighting`]), a USB device of its own beside that screen.

pub mod asus_rog_lcd;
pub mod asus_ryujin_lcd;
pub mod corsair_lcd;
pub mod deepcool_digital;
pub mod deepcool_lcd;
pub mod elgato_stream_deck;
pub mod idcooling_lcd;
pub mod lianli_aio;
pub mod lianli_aio_fans;
pub mod lianli_aio_lighting;
pub mod lianli_crypto;
pub mod lianli_h2_aio;
pub mod lianli_hid_lcd;
pub mod lianli_screen_lighting;
pub mod lianli_tl_lcd;
pub mod lianli_usb_lcd;
pub mod lianli_usb_link;
pub mod msi_coreliquid_lcd;
pub mod nzxt_kraken_lcd;
mod picture_screen;
pub mod rgb565;
pub mod steelseries_base_screen;
pub mod thermalright_digital;
pub mod thermalright_disk_lcd;
pub mod thermalright_hid_lcd;
pub mod thermalright_screens;
pub mod thermalright_usb_lcd;
pub mod thermaltake_lcd;
pub mod turing;
pub mod turing_usb_lcd;
pub mod valkyrie_lcd;

use crate::device::LcdDevice;
use crate::transport::hid::physical_key;
use hidapi::HidApi;
pub use lianli_aio_lighting::SupportedLighting;
use std::collections::HashSet;

/// How to recognise one supported LCD.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SupportedLcd {
    /// Driver module name, e.g. `"asus_rog_lcd"`.
    pub driver: &'static str,
    pub vendor: &'static str,
    pub name: &'static str,
    pub vid: u16,
    pub pid: u16,
    /// For HID devices: only this interface number, if set.
    pub hid_interface: Option<i32>,
    /// Opened through raw USB (nusb) rather than HID.
    pub usb_bulk: bool,
    /// Untested on real hardware: only opened when experimental drivers are enabled.
    pub experimental: bool,
}

impl SupportedLcd {
    /// Whether this HID entry matches an enumerated HID interface. Platforms that do
    /// not report interface numbers give -1, which matches any entry.
    pub fn matches_hid(&self, info: &hidapi::DeviceInfo) -> bool {
        !self.usb_bulk
            && info.vendor_id() == self.vid
            && info.product_id() == self.pid
            && self
                .hid_interface
                .is_none_or(|i| info.interface_number() == i || info.interface_number() == -1)
    }
}

/// Detection settings.
#[derive(Clone, Debug, Default)]
pub struct DetectOptions {
    /// Also open devices whose driver entry is marked experimental (all LCDs, for now).
    pub experimental: bool,
    /// Driver module names to skip.
    pub disabled_drivers: Vec<String>,
    /// Locations ([`DetectedLcd::location`]) of screens the caller already drives, so
    /// a rescan never opens them a second time. A skipped HID screen's other
    /// interfaces are skipped too (the same unit: [`physical_key`]).
    pub skip_locations: Vec<String>,
    /// USB ids of devices that something else drives (a manufacturer's own package).
    pub skip_ids: Vec<(u16, u16)>,
}

/// Which of the `listed` HID interfaces (each with its path) detection opens, in
/// list order: those `entry` finds a screen for that `opts` allows, at most one per
/// unit (`key`: [`physical_key`], which tells two units of one model apart even
/// when they report one serial number), and none of a unit with an interface at
/// one of `opts.skip_locations`.
fn plan<'l, I: Copy>(
    listed: &'l [(I, String)],
    key: impl Fn(I) -> String,
    entry: impl Fn(I) -> Option<&'static SupportedLcd>,
    opts: &DetectOptions,
) -> Vec<(I, &'static SupportedLcd, &'l str)> {
    let skipped: HashSet<String> = listed
        .iter()
        .filter(|(_, path)| opts.skip_locations.contains(path))
        .map(|&(item, _)| key(item))
        .collect();
    let mut seen: HashSet<String> = HashSet::new();
    let mut out = Vec::new();
    for (item, path) in listed {
        let Some(e) = entry(*item) else {
            continue;
        };
        let unit = key(*item);
        if skipped.contains(&unit) || !allowed(e, opts) || !seen.insert(unit) {
            continue;
        }
        out.push((*item, e, path.as_str()));
    }
    out
}

/// The outcome for one matched device.
pub struct DetectedLcd {
    pub supported: &'static SupportedLcd,
    /// HID path or USB port.
    pub location: String,
    pub result: Result<Box<dyn LcdDevice>, String>,
}

/// Every LCD the drivers know about, for the UI's hardware list.
pub fn supported_lcds() -> Vec<&'static SupportedLcd> {
    [
        asus_rog_lcd::SUPPORTED,
        asus_ryujin_lcd::SUPPORTED,
        corsair_lcd::SUPPORTED,
        deepcool_digital::SUPPORTED,
        deepcool_lcd::SUPPORTED,
        elgato_stream_deck::SUPPORTED,
        idcooling_lcd::SUPPORTED,
        lianli_hid_lcd::SUPPORTED,
        lianli_tl_lcd::SUPPORTED,
        lianli_usb_lcd::SUPPORTED,
        msi_coreliquid_lcd::SUPPORTED,
        thermalright_digital::SUPPORTED,
        thermalright_hid_lcd::SUPPORTED,
        thermalright_usb_lcd::SUPPORTED,
        thermaltake_lcd::SUPPORTED,
        nzxt_kraken_lcd::SUPPORTED,
        steelseries_base_screen::SUPPORTED,
        turing_usb_lcd::SUPPORTED,
        valkyrie_lcd::SUPPORTED,
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// The screens on USB serial ports ([`turing`]), for the UI's hardware list.
/// They are kept apart from [`supported_lcds`]: two of them share their USB ids
/// and are told apart by their serial numbers.
pub fn supported_serial_lcds() -> Vec<&'static SupportedLcd> {
    turing::SUPPORTED.iter().map(|e| &e.lcd).collect()
}

/// Finds and opens the screens on USB serial ports (see [`turing::detect`]).
pub fn detect_serial(opts: &DetectOptions) -> Vec<DetectedLcd> {
    turing::detect(opts)
}

/// The screens that are a USB disk to the system ([`thermalright_disk_lcd`]). They are
/// kept apart from [`supported_lcds`], whose raw USB screens are taken from the system's
/// own driver when they are opened.
pub fn supported_disk_lcds() -> Vec<&'static SupportedLcd> {
    thermalright_disk_lcd::SUPPORTED.iter().collect()
}

/// Finds the screens that are a USB disk to the system (see
/// [`thermalright_disk_lcd::detect`]); no disk is opened.
pub fn detect_disk(opts: &DetectOptions) -> Vec<DetectedLcd> {
    thermalright_disk_lcd::detect(opts)
}

/// Whether `driver`'s screens stay turned off, and so untouched, until the user turns
/// them on: Stream Decks, which most owners use with Elgato's own app, the Ryujin
/// coolers' screens, whose pictures can stop the cooler's readings, and MSI's Coreliquid
/// screens, which may keep Candela's page for good.
pub fn off_at_first(driver: &str) -> bool {
    [elgato_stream_deck::DRIVER, asus_ryujin_lcd::DRIVER, msi_coreliquid_lcd::DRIVER].contains(&driver)
}

/// The user turned a screen off. MSI's Coreliquid screens, which get their page only so
/// often in vain, get it again once they are back on.
pub fn turned_off(id: &str) {
    msi_coreliquid_lcd::turned_off(id);
}

/// Whether `entry`'s driver takes this matching HID collection: most take every
/// collection their ids match ([`SupportedLcd::matches_hid`]); DeepCool's displays
/// only those section 7.1 of their description allows, ID-COOLING's screen only with its
/// product text, and the Arctis Nova Pro
/// bases' screens only the one that takes their messages.
fn admits(entry: &SupportedLcd, info: &hidapi::DeviceInfo) -> bool {
    match entry.driver {
        asus_ryujin_lcd::DRIVER => asus_ryujin_lcd::admits(info),
        deepcool_digital::DRIVER => deepcool_digital::admits(info),
        idcooling_lcd::DRIVER => idcooling_lcd::admits(info),
        steelseries_base_screen::DRIVER => steelseries_base_screen::admits(info),
        _ => true,
    }
}

fn allowed(entry: &SupportedLcd, opts: &DetectOptions) -> bool {
    if opts.disabled_drivers.iter().any(|d| d == entry.driver) || opts.skip_ids.contains(&(entry.vid, entry.pid)) {
        return false;
    }
    if entry.experimental && !opts.experimental {
        tracing::info!(
            "{} {} found but its driver is experimental; enable experimental drivers to use it",
            entry.vendor,
            entry.name
        );
        return false;
    }
    true
}

/// Finds and opens every supported LCD: HID ones from `api`'s device list (call
/// `api.refresh_devices()` first), USB-bulk ones through nusb. At most one interface
/// is opened per HID device.
pub fn detect(api: &HidApi, opts: &DetectOptions) -> Vec<DetectedLcd> {
    let table = supported_lcds();
    let mut out = Vec::new();
    let listed: Vec<(&hidapi::DeviceInfo, String)> = api
        .device_list()
        .map(|info| (info, info.path().to_string_lossy().into_owned()))
        .collect();
    // The Krakens' screens are matched on their vendor collection only, as their
    // cooling driver matches them.
    let find = |info: &hidapi::DeviceInfo| {
        table.iter().copied().find(|e| {
            e.matches_hid(info) && (e.driver != nzxt_kraken_lcd::DRIVER || nzxt_kraken_lcd::is_control(info))
                && admits(e, info)
        })
    };
    for (info, entry, location) in plan(&listed, physical_key, find, opts) {
        let location = location.to_string();
        let result = match entry.driver {
            asus_rog_lcd::DRIVER => asus_rog_lcd::open(api, info, entry),
            asus_ryujin_lcd::DRIVER => asus_ryujin_lcd::open(info, entry),
            corsair_lcd::DRIVER => corsair_lcd::open(api, info, entry),
            deepcool_digital::DRIVER => deepcool_digital::open(api, info, entry),
            elgato_stream_deck::DRIVER => elgato_stream_deck::open(info, entry),
            idcooling_lcd::DRIVER => idcooling_lcd::open(info, entry),
            lianli_hid_lcd::DRIVER => lianli_hid_lcd::open(api, info, entry),
            lianli_tl_lcd::DRIVER => lianli_tl_lcd::open(api, info, entry),
            msi_coreliquid_lcd::DRIVER => Ok(msi_coreliquid_lcd::open(info, entry)),
            thermalright_digital::DRIVER => thermalright_digital::open(api, info, entry),
            thermalright_hid_lcd::DRIVER => thermalright_hid_lcd::open(api, info, entry),
            thermaltake_lcd::DRIVER => thermaltake_lcd::open(info, entry),
            nzxt_kraken_lcd::DRIVER => nzxt_kraken_lcd::open(api, info, entry),
            steelseries_base_screen::DRIVER => steelseries_base_screen::open(api, info, entry),
            other => Err(candela_core::DeviceError::Unsupported(format!("driver {other}"))),
        }
        .map_err(|e| e.to_string());
        if let Err(e) = &result {
            tracing::warn!("{} {} at {location}: {e}", entry.vendor, entry.name);
        }
        out.push(DetectedLcd {
            supported: entry,
            location,
            result,
        });
    }

    let bulk: Vec<&'static SupportedLcd> = table.iter().copied().filter(|e| e.usb_bulk).collect();
    let ids: Vec<(u16, u16)> = bulk.iter().map(|e| (e.vid, e.pid)).collect();
    match crate::transport::usb::list(&ids) {
        Ok(devices) => {
            for dev in devices {
                let Some(entry) = bulk
                    .iter()
                    .copied()
                    .find(|e| e.vid == dev.vendor_id() && e.pid == dev.product_id())
                else {
                    continue;
                };
                let location = crate::transport::usb::location(&dev);
                if opts.skip_locations.contains(&location) || !allowed(entry, opts) {
                    continue;
                }
                let result = match entry.driver {
                    deepcool_lcd::DRIVER => deepcool_lcd::open(dev, entry),
                    lianli_usb_lcd::DRIVER => lianli_usb_lcd::open(dev, entry),
                    thermalright_usb_lcd::DRIVER => thermalright_usb_lcd::open(dev, entry),
                    turing_usb_lcd::DRIVER => turing_usb_lcd::open(dev, entry),
                    valkyrie_lcd::DRIVER => valkyrie_lcd::open(dev, entry),
                    other => Err(candela_core::DeviceError::Unsupported(format!("driver {other}"))),
                }
                .map_err(|e| e.to_string());
                if let Err(e) = &result {
                    tracing::warn!("{} {} at {location}: {e}", entry.vendor, entry.name);
                }
                out.push(DetectedLcd {
                    supported: entry,
                    location,
                    result,
                });
            }
        }
        Err(e) => tracing::warn!("cannot list USB devices for LCD detection: {e}"),
    }
    out
}

/// One AIO lighting device found by [`detect_lighting`].
pub struct DetectedLighting {
    pub supported: &'static SupportedLighting,
    /// HID path of the matched interface, or for raw USB [`usb_key`].
    pub location: String,
    pub result: Result<Box<dyn candela_core::Device>, String>,
}

/// The lighting (and cooling) the drivers here know about, for the UI's hardware
/// list: HID entries first, then raw USB ones ([`SupportedLighting::usb_bulk`]).
pub fn supported_lighting() -> Vec<&'static SupportedLighting> {
    [
        lianli_aio_lighting::SUPPORTED,
        corsair_lcd::xc7::SUPPORTED,
        lianli_h2_aio::SUPPORTED,
        lianli_screen_lighting::SUPPORTED,
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// What Candela does with one of [`supported_lighting`], for the lists of supported
/// devices, where it is less than its driver's descriptor says: the HydroShift II
/// LCD's pump, fans and coolant temperature ([`lianli_h2_aio`]), not its lighting,
/// which shares the AIO lighting's driver.
pub fn lighting_driven(entry: &SupportedLighting) -> candela_drivers::Driven {
    use candela_drivers::Control::{Fans, Pump, Temperatures};
    if lianli_h2_aio::SUPPORTED.contains(entry) {
        candela_drivers::Driven::Only(&[Pump, Fans, Temperatures])
    } else {
        candela_drivers::Driven::All
    }
}

/// How the service's presence check names a raw USB device:
/// `usb:<vid>:<pid>:<bus>-<ports>`.
pub fn usb_key(dev: &nusb::DeviceInfo) -> String {
    let ports: Vec<String> = dev.port_chain().iter().map(u8::to_string).collect();
    format!(
        "usb:{:04x}:{:04x}:{}-{}",
        dev.vendor_id(),
        dev.product_id(),
        dev.bus_id(),
        ports.join(".")
    )
}

fn lighting_allowed(entry: &SupportedLighting, opts: &DetectOptions) -> bool {
    if opts.disabled_drivers.iter().any(|d| d == entry.driver) || opts.skip_ids.contains(&(entry.vid, entry.pid)) {
        return false;
    }
    if entry.experimental && !opts.experimental {
        tracing::info!(
            "{} {} found but its driver is experimental; enable experimental drivers to use it",
            entry.vendor,
            entry.name
        );
        return false;
    }
    true
}

/// Finds the devices whose lighting (and cooling) these drivers drive, one device
/// each: the Galahad II LCD and Vision and the XC7 ELITE LCD in `api`'s device list
/// (call `api.refresh_devices()` first), the HydroShift II LCD's cooler and the
/// Universal Screen's ring through nusb. Nothing is opened: the devices that share a
/// connection with their screen open it only once a lighting mode or a fan channel
/// needs it, the ring when its lighting starts. `opts.skip_locations` doesn't apply.
pub fn detect_lighting(api: &HidApi, opts: &DetectOptions) -> Vec<DetectedLighting> {
    let table = supported_lighting();
    let mut seen: HashSet<String> = HashSet::new();
    let mut out = Vec::new();
    for info in api.device_list() {
        let Some(entry) = table.iter().copied().find(|e| e.matches_hid(info)) else {
            continue;
        };
        if !lighting_allowed(entry, opts) || !seen.insert(physical_key(info)) {
            continue;
        }
        let location = info.path().to_string_lossy().into_owned();
        let result = match entry.driver {
            lianli_aio_lighting::DRIVER => lianli_aio_lighting::open(info, entry),
            corsair_lcd::xc7::DRIVER => corsair_lcd::xc7::open(api, info, entry),
            other => Err(candela_core::DeviceError::Unsupported(format!("driver {other}"))),
        }
        .map_err(|e| e.to_string());
        out.push(DetectedLighting {
            supported: entry,
            location,
            result,
        });
    }

    let usb: Vec<&'static SupportedLighting> =
        supported_lighting().into_iter().filter(|e| e.usb_bulk).collect();
    let ids: Vec<(u16, u16)> = usb.iter().map(|e| (e.vid, e.pid)).collect();
    match crate::transport::usb::list(&ids) {
        Ok(devices) => {
            for dev in devices {
                let ids = (dev.vendor_id(), dev.product_id());
                let Some(entry) = usb.iter().copied().find(|e| (e.vid, e.pid) == ids) else {
                    continue;
                };
                if !lighting_allowed(entry, opts) {
                    continue;
                }
                let location = usb_key(&dev);
                let result = if lianli_h2_aio::SUPPORTED.contains(entry) {
                    lianli_h2_aio::open(dev, entry)
                } else {
                    lianli_screen_lighting::open(dev, entry)
                }
                .map_err(|e| e.to_string());
                out.push(DetectedLighting {
                    supported: entry,
                    location,
                    result,
                });
            }
        }
        Err(e) => tracing::warn!("cannot list USB devices for lighting detection: {e}"),
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lighting_table_matches_the_screens() {
        let lighting = supported_lighting();
        assert_eq!(lighting.len(), 6);
        let mut ids = HashSet::new();
        for l in &lighting {
            assert!(l.experimental);
            assert!(ids.insert((l.vid, l.pid)), "{} twice", l.name);
        }
        // Every device with lighting or cooling over its screen's connection is also a
        // screen this crate drives, on the same connection (HID or raw USB) and the
        // same HID interface.
        for l in lighting
            .iter()
            .filter(|l| l.driver == lianli_aio_lighting::DRIVER || l.driver == corsair_lcd::xc7::DRIVER)
        {
            assert!(supported_lcds().iter().any(|s| (s.vid, s.pid) == (l.vid, l.pid)
                && s.usb_bulk == l.usb_bulk
                && s.hid_interface == l.hid_interface));
        }
        // The Universal Screen's ring is a device of its own: raw USB, no screen.
        for l in lianli_screen_lighting::SUPPORTED {
            assert!(l.usb_bulk && !supported_lcds().iter().any(|s| (s.vid, s.pid) == (l.vid, l.pid)));
        }
    }

    #[test]
    fn table_is_consistent() {
        let all = supported_lcds();
        let mut ids = HashSet::new();
        for e in &all {
            assert!(ids.insert((e.vid, e.pid)), "duplicate {:04x}:{:04x}", e.vid, e.pid);
            assert!(e.experimental, "{} must stay experimental until tested", e.name);
            // The ASUS bootloader id must never be matched, nor the NZXT Krakens'.
            assert_ne!((e.vid, e.pid), (0x0b05, 0x1c82));
            assert_ne!((e.vid, e.pid), (0x1e71, 0x3011));
            assert_ne!((e.vid, e.pid), (0x1e71, 0x3015));
            // Nor the Kraken Plus 360 RGB: no public driver has it.
            assert_ne!((e.vid, e.pid), (0x1e71, 0x3016));
        }
        for pid in [0x3008, 0x300e, 0x300c, 0x3012, 0x3014] {
            assert!(all.iter().any(|e| (e.vid, e.pid) == (0x1e71, pid) && !e.usb_bulk));
        }
        // The Galahad II Trinity has no screen.
        assert!(!all.iter().any(|e| e.pid == 0x7371 || e.pid == 0x7373));
        for pid in [0x7398, 0x7399, 0x739a, 0x7391, 0x7395] {
            assert!(all.iter().any(|e| (e.vid, e.pid) == (0x0416, pid) && !e.usb_bulk));
        }
        for pid in [0xa021, 0xa034, 0xa068, 0xa065, 0xa088, 0xa092, 0xa018, 0xa019, 0x0005, 0x0006] {
            assert!(all.iter().any(|e| (e.vid, e.pid) == (0x1cbe, pid) && e.usb_bulk));
        }
        // Thermalright: the digital display, two HID screens and three on raw USB.
        // What 0418:5303, 0416:5409 and 87cd:70db are is open
        // (docs/protocols/thermalright.md, section 14), and 0402:3922 is a disk to the
        // system, which has a list of its own: none of them is matched here.
        for id in [(0x0416, 0x8001), (0x0416, 0x5302), (0x0418, 0x5304)] {
            assert!(all.iter().any(|e| (e.vid, e.pid) == id && !e.usb_bulk));
        }
        for id in [(0x0416, 0x5406), (0x0416, 0x5408), (0x87ad, 0x70db)] {
            assert!(all.iter().any(|e| (e.vid, e.pid) == id && e.usb_bulk));
        }
        for id in [(0x0418, 0x5303), (0x0416, 0x5409), (0x87cd, 0x70db), (0x0402, 0x3922)] {
            assert!(!all.iter().any(|e| (e.vid, e.pid) == id));
        }
        // The one screen that is a disk; its chip's flash programmer never is.
        let disks: Vec<_> = supported_disk_lcds().iter().map(|e| (e.vid, e.pid, e.experimental)).collect();
        assert_eq!(disks, [(0x0402, 0x3922, true)]);
        // Stream Decks, the first model of 2017 among them: not the Studio, the Pedal,
        // nor Corsair's Galleon 100 SD.
        for id in [(0x0fd9, 0x0080), (0x0fd9, 0x0060)] {
            assert!(all.iter().any(|e| (e.vid, e.pid) == id && !e.usb_bulk && e.experimental));
        }
        for id in [(0x0fd9, 0x00aa), (0x0fd9, 0x0086), (0x1b1c, 0x2b18)] {
            assert!(!all.iter().any(|e| (e.vid, e.pid) == id));
        }
        for e in &all {
            let waits = e.vendor == "Elgato" || e.name.contains("Ryujin") || e.name.contains("Coreliquid");
            assert_eq!(off_at_first(e.driver), waits, "{}", e.name);
        }
        // Not the Coreliquid D360's and D240's screens, a cooler in its boot loader, nor
        // the ids that are only suspected to be coolers.
        for id in [(0x0db0, 0x8dbf), (0x0db0, 0xd085), (0x0416, 0x3f00), (0x0db0, 0xca00), (0x0db0, 0xca02)] {
            assert!(!all.iter().any(|e| (e.vid, e.pid) == id));
        }
        // The TL LCD fans are HID.
        assert!(all.iter().any(|e| (e.vid, e.pid) == (0x04fc, 0x7393) && !e.usb_bulk));
        // Desktop mode (the screens as a monitor) is left out.
        for pid in [0xad20, 0xad22, 0xad23, 0xacd1, 0xad11, 0xace1, 0xad21, 0xad26] {
            assert!(!all.iter().any(|e| (e.vid, e.pid) == (0x1a86, pid)));
        }
    }

    #[test]
    fn each_unit_opens_once_and_skipped_locations_cover_every_interface_of_it() {
        let screen = &lianli_hid_lcd::SUPPORTED[0];
        // Two units of one model that report one serial number (or none): two
        // interfaces of unit a, one of unit b, told apart by their USB devices.
        let key = |usb: &str| {
            candela_drivers::hid_util::physical_key_of(screen.vid, screen.pid, Some("SN"), Some(usb), "")
        };
        let keys = [key("usb-1-4"), key("usb-1-4"), key("usb-1-5")];
        let listed: Vec<(usize, String)> = ["/dev/hidraw3", "/dev/hidraw4", "/dev/hidraw7"]
            .iter()
            .enumerate()
            .map(|(i, p)| (i, p.to_string()))
            .collect();
        let opts = |skip: &[&str]| DetectOptions {
            experimental: true,
            skip_locations: skip.iter().map(|s| s.to_string()).collect(),
            ..Default::default()
        };
        let paths = |opts: &DetectOptions| -> Vec<String> {
            plan(&listed, |i: usize| keys[i].clone(), |_| Some(screen), opts)
                .into_iter()
                .map(|(_, _, path)| path.to_string())
                .collect()
        };
        assert_eq!(paths(&opts(&[])), ["/dev/hidraw3", "/dev/hidraw7"]);
        // Unit a runs: any of its interfaces stands for all of it.
        assert_eq!(paths(&opts(&["/dev/hidraw4"])), ["/dev/hidraw7"]);
        assert!(paths(&opts(&["/dev/hidraw3", "/dev/hidraw7"])).is_empty());
        // Experimental drivers off: nothing.
        assert!(paths(&DetectOptions::default()).is_empty());
    }
}
