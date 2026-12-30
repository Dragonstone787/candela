//! Linux: whether the kernel's own driver for these power supplies has the one at a
//! hidraw node. That driver talks to the power supply whenever a program reads its
//! hwmon values, and raw HID at the same time gets misaligned answers (section 12),
//! so Candela then leaves the HID device alone: its readings come from the kernel's
//! hwmon device, `corsairpsu`, which Candela's sensors already read (section 1).
//!
//! Two signs are checked, either is enough: the HID device's bound driver is the
//! kernel's `corsair-psu`, or an hwmon device named `corsairpsu` hangs off the HID
//! device. The description names the hwmon device; the driver's name in sysfs is
//! Candela's reading of it (open question 28).

use std::path::Path;

/// The kernel driver's name, as the HID device's `driver` link shows it.
pub(crate) const KERNEL_DRIVER: &str = "corsair-psu";
/// The name of the hwmon device the kernel driver registers (section 1).
pub(crate) const HWMON_NAME: &str = "corsairpsu";

/// The parts of sysfs the check reads, so tests can stand in for it.
pub(crate) trait Sysfs {
    /// The last part of where the link at `path` points.
    fn link_name(&self, path: &Path) -> Option<String>;
    /// The names in the directory at `path` (none if there is none).
    fn entries(&self, path: &Path) -> Vec<String>;
    /// The text of the file at `path`.
    fn read(&self, path: &Path) -> Option<String>;
}

/// The real sysfs.
#[cfg(target_os = "linux")]
pub(crate) struct Real;

#[cfg(target_os = "linux")]
impl Sysfs for Real {
    fn link_name(&self, path: &Path) -> Option<String> {
        let target = std::fs::read_link(path).ok()?;
        Some(target.file_name()?.to_string_lossy().into_owned())
    }

    fn entries(&self, path: &Path) -> Vec<String> {
        std::fs::read_dir(path)
            .map(|dir| {
                dir.filter_map(|e| e.ok())
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default()
    }

    fn read(&self, path: &Path) -> Option<String> {
        std::fs::read_to_string(path).ok()
    }
}

/// Whether the kernel's driver has the power supply: its driver is bound to the HID
/// device (`driver`, the bound driver's name), or one of the hwmon devices under it
/// (`hwmon`, their names) is the kernel driver's.
pub(crate) fn bound(driver: Option<&str>, hwmon: &[String]) -> bool {
    driver == Some(KERNEL_DRIVER) || hwmon.iter().any(|n| n.trim() == HWMON_NAME)
}

/// Why Candela leaves the power supply at `hidraw` (`/dev/hidrawN`) alone, when the
/// kernel's driver has it; `None` when Candela may open it.
pub(crate) fn owner(fs: &dyn Sysfs, hidraw: &str) -> Option<String> {
    let node = Path::new(hidraw).file_name()?;
    let device = Path::new("/sys/class/hidraw").join(node).join("device");
    let driver = fs.link_name(&device.join("driver"));
    let hwmon = device.join("hwmon");
    let names: Vec<String> = fs
        .entries(&hwmon)
        .into_iter()
        .filter_map(|entry| fs.read(&hwmon.join(entry).join("name")))
        .collect();
    bound(driver.as_deref(), &names).then(|| {
        format!(
            "Linux's {KERNEL_DRIVER} driver has this power supply, so Candela leaves it alone; the \
             kernel's readings of it are on the Sensors page, under Corsair PSU"
        )
    })
}
