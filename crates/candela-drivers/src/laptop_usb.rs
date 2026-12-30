//! What the drivers of lighting built into laptops share: finding the one
//! collection of a USB device that takes the lighting reports, and leaving a device
//! that speaks HID LampArray to [`crate::hid_lamparray`].
//!
//! These makers build one USB id into many models, some of them with a LampArray
//! collection. Their drivers therefore don't claim their ids from the LampArray
//! driver ([`crate::claimed`]), and open nothing on a device that has one.

use crate::hid_lamparray::descriptor::{self, Kind};
use crate::hid_util::{self, HidHandle};
use hidapi::HidApi;
use std::collections::BTreeSet;

/// The drivers that leave a device with a LampArray collection to the LampArray
/// driver, under whatever of their USB ids it comes: the laptops' own lighting, and
/// the Omen 30L's, which opens the same way.
pub(crate) const LEAVE_LAMP_ARRAYS: &[&str] = &[
    crate::alienfx::DRIVER,
    crate::aorus_laptop::DRIVER,
    crate::asus_laptop_keyboard::DRIVER,
    crate::ite_laptop::DRIVER,
    crate::lenovo_legion::DRIVER,
    crate::acer_nitro::DRIVER,
    crate::hp_omen_30l::DRIVER,
];

/// The top-level LampArray collection: usage page and usage.
const LAMP_ARRAY: (u16, u16) = (0x59, 0x01);

/// The longest report descriptor read (HID's limit).
const DESCRIPTOR_MAX: usize = 4096;

/// Where a device was found.
pub(crate) struct Meta {
    pub id: String,
    pub location: String,
    pub serial: Option<String>,
}

impl Meta {
    /// With an id from the serial number, or from the USB port for controllers
    /// whose units all report the same one.
    pub(crate) fn of(driver: &str, info: &hidapi::DeviceInfo, by_port: bool) -> Self {
        Self {
            id: if by_port {
                hid_util::port_id(driver, info)
            } else {
                hid_util::device_id(driver, info)
            },
            location: info.path().to_string_lossy().into_owned(),
            serial: info
                .serial_number()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(String::from),
        }
    }
}

/// Every listed interface of the same USB device as `info`.
fn same_device<'a>(
    api: &'a HidApi,
    info: &hidapi::DeviceInfo,
) -> impl Iterator<Item = &'a hidapi::DeviceInfo> + use<'a> {
    let ids = (info.vendor_id(), info.product_id());
    let key = hid_util::physical_key(info);
    api.device_list()
        .filter(move |i| (i.vendor_id(), i.product_id()) == ids && hid_util::physical_key(i) == key)
}

/// Whether one of a device's collections (usage page, usage) is a LampArray.
fn has_lamp_array(collections: impl IntoIterator<Item = (u16, u16)>) -> bool {
    collections.into_iter().any(|c| c == LAMP_ARRAY)
}

/// The length of report `id` of one kind in bytes, its id included (also for a
/// device without report ids, `id` 0, whose buffers start with a 0).
pub(crate) fn report_len(desc: &[u8], kind: Kind, id: u8) -> Option<usize> {
    let bits = descriptor::parse(desc)
        .ok()?
        .iter()
        .filter(|f| f.kind == kind && f.report == id)
        .map(|f| f.end())
        .max()?;
    Some(bits.div_ceil(8) as usize + 1)
}

/// Opens the interface of `info`'s device that `may` allows and whose report
/// descriptor `fits` accepts, with what `fits` gave. Windows lists every collection
/// on its own and Linux every interface, so the one that matched by its ids may not
/// be the lighting; nothing is sent to find out. A device that speaks LampArray is
/// refused.
pub(crate) fn open_lighting<T>(
    api: &HidApi,
    info: &hidapi::DeviceInfo,
    may: impl Fn(&hidapi::DeviceInfo) -> bool,
    fits: impl Fn(&[u8]) -> Result<T, String>,
) -> Result<(HidHandle, hidapi::DeviceInfo, T), String> {
    if has_lamp_array(same_device(api, info).map(|i| (i.usage_page(), i.usage()))) {
        return Err(
            "it speaks HID LampArray (Windows Dynamic Lighting): the HID LampArray module \
             lights it"
                .to_string(),
        );
    }
    choose(api, info, may, fits).map_err(|why| format!("{why}; Candela sends nothing to it"))
}

/// The collection of `info`'s device that [`open_lighting`] opens, chosen the same
/// way (report descriptors are read, nothing is sent), or `info` when none fits: a
/// driver that opens with it names the device after that collection, and detection
/// gives the settings its ids ([`crate::Detected::ids`]).
pub(crate) fn named_after<T>(
    api: &HidApi,
    info: &hidapi::DeviceInfo,
    may: impl Fn(&hidapi::DeviceInfo) -> bool,
    fits: impl Fn(&[u8]) -> Result<T, String>,
) -> hidapi::DeviceInfo {
    choose(api, info, may, fits).map_or_else(|_| info.clone(), |(_, found, _)| found)
}

/// The first of `info`'s device's collections, in list order, that `may` allows and
/// whose report descriptor `fits` accepts, opened, with what `fits` gave; else why
/// none did.
fn choose<T>(
    api: &HidApi,
    info: &hidapi::DeviceInfo,
    may: impl Fn(&hidapi::DeviceInfo) -> bool,
    fits: impl Fn(&[u8]) -> Result<T, String>,
) -> Result<(HidHandle, hidapi::DeviceInfo, T), String> {
    let listed: Vec<&hidapi::DeviceInfo> = same_device(api, info).collect();
    let mut tried = BTreeSet::new();
    let (at, (handle, t)) = first_fit(
        &listed,
        |i| may(i) && tried.insert(i.path().to_owned()),
        |i| {
            let handle = hid_util::open_device(api, i)?;
            let mut desc = vec![0u8; DESCRIPTOR_MAX];
            let fit = match handle.get_report_descriptor(&mut desc) {
                Ok(n) => fits(&desc[..n]),
                Err(e) => Err(format!("reading its report descriptor failed: {e}")),
            };
            fit.map(|t| (handle, t))
        },
    )?;
    Ok((handle, listed[at].clone(), t))
}

/// The place in `listed` of the first collection that `may` allows and `fits` takes,
/// with what `fits` gave; else the last reason one didn't fit.
pub(crate) fn first_fit<C, T>(
    listed: &[C],
    mut may: impl FnMut(&C) -> bool,
    mut fits: impl FnMut(&C) -> Result<T, String>,
) -> Result<(usize, T), String> {
    let mut why = "no collection of it takes the lighting reports".to_string();
    for (at, c) in listed.iter().enumerate() {
        if !may(c) {
            continue;
        }
        match fits(c) {
            Ok(t) => return Ok((at, t)),
            Err(e) => why = e,
        }
    }
    Err(why)
}

/// [`open_lighting`] for a device of which only one collection may fit: when a
/// second one fits too, nothing is opened, as nothing tells which of them takes the
/// lighting. Nothing is sent to find out.
pub(crate) fn open_only_lighting<T>(
    api: &HidApi,
    info: &hidapi::DeviceInfo,
    may: impl Fn(&hidapi::DeviceInfo) -> bool,
    fits: impl Fn(&[u8]) -> Result<T, String>,
) -> Result<(HidHandle, hidapi::DeviceInfo, T), String> {
    let first = open_lighting(api, info, &may, &fits)?;
    let other = |i: &hidapi::DeviceInfo| may(i) && i.path() != first.1.path();
    match open_lighting(api, info, other, &fits) {
        Ok((_, second, _)) => Err(format!(
            "two of its collections take the lighting reports ({} and {}), and nothing tells \
             which one is meant; Candela sends nothing to it",
            first.1.path().to_string_lossy(),
            second.path().to_string_lossy()
        )),
        Err(_) => Ok(first),
    }
}

/// Why a report was refused, with its first bytes.
pub(crate) fn refused(report: &[u8], why: &str) -> String {
    let head: Vec<String> = report.iter().take(8).map(|b| format!("{b:02X}")).collect();
    format!(
        "not on the allow-list ({why}): {}… ({} bytes)",
        head.join(" "),
        report.len()
    )
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A vendor collection with one report of `payload` bytes.
    pub(crate) fn descriptor(kind: Kind, id: Option<u8>, payload: u16) -> Vec<u8> {
        let mut d = vec![0x06, 0x89, 0xFF, 0x09, 0x07, 0xA1, 0x01];
        if let Some(id) = id {
            d.extend([0x85, id]);
        }
        let [lo, hi] = payload.to_le_bytes();
        let main = match kind {
            Kind::Input => 0x81,
            Kind::Output => 0x91,
            Kind::Feature => 0xB1,
        };
        d.extend([
            0x09, 0x02, 0x15, 0x00, 0x26, 0xFF, 0x00, 0x75, 0x08, 0x96, lo, hi, main, 0x02, 0xC0,
        ]);
        d
    }

    /// One collection as the system lists it, for the tests of the collection a
    /// driver names a device after ([`named_after`]). Without a serial number its id
    /// follows the path on Windows, which lists each collection on its own, and the
    /// interface on Linux, whose collections of one interface share its node.
    pub(crate) struct Listed {
        pub iface: i32,
        pub page: u16,
        pub usage: u16,
        pub path: &'static str,
        /// What reading its report descriptor gives: on Windows the collection's, on
        /// Linux the whole interface's.
        pub desc: Vec<u8>,
    }

    /// Among `listed`, the collection detection matches for `vid`:`pid` (the first
    /// one an entry of `driver` matches, as `crate::plan` takes it), and the one the
    /// driver opens and names the device after (`choose`'s: the first that `may`
    /// allows and whose descriptor `fits` takes).
    pub(crate) fn matched_and_named<T>(
        driver: &str,
        (vid, pid): (u16, u16),
        listed: &[Listed],
        may: impl Fn(&Listed) -> bool,
        fits: impl Fn(&[u8]) -> Result<T, String>,
    ) -> (usize, usize) {
        let matcher = crate::Matcher::new(&[]);
        let matched = listed
            .iter()
            .position(|l| {
                let iface = crate::Interface::new(vid, pid, l.iface, l.page, l.usage, l.path);
                matcher.find(&iface).is_some_and(|m| m.open_as.driver == driver)
            })
            .expect("detection matches one of them");
        let (named, _) = first_fit(listed, |l| may(l), |l| fits(&l.desc)).expect("one of them fits");
        assert!(crate::NAMED_AFTER.iter().any(|(d, _)| *d == driver), "{driver}");
        (matched, named)
    }

    #[test]
    fn the_first_collection_that_may_and_fits_is_chosen() {
        let listed = [(true, false), (false, true), (true, true), (true, true)];
        let fits = |&(_, f): &(bool, bool)| if f { Ok(()) } else { Err("no".to_string()) };
        assert_eq!(first_fit(&listed, |&(m, _)| m, fits), Ok((2, ())));
        assert_eq!(first_fit(&listed[..2], |&(m, _)| m, fits), Err("no".to_string()));
        assert!(first_fit(&listed, |_| false, fits).unwrap_err().contains("no collection"));
    }

    /// A packet of a protocol description: its hex bytes, padded with zeros to `len`.
    pub(crate) fn packet(hex: &str, len: usize) -> Vec<u8> {
        let mut out: Vec<u8> = hex
            .split_whitespace()
            .map(|b| u8::from_str_radix(b, 16).unwrap())
            .collect();
        assert!(out.len() <= len, "{hex}");
        out.resize(len, 0);
        out
    }

    #[test]
    fn report_lengths_count_the_report_id() {
        let with_id = descriptor(Kind::Feature, Some(7), 959);
        assert_eq!(report_len(&with_id, Kind::Feature, 7), Some(960));
        assert_eq!(report_len(&with_id, Kind::Output, 7), None);
        assert_eq!(report_len(&with_id, Kind::Feature, 6), None);
        let without = descriptor(Kind::Output, None, 33);
        assert_eq!(report_len(&without, Kind::Output, 0), Some(34));
    }

    #[test]
    fn a_lamp_array_among_the_collections_is_seen() {
        assert!(has_lamp_array([(0xFF31, 0x76), (0x59, 0x01)]));
        assert!(!has_lamp_array([
            (0xFF31, 0x76),
            (0x01, 0x06),
            (0x59, 0x02)
        ]));
    }

    /// The LampArray collection of one of these devices goes to the LampArray
    /// driver, the lighting collection to the maker's.
    #[test]
    fn ids_of_these_drivers_stay_open_to_the_lamp_array_driver() {
        let matcher = crate::Matcher::new(&[]);
        for driver in LEAVE_LAMP_ARRAYS {
            let own: Vec<_> = crate::supported_devices()
                .into_iter()
                .filter(|e| e.driver == *driver)
                .collect();
            assert!(!own.is_empty(), "{driver}");
            for e in own {
                let pid = e.pid.expect("exact USB ids");
                assert!(!crate::claimed(e.vid, pid, &[]), "{:04x}:{pid:04x}", e.vid);
                let on = |page, usage| {
                    let number = e.interface.unwrap_or(0);
                    crate::Interface::new(e.vid, pid, number, page, usage, "/dev/hidraw1")
                };
                // Also where the entry names no usage page (controllers nobody
                // recorded one for, the Omen 30L): changed with the review of
                // 2026-12-24, when such an entry took the LampArray collection too,
                // and its `open` refused the device, so nobody lit it.
                let lamps = matcher.find(&on(0x59, 1)).unwrap();
                assert_eq!(lamps.entry.driver, crate::hid_lamparray::DRIVER, "{:04x}:{pid:04x}", e.vid);
                let page = e.usage_page.unwrap_or(0xFF00);
                let lights = matcher.find(&on(page, e.usage.unwrap_or(1))).unwrap();
                assert_eq!(lights.entry.driver, *driver, "{:04x}:{pid:04x}", e.vid);
            }
        }
    }
}
