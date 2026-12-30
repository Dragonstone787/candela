//! Alienware and Dell G lighting ("AlienFX"): the AW-ELC controller
//! (`187C:0550`, `0551`) in Alienware and Dell G laptops and in Aurora and Area-51
//! desktops, and five of the older Alienware controllers (`187C:0526` to `0530`).
//!
//! **Experimental**, untested on real hardware. Written from
//! `docs/protocols/alienfx.md` alone.
//!
//! # The controllers
//!
//! - **AW-ELC** (`elc.rs`): 33-byte reports without a report id on the control
//!   pipe, each answered in one reply buffer that holds a copy of the request until
//!   the controller has dealt with it. A frame is a small program: start, then
//!   pairs of "these zones" and "this steady colour", then finish and play, all in
//!   slot FFFF, which is never stored. Two USB ids serve dozens of models; the
//!   platform id the controller reports picks the zones (`maps.rs`). For one nobody
//!   has mapped the zones are numbered, and the user can pick the model.
//! - **Older controllers** (`older.rs`): 9- or 12-byte output reports with a mask
//!   of lights and a colour, shown by one more command; a status byte says when
//!   they are ready.
//!
//! # Quirks
//!
//! - A program with too many pairs or a zone the controller hasn't got is refused
//!   whole, and hundreds of actions hung one controller until the computer was
//!   switched off. Candela sends at most 13 pairs and merges the closest colours of
//!   a frame that needs more.
//! - A program that isn't finished leaves the lights dark, so Candela finishes
//!   what it started, also after an error.
//! - Black shows an older stored animation on some models: Candela sends 01 01 01.
//! - The controller needs up to a second per program, so a frame goes out only when
//!   the colours change, at most about once a second.
//! - Nothing hands the lights back to the stored lighting without writing it: the
//!   last frame stays until the next start of the computer.
//! - The LEDs are driven linearly. The description advises a gamma of about 2 for
//!   mid-tones; that is the device's Output setting in Candela, not this driver's.
//!
//! # Left out
//!
//! - The other older ids (`187C:0511` to `0525`): their light bits aren't known.
//! - The per-key keyboards (`0D62`), the AW510K and AW410K and the AW610M: whether
//!   they keep the colours they are sent isn't known (section 11.2).
//! - Alienware monitors, which froze programs and computers: only exact ids are
//!   opened, and only with reports of the controllers' lengths.
//! - Everything that stores lighting, the direct colour and dim commands, and the
//!   optional removal of the unsaved program.

mod elc;
mod maps;
mod messages;
mod older;
#[cfg(test)]
mod tests;

use crate::SupportedDevice;
use crate::descriptors::Opened;
use crate::hid_lamparray::descriptor::Kind;
use crate::hid_util::{self, HidIo, classify};
use crate::laptop_usb::{self, Meta, report_len};
use candela_core::{Device, DeviceError, DeviceInfo, DeviceKind, DeviceResult};
use hidapi::HidApi;
use messages::{ELC_LEN, Form, Gate};
use std::time::Duration;

/// Driver name used in [`SupportedDevice::driver`].
pub const DRIVER: &str = "alienfx";

const VID: u16 = 0x187C;
/// The AW-ELC's product ids.
const ELC_PIDS: [u16; 2] = [0x0550, 0x0551];

const fn elc_entry(pid: u16) -> SupportedDevice {
    SupportedDevice {
        driver: DRIVER,
        vendor: "Alienware / Dell",
        name: "AW-ELC lighting",
        vid: VID,
        pid: Some(pid),
        interface: Some(0),
        usage_page: Some(0xFF00),
        usage: None,
        collection: None,
        experimental: true,
    }
}

/// No source names the older controllers' usage page: [`open`] goes by the length
/// of their output report.
const fn older_entry(pid: u16, name: &'static str) -> SupportedDevice {
    SupportedDevice {
        driver: DRIVER,
        vendor: "Alienware",
        name,
        vid: VID,
        pid: Some(pid),
        interface: Some(0),
        usage_page: None,
        usage: None,
        collection: None,
        experimental: true,
    }
}

pub const SUPPORTED: &[SupportedDevice] = &[
    elc_entry(ELC_PIDS[0]),
    elc_entry(ELC_PIDS[1]),
    older_entry(0x0526, "Area-51 R2/R4 lighting"),
    older_entry(0x0527, "13 lighting"),
    older_entry(0x0528, "17 R3 lighting"),
    older_entry(0x0529, "13 R3 lighting"),
    older_entry(0x0530, "17 R4 lighting"),
];

fn pause(d: Duration) {
    if !d.is_zero() {
        std::thread::sleep(d);
    }
}

/// How a controller's requests go out and its replies come back, on the control
/// pipe in either case.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Route {
    /// As feature reports. The AW-ELC declares none, but on Linux this is the way
    /// known to work with it; Windows refuses it.
    Feature,
    /// As an output report and an input report asked for.
    Output,
}

/// The controller behind its allow-list. [`Port::send`] is the only place in this
/// driver that writes to it, and the gate checks every report right before it goes
/// out.
struct Port<I> {
    io: I,
    route: Route,
    gate: Gate,
}

impl<I: HidIo> Port<I> {
    fn send(&mut self, report: &[u8]) -> DeviceResult<()> {
        self.gate.check(report).map_err(DeviceError::Protocol)?;
        match self.route {
            Route::Feature => self.io.send_feature_report(report),
            Route::Output => self.io.send_output_report(report),
        }
        .map_err(classify)
    }

    /// Asks for the reply; `buf[0]` holds the report id.
    fn reply(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
        match self.route {
            Route::Feature => self.io.get_feature_report(buf),
            Route::Output => self
                .io
                .get_input_report_within(buf, Duration::from_millis(500)),
        }
        .map_err(classify)
    }
}

/// `model` names start with the brand.
fn device_info(meta: Meta, model: &str, kind: DeviceKind, firmware: Option<String>) -> DeviceInfo {
    let (vendor, name) = model.split_once(' ').unwrap_or(("Alienware", model));
    DeviceInfo {
        id: meta.id,
        name: name.to_string(),
        vendor: vendor.to_string(),
        kind,
        driver: DRIVER.to_string(),
        location: meta.location,
        serial: meta.serial,
        firmware,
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

/// Which controller an interface is, by the length of its output report.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Found {
    Elc,
    Older(Form),
}

/// Checks an interface's reports before anything is sent to it. Monitors under the
/// same vendor id have 65-byte reports and must never be written to.
fn check_reports(pid: u16, desc: &[u8]) -> Result<Found, String> {
    if ELC_PIDS.contains(&pid) {
        let len = report_len(desc, Kind::Output, 0);
        return if len == Some(ELC_LEN) && report_len(desc, Kind::Input, 0) == len {
            Ok(Found::Elc)
        } else {
            Err(format!("its reports aren't the AW-ELC's {ELC_LEN} bytes"))
        };
    }
    match report_len(desc, Kind::Output, 2) {
        Some(9) => Ok(Found::Older(Form::Nine)),
        Some(12) => Ok(Found::Older(Form::Twelve)),
        _ => Err("it has no output report 02 of 9 or 12 bytes".to_string()),
    }
}

/// The interfaces that may take the lighting reports.
fn lighting(interface: i32) -> bool {
    matches!(interface, 0 | -1)
}

/// Whether a device is one of the controllers, by its real USB ids (also when a
/// device rule matched them).
fn known(info: &hidapi::DeviceInfo) -> bool {
    info.vendor_id() == VID && SUPPORTED.iter().any(|e| e.pid == Some(info.product_id()))
}

/// The collection a device of this driver is named after, its id in the settings,
/// when detection matched `info`: the one [`open`] opens
/// ([`crate::laptop_usb::named_after`]), so a device that couldn't be opened is
/// known by the id it has when it is.
pub(crate) fn named_after(api: &HidApi, info: &hidapi::DeviceInfo) -> hidapi::DeviceInfo {
    if !known(info) {
        return info.clone();
    }
    let pid = info.product_id();
    laptop_usb::named_after(api, info, |i| lighting(i.interface_number()), |desc| check_reports(pid, desc))
}

/// Opens one matched HID interface.
pub fn open(api: &HidApi, info: &hidapi::DeviceInfo, _entry: &'static SupportedDevice) -> Opened {
    (open_controller(api, info), Vec::new())
}

fn open_controller(api: &HidApi, info: &hidapi::DeviceInfo) -> Result<Box<dyn Device>, String> {
    let pid = info.product_id();
    if !known(info) {
        return Err(format!(
            "{:04x}:{pid:04x} is none of the controllers this driver knows",
            info.vendor_id()
        ));
    }
    let (handle, at, found) = laptop_usb::open_lighting(
        api,
        info,
        |i| lighting(i.interface_number()),
        |desc| check_reports(pid, desc),
    )?;
    let io = hid_util::with_input_reports(handle, &at);
    // Every AW-ELC seen has the serial number "00.01".
    let meta = Meta::of(DRIVER, &at, true);
    match found {
        Found::Elc => {
            let route = if cfg!(windows) {
                Route::Output
            } else {
                Route::Feature
            };
            Ok(Box::new(elc::Elc::connect(io, route, meta, elc::TIMING)?))
        }
        Found::Older(form) => {
            let model = maps::older(pid).ok_or("no light map for it")?;
            Ok(Box::new(older::Older::connect(
                io,
                form,
                model,
                meta,
                older::TIMING,
            )?))
        }
    }
}
