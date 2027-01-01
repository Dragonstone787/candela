//! The privacy filter. Always on; a capture can't be made without it.
//!
//! - Only the selected devices are kept. Everything else on the bus is dropped in
//!   memory as it arrives and never written ([`crate::session`] does this part).
//! - Keyboards, keypads, mice and other pointing devices don't give away what was
//!   typed or how the pointer moved: their interrupt and bulk IN data is dropped.
//!   A device counts as one when one of its interfaces is a boot keyboard or mouse
//!   (class 3, subclass 1, protocol 1 or 2), or one of its HID top-level
//!   collections is a keyboard, keypad, mouse or pointer (Generic Desktop page),
//!   or anything on the Digitizer page (pens, touch screens, touch pads). So do
//!   card readers, bar code scanners and security keys that speak HID (usage pages
//!   8E, 8C and F1D0): what they read stays out too.
//!   From such a device only this IN data is kept:
//!   - non-HID vendor interfaces (class 0xFF);
//!   - HID input reports that belong to vendor-defined collections (usage page
//!     0xFF00 and up): the whole interface when all its collections are
//!     vendor-defined, else by report id when the report descriptor is known.
//!
//!   The maker's own channel is where settings travel, so it is kept. Some
//!   keyboards also send key state there, which can't be told from a reply: on a
//!   device with a keyboard or keypad interface, what comes in on it is kept with
//!   its bytes set to zero, so only its length shows, unless the user asked to
//!   keep the keyboard's answers (`Meta::keep_keyboard_answers`).
//! - Kept from every device: control transfers (SET_REPORT, GET_REPORT, feature
//!   reports, descriptors, vendor requests) and all OUT data. Two replies are
//!   kept with their bytes set to zero ([`blank`]), so the request and its
//!   length still show:
//!   - an input report read over control (GET_REPORT of type Input), by the rule
//!     for input reports above: it is the same report by another way;
//!   - the serial number: the reply to GET_DESCRIPTOR(string) for the index the
//!     device descriptor names as `iSerialNumber`, and for every string but the
//!     language list when the device descriptor isn't known.
//! - Never kept, from any device: isochronous streams and the data of audio,
//!   video, image, printer, mass-storage, smart-card, healthcare and wireless
//!   controller (Bluetooth) interfaces. They don't carry settings, and they can
//!   carry a microphone, a camera, documents, PINs, or a Bluetooth keyboard.
//! - IN data of a device whose descriptors are unknown (an imported file without
//!   them) is dropped too, as it can't be told apart from a keyboard's.
//!
//! What was dropped is counted by reason ([`crate::format::Dropped`]).

use crate::assemble::Done;
use crate::event::Transfer;
use crate::format::{CaptureDevice, Interface};
use crate::{hid, usb};

/// Why a transfer was dropped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    /// Keyboard or mouse input.
    Input,
    /// Input of a device Candela knows too little about.
    UnknownInput,
    /// Audio, video, storage and the like.
    Media,
}

/// The filter's verdict on one transfer of a selected device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Keep,
    Drop(Reason),
}

/// Interface classes whose data is never kept.
fn media_class(class: u8) -> bool {
    matches!(
        class,
        usb::CLASS_AUDIO
            | usb::CLASS_IMAGE
            | usb::CLASS_PRINTER
            | usb::CLASS_MASS_STORAGE
            | usb::CLASS_SMART_CARD
            | usb::CLASS_VIDEO
            | usb::CLASS_HEALTHCARE
            | usb::CLASS_AUDIO_VIDEO
            | usb::CLASS_WIRELESS
    )
}

/// Whether an interface is a keyboard, mouse or other pointing device.
pub fn private_interface(i: &Interface) -> bool {
    (i.class == usb::CLASS_HID && i.subclass == 1 && matches!(i.protocol, 1 | 2))
        || i.collections.iter().any(hid::is_private)
}

/// Whether a device is a card reader, a bar code scanner or a security key.
pub fn reader_device(interfaces: &[Interface]) -> bool {
    interfaces.iter().any(|i| i.collections.iter().any(hid::is_reader))
}

/// Whether a device is a keyboard, mouse or other pointing device; `None` when
/// nothing is known about its interfaces.
pub fn private_device(interfaces: &[Interface]) -> Option<bool> {
    (!interfaces.is_empty()).then(|| interfaces.iter().any(private_interface))
}

/// Whether an input report of HID interface `i` (with `data` as it came) belongs
/// only to vendor-defined collections.
fn vendor_input(i: &Interface, data: &[u8]) -> bool {
    if i.collections.is_empty() {
        return false;
    }
    if i.collections.iter().all(|c| hid::is_vendor_page(c.page)) {
        return true;
    }
    // A mixed interface: only by the report's id, when the descriptor said which
    // collection uses which.
    if i.report_ids != Some(true) {
        return false;
    }
    let Some(&id) = data.first() else {
        return false;
    };
    let owners: Vec<_> = i
        .collections
        .iter()
        .filter(|c| c.input_ids.contains(&id))
        .collect();
    !owners.is_empty() && owners.iter().all(|c| hid::is_vendor_page(c.page))
}

/// The verdict on a transfer of a selected device.
pub fn check(dev: &CaptureDevice, t: &Done) -> Verdict {
    if t.transfer == Transfer::Isochronous {
        return Verdict::Drop(Reason::Media);
    }
    if t.transfer == Transfer::Control {
        return Verdict::Keep;
    }
    let iface = usb::interface_of(&dev.interfaces, t.endpoint);
    if iface.is_some_and(|i| media_class(i.class)) {
        return Verdict::Drop(Reason::Media);
    }
    if !t.is_in() {
        return Verdict::Keep;
    }
    match private_device(&dev.interfaces) {
        None => Verdict::Drop(Reason::UnknownInput),
        Some(false) => Verdict::Keep,
        Some(true) => match iface {
            Some(i) if i.class == usb::CLASS_VENDOR => Verdict::Keep,
            Some(i) if i.class == usb::CLASS_HID && vendor_input(i, &t.data) => Verdict::Keep,
            _ => Verdict::Drop(Reason::Input),
        },
    }
}

/// Why a kept transfer's reply is blanked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Blank {
    /// Keyboard or mouse input, read over control.
    Input,
    /// The same of a device Candela knows too little about.
    UnknownInput,
    /// The serial number.
    Serial,
    /// What a keyboard sent on its maker's channel, unless asked to keep it.
    KeyboardAnswer,
}

/// The string descriptor type.
const DT_STRING: u8 = 0x03;
/// The HID report type of input reports.
const REPORT_INPUT: u8 = 1;

/// Whether a device has a keyboard or keypad interface: a boot keyboard, or a
/// keyboard or keypad collection.
pub fn keyboard_device(interfaces: &[Interface]) -> bool {
    interfaces.iter().any(|i| {
        (i.class == usb::CLASS_HID && i.subclass == 1 && i.protocol == 1)
            || i.collections.iter().any(|c| c.page == 0x01 && matches!(c.usage, 0x06 | 0x07))
    })
}

/// Whether the data of a kept transfer that came in must not be recorded, and
/// why: see the module docs. `keep_keyboard_answers`: the user asked to keep what
/// keyboards send on their maker's channel.
pub fn blank(dev: &CaptureDevice, t: &Done, keep_keyboard_answers: bool) -> Option<Blank> {
    if !t.is_in() {
        return None;
    }
    let keyboard = !keep_keyboard_answers && keyboard_device(&dev.interfaces);
    if t.transfer != Transfer::Control {
        return keyboard.then_some(Blank::KeyboardAnswer);
    }
    let setup = usb::Setup::parse(&t.setup?);
    if let Some((DT_STRING, index)) = setup.get_descriptor() {
        // Byte 16 of the device descriptor: the index of the serial number's string.
        let serial = dev.descriptors.device.as_deref().and_then(|d| d.get(16).copied());
        let is_serial = match serial {
            Some(s) => s != 0 && s == index,
            None => index != 0,
        };
        return is_serial.then_some(Blank::Serial);
    }
    if let Some((REPORT_INPUT, _)) = setup.hid_report() {
        let iface = dev.interfaces.iter().find(|i| u16::from(i.number) == setup.index);
        return match private_device(&dev.interfaces) {
            None => Some(Blank::UnknownInput),
            Some(false) => None,
            Some(true) => match iface {
                Some(i) if i.class == usb::CLASS_VENDOR || (i.class == usb::CLASS_HID && vendor_input(i, &t.data)) => {
                    keyboard.then_some(Blank::KeyboardAnswer)
                }
                _ => Some(Blank::Input),
            },
        };
    }
    None
}

/// Sets the reply's bytes to zero, keeping its length; a string descriptor keeps
/// its two header bytes (length and type), so it still reads as one.
pub fn blank_data(why: Blank, data: &mut [u8]) {
    let keep = if why == Blank::Serial { 2 } else { 0 };
    for b in data.iter_mut().skip(keep) {
        *b = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::Status;
    use crate::format::Collection;
    use crate::hid::samples;

    fn done(endpoint: u8, transfer: Transfer, data: &[u8]) -> Done {
        Done {
            ts_us: 0,
            bus: 1,
            address: 5,
            endpoint,
            transfer,
            setup: (transfer == Transfer::Control).then_some([0xA1, 1, 0, 1, 0, 0, 8, 0]),
            data: data.to_vec(),
            status: Status::Ok,
            complete: true,
        }
    }

    fn hid_iface(
        number: u8,
        subclass: u8,
        protocol: u8,
        endpoints: &[u8],
        report: &[u8],
    ) -> Interface {
        let info = hid::parse(report);
        Interface {
            number,
            class: usb::CLASS_HID,
            subclass,
            protocol,
            endpoints: endpoints.to_vec(),
            collections: info.collections,
            report_ids: Some(info.numbered),
        }
    }

    /// A gaming keyboard: a boot keyboard, a mixed interface with numbered reports,
    /// and a vendor-only interface.
    fn keyboard() -> CaptureDevice {
        CaptureDevice {
            interfaces: vec![
                hid_iface(0, 1, 1, &[0x81], samples::KEYBOARD),
                hid_iface(1, 0, 0, &[0x82, 0x02], samples::MIXED),
                hid_iface(2, 0, 0, &[0x83, 0x03], samples::VENDOR),
            ],
            ..Default::default()
        }
    }

    #[test]
    fn keystrokes_are_dropped_and_vendor_replies_kept() {
        let kb = keyboard();
        assert_eq!(private_device(&kb.interfaces), Some(true));
        // The boot interface's reports are keystrokes.
        assert_eq!(
            check(
                &kb,
                &done(0x81, Transfer::Interrupt, &[0, 0, 4, 0, 0, 0, 0, 0])
            ),
            Verdict::Drop(Reason::Input)
        );
        // The mixed interface: report 1 (keyboard) and 2 (consumer) go, 6 (vendor) stays.
        assert_eq!(
            check(&kb, &done(0x82, Transfer::Interrupt, &[1, 0, 4])),
            Verdict::Drop(Reason::Input)
        );
        assert_eq!(
            check(&kb, &done(0x82, Transfer::Interrupt, &[2, 0xE9, 0])),
            Verdict::Drop(Reason::Input)
        );
        assert_eq!(
            check(&kb, &done(0x82, Transfer::Interrupt, &[6, 1, 2, 3])),
            Verdict::Keep
        );
        assert_eq!(
            check(&kb, &done(0x82, Transfer::Interrupt, &[9, 1])),
            Verdict::Drop(Reason::Input),
            "unknown id"
        );
        // The vendor interface's replies stay.
        assert_eq!(
            check(&kb, &done(0x83, Transfer::Interrupt, &[0xAA])),
            Verdict::Keep
        );
        // Everything sent to the keyboard stays, and every control transfer.
        assert_eq!(
            check(&kb, &done(0x02, Transfer::Interrupt, &[6, 1])),
            Verdict::Keep
        );
        assert_eq!(
            check(&kb, &done(0x80, Transfer::Control, &[1, 2])),
            Verdict::Keep
        );
        // An endpoint no interface declares: dropped on a keyboard.
        assert_eq!(
            check(&kb, &done(0x84, Transfer::Interrupt, &[1])),
            Verdict::Drop(Reason::Input)
        );
    }

    fn control(setup: [u8; 8], data: &[u8]) -> Done {
        Done { setup: Some(setup), ..done(0x80, Transfer::Control, data) }
    }

    /// [`blank`] with the keyboard's answers kept, as the user may ask.
    fn kept(dev: &CaptureDevice, t: &Done) -> Option<Blank> {
        blank(dev, t, true)
    }

    /// A card reader (8E), a bar code scanner (8C) and a security key (F1D0): what they
    /// read stays out, as a keyboard's keys do.
    #[test]
    fn what_card_readers_scanners_and_security_keys_read_is_dropped() {
        let collection = |page: &[u8]| {
            let mut d = page.to_vec();
            d.extend([0x09, 0x01, 0xA1, 0x01, 0x15, 0x00, 0x26, 0xFF, 0x00, 0x75, 0x08, 0x95, 0x08, 0x81, 0x02, 0xC0]);
            d
        };
        for page in [&[0x05, 0x8E][..], &[0x05, 0x8C], &[0x06, 0xD0, 0xF1]] {
            let dev = CaptureDevice {
                interfaces: vec![hid_iface(0, 0, 0, &[0x81], &collection(page))],
                ..Default::default()
            };
            assert_eq!(private_device(&dev.interfaces), Some(true), "{page:02x?}");
            assert!(reader_device(&dev.interfaces));
            assert_eq!(check(&dev, &done(0x81, Transfer::Interrupt, &[1; 8])), Verdict::Drop(Reason::Input));
        }
        assert!(!reader_device(&keyboard().interfaces));
    }

    #[test]
    fn a_keyboards_answers_keep_only_their_length_unless_asked() {
        let kb = keyboard();
        assert!(keyboard_device(&kb.interfaces));
        let get_input = |iface: u8, id: u8, data: &[u8]| control([0xA1, 1, id, 1, iface, 0, 8, 0], data);
        // On its maker's channel: kept, without the bytes.
        for t in [
            done(0x83, Transfer::Interrupt, &[0xAA]),
            done(0x82, Transfer::Interrupt, &[6, 1, 2, 3]),
            get_input(2, 0, &[0xAA]),
            get_input(1, 6, &[6, 1, 2, 3]),
        ] {
            assert_eq!(check(&kb, &t), Verdict::Keep);
            assert_eq!(blank(&kb, &t, false), Some(Blank::KeyboardAnswer), "{t:?}");
            assert_eq!(kept(&kb, &t), None, "asked to keep them");
        }
        // What goes to it, feature reports and descriptors stay as they are.
        assert_eq!(blank(&kb, &done(0x03, Transfer::Interrupt, &[6, 1]), false), None);
        assert_eq!(blank(&kb, &control([0xA1, 1, 0, 3, 0, 0, 8, 0], &[1, 2]), false), None);
        assert_eq!(blank(&kb, &control([0x80, 6, 0, 1, 0, 0, 18, 0], &[18, 1]), false), None);
        // A mouse, a lighting controller: their answers stay.
        let mouse = CaptureDevice {
            interfaces: vec![hid_iface(0, 1, 2, &[0x81], &[]), hid_iface(1, 0, 0, &[0x82], samples::VENDOR)],
            ..Default::default()
        };
        assert!(!keyboard_device(&mouse.interfaces));
        assert_eq!(blank(&mouse, &done(0x82, Transfer::Interrupt, &[1, 2]), false), None);
        let mut data = vec![6, 1, 2, 3];
        blank_data(Blank::KeyboardAnswer, &mut data);
        assert_eq!(data, [0, 0, 0, 0]);
    }

    #[test]
    fn the_serial_number_is_blanked_and_other_strings_kept() {
        // GET_DESCRIPTOR(string 3), the reply "AB12" in UTF-16.
        let string = |index: u8| control([0x80, 6, index, 3, 9, 4, 255, 0], &[10, 3, b'A', 0, b'B', 0, b'1', 0, b'2', 0]);
        // The device descriptor names string 3 as the serial number.
        let mut raw = usb::make_device_descriptor(0x1b1c, 0x0c1e, 0);
        raw[16] = 3;
        let mut dev = keyboard();
        dev.descriptors.device = Some(raw.clone());
        assert_eq!(kept(&dev, &string(3)), Some(Blank::Serial));
        assert_eq!(kept(&dev, &string(2)), None, "the product name stays");
        assert_eq!(kept(&dev, &string(0)), None, "the language list stays");
        // A device without a serial number: nothing to blank.
        raw[16] = 0;
        dev.descriptors.device = Some(raw);
        assert_eq!(kept(&dev, &string(3)), None);
        // The device descriptor unknown: any string could be it.
        dev.descriptors.device = None;
        assert_eq!(kept(&dev, &string(2)), Some(Blank::Serial));
        assert_eq!(kept(&dev, &string(0)), None);
        // The device descriptor itself and what is sent to the device stay.
        assert_eq!(kept(&dev, &control([0x80, 6, 0, 1, 0, 0, 18, 0], &[18, 1])), None);
        // Blanked: the same length, still a string descriptor, no characters.
        let mut data = string(3).data;
        blank_data(Blank::Serial, &mut data);
        assert_eq!(data, [10, 3, 0, 0, 0, 0, 0, 0, 0, 0]);
    }

    #[test]
    fn input_reports_read_over_control_follow_the_rule_for_input() {
        // GET_REPORT(Input, id) from interface `iface`.
        let get_input = |iface: u8, id: u8, data: &[u8]| control([0xA1, 1, id, 1, iface, 0, 8, 0], data);
        let kb = keyboard();
        assert_eq!(kept(&kb, &get_input(0, 0, &[0, 0, 4, 0, 0, 0, 0, 0])), Some(Blank::Input), "keystrokes");
        assert_eq!(kept(&kb, &get_input(1, 1, &[1, 0, 4])), Some(Blank::Input));
        assert_eq!(kept(&kb, &get_input(1, 6, &[6, 1, 2, 3])), None, "a vendor report of the mixed interface");
        assert_eq!(kept(&kb, &get_input(2, 0, &[0xAA])), None, "the vendor interface");
        assert_eq!(kept(&kb, &get_input(7, 0, &[1])), Some(Blank::Input), "an interface nobody declared");
        // Feature reports carry settings: kept.
        assert_eq!(kept(&kb, &control([0xA1, 1, 0, 3, 0, 0, 8, 0], &[1, 2])), None);
        // SET_REPORT goes to the device: kept.
        assert_eq!(kept(&kb, &Done { endpoint: 0, ..control([0x21, 9, 0, 2, 0, 0, 8, 0], &[1, 2]) }), None);
        // A lighting controller keeps its input; an unknown device doesn't.
        let hub = CaptureDevice {
            interfaces: vec![hid_iface(0, 0, 0, &[0x81, 0x01], samples::VENDOR)],
            ..Default::default()
        };
        assert_eq!(kept(&hub, &get_input(0, 0, &[1, 2, 3])), None);
        assert_eq!(kept(&CaptureDevice::default(), &get_input(0, 0, &[1])), Some(Blank::UnknownInput));
        let mut data = vec![0, 0, 4, 0];
        blank_data(Blank::Input, &mut data);
        assert_eq!(data, [0, 0, 0, 0]);
    }

    #[test]
    fn a_mixed_interface_without_its_report_descriptor_drops_all_input() {
        let mut kb = keyboard();
        // As on Windows without the report descriptor: collections known, ids not.
        kb.interfaces[1].report_ids = None;
        for c in &mut kb.interfaces[1].collections {
            c.input_ids.clear();
        }
        assert_eq!(
            check(&kb, &done(0x82, Transfer::Interrupt, &[6, 1, 2, 3])),
            Verdict::Drop(Reason::Input)
        );
        assert_eq!(
            check(&kb, &done(0x83, Transfer::Interrupt, &[0xAA])),
            Verdict::Keep
        );
    }

    #[test]
    fn mice_by_collection_and_digitizers() {
        let mouse_by_descriptor = CaptureDevice {
            interfaces: vec![Interface {
                number: 0,
                class: 3,
                endpoints: vec![0x81],
                collections: vec![Collection {
                    page: 1,
                    usage: 2,
                    input_ids: vec![],
                }],
                ..Default::default()
            }],
            ..Default::default()
        };
        assert_eq!(
            check(
                &mouse_by_descriptor,
                &done(0x81, Transfer::Interrupt, &[0, 5, 0xFB])
            ),
            Verdict::Drop(Reason::Input)
        );
        let pen = CaptureDevice {
            interfaces: vec![Interface {
                number: 0,
                class: 3,
                endpoints: vec![0x81],
                collections: vec![Collection {
                    page: 0x0D,
                    usage: 2,
                    input_ids: vec![],
                }],
                ..Default::default()
            }],
            ..Default::default()
        };
        assert_eq!(private_device(&pen.interfaces), Some(true));
        assert_eq!(
            check(&pen, &done(0x81, Transfer::Interrupt, &[1])),
            Verdict::Drop(Reason::Input)
        );
    }

    #[test]
    fn lighting_controllers_keep_their_input() {
        let hub = CaptureDevice {
            interfaces: vec![hid_iface(0, 0, 0, &[0x81, 0x01], samples::VENDOR)],
            ..Default::default()
        };
        assert_eq!(private_device(&hub.interfaces), Some(false));
        assert_eq!(
            check(&hub, &done(0x81, Transfer::Interrupt, &[1, 2, 3])),
            Verdict::Keep
        );
        // A vendor bulk interface (Lian Li's wireless dongles) too.
        let dongle = CaptureDevice {
            interfaces: vec![Interface {
                number: 0,
                class: 0xFF,
                endpoints: vec![0x81, 0x01],
                ..Default::default()
            }],
            ..Default::default()
        };
        assert_eq!(
            check(&dongle, &done(0x81, Transfer::Bulk, &[1])),
            Verdict::Keep
        );
    }

    #[test]
    fn media_and_unknown_devices() {
        let headset = CaptureDevice {
            interfaces: vec![
                Interface {
                    number: 0,
                    class: usb::CLASS_AUDIO,
                    subclass: 1,
                    ..Default::default()
                },
                Interface {
                    number: 1,
                    class: usb::CLASS_AUDIO,
                    subclass: 2,
                    endpoints: vec![0x84],
                    ..Default::default()
                },
                hid_iface(3, 0, 0, &[0x85, 0x05], samples::VENDOR),
            ],
            ..Default::default()
        };
        assert_eq!(
            check(&headset, &done(0x84, Transfer::Isochronous, &[1, 2])),
            Verdict::Drop(Reason::Media)
        );
        assert_eq!(
            check(&headset, &done(0x84, Transfer::Bulk, &[1, 2])),
            Verdict::Drop(Reason::Media)
        );
        assert_eq!(
            check(&headset, &done(0x85, Transfer::Interrupt, &[1])),
            Verdict::Keep
        );
        assert_eq!(
            check(&headset, &done(0x05, Transfer::Interrupt, &[1])),
            Verdict::Keep
        );
        let storage = CaptureDevice {
            interfaces: vec![Interface {
                number: 0,
                class: usb::CLASS_MASS_STORAGE,
                endpoints: vec![0x81, 0x02],
                ..Default::default()
            }],
            ..Default::default()
        };
        assert_eq!(
            check(&storage, &done(0x02, Transfer::Bulk, b"USBC")),
            Verdict::Drop(Reason::Media),
            "nothing sent to storage"
        );
        let unknown = CaptureDevice::default();
        assert_eq!(
            check(&unknown, &done(0x81, Transfer::Interrupt, &[1])),
            Verdict::Drop(Reason::UnknownInput)
        );
        assert_eq!(
            check(&unknown, &done(0x01, Transfer::Interrupt, &[1])),
            Verdict::Keep
        );
    }
}
