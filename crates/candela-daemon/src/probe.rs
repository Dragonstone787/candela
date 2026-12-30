//! `candela probe`: what Candela would do with the hardware on this PC, without
//! doing any of it.
//!
//! It lists every USB device and HID interface from the system's device lists
//! (hidapi's enumeration, nusb's device list), says which driver or module would
//! take each one, whether that driver is experimental and whether Candela would
//! open it with the current settings, and reports the other lighting programs that
//! would fight Candela and whether graphics card and RAM lighting can reach their
//! buses (SMBus through PawnIO or i2c-dev, NVAPI).
//!
//! Nothing is opened for reading or writing, nothing is sent to a device, and no
//! file is written: the settings and device rules are only read, and so are sysfs
//! and the registry. Two details of the device lists: on Windows, hidapi reads each
//! HID interface's attributes and names through a handle without read or write
//! access, and nusb asks the USB hub driver for the descriptors, as Device Manager
//! does. Only the string descriptors the system has cached are shown.
//!
//! The listing ([`gather`]) is kept apart from the judging ([`judge`]), which the
//! tests feed with made-up device lists. The judging matches by the drivers'
//! descriptors and with detection's own matcher (`candela_drivers::Matcher`), so
//! it says what a device search would do.

mod astral;

use crate::config::Config;
use crate::modules;
use crate::vendors::{self, Conflict};
#[cfg(test)]
use candela_drivers::SupportedDevice;
use candela_drivers::rules::DeviceRule;
use candela_drivers::{Interface, Open};
use serde::Serialize;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

pub const USAGE: &str = "\
candela probe: what Candela would do with the hardware on this PC, without doing it.

Usage: candela probe [--json] [--config PATH] [--experimental]
       candela probe capture [--json] [--seconds N]
       candela probe astral

Lists every USB device and HID interface (USB ids, maker and product names,
interface numbers, HID usage pages), which driver or module would take each one,
whether that driver is experimental and whether Candela would open it with your
settings. Also shows other lighting programs that would fight Candela over the
same devices, and whether graphics card and RAM lighting can reach their buses
(SMBus through PawnIO or i2c-dev, NVAPI).

Read-only: devices are only listed from the system's device lists. No device is
opened for reading or writing, nothing is sent to any device, and no file is
written (the settings and device rules are only read).

`candela probe capture` checks whether device capture works on this PC, and
`candela probe astral` reads ASUS Power Detector+ on ROG Astral cards once, to
compare with GPU Tweak III: it reads the card's chip (never writes it). `--help`
after either says more.

Options:
  --json             Machine-readable output (JSON)
  --config PATH      The settings to judge by
                     (default: <config dir>/candela/config.json)
  --experimental     As if experimental drivers were turned on
  -h, --help         Show this help
";

/// The USB ids of the WireView Pro II: ST's generic virtual COM port, which other
/// STM32 serial devices use too (candela-sensors, `wireview/protocol.rs`).
const WIREVIEW_IDS: (u16, u16) = (0x0483, 0x5740);

/// `candela probe ARGS`: prints the report and returns the exit code.
pub fn command(args: &[String]) -> i32 {
    if args.first().is_some_and(|a| a == "astral") {
        return astral::command(&args[1..]);
    }
    if args.first().map(String::as_str) == Some("capture") {
        return capture::command(&args[1..]);
    }
    let mut json = false;
    let mut experimental = false;
    let mut config = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--json" => json = true,
            "--experimental" => experimental = true,
            "--config" => match it.next() {
                Some(p) => config = Some(PathBuf::from(p)),
                None => {
                    eprintln!("error: --config needs a value\n\n{USAGE}");
                    return 2;
                }
            },
            "-h" | "--help" => {
                print!("{USAGE}");
                return 0;
            }
            other => {
                eprintln!("error: unknown option {other}\n\n{USAGE}");
                return 2;
            }
        }
    }
    let path = config.unwrap_or_else(Config::default_path);
    let settings = Settings::read(&path, experimental);
    let report = judge(&gather(&settings.config), &settings);
    if json {
        match serde_json::to_string_pretty(&report) {
            Ok(text) => println!("{text}"),
            Err(e) => {
                eprintln!("error: {e}");
                return 1;
            }
        }
    } else {
        print!("{}", human(&report));
    }
    0
}

// ---------------------------------------------------------------------------
// What the system lists
// ---------------------------------------------------------------------------

/// One HID interface (on Windows, one top-level collection) as hidapi lists it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HidIface {
    pub vid: u16,
    pub pid: u16,
    /// The USB interface number; -1 where the platform doesn't tell.
    pub interface: i32,
    pub usage_page: u16,
    pub usage: u16,
    pub path: String,
    pub manufacturer: Option<String>,
    pub product: Option<String>,
    /// Only used to tell units apart, never shown.
    pub serial: Option<String>,
    /// `"usb"`, `"bluetooth"`, `"i2c"`, `"spi"` or `"unknown"`.
    pub bus: &'static str,
    /// Linux: the USB device it belongs to, as sysfs names it (`1-4.2`).
    pub usb_port: Option<String>,
}

/// One USB interface of a device, from its configuration descriptor.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UsbIface {
    pub number: u8,
    pub class: u8,
    pub subclass: u8,
    pub protocol: u8,
}

/// One USB device as nusb lists it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UsbDev {
    pub vid: u16,
    pub pid: u16,
    /// Bus and ports, `1-4.2` (as Linux's sysfs names the device).
    pub port: String,
    pub manufacturer: Option<String>,
    pub product: Option<String>,
    /// Only used to tell units apart, never shown.
    pub serial: Option<String>,
    pub interfaces: Vec<UsbIface>,
    /// Windows: the driver Windows gave it (`WinUSB`, `HidUsb`, `usbccgp`).
    pub driver: Option<String>,
}

/// An I²C adapter (Linux sysfs).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct I2cAdapter {
    pub number: u32,
    pub name: String,
}

/// What the system says about the SMBus and graphics card buses. Facts that
/// don't apply to the platform stay `None`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct BusFacts {
    /// Windows: PawnIO's installation, `None` when it isn't installed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pawnio: Option<PawnIoFacts>,
    /// Windows: PawnIO's SMBus module (`SmbusPIIX4.bin`) is in the module folder.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pawnio_module: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub module_dir: Option<String>,
    /// Windows: this process has administrator rights (PawnIO needs them).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub admin: Option<bool>,
    /// Windows: NVIDIA's `nvapi64.dll` is in System32.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nvapi: Option<bool>,
    /// Windows: AMD's ADL (`atiadlxx.dll`, the Radeon cards' I2C line) is in System32.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub adl: Option<bool>,
    /// Linux: the i2c-dev kernel module is loaded.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub i2c_dev: Option<bool>,
    /// Linux: the I²C adapters in sysfs.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub i2c_adapters: Vec<I2cAdapter>,
    /// Linux: NVIDIA's kernel driver is loaded.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nvidia_driver: Option<bool>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct PawnIoFacts {
    pub version: Option<String>,
    pub dir: Option<String>,
    /// `PawnIOLib.dll` is in `dir`.
    pub library: bool,
}

/// Everything [`gather`] collects.
#[derive(Clone, Debug)]
pub struct Listing {
    pub hid: Result<Vec<HidIface>, String>,
    pub usb: Result<Vec<UsbDev>, String>,
    /// Running programs, as the process list names them (`iCUE.exe`, `openrgb`).
    pub processes: Vec<String>,
    pub os: Os,
    pub buses: BusFacts,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Os {
    Windows,
    Linux,
    Other,
}

impl Os {
    fn current() -> Self {
        if cfg!(windows) {
            Os::Windows
        } else if cfg!(target_os = "linux") {
            Os::Linux
        } else {
            Os::Other
        }
    }
}

/// Lists the hardware. Every call here only enumerates: hidapi's device list
/// (sysfs on Linux), nusb's device list with the strings the system has cached,
/// the process names, and the files and registry entries the buses need.
pub fn gather(cfg: &Config) -> Listing {
    Listing {
        hid: list_hid(),
        usb: list_usb(),
        processes: candela_smbus::conflicts::running_processes(),
        os: Os::current(),
        buses: bus_facts(cfg),
    }
}

fn text(s: Option<&str>) -> Option<String> {
    s.map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn list_hid() -> Result<Vec<HidIface>, String> {
    let api = candela_drivers::hid_util::search::list_all().map_err(|e| format!("listing HID devices: {e}"))?;
    Ok(api
        .device_list()
        .map(|info| HidIface {
            vid: info.vendor_id(),
            pid: info.product_id(),
            interface: info.interface_number(),
            usage_page: info.usage_page(),
            usage: info.usage(),
            path: info.path().to_string_lossy().into_owned(),
            manufacturer: text(info.manufacturer_string()),
            product: text(info.product_string()),
            serial: text(info.serial_number()),
            bus: match info.bus_type() {
                hidapi::BusType::Usb => "usb",
                hidapi::BusType::Bluetooth => "bluetooth",
                hidapi::BusType::I2c => "i2c",
                hidapi::BusType::Spi => "spi",
                hidapi::BusType::Unknown => "unknown",
            },
            usb_port: hid_usb_port(info),
        })
        .collect())
}

/// The USB device a hidraw interface belongs to, from sysfs
/// (`…/1-4.2/1-4.2:1.1/0003:…` gives `1-4.2`). Reads sysfs only.
#[cfg(target_os = "linux")]
fn hid_usb_port(info: &hidapi::DeviceInfo) -> Option<String> {
    let node = info.path().to_str().ok()?.strip_prefix("/dev/")?;
    let dev = std::fs::canonicalize(format!("/sys/class/hidraw/{node}/device")).ok()?;
    usb_port_from_sysfs(&dev)
}

#[cfg(not(target_os = "linux"))]
fn hid_usb_port(_info: &hidapi::DeviceInfo) -> Option<String> {
    None
}

/// `1-4.2` from a HID device's sysfs path `…/1-4.2/1-4.2:1.1/0003:1B1C:0C1E.0005`.
#[cfg(any(target_os = "linux", test))]
fn usb_port_from_sysfs(dev: &Path) -> Option<String> {
    let iface = dev.parent()?.file_name()?.to_str()?;
    let (port, _) = iface.split_once(':')?;
    // USB devices are `<bus>-<port>[.<port>…]`; anything else (I²C, Bluetooth) isn't USB.
    let (bus, chain) = port.split_once('-')?;
    let numbers = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    (numbers(bus) && chain.split('.').all(numbers)).then(|| port.to_string())
}

fn list_usb() -> Result<Vec<UsbDev>, String> {
    use nusb::MaybeFuture;
    let list = nusb::list_devices()
        .wait()
        .map_err(|e| format!("listing USB devices: {e}"))?;
    Ok(list
        .map(|d| UsbDev {
            vid: d.vendor_id(),
            pid: d.product_id(),
            port: usb_port(&d),
            // Only cached strings: fetching the others would ask the device.
            manufacturer: text(d.manufacturer_string()),
            product: text(d.product_string()),
            serial: text(d.serial_number()),
            interfaces: d
                .interfaces()
                .map(|i| UsbIface {
                    number: i.interface_number(),
                    class: i.class(),
                    subclass: i.subclass(),
                    protocol: i.protocol(),
                })
                .collect(),
            driver: usb_driver(&d),
        })
        .collect())
}

fn usb_port(d: &nusb::DeviceInfo) -> String {
    #[cfg(target_os = "linux")]
    let bus = d.busnum().to_string();
    #[cfg(not(target_os = "linux"))]
    let bus = d.bus_id().to_string();
    let chain: Vec<String> = d.port_chain().iter().map(u8::to_string).collect();
    if chain.is_empty() {
        format!("{bus}:{}", d.device_address())
    } else {
        format!("{bus}-{}", chain.join("."))
    }
}

#[cfg(windows)]
fn usb_driver(d: &nusb::DeviceInfo) -> Option<String> {
    d.driver().map(str::to_string)
}

#[cfg(not(windows))]
fn usb_driver(_d: &nusb::DeviceInfo) -> Option<String> {
    None
}

#[cfg(windows)]
fn bus_facts(cfg: &Config) -> BusFacts {
    let module_dir = cfg.smbus.pawnio_module_dir.clone().or_else(|| {
        std::env::current_exe()
            .ok()
            .and_then(|e| e.parent().map(Path::to_path_buf))
    });
    let system32 = std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
        .join("System32");
    BusFacts {
        pawnio: crate::system::win::pawnio().map(|p| PawnIoFacts {
            version: p.version,
            dir: p.dir.map(|d| d.display().to_string()),
            library: p.lib,
        }),
        pawnio_module: Some(
            module_dir
                .as_ref()
                .is_some_and(|d| d.join(candela_smbus::pawnio::MODULE_FILE).is_file()),
        ),
        module_dir: module_dir.map(|d| d.display().to_string()),
        admin: crate::winctl::is_admin(),
        nvapi: Some(system32.join("nvapi64.dll").is_file()),
        adl: Some(system32.join("atiadlxx.dll").is_file()),
        ..BusFacts::default()
    }
}

/// Reads sysfs and procfs only: the `/dev/i2c-N` nodes are never touched.
#[cfg(target_os = "linux")]
fn bus_facts(_cfg: &Config) -> BusFacts {
    let mut adapters: Vec<I2cAdapter> = std::fs::read_dir("/sys/bus/i2c/devices")
        .map(|entries| {
            entries
                .flatten()
                .filter_map(|e| {
                    let number = e.file_name().to_str()?.strip_prefix("i2c-")?.parse().ok()?;
                    let name = std::fs::read_to_string(e.path().join("name")).ok()?;
                    Some(I2cAdapter {
                        number,
                        name: name.trim().to_string(),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    adapters.sort_by_key(|a| a.number);
    BusFacts {
        i2c_dev: Some(
            Path::new("/sys/module/i2c_dev").exists() || Path::new("/sys/class/i2c-dev").exists(),
        ),
        i2c_adapters: adapters,
        nvidia_driver: Some(Path::new("/proc/driver/nvidia/version").exists()),
        ..BusFacts::default()
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
fn bus_facts(_cfg: &Config) -> BusFacts {
    BusFacts::default()
}

// ---------------------------------------------------------------------------
// The settings it is judged by
// ---------------------------------------------------------------------------

/// The settings that decide what Candela opens.
pub struct Settings {
    pub path: PathBuf,
    pub config: Config,
    /// `--experimental`.
    pub experimental_flag: bool,
    pub rules: Vec<DeviceRule>,
    /// Problems reading the settings or the device rules.
    pub notes: Vec<String>,
}

impl Settings {
    /// Reads the settings at `path` and the device rules next to them (only reads).
    fn read(path: &Path, experimental_flag: bool) -> Self {
        let mut notes = Vec::new();
        let config = match Config::load(path) {
            Ok(c) => c,
            Err(e) => {
                notes.push(format!("{e:#}; judging by the default settings"));
                Config::default()
            }
        };
        let dir = path.parent().unwrap_or(Path::new(".")).join("devices");
        let (rules, rule_notes) = crate::device_rules::load(&dir);
        notes.extend(rule_notes);
        Self {
            path: path.to_path_buf(),
            config,
            experimental_flag,
            rules,
            notes,
        }
    }

    fn native(&self) -> bool {
        self.config.hid
    }

    fn experimental(&self) -> bool {
        self.config.experimental_drivers || self.experimental_flag
    }
}

// ---------------------------------------------------------------------------
// The report
// ---------------------------------------------------------------------------

/// What Candela would do with one match.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// Opened (or, for a sensor, read).
    Open,
    /// Its driver is experimental and experimental drivers are off.
    Experimental,
    /// Its module isn't installed.
    NotInstalled,
    /// Native USB drivers are off.
    NativeOff,
    /// The sensor source is turned off.
    Off,
    /// What it needs isn't there: a bus that can't be reached, or another program
    /// that must not run at the same time.
    Unavailable,
}

/// A driver, module or sensor that would take a device.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Match {
    /// The driver name (the start of device ids), or the sensor source.
    pub driver: String,
    /// The module's name, for drivers that are modules.
    pub module: Option<&'static str>,
    /// `"lighting"`, `"screen"`, `"AIO lighting"`, `"audio"` or `"sensor"`.
    pub kind: &'static str,
    pub vendor: String,
    pub name: String,
    pub experimental: bool,
    /// The device rule that matched it, when one did.
    pub rule: Option<String>,
    /// The HID interfaces it matched.
    pub interfaces: Vec<String>,
    pub verdict: Verdict,
    /// What Candela would do, in words.
    pub why: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct HidEntry {
    /// USB interface number, when the platform tells.
    pub interface: Option<i32>,
    pub usage_page: String,
    pub usage: String,
    pub bus: &'static str,
    pub path: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct UsbInterfaceEntry {
    pub number: u8,
    pub class: String,
}

/// One physical device: a USB device with its HID interfaces, or HID interfaces
/// without a USB device (Bluetooth, I²C, or when the USB list failed).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DeviceEntry {
    pub vid: String,
    pub pid: String,
    pub manufacturer: Option<String>,
    pub product: Option<String>,
    /// `usb 1-4.2`, `bluetooth`, or the HID path.
    pub location: String,
    pub usb_interfaces: Vec<UsbInterfaceEntry>,
    pub hid: Vec<HidEntry>,
    /// Windows: the driver Windows gave the device.
    pub windows_driver: Option<String>,
    pub matches: Vec<Match>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SettingsEntry {
    pub config: String,
    pub native_drivers: bool,
    pub experimental_drivers: bool,
    /// The installed modules; `None` until the first device search decides (every
    /// module counts as installed until then).
    pub modules: Option<Vec<String>>,
    pub device_rules: Vec<String>,
}

/// Graphics card or RAM lighting over the SMBus or I²C.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct BusEntry {
    pub what: &'static str,
    pub module: &'static str,
    /// The bus is there and usable, as far as can be told without opening it.
    pub reachable: bool,
    pub verdict: Verdict,
    pub why: String,
    /// What was found, and what is missing.
    pub notes: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Report {
    pub version: &'static str,
    pub os: Os,
    pub settings: SettingsEntry,
    pub devices: Vec<DeviceEntry>,
    /// Other lighting programs running now.
    pub conflicts: Vec<Conflict>,
    pub buses: Vec<BusEntry>,
    pub bus_facts: BusFacts,
    /// Problems listing devices or reading the settings.
    pub notes: Vec<String>,
}

fn hex(v: u16) -> String {
    format!("{v:04x}")
}

/// A listed HID interface as detection matches it: ids, interface number, usage
/// page and usage, and on Windows the top-level collection its path names.
fn interface(h: &HidIface) -> Interface {
    Interface::new(h.vid, h.pid, h.interface, h.usage_page, h.usage, &h.path)
}

/// Whether a driver entry matches a HID interface, by the rules of the HID scan
/// (`SupportedDevice::matches_interface`).
#[cfg(test)]
fn entry_matches(e: &SupportedDevice, h: &HidIface) -> bool {
    e.matches_interface(&interface(h))
}

/// Whether an LCD's HID entry matches (`SupportedLcd::matches_hid`): ids, and the
/// interface number where the platform tells it.
fn lcd_matches(e: &candela_lcd::SupportedLcd, h: &HidIface) -> bool {
    !e.usb_bulk
        && (e.vid, e.pid) == (h.vid, h.pid)
        && e.hid_interface
            .is_none_or(|i| h.interface == i || h.interface == -1)
}

/// As `candela_lcd::SupportedLighting::matches_hid`: the XC7's LEDs are reached
/// through its screen's interface only.
fn aio_matches(e: &candela_lcd::SupportedLighting, h: &HidIface) -> bool {
    !e.usb_bulk
        && (e.vid, e.pid) == (h.vid, h.pid)
        && e.hid_interface
            .is_none_or(|i| h.interface == i || h.interface == -1)
}

fn iface_label(h: &HidIface) -> String {
    let n = if h.interface >= 0 {
        format!("interface {}", h.interface)
    } else {
        "HID".to_string()
    };
    format!(
        "{n} (usage page {} usage {})",
        hex(h.usage_page),
        hex(h.usage)
    )
}

/// What Candela does with a native device of driver `driver`, checked in the
/// order the user would fix them: native drivers, the module, experimental drivers.
/// Like the device search, only a module that isn't installed keeps its driver off
/// (a driver without a module entry is never held back).
fn native_verdict(s: &Settings, driver: &str, experimental: bool) -> (Verdict, String) {
    let module = modules::of_driver(driver).map_or(driver, |p| p.name);
    if !s.native() {
        (
            Verdict::NativeOff,
            "not opened: native USB drivers are off (setting \"hid\")".into(),
        )
    } else if modules::not_installed(&s.config)
        .iter()
        .any(|d| d == driver)
    {
        (
            Verdict::NotInstalled,
            format!("not opened: the {module} module is off (Modules page)"),
        )
    } else if experimental && !s.experimental() {
        (
            Verdict::Experimental,
            "not opened: its driver is experimental (turn on experimental drivers)".into(),
        )
    } else {
        (Verdict::Open, "Candela opens it".into())
    }
}

/// A match of a native driver's entry.
fn native_match(
    s: &Settings,
    kind: &'static str,
    driver: &str,
    vendor: &str,
    name: &str,
    experimental: bool,
) -> Match {
    let (verdict, mut why) = native_verdict(s, driver, experimental);
    if verdict == Verdict::Open && (kind == "AIO lighting" || kind == "screen lighting") {
        why = "Candela finds it, and opens it once a lighting mode needs it".into();
    }
    Match {
        driver: driver.to_string(),
        module: modules::of_driver(driver).map(|p| p.name),
        kind,
        vendor: vendor.to_string(),
        name: name.to_string(),
        experimental,
        rule: None,
        interfaces: Vec::new(),
        verdict,
        why,
    }
}

/// The matches of one device's HID interfaces: per interface what the HID scan
/// opens it as (the first lighting entry, else the first device rule), and
/// screens and AIO lighting. One row per driver, listing the interfaces it matched.
fn hid_matches(s: &Settings, ifaces: &[&HidIface]) -> Vec<Match> {
    let lighting = candela_drivers::Matcher::new(&s.rules);
    let lcds = candela_lcd::supported_lcds();
    let aio = candela_lcd::supported_lighting();
    let mut rows: Vec<Match> = Vec::new();
    let mut add = |m: Match, h: &HidIface| {
        let same = |r: &&mut Match| {
            (r.kind, &r.driver, &r.name, &r.rule) == (m.kind, &m.driver, &m.name, &m.rule)
        };
        match rows.iter_mut().find(same) {
            Some(row) => row.interfaces.push(iface_label(h)),
            None => rows.push(Match {
                interfaces: vec![iface_label(h)],
                ..m
            }),
        }
    };
    for h in ifaces {
        if let Some(found) = lighting.find(&interface(h)) {
            // A device rule's entry is the known device's driver with the rule's
            // names, always experimental.
            let e = found.entry;
            let m = native_match(s, "lighting", e.driver, e.vendor, e.name, e.experimental);
            add(
                Match {
                    rule: found.rule.map(|r| r.id.clone()),
                    ..m
                },
                h,
            );
        }
        if let Some(e) = lcds.iter().find(|e| lcd_matches(e, h)) {
            add(
                native_match(s, "screen", e.driver, e.vendor, e.name, e.experimental),
                h,
            );
        }
        if let Some(e) = aio.iter().find(|e| aio_matches(e, h)) {
            add(
                native_match(
                    s,
                    "AIO lighting",
                    e.driver,
                    e.vendor,
                    e.name,
                    e.experimental,
                ),
                h,
            );
        }
    }
    rows
}

/// The matches of a USB device by its ids alone: raw-USB screens and those that are a
/// USB disk, raw-USB lighting (the HydroShift II's cooler, the Universal Screen's
/// ring), the raw-USB drivers' devices (each of the Lian Li wireless controller's
/// dongles, the Elgato Wave devices), and the WireView's serial port.
fn usb_matches(s: &Settings, d: &UsbDev, os: Os) -> Vec<Match> {
    let ids = (d.vid, d.pid);
    let mut out = Vec::new();
    let raw = candela_lcd::supported_lcds()
        .into_iter()
        .filter(|e| e.usb_bulk);
    for e in raw.chain(candela_lcd::supported_disk_lcds()) {
        if (e.vid, e.pid) == ids {
            out.push(native_match(
                s,
                "screen",
                e.driver,
                e.vendor,
                e.name,
                e.experimental,
            ));
        }
    }
    for e in candela_lcd::supported_lighting() {
        if e.usb_bulk && (e.vid, e.pid) == ids {
            let aio = e.driver == candela_lcd::drivers::lianli_aio_lighting::DRIVER;
            let mut m = native_match(
                s,
                if aio { "AIO lighting" } else { "screen lighting" },
                e.driver,
                e.vendor,
                e.name,
                e.experimental,
            );
            // The HydroShift II's cooler drives no lighting, only the pump and fans.
            if aio && m.verdict == Verdict::Open {
                m.why = "Candela finds it, and opens it once Fan control sets its pump or fans"
                    .into();
            }
            out.push(m);
        }
    }
    // Raw USB, not HID: a device of the driver, or one of the USB devices that
    // make one up, named after the device with what the part is.
    for driver in candela_drivers::DRIVERS
        .iter()
        .filter(|x| matches!(x.open, Open::Usb | Open::SerialPort(_)))
    {
        let part = driver.parts.iter().find(|p| (p.vid, p.pid) == ids);
        let own = driver
            .devices
            .iter()
            .find(|e| e.vid == d.vid && e.pid == Some(d.pid));
        if part.is_none() && own.is_none() {
            continue;
        }
        let device = own.or(driver.devices.first());
        let name = device.map_or(driver.name, |e| e.name);
        let name = match part {
            Some(p) => format!("{name} ({})", p.what),
            None => name.to_string(),
        };
        let vendor = device.map_or(driver.vendor, |e| e.vendor);
        // The Elgato Wave devices are microphones and audio interfaces, opened on
        // Linux, and on Windows the first-generation models through Elgato's
        // driver (docs/protocols/elgato-wave-windows.md); elsewhere their own
        // settings stay with Elgato's software.
        let wave = driver.id == candela_drivers::elgato_wave::DRIVER;
        let mut m = native_match(
            s,
            if wave { "audio" } else { "lighting" },
            driver.id,
            vendor,
            &name,
            driver.experimental,
        );
        if wave && m.verdict == Verdict::Open {
            match os {
                Os::Linux => {}
                Os::Windows if candela_drivers::elgato_wave::on_windows(d.pid) => {
                    m.why = "Candela opens it through Elgato's driver, which Wave Link installs (Wave \
                             Link itself needn't run)"
                        .into();
                }
                Os::Windows => {
                    m.verdict = Verdict::Unavailable;
                    m.why = "not opened: Candela opens this Elgato Wave model on Linux only for now (on \
                             Windows only the first-generation models, through Elgato's driver)"
                        .into();
                }
                Os::Other => {
                    m.verdict = Verdict::Unavailable;
                    m.why = "not opened: Candela opens Elgato Wave devices on Linux and Windows only"
                        .into();
                }
            }
        }
        // Corsair's older Asetek coolers are opened on Linux and Windows; the id the
        // EVGA and old NZXT coolers share is recognised and never opened.
        if driver.id == candela_drivers::asetek::DRIVER && m.verdict == Verdict::Open {
            let recognised_only = own.is_some_and(|e| {
                candela_drivers::listed(e).iter().all(|(_, driven)| *driven == candela_drivers::Driven::Not)
            });
            if recognised_only {
                m.verdict = Verdict::Unavailable;
                m.why = "not opened: an EVGA CLC or an older NZXT Kraken, which share this id and can't be told \
                         apart, so Candela leaves it alone"
                    .into();
            } else if os == Os::Other {
                m.verdict = Verdict::Unavailable;
                m.why = "not opened: Candela opens these Corsair coolers on Linux and Windows only".into();
            }
        }
        // The AXi power supplies known by name only are in the driver's table, and
        // never opened.
        if driver.id == candela_drivers::corsair_axi::DRIVER
            && candela_drivers::corsair_axi::LEFT_OUT.contains(&d.pid)
            && m.verdict == Verdict::Open
        {
            m.verdict = Verdict::Unavailable;
            m.why = "not opened: Candela knows this model by name only".into();
        }
        out.push(m);
    }
    if ids == WIREVIEW_IDS {
        let installed = crate::modules::installed(&s.config, crate::modules::WIREVIEW);
        let on = s.config.sensors.wireview && installed;
        out.push(Match {
            driver: "wireview".into(),
            module: Some("WireView Pro II"),
            kind: "sensor",
            vendor: "Thermal Grizzly".into(),
            name: "WireView Pro II (or another device with ST's generic serial-port id)".into(),
            experimental: false,
            rule: None,
            interfaces: Vec::new(),
            verdict: if on { Verdict::Open } else { Verdict::Off },
            why: if on {
                "the WireView sensor source reads it over USB serial".into()
            } else if !installed {
                "not read: the WireView Pro II module is off (Modules page)".into()
            } else {
                "not read: the WireView sensor source is turned off".into()
            },
        });
    }
    out
}

/// A USB class code in words.
fn class_name(class: u8) -> String {
    match class {
        0x01 => "audio".into(),
        0x02 => "communications".into(),
        0x03 => "HID".into(),
        0x07 => "printer".into(),
        0x08 => "mass storage".into(),
        0x09 => "hub".into(),
        0x0A => "CDC data".into(),
        0x0B => "smart card".into(),
        0x0E => "video".into(),
        0xE0 => "wireless".into(),
        0xEF => "miscellaneous".into(),
        0xFE => "application specific".into(),
        0xFF => "vendor specific".into(),
        other => format!("class {other:02x}"),
    }
}

fn hid_entry(h: &HidIface) -> HidEntry {
    HidEntry {
        interface: (h.interface >= 0).then_some(h.interface),
        usage_page: hex(h.usage_page),
        usage: hex(h.usage),
        bus: h.bus,
        path: h.path.clone(),
    }
}

/// What tells the units of a device without a USB entry apart: its USB port (two
/// UNI hubs report one serial number), its serial number, or its path without the
/// interface and collection parts.
fn hid_unit(h: &HidIface) -> String {
    let tail = match (&h.usb_port, &h.serial) {
        (Some(p), _) => format!("usb {p}"),
        (None, Some(s)) => format!("serial {s}"),
        (None, None) => {
            let lower = h.path.to_ascii_lowercase();
            let cut = ["&mi_", "&col"]
                .iter()
                .filter_map(|m| lower.find(m))
                .min()
                .unwrap_or(lower.len());
            h.path[..cut].to_string()
        }
    };
    format!("{}:{}:{tail}", hex(h.vid), hex(h.pid))
}

/// The USB device a HID interface belongs to: on Linux the one at its sysfs port;
/// elsewhere the only USB device with its ids, or the one with its serial number.
fn owner(usb: &[UsbDev], h: &HidIface) -> Option<usize> {
    if let Some(port) = &h.usb_port {
        return usb
            .iter()
            .position(|d| (d.vid, d.pid) == (h.vid, h.pid) && &d.port == port);
    }
    if h.bus != "usb" && h.bus != "unknown" {
        return None;
    }
    let same: Vec<usize> = (0..usb.len())
        .filter(|&i| (usb[i].vid, usb[i].pid) == (h.vid, h.pid))
        .collect();
    match same.as_slice() {
        [only] => Some(*only),
        _ => same
            .into_iter()
            .find(|&i| h.serial.is_some() && usb[i].serial == h.serial),
    }
}

/// Judges a listing by the settings: one entry per physical device with what
/// Candela would do with it, the lighting programs that would fight Candela, and
/// the buses of graphics card and RAM lighting.
pub fn judge(l: &Listing, s: &Settings) -> Report {
    let mut notes = s.notes.clone();
    let usb: &[UsbDev] = l.usb.as_deref().unwrap_or_else(|e| {
        notes.push(e.clone());
        &[]
    });
    let hid: &[HidIface] = l.hid.as_deref().unwrap_or_else(|e| {
        notes.push(e.clone());
        &[]
    });
    let mut attached: Vec<Vec<&HidIface>> = vec![Vec::new(); usb.len()];
    let mut loose: BTreeMap<String, Vec<&HidIface>> = BTreeMap::new();
    for h in hid {
        match owner(usb, h) {
            Some(i) => attached[i].push(h),
            None => loose.entry(hid_unit(h)).or_default().push(h),
        }
    }
    let mut devices = Vec::new();
    for (d, ifaces) in usb.iter().zip(&attached) {
        let mut matches = usb_matches(s, d, l.os);
        matches.extend(hid_matches(s, ifaces));
        let first = ifaces.first();
        devices.push(DeviceEntry {
            vid: hex(d.vid),
            pid: hex(d.pid),
            manufacturer: d
                .manufacturer
                .clone()
                .or_else(|| first.and_then(|h| h.manufacturer.clone())),
            product: d
                .product
                .clone()
                .or_else(|| first.and_then(|h| h.product.clone())),
            location: format!("usb {}", d.port),
            usb_interfaces: d
                .interfaces
                .iter()
                .map(|i| UsbInterfaceEntry {
                    number: i.number,
                    class: class_name(i.class),
                })
                .collect(),
            hid: ifaces.iter().map(|h| hid_entry(h)).collect(),
            windows_driver: d.driver.clone(),
            matches,
        });
    }
    for ifaces in loose.values() {
        let h = ifaces[0];
        devices.push(DeviceEntry {
            vid: hex(h.vid),
            pid: hex(h.pid),
            manufacturer: h.manufacturer.clone(),
            product: h.product.clone(),
            location: match (&h.usb_port, h.bus) {
                (Some(p), _) => format!("usb {p}"),
                (None, "usb" | "unknown") => h.path.clone(),
                (None, bus) => bus.to_string(),
            },
            usb_interfaces: Vec::new(),
            hid: ifaces.iter().map(|h| hid_entry(h)).collect(),
            windows_driver: None,
            matches: hid_matches(s, ifaces),
        });
    }
    // The devices Candela has a driver for first, then by ids.
    devices.sort_by(|a, b| {
        (a.matches.is_empty(), &a.vid, &a.pid, &a.location).cmp(&(
            b.matches.is_empty(),
            &b.vid,
            &b.pid,
            &b.location,
        ))
    });
    let running: Vec<String> = l.processes.iter().map(|p| process_name(p)).collect();
    Report {
        version: env!("CARGO_PKG_VERSION"),
        os: l.os,
        settings: SettingsEntry {
            config: s.path.display().to_string(),
            native_drivers: s.native(),
            experimental_drivers: s.experimental(),
            modules: s.config.modules.clone(),
            device_rules: s.rules.iter().map(|r| r.id.clone()).collect(),
        },
        devices,
        conflicts: vendors::conflicts(&running),
        buses: buses(l, s),
        bus_facts: l.buses.clone(),
        notes,
    }
}

/// A process name as the conflict list compares it: lowercase, without `.exe`.
fn process_name(raw: &str) -> String {
    let n = raw.trim().to_lowercase();
    n.strip_suffix(".exe").map(str::to_string).unwrap_or(n)
}

/// What the RAM's SMBus needs and has, on Windows: PawnIO with its library, its
/// SMBus module and administrator rights.
fn windows_ram(f: &BusFacts, notes: &mut Vec<String>) -> bool {
    let library = f.pawnio.as_ref().is_some_and(|p| p.library);
    notes.push(match &f.pawnio {
        Some(p) if p.library => format!(
            "PawnIO {}installed{}",
            p.version
                .as_deref()
                .map(|v| format!("{v} "))
                .unwrap_or_default(),
            p.dir
                .as_deref()
                .map(|d| format!(" in {d}"))
                .unwrap_or_default()
        ),
        Some(_) => "PawnIO is installed but PawnIOLib.dll is missing: reinstall it".into(),
        None => "PawnIO is not installed (pawnio.eu, or winget install namazso.PawnIO)".into(),
    });
    let file = candela_smbus::pawnio::MODULE_FILE;
    let module = f.pawnio_module == Some(true);
    notes.push(match (module, &f.module_dir) {
        (true, _) => format!("{file} found"),
        (false, Some(d)) => format!("{file} is missing from {d}"),
        (false, None) => format!("{file} is missing"),
    });
    let admin = f.admin == Some(true);
    notes.push(if admin {
        "running with administrator rights".into()
    } else {
        "needs administrator rights (this probe runs without them)".into()
    });
    library && module && admin
}

/// The I²C adapters the Linux drivers recognise, by name.
fn adapters(f: &BusFacts, port: fn(&str) -> Option<u8>) -> Vec<String> {
    f.i2c_adapters
        .iter()
        .filter(|a| port(&a.name).is_some())
        .map(|a| format!("i2c-{} \"{}\"", a.number, a.name))
        .collect()
}

/// RAM and graphics card lighting: whether their buses can be reached, and what
/// Candela would do with them.
fn buses(l: &Listing, s: &Settings) -> Vec<BusEntry> {
    let f = &l.buses;
    let mut ram_notes = Vec::new();
    let mut gpu_notes = Vec::new();
    // Whether a card with an NVIDIA GPU can be reached, and one with a Radeon.
    let (ram_ok, nvidia_ok, radeon_ok) = match l.os {
        Os::Windows => {
            let ram = windows_ram(f, &mut ram_notes);
            let nvapi = f.nvapi == Some(true);
            gpu_notes.push(if nvapi {
                "NVAPI found (nvapi64.dll)".into()
            } else {
                "NVAPI not found (nvapi64.dll comes with NVIDIA's driver)".into()
            });
            // Radeon cards: their OEM I2C line through ADL.
            let adl = f.adl == Some(true);
            gpu_notes.push(if adl {
                "ADL found (atiadlxx.dll)".into()
            } else {
                "ADL not found (atiadlxx.dll comes with AMD's driver)".into()
            });
            (ram, nvapi, adl)
        }
        Os::Linux => {
            let i2c_dev = f.i2c_dev == Some(true);
            let dev_note = if i2c_dev {
                "i2c-dev is loaded (access to /dev/i2c-N needs the udev rule; not checked)"
            } else {
                "the i2c-dev kernel module isn't loaded (sudo modprobe i2c-dev)"
            };
            let piix4 = adapters(f, candela_smbus::linux::piix4_adapter_port);
            let nvidia = adapters(f, candela_smbus::linux::nvidia_adapter_port);
            ram_notes.push(dev_note.to_string());
            ram_notes.push(if piix4.is_empty() {
                "no AMD chipset SMBus (PIIX4) adapter".into()
            } else {
                format!("chipset SMBus: {}", piix4.join(", "))
            });
            gpu_notes.push(dev_note.to_string());
            gpu_notes.push(if nvidia.is_empty() {
                "no NVIDIA I2C adapter (NVIDIA's driver adds them)".into()
            } else {
                format!("graphics card I2C: {}", nvidia.join(", "))
            });
            // Radeon cards: amdgpu's OEM I2C bus.
            let amd: Vec<String> = f
                .i2c_adapters
                .iter()
                .filter(|a| candela_smbus::linux::is_amdgpu_oem_adapter(&a.name))
                .map(|a| format!("i2c-{} \"{}\"", a.number, a.name))
                .collect();
            gpu_notes.push(if amd.is_empty() {
                "no amdgpu OEM I2C bus (Radeon cards have one with Linux 6.15 or newer)".into()
            } else {
                format!("Radeon OEM I2C: {}", amd.join(", "))
            });
            gpu_notes.push("NVAPI is Windows only; Linux uses the driver's I2C adapters".into());
            (i2c_dev && !piix4.is_empty(), i2c_dev && !nvidia.is_empty(), i2c_dev && !amd.is_empty())
        }
        Os::Other => (false, false, false),
    };
    use candela_smbus::GpuDriver;
    use candela_smbus::conflicts::{RAM_CONFLICTS, dram_clash, find};
    // Other makers' sticks share the RAM's bus, and each family has its own switch.
    let mut sticks_notes = ram_notes.clone();
    let families = &s.config.smbus.dram_lighting;
    let on: Vec<&str> = candela_smbus::dram_lighting::SWITCHES
        .iter()
        .filter(|w| families.get(w.key) == Some(true))
        .map(|w| w.label)
        .collect();
    if !on.is_empty() {
        sticks_notes.push(format!("switched on: {}", on.join(", ")));
    }
    let sticks_clash = dram_clash(&l.processes);
    let ram_clash = find(&l.processes, RAM_CONFLICTS);
    if !ram_clash.is_empty() {
        ram_notes.push(format!(
            "{} may drive the RAM lighting too (it would flicker)",
            ram_clash.join(", ")
        ));
    }
    // Probed only with experimental drivers on (while their descriptors say so),
    // under the native-drivers switch.
    let judged = |driver: &'static str, reachable: bool, clash: &[&str]| {
        let experimental = candela_drivers::descriptor(driver).is_none_or(|d| d.experimental);
        let (v, why) = native_verdict(s, driver, experimental);
        match v {
            Verdict::Open if !reachable => (
                Verdict::Unavailable,
                "not opened: the bus can't be reached".to_string(),
            ),
            Verdict::Open if !clash.is_empty() => (
                Verdict::Unavailable,
                format!(
                    "not opened while {} runs (the controller allows one writer)",
                    clash.join(", ")
                ),
            ),
            Verdict::Open => (
                Verdict::Open,
                "Candela looks for the devices it supports there".to_string(),
            ),
            v => (v, why),
        }
    };
    // An Arc card's bus; a processor's own may have the same name.
    let intel_ok = l.os == Os::Linux
        && f.i2c_dev == Some(true)
        && f.i2c_adapters.iter().any(|a| candela_smbus::linux::is_designware_adapter(&a.name));
    let ram = candela_smbus::corsair_dram::DRIVER;
    let sticks = candela_smbus::dram_lighting::DRIVER;
    let (ram_verdict, ram_why) = judged(ram, ram_ok, &[]);
    // Each graphics card maker's cards, and the programs that write to them too.
    let cards = |driver: GpuDriver, what: &'static str| {
        let clash = driver.clash(&l.processes);
        let mut notes = gpu_notes.clone();
        if !clash.is_empty() {
            notes.push(format!("{} is running", clash.join(", ")));
        }
        let reachable = (nvidia_ok && driver.drives(candela_smbus::ene::NVIDIA))
            || (radeon_ok && driver.drives(candela_smbus::ene::AMD))
            || (intel_ok && driver.drives(candela_smbus::asrock_gpu::INTEL));
        let (verdict, why) = judged(driver.id(), reachable, &clash);
        BusEntry { what, module: driver.id(), reachable, verdict, why, notes }
    };
    let (sticks_verdict, sticks_why) = match judged(sticks, ram_ok, &sticks_clash) {
        (Verdict::Open, _) if !families.any() => (
            Verdict::Off,
            "not looked for: every family of sticks is off (smbus.dram_lighting in the settings)"
                .to_string(),
        ),
        judged => judged,
    };
    let mut entries = vec![
        BusEntry {
            what: "RAM lighting (Corsair DDR5) over the chipset SMBus",
            module: ram,
            reachable: ram_ok,
            verdict: ram_verdict,
            why: ram_why,
            notes: ram_notes,
        },
        cards(GpuDriver::Ene, "Graphics card lighting (ASUS ENE) over the card's I2C bus"),
        BusEntry {
            what: "RAM lighting of other sticks (ENE, T-Force Xtreem, Corsair DDR4) over the chipset SMBus",
            module: sticks,
            reachable: ram_ok,
            verdict: sticks_verdict,
            why: sticks_why,
            notes: sticks_notes,
        },
        cards(GpuDriver::Gigabyte, "Graphics card lighting (Gigabyte) over the card's I2C bus"),
        cards(GpuDriver::Evga, "Graphics card lighting (EVGA) over the card's I2C bus"),
        cards(GpuDriver::Galax, "Graphics card lighting (Galax, KFA2) over the card's I2C bus"),
        cards(GpuDriver::AsusAura, "Graphics card lighting (older ASUS cards) over the card's I2C bus"),
        cards(GpuDriver::Palit, "Graphics card lighting (Palit, Gainward, PNY) over the card's I2C bus"),
        cards(GpuDriver::Pny, "Graphics card lighting (PNY) over the card's I2C bus"),
        cards(GpuDriver::Msi, "Graphics card lighting (MSI) over the card's I2C bus"),
        cards(GpuDriver::Colorful, "Graphics card lighting (Colorful) over the card's I2C bus"),
        cards(GpuDriver::Zotac, "Graphics card lighting (Zotac) over the card's I2C bus"),
        cards(GpuDriver::PowerColor, "Graphics card lighting (PowerColor) over the card's I2C bus"),
        cards(GpuDriver::Sapphire, "Graphics card lighting (Sapphire) over the card's I2C bus"),
    ];
    // AMD's Windows driver doesn't take these cards' messages.
    if l.os == Os::Linux {
        entries.push(cards(GpuDriver::Asrock, "Graphics card lighting (ASRock) over the card's I2C bus"));
    }
    entries
}

// ---------------------------------------------------------------------------
// Human-readable output
// ---------------------------------------------------------------------------

fn title(d: &DeviceEntry) -> String {
    let name = match (&d.manufacturer, &d.product) {
        (Some(m), Some(p)) if !p.starts_with(m.as_str()) => format!("{m} {p}"),
        (_, Some(p)) => p.clone(),
        (Some(m), None) => m.clone(),
        (None, None) => "(no name)".into(),
    };
    format!("{}:{}  {name}  [{}]", d.vid, d.pid, d.location)
}

fn interfaces_line(d: &DeviceEntry) -> Option<String> {
    let mut parts = Vec::new();
    if !d.usb_interfaces.is_empty() {
        let list: Vec<String> = d
            .usb_interfaces
            .iter()
            .map(|i| format!("{} {}", i.number, i.class))
            .collect();
        parts.push(format!("interfaces {}", list.join(", ")));
    }
    if !d.hid.is_empty() {
        let mut pages: Vec<String> = d
            .hid
            .iter()
            .map(|h| match h.interface {
                Some(n) => format!("{}/{} on {n}", h.usage_page, h.usage),
                None => format!("{}/{}", h.usage_page, h.usage),
            })
            .collect();
        pages.dedup();
        parts.push(format!("HID usage page/usage {}", pages.join(", ")));
    }
    if let Some(drv) = &d.windows_driver {
        parts.push(format!("Windows driver {drv}"));
    }
    (!parts.is_empty()).then(|| parts.join("; "))
}

/// The report as text for people.
pub fn human(r: &Report) -> String {
    let mut o = String::new();
    let _ = writeln!(
        o,
        "Candela {} probe (read-only: nothing was opened, sent or written)",
        r.version
    );
    let st = &r.settings;
    let modules = match &st.modules {
        Some(m) if m.is_empty() => "none installed".to_string(),
        Some(m) => m.join(", "),
        None => "all, until the first device search decides".to_string(),
    };
    let _ = writeln!(o, "Settings: {}", st.config);
    let _ = writeln!(
        o,
        "  native USB drivers {}, experimental drivers {}",
        if st.native_drivers { "on" } else { "off" },
        if st.experimental_drivers { "on" } else { "off" }
    );
    let _ = writeln!(o, "  modules: {modules}");
    if !st.device_rules.is_empty() {
        let _ = writeln!(o, "  device rules: {}", st.device_rules.join(", "));
    }
    let (known, other): (Vec<&DeviceEntry>, Vec<&DeviceEntry>) =
        r.devices.iter().partition(|d| !d.matches.is_empty());
    let _ = writeln!(o, "\nDevices Candela has a driver for: {}", known.len());
    for d in &known {
        let _ = writeln!(o, "  {}", title(d));
        if let Some(line) = interfaces_line(d) {
            let _ = writeln!(o, "    {line}");
        }
        for m in &d.matches {
            let mut about = vec![format!("driver {}", m.driver)];
            about.extend(m.module.map(|n| format!("module {n}")));
            about.extend(m.rule.as_ref().map(|r| format!("device rule {r}")));
            about.push(
                if m.experimental {
                    "experimental"
                } else {
                    "tested"
                }
                .to_string(),
            );
            let _ = writeln!(
                o,
                "    {}: {} {} ({})",
                m.kind,
                m.vendor,
                m.name,
                about.join(", ")
            );
            if !m.interfaces.is_empty() {
                let _ = writeln!(o, "      matches {}", m.interfaces.join(", "));
            }
            let _ = writeln!(o, "      {}", m.why);
        }
    }
    let _ = writeln!(o, "\nOther USB and HID devices: {}", other.len());
    for d in &other {
        let _ = writeln!(o, "  {}", title(d));
        if let Some(line) = interfaces_line(d) {
            let _ = writeln!(o, "    {line}");
        }
    }
    let _ = writeln!(
        o,
        "\nOther lighting programs running: {}",
        r.conflicts.len()
    );
    for c in &r.conflicts {
        let _ = writeln!(
            o,
            "  {} (fights over {}): {}",
            c.app,
            c.devices,
            c.processes.join(", ")
        );
    }
    let _ = writeln!(o, "\nGraphics card and RAM lighting:");
    for b in &r.buses {
        let reach = if b.reachable {
            "bus reachable"
        } else {
            "bus not reachable"
        };
        let _ = writeln!(o, "  {} (module {}): {reach}", b.what, b.module);
        for n in &b.notes {
            let _ = writeln!(o, "    {n}");
        }
        let _ = writeln!(o, "    {}", b.why);
    }
    if !r.notes.is_empty() {
        let _ = writeln!(o, "\nNotes:");
        for n in &r.notes {
            let _ = writeln!(o, "  {n}");
        }
    }
    o
}

mod capture;

#[cfg(test)]
mod tests;
