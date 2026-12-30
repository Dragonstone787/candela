//! The 31 LEDs of the XC7 ELITE LCD CPU block (`1b1c:0c42`): a lighting device of
//! their own that shares the block's screen connection ([`super::link`]), the way
//! the Lian Li AIOs' lighting shares theirs. Nothing is opened until the lighting
//! starts; it joins the screen's connection when the screen holds it.
//!
//! - **Colours** are live only, all 31 LEDs in one report (`02 07 1F` + 31 × RGB,
//!   section 4.3), sent when they change and at least once a second (section 7.3),
//!   never between two pieces of a picture (open question 17). At most 20 frames a
//!   second: a guess, as for the Hydro coolers (open question 15).
//! - **The LED positions** aren't in the description: they are drawn as one ring in
//!   report order (a guess; open question 15).
//! - **At stop** nothing is sent to the LEDs: it isn't known what the block shows
//!   after.
//! - **The liquid temperature** (get-feature 18h) is this device's sensor too, read
//!   at most once a second by whichever of the screen and the LEDs is running.

use super::link::{self, Link};
use super::models::{self, VID};
use super::reports::LED_COUNT;
use super::{VENDOR, open_unit_fresh, unit_paths};
use crate::clock::{Clock, SystemClock};
use crate::drivers::SupportedLighting;
use crate::transport::hid::{physical_key, stable_id};
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceResult, Rgb, SensorKind,
    SensorReading, ZoneInfo, ZoneLayout,
};
use hidapi::HidApi;
use std::sync::Arc;
use std::time::Duration;

/// Driver name used in [`SupportedLighting::driver`] and in device ids.
pub const DRIVER: &str = "corsair_xc7";

/// The XC7 ELITE LCD.
pub const PID: u16 = 0x0C42;

/// The block whose LEDs Candela drives, on the screen's interface 0.
pub const SUPPORTED: &[SupportedLighting] = &[SupportedLighting {
    driver: DRIVER,
    vendor: VENDOR,
    name: "XC7 ELITE LCD lighting",
    vid: VID,
    pid: PID,
    usb_bulk: false,
    hid_interface: Some(0),
    experimental: true,
}];

const MAX_FPS: f32 = 20.0;
/// The service sends the colours again after half of this without a change.
const KEEPALIVE: Duration = Duration::from_secs(1);

type Connector = Box<dyn Fn() -> DeviceResult<Link> + Send>;
type Peek = Box<dyn Fn() -> Option<Link> + Send>;

/// The XC7's LEDs.
pub struct Xc7Lighting {
    info: DeviceInfo,
    zones: Vec<ZoneInfo>,
    /// Opens the block's connection, or joins the screen's.
    connect: Connector,
    /// The connection if the screen holds it, for the liquid temperature while the
    /// LEDs are stopped.
    peek: Peek,
    /// The product's name, for the sensor.
    product: &'static str,
    link: Option<Link>,
    /// The colours last sent, sent again by the keepalive.
    last: Vec<Rgb>,
}

impl Xc7Lighting {
    fn new(info: DeviceInfo, product: &'static str, connect: Connector, peek: Peek) -> Self {
        Self {
            info,
            zones: vec![ZoneInfo::new("LEDs", LED_COUNT, ZoneLayout::Ring)],
            connect,
            peek,
            product,
            link: None,
            last: Vec::new(),
        }
    }
}

impl Device for Xc7Lighting {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities::live(MAX_FPS)
            .with_keepalive(KEEPALIVE)
            .with_note("Experimental: not yet tested on real hardware.")
            .with_note(
                "Where each LED sits isn't known yet: they are drawn as one ring, in the order \
                 the block takes them.",
            )
            .with_note(
                "Shares the USB connection with the block's screen: colours wait while a picture \
                 is being sent.",
            )
            .with_note("When Candela stops, nothing more is sent to the LEDs.")
    }

    fn start(&mut self) -> DeviceResult<()> {
        if self.link.is_none() {
            self.link = Some((self.connect)()?);
        }
        Ok(())
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        let link = self
            .link
            .as_ref()
            .ok_or_else(|| DeviceError::Protocol("not started".into()))?;
        link.send_leds(colors)?;
        self.last.clear();
        self.last.extend_from_slice(colors);
        link.poll_liquid()
    }

    /// The colours again (section 7.3: at least once a second).
    fn keepalive(&mut self) -> DeviceResult<()> {
        let Some(link) = &self.link else {
            return Ok(());
        };
        if !self.last.is_empty() {
            link.send_leds(&self.last)?;
        }
        link.poll_liquid()
    }

    /// The liquid temperature as last read, by the LEDs or the screen; no I/O here.
    fn sensor_readings(&mut self) -> Vec<SensorReading> {
        let link = self.link.clone().or_else(|| (self.peek)());
        let Some(celsius) = link.and_then(|l| l.liquid()) else {
            return Vec::new();
        };
        vec![SensorReading::new(
            format!("{}/liquid", self.info.id),
            self.product,
            SensorKind::Temperature,
            "Liquid",
            f64::from(celsius),
        )]
    }

    /// Nothing is sent: it isn't known what the block shows after (section 7.3).
    /// The connection closes when the screen lets go of it too.
    fn stop(&mut self) -> DeviceResult<()> {
        self.link = None;
        self.last.clear();
        Ok(())
    }
}

/// The lighting device for one matched HID interface. Nothing is opened here: the
/// device opens (or joins) the block's connection when it starts.
pub fn open(
    api: &HidApi,
    info: &hidapi::DeviceInfo,
    entry: &'static SupportedLighting,
) -> DeviceResult<Box<dyn Device>> {
    let model = models::find(entry.pid)
        .filter(|m| entry.vid == VID && m.variant.is_xc7())
        .ok_or_else(|| {
            DeviceError::Unsupported(format!(
                "no XC7 LEDs on {:04x}:{:04x}",
                entry.vid, entry.pid
            ))
        })?;
    let serial = info
        .serial_number()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let device_info = DeviceInfo {
        id: stable_id(DRIVER, info),
        name: entry.name.to_string(),
        vendor: entry.vendor.to_string(),
        kind: DeviceKind::Cooler,
        driver: DRIVER.to_string(),
        location: info.path().to_string_lossy().into_owned(),
        serial,
        firmware: None,
        product: None,
    };
    let key = physical_key(info);
    let peek_key = key.clone();
    let paths = unit_paths(api, info, |d| entry.matches_hid(d));
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    let connect: Connector = Box::new(move || {
        link::connect(&key, model, Arc::clone(&clock), || open_unit_fresh(&paths))
    });
    let peek: Peek = Box::new(move || link::existing(&peek_key));
    Ok(Box::new(Xc7Lighting::new(
        device_info,
        model.name,
        connect,
        peek,
    )))
}

#[cfg(test)]
pub(super) fn for_tests(info: DeviceInfo, connect: Connector, peek: Peek) -> Xc7Lighting {
    Xc7Lighting::new(info, "XC7 ELITE LCD", connect, peek)
}
