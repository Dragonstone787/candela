//! Standard USB and HID class requests of a HID device, some with a second interface of
//! the maker's own class: the descriptors built from a [`HidSpec`], and every request on
//! the control pipe. Facts from the USB 2.0 specification (chapter 9), HID 1.11, and
//! Microsoft's OS 2.0 descriptors, by which Windows gives that interface WinUSB.

use crate::devices::{FakeDevice, HidSpec};
use std::time::Instant;

pub const DESC_DEVICE: u8 = 1;
pub const DESC_CONFIG: u8 = 2;
pub const DESC_STRING: u8 = 3;
pub const DESC_INTERFACE: u8 = 4;
pub const DESC_ENDPOINT: u8 = 5;
pub const DESC_HID: u8 = 0x21;
pub const DESC_REPORT: u8 = 0x22;
const DESC_BOS: u8 = 0x0F;

/// The second interface, where there is one.
const BULK_INTERFACE: u8 = 1;
/// The request by which Windows asks for its own descriptors (any number the device
/// doesn't use), and which one it means.
const MS_REQUEST: u8 = 0x20;
const MS_DESCRIPTORS: u8 = 7;
/// Windows 8.1 and later.
const MS_WINDOWS: [u8; 4] = [0, 0, 3, 6];

/// String indexes.
const STR_MANUFACTURER: u8 = 1;
const STR_PRODUCT: u8 = 2;
const STR_SERIAL: u8 = 3;

pub fn device_descriptor(spec: &HidSpec, has_serial: bool) -> Vec<u8> {
    let mut d = vec![18, DESC_DEVICE];
    // USB 2.0; with more to say in a BOS descriptor from 2.1 on.
    d.extend_from_slice(&if spec.bulk.is_some() { 0x0210u16 } else { 0x0200 }.to_le_bytes());
    d.extend_from_slice(&[0, 0, 0, 64]); // class per interface; ep0 64 bytes
    d.extend_from_slice(&spec.vid.to_le_bytes());
    d.extend_from_slice(&spec.pid.to_le_bytes());
    d.extend_from_slice(&spec.bcd_device.to_le_bytes());
    d.extend_from_slice(&[
        STR_MANUFACTURER,
        STR_PRODUCT,
        if has_serial { STR_SERIAL } else { 0 },
        1,
    ]);
    d
}

/// The HID class descriptor (inside the configuration).
pub fn hid_descriptor(spec: &HidSpec) -> Vec<u8> {
    let mut d = vec![9, DESC_HID];
    d.extend_from_slice(&0x0111u16.to_le_bytes());
    d.extend_from_slice(&[0, 1, DESC_REPORT]);
    d.extend_from_slice(&(spec.report_descriptor.len() as u16).to_le_bytes());
    d
}

fn endpoint(address: u8, packet: u16, interval: u8) -> Vec<u8> {
    let mut d = vec![7, DESC_ENDPOINT, address, 0x03]; // interrupt
    d.extend_from_slice(&packet.to_le_bytes());
    d.push(interval);
    d
}

/// Windows' own descriptors: the second interface gets WinUSB, under a name by which
/// programs find it.
fn ms_descriptors() -> Vec<u8> {
    let part = |kind: u16, rest: &[u8]| {
        let mut d = ((4 + rest.len()) as u16).to_le_bytes().to_vec();
        d.extend_from_slice(&kind.to_le_bytes());
        d.extend_from_slice(rest);
        d
    };
    let wide = |s: &str| s.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<u8>>();
    let (name, value) = (wide("DeviceInterfaceGUIDs\0"), wide("{8A3F2C51-6E0D-4B57-9C1E-2D7A40B5E913}\0\0"));
    let mut property = 7u16.to_le_bytes().to_vec(); // texts
    for text in [name, value] {
        property.extend_from_slice(&(text.len() as u16).to_le_bytes());
        property.extend(text);
    }
    let mut features = part(3, b"WINUSB\0\0\0\0\0\0\0\0\0\0");
    features.extend(part(4, &property));
    // The function's features, in the one configuration (counted from 0 here), in the set.
    let with = |kind: u16, head: &[u8], inside: Vec<u8>| {
        let total = (head.len() + 6 + inside.len()) as u16;
        let mut d = part(kind, &[head, &total.to_le_bytes()].concat());
        d.extend(inside);
        d
    };
    let function = with(2, &[BULK_INTERFACE, 0], features);
    with(0, &MS_WINDOWS, with(1, &[0, 0], function))
}

/// Says that there are such descriptors, and how to ask for them.
fn bos_descriptor() -> Vec<u8> {
    let mut d = vec![5, DESC_BOS, 33, 0, 1, 28, 0x10, 5, 0];
    // {D8DD60DF-4589-4CC7-9CD2-659D9E648A9F}
    d.extend_from_slice(&[0xDF, 0x60, 0xDD, 0xD8, 0x89, 0x45, 0xC7, 0x4C, 0x9C, 0xD2, 0x65, 0x9D, 0x9E, 0x64, 0x8A, 0x9F]);
    d.extend_from_slice(&MS_WINDOWS);
    d.extend_from_slice(&(ms_descriptors().len() as u16).to_le_bytes());
    d.extend_from_slice(&[MS_REQUEST, 0]);
    d
}

/// Configuration 1: one HID interface with its HID descriptor and endpoints, and the
/// maker's own one.
pub fn config_descriptor(spec: &HidSpec) -> Vec<u8> {
    let endpoints = 1 + u8::from(spec.out_ep.is_some());
    let mut body = vec![9, DESC_INTERFACE, 0, 0, endpoints, 3, 0, 0, 0];
    body.extend(hid_descriptor(spec));
    body.extend(endpoint(spec.in_ep, spec.in_packet, spec.interval));
    if let Some((ep, packet)) = spec.out_ep {
        body.extend(endpoint(ep, packet, spec.interval));
    }
    if let Some(ep) = spec.bulk {
        body.extend([9, DESC_INTERFACE, BULK_INTERFACE, 0, 1, 0xFF, 0, 0, 0]);
        body.extend([7, DESC_ENDPOINT, ep, 0x02, 64, 0, 0]);
    }
    let total = (9 + body.len()) as u16;
    let attributes = 0x80 | if spec.self_powered { 0x40 } else { 0 };
    let mut d = vec![9, DESC_CONFIG];
    d.extend_from_slice(&total.to_le_bytes());
    d.extend_from_slice(&[1 + u8::from(spec.bulk.is_some()), 1, 0, attributes, (spec.max_power_ma / 2) as u8]);
    d.extend(body);
    d
}

/// A string descriptor (UTF-16LE); index 0 is the language list (US English).
pub fn string_descriptor(s: &str) -> Vec<u8> {
    let units: Vec<u16> = s.encode_utf16().take(126).collect();
    let mut d = vec![(2 + 2 * units.len()) as u8, DESC_STRING];
    for u in units {
        d.extend_from_slice(&u.to_le_bytes());
    }
    d
}

/// The outcome of a control transfer.
#[derive(Debug, PartialEq, Eq)]
pub enum Control {
    /// Data for an IN request (cut to the requested length by the caller), or empty.
    Data(Vec<u8>),
    /// An output report delivered by SET_REPORT: its answers go to the IN queue.
    Reports(Vec<Vec<u8>>),
    Stall,
}

/// Handles one control request. `data` is the OUT data stage.
pub fn control(dev: &mut dyn FakeDevice, setup: [u8; 8], data: &[u8], now: Instant) -> Control {
    if let Some(answer) = dev.control(setup, data, now) {
        return answer;
    }
    let spec = dev.spec();
    let request_type = setup[0];
    let request = setup[1];
    let value = u16::from_le_bytes([setup[2], setup[3]]);
    let [index_lo, desc_type] = value.to_le_bytes();
    let length = usize::from(u16::from_le_bytes([setup[6], setup[7]]));
    let cut = |mut v: Vec<u8>| {
        v.truncate(length);
        Control::Data(v)
    };
    match (request_type, request) {
        // GET_DESCRIPTOR, standard, device.
        (0x80, 0x06) => match desc_type {
            DESC_DEVICE => cut(device_descriptor(spec, dev.serial().is_some())),
            DESC_CONFIG if index_lo == 0 => cut(dev.config_descriptor().unwrap_or_else(|| config_descriptor(spec))),
            DESC_STRING => match index_lo {
                0 => cut(vec![4, DESC_STRING, 0x09, 0x04]),
                STR_MANUFACTURER => cut(string_descriptor(spec.manufacturer)),
                STR_PRODUCT => cut(string_descriptor(spec.product)),
                STR_SERIAL => match dev.serial() {
                    Some(s) => cut(string_descriptor(&s)),
                    None => Control::Stall,
                },
                _ => Control::Stall,
            },
            DESC_BOS if spec.bulk.is_some() => cut(bos_descriptor()),
            // Device qualifier, other-speed, BOS, ...: a full-speed USB 2.0 device has none.
            _ => Control::Stall,
        },
        // GET_DESCRIPTOR, standard, interface: the HID and report descriptors.
        (0x81, 0x06) => match desc_type {
            DESC_HID => cut(hid_descriptor(spec)),
            DESC_REPORT => cut(spec.report_descriptor.to_vec()),
            _ => Control::Stall,
        },
        (0xC0, MS_REQUEST) if spec.bulk.is_some() && setup[4] == MS_DESCRIPTORS => cut(ms_descriptors()),
        // GET_STATUS: device (self-powered bit), interface, endpoint.
        (0x80, 0x00) => cut(vec![u8::from(spec.self_powered), 0]),
        (0x81 | 0x82, 0x00) => cut(vec![0, 0]),
        // GET_CONFIGURATION, GET_INTERFACE.
        (0x80, 0x08) => cut(vec![1]),
        (0x81, 0x0A) => cut(vec![0]),
        // SET_CONFIGURATION, SET_INTERFACE, CLEAR_FEATURE, SET_FEATURE.
        (0x00, 0x09) | (0x01, 0x0B) | (0x00..=0x02, 0x01 | 0x03) => Control::Data(Vec::new()),
        // HID SET_IDLE, SET_PROTOCOL.
        (0x21, 0x0A | 0x0B) => Control::Data(Vec::new()),
        // HID GET_IDLE.
        (0xA1, 0x02) => cut(vec![0]),
        // HID SET_REPORT: an output report (type 2) goes to the device as if it came
        // on the OUT endpoint; feature reports are not part of these protocols.
        (0x21, 0x09) if desc_type == 2 => Control::Reports(dev.output_report(data, now)),
        // HID GET_REPORT(feature).
        (0xA1, 0x01) if desc_type == 3 => match dev.get_feature(index_lo, length) {
            Some(v) => cut(v),
            None => Control::Stall,
        },
        _ => Control::Stall,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::devices::{commander_pro, example_hub, lighting_node_pro};

    fn get(dev: &mut dyn FakeDevice, setup: [u8; 8]) -> Vec<u8> {
        match control(dev, setup, &[], Instant::now()) {
            Control::Data(d) => d,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn device_descriptor_of_the_lighting_node_pro() {
        let mut d = lighting_node_pro::LightingNodePro::new(0);
        let desc = get(&mut d, [0x80, 0x06, 0x00, 0x01, 0, 0, 0x40, 0]);
        assert_eq!(
            desc,
            [
                18, 1, 0x00, 0x02, 0, 0, 0, 64, 0x1C, 0x1B, 0x0B, 0x0C, 0x0A, 0x00, 1, 2, 3, 1
            ]
        );
        // Windows first asks for 8 bytes.
        assert_eq!(get(&mut d, [0x80, 0x06, 0x00, 0x01, 0, 0, 8, 0]).len(), 8);
    }

    #[test]
    fn configuration_of_the_commander_pro() {
        let mut d = commander_pro::CommanderPro::new(0);
        let head = get(&mut d, [0x80, 0x06, 0x00, 0x02, 0, 0, 9, 0]);
        let total = u16::from_le_bytes([head[2], head[3]]);
        assert_eq!(total, 9 + 9 + 9 + 7 + 7);
        let c = get(&mut d, [0x80, 0x06, 0x00, 0x02, 0, 0, 0xFF, 0]);
        assert_eq!(c.len(), usize::from(total));
        assert_eq!(c[7], 0xC0, "self-powered");
        assert_eq!(c[8], 0, "0 mA");
        assert_eq!(&c[9..18], &[9, 4, 0, 0, 2, 3, 0, 0, 0]);
        assert_eq!(&c[18..27], &[9, 0x21, 0x11, 0x01, 0, 1, 0x22, 27, 0]);
        assert_eq!(&c[27..34], &[7, 5, 0x81, 3, 16, 0, 1]);
        assert_eq!(&c[34..41], &[7, 5, 0x02, 3, 64, 0, 1]);
        // No serial number: iSerialNumber 0, and string 3 stalls.
        assert_eq!(get(&mut d, [0x80, 0x06, 0x00, 0x01, 0, 0, 18, 0])[16], 0);
        assert_eq!(
            control(
                &mut d,
                [0x80, 0x06, 0x03, 0x03, 0x09, 0x04, 0xFF, 0],
                &[],
                Instant::now()
            ),
            Control::Stall
        );
    }

    #[test]
    fn windows_learns_that_the_example_hubs_screen_has_winusb() {
        let mut d = example_hub::ExampleHub::new(0);
        assert_eq!(get(&mut d, [0x80, 0x06, 0, 1, 0, 0, 18, 0])[2..4], [0x10, 0x02], "USB 2.1");
        let c = get(&mut d, [0x80, 0x06, 0, 2, 0, 0, 0xFF, 0]);
        assert_eq!((c[2] as usize, c[4]), (c.len(), 2), "two interfaces");
        assert_eq!(c[c.len() - 16..], [9, 4, 1, 0, 1, 0xFF, 0, 0, 0, 7, 5, 0x02, 2, 64, 0, 0]);
        let bos = get(&mut d, [0x80, 0x06, 0, DESC_BOS, 0, 0, 0xFF, 0]);
        assert_eq!((bos.len(), bos[31]), (33, MS_REQUEST));
        let ms = get(&mut d, [0xC0, bos[31], 0, 0, 7, 0, 0xFF, 0]);
        let word = |at: usize| usize::from(u16::from_le_bytes([ms[at], ms[at + 1]]));
        // The set, the configuration, the function, WinUSB, and the name for programs.
        assert_eq!((ms.len(), word(8), usize::from(bos[29])), (178, 178, 178));
        assert_eq!((word(0), word(10), word(16)), (10, 8, 168));
        assert_eq!((word(18), ms[22], word(24)), (8, 1, 160));
        assert_eq!((word(26), &ms[30..36], word(46)), (20, &b"WINUSB"[..], 132));
    }

    #[test]
    fn strings_and_report_descriptor() {
        let mut d = lighting_node_pro::LightingNodePro::new(0);
        assert_eq!(
            get(&mut d, [0x80, 0x06, 0x00, 0x03, 0, 0, 0xFF, 0]),
            [4, 3, 0x09, 0x04]
        );
        let s = get(&mut d, [0x80, 0x06, 0x01, 0x03, 0x09, 0x04, 0xFF, 0]);
        assert_eq!(s[0] as usize, s.len());
        assert_eq!(&s[2..6], &[b'C', 0, b'o', 0]);
        let r = get(&mut d, [0x81, 0x06, 0x00, 0x22, 0, 0, 0xFF, 0]);
        assert_eq!(r, lighting_node_pro::SPEC.report_descriptor);
        assert_eq!(
            control(
                &mut d,
                [0x80, 0x06, 0x00, 0x06, 0, 0, 10, 0],
                &[],
                Instant::now()
            ),
            Control::Stall,
            "qualifier"
        );
    }

    #[test]
    fn set_report_reaches_the_device() {
        let mut d = lighting_node_pro::LightingNodePro::new(0);
        let mut report = vec![0u8; 64];
        report[0] = 0x02;
        let Control::Reports(r) = control(
            &mut d,
            [0x21, 0x09, 0x00, 0x02, 0, 0, 64, 0],
            &report,
            Instant::now(),
        ) else {
            panic!()
        };
        assert_eq!(&r[0][..4], &[0, 0, 10, 4]);
        assert_eq!(
            control(
                &mut d,
                [0x00, 0x09, 0x01, 0, 0, 0, 0, 0],
                &[],
                Instant::now()
            ),
            Control::Data(vec![])
        );
        assert_eq!(
            control(&mut d, [0x21, 0x0A, 0, 0, 0, 0, 0, 0], &[], Instant::now()),
            Control::Data(vec![])
        );
        assert_eq!(
            control(&mut d, [0xC0, 0x33, 0, 0, 0, 0, 4, 0], &[], Instant::now()),
            Control::Stall
        );
    }
}
