//! CPU package power from RAPL energy counters (`/sys/class/powercap`).
//!
//! Intel and AMD CPUs both expose `intel-rapl:N` zones. The counters are
//! readable by root only on most distributions; without access the zones are
//! skipped silently.

use crate::util::{parse_int, read_trimmed, reading};
use candela_core::{SensorKind, SensorReading};
use std::fs::File;
use std::os::unix::fs::FileExt;
use std::path::Path;
use std::time::Instant;

struct Zone {
    id: String,
    label: String,
    hardware: String,
    file: File,
    max_range_uj: u64,
    last: Option<(u64, Instant)>,
}

/// The readable RAPL zones of this machine.
pub(super) struct Rapl {
    zones: Vec<Zone>,
}

impl Rapl {
    /// Finds the readable zones under `class_dir` (normally `/sys/class/powercap`).
    pub(super) fn discover(class_dir: &Path, cpu_name: &str) -> Self {
        let mut dirs: Vec<_> = match std::fs::read_dir(class_dir) {
            Ok(d) => d
                .flatten()
                .filter_map(|e| {
                    let name = e.file_name().to_string_lossy().into_owned();
                    // "intel-rapl-mmio" duplicates the package zone through MMIO.
                    name.starts_with("intel-rapl:").then(|| (name, e.path()))
                })
                .collect(),
            Err(_) => Vec::new(),
        };
        dirs.sort();
        let packages = dirs
            .iter()
            .filter(|(_, p)| {
                read_trimmed(&p.join("name")).is_some_and(|n| n.starts_with("package"))
            })
            .count();
        let mut zones = Vec::new();
        for (dir_name, path) in dirs {
            let Some(zone_name) = read_trimmed(&path.join("name")) else {
                continue;
            };
            let Ok(file) = File::open(path.join("energy_uj")) else {
                tracing::debug!("RAPL zone {dir_name} is not readable (needs root)");
                continue;
            };
            let max_range_uj = read_trimmed(&path.join("max_energy_range_uj"))
                .and_then(|t| t.parse().ok())
                .unwrap_or(u64::MAX);
            let (label, hardware) = match zone_name.as_str() {
                n if n.starts_with("package") => {
                    let label = if packages > 1 {
                        format!("Package {} power", n.trim_start_matches("package-"))
                    } else {
                        "Package power".to_string()
                    };
                    (label, cpu_name.to_string())
                }
                "core" => ("Cores power".to_string(), cpu_name.to_string()),
                "uncore" => ("Uncore power".to_string(), cpu_name.to_string()),
                "dram" => ("DRAM power".to_string(), cpu_name.to_string()),
                "psys" => ("Platform power".to_string(), "System".to_string()),
                other => (format!("{other} power"), cpu_name.to_string()),
            };
            zones.push(Zone {
                id: format!("powercap/{dir_name}/power"),
                label,
                hardware,
                file,
                max_range_uj,
                last: None,
            });
        }
        Self { zones }
    }

    /// Whether no zone is readable.
    pub(super) fn is_empty(&self) -> bool {
        self.zones.is_empty()
    }

    /// Appends one power reading per zone (from the second call on).
    pub(super) fn read(&mut self, out: &mut Vec<SensorReading>) {
        for zone in &mut self.zones {
            let mut buf = [0u8; 32];
            let Ok(n) = zone.file.read_at(&mut buf, 0) else {
                continue;
            };
            let Some(now_uj) = parse_int(&buf[..n]).and_then(|v| u64::try_from(v).ok()) else {
                continue;
            };
            let now = Instant::now();
            if let Some(power) = zone.last.and_then(|(prev_uj, prev_t)| {
                power_watts(
                    prev_uj,
                    now_uj,
                    zone.max_range_uj,
                    (now - prev_t).as_secs_f64(),
                )
            }) {
                out.push(reading(
                    zone.id.clone(),
                    zone.hardware.clone(),
                    SensorKind::Power,
                    zone.label.clone(),
                    power,
                    "W",
                ));
            }
            zone.last = Some((now_uj, now));
        }
    }
}

/// Average power between two energy counter samples, handling the counter wrapping
/// at `max_range_uj`. `None` for intervals too short to be meaningful.
fn power_watts(prev_uj: u64, now_uj: u64, max_range_uj: u64, seconds: f64) -> Option<f64> {
    if seconds < 0.05 {
        return None;
    }
    let delta = if now_uj >= prev_uj {
        now_uj - prev_uj
    } else {
        max_range_uj.saturating_sub(prev_uj).saturating_add(now_uj)
    };
    let watts = delta as f64 / 1e6 / seconds;
    watts.is_finite().then_some(watts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempTree;

    #[test]
    fn computes_power_with_wraparound() {
        assert_eq!(
            power_watts(1_000_000, 51_000_000, u64::MAX, 1.0),
            Some(50.0)
        );
        // Counter wrapped at 262143328850 µJ.
        let max = 262_143_328_850;
        let p = power_watts(max - 10_000_000, 30_000_000, max, 0.5).unwrap();
        assert!((p - 80.0).abs() < 1e-9);
        assert_eq!(power_watts(0, 10, max, 0.0), None);
    }

    #[test]
    fn discovers_readable_zones() {
        let t = TempTree::new("rapl");
        t.file("powercap/intel-rapl:0/name", "package-0\n");
        t.file("powercap/intel-rapl:0/energy_uj", "100000000\n");
        t.file(
            "powercap/intel-rapl:0/max_energy_range_uj",
            "262143328850\n",
        );
        t.file("powercap/intel-rapl:0:0/name", "core\n");
        t.file("powercap/intel-rapl:0:0/energy_uj", "50000000\n");
        t.file("powercap/intel-rapl-mmio:0/name", "package-0\n");
        t.file("powercap/intel-rapl-mmio:0/energy_uj", "1000000\n");
        let mut rapl = Rapl::discover(&t.path("powercap"), "AMD Ryzen 9 7950X3D");
        assert_eq!(rapl.zones.len(), 2);
        let mut out = Vec::new();
        rapl.read(&mut out);
        assert!(out.is_empty(), "the first sample gives no power yet");
        // Pretend the previous sample was taken 1 s earlier with 40 J less.
        for z in &mut rapl.zones {
            let (uj, t) = z.last.unwrap();
            z.last = Some((uj - 40_000_000, t - std::time::Duration::from_secs(1)));
        }
        rapl.read(&mut out);
        assert_eq!(out.len(), 2);
        let pkg = out
            .iter()
            .find(|r| r.id == "powercap/intel-rapl:0/power")
            .unwrap();
        assert_eq!(pkg.label, "Package power");
        assert_eq!(pkg.hardware, "AMD Ryzen 9 7950X3D");
        assert!((pkg.value - 40.0).abs() < 1.0, "{}", pkg.value);
    }
}
