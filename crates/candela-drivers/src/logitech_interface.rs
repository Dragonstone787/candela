//! Which protocol a Logitech headset interface speaks, HID++ 2.0 or Centurion,
//! decided from what the interface declares before anything is sent, and never by
//! probing.
//!
//! Shared by [`crate::logitech_hidpp`] (its headsets) and
//! [`crate::logitech_centurion`]. Section 2 of `docs/protocols/logitech-headsets.md`
//! and section 2 of `docs/protocols/logitech-centurion.md` give the same rule from
//! both sides:
//!
//! - HID++: a collection on usage page 0xFF43, usage 0x0202, declaring report 0x11
//!   as input and output, 20 bytes with the id.
//! - Centurion: a collection on usage page 0xFFA0, usage 0x0001, declaring report
//!   0x51 (PRO X 2 LIGHTSPEED) or 0x50 (later models) as input and output, 64 bytes
//!   with the id.
//! - An interface that shows traces of both gets nothing from either driver: no
//!   device with both has been seen, and neither driver guesses.
//!
//! What counts as the interface: its report descriptor (on Linux the hidraw node's,
//! which covers every collection of the interface) and the usage pages of the
//! interface's other top-level collections (on Windows each is a device of its own,
//! and the descriptor read from one handle covers that collection only). On
//! Windows a sibling collection is judged by its usage page alone: its descriptor
//! isn't read, so a report 0x50, 0x51, 0x10 or 0x11 declared there under another
//! page would go unseen. No source shows such a collection.

use crate::hid_lamparray::descriptor::{self, APPLICATION, Kind};

/// The HID++ collection of a headset (rule H).
pub(crate) const HIDPP_PAGE: u16 = 0xFF43;
pub(crate) const HIDPP_USAGE: u16 = 0x0202;
/// HID++ report ids: short (receivers) and long.
pub(crate) const HIDPP_SHORT: u8 = 0x10;
pub(crate) const HIDPP_LONG: u8 = 0x11;
/// A HID++ long report with its id.
pub(crate) const HIDPP_LONG_LEN: usize = 20;
/// The Centurion collection.
pub(crate) const CENTURION_PAGE: u16 = 0xFFA0;
pub(crate) const CENTURION_USAGE: u16 = 0x0001;
/// Centurion report ids: variant A (PRO X 2 LIGHTSPEED) and variant B.
pub(crate) const CENTURION_A: u8 = 0x51;
pub(crate) const CENTURION_B: u8 = 0x50;
/// A Centurion report with its id.
pub(crate) const CENTURION_LEN: usize = 64;

/// One report the descriptor declares, inside one top-level collection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Report {
    /// The top-level collection's usage, page in the high 16 bits.
    top: u32,
    id: u8,
    kind: Kind,
    /// Its length in bytes, the report id included.
    len: usize,
}

/// What one HID interface declares.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Interface {
    reports: Vec<Report>,
    /// Usage pages of the interface's top-level collections: those in the
    /// descriptor and those of the sibling collections.
    pages: Vec<u16>,
}

impl Interface {
    /// From a report descriptor and the usage pages of the interface's other
    /// collections.
    pub(crate) fn read(desc: &[u8], siblings: &[u16]) -> Result<Self, String> {
        let fields = descriptor::parse(desc).map_err(|e| format!("its report descriptor: {e}"))?;
        let mut out = Self::default();
        for f in &fields {
            let Some(top) = f.collections.first().filter(|c| c.kind == APPLICATION) else {
                continue;
            };
            let page = (top.usage >> 16) as u16;
            if !out.pages.contains(&page) {
                out.pages.push(page);
            }
            let with_id = usize::from(f.report != 0);
            let len = (f.end() as usize).div_ceil(8) + with_id;
            match out
                .reports
                .iter_mut()
                .find(|r| r.top == top.usage && r.id == f.report && r.kind == f.kind)
            {
                Some(r) => r.len = r.len.max(len),
                None => out.reports.push(Report {
                    top: top.usage,
                    id: f.report,
                    kind: f.kind,
                    len,
                }),
            }
        }
        for &page in siblings {
            if !out.pages.contains(&page) {
                out.pages.push(page);
            }
        }
        Ok(out)
    }

    /// Whether the collection `page`/`usage` declares report `id` as both input and
    /// output, each exactly `len` bytes with the id.
    fn declares(&self, page: u16, usage: u16, id: u8, len: usize) -> bool {
        let top = (u32::from(page) << 16) | u32::from(usage);
        let of = |kind: Kind| {
            self.reports
                .iter()
                .find(|r| r.top == top && r.id == id && r.kind == kind)
                .map(|r| r.len)
        };
        of(Kind::Input) == Some(len) && of(Kind::Output) == Some(len)
    }

    /// Whether any collection declares report `id`, of any kind.
    fn has_report(&self, id: u8) -> bool {
        self.reports.iter().any(|r| r.id == id)
    }

    /// Rule H's collection: FF43/0202 with report 0x11, 20 bytes, in and out.
    pub(crate) fn hidpp(&self) -> bool {
        self.declares(HIDPP_PAGE, HIDPP_USAGE, HIDPP_LONG, HIDPP_LONG_LEN)
    }

    /// The Centurion collection with report `id`, 64 bytes, in and out.
    pub(crate) fn centurion(&self, id: u8) -> bool {
        self.declares(CENTURION_PAGE, CENTURION_USAGE, id, CENTURION_LEN)
    }

    /// Anything of HID++: a collection on page 0xFF43, or report 0x10 or 0x11.
    pub(crate) fn hidpp_traces(&self) -> bool {
        self.pages.contains(&HIDPP_PAGE)
            || self.has_report(HIDPP_SHORT)
            || self.has_report(HIDPP_LONG)
    }

    /// Anything of Centurion: a collection on page 0xFFA0, or report 0x50 or 0x51.
    pub(crate) fn centurion_traces(&self) -> bool {
        self.pages.contains(&CENTURION_PAGE)
            || self.has_report(CENTURION_A)
            || self.has_report(CENTURION_B)
    }
}

/// Whether the HID++ driver may talk to this headset interface
/// (`logitech-headsets.md`, section 2, rules 1 and 2).
pub(crate) fn hidpp_headset(i: &Interface) -> Result<(), String> {
    if i.centurion_traces() {
        return Err(
            "its interface also carries the Centurion protocol (usage page 0xFFA0 or \
                    report 0x50/0x51): no HID++ is sent to it"
                .into(),
        );
    }
    if !i.hidpp() {
        return Err(
            "its interface has no HID++ collection (usage page 0xFF43, usage 0x0202, \
                    report 0x11 of 20 bytes in and out)"
                .into(),
        );
    }
    Ok(())
}

/// Whether the Centurion driver may talk to this interface with report `id`
/// (`logitech-centurion.md`, section 2, rules 2 and 3).
pub(crate) fn centurion_headset(i: &Interface, id: u8) -> Result<(), String> {
    if i.hidpp_traces() {
        return Err(
            "its interface also carries HID++ (usage page 0xFF43 or report \
                    0x10/0x11): nothing is sent to it"
                .into(),
        );
    }
    if !i.centurion(id) {
        return Err(format!(
            "its interface has no Centurion collection (usage page 0xFFA0, usage 0x0001, \
             report {id:#04x} of 64 bytes in and out)"
        ));
    }
    Ok(())
}

/// Longest report descriptor read.
const DESCRIPTOR_MAX: usize = 4096;

/// What the opened interface declares: its descriptor, read from the open handle,
/// and the usage pages of its sibling collections in hidapi's list.
pub(crate) fn examine(
    api: &hidapi::HidApi,
    info: &hidapi::DeviceInfo,
    dev: &crate::hid_util::HidHandle,
) -> Result<Interface, String> {
    let mut desc = vec![0u8; DESCRIPTOR_MAX];
    let n = dev
        .get_report_descriptor(&mut desc)
        .map_err(|e| format!("reading its report descriptor: {e}"))?;
    desc.truncate(n);
    let key = crate::hid_util::physical_key(info);
    let siblings: Vec<u16> = api
        .device_list()
        .filter(|d| {
            d.vendor_id() == info.vendor_id()
                && d.product_id() == info.product_id()
                && d.interface_number() == info.interface_number()
                && crate::hid_util::physical_key(d) == key
        })
        .map(|d| d.usage_page())
        .collect();
    Interface::read(&desc, &siblings)
}

/// Hand-written report descriptors for the tests of both drivers.
#[cfg(test)]
pub(crate) mod fixtures {
    /// A top-level application collection `page`/`usage` declaring, for each
    /// `(id, input, output)`, an input and an output report of that many bytes after
    /// the id (0: none of that kind).
    pub(crate) fn collection(page: u16, usage: u16, reports: &[(u8, u8, u8)]) -> Vec<u8> {
        let [pl, ph] = page.to_le_bytes();
        let [ul, uh] = usage.to_le_bytes();
        let mut d = vec![0x06, pl, ph, 0x0A, ul, uh, 0xA1, 0x01];
        for &(id, input, output) in reports {
            d.extend_from_slice(&[0x85, id, 0x75, 0x08, 0x15, 0x00, 0x26, 0xFF, 0x00]);
            if input > 0 {
                d.extend_from_slice(&[0x95, input, 0x09, 0x01, 0x81, 0x00]);
            }
            if output > 0 {
                d.extend_from_slice(&[0x95, output, 0x09, 0x01, 0x91, 0x00]);
            }
        }
        d.push(0xC0);
        d
    }

    /// Consumer control, as on interface 3 of both kinds.
    pub(crate) fn consumer() -> Vec<u8> {
        collection(0x000C, 0x0001, &[(0x01, 2, 0)])
    }

    /// Rule H's collection: report 0x11, 19 bytes after the id, in and out.
    pub(crate) fn hidpp() -> Vec<u8> {
        collection(0xFF43, 0x0202, &[(0x11, 19, 19)])
    }

    /// The Centurion collection with report `id`, 63 bytes after the id.
    pub(crate) fn centurion(id: u8) -> Vec<u8> {
        collection(0xFFA0, 0x0001, &[(id, 63, 63)])
    }

    /// Interface 3 of a HID++ headset, as the Linux hidraw node shows it: consumer
    /// control, the HID++ collection and a second vendor collection.
    pub(crate) fn hidpp_interface() -> Vec<u8> {
        [
            consumer(),
            hidpp(),
            collection(0xFF00, 0x0001, &[(0x10, 6, 6)]),
        ]
        .concat()
    }

    /// Interface 3 of a Centurion headset: consumer control, the 0xFF13 collection
    /// and the Centurion one.
    pub(crate) fn centurion_interface(id: u8) -> Vec<u8> {
        [
            consumer(),
            collection(0xFF13, 0x0001, &[(0x02, 63, 63)]),
            centurion(id),
        ]
        .concat()
    }
}

#[cfg(test)]
mod tests {
    use super::fixtures::*;
    use super::*;

    fn read(desc: &[u8], siblings: &[u16]) -> Interface {
        Interface::read(desc, siblings).expect("descriptor")
    }

    #[test]
    fn a_hidpp_headset_interface_is_hidpp_only() {
        let i = read(&hidpp_interface(), &[]);
        assert!(i.hidpp());
        assert!(hidpp_headset(&i).is_ok());
        assert!(centurion_headset(&i, CENTURION_A).is_err());
        assert!(centurion_headset(&i, CENTURION_B).is_err());
    }

    #[test]
    fn a_centurion_interface_is_centurion_only() {
        for id in [CENTURION_A, CENTURION_B] {
            let i = read(&centurion_interface(id), &[]);
            assert!(i.centurion(id));
            assert!(centurion_headset(&i, id).is_ok());
            assert!(
                hidpp_headset(&i).is_err(),
                "HID++ must leave {id:#04x} alone"
            );
        }
    }

    #[test]
    fn the_wrong_centurion_report_id_is_refused() {
        let i = read(&centurion_interface(CENTURION_B), &[]);
        assert!(centurion_headset(&i, CENTURION_A).is_err());
    }

    #[test]
    fn an_interface_with_both_gets_nothing_from_either() {
        let both = [consumer(), hidpp(), centurion(CENTURION_B)].concat();
        let i = read(&both, &[]);
        assert!(hidpp_headset(&i).is_err());
        assert!(centurion_headset(&i, CENTURION_B).is_err());
        // A Centurion report id inside another collection is a trace too.
        let stray = [hidpp(), collection(0xFF00, 0x0001, &[(0x51, 63, 63)])].concat();
        assert!(hidpp_headset(&read(&stray, &[])).is_err());
        let stray = [
            centurion(CENTURION_B),
            collection(0xFF00, 0x0001, &[(0x10, 6, 6)]),
        ]
        .concat();
        assert!(centurion_headset(&read(&stray, &[]), CENTURION_B).is_err());
    }

    #[test]
    fn sibling_collections_count_on_windows() {
        // Windows: the HID++ collection's own descriptor, with an FFA0 sibling.
        let i = read(&hidpp(), &[0x000C, CENTURION_PAGE]);
        assert!(hidpp_headset(&i).is_err());
        // The Centurion collection's own descriptor, with an FF43 sibling.
        let i = read(&centurion(CENTURION_B), &[0x000C, 0xFF13, HIDPP_PAGE]);
        assert!(centurion_headset(&i, CENTURION_B).is_err());
        // The usual siblings change nothing.
        assert!(hidpp_headset(&read(&hidpp(), &[0x000C, 0xFF00])).is_ok());
        assert!(
            centurion_headset(
                &read(&centurion(CENTURION_B), &[0x000C, 0xFF13]),
                CENTURION_B
            )
            .is_ok()
        );
    }

    #[test]
    fn report_lengths_must_match_exactly() {
        // 0x11 of 64 bytes, or input only, isn't rule H's collection.
        let long = collection(0xFF43, 0x0202, &[(0x11, 63, 63)]);
        assert!(hidpp_headset(&read(&long, &[])).is_err());
        let input_only = collection(0xFF43, 0x0202, &[(0x11, 19, 0)]);
        assert!(hidpp_headset(&read(&input_only, &[])).is_err());
        // The right report on the wrong usage.
        let short_usage = collection(0xFF43, 0x0201, &[(0x11, 19, 19)]);
        assert!(hidpp_headset(&read(&short_usage, &[])).is_err());
        // Centurion: 20 bytes isn't 64.
        let small = collection(0xFFA0, 0x0001, &[(0x50, 19, 19)]);
        assert!(centurion_headset(&read(&small, &[]), CENTURION_B).is_err());
        // The right report on another page.
        let elsewhere = collection(0xFF13, 0x0001, &[(0x50, 63, 63)]);
        assert!(centurion_headset(&read(&elsewhere, &[]), CENTURION_B).is_err());
    }

    #[test]
    fn an_unreadable_descriptor_is_an_error() {
        assert!(Interface::read(&[0x06, 0x43], &[]).is_err());
    }
}
