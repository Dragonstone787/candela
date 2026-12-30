//! Corsair Lighting Node Pro (`1b1c:0c0b`): two LED channels of up to 204 LEDs, no
//! fans, probes or voltages.
//!
//! From Candela's description `docs/protocols/corsair-lighting-node.md`: the ids and
//! the usage page (section 2), the firmware 0.10.4 and bootloader 3.0 (sections 2
//! and 13), a 32-hex-digit serial number, 64-byte reports both ways and a 16-byte
//! reply (section 3). Assumed where it says nothing, see `docs/develop/fake-usb-devices.md`:
//! the strings, `bcdDevice`, the endpoint addresses and power (taken from the
//! Lighting Node Core's published facts in section 2) and the exact report
//! descriptor bytes.

use super::lighting_node::{Identity, Lighting};
use super::{FakeDevice, HidSpec};
use serde_json::{Value, json};
use std::time::Instant;

/// Vendor usage page FFC0, usage 01: one 16-byte input report, one 64-byte output
/// report and an empty feature report, no report ids, 33 bytes (the shape section 2
/// gives for the Lighting Node Core's descriptor; the bytes are this tool's own).
const REPORT_DESCRIPTOR: [u8; 33] = [
    0x06, 0xC0, 0xFF, // Usage Page (vendor FFC0)
    0x09, 0x01, // Usage (01)
    0xA1, 0x01, // Collection (Application)
    0x15, 0x00, // Logical Minimum (0)
    0x26, 0xFF, 0x00, // Logical Maximum (255)
    0x75, 0x08, // Report Size (8)
    0x95, 0x10, // Report Count (16)
    0x09, 0x02, // Usage (02)
    0x81, 0x02, // Input (Data, Var, Abs)
    0x95, 0x40, // Report Count (64)
    0x09, 0x03, // Usage (03)
    0x91, 0x02, // Output (Data, Var, Abs)
    0x95, 0x00, // Report Count (0)
    0x09, 0x04, // Usage (04)
    0xB1, 0x02, // Feature (Data, Var, Abs)
    0xC0, // End Collection
];

pub static SPEC: HidSpec = HidSpec {
    vid: 0x1B1C,
    pid: 0x0C0B,
    bcd_device: 0x000A,
    manufacturer: "Corsair",
    product: "Lighting Node Pro",
    serial: None,
    self_powered: true,
    max_power_ma: 50,
    in_ep: 0x81,
    in_packet: 64,
    out_ep: Some((0x01, 64)),
    interval: 1,
    report_descriptor: &REPORT_DESCRIPTOR,
    bulk: None,
};

pub struct LightingNodePro {
    index: usize,
    lighting: Lighting,
}

impl LightingNodePro {
    pub fn new(index: usize) -> Self {
        Self {
            index,
            lighting: Lighting::new(Identity {
                firmware: [0, 10, 4],
                bootloader: [3, 0],
                device_id: [0xFA, 0x4E, 0x00, index as u8],
                channels: 2,
            }),
        }
    }
}

impl FakeDevice for LightingNodePro {
    fn spec(&self) -> &'static HidSpec {
        &SPEC
    }

    fn serial(&self) -> Option<String> {
        // 32 hex digits, different for every fake.
        Some(format!("{:032X}", 0xFA4E_0000u128 + self.index as u128))
    }

    fn output_report(&mut self, data: &[u8], now: Instant) -> Vec<Vec<u8>> {
        let r = match self.lighting.handle(data, now) {
            Some(r) => r,
            None => self.lighting.refuse(data, now),
        };
        vec![r]
    }

    fn state(&self, now: Instant) -> Value {
        json!({ "lighting": self.lighting.state(now) })
    }

    fn summary(&self, now: Instant) -> String {
        self.lighting.summary(now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_every_command_once_with_16_bytes() {
        let mut d = LightingNodePro::new(0);
        let t = Instant::now();
        let r = d.output_report(&[0x02; 1], t);
        assert_eq!(
            r,
            vec![vec![0, 0, 10, 4, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]]
        );
        // The Commander Pro's fan commands are unknown here.
        let r = d.output_report(&[0x21, 0x00], t);
        assert_eq!(r.len(), 1);
        assert_eq!(r[0][0], 0x01);
        assert_eq!(d.state(t)["lighting"]["unknown"][0]["hex"], "21");
    }

    #[test]
    fn serials_are_32_hex_digits_and_differ() {
        let a = LightingNodePro::new(0).serial().unwrap();
        let b = LightingNodePro::new(1).serial().unwrap();
        assert_eq!(a.len(), 32);
        assert!(a.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(a, b);
    }

    #[test]
    fn report_descriptor_is_33_bytes() {
        assert_eq!(SPEC.report_descriptor.len(), 33);
    }
}
