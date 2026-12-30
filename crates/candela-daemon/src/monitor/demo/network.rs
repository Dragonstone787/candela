//! Demo mode's network adapters: a game on the cable, next to nothing over Wi-Fi.

use super::{Load, reading, round};
use candela_core::{SensorKind as K, SensorReading};

/// Id, name, download and upload at rest and under load, Mbit/s.
type Adapter = (&'static str, &'static str, (f64, f64), (f64, f64));

const ADAPTERS: [Adapter; 2] = [
    ("net/demo_ethernet-3c1f77e0", "Demo Ethernet 2.5G", (2.4, 48.0), (0.6, 7.5)),
    ("net/demo_wi_fi-a80b42d6", "Demo Wi-Fi 7", (0.1, 0.4), (0.0, 0.1)),
];

pub(super) fn read(l: &Load) -> Vec<SensorReading> {
    let mut out = Vec::new();
    for (id, name, down, up) in ADAPTERS {
        for (what, label, (rest, most)) in [("down", "Download", down), ("up", "Upload", up)] {
            let speed = (rest + (most - rest) * l.pct / 100.0) * (1.0 + l.wobble * 0.15);
            out.push(reading(format!("{id}/{what}"), name, K::Throughput, label, round(speed.max(0.0), 0.01), "Mbit/s"));
        }
    }
    out
}
