//! The network's speed: what each real adapter receives and sends, from the
//! system's own counters. Virtual ones (VPNs, bridges, virtual machines', loopback)
//! are left out: their traffic runs through a real one, or never leaves the PC.
//!
//! Ids: `net/ens18/down` on Linux, `net/intel_r_ethernet_controller_i226_v-1a2b3c4d/up`
//! on Windows, the hash being of Windows' own number for the adapter. MAC addresses,
//! network names and IP addresses are in no id, name or log.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "linux")]
pub(crate) use linux::Network;
#[cfg(windows)]
pub(crate) use windows::Network;

use crate::rate::Rate;
use crate::util::reading;
use candela_core::{SensorKind, SensorReading};
use std::time::{Duration, Instant};

/// How often adapters are looked for.
const SCAN_EVERY: Duration = Duration::from_secs(30);

/// An adapter and its speeds.
#[derive(Debug)]
pub(crate) struct Adapter {
    /// `net/<key>`.
    id: String,
    name: String,
    down: Rate,
    up: Rate,
}

impl Adapter {
    fn new(key: &str, name: String) -> Self {
        Self { id: format!("net/{key}"), name, down: Rate::default(), up: Rate::default() }
    }

    /// Appends its speeds from the bytes received and sent so far. One that never
    /// received or sent anything (no cable, turned off) isn't listed.
    fn poll(&mut self, received: u64, sent: u64, now: Instant, out: &mut Vec<SensorReading>) {
        let (down, up) = (self.down.step(received, now), self.up.step(sent, now));
        if received == 0 && sent == 0 {
            return;
        }
        for (what, label, speed) in [("down", "Download", down), ("up", "Upload", up)] {
            if let Some(bytes) = speed {
                out.push(reading(format!("{}/{what}", self.id), self.name.as_str(), SensorKind::Throughput, label, bytes * 8.0 / 1e6, "Mbit/s"));
            }
        }
    }
}

/// Whether Windows' `MIB_IF_ROW2` is of a real adapter: its kind by IANA's number and
/// its `InterfaceAndOperStatusFlags`.
#[cfg_attr(not(windows), allow(dead_code))]
fn is_real(kind: u32, flags: u8) -> bool {
    const HARDWARE: u8 = 1 << 0;
    const FILTER: u8 = 1 << 1;
    const CONNECTOR: u8 = 1 << 2;
    // Ethernet, Wi-Fi, mobile broadband (GSM and CDMA).
    matches!(kind, 6 | 71 | 243 | 244) && flags & (HARDWARE | FILTER | CONNECTOR) == HARDWARE | CONNECTOR
}

/// An adapter's key on Windows, from its description and interface GUID.
#[cfg_attr(not(windows), allow(dead_code))]
fn windows_key(description: &str, guid: &[u8; 16]) -> String {
    let words: Vec<String> =
        description.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_ascii_lowercase).collect();
    format!("{}-{}", words.join("_"), crate::util::short_hash(guid))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_adapters_speeds() {
        let t = Instant::now();
        let s = Duration::from_secs;
        let mut a = Adapter::new("x", "X".into());
        let mut at = |sec: u64, down: u64, up: u64| {
            let mut out = Vec::new();
            a.poll(down, up, t + s(sec), &mut out);
            out.into_iter().map(|r| (r.id, r.value, r.unit)).collect::<Vec<_>>()
        };
        assert!(at(0, 0, 0).is_empty());
        assert!(at(1, 0, 0).is_empty(), "no cable: not listed");
        // 125 MB/s is what a gigabit adapter can do.
        assert_eq!(at(2, 125_000_000, 1_000_000), [("net/x/down".into(), 1000.0, "Mbit/s".into()), ("net/x/up".into(), 8.0, "Mbit/s".into())]);
        assert_eq!(at(3, 125_000_000, 1_000_000).iter().map(|r| r.1).sum::<f64>(), 0.0, "quiet: listed with 0");
    }

    #[test]
    fn real_adapters_on_windows() {
        assert!(is_real(6, 0b0000_0101), "Ethernet");
        assert!(is_real(71, 0b1000_0101), "Wi-Fi, in low power");
        assert!(!is_real(6, 0b0000_0000), "a virtual switch");
        assert!(!is_real(6, 0b0000_0111), "a filter driver's copy of an adapter");
        assert!(!is_real(6, 0b0000_0001), "hardware without a connector");
        assert!(!is_real(24, 0b0000_0101), "loopback");
        assert!(!is_real(53, 0b0000_0101), "a VPN");
    }

    #[test]
    fn an_adapters_key_on_windows() {
        let key = windows_key("Intel(R) Ethernet Controller I226-V #2", &[7; 16]);
        assert!(key.starts_with("intel_r_ethernet_controller_i226_v_2-"), "{key}");
        assert_eq!(key.len(), "intel_r_ethernet_controller_i226_v_2-".len() + 8);
        assert_eq!(key, windows_key("Intel(R) Ethernet Controller I226-V #2", &[7; 16]));
        assert_ne!(key, windows_key("Intel(R) Ethernet Controller I226-V #2", &[8; 16]));
    }
}
