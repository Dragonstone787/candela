//! Demo mode's drives: an NVMe drive that games are read from, an SSD, a hard disk
//! and the volumes on them, as `candela_sensors`' own source gives them on Windows.

use super::{Load, reading, round};
use candela_core::{SensorKind as K, SensorReading};

/// Id, name, temperature at rest and under load, its limit, life used, spare left, the
/// most it reads and writes under load (MB/s).
struct Drive {
    id: &'static str,
    name: &'static str,
    temp: (f64, f64),
    limit: Option<f64>,
    nvme: Option<(f64, f64)>,
    speed: (f64, f64),
}

const DRIVES: [Drive; 3] = [
    Drive { id: "drive/demo_nvme_ssd_2tb-5f0c21aa", name: "Demo NVMe SSD 2TB", temp: (41.0, 66.0), limit: Some(82.0), nvme: Some((4.0, 100.0)), speed: (1450.0, 120.0) },
    Drive { id: "drive/demo_sata_ssd_1tb-9b7d0e13", name: "Demo SATA SSD 1TB", temp: (33.0, 36.0), limit: Some(70.0), nvme: None, speed: (60.0, 12.0) },
    Drive { id: "drive/demo_hard_disk_8tb-c2e44b70", name: "Demo hard disk 8TB", temp: (36.0, 38.0), limit: None, nvme: None, speed: (0.0, 0.0) },
];

/// Letter, used and size, GB.
const VOLUMES: [(&str, f64, f64); 3] = [("C", 1240.0, 1862.0), ("D", 402.0, 931.0), ("E", 6350.0, 7451.0)];

pub(super) fn read(l: &Load) -> Vec<SensorReading> {
    let mut out = Vec::new();
    for d in &DRIVES {
        let mut r = |what: &str, kind, label: &str, value, unit| {
            out.push(reading(format!("{}/{what}", d.id), d.name, kind, label, value, unit));
        };
        let temp = d.temp.0 + (d.temp.1 - d.temp.0) * l.pct / 100.0 + l.wobble * 0.4;
        r("temp", K::Temperature, "Temperature", round(temp, 1.0), "°C");
        if let Some(limit) = d.limit {
            r("temp_limit", K::Temperature, "Temperature limit", limit, "°C");
        }
        if let Some((used, spare)) = d.nvme {
            r("life_used", K::Load, "Life used", used, "%");
            r("spare", K::Load, "Spare left", spare, "%");
        }
        r("warning", K::Other, "Health warning", 0.0, "");
        // A game loads in bursts.
        let burst = (l.pct / 100.0).powi(2) * (0.6 + l.wobble * 0.4).max(0.0);
        r("read", K::Throughput, "Read", round(d.speed.0 * burst, 0.1), "MB/s");
        r("write", K::Throughput, "Write", round(d.speed.1 * burst, 0.1), "MB/s");
    }
    for (letter, used, size) in VOLUMES {
        let id = letter.to_ascii_lowercase();
        let pct = round(used / size * 100.0, 0.1);
        out.push(reading(format!("volume/{id}/used"), "Volumes", K::Load, &format!("{letter}: used"), pct, "%"));
        out.push(reading(format!("volume/{id}/free"), "Volumes", K::Data, &format!("{letter}: free"), size - used, "GB"));
    }
    out
}
