//! AMD and Intel cards on Linux, read from sysfs (description 10.1): Candela's
//! GPU service reads NVIDIA cards (NVML) and AMD cards on Windows (ADLX), and on
//! Linux the hwmon files of `amdgpu`, `i915` and `xe` are what there is to read.
//! Reads files only, never writes one.
//!
//! | value | amdgpu | i915 | xe |
//! |---|---|---|---|
//! | core clock | hwmon `freq1_input` (Hz) | `gt_act_freq_mhz` | `device/tile0/gt0/freq0/act_freq` |
//! | voltage | hwmon `in0_input` (mV) | hwmon `in0_input` (Arc) | hwmon `in1_input` |
//! | power | hwmon `power1_average`, else `power1_input` (µW) | – | – |
//! | power limit | hwmon `power1_cap` (µW) | – | – |
//! | temperatures | hwmon `temp*_input` by label (edge, junction, mem) | hwmon `temp1_input` | hwmon `temp*_input` |
//! | load | `device/gpu_busy_percent` | – | – |
//!
//! Intel's power would come from energy counters over time; it isn't read here.

use crate::coverage::Sample;
use crate::logs::{PciAddr, Vendor};
use std::fs;
use std::path::{Path, PathBuf};

/// A card found in sysfs.
#[derive(Clone, Debug, PartialEq)]
pub struct SysfsCard {
    /// `drm:0000:03:00.0`.
    pub id: String,
    pub vendor: Vendor,
    pub device_id: u32,
    pub pci: PciAddr,
    /// The kernel driver: `amdgpu`, `i915` or `xe`.
    pub driver: String,
    pub name: String,
    /// `/sys/class/drm/cardN`.
    pub dir: PathBuf,
}

fn read(p: &Path) -> Option<String> {
    fs::read_to_string(p).ok().map(|s| s.trim().to_string())
}

fn read_num(p: &Path) -> Option<f64> {
    read(p)?.parse().ok()
}

fn hex(p: &Path) -> Option<u32> {
    u32::from_str_radix(read(p)?.trim_start_matches("0x"), 16).ok()
}

/// The AMD and Intel cards under `root` (`/sys/class/drm` on a real system).
pub fn cards(root: &Path) -> Vec<SysfsCard> {
    let Ok(dir) = fs::read_dir(root) else {
        return Vec::new();
    };
    let mut out: Vec<SysfsCard> = Vec::new();
    for entry in dir.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        // `card0`, not `card0-DP-1` (connectors) or `renderD128`.
        if !name.starts_with("card") || !name[4..].chars().all(|c| c.is_ascii_digit()) || name.len() == 4 {
            continue;
        }
        let dev = entry.path().join("device");
        let Some(vendor) = hex(&dev.join("vendor")).and_then(Vendor::of_pci) else {
            continue;
        };
        if vendor == Vendor::Nvidia {
            continue;
        }
        let uevent = read(&dev.join("uevent")).unwrap_or_default();
        let field = |k: &str| uevent.lines().find_map(|l| l.strip_prefix(k)).map(str::to_string);
        let (Some(slot), Some(driver)) = (field("PCI_SLOT_NAME="), field("DRIVER=")) else {
            continue;
        };
        let Some(pci) = PciAddr::parse(&slot) else { continue };
        if !matches!(driver.as_str(), "amdgpu" | "i915" | "xe") {
            continue;
        }
        let device_id = hex(&dev.join("device")).unwrap_or(0);
        let product = read(&dev.join("product_name")).filter(|n| !n.is_empty());
        let name = product.unwrap_or_else(|| format!("{} GPU ({:04x}:{:04x})", vendor.name(), vendor.pci_id(), device_id));
        if out.iter().any(|c| c.pci == pci) {
            continue;
        }
        out.push(SysfsCard { id: format!("drm:{slot}"), vendor, device_id, pci, driver, name, dir: entry.path() });
    }
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out
}

/// The card's hwmon folder.
fn hwmon(card: &SysfsCard) -> Option<PathBuf> {
    fs::read_dir(card.dir.join("device").join("hwmon")).ok()?.flatten().map(|e| e.path()).next()
}

/// Whether the card's driver reports its core voltage.
pub fn voltage_readable(card: &SysfsCard) -> bool {
    hwmon(card).is_some_and(|h| h.join("in0_input").exists() || h.join("in1_input").exists())
}

/// Reads the card now.
pub fn read_card(card: &SysfsCard, at_ms: i64) -> Sample {
    let mut s = Sample { at_ms, ..Sample::default() };
    let dev = card.dir.join("device");
    let hw = hwmon(card);
    match card.driver.as_str() {
        "amdgpu" => {
            if let Some(h) = &hw {
                s.clock_mhz = read_num(&h.join("freq1_input")).map(|hz| hz / 1e6);
                s.mem_clock_mhz = read_num(&h.join("freq2_input")).map(|hz| hz / 1e6);
                s.voltage_mv = read_num(&h.join("in0_input"));
                s.power_w = read_num(&h.join("power1_average")).or_else(|| read_num(&h.join("power1_input"))).map(|uw| uw / 1e6);
                s.power_limit_w = read_num(&h.join("power1_cap")).map(|uw| uw / 1e6).filter(|w| *w > 0.0);
            }
            s.load_pct = read_num(&dev.join("gpu_busy_percent"));
        }
        "i915" => {
            s.clock_mhz = read_num(&card.dir.join("gt_act_freq_mhz"));
            s.voltage_mv = hw.as_ref().and_then(|h| read_num(&h.join("in0_input")));
        }
        _ => {
            s.clock_mhz = read_num(&dev.join("tile0/gt0/freq0/act_freq"));
            s.voltage_mv = hw.as_ref().and_then(|h| read_num(&h.join("in1_input")).or_else(|| read_num(&h.join("in0_input"))));
        }
    }
    if let Some(h) = &hw {
        for i in 1..=8 {
            let Some(t) = read_num(&h.join(format!("temp{i}_input"))).map(|m| m / 1000.0) else {
                continue;
            };
            let label = read(&h.join(format!("temp{i}_label"))).unwrap_or_default().to_ascii_lowercase();
            match label.as_str() {
                "junction" | "hotspot" => s.hotspot_c = Some(t),
                "mem" | "vram" => s.mem_temp_c = Some(t),
                "edge" | "" if s.temp_c.is_none() => s.temp_c = Some(t),
                _ if s.temp_c.is_none() => s.temp_c = Some(t),
                _ => {}
            }
        }
    }
    s.cleaned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(p: &Path, text: &str) {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    }

    #[test]
    fn finds_amd_and_intel_cards_and_reads_them() {
        let root = std::env::temp_dir().join(format!("candela-gputest-sysfs-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let amd = root.join("card1/device");
        put(&amd.join("vendor"), "0x1002\n");
        put(&amd.join("device"), "0x744c\n");
        put(&amd.join("uevent"), "DRIVER=amdgpu\nPCI_SLOT_NAME=0000:03:00.0\n");
        put(&amd.join("gpu_busy_percent"), "97\n");
        let h = amd.join("hwmon/hwmon4");
        put(&h.join("freq1_input"), "2498000000\n");
        put(&h.join("in0_input"), "1050\n");
        put(&h.join("power1_average"), "338000000\n");
        put(&h.join("power1_cap"), "339000000\n");
        put(&h.join("temp1_input"), "63000\n");
        put(&h.join("temp1_label"), "edge\n");
        put(&h.join("temp2_input"), "86000\n");
        put(&h.join("temp2_label"), "junction\n");
        put(&h.join("temp3_input"), "74000\n");
        put(&h.join("temp3_label"), "mem\n");
        // An NVIDIA card and a connector are left out.
        put(&root.join("card0/device/vendor"), "0x10de\n");
        put(&root.join("card1-DP-1/status"), "connected\n");
        let intel = root.join("card2");
        put(&intel.join("device/vendor"), "0x8086\n");
        put(&intel.join("device/device"), "0x56a0\n");
        put(&intel.join("device/uevent"), "DRIVER=i915\nPCI_SLOT_NAME=0000:00:02.0\n");
        put(&intel.join("gt_act_freq_mhz"), "2400\n");
        let found = cards(&root);
        assert_eq!(found.len(), 2);
        let a = &found[0];
        assert_eq!((a.id.as_str(), a.vendor, a.device_id, a.driver.as_str()), ("drm:0000:00:02.0", Vendor::Intel, 0x56a0, "i915"));
        let b = &found[1];
        assert_eq!((b.vendor, b.pci.bus, b.name.as_str()), (Vendor::Amd, 3, "AMD GPU (1002:744c)"));
        assert!(voltage_readable(b) && !voltage_readable(a));
        let s = read_card(b, 5);
        assert_eq!(s.clock_mhz, Some(2498.0));
        assert_eq!((s.voltage_mv, s.power_w, s.load_pct), (Some(1050.0), Some(338.0), Some(97.0)));
        assert_eq!((s.temp_c, s.hotspot_c, s.mem_temp_c), (Some(63.0), Some(86.0), Some(74.0)));
        // The driver doesn't say what holds the clock: 338 of 339 W is at the limit.
        assert_eq!((s.power_limit_w, s.limited()), (Some(339.0), Some(true)));
        assert_eq!(read_card(a, 5).clock_mhz, Some(2400.0));
        let _ = fs::remove_dir_all(&root);
    }
}
