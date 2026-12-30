//! The keyboards and light bars of laptops on Clevo and Tongfang boards (sold by
//! Clevo, Tuxedo, Schenker/XMG and others), with ITE controllers under ITE's USB
//! vendor id `048D`: the ITE 8291 per-key keyboard (`600B`), the ITE 829x per-key
//! keyboard (`8910`) and the ITE light bar (`7001`).
//!
//! **Experimental**, untested on real hardware. Written from
//! `docs/protocols/ite-laptop-keyboards.md` and Candela's own code alone; section
//! numbers in comments are that description's, "question N" one of its open
//! questions (section 14).
//!
//! # The protocols in short
//!
//! - **8291** (`per_key.rs`): control messages are feature reports of 8 bytes
//!   without a report id, sent as `00` and the 8 bytes (on Windows that `00` is an
//!   inference, question 6); rows are output reports of 64 bytes. A frame is the
//!   per-key mode message with the brightness, then each of the six rows: "choose
//!   a row", then the row's blue, green and red. Its firmware version is read at
//!   open, the only read Candela sends.
//! - **829x** (`per_key.rs`): feature reports with id CC, 6 bytes: one per key's
//!   colour, one for the brightness. Only keys whose colour changed go out.
//! - **light bar** (`light_bar.rs`): a colour message and a show message, on the
//!   8291's transport.
//!
//! # Quirks
//!
//! - ITE's vendor id is Candela's Lenovo Legion and Gigabyte RGB Fusion drivers'
//!   too, and the 829x has their collection FF89:00CC (section 2.1). Each product is
//!   opened by its own id and collection only ([`admit`]), never as a device a rule
//!   names; a keyboard with a LampArray collection is left to the HID LampArray
//!   driver (`laptop_usb.rs`).
//! - The 8291 is opened only with device revision 0.03 (section 2, after IT), and
//!   only if it answers the firmware read.
//! - The 829x of Tuxedo's SIRIUS1601 and SIRIUS1602 is left alone where the
//!   laptop's SKU can be read (section 2, question 3).
//! - The controllers' brightness is always full: Candela's brightness scales the
//!   colours.
//! - The light bar may store what it is told: still colours only, and as each change
//!   is two messages that may be stored, half as often as one light that may.
//! - When Candela stops, nothing goes out: the last colours stay (section 7).
//!
//! # Left out
//!
//! The built-in effects of all three, the 8291's save byte, the 829x's save to
//! BIOS, the palette, "brightness only" and "announce" messages, the light bar's
//! off and on sequences, the 8291's off message and effect read (Candela doesn't
//! need them), and the other ITE products of section 2 (`6004`, `6006`, `600A`,
//! `CE00`, `6010`, `7000`, and Tuxedo's `8297` light): see `gate.rs`.

mod gate;
mod keys;
mod light_bar;
mod messages;
mod per_key;
#[cfg(test)]
mod tests;

use crate::SupportedDevice;
use crate::descriptors::Opened;
use crate::hid_lamparray::descriptor::Kind;
use crate::hid_util::{HidIo, classify};
use crate::laptop_usb::{self, Meta, report_len};
use candela_core::{Device, DeviceError, DeviceInfo, DeviceKind, DeviceResult};
use gate::{Gate, Out};
use hidapi::HidApi;
use messages::{CONTROL_LEN, KEY_LEN, KEY_REPORT, ROW_LEN};

/// Driver name used in [`SupportedDevice::driver`].
pub const DRIVER: &str = "ite_laptop";

/// ITE's vendor id, shared with other makers' devices: only exact products.
const VID: u16 = 0x048D;
const VENDOR: &str = "Clevo / Tuxedo";

/// The one device revision of the 8291 IT accepts (section 2).
const REVISION_8291: u16 = 0x0003;

/// The Tuxedo models whose 829x TX refuses as broken (section 2, question 3).
const BROKEN_SKUS: [&str; 2] = ["SIRIUS1601", "SIRIUS1602"];

/// The three controllers of section 2.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Variant {
    Ite8291,
    Ite829x,
    LightBar,
}

impl Variant {
    const ALL: [Variant; 3] = [Variant::Ite8291, Variant::Ite829x, Variant::LightBar];

    const fn pid(self) -> u16 {
        match self {
            Variant::Ite8291 => 0x600B,
            Variant::Ite829x => 0x8910,
            Variant::LightBar => 0x7001,
        }
    }

    /// Its collection: usage page and usage (section 2).
    const fn collection(self) -> (u16, u16) {
        match self {
            Variant::Ite8291 => (0xFF03, 0x0001),
            Variant::Ite829x => (0xFF89, 0x00CC),
            Variant::LightBar => (0xFF03, 0x0002),
        }
    }

    /// The USB interface it is on, where a source names one: the 8291's is 1 (IT).
    const fn interface(self) -> Option<i32> {
        match self {
            Variant::Ite8291 => Some(1),
            Variant::Ite829x | Variant::LightBar => None,
        }
    }

    const fn name(self) -> &'static str {
        match self {
            Variant::Ite8291 => "Per-key keyboard (ITE 8291)",
            Variant::Ite829x => "Per-key keyboard (ITE 829x)",
            Variant::LightBar => "Light bar (ITE)",
        }
    }
}

const fn entry(v: Variant) -> SupportedDevice {
    let (page, usage) = v.collection();
    SupportedDevice {
        driver: DRIVER,
        vendor: VENDOR,
        name: v.name(),
        vid: VID,
        pid: Some(v.pid()),
        interface: v.interface(),
        usage_page: Some(page),
        usage: Some(usage),
        collection: None,
        experimental: true,
    }
}

pub const SUPPORTED: &[SupportedDevice] = &[
    entry(Variant::Ite8291),
    entry(Variant::Ite829x),
    entry(Variant::LightBar),
];

const NOTE_OTHERS: &str = "Clevo's Control Center, Tuxedo's drivers and OpenRGB must not set the \
    lighting at the same time.";
const NOTE_KEYS: &str = "Nothing is saved on the keyboard: when Candela stops, the keys keep \
    their last colours. Clevo's Control Center, Tuxedo's drivers and OpenRGB must not set the \
    lighting at the same time.";

/// The controller behind its allow-list. [`Port::send`] is the only place in this
/// driver that writes to it, and the gate checks every message right before it goes
/// out.
pub(super) struct Port<I> {
    io: I,
    gate: Gate,
}

impl<I: HidIo> Port<I> {
    fn new(io: I, gate: Gate) -> Self {
        Self { io, gate }
    }

    /// Sends `out` if the allow-list lets it out.
    fn send(&mut self, out: Out<'_>) -> DeviceResult<()> {
        self.gate.check(&out).map_err(DeviceError::Protocol)?;
        let sent = match out {
            Out::Feature(report) => self.io.send_feature_report(report),
            Out::Output(report) => self.io.write(report).map(drop),
        };
        self.gate.after(&out, sent.is_ok());
        sent.map_err(classify)
    }

    /// The 8291's firmware read (section 6): the request, then a feature get of its
    /// 8 bytes.
    fn read_firmware(&mut self) -> DeviceResult<String> {
        self.send(Out::Feature(&messages::firmware_read()))?;
        let mut reply = [0u8; CONTROL_LEN];
        let n = self.io.get_feature_report(&mut reply).map_err(classify)?;
        if n < CONTROL_LEN {
            return Err(DeviceError::Protocol(format!(
                "its answer to the firmware read has {n} bytes, not {CONTROL_LEN}"
            )));
        }
        messages::firmware_version(&reply)
            .ok_or_else(|| DeviceError::Protocol("no firmware version in its answer".into()))
    }
}

/// Behind [`SUPPORTED`], once more, by the device's real ids: only the three
/// products, each on its own interface and collection (section 2.1), whatever entry
/// or device rule matched. `number` is the USB interface (-1 where the platform
/// doesn't tell).
fn admit(vid: u16, pid: u16, number: i32, page: u16, usage: u16) -> Result<Variant, String> {
    let ids = format!("{vid:04x}:{pid:04x}");
    let Some(v) = Variant::ALL
        .into_iter()
        .find(|v| (vid, pid) == (VID, v.pid()))
    else {
        return Err(format!(
            "{ids} isn't one of the ITE laptop controllers this driver knows, and a device \
             rule can't hand it another (ITE's id is on other makers' devices too)"
        ));
    };
    let (want_page, want_usage) = v.collection();
    if (page, usage) != (want_page, want_usage) {
        return Err(format!(
            "{ids}: collection {page:04X}:{usage:04X} isn't its lighting collection \
             {want_page:04X}:{want_usage:04X}"
        ));
    }
    if let Some(n) = v.interface()
        && number != n
    {
        return Err(format!("{ids}: interface {number} isn't its interface {n}"));
    }
    Ok(v)
}

/// Why the 8291 isn't opened with this device revision, if it isn't 0.03.
fn wrong_revision(revision: u16) -> Option<String> {
    (revision != REVISION_8291).then(|| {
        format!(
            "048d:600b with device revision {:x}.{:02x}: only revision 0.03 is known to be this \
             keyboard",
            revision >> 8,
            revision & 0xFF
        )
    })
}

/// Why the 829x is left alone on this laptop, if its SKU is one TX refuses.
fn refused_sku(sku: Option<&str>) -> Option<String> {
    let sku = sku?.trim();
    BROKEN_SKUS
        .iter()
        .any(|b| sku.eq_ignore_ascii_case(b))
        .then(|| format!("Tuxedo's drivers leave this keyboard alone on the {sku} as broken; so does Candela"))
}

/// The laptop's SKU, where the system tells it.
#[cfg(target_os = "linux")]
fn laptop_sku() -> Option<String> {
    std::fs::read_to_string("/sys/class/dmi/id/product_sku")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// The laptop's SKU from the SMBIOS copy in the registry, read as the ASUS driver
/// reads the board's name.
#[cfg(windows)]
fn laptop_sku() -> Option<String> {
    crate::asus_aura_usb::windows_bios_value("SystemSKU")
}

#[cfg(not(any(target_os = "linux", windows)))]
fn laptop_sku() -> Option<String> {
    None
}

/// Whether an interface's report descriptor has what the variant is sent (section
/// 3): the 8291 a feature report of 8 bytes and an output report of 64, the light
/// bar the feature report, both without report ids; the 829x a feature report CC
/// of at least the 6 bytes it is sent (on Windows the handle fills the rest).
fn check_reports(v: Variant, desc: &[u8]) -> Result<(), String> {
    let feature = report_len(desc, Kind::Feature, 0);
    let ok = match v {
        Variant::Ite8291 => {
            feature == Some(CONTROL_LEN) && report_len(desc, Kind::Output, 0) == Some(ROW_LEN)
        }
        Variant::LightBar => feature == Some(CONTROL_LEN),
        Variant::Ite829x => report_len(desc, Kind::Feature, KEY_REPORT).is_some_and(|n| n >= KEY_LEN),
    };
    if ok {
        Ok(())
    } else {
        Err(match v {
            Variant::Ite8291 => "it has no feature report of 8 bytes and output report of 64".into(),
            Variant::LightBar => "it has no feature report of 8 bytes".into(),
            Variant::Ite829x => "it has no feature report CC of 6 bytes or more".into(),
        })
    }
}

fn device_info(meta: Meta, v: Variant) -> DeviceInfo {
    DeviceInfo {
        id: meta.id,
        name: v.name().to_string(),
        vendor: VENDOR.to_string(),
        kind: match v {
            Variant::LightBar => DeviceKind::Other,
            Variant::Ite8291 | Variant::Ite829x => DeviceKind::Keyboard,
        },
        driver: DRIVER.to_string(),
        location: meta.location,
        serial: meta.serial,
        firmware: None,
        product: None,
    }
}

/// Opens one matched HID interface.
pub fn open(api: &HidApi, info: &hidapi::DeviceInfo, _entry: &'static SupportedDevice) -> Opened {
    (open_controller(api, info), Vec::new())
}

fn open_controller(api: &HidApi, info: &hidapi::DeviceInfo) -> Result<Box<dyn Device>, String> {
    // By the real USB ids, also when a device rule matched them.
    let v = admit(
        info.vendor_id(),
        info.product_id(),
        info.interface_number(),
        info.usage_page(),
        info.usage(),
    )?;
    match v {
        Variant::Ite8291 => {
            if let Some(why) = wrong_revision(info.release_number()) {
                return Err(why);
            }
        }
        Variant::Ite829x => {
            if let Some(why) = refused_sku(laptop_sku().as_deref()) {
                return Err(why);
            }
        }
        Variant::LightBar => {}
    }
    let (page, usage) = v.collection();
    let (io, at, ()) = laptop_usb::open_lighting(
        api,
        info,
        |i| {
            (i.usage_page(), i.usage()) == (page, usage)
                && v.interface().is_none_or(|n| n == i.interface_number())
        },
        |desc| check_reports(v, desc),
    )?;
    let info = device_info(Meta::of(DRIVER, &at, false), v);
    Ok(match v {
        Variant::Ite8291 => Box::new(
            per_key::Ite8291::connect(io, info)
                .map_err(|e| format!("it didn't answer the firmware read ({e}); Candela sends nothing else to it"))?,
        ),
        Variant::Ite829x => Box::new(per_key::Ite829x::new(io, info)),
        Variant::LightBar => Box::new(light_bar::LightBar::new(io, info)),
    })
}
