//! One descriptor per driver: what the driver is called, whose hardware it drives,
//! what it controls, the devices it supports and how they are opened.
//!
//! Every list of drivers is made from [`DRIVERS`], so the lists can't drift apart:
//! detection ([`crate::detect`]) and the hardware lists ([`crate::supported_devices`])
//! here, and in the service the module catalogue, the supported-hardware list,
//! `candela probe` and the check of the Linux udev rules. A new driver is its module
//! (with `SUPPORTED` and `open`) and one entry here; where the service still wants
//! words of its own for a driver (the Modules page's description, the hardware
//! list's notes), its tests fail until they are written.
//!
//! Screens and AIO lighting (candela-lcd), RAM and graphics-card lighting
//! (candela-smbus) and the motherboard's fan headers (candela-sensors) are driven by
//! crates that build on this one or beside it, so their descriptors are here too,
//! without `devices`: those crates list their own ([`Open::Lcd`], [`Open::Smbus`],
//! [`Open::SuperIo`], [`Open::Disk`]), and the service's tests tie the two together.
//! So is the keyboard light of HP's OMEN laptops, a part of the computer its BIOS
//! lights ([`Open::Firmware`]), whose driver looks for it itself, and USB headsets
//! no driver knows, reached through the system's sound devices ([`Open::Sound`]).

use crate::{
    SupportedDevice, acer_nitro, alienfx, amd_wraith_prism, aorus_laptop, aquacomputer, arctic_fan_controller,
    asetek,
    asrock_polychrome_usb,
    astro, astro_gen5, asus_aura_usb, asus_laptop_keyboard, asus_rog_keyboard, asus_rog_monitor, asus_rog_mouse,
    asus_ryujin,
    bequiet_io, cooler_master,
    corsair_axi, corsair_commander_core, corsair_hydro, corsair_icue_link, corsair_lighting_node,
    corsair_peripherals, corsair_psu, creative_g6, das_keyboard, ducky, elgato_wave, fractal_adjust, gigabyte_aorus_mouse,
    gigabyte_rgb_fusion2, gigabyte_waterforce, hid_lamparray, hp_omen_30l, hp_omen_laptop, usb_audio, hyperx, hyperx_cloud, hyperx_headset, hyte_nexus,
    ite_laptop, jabra_link, keychron_qmk, lenovo_legion,
    lianli_edge_hub, lianli_flex_usb, lianli_galahad2_trinity, lianli_strimer_plus,
    lianli_tl_fan,
    lianli_uni_hub, lianli_uni_hub_slinf, lianli_wireless, logitech_centurion, logitech_hidpp,
    logitech_wheel, logitech_x56, moza_wheel, msi_coreliquid, msi_laptop_keyboard, msi_mystic_light, msi_psu, nzxt,
    nzxt_e_psu, phanteks_nexlinq, poly_dongle, razer,
    razer_fan_controller, roccat, sony_playstation, steelseries, thermaltake, turtle_beach_kp7, via,
    virpil_vpc, wooting,
    lg_monitor, msi_monitor, cooler_master_monitor,
};
use Control::{Fans, Lighting, Power, Pump, Readings, Screen, Settings, Temperatures};
use crate::serial_port::OpenSerial;
use candela_core::Device;
use hidapi::HidApi;

/// What opening one HID interface gave: the device or why not, and the driver's
/// notes about it (parts of the device it leaves alone, say).
pub type Opened = (Result<Box<dyn Device>, String>, Vec<String>);

/// Opens one HID interface that matched `entry` (a device rule's device is opened
/// with the entry of the device it is like).
pub type OpenHid = fn(&HidApi, &hidapi::DeviceInfo, &'static SupportedDevice) -> Opened;

/// How a driver's devices are found and opened.
#[derive(Clone, Copy)]
pub enum Open {
    /// HID interfaces in hidapi's device list (hidraw on Linux), which
    /// [`crate::detect`] matches against [`Descriptor::devices`] and opens with this
    /// function.
    Hid(OpenHid),
    /// Raw USB devices (nusb: usbfs on Linux, WinUSB on Windows), which the driver
    /// finds and opens itself ([`lianli_wireless::detect`], [`lianli_flex_usb::detect`],
    /// and [`elgato_wave::detect`]: on Linux over usbfs, on Windows the
    /// first-generation models through Elgato's own driver).
    Usb,
    /// Screens, AIO lighting and cooling that share a screen's connection, and the
    /// lighting built into a screen: candela-lcd finds and opens them from its own
    /// tables, over HID (`hid`) and raw USB (`usb`; WinUSB on Windows).
    Lcd { hid: bool, usb: bool },
    /// RAM and graphics cards on the chipset's SMBus or a graphics card's I²C bus,
    /// and NVIDIA cards' lighting zones through NVIDIA's driver: candela-smbus finds
    /// and opens them.
    Smbus,
    /// The motherboard's fan headers, through its Super I/O chip: candela-sensors
    /// finds and opens them (PawnIO's LpcIO module on Windows, the kernel's hwmon
    /// drivers on Linux).
    SuperIo,
    /// Devices on a USB serial port of their own (USB CDC), found by their exact USB
    /// ids and opened with this function ([`crate::serial_port::detect`]).
    SerialPort(OpenSerial),
    /// Screens on USB serial ports, which candela-lcd finds by their USB ids and
    /// serial numbers and opens itself.
    Serial,
    /// Screens that are a USB disk to the system, which candela-lcd finds by their
    /// exact USB ids and sends SCSI commands through the system's own disk driver
    /// (Linux: the disk's sg node; Windows: SCSI pass-through).
    Disk,
    /// A part of the computer that its firmware lights, with no USB ids: the keyboard
    /// of an HP OMEN laptop, through a BIOS method (WMI on Windows; on Linux the files
    /// of a kernel module). Its driver looks for it itself ([`hp_omen_laptop::detect`]),
    /// in a user's scan, and no device rule can name it.
    Firmware,
    /// USB headsets no other driver knows, through the system's own sound driver
    /// (Windows' Core Audio, Linux's ALSA): candela-audio lists them and their
    /// standard controls, and the service opens them. No USB ids of their own: any
    /// headset whose terminals say it is one.
    Sound,
}

impl Open {
    /// Its devices are reached over HID.
    pub fn hid(self) -> bool {
        matches!(self, Open::Hid(_) | Open::Lcd { hid: true, .. })
    }

    /// Its devices are reached over raw USB.
    pub fn usb(self) -> bool {
        matches!(self, Open::Usb | Open::Lcd { usb: true, .. })
    }
}

impl std::fmt::Debug for Open {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Open::Hid(_) => f.write_str("Hid"),
            Open::Usb => f.write_str("Usb"),
            Open::Lcd { hid, usb } => f
                .debug_struct("Lcd")
                .field("hid", hid)
                .field("usb", usb)
                .finish(),
            Open::Smbus => f.write_str("Smbus"),
            Open::SuperIo => f.write_str("SuperIo"),
            Open::SerialPort(_) => f.write_str("SerialPort"),
            Open::Serial => f.write_str("Serial"),
            Open::Disk => f.write_str("Disk"),
            Open::Firmware => f.write_str("Firmware"),
            Open::Sound => f.write_str("Sound"),
        }
    }
}

/// What a driver controls on its devices.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    Lighting,
    /// Fan speeds.
    Fans,
    /// A pump's speed.
    Pump,
    /// Temperature readings (probes, coolant).
    Temperatures,
    /// A screen's picture.
    Screen,
    /// Electrical readings: voltages, currents and power (a power supply's). A
    /// device with these and no fans is still read once a second.
    Power,
    /// A device's own settings, such as a headset's sidetone and auto-off.
    Settings,
    /// The speeds of fans and pumps that Candela only reads, never sets, or a
    /// headset's battery alone. A device with these is read once a second, too.
    Readings,
}

/// One USB device of a device that is several: the L-Wireless SYNC controller is a
/// transmitter and a receiver dongle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UsbPart {
    pub vid: u16,
    pub pid: u16,
    /// What it is, in words: `"receiver dongle"`.
    pub what: &'static str,
}

impl UsbPart {
    const fn new((vid, pid): (u16, u16), what: &'static str) -> Self {
        Self { vid, pid, what }
    }
}

/// A driver, as everything that lists drivers knows it.
#[derive(Clone, Copy, Debug)]
pub struct Descriptor {
    /// Its name in code and settings: [`SupportedDevice::driver`], and the start of
    /// its devices' ids (`corsair_lighting_node:1b1c:0c1a:…`).
    pub id: &'static str,
    /// What the Modules page calls it.
    pub name: &'static str,
    pub vendor: &'static str,
    /// The module that installs it: its own (`id`) for nearly every driver, so a
    /// module can hold several drivers without the settings changing (the Universal
    /// Screen's lighting comes with the module of its screen).
    pub module: &'static str,
    /// The devices it supports, as detection matches them: USB ids, interface
    /// number, usage page and collection, and whether each was tested on real
    /// hardware. Empty for a driver whose crate lists its own ([`Open::Lcd`],
    /// [`Open::Smbus`], [`Open::SuperIo`]).
    pub devices: &'static [SupportedDevice],
    /// For a device that is several USB devices: each of them, by its ids. They are
    /// opened together; the hardware list shows `devices` only.
    pub parts: &'static [UsbPart],
    /// Not tested on real hardware: opened only with experimental drivers on. Each
    /// of `devices` says so too.
    pub experimental: bool,
    /// What Candela controls on its devices.
    pub controls: &'static [Control],
    pub open: Open,
}

impl Descriptor {
    /// Whether it controls `c`.
    pub fn has(&self, c: Control) -> bool {
        self.controls.contains(&c)
    }
}

/// What an `open` without notes of its own gave, as [`OpenHid`] returns it.
fn alone(device: Result<Box<dyn Device>, String>) -> Opened {
    (device, Vec::new())
}

/// The L-Wireless SYNC controller's dongles, both hardware versions of each.
const WIRELESS_PARTS: &[UsbPart] = &[
    UsbPart::new(lianli_wireless::TX_IDS[0], "transmitter dongle"),
    UsbPart::new(lianli_wireless::TX_IDS[1], "transmitter dongle"),
    UsbPart::new(lianli_wireless::RX_IDS[0], "receiver dongle"),
    UsbPart::new(lianli_wireless::RX_IDS[1], "receiver dongle"),
];

/// Every driver, in the order the Modules page lists their modules.
pub static DRIVERS: &[Descriptor] = &[
    Descriptor {
        id: corsair_lighting_node::DRIVER,
        name: "Corsair Lighting Node",
        vendor: "Corsair",
        module: corsair_lighting_node::DRIVER,
        devices: corsair_lighting_node::SUPPORTED,
        parts: &[],
        experimental: true,
        controls: &[Lighting, Fans, Temperatures],
        open: Open::Hid(|api, info, entry| alone(corsair_lighting_node::open(api, info, entry))),
    },
    Descriptor {
        id: corsair_commander_core::DRIVER,
        name: "Corsair Commander Core",
        vendor: "Corsair",
        module: corsair_commander_core::DRIVER,
        devices: corsair_commander_core::SUPPORTED,
        parts: &[],
        experimental: true,
        controls: &[Lighting, Fans, Pump, Temperatures],
        open: Open::Hid(corsair_commander_core::open),
    },
    Descriptor {
        id: corsair_icue_link::DRIVER,
        name: "Corsair iCUE LINK",
        vendor: "Corsair",
        module: corsair_icue_link::DRIVER,
        devices: corsair_icue_link::SUPPORTED,
        parts: &[],
        experimental: true,
        controls: &[Lighting, Fans, Pump, Temperatures],
        open: Open::Hid(corsair_icue_link::open),
    },
    Descriptor {
        id: corsair_hydro::DRIVER,
        name: "Corsair Hydro Platinum, PRO XT and ELITE",
        vendor: "Corsair",
        module: corsair_hydro::DRIVER,
        devices: corsair_hydro::SUPPORTED,
        parts: &[],
        experimental: true,
        controls: &[Lighting, Fans, Pump, Temperatures],
        open: Open::Hid(corsair_hydro::open),
    },
    Descriptor {
        id: asetek::DRIVER,
        name: "Corsair Hydro GT, GTX, v2 and PRO (Asetek)",
        vendor: "Corsair",
        module: asetek::DRIVER,
        devices: asetek::SUPPORTED,
        parts: &[],
        experimental: true,
        controls: &[Lighting, Fans, Pump, Temperatures],
        open: Open::Usb,
    },
    Descriptor {
        id: arctic_fan_controller::DRIVER,
        name: "ARCTIC Fan Controller",
        vendor: "ARCTIC",
        module: arctic_fan_controller::DRIVER,
        devices: arctic_fan_controller::SUPPORTED,
        parts: &[],
        experimental: true,
        controls: &[Fans, Pump],
        open: Open::Hid(arctic_fan_controller::open),
    },
    Descriptor {
        id: razer_fan_controller::DRIVER,
        name: "Razer PWM PC Fan Controller",
        vendor: "Razer",
        module: razer_fan_controller::DRIVER,
        devices: razer_fan_controller::SUPPORTED,
        parts: &[],
        experimental: true,
        controls: &[Fans],
        open: Open::Hid(razer_fan_controller::open),
    },
    Descriptor {
        id: msi_coreliquid::DRIVER,
        name: "MSI Coreliquid coolers",
        vendor: "MSI",
        module: msi_coreliquid::DRIVER,
        devices: msi_coreliquid::SUPPORTED,
        parts: &[],
        experimental: true,
        controls: &[Fans, Pump, Temperatures],
        open: Open::Hid(msi_coreliquid::open),
    },
    Descriptor {
        id: asus_ryujin::DRIVER,
        name: "ASUS ROG Ryujin II and III (cooling)",
        vendor: "ASUS",
        module: asus_ryujin::DRIVER,
        devices: asus_ryujin::SUPPORTED,
        parts: &[],
        experimental: true,
        controls: &[Fans, Pump, Temperatures],
        open: Open::Hid(asus_ryujin::open),
    },
    Descriptor {
        id: corsair_psu::DRIVER,
        name: "Corsair HXi and RMi power supplies",
        vendor: "Corsair",
        module: corsair_psu::DRIVER,
        devices: corsair_psu::SUPPORTED,
        parts: &[],
        experimental: true,
        controls: &[Power, Temperatures],
        open: Open::Hid(corsair_psu::open),
    },
    Descriptor {
        id: corsair_axi::DRIVER,
        name: "Corsair AXi power supplies (readings)",
        vendor: "Corsair",
        module: corsair_axi::DRIVER,
        devices: corsair_axi::SUPPORTED,
        parts: &[],
        experimental: true,
        controls: &[Temperatures, Power, Readings],
        open: Open::Usb,
    },
    Descriptor {
        id: corsair_peripherals::DRIVER,
        name: "Corsair keyboards, mice and headsets",
        vendor: "Corsair",
        module: corsair_peripherals::DRIVER,
        devices: corsair_peripherals::SUPPORTED,
        parts: &[],
        experimental: true,
        controls: &[Lighting, Settings],
        open: Open::Hid(corsair_peripherals::open),
    },
    Descriptor {
        id: "corsair_xc7",
        name: "Corsair XC7 ELITE LCD lighting",
        vendor: "Corsair",
        module: "corsair_xc7",
        devices: &[],
        parts: &[],
        experimental: true,
        // Its LEDs and liquid temperature, through the block's screen connection.
        controls: &[Lighting, Temperatures],
        open: Open::Lcd {
            hid: true,
            usb: false,
        },
    },
    Descriptor {
        id: lianli_uni_hub_slinf::DRIVER,
        name: "Lian Li UNI HUB (SL-INF)",
        vendor: "Lian Li",
        module: lianli_uni_hub_slinf::DRIVER,
        devices: lianli_uni_hub_slinf::SUPPORTED,
        parts: &[],
        experimental: true,
        controls: &[Lighting, Fans],
        open: Open::Hid(|api, info, entry| alone(lianli_uni_hub_slinf::open(api, info, entry))),
    },
    Descriptor {
        id: lianli_uni_hub::DRIVER,
        name: "Lian Li UNI HUB (SL, AL, SL V2, AL V2)",
        vendor: "Lian Li",
        module: lianli_uni_hub::DRIVER,
        devices: lianli_uni_hub::SUPPORTED,
        parts: &[],
        experimental: true,
        controls: &[Lighting, Fans],
        open: Open::Hid(|api, info, entry| alone(lianli_uni_hub::open(api, info, entry))),
    },
    Descriptor {
        id: lianli_tl_fan::DRIVER,
        name: "Lian Li UNI FAN TL controller",
        vendor: "Lian Li",
        module: lianli_tl_fan::DRIVER,
        devices: lianli_tl_fan::SUPPORTED,
        parts: &[],
        experimental: true,
        controls: &[Lighting, Fans],
        open: Open::Hid(|api, info, entry| alone(lianli_tl_fan::open(api, info, entry))),
    },
    Descriptor {
        id: lianli_galahad2_trinity::DRIVER,
        name: "Lian Li Galahad II Trinity",
        vendor: "Lian Li",
        module: lianli_galahad2_trinity::DRIVER,
        devices: lianli_galahad2_trinity::SUPPORTED,
        parts: &[],
        experimental: true,
        controls: &[Lighting, Pump, Fans],
        open: Open::Hid(|api, info, entry| alone(lianli_galahad2_trinity::open(api, info, entry))),
    },
    Descriptor {
        id: lianli_strimer_plus::DRIVER,
        name: "Lian Li Strimer Plus",
        vendor: "Lian Li",
        module: lianli_strimer_plus::DRIVER,
        devices: lianli_strimer_plus::SUPPORTED,
        parts: &[],
        experimental: true,
        controls: &[Lighting],
        open: Open::Hid(|api, info, entry| alone(lianli_strimer_plus::open(api, info, entry))),
    },
    Descriptor {
        id: lianli_edge_hub::DRIVER,
        name: "Lian Li Edge Hub Advanced",
        vendor: "Lian Li",
        module: lianli_edge_hub::DRIVER,
        devices: lianli_edge_hub::SUPPORTED,
        parts: &[],
        experimental: true,
        controls: &[Temperatures],
        open: Open::Hid(|api, info, entry| alone(lianli_edge_hub::open(api, info, entry))),
    },
    Descriptor {
        id: lianli_wireless::DRIVER,
        name: "Lian Li L-Wireless",
        vendor: "Lian Li",
        module: lianli_wireless::DRIVER,
        devices: lianli_wireless::SUPPORTED,
        parts: WIRELESS_PARTS,
        experimental: true,
        controls: &[Lighting, Fans, Pump, Temperatures],
        open: Open::Usb,
    },
    Descriptor {
        id: lianli_flex_usb::DRIVER,
        name: "Lian Li FLEX fans over USB",
        vendor: "Lian Li",
        module: lianli_flex_usb::DRIVER,
        devices: lianli_flex_usb::SUPPORTED,
        parts: &[],
        experimental: true,
        controls: &[Lighting, Fans],
        open: Open::Usb,
    },
    Descriptor {
        id: elgato_wave::DRIVER,
        name: "Elgato Wave",
        vendor: "Elgato",
        module: elgato_wave::DRIVER,
        devices: elgato_wave::SUPPORTED,
        parts: &[],
        experimental: true,
        controls: &[Lighting, Settings],
        open: Open::Usb,
    },
    Descriptor {
        id: usb_audio::DRIVER,
        name: "USB headsets",
        vendor: "Any maker",
        module: usb_audio::DRIVER,
        devices: &[],
        parts: &[],
        experimental: true,
        controls: &[Settings],
        open: Open::Sound,
    },
    Descriptor {
        id: "lianli_aio",
        name: "Lian Li AIO lighting",
        vendor: "Lian Li",
        module: "lianli_aio",
        devices: &[],
        parts: &[],
        experimental: true,
        controls: &[Lighting, Pump, Fans, Temperatures],
        // HID for the Galahad II LCD and Vision, raw USB for the HydroShift II LCD.
        open: Open::Lcd {
            hid: true,
            usb: true,
        },
    },
    Descriptor {
        id: nzxt::DRIVER,
        name: "NZXT Kraken, Smart Device, Grid+, HUE 2 and Control Hub",
        vendor: "NZXT",
        module: nzxt::DRIVER,
        devices: nzxt::SUPPORTED,
        parts: &[],
        experimental: true,
        controls: &[Lighting, Fans, Pump, Temperatures],
        open: Open::Hid(nzxt::open),
    },
    Descriptor {
        id: hyte_nexus::DRIVER,
        name: "HYTE Nexus Portal and THICC coolers",
        vendor: "HYTE",
        module: hyte_nexus::DRIVER,
        devices: hyte_nexus::SUPPORTED,
        parts: &[],
        experimental: true,
        controls: &[Lighting, Fans, Pump, Temperatures],
        open: Open::SerialPort(hyte_nexus::open),
    },
    Descriptor {
        id: thermaltake::DRIVER,
        name: "Thermaltake Riing controllers and iRGB Plus power supply",
        vendor: "Thermaltake",
        module: thermaltake::DRIVER,
        devices: thermaltake::SUPPORTED,
        parts: &[],
        experimental: true,
        controls: &[Lighting, Fans, Pump, Temperatures, Power],
        open: Open::Hid(thermaltake::open),
    },
    Descriptor {
        id: phanteks_nexlinq::DRIVER,
        name: "Phanteks NexLinq hubs (fan readings)",
        vendor: "Phanteks",
        module: phanteks_nexlinq::DRIVER,
        devices: phanteks_nexlinq::SUPPORTED,
        parts: &[],
        experimental: true,
        controls: &[Readings],
        open: Open::Hid(phanteks_nexlinq::open),
    },
    Descriptor {
        id: fractal_adjust::DRIVER,
        name: "Fractal Design Adjust Pro Hub and Radius (fan readings)",
        vendor: "Fractal Design",
        module: fractal_adjust::DRIVER,
        devices: fractal_adjust::SUPPORTED,
        parts: &[],
        experimental: true,
        controls: &[Readings],
        open: Open::Hid(fractal_adjust::open),
    },
    Descriptor {
        id: bequiet_io::DRIVER,
        name: "be quiet! IO Controller, Dark Power Pro 14 IO and Dark Perk",
        vendor: "be quiet!",
        module: bequiet_io::DRIVER,
        devices: bequiet_io::SUPPORTED,
        parts: &[],
        experimental: true,
        controls: &[Temperatures, Power, Readings],
        open: Open::Hid(bequiet_io::open),
    },
    Descriptor {
        id: aquacomputer::DRIVER,
        name: "Aqua Computer devices (readings)",
        vendor: "Aqua Computer",
        module: aquacomputer::DRIVER,
        devices: aquacomputer::SUPPORTED,
        parts: &[],
        experimental: true,
        controls: &[Temperatures, Power, Readings],
        open: Open::Hid(aquacomputer::open),
    },
    Descriptor {
        id: msi_psu::DRIVER,
        name: "MSI MEG Ai and MPG Ai TS power supplies (readings)",
        vendor: "MSI",
        module: msi_psu::DRIVER,
        devices: msi_psu::SUPPORTED,
        parts: &[],
        experimental: true,
        controls: &[Temperatures, Power, Readings],
        open: Open::Hid(msi_psu::open),
    },
    Descriptor {
        id: nzxt_e_psu::DRIVER,
        name: "NZXT E-series power supplies (readings)",
        vendor: "NZXT",
        module: nzxt_e_psu::DRIVER,
        devices: nzxt_e_psu::SUPPORTED,
        parts: &[],
        experimental: true,
        controls: &[Temperatures, Power, Readings],
        open: Open::Hid(nzxt_e_psu::open),
    },
    Descriptor {
        id: gigabyte_waterforce::DRIVER,
        name: "Gigabyte AORUS WATERFORCE X (readings)",
        vendor: "Gigabyte",
        module: gigabyte_waterforce::DRIVER,
        devices: gigabyte_waterforce::SUPPORTED,
        parts: &[],
        experimental: true,
        controls: &[Temperatures, Readings],
        open: Open::Hid(gigabyte_waterforce::open),
    },
    Descriptor {
        id: cooler_master::DRIVER,
        name: "Cooler Master ARGB controllers, MM712, keyboards and MP750",
        vendor: "Cooler Master",
        module: cooler_master::DRIVER,
        devices: cooler_master::SUPPORTED,
        parts: &[],
        experimental: true,
        controls: &[Lighting],
        open: Open::Hid(cooler_master::open),
    },
    Descriptor {
        id: amd_wraith_prism::DRIVER,
        name: "AMD Wraith Prism",
        vendor: "AMD",
        module: amd_wraith_prism::DRIVER,
        devices: amd_wraith_prism::SUPPORTED,
        parts: &[],
        experimental: true,
        controls: &[Lighting],
        open: Open::Hid(|api, info, _| alone(amd_wraith_prism::open(api, info))),
    },
    Descriptor {
        id: asus_aura_usb::DRIVER,
        name: "ASUS Aura (USB)",
        vendor: "ASUS",
        module: asus_aura_usb::DRIVER,
        devices: asus_aura_usb::SUPPORTED,
        parts: &[],
        experimental: true,
        controls: &[Lighting],
        open: Open::Hid(|api, info, entry| alone(asus_aura_usb::open(api, info, entry))),
    },
    Descriptor {
        id: msi_mystic_light::DRIVER,
        name: "MSI Mystic Light (USB)",
        vendor: "MSI",
        module: msi_mystic_light::DRIVER,
        devices: msi_mystic_light::SUPPORTED,
        parts: &[],
        experimental: true,
        controls: &[Lighting],
        open: Open::Hid(msi_mystic_light::open),
    },
    Descriptor {
        id: gigabyte_rgb_fusion2::DRIVER,
        name: "Gigabyte RGB Fusion 2.0 (USB)",
        vendor: "Gigabyte",
        module: gigabyte_rgb_fusion2::DRIVER,
        devices: gigabyte_rgb_fusion2::SUPPORTED,
        parts: &[],
        experimental: true,
        controls: &[Lighting],
        open: Open::Hid(gigabyte_rgb_fusion2::open),
    },
    Descriptor {
        id: asrock_polychrome_usb::DRIVER,
        name: "ASRock Polychrome (USB)",
        vendor: "ASRock",
        module: asrock_polychrome_usb::DRIVER,
        devices: asrock_polychrome_usb::SUPPORTED,
        parts: &[],
        experimental: true,
        controls: &[Lighting],
        open: Open::Hid(asrock_polychrome_usb::open),
    },
    Descriptor {
        id: asus_rog_keyboard::DRIVER,
        name: "ASUS ROG and TUF keyboards",
        vendor: "ASUS",
        module: asus_rog_keyboard::DRIVER,
        devices: asus_rog_keyboard::SUPPORTED,
        parts: &[],
        experimental: true,
        controls: &[Lighting],
        open: Open::Hid(|api, info, entry| alone(asus_rog_keyboard::open(api, info, entry))),
    },
    Descriptor {
        id: asus_rog_mouse::DRIVER,
        name: "ASUS ROG and TUF mice",
        vendor: "ASUS",
        module: asus_rog_mouse::DRIVER,
        devices: asus_rog_mouse::SUPPORTED,
        parts: &[],
        experimental: true,
        controls: &[Lighting],
        open: Open::Hid(|api, info, entry| alone(asus_rog_mouse::open(api, info, entry))),
    },
    Descriptor {
        id: asus_rog_monitor::DRIVER,
        name: "ASUS ROG monitors",
        vendor: "ASUS",
        module: asus_rog_monitor::DRIVER,
        devices: asus_rog_monitor::SUPPORTED,
        parts: &[],
        experimental: true,
        controls: &[Lighting],
        open: Open::Hid(|api, info, entry| alone(asus_rog_monitor::open(api, info, entry))),
    },
    // The newer monitors and the light bar: another protocol, the same module.
    Descriptor {
        id: asus_rog_monitor::aura::DRIVER,
        name: "ASUS ROG monitors (Aura USB)",
        vendor: "ASUS",
        module: asus_rog_monitor::DRIVER,
        devices: asus_rog_monitor::aura::SUPPORTED,
        parts: &[],
        experimental: true,
        controls: &[Lighting],
        open: Open::Hid(|api, info, entry| alone(asus_rog_monitor::aura::open(api, info, entry))),
    },
    Descriptor {
        id: keychron_qmk::DRIVER,
        name: "Keychron (QMK and VIA)",
        vendor: "Keychron",
        module: keychron_qmk::DRIVER,
        devices: keychron_qmk::SUPPORTED,
        parts: &[],
        experimental: true,
        controls: &[Lighting],
        open: Open::Hid(|api, info, entry| alone(keychron_qmk::open(api, info, entry))),
    },
    Descriptor {
        id: razer::DRIVER,
        name: "Razer peripherals",
        vendor: "Razer",
        module: razer::DRIVER,
        devices: razer::SUPPORTED,
        parts: &[],
        experimental: true,
        controls: &[Lighting],
        open: Open::Hid(razer::open),
    },
    Descriptor {
        id: logitech_hidpp::DRIVER,
        name: "Logitech G (HID++)",
        vendor: "Logitech",
        module: logitech_hidpp::DRIVER,
        devices: logitech_hidpp::SUPPORTED,
        parts: &[],
        experimental: true,
        controls: &[Lighting],
        open: Open::Hid(logitech_hidpp::open),
    },
    Descriptor {
        id: logitech_centurion::DRIVER,
        name: "Logitech G headsets (Centurion)",
        vendor: "Logitech",
        module: logitech_centurion::DRIVER,
        devices: logitech_centurion::SUPPORTED,
        parts: &[],
        experimental: true,
        controls: &[Lighting, Settings],
        open: Open::Hid(logitech_centurion::open),
    },
    Descriptor {
        id: steelseries::DRIVER,
        name: "SteelSeries",
        vendor: "SteelSeries",
        module: steelseries::DRIVER,
        devices: steelseries::SUPPORTED,
        parts: &[],
        experimental: true,
        controls: &[Lighting, Settings],
        open: Open::Hid(steelseries::open),
    },
    Descriptor {
        id: hyperx::DRIVER,
        name: "HyperX keyboards, mice, mousepads, microphones and the Cloud Flight 2",
        vendor: "HyperX",
        module: hyperx::DRIVER,
        devices: hyperx::SUPPORTED,
        parts: &[],
        experimental: true,
        controls: &[Lighting],
        open: Open::Hid(hyperx::open),
    },
    Descriptor {
        id: hyperx_headset::DRIVER,
        name: "HyperX Cloud wireless headsets",
        vendor: "HyperX",
        module: hyperx_headset::DRIVER,
        devices: hyperx_headset::SUPPORTED,
        parts: &[],
        experimental: true,
        controls: &[Settings],
        open: Open::Hid(hyperx_headset::open),
    },
    Descriptor {
        id: hyperx_cloud::DRIVER,
        name: "HyperX Cloud Alpha 2, Alpha S, Cloud III and Core headsets",
        vendor: "HyperX",
        module: hyperx_cloud::DRIVER,
        devices: hyperx_cloud::SUPPORTED,
        parts: &[],
        experimental: true,
        controls: &[Lighting, Settings],
        open: Open::Hid(hyperx_cloud::open),
    },
    Descriptor {
        id: jabra_link::DRIVER,
        name: "Jabra Link 380 and 390 (headset battery)",
        vendor: "Jabra",
        module: jabra_link::DRIVER,
        devices: jabra_link::SUPPORTED,
        parts: &[],
        experimental: true,
        controls: &[Readings],
        open: Open::Hid(jabra_link::open),
    },
    Descriptor {
        id: poly_dongle::DRIVER,
        name: "Poly BT700 and Plantronics BT600 (headset battery)",
        vendor: "Poly",
        module: poly_dongle::DRIVER,
        devices: poly_dongle::SUPPORTED,
        parts: &[],
        experimental: true,
        controls: &[Readings],
        open: Open::Hid(poly_dongle::open),
    },
    Descriptor {
        id: msi_laptop_keyboard::DRIVER,
        name: "MSI laptop keyboards (SteelSeries per-key)",
        vendor: "MSI",
        module: msi_laptop_keyboard::DRIVER,
        devices: msi_laptop_keyboard::SUPPORTED,
        parts: &[],
        experimental: true,
        controls: &[Lighting],
        open: Open::Hid(msi_laptop_keyboard::open),
    },
    Descriptor {
        id: alienfx::DRIVER,
        name: "Alienware and Dell G lighting (AlienFX)",
        vendor: "Alienware / Dell",
        module: alienfx::DRIVER,
        devices: alienfx::SUPPORTED,
        parts: &[],
        experimental: true,
        controls: &[Lighting],
        open: Open::Hid(alienfx::open),
    },
    Descriptor {
        id: lenovo_legion::DRIVER,
        name: "Lenovo Legion, LOQ and IdeaPad Gaming keyboards",
        vendor: "Lenovo",
        module: lenovo_legion::DRIVER,
        devices: lenovo_legion::SUPPORTED,
        parts: &[],
        experimental: true,
        controls: &[Lighting],
        open: Open::Hid(lenovo_legion::open),
    },
    Descriptor {
        id: asus_laptop_keyboard::DRIVER,
        name: "ASUS ROG and TUF laptop keyboards",
        vendor: "ASUS",
        module: asus_laptop_keyboard::DRIVER,
        devices: asus_laptop_keyboard::SUPPORTED,
        parts: &[],
        experimental: true,
        controls: &[Lighting],
        open: Open::Hid(asus_laptop_keyboard::open),
    },
    Descriptor {
        id: acer_nitro::DRIVER,
        name: "Acer Nitro and Predator keyboards (ENE KB5130)",
        vendor: "Acer",
        module: acer_nitro::DRIVER,
        devices: acer_nitro::SUPPORTED,
        parts: &[],
        experimental: true,
        controls: &[Lighting],
        open: Open::Hid(acer_nitro::open),
    },
    Descriptor {
        id: hp_omen_30l::DRIVER,
        name: "HP Omen 30L lighting",
        vendor: "HP",
        module: hp_omen_30l::DRIVER,
        devices: hp_omen_30l::SUPPORTED,
        parts: &[],
        experimental: true,
        controls: &[Lighting],
        open: Open::Hid(hp_omen_30l::open),
    },
    Descriptor {
        id: hp_omen_laptop::DRIVER,
        name: "HP OMEN laptop keyboards",
        vendor: "HP",
        module: hp_omen_laptop::DRIVER,
        devices: &[],
        parts: &[],
        experimental: true,
        controls: &[Lighting],
        open: Open::Firmware,
    },
    Descriptor {
        id: ite_laptop::DRIVER,
        name: "Clevo and Tuxedo laptop keyboards (ITE)",
        vendor: "Clevo / Tuxedo",
        module: ite_laptop::DRIVER,
        devices: ite_laptop::SUPPORTED,
        parts: &[],
        experimental: true,
        controls: &[Lighting],
        open: Open::Hid(ite_laptop::open),
    },
    Descriptor {
        id: aorus_laptop::DRIVER,
        name: "Gigabyte AORUS laptop keyboards",
        vendor: "Gigabyte",
        module: aorus_laptop::DRIVER,
        devices: aorus_laptop::SUPPORTED,
        parts: &[],
        experimental: true,
        controls: &[Lighting],
        open: Open::Hid(aorus_laptop::open),
    },
    Descriptor {
        id: wooting::DRIVER,
        name: "Wooting keyboards",
        vendor: "Wooting",
        module: wooting::DRIVER,
        devices: wooting::SUPPORTED,
        parts: &[],
        experimental: true,
        controls: &[Lighting],
        open: Open::Hid(wooting::open),
    },
    Descriptor {
        id: sony_playstation::DRIVER,
        name: "Sony DualShock 4 and DualSense",
        vendor: "Sony",
        module: sony_playstation::DRIVER,
        devices: sony_playstation::SUPPORTED,
        parts: &[],
        experimental: true,
        controls: &[Lighting],
        open: Open::Hid(sony_playstation::open),
    },
    Descriptor {
        id: astro::DRIVER,
        name: "ASTRO A50 (Gen 4)",
        vendor: "ASTRO Gaming",
        module: astro::DRIVER,
        devices: astro::SUPPORTED,
        parts: &[],
        experimental: true,
        controls: &[Settings],
        open: Open::Hid(astro::open),
    },
    Descriptor {
        id: astro_gen5::DRIVER,
        name: "ASTRO A50 (5th generation) and A50 X",
        vendor: "Logitech",
        module: astro_gen5::DRIVER,
        devices: astro_gen5::SUPPORTED,
        parts: &[],
        experimental: true,
        controls: &[Settings],
        open: Open::Hid(astro_gen5::open),
    },
    Descriptor {
        id: roccat::DRIVER,
        name: "ROCCAT and Turtle Beach keyboards and mice",
        vendor: "ROCCAT",
        module: roccat::DRIVER,
        devices: roccat::SUPPORTED,
        parts: &[],
        experimental: true,
        controls: &[Lighting],
        open: Open::Hid(roccat::open),
    },
    Descriptor {
        id: turtle_beach_kp7::DRIVER,
        name: "Turtle Beach KP7 keypad",
        vendor: "Turtle Beach",
        module: turtle_beach_kp7::DRIVER,
        devices: turtle_beach_kp7::SUPPORTED,
        parts: &[],
        experimental: true,
        controls: &[Lighting],
        open: Open::Hid(turtle_beach_kp7::open),
    },
    Descriptor {
        id: ducky::DRIVER,
        name: "Ducky keyboards",
        vendor: "Ducky",
        module: ducky::DRIVER,
        devices: ducky::SUPPORTED,
        parts: &[],
        experimental: true,
        controls: &[Lighting],
        open: Open::Hid(ducky::open),
    },
    Descriptor {
        id: das_keyboard::DRIVER,
        name: "Das Keyboard 4Q, 5Q and 5QS",
        vendor: "Das Keyboard",
        module: das_keyboard::DRIVER,
        devices: das_keyboard::SUPPORTED,
        parts: &[],
        experimental: true,
        controls: &[Lighting],
        open: Open::Hid(das_keyboard::open),
    },
    Descriptor {
        id: gigabyte_aorus_mouse::DRIVER,
        name: "Gigabyte AORUS M2 mouse",
        vendor: "Gigabyte",
        module: gigabyte_aorus_mouse::DRIVER,
        devices: gigabyte_aorus_mouse::SUPPORTED,
        parts: &[],
        experimental: true,
        controls: &[Lighting],
        open: Open::Hid(gigabyte_aorus_mouse::open),
    },
    Descriptor {
        id: virpil_vpc::DRIVER,
        name: "VIRPIL joysticks, throttles and panels",
        vendor: "VIRPIL Controls",
        module: virpil_vpc::DRIVER,
        devices: virpil_vpc::SUPPORTED,
        parts: &[],
        experimental: true,
        controls: &[Lighting],
        open: Open::Hid(|api, info, entry| alone(virpil_vpc::open(api, info, entry))),
    },
    Descriptor {
        id: moza_wheel::DRIVER,
        name: "MOZA racing wheels",
        vendor: "MOZA",
        module: moza_wheel::DRIVER,
        devices: moza_wheel::SUPPORTED,
        parts: &[],
        experimental: true,
        controls: &[Lighting],
        open: Open::SerialPort(moza_wheel::open),
    },
    Descriptor {
        id: logitech_wheel::DRIVER,
        name: "Logitech racing wheels",
        vendor: "Logitech",
        module: logitech_wheel::DRIVER,
        devices: logitech_wheel::SUPPORTED,
        parts: &[],
        experimental: true,
        controls: &[Lighting],
        open: Open::Hid(|api, info, entry| alone(logitech_wheel::open(api, info, entry))),
    },
    Descriptor {
        id: logitech_x56::DRIVER,
        name: "Logitech X56 stick and throttle",
        vendor: "Logitech / Saitek",
        module: logitech_x56::DRIVER,
        devices: logitech_x56::SUPPORTED,
        parts: &[],
        experimental: true,
        controls: &[Lighting],
        open: Open::Hid(|api, info, entry| alone(logitech_x56::open(api, info, entry))),
    },
    Descriptor {
        id: creative_g6::DRIVER,
        name: "Creative Sound BlasterX G6",
        vendor: "Creative",
        module: creative_g6::DRIVER,
        devices: creative_g6::SUPPORTED,
        parts: &[],
        experimental: true,
        controls: &[Lighting],
        open: Open::Hid(|api, info, entry| alone(creative_g6::open(api, info, entry))),
    },
    Descriptor {
        id: lg_monitor::DRIVER,
        name: "LG UltraGear monitors' lighting",
        vendor: "LG",
        module: lg_monitor::DRIVER,
        devices: lg_monitor::SUPPORTED,
        parts: &[],
        experimental: true,
        controls: &[Lighting],
        open: Open::Hid(|api, info, entry| alone(lg_monitor::open(api, info, entry))),
    },
    Descriptor {
        id: msi_monitor::DRIVER,
        name: "MSI monitors' lighting",
        vendor: "MSI",
        module: msi_monitor::DRIVER,
        devices: msi_monitor::SUPPORTED,
        parts: &[],
        experimental: true,
        controls: &[Lighting],
        open: Open::Hid(|api, info, entry| alone(msi_monitor::open(api, info, entry))),
    },
    Descriptor {
        id: cooler_master_monitor::DRIVER,
        name: "Cooler Master monitors' lighting",
        vendor: "Cooler Master",
        module: cooler_master_monitor::DRIVER,
        devices: cooler_master_monitor::SUPPORTED,
        parts: &[],
        experimental: true,
        controls: &[Lighting],
        open: Open::Hid(|api, info, entry| alone(cooler_master_monitor::open(api, info, entry))),
    },
    // Any maker's devices, by the standard they speak: only what no other driver
    // claims (`crate::claimed`).
    Descriptor {
        id: hid_lamparray::DRIVER,
        name: "HID LampArray (Dynamic Lighting)",
        vendor: "Any maker",
        module: hid_lamparray::DRIVER,
        devices: hid_lamparray::SUPPORTED,
        parts: &[],
        experimental: true,
        controls: &[Lighting],
        open: Open::Hid(|api, info, entry| alone(hid_lamparray::open(api, info, entry))),
    },
    Descriptor {
        id: via::DRIVER,
        name: "VIA and Vial keyboards",
        vendor: "Any maker",
        module: via::DRIVER,
        devices: via::SUPPORTED,
        parts: &[],
        experimental: true,
        controls: &[Lighting],
        open: Open::Hid(|api, info, entry| alone(via::open(api, info, entry))),
    },
    Descriptor {
        id: "asus_ene_gpu",
        name: "ASUS graphics cards (ENE)",
        vendor: "ASUS",
        module: "asus_ene_gpu",
        devices: &[],
        parts: &[],
        experimental: true,
        controls: &[Lighting],
        open: Open::Smbus,
    },
    Descriptor {
        id: "asus_aura_gpu",
        name: "ASUS graphics cards (older)",
        vendor: "ASUS",
        module: "asus_aura_gpu",
        devices: &[],
        parts: &[],
        experimental: true,
        controls: &[Lighting],
        open: Open::Smbus,
    },
    Descriptor {
        id: "gigabyte_gpu",
        name: "Gigabyte graphics cards",
        vendor: "Gigabyte",
        module: "gigabyte_gpu",
        devices: &[],
        parts: &[],
        experimental: true,
        controls: &[Lighting],
        open: Open::Smbus,
    },
    Descriptor {
        id: "evga_gpu",
        name: "EVGA graphics cards",
        vendor: "EVGA",
        module: "evga_gpu",
        devices: &[],
        parts: &[],
        experimental: true,
        controls: &[Lighting],
        open: Open::Smbus,
    },
    Descriptor {
        id: "galax_gpu",
        name: "Galax and KFA2 graphics cards",
        vendor: "Galax, KFA2",
        module: "galax_gpu",
        devices: &[],
        parts: &[],
        experimental: true,
        controls: &[Lighting],
        open: Open::Smbus,
    },
    Descriptor {
        id: "palit_gpu",
        name: "Palit, Gainward and PNY graphics cards",
        vendor: "Palit, Gainward, PNY",
        module: "palit_gpu",
        devices: &[],
        parts: &[],
        experimental: true,
        controls: &[Lighting],
        open: Open::Smbus,
    },
    Descriptor {
        id: "asrock_gpu",
        name: "ASRock graphics cards",
        vendor: "ASRock",
        module: "asrock_gpu",
        devices: &[],
        parts: &[],
        experimental: true,
        controls: &[Lighting],
        open: Open::Smbus,
    },
    Descriptor {
        id: "pny_gpu",
        name: "PNY graphics cards",
        vendor: "PNY",
        module: "pny_gpu",
        devices: &[],
        parts: &[],
        experimental: true,
        controls: &[Lighting],
        open: Open::Smbus,
    },
    Descriptor {
        id: "msi_gpu",
        name: "MSI graphics cards",
        vendor: "MSI",
        module: "msi_gpu",
        devices: &[],
        parts: &[],
        experimental: true,
        controls: &[Lighting],
        open: Open::Smbus,
    },
    Descriptor {
        id: "colorful_gpu",
        name: "Colorful graphics cards",
        vendor: "Colorful",
        module: "colorful_gpu",
        devices: &[],
        parts: &[],
        experimental: true,
        controls: &[Lighting],
        open: Open::Smbus,
    },
    Descriptor {
        id: "zotac_gpu",
        name: "Zotac graphics cards",
        vendor: "Zotac",
        module: "zotac_gpu",
        devices: &[],
        parts: &[],
        experimental: true,
        controls: &[Lighting],
        open: Open::Smbus,
    },
    Descriptor {
        id: "powercolor_gpu",
        name: "PowerColor Red Devil graphics cards",
        vendor: "PowerColor",
        module: "powercolor_gpu",
        devices: &[],
        parts: &[],
        experimental: true,
        controls: &[Lighting],
        open: Open::Smbus,
    },
    Descriptor {
        id: "sapphire_gpu",
        name: "Sapphire graphics cards",
        vendor: "Sapphire",
        module: "sapphire_gpu",
        devices: &[],
        parts: &[],
        experimental: true,
        controls: &[Lighting],
        open: Open::Smbus,
    },
    Descriptor {
        id: "nvidia_illumination",
        name: "NVIDIA graphics cards (lighting zones)",
        vendor: "NVIDIA",
        module: "nvidia_illumination",
        devices: &[],
        parts: &[],
        experimental: true,
        controls: &[Lighting],
        open: Open::Smbus,
    },
    Descriptor {
        id: "corsair_dram",
        name: "Corsair DDR5 memory",
        vendor: "Corsair",
        module: "corsair_dram",
        devices: &[],
        parts: &[],
        experimental: true,
        controls: &[Lighting],
        open: Open::Smbus,
    },
    // The fan and pump headers of the board's Super I/O chip (candela-sensors'
    // `superio`, docs/protocols/super-io.md); the temperatures it reads on Windows.
    Descriptor {
        id: "superio",
        name: "Motherboard fans",
        vendor: "Nuvoton, ITE, Fintek",
        module: "superio",
        devices: &[],
        parts: &[],
        experimental: true,
        controls: &[Fans, Pump, Temperatures],
        open: Open::SuperIo,
    },
    Descriptor {
        id: "dram_lighting",
        name: "RGB memory sticks (ENE, T-Force Xtreem, Corsair DDR4)",
        vendor: "G.Skill, TeamGroup, GeIL, Corsair",
        module: "dram_lighting",
        devices: &[],
        parts: &[],
        experimental: true,
        controls: &[Lighting],
        open: Open::Smbus,
    },
    Descriptor {
        id: "asus_rog_lcd",
        name: "ASUS ROG motherboard screens",
        vendor: "ASUS",
        module: "asus_rog_lcd",
        devices: &[],
        parts: &[],
        experimental: true,
        controls: &[Screen],
        // HID for everything but uploading pictures to its flash, which is raw USB.
        open: Open::Lcd {
            hid: true,
            usb: true,
        },
    },
    Descriptor {
        id: "corsair_lcd",
        name: "Corsair LCD screens",
        vendor: "Corsair",
        module: "corsair_lcd",
        devices: &[],
        parts: &[],
        experimental: true,
        controls: &[Screen],
        open: Open::Lcd {
            hid: true,
            usb: false,
        },
    },
    Descriptor {
        id: "deepcool_digital",
        name: "DeepCool digital displays",
        vendor: "DeepCool",
        module: "deepcool_digital",
        devices: &[],
        parts: &[],
        experimental: true,
        controls: &[Screen],
        // Status displays fed with values over HID; no lighting on this link.
        open: Open::Lcd {
            hid: true,
            usb: false,
        },
    },
    Descriptor {
        id: "asus_ryujin_lcd",
        name: "ASUS ROG Ryujin screens",
        vendor: "ASUS",
        module: "asus_ryujin_lcd",
        devices: &[],
        parts: &[],
        experimental: true,
        controls: &[Screen],
        open: Open::Lcd {
            hid: true,
            usb: true,
        },
    },
    Descriptor {
        id: "deepcool_lcd",
        name: "DeepCool picture screens",
        vendor: "DeepCool",
        module: "deepcool_lcd",
        devices: &[],
        parts: &[],
        experimental: true,
        controls: &[Screen],
        open: Open::Lcd {
            hid: false,
            usb: true,
        },
    },
    Descriptor {
        id: "elgato_stream_deck",
        name: "Elgato Stream Decks",
        vendor: "Elgato",
        module: "elgato_stream_deck",
        devices: &[],
        parts: &[],
        experimental: true,
        controls: &[Screen],
        // One picture behind the keys; a deck stays closed until the user turns it on.
        open: Open::Lcd {
            hid: true,
            usb: false,
        },
    },
    Descriptor {
        id: "idcooling_lcd",
        name: "ID-COOLING FX LCD",
        vendor: "ID-COOLING",
        module: "idcooling_lcd",
        devices: &[],
        parts: &[],
        experimental: true,
        controls: &[Screen],
        open: Open::Lcd {
            hid: true,
            usb: false,
        },
    },
    Descriptor {
        id: "lianli_hid_lcd",
        name: "Lian Li AIO screens (HID)",
        vendor: "Lian Li",
        module: "lianli_hid_lcd",
        devices: &[],
        parts: &[],
        experimental: true,
        controls: &[Screen],
        open: Open::Lcd {
            hid: true,
            usb: false,
        },
    },
    Descriptor {
        id: "lianli_tl_lcd",
        name: "Lian Li TL LCD fan screens",
        vendor: "Lian Li",
        module: "lianli_tl_lcd",
        devices: &[],
        parts: &[],
        experimental: true,
        controls: &[Screen],
        open: Open::Lcd {
            hid: true,
            usb: false,
        },
    },
    Descriptor {
        id: "lianli_usb_lcd",
        name: "Lian Li USB screens",
        vendor: "Lian Li",
        module: "lianli_usb_lcd",
        devices: &[],
        parts: &[],
        experimental: true,
        controls: &[Screen],
        open: Open::Lcd {
            hid: false,
            usb: true,
        },
    },
    Descriptor {
        id: "msi_coreliquid_lcd",
        name: "MSI Coreliquid screens",
        vendor: "MSI",
        module: "msi_coreliquid_lcd",
        devices: &[],
        parts: &[],
        experimental: true,
        controls: &[Screen],
        open: Open::Lcd {
            hid: true,
            usb: false,
        },
    },
    Descriptor {
        id: "thermalright_digital",
        name: "Thermalright digital cooler displays",
        vendor: "Thermalright",
        module: "thermalright_digital",
        devices: &[],
        parts: &[],
        experimental: true,
        controls: &[Screen],
        // A digit display, driven as a screen's built-in hardware monitor.
        open: Open::Lcd {
            hid: true,
            usb: false,
        },
    },
    Descriptor {
        id: "thermalright_hid_lcd",
        name: "Thermalright AIO screens (HID)",
        vendor: "Thermalright",
        module: "thermalright_hid_lcd",
        devices: &[],
        parts: &[],
        experimental: true,
        controls: &[Screen],
        open: Open::Lcd {
            hid: true,
            usb: false,
        },
    },
    Descriptor {
        id: "thermalright_usb_lcd",
        name: "Thermalright cooler screens (USB)",
        vendor: "Thermalright",
        module: "thermalright_usb_lcd",
        devices: &[],
        parts: &[],
        experimental: true,
        controls: &[Screen],
        open: Open::Lcd {
            hid: false,
            usb: true,
        },
    },
    Descriptor {
        id: "thermalright_disk_lcd",
        name: "Thermalright cooler screens (USB disk)",
        vendor: "Thermalright",
        module: "thermalright_disk_lcd",
        devices: &[],
        parts: &[],
        experimental: true,
        controls: &[Screen],
        open: Open::Disk,
    },
    Descriptor {
        id: "thermaltake_lcd",
        name: "Thermaltake case and cooler screens",
        vendor: "Thermaltake",
        module: "thermaltake_lcd",
        devices: &[],
        parts: &[],
        experimental: true,
        controls: &[Screen],
        open: Open::Lcd {
            hid: true,
            usb: false,
        },
    },
    Descriptor {
        id: "lianli_screen_lighting",
        name: "Lian Li Universal Screen lighting",
        vendor: "Lian Li",
        // Installed with the screen it sits on.
        module: "lianli_usb_lcd",
        devices: &[],
        parts: &[],
        experimental: true,
        controls: &[Lighting],
        open: Open::Lcd {
            hid: false,
            usb: true,
        },
    },
    Descriptor {
        id: "nzxt_kraken_lcd",
        name: "NZXT Kraken screens",
        vendor: "NZXT",
        module: "nzxt_kraken_lcd",
        devices: &[],
        parts: &[],
        experimental: true,
        controls: &[Screen],
        // Requests on the cooler's HID collection, frames on its USB bulk interface.
        open: Open::Lcd {
            hid: true,
            usb: true,
        },
    },
    Descriptor {
        id: "steelseries_base_screen",
        name: "SteelSeries base station screens",
        vendor: "SteelSeries",
        module: "steelseries_base_screen",
        devices: &[],
        parts: &[],
        experimental: true,
        controls: &[Screen],
        // On the HID interface the headset's settings (`steelseries`) use too.
        open: Open::Lcd {
            hid: true,
            usb: false,
        },
    },
    Descriptor {
        id: "turing_smart_screen",
        name: "Turing Smart Screens",
        vendor: "Turing",
        module: "turing_smart_screen",
        devices: &[],
        parts: &[],
        experimental: true,
        controls: &[Screen],
        open: Open::Serial,
    },
    Descriptor {
        id: "turing_usb_lcd",
        name: "Turing USB screens",
        vendor: "Turing",
        module: "turing_usb_lcd",
        devices: &[],
        parts: &[],
        experimental: true,
        controls: &[Screen],
        open: Open::Lcd {
            hid: false,
            usb: true,
        },
    },
    Descriptor {
        id: "valkyrie_lcd",
        name: "Valkyrie cooler screens",
        vendor: "Valkyrie",
        module: "valkyrie_lcd",
        devices: &[],
        parts: &[],
        experimental: true,
        controls: &[Screen],
        open: Open::Lcd {
            hid: false,
            usb: true,
        },
    },
];

/// The driver called `id`.
pub fn find(id: &str) -> Option<&'static Descriptor> {
    DRIVERS.iter().find(|d| d.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_unique_and_every_module_has_its_own_driver() {
        for (i, d) in DRIVERS.iter().enumerate() {
            assert!(DRIVERS[..i].iter().all(|o| o.id != d.id), "{} twice", d.id);
            assert!(
                !d.id.is_empty()
                    && d.id
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_'),
                "{}",
                d.id
            );
            assert!(
                !d.name.is_empty() && !d.vendor.is_empty() && !d.controls.is_empty(),
                "{}",
                d.id
            );
            // A module is named after one of its drivers, which gives it its name.
            assert!(
                find(d.module).is_some_and(|m| m.module == m.id),
                "{}: module {}",
                d.id,
                d.module
            );
            assert!(std::ptr::eq(find(d.id).unwrap(), d));
        }
        assert!(find("nope").is_none());
    }

    #[test]
    fn devices_belong_to_their_driver_and_agree_on_experimental() {
        for d in DRIVERS {
            for e in d.devices {
                assert_eq!(e.driver, d.id, "{} lists {} {}", d.id, e.vendor, e.name);
                // Untested as a whole means each device is untested; a driver tested
                // as a whole has at least one tested device.
                if d.experimental {
                    assert!(
                        e.experimental,
                        "{}: {} is tested but its driver is experimental",
                        d.id, e.name
                    );
                }
            }
            if !d.experimental && !d.devices.is_empty() {
                assert!(
                    d.devices.iter().any(|e| !e.experimental),
                    "{}: no device is tested",
                    d.id
                );
            }
            // This crate's drivers are found by these tables; the other crates list theirs.
            match d.open {
                Open::Hid(_) | Open::Usb | Open::SerialPort(_) => {
                    assert!(!d.devices.is_empty(), "{} lists no devices", d.id)
                }
                Open::Lcd { .. }
                | Open::Smbus
                | Open::SuperIo
                | Open::Serial
                | Open::Disk
                | Open::Firmware
                | Open::Sound => {
                    assert!(d.devices.is_empty() && d.parts.is_empty(), "{}", d.id)
                }
            }
            if let Open::Lcd { hid, usb } = d.open {
                assert!(hid || usb, "{}: reached somehow", d.id);
            }
            // Parts only make sense for raw USB, where a device is several USB devices.
            assert!(d.parts.is_empty() || d.open.usb(), "{}", d.id);
        }
    }

    #[test]
    fn the_wireless_controller_is_its_transmitters_and_receivers() {
        let d = find(lianli_wireless::DRIVER).unwrap();
        let ids = |what: &str| -> Vec<(u16, u16)> {
            d.parts
                .iter()
                .filter(|p| p.what == what)
                .map(|p| (p.vid, p.pid))
                .collect()
        };
        assert_eq!(ids("transmitter dongle"), lianli_wireless::TX_IDS);
        assert_eq!(ids("receiver dongle"), lianli_wireless::RX_IDS);
        assert_eq!(
            d.parts.len(),
            lianli_wireless::TX_IDS.len() + lianli_wireless::RX_IDS.len()
        );
        // Its devices (the hardware list's rows) are the transmitters.
        for e in d.devices {
            assert!(
                d.parts
                    .iter()
                    .any(|p| (p.vid, Some(p.pid)) == (e.vid, e.pid)
                        && p.what == "transmitter dongle")
            );
        }
        assert!(d.open.usb() && !d.open.hid());
    }

    #[test]
    fn no_interface_matches_two_drivers() {
        // Detection takes the first entry that matches, so the order of the drivers
        // must not matter: entries of different drivers never share their ids.
        let all: Vec<&SupportedDevice> = DRIVERS.iter().flat_map(|d| d.devices).collect();
        for (i, a) in all.iter().enumerate() {
            for b in &all[..i] {
                if a.driver == b.driver {
                    continue;
                }
                let same = |x: Option<u16>, y: Option<u16>| x.is_none() || y.is_none() || x == y;
                // Entries for any maker's devices are told apart by what the
                // interface is: its usage page and usage. So are the mouse and the
                // keyboard on a ROG Omni receiver.
                let overlap = a.vid == b.vid
                    && same(a.pid, b.pid)
                    && (!(a.any_vendor() || a.pid == Some(crate::asus_omni::PID))
                        || (same(a.usage_page, b.usage_page) && same(a.usage, b.usage)));
                assert!(
                    !overlap,
                    "{} {} and {} {}",
                    a.driver, a.name, b.driver, b.name
                );
            }
        }
    }

    #[test]
    fn the_open_kind_says_how_devices_are_reached() {
        let hid = find(corsair_lighting_node::DRIVER).unwrap().open;
        assert!(hid.hid() && !hid.usb());
        let (both, usb) = (
            Open::Lcd {
                hid: true,
                usb: true,
            },
            Open::Lcd {
                hid: false,
                usb: true,
            },
        );
        assert!(both.hid() && both.usb() && usb.usb() && !usb.hid());
        assert!(!Open::Smbus.hid() && !Open::Smbus.usb());
        assert!(!Open::SuperIo.hid() && !Open::SuperIo.usb());
        // A disk never counts as raw USB: nothing may take it from the system's driver.
        assert!(!Open::Disk.hid() && !Open::Disk.usb());
        // Nor the firmware's: it has no USB ids at all.
        assert!(!Open::Firmware.hid() && !Open::Firmware.usb());
        assert_eq!(format!("{:?}", Open::Firmware), "Firmware");
        // A headset's sound is the system's: never opened as HID or raw USB.
        assert!(!Open::Sound.hid() && !Open::Sound.usb());
        assert_eq!(format!("{:?}", Open::Sound), "Sound");
        assert_eq!(format!("{usb:?}"), "Lcd { hid: false, usb: true }");
        assert_eq!(format!("{hid:?}"), "Hid");
    }
}
