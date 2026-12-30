//! Lenovo Legion, LOQ and IdeaPad Gaming keyboards: the light controllers of these
//! laptops under ITE's USB vendor id `048D`.
//!
//! **Experimental**, untested on real hardware. Written from
//! `docs/protocols/lenovo-legion.md` alone.
//!
//! # The keyboards
//!
//! All speak HID feature reports on a vendor collection (usage page FF89):
//!
//! - **4 zones** (`four_zone.rs`, 2020 to 2024): one 33-byte report with four
//!   colours and a brightness, or one of the firmware's effects. Nothing can be
//!   read, and nothing hands the keys back: the last frame stays until Fn+Space or
//!   a restart. Fn+Space shows one of the firmware's presets, so Candela sends its
//!   colours again every few seconds.
//! - **Per key, 2020 and 2021** (`per_key.rs`): 192-byte reports that set LEDs by
//!   number, between "software control" and "back to the firmware's effects".
//! - **Spectrum, 2022 to 2025** (`spectrum.rs`): 960-byte reports. The keyboard
//!   lists its own lights. Live frames show only while the active profile has a
//!   screen-sync effect (Lenovo's "Aurora Sync"); adding one would write the
//!   profile, so Candela says what to do instead and shows nothing until then.
//!
//! # Left out
//!
//! - The 2025 and later keyboards that speak HID LampArray (`048D:C195`, `C693`,
//!   `C903`): [`crate::hid_lamparray`] lights them. Their ids, and that of `C193`,
//!   aren't listed here, and a listed keyboard that turns out to have a LampArray
//!   collection is left to that driver too (`laptop_usb.rs`). The 4-zone report has
//!   hung a C195 until a restart.
//! - `C909` (Legion 9 of 2025, where live frames change nothing), `C986` and `C615`
//!   (unknown protocol), and the Legion Y740 (`C935`), whose key tables the
//!   description doesn't have.
//! - Everything kept by the keyboard or the embedded controller: profiles, the
//!   Spectrum brightness and logo switches, and every WMI method.

mod four_zone;
mod keys;
mod messages;
mod per_key;
mod spectrum;
#[cfg(test)]
mod tests;

use crate::SupportedDevice;
use crate::descriptors::Opened;
use crate::hid_lamparray::descriptor::Kind;
use crate::hid_util::{HidIo, classify};
use crate::laptop_usb::{self, Meta, report_len};
use candela_core::{Device, DeviceError, DeviceInfo, DeviceKind, DeviceResult};
use hidapi::HidApi;
use messages::{Gate, KEYS_ID, KEYS_LEN, SPECTRUM_LEN, ZONES_ID, ZONES_LEN};
use std::time::Duration;

/// Driver name used in [`SupportedDevice::driver`].
pub const DRIVER: &str = "lenovo_legion";

/// ITE's vendor id, shared with other makers' devices: only exact products.
const VID: u16 = 0x048D;
const PAGE: u16 = 0xFF89;

/// The protocol a product speaks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Variant {
    FourZone,
    PerKey,
    Spectrum { gen10: bool },
}

impl Variant {
    const fn usage(self) -> u16 {
        match self {
            Variant::FourZone => 0x00CC,
            Variant::PerKey | Variant::Spectrum { .. } => 0x0007,
        }
    }

    /// Its feature report: the id, and the length with it.
    fn report(self) -> (u8, usize) {
        match self {
            Variant::FourZone => (ZONES_ID, ZONES_LEN),
            Variant::PerKey => (KEYS_ID, KEYS_LEN),
            Variant::Spectrum { .. } => (KEYS_ID, SPECTRUM_LEN),
        }
    }
}

use Variant::{FourZone, PerKey};
const SPECTRUM: Variant = Variant::Spectrum { gen10: false };
const SPECTRUM_GEN10: Variant = Variant::Spectrum { gen10: true };

const PRODUCTS: [(u16, Variant, &str); 22] = [
    (0xC955, FourZone, "Legion 5 keyboard (2020)"),
    (0xC963, FourZone, "IdeaPad Gaming 3 keyboard (2021)"),
    (0xC965, FourZone, "Legion 5 keyboard (2021)"),
    (0xC973, FourZone, "IdeaPad Gaming keyboard (2022)"),
    (0xC975, FourZone, "Legion 5 keyboard (2022)"),
    (0xC983, FourZone, "LOQ keyboard (2023)"),
    (0xC984, FourZone, "Legion 5 keyboard (2023)"),
    (0xC985, FourZone, "Legion Pro 5 keyboard (2023)"),
    (0xC993, FourZone, "LOQ keyboard (2024)"),
    (0xC994, FourZone, "Legion 5 keyboard (2024)"),
    (0xC995, FourZone, "Legion Pro 5 keyboard (2024)"),
    (0xC956, PerKey, "Legion 7 lighting (2020)"),
    (0xC957, PerKey, "Legion 7S keyboard (2020)"),
    (0xC967, PerKey, "Legion 7S keyboard (2021)"),
    (0xC968, PerKey, "Legion 7 lighting (2021)"),
    (0xC977, SPECTRUM, "Legion Slim 7 lighting (2022)"),
    (0xC978, SPECTRUM, "Legion 7 lighting (2022)"),
    (0xC987, SPECTRUM, "Legion Slim 7 lighting (2023)"),
    (0xC988, SPECTRUM, "Legion 7 / Pro 7 lighting (2023)"),
    (0xC997, SPECTRUM, "Legion 7 / Pro 7 lighting (2024)"),
    (0xC998, SPECTRUM, "Legion 7 / Pro 7 lighting (2024)"),
    (0xC197, SPECTRUM_GEN10, "Legion 7i / Pro 7i lighting (2025)"),
];

const ENTRIES: [SupportedDevice; PRODUCTS.len()] = {
    let mut out = [entry(PRODUCTS[0]); PRODUCTS.len()];
    let mut i = 1;
    while i < PRODUCTS.len() {
        out[i] = entry(PRODUCTS[i]);
        i += 1;
    }
    out
};

pub const SUPPORTED: &[SupportedDevice] = &ENTRIES;

const fn entry((pid, variant, name): (u16, Variant, &'static str)) -> SupportedDevice {
    SupportedDevice {
        driver: DRIVER,
        vendor: "Lenovo",
        name,
        vid: VID,
        pid: Some(pid),
        interface: None,
        usage_page: Some(PAGE),
        usage: Some(variant.usage()),
        collection: None,
        experimental: true,
    }
}

fn pause(d: Duration) {
    if !d.is_zero() {
        std::thread::sleep(d);
    }
}

/// Tries at a request before the device is left alone, and the time between them.
const TRIES: usize = 3;
const RETRY: Duration = Duration::from_millis(50);

/// The controller behind its allow-list. [`Port::send`] is the only place in this
/// driver that writes to it, and the gate checks every report right before it goes
/// out.
struct Port<I> {
    io: I,
    gate: Gate,
    retry: Duration,
}

impl<I: HidIo> Port<I> {
    fn send(&mut self, report: &[u8]) -> DeviceResult<()> {
        self.gate.check(report).map_err(DeviceError::Protocol)?;
        self.io.send_feature_report(report).map_err(classify)
    }

    /// Sends `request` and reads its reply, all of it again where that fails or
    /// the reply isn't this request's (`fits`): a late reply must not count for the
    /// next request.
    fn ask(&mut self, request: &[u8], fits: impl Fn(&[u8]) -> bool) -> DeviceResult<Vec<u8>> {
        let mut failed = DeviceError::Timeout;
        for i in 0..TRIES {
            if i > 0 {
                pause(self.retry);
            }
            let mut reply = vec![0u8; request.len()];
            reply[0] = request[0];
            let got = match self.send(request) {
                Ok(()) => self.io.get_feature_report(&mut reply).map_err(classify),
                Err(e) => Err(e),
            };
            match got {
                Ok(_) if fits(&reply) => return Ok(reply),
                Ok(_) => failed = DeviceError::Protocol("a reply to another request".into()),
                Err(e @ (DeviceError::Disconnected | DeviceError::Protocol(_))) => return Err(e),
                Err(e) => failed = e,
            }
        }
        Err(failed)
    }
}

fn device_info(meta: Meta, name: &str) -> DeviceInfo {
    DeviceInfo {
        id: meta.id,
        name: name.to_string(),
        vendor: "Lenovo".to_string(),
        kind: DeviceKind::Keyboard,
        driver: DRIVER.to_string(),
        location: meta.location,
        serial: meta.serial,
        firmware: None,
        product: None,
    }
}

fn frame_of(colors: usize, leds: usize) -> DeviceResult<()> {
    if colors == leds {
        return Ok(());
    }
    Err(DeviceError::Protocol(format!(
        "frame has {colors} colours, expected {leds}"
    )))
}

fn check_reports(variant: Variant, desc: &[u8]) -> Result<(), String> {
    let (id, len) = variant.report();
    if report_len(desc, Kind::Feature, id) == Some(len) {
        Ok(())
    } else {
        Err(format!("it has no feature report {id:02X} of {len} bytes"))
    }
}

/// The collections that may take a variant's lighting reports.
fn lighting(variant: Variant, usage_page: u16, usage: u16) -> bool {
    (usage_page, usage) == (PAGE, variant.usage())
}

/// The keyboard a device is, by its real USB ids (also when a device rule matched
/// them).
fn product_of(info: &hidapi::DeviceInfo) -> Option<(Variant, &'static str)> {
    PRODUCTS
        .iter()
        .find(|p| (info.vendor_id(), info.product_id()) == (VID, p.0))
        .map(|&(_, variant, name)| (variant, name))
}

/// The collection a device of this driver is named after, its id in the settings,
/// when detection matched `info`: the one [`open`] opens
/// ([`crate::laptop_usb::named_after`]), so a device that couldn't be opened is
/// known by the id it has when it is.
pub(crate) fn named_after(api: &HidApi, info: &hidapi::DeviceInfo) -> hidapi::DeviceInfo {
    match product_of(info) {
        Some((variant, _)) => laptop_usb::named_after(
            api,
            info,
            |i| lighting(variant, i.usage_page(), i.usage()),
            |desc| check_reports(variant, desc),
        ),
        None => info.clone(),
    }
}

/// Opens one matched HID interface.
pub fn open(api: &HidApi, info: &hidapi::DeviceInfo, _entry: &'static SupportedDevice) -> Opened {
    (open_keyboard(api, info), Vec::new())
}

fn open_keyboard(api: &HidApi, info: &hidapi::DeviceInfo) -> Result<Box<dyn Device>, String> {
    let pid = info.product_id();
    let Some((variant, name)) = product_of(info) else {
        return Err(format!(
            "{:04x}:{pid:04x} is none of the keyboards this driver knows",
            info.vendor_id()
        ));
    };
    let (io, at, ()) = laptop_usb::open_lighting(
        api,
        info,
        |i| lighting(variant, i.usage_page(), i.usage()),
        |desc| check_reports(variant, desc),
    )?;
    let info = device_info(Meta::of(DRIVER, &at, false), name);
    Ok(match variant {
        Variant::FourZone => Box::new(four_zone::FourZoneKeyboard::new(io, info)),
        Variant::PerKey => Box::new(per_key::PerKeyKeyboard::connect(io, pid, info, RETRY)?),
        Variant::Spectrum { gen10 } => Box::new(spectrum::SpectrumKeyboard::connect(
            io,
            gen10,
            info,
            spectrum::TIMING,
        )?),
    })
}
