//! Linux: the drives the kernel has and how much each reads and writes, from
//! `/sys/block` and `/proc/diskstats`. Neither asks a drive anything.

use super::{Identity, Speed, drive_name, identities};
use candela_core::SensorReading;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

/// The kernel counts in these, whatever the drive's own are.
const SECTOR: u64 = 512;

/// A drive with its name in `/proc/diskstats` (`nvme0n1`).
pub(crate) struct Disk {
    device: String,
    identity: Identity,
    speed: Speed,
}

/// What was read and written since the PC started, sectors.
pub(crate) type Sectors = (u64, u64);

/// The numbers of each disk and partition in `/proc/diskstats`.
pub(crate) fn sectors<'a>(diskstats: &'a str) -> HashMap<&'a str, Sectors> {
    let line = |l: &'a str| {
        let mut f = l.split_ascii_whitespace();
        let name = f.nth(2)?;
        // Reads, reads merged, sectors read, ms reading, writes, writes merged, sectors written.
        Some((name, (f.nth(2)?.parse().ok()?, f.nth(3)?.parse().ok()?)))
    };
    diskstats.lines().filter_map(line).collect()
}

/// Looks for the drives in `block` (`/sys/block`); one that `old` has keeps its
/// counters.
pub(crate) fn find(block: &Path, mut old: Vec<Disk>) -> Vec<Disk> {
    let mut found: Vec<(PathBuf, String, (String, String))> = std::fs::read_dir(block)
        .into_iter()
        .flatten()
        .filter_map(|e| {
            let device = e.ok()?.file_name().into_string().ok()?;
            let dir = block.join(&device);
            let place = std::fs::canonicalize(dir.join("device")).ok()?;
            Some((place, about(&dir, &device)?)).map(|(p, a)| (p, device, a))
        })
        .collect();
    // hwmon numbers the drives of one model in this order.
    found.sort();
    let of: Vec<(String, String)> = found.iter().map(|f| f.2.clone()).collect();
    let mut out = Vec::with_capacity(found.len());
    for ((_, device, _), identity) in found.into_iter().zip(identities(&of)) {
        let same = old.iter().position(|d| d.device == device && d.identity == identity);
        out.push(match same {
            Some(i) => old.swap_remove(i),
            None => Disk { device, identity, speed: Speed::default() },
        });
    }
    out
}

/// The name of the drive at `dir` and what tells it from another of its model; None for what
/// isn't one: DVD and floppy drives, sticks and card readers, a memory card's boot partitions.
fn about(dir: &Path, device: &str) -> Option<(String, String)> {
    let read = |what: &str| std::fs::read_to_string(dir.join(what)).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    let is = |what: &str| read(what).as_deref() == Some("1");
    let other = ["sr", "fd", "loop"].iter().any(|p| device.starts_with(p)) || device.contains("boot") || device.contains("rpmb");
    if other || is("removable") || is("hidden") || read("size").is_none_or(|s| s == "0") {
        return None;
    }
    let model = read("device/model").or_else(|| read("device/name"));
    let name = drive_name(read("device/vendor").as_deref(), model.as_deref());
    let number = ["wwid", "device/wwid", "device/serial", "serial", "size"].iter().find_map(|w| read(w));
    Some((name, number.unwrap_or_default()))
}

/// Appends the drives' speeds.
pub(crate) fn poll(disks: &mut [Disk], sectors: &HashMap<&str, Sectors>, now: Instant, out: &mut Vec<SensorReading>) {
    for d in disks {
        if let Some((read, written)) = sectors.get(d.device.as_str()) {
            let bytes = (read.saturating_mul(SECTOR), written.saturating_mul(SECTOR));
            d.speed.poll(&d.identity, bytes, now, out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempTree;
    use std::time::Duration;

    #[test]
    fn reads_the_sectors() {
        let s = sectors(" 259 0 nvme0n1 100 1 2048 5 200 2 4096 9 0 4 14 0 0 0 0 0 0\n 8 0 sda 1 2\n\n");
        assert_eq!(s, HashMap::from([("nvme0n1", (2048, 4096))]));
    }

    /// Two NVMe drives of one model, a hard disk, a USB stick, a DVD drive, a second
    /// path to an NVMe drive, and a mapped volume (no device).
    fn tree() -> TempTree {
        let t = TempTree::new("disks");
        for (n, slot, serial) in [("nvme0n1", "pci1/nvme0", "S1"), ("nvme1n1", "pci0/nvme1", "S2")] {
            t.file(&format!("devices/{slot}/model"), "Samsung SSD 990 PRO 2TB                \n");
            t.file(&format!("devices/{slot}/serial"), &format!("{serial}\n"));
            t.link(&format!("block/{n}/device"), &format!("devices/{slot}"));
            t.file(&format!("block/{n}/size"), "3907029168\n");
            t.file(&format!("block/{n}/removable"), "0\n");
        }
        t.file("devices/ata1/vendor", "ATA     \n");
        t.file("devices/ata1/model", "ST4000DM004\n");
        for n in ["sda", "sdb", "sr0", "nvme0c0n1", "sdz"] {
            t.link(&format!("block/{n}/device"), "devices/ata1");
            t.file(&format!("block/{n}/size"), if n == "sdz" { "0\n" } else { "100\n" });
        }
        t.file("block/sdb/removable", "1\n");
        t.file("block/nvme0c0n1/hidden", "1\n");
        t.file("block/dm-0/size", "100\n");
        t
    }

    #[test]
    fn finds_the_drives() {
        let t = tree();
        let disks = find(&t.path("block"), Vec::new());
        let seen: Vec<(&str, &str)> = disks.iter().map(|d| (d.device.as_str(), d.identity.name.as_str())).collect();
        let want = [("sda", "ST4000DM004"), ("nvme1n1", "Samsung SSD 990 PRO 2TB"), ("nvme0n1", "Samsung SSD 990 PRO 2TB #2")];
        assert_eq!(seen, want, "in the order of their places, as hwmon");
        assert_ne!(disks[1].identity.id, disks[2].identity.id);
    }

    #[test]
    fn reads_each_drives_speed() {
        let t = tree();
        let mut disks = find(&t.path("block"), Vec::new());
        let t0 = Instant::now();
        let at = |disks: &mut [Disk], sec: u64, read: u64, written: u64| {
            let mut out = Vec::new();
            poll(disks, &HashMap::from([("nvme1n1", (read, written)), ("dm-0", (9, 9))]), t0 + Duration::from_secs(sec), &mut out);
            out
        };
        assert!(at(&mut disks, 0, 1000, 1000).is_empty(), "no speed from one look");
        let r = at(&mut disks, 1, 1000 + 2_000_000, 1000);
        let id = disks[1].identity.id.clone();
        let seen: Vec<(String, f64, &str)> = r.iter().map(|r| (r.id.clone(), r.value, r.unit.as_str())).collect();
        assert_eq!(seen, [(format!("{id}/read"), 1024.0, "MB/s"), (format!("{id}/write"), 0.0, "MB/s")]);
        assert_eq!(r[0].hardware, "Samsung SSD 990 PRO 2TB");
        // Looked for again, the counters go on.
        let mut disks = find(&t.path("block"), disks);
        assert_eq!(at(&mut disks, 2, 1000 + 2_000_000, 1000).len(), 2);
    }

    /// This machine's own drives, read-only.
    #[test]
    fn finds_this_machines_drives() {
        let disks = find(Path::new("/sys/block"), Vec::new());
        assert!(disks.iter().all(|d| !d.device.starts_with("dm-") && !d.device.starts_with("loop") && !d.identity.name.is_empty()));
    }
}
