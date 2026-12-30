//! Manufacturers' devices for the device search: which HID interfaces, raw USB devices and
//! serial ports the packages in use drive, and opening them.
//!
//! A package takes the whole device: while it is in use, Candela's own HID driver for the
//! same USB ids leaves the device alone (two programs' worth of commands on one device end
//! badly).

use candela_core::Device;
use candela_drivers::{Control, Interface, hid_util};
use super::screen::{Screens, lock};
use candela_maker::device::Found;
use candela_maker::manifest::{By, Product};
use candela_maker::practice::{Practice, file_name};
use candela_maker::wire::{self, Place, connect, serial};
use candela_maker::{Connection, MakerDevice, Package};
use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

/// A package that is installed, on, and allowed to run.
#[derive(Clone, Debug)]
pub struct InUse {
    pub package: Arc<Package>,
    /// Whether its fans and pumps may be driven, and devices that need trust
    /// ([`needs_trust`]).
    pub fans: bool,
    /// Its modules kept crashing.
    pub gave_up: Arc<AtomicBool>,
    /// The screens of its open devices, for the screens' own search.
    pub screens: Screens,
    /// The product whose device gets new firmware now: nothing else opens it.
    pub updating: Option<String>,
}

impl InUse {
    /// The driver name of its devices.
    pub fn driver(&self) -> String {
        candela_maker::driver(&self.package.manifest.maker)
    }

    pub fn same(&self, other: &Self) -> bool {
        self.package.sha256 == other.package.sha256 && self.fans == other.fans && self.updating == other.updating
    }

    /// Whether the device of `driver` that is `product` gets new firmware now.
    pub fn updates(&self, driver: &str, product: &str) -> bool {
        self.updating.as_deref() == Some(product) && self.driver() == driver
    }

    fn opens(&self, p: &Product) -> bool {
        self.may_drive(p) && self.updating.as_deref() != Some(p.id.as_str())
    }

    /// The products it has a module for and may drive, and the one that gets new firmware now,
    /// whatever was switched off meanwhile: no other driver opens that one.
    fn modules(&self) -> impl Iterator<Item = &Product> {
        let updating = |p: &Product| self.updating.as_deref() == Some(p.id.as_str());
        self.package.manifest.products.iter().filter(move |p| p.module.is_some() && (self.may_drive(p) || updating(p)))
    }

    fn may_drive(&self, p: &Product) -> bool {
        self.fans || !needs_trust(p)
    }

    /// Keeps the device's screens where the search for screens finds them.
    fn opened(&self, device: MakerDevice) -> Box<dyn Device> {
        let mut screens = lock(&self.screens);
        screens.retain(|s| s.is_open() && s.device.id != device.info().id);
        screens.extend(device.screens());
        Box::new(device)
    }
}

/// Whether the product is only driven with a verified package, or with experimental drivers
/// on: one that cools ([`cools`]), and one on raw USB or a serial port, where no report
/// descriptor says what the device is.
pub fn needs_trust(p: &Product) -> bool {
    cools(p) || p.every_usb().any(|u| u.by != By::Hid)
}

/// Whether Candela's own drivers know one of the product's ids as a device with fans, a
/// pump or the PC's power. What its package says about messages for them is then only the
/// package's word: one that nobody vouches for could leave it out.
pub fn cools(p: &Product) -> bool {
    own_drivers(p)
        .into_iter()
        .filter_map(candela_drivers::descriptor)
        .any(|d| [Control::Fans, Control::Pump, Control::Power].into_iter().any(|c| d.has(c)))
}

/// Candela's own drivers for the product's ids: lighting, coolers and screens.
pub fn own_drivers(p: &Product) -> Vec<&'static str> {
    let own = candela_drivers::supported_devices().into_iter().filter_map(|e| Some(((e.vid, e.pid?), e.driver)));
    own.chain(candela_lcd::supported_lighting().into_iter().map(|e| ((e.vid, e.pid), e.driver)))
        .chain(candela_lcd::supported_lcds().into_iter().map(|e| ((e.vid, e.pid), e.driver)))
        .chain(candela_lcd::supported_serial_lcds().into_iter().map(|e| ((e.vid, e.pid), e.driver)))
        .filter(|(ids, _)| p.every_usb().any(|u| (u.vid, u.pid) == *ids))
        .map(|(_, driver)| driver)
        .collect()
}

/// Whether the packages have a module for the device with these ids. One in update mode counts:
/// no other driver opens it while it waits for its firmware.
pub fn takes(makers: &[InUse], ids: (u16, u16)) -> bool {
    makers.iter().flat_map(InUse::modules).any(|p| p.every_usb().any(|u| (u.vid, u.pid) == ids))
}

/// Whether they have one for any of the devices with these ids, which work together.
pub fn takes_any(makers: &[InUse], ids: &[(u16, u16)]) -> bool {
    ids.iter().any(|ids| takes(makers, *ids))
}

/// The ids of every device that the packages have a module for.
pub fn taken(makers: &[InUse]) -> Vec<(u16, u16)> {
    makers.iter().flat_map(InUse::modules).flat_map(Product::every_usb).map(|u| (u.vid, u.pid)).collect()
}

/// A device one of the packages drives.
pub struct Claim<'a> {
    /// Its HID interface, or the place of one that has none.
    pub path: String,
    pub ids: (u16, u16),
    pub by: &'a InUse,
    pub product: &'a Product,
    place: Option<Place>,
}

/// What the packages drive that isn't HID: raw USB devices and serial ports. (One that
/// has a HID interface for its package as well is among [`claims`].)
pub fn wired(makers: &[InUse]) -> Vec<Claim<'_>> {
    let all = || {
        makers.iter().flat_map(|by| by.package.manifest.by_wire(false).map(move |(p, u)| (by, p, u))).filter(|(by, p, u)| {
            by.opens(p) && !p.usb.iter().any(|o| o.by == By::Hid && o.id() == u.id())
        })
    };
    wire::places(all().map(|(_, _, u)| u))
        .into_iter()
        .filter_map(|place| {
            let (by, product, _) = all().find(|(_, _, u)| place.fits(u))?;
            Some(Claim { path: place.path.clone(), ids: place.ids, by, product, place: Some(place) })
        })
        .collect()
}

/// What the packages drive of the interfaces in `api`: one for each physical device.
pub fn claims<'a>(makers: &'a [InUse], api: &hidapi::HidApi) -> Vec<Claim<'a>> {
    if makers.is_empty() {
        return Vec::new();
    }
    let infos: Vec<&hidapi::DeviceInfo> = api.device_list().collect();
    let listed: Vec<(String, Interface)> =
        infos.iter().map(|i| (i.path().to_string_lossy().into_owned(), Interface::of(i))).collect();
    let mut taken = HashSet::new();
    let mut out = Vec::new();
    for by in makers {
        for (at, product) in by.package.manifest.driven(&listed) {
            if by.opens(product) && taken.insert(hid_util::physical_key(infos[at])) {
                let ids = (listed[at].1.vid, listed[at].1.pid);
                out.push(Claim { path: listed[at].0.clone(), ids, by, product, place: None });
            }
        }
    }
    out
}

impl Claim<'_> {
    /// Opens the device, found in `api` if it is by HID. `rescue`: for its fans' safe
    /// messages alone, without the module.
    pub fn open(&self, api: Option<&hidapi::HidApi>, rescue: bool) -> Result<Box<dyn Device>, String> {
        let (driver, shared) = (self.by.driver(), self.product.same_serial);
        let (id, serial, io) = match &self.place {
            Some(place) => {
                let u = self.product.usb.iter().find(|u| place.fits(u)).ok_or("it went away")?;
                (place.id(&driver, shared), place.serial.clone(), Connection::new(None, Some(place.open(u)?)))
            }
            None => {
                let api = api.ok_or("USB HID is unavailable")?;
                let info = api.device_list().find(|i| i.path().to_string_lossy() == self.path).ok_or("it went away")?;
                let id = if shared { hid_util::port_id(&driver, info) } else { hid_util::device_id(&driver, info) };
                (id, serial(info), connect(api, info, self.product, rescue)?)
            }
        };
        let found = Found {
            id,
            location: self.path.clone(),
            serial,
            vid: self.ids.0,
            pid: self.ids.1,
            gave_up: Arc::clone(&self.by.gave_up),
        };
        let device = if rescue {
            MakerDevice::for_rescue(&self.by.package, self.product, found, io)?
        } else {
            MakerDevice::open(&self.by.package, self.product, found, io, self.by.fans)?
        };
        Ok(self.by.opened(device))
    }
}

/// Id of a product's practice device.
fn practice_id(by: &InUse, p: &Product) -> String {
    format!("{}:{}{}", by.driver(), p.usb[0].id(), candela_maker::practice::ID)
}

/// The demo's: every product with a module on its practice device, but for those with an
/// id `skip` knows. With what couldn't be opened, and why.
pub fn practice(by: &InUse, skip: &dyn Fn(&str) -> bool) -> Vec<Result<Box<dyn Device>, String>> {
    by.modules()
        .filter(|p| by.opens(p) && !skip(&practice_id(by, p)))
        .map(|p| {
            let found = Found {
                id: practice_id(by, p),
                location: "practice".into(),
                serial: None,
                vid: p.usb[0].vid,
                pid: p.usb[0].pid,
                gave_up: Arc::clone(&by.gave_up),
            };
            let io = Practice::new(by.package.file(&file_name(&p.id)))?;
            let device = MakerDevice::open(&by.package, p, found, io, by.fans)
                .map_err(|e| format!("{} {}: {e}", by.package.manifest.name, p.name))?;
            Ok(by.opened(device))
        })
        .collect()
}
