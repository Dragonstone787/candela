//! The fake devices. Each is one file: a [`HidSpec`] (ids, strings, endpoints,
//! report descriptor) and a [`FakeDevice`] that answers output reports with input
//! reports and keeps a state the tool can dump.
//!
//! To add a device: write `devices/<name>.rs` with a `SPEC` and a type implementing
//! [`FakeDevice`], and add one line to [`KINDS`].

pub mod commander_pro;
pub mod coreliquid_s360;
pub mod example_hub;
pub mod keychron_q6_he_8k;
pub mod lighting_node;
pub mod lighting_node_pro;
pub mod usb_headset;

use crate::usb::Control;
use serde_json::Value;
use std::time::Instant;

/// What the USB side needs to know about a single-interface HID device.
#[derive(Debug)]
pub struct HidSpec {
    pub vid: u16,
    pub pid: u16,
    pub bcd_device: u16,
    pub manufacturer: &'static str,
    pub product: &'static str,
    /// `None`: the device has no serial number string.
    pub serial: Option<&'static str>,
    pub self_powered: bool,
    pub max_power_ma: u16,
    /// Interrupt IN endpoint address (with bit 7 set) and its packet size.
    pub in_ep: u8,
    pub in_packet: u16,
    /// Interrupt OUT endpoint address and packet size; `None`: output reports travel
    /// as SET_REPORT on the control pipe.
    pub out_ep: Option<(u8, u16)>,
    /// Polling interval of both endpoints, in frames (ms at full speed).
    pub interval: u8,
    pub report_descriptor: &'static [u8],
    /// A second interface of the maker's own class, with this bulk OUT endpoint. Windows
    /// gives it WinUSB by itself (Microsoft's OS 2.0 descriptors).
    pub bulk: Option<u8>,
}

/// One fake device's behaviour.
///
/// The USB layer (`usb.rs`) builds the standard descriptors from [`Self::spec`] and
/// answers every standard request; the device only sees HID reports.
pub trait FakeDevice: Send {
    fn spec(&self) -> &'static HidSpec;

    /// Its serial number string, if any (several fakes of one kind differ by it).
    fn serial(&self) -> Option<String> {
        self.spec().serial.map(str::to_string)
    }

    /// One output report as the device receives it (its report id first, if the
    /// device's reports have one), from the interrupt OUT endpoint or a SET_REPORT request. Returns
    /// the input reports it answers with, in order.
    fn output_report(&mut self, data: &[u8], now: Instant) -> Vec<Vec<u8>>;

    /// What came on the bulk endpoint.
    fn bulk(&mut self, _data: &[u8], _now: Instant) {}

    /// A GET_REPORT(feature) request: `None` stalls it.
    fn get_feature(&mut self, _report_id: u8, _len: usize) -> Option<Vec<u8>> {
        None
    }

    /// A device that isn't one HID interface (the headset): its whole configuration
    /// descriptor, in place of the one built from [`Self::spec`].
    fn config_descriptor(&self) -> Option<Vec<u8>> {
        None
    }

    /// Its interfaces as the USB/IP device list names them (class, subclass,
    /// protocol); `None`: the HID interface, and the bulk one where there is one.
    fn interfaces(&self) -> Option<Vec<(u8, u8, u8)>> {
        None
    }

    /// A control request the device answers itself, before the standard and HID
    /// ones (its class requests, its alternate settings): `None` leaves it to them.
    /// `data` is the OUT data stage.
    fn control(&mut self, _setup: [u8; 8], _data: &[u8], _now: Instant) -> Option<Control> {
        None
    }

    /// One isochronous transfer came for endpoint `ep` (with its direction bit):
    /// the fakes take none, so this only counts it.
    fn isochronous(&mut self, _ep: u8) {}

    /// Something a test wants of it (`/do/<device>/<what>`): that its answers get lost,
    /// say. `Err`: what it knows.
    fn tell(&mut self, what: &str) -> Result<(), String> {
        Err(format!("{what}: it can't be told anything"))
    }

    /// The whole state, for `/state` and tests.
    fn state(&self, now: Instant) -> Value;

    /// The same, in a few readable lines.
    fn summary(&self, now: Instant) -> String;
}

/// A kind of fake device the command line can name.
pub struct Kind {
    /// The name on the command line (`--device <id>`).
    pub id: &'static str,
    pub description: &'static str,
    pub spec: &'static HidSpec,
    /// Makes one; `index` counts fakes of this kind from 0 (serial numbers differ).
    pub make: fn(index: usize) -> Box<dyn FakeDevice>,
}

/// Every device the tool can serve.
pub const KINDS: &[Kind] = &[
    Kind {
        id: "lighting-node-pro",
        description: "Corsair Lighting Node Pro: two LED channels",
        spec: &lighting_node_pro::SPEC,
        make: |i| Box::new(lighting_node_pro::LightingNodePro::new(i)),
    },
    Kind {
        id: "commander-pro",
        description: "Corsair Commander Pro: two LED channels, six fan headers, four probes",
        spec: &commander_pro::SPEC,
        make: |i| Box::new(commander_pro::CommanderPro::new(i)),
    },
    Kind {
        id: "coreliquid-s360",
        description: "MSI MEG Coreliquid S360: pump, radiator fans, cap fan, liquid temperature",
        spec: &coreliquid_s360::SPEC,
        make: |i| Box::new(coreliquid_s360::CoreliquidS360::new(i)),
    },
    Kind {
        id: "keychron-q6-he-8k",
        description: "Keychron Q6 HE 8K: what its keys do, and the lights under them",
        spec: &keychron_q6_he_8k::SPEC,
        make: |i| Box::new(keychron_q6_he_8k::KeychronQ6He8k::new(i)),
    },
    Kind {
        id: "usb-headset",
        description: "A USB headset (USB Audio Class 1.0): headphones, a microphone, sidetone, automatic gain",
        spec: &usb_headset::SPEC,
        make: |i| Box::new(usb_headset::UsbHeadset::new(i)),
    },
    Kind {
        id: "example-hub",
        description: "The made-up Hub Pro of makers/example: two strips, a fan, a pump, a screen",
        spec: &example_hub::SPEC,
        make: |i| Box::new(example_hub::ExampleHub::new(i)),
    },
];

pub fn kind(id: &str) -> Option<&'static Kind> {
    KINDS.iter().find(|k| k.id == id)
}

/// `bytes` as lowercase hex without separators.
pub fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut s, b| {
            let _ = write!(s, "{b:02x}");
            s
        })
}
