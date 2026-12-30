//! USB facts the capture needs: setup packets, and the device and configuration
//! descriptors (from the USB 2.0 specification, chapter 9, and the HID class
//! specification's HID descriptor).

use crate::format::Interface;

/// Standard requests.
pub const GET_DESCRIPTOR: u8 = 0x06;
pub const SET_ADDRESS: u8 = 0x05;
pub const SET_CONFIGURATION: u8 = 0x09;
/// HID class requests.
pub const HID_GET_REPORT: u8 = 0x01;
pub const HID_SET_REPORT: u8 = 0x09;
/// Descriptor types.
pub const DT_DEVICE: u8 = 0x01;
pub const DT_CONFIGURATION: u8 = 0x02;
pub const DT_INTERFACE: u8 = 0x04;
pub const DT_ENDPOINT: u8 = 0x05;
pub const DT_HID: u8 = 0x21;
pub const DT_HID_REPORT: u8 = 0x22;
/// Interface classes.
pub const CLASS_AUDIO: u8 = 0x01;
pub const CLASS_CDC: u8 = 0x02;
pub const CLASS_HID: u8 = 0x03;
pub const CLASS_IMAGE: u8 = 0x06;
pub const CLASS_PRINTER: u8 = 0x07;
pub const CLASS_MASS_STORAGE: u8 = 0x08;
pub const CLASS_HUB: u8 = 0x09;
pub const CLASS_CDC_DATA: u8 = 0x0A;
pub const CLASS_SMART_CARD: u8 = 0x0B;
pub const CLASS_VIDEO: u8 = 0x0E;
pub const CLASS_HEALTHCARE: u8 = 0x0F;
pub const CLASS_AUDIO_VIDEO: u8 = 0x10;
pub const CLASS_WIRELESS: u8 = 0xE0;
pub const CLASS_VENDOR: u8 = 0xFF;

/// A control transfer's setup packet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Setup {
    pub request_type: u8,
    pub request: u8,
    pub value: u16,
    pub index: u16,
    pub length: u16,
}

impl Setup {
    pub fn parse(b: &[u8; 8]) -> Self {
        Self {
            request_type: b[0],
            request: b[1],
            value: u16::from_le_bytes([b[2], b[3]]),
            index: u16::from_le_bytes([b[4], b[5]]),
            length: u16::from_le_bytes([b[6], b[7]]),
        }
    }

    pub fn bytes(&self) -> [u8; 8] {
        let [v0, v1] = self.value.to_le_bytes();
        let [i0, i1] = self.index.to_le_bytes();
        let [l0, l1] = self.length.to_le_bytes();
        [self.request_type, self.request, v0, v1, i0, i1, l0, l1]
    }

    /// Data flows device to host.
    pub fn is_in(&self) -> bool {
        self.request_type & 0x80 != 0
    }

    /// 0 standard, 1 class, 2 vendor.
    pub fn kind(&self) -> u8 {
        (self.request_type >> 5) & 0x03
    }

    /// 0 device, 1 interface, 2 endpoint, 3 other.
    pub fn recipient(&self) -> u8 {
        self.request_type & 0x1F
    }

    /// A standard GET_DESCRIPTOR: `(descriptor type, index)`.
    pub fn get_descriptor(&self) -> Option<(u8, u8)> {
        (self.kind() == 0 && self.is_in() && self.request == GET_DESCRIPTOR)
            .then_some(((self.value >> 8) as u8, self.value as u8))
    }

    /// A HID SET_REPORT or GET_REPORT to an interface: `(report type 1..=3, report id)`.
    pub fn hid_report(&self) -> Option<(u8, u8)> {
        let hid = self.kind() == 1 && self.recipient() == 1;
        let request = if self.is_in() {
            HID_GET_REPORT
        } else {
            HID_SET_REPORT
        };
        (hid && self.request == request).then_some(((self.value >> 8) as u8, self.value as u8))
    }

    /// A short description for people: `"SET_REPORT feature E0"`,
    /// `"vendor OUT 0xB1 wValue 0001 wIndex 0000"`.
    pub fn describe(&self) -> String {
        if let Some((kind, id)) = self.hid_report() {
            let name = if self.is_in() {
                "GET_REPORT"
            } else {
                "SET_REPORT"
            };
            return format!("{name} {} {id:02X}", report_type_name(kind));
        }
        if let Some((kind, index)) = self.get_descriptor() {
            return format!("GET_DESCRIPTOR {} {index}", descriptor_name(kind));
        }
        let kind = ["standard", "class", "vendor", "reserved"][usize::from(self.kind())];
        let dir = if self.is_in() { "IN" } else { "OUT" };
        format!(
            "{kind} {dir} request {:#04X} wValue {:04X} wIndex {:04X}",
            self.request, self.value, self.index
        )
    }
}

/// `"input"`, `"output"` or `"feature"` for a HID report type 1..=3.
pub fn report_type_name(kind: u8) -> &'static str {
    match kind {
        1 => "input",
        2 => "output",
        3 => "feature",
        _ => "report",
    }
}

fn descriptor_name(kind: u8) -> &'static str {
    match kind {
        DT_DEVICE => "device",
        DT_CONFIGURATION => "configuration",
        0x03 => "string",
        DT_HID => "HID",
        DT_HID_REPORT => "HID report",
        0x0F => "BOS",
        _ => "other",
    }
}

/// The parts of a device descriptor the capture uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeviceDescriptor {
    pub vid: u16,
    pub pid: u16,
    pub class: u8,
    pub subclass: u8,
    pub protocol: u8,
    pub bcd_usb: u16,
    pub bcd_device: u16,
    pub max_packet0: u8,
    pub configurations: u8,
}

/// Reads a whole (18-byte) device descriptor.
pub fn device_descriptor(b: &[u8]) -> Option<DeviceDescriptor> {
    if b.len() < 18 || b[0] < 18 || b[1] != DT_DEVICE {
        return None;
    }
    Some(DeviceDescriptor {
        bcd_usb: u16::from_le_bytes([b[2], b[3]]),
        class: b[4],
        subclass: b[5],
        protocol: b[6],
        max_packet0: b[7],
        vid: u16::from_le_bytes([b[8], b[9]]),
        pid: u16::from_le_bytes([b[10], b[11]]),
        bcd_device: u16::from_le_bytes([b[12], b[13]]),
        configurations: b[17],
    })
}

/// An 18-byte device descriptor with these ids (for synthetic captures and tests).
pub fn make_device_descriptor(vid: u16, pid: u16, class: u8) -> Vec<u8> {
    let [v0, v1] = vid.to_le_bytes();
    let [p0, p1] = pid.to_le_bytes();
    vec![
        18, DT_DEVICE, 0x00, 0x02, class, 0, 0, 64, v0, v1, p0, p1, 0x00, 0x01, 1, 2, 0, 1,
    ]
}

/// A configuration descriptor's total length (`wTotalLength`), from its first bytes.
pub fn config_total_length(b: &[u8]) -> Option<usize> {
    (b.len() >= 4 && b[1] == DT_CONFIGURATION)
        .then(|| usize::from(u16::from_le_bytes([b[2], b[3]])))
}

/// The interfaces of a configuration descriptor (with every alternate setting's
/// endpoints merged into its interface; class and protocol from setting 0), and its
/// `bConfigurationValue`. `None` for something that isn't one.
pub fn configuration(b: &[u8]) -> Option<(u8, Vec<Interface>)> {
    let total = config_total_length(b)?;
    if b[0] < 9 || b.len() < 9 {
        return None;
    }
    let value = b[5];
    let b = &b[..total.min(b.len())];
    let mut out: Vec<Interface> = Vec::new();
    let mut current: Option<usize> = None;
    let mut at = 0;
    while at + 2 <= b.len() {
        let len = usize::from(b[at]);
        if len < 2 || at + len > b.len() {
            break;
        }
        let d = &b[at..at + len];
        match d[1] {
            DT_INTERFACE if len >= 9 => {
                let (number, alt) = (d[2], d[3]);
                current = Some(match out.iter().position(|i| i.number == number) {
                    Some(i) => i,
                    None => {
                        out.push(Interface {
                            number,
                            class: d[5],
                            subclass: d[6],
                            protocol: d[7],
                            ..Default::default()
                        });
                        out.len() - 1
                    }
                });
                if alt == 0
                    && let Some(i) = current
                {
                    out[i].class = d[5];
                    out[i].subclass = d[6];
                    out[i].protocol = d[7];
                }
            }
            DT_ENDPOINT if len >= 7 => {
                if let Some(i) = current
                    && !out[i].endpoints.contains(&d[2])
                {
                    out[i].endpoints.push(d[2]);
                }
            }
            _ => {}
        }
        at += len;
    }
    out.sort_by_key(|i| i.number);
    Some((value, out))
}

/// A configuration descriptor for tests and synthetic captures: one interface per
/// entry of `(class, subclass, protocol, endpoint addresses, HID report descriptor
/// length)`.
pub fn make_configuration(interfaces: &[(u8, u8, u8, &[u8], u16)]) -> Vec<u8> {
    let mut body = Vec::new();
    for (n, (class, subclass, protocol, endpoints, report_len)) in interfaces.iter().enumerate() {
        body.extend_from_slice(&[
            9,
            DT_INTERFACE,
            n as u8,
            0,
            endpoints.len() as u8,
            *class,
            *subclass,
            *protocol,
            0,
        ]);
        if *class == CLASS_HID {
            let [l0, l1] = report_len.to_le_bytes();
            body.extend_from_slice(&[9, DT_HID, 0x11, 0x01, 0, 1, DT_HID_REPORT, l0, l1]);
        }
        for ep in *endpoints {
            body.extend_from_slice(&[7, DT_ENDPOINT, *ep, 0x03, 64, 0, 1]);
        }
    }
    let total = (9 + body.len()) as u16;
    let [t0, t1] = total.to_le_bytes();
    let mut out = vec![
        9,
        DT_CONFIGURATION,
        t0,
        t1,
        interfaces.len() as u8,
        1,
        0,
        0x80,
        50,
    ];
    out.extend(body);
    out
}

/// The interface an endpoint belongs to.
pub fn interface_of(interfaces: &[Interface], endpoint: u8) -> Option<&Interface> {
    interfaces.iter().find(|i| i.endpoints.contains(&endpoint))
}

/// A class's name, for people.
pub fn class_name(class: u8) -> &'static str {
    match class {
        0x00 => "per interface",
        CLASS_AUDIO => "audio",
        CLASS_CDC => "communications",
        CLASS_HID => "HID",
        CLASS_IMAGE => "image",
        CLASS_PRINTER => "printer",
        CLASS_MASS_STORAGE => "mass storage",
        CLASS_HUB => "hub",
        CLASS_CDC_DATA => "CDC data",
        CLASS_SMART_CARD => "smart card",
        CLASS_VIDEO => "video",
        CLASS_HEALTHCARE => "personal healthcare",
        CLASS_AUDIO_VIDEO => "audio/video",
        0xDC => "diagnostic",
        CLASS_WIRELESS => "wireless controller",
        0xEF => "miscellaneous",
        0xFE => "application specific",
        CLASS_VENDOR => "vendor specific",
        _ => "other",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setup_packets() {
        let s = Setup::parse(&[0x21, 0x09, 0xE0, 0x03, 0x01, 0x00, 0x40, 0x00]);
        assert_eq!((s.value, s.index, s.length), (0x03E0, 1, 64));
        assert_eq!(s.hid_report(), Some((3, 0xE0)));
        assert_eq!(s.describe(), "SET_REPORT feature E0");
        assert_eq!(Setup::parse(&s.bytes()), s);
        let g = Setup::parse(&[0xA1, 0x01, 0x05, 0x01, 0x00, 0x00, 0x08, 0x00]);
        assert_eq!(g.hid_report(), Some((1, 5)));
        assert!(g.is_in());
        let d = Setup::parse(&[0x80, 0x06, 0x00, 0x01, 0x00, 0x00, 0x12, 0x00]);
        assert_eq!(d.get_descriptor(), Some((DT_DEVICE, 0)));
        assert_eq!(d.describe(), "GET_DESCRIPTOR device 0");
        let r = Setup::parse(&[0x81, 0x06, 0x00, 0x22, 0x01, 0x00, 0x40, 0x00]);
        assert_eq!(r.get_descriptor(), Some((DT_HID_REPORT, 0)));
        assert_eq!((r.recipient(), r.index), (1, 1));
        let v = Setup::parse(&[0x40, 0xB1, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00]);
        assert_eq!(
            v.describe(),
            "vendor OUT request 0xB1 wValue 0001 wIndex 0000"
        );
        assert_eq!(v.hid_report(), None);
    }

    #[test]
    fn descriptors() {
        let dd = make_device_descriptor(0x1b1c, 0x0c1e, 0);
        let d = device_descriptor(&dd).unwrap();
        assert_eq!((d.vid, d.pid, d.configurations), (0x1b1c, 0x0c1e, 1));
        assert!(device_descriptor(&dd[..8]).is_none());

        let cfg = make_configuration(&[
            (3, 1, 1, &[0x81], 63),
            (3, 0, 0, &[0x82, 0x02], 34),
            (0xFF, 0, 0, &[0x83, 0x03], 0),
        ]);
        assert_eq!(config_total_length(&cfg), Some(cfg.len()));
        let (value, ifaces) = configuration(&cfg).unwrap();
        assert_eq!(value, 1);
        assert_eq!(ifaces.len(), 3);
        assert_eq!(
            (ifaces[0].class, ifaces[0].subclass, ifaces[0].protocol),
            (3, 1, 1)
        );
        assert_eq!(ifaces[1].endpoints, [0x82, 0x02]);
        assert_eq!(interface_of(&ifaces, 0x83).map(|i| i.number), Some(2));
        assert!(interface_of(&ifaces, 0x84).is_none());
        // Truncated and broken descriptors don't panic.
        for n in 0..cfg.len() {
            let _ = configuration(&cfg[..n]);
        }
        let mut broken = cfg.clone();
        broken[9] = 0;
        assert_eq!(configuration(&broken).unwrap().1.len(), 0);
        assert!(configuration(&dd).is_none());
    }

    #[test]
    fn alternate_settings_merge() {
        // Interface 0 twice: setting 0 without endpoints, setting 1 with one.
        let mut cfg = vec![9, DT_CONFIGURATION, 0, 0, 1, 1, 0, 0x80, 50];
        cfg.extend_from_slice(&[9, DT_INTERFACE, 0, 0, 0, 1, 2, 0, 0]);
        cfg.extend_from_slice(&[9, DT_INTERFACE, 0, 1, 1, 1, 2, 0, 0]);
        cfg.extend_from_slice(&[7, DT_ENDPOINT, 0x84, 0x01, 0, 1, 1]);
        let total = cfg.len() as u16;
        cfg[2..4].copy_from_slice(&total.to_le_bytes());
        let (_, ifaces) = configuration(&cfg).unwrap();
        assert_eq!(ifaces.len(), 1);
        assert_eq!(
            (ifaces[0].class, ifaces[0].endpoints.as_slice()),
            (1, &[0x84][..])
        );
    }
}
