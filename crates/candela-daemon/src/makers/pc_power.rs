//! Whether this PC runs on its battery, before a firmware update: a laptop that
//! switches itself off in the middle leaves a device that has to be rescued. One
//! call to Windows (`GetSystemPowerStatus`), or the files of `/sys/class/power_supply`
//! on Linux; nothing is written. Power that can't be told counts as mains.

#[cfg(target_os = "linux")]
use std::path::Path;

/// Below this charge on battery an update doesn't begin.
pub(super) const LOW: u8 = 30;

/// The PC on its battery.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct OnBattery {
    /// Its charge, when the system says.
    pub(super) percent: Option<u8>,
}

/// Whether the PC runs on its battery now; `None` on mains, without a battery, or
/// when the system doesn't say.
pub(super) fn read() -> Option<OnBattery> {
    imp()
}

/// Why an update doesn't begin on `power`, if it doesn't.
pub(super) fn refuses(power: Option<OnBattery>) -> Option<String> {
    let p = power?;
    p.percent
        .is_some_and(|n| n < LOW)
        .then(|| format!("Plug the laptop in first: its battery is at {} %", p.percent.unwrap_or_default()))
}

/// What `GetSystemPowerStatus` says: `ACLineStatus` 0 is battery (1 mains, 255
/// unknown), `BatteryFlag` 128 no battery, `BatteryLifePercent` 255 unknown.
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn of_windows(ac_line: u8, battery_flag: u8, percent: u8) -> Option<OnBattery> {
    (ac_line == 0 && battery_flag != 128).then_some(OnBattery { percent: (percent <= 100).then_some(percent) })
}

/// What the power supplies under `root` (`/sys/class/power_supply`) say: on battery
/// when mains are known and none is online, or without mains entries when the PC's
/// own battery discharges. A mouse's or headset's battery (`scope` Device) doesn't
/// count.
#[cfg(any(target_os = "linux", test))]
fn of_sysfs(root: &std::path::Path) -> Option<OnBattery> {
    let read = |p: std::path::PathBuf| std::fs::read_to_string(p).ok().map(|s| s.trim().to_string());
    let (mut mains, mut online, mut battery) = (false, false, None::<(String, Option<u8>)>);
    for e in std::fs::read_dir(root).ok()?.flatten() {
        let dir = e.path();
        match read(dir.join("type")).as_deref() {
            Some("Mains") => {
                mains = true;
                online |= read(dir.join("online")).as_deref() == Some("1");
            }
            Some("Battery") if read(dir.join("scope")).as_deref() != Some("Device") && battery.is_none() => {
                let status = read(dir.join("status")).unwrap_or_default();
                let percent = read(dir.join("capacity")).and_then(|c| c.parse::<u8>().ok()).filter(|n| *n <= 100);
                battery = Some((status, percent));
            }
            _ => {}
        }
    }
    let (status, percent) = battery?;
    let on_battery = if mains { !online } else { status == "Discharging" };
    on_battery.then_some(OnBattery { percent })
}

#[cfg(windows)]
fn imp() -> Option<OnBattery> {
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    let mut s = SYSTEM_POWER_STATUS::default();
    // SAFETY: `s` is a valid structure for the call to fill.
    unsafe { GetSystemPowerStatus(&mut s) }.ok()?;
    of_windows(s.ACLineStatus, s.BatteryFlag, s.BatteryLifePercent)
}

#[cfg(target_os = "linux")]
fn imp() -> Option<OnBattery> {
    of_sysfs(Path::new("/sys/class/power_supply"))
}

#[cfg(not(any(windows, target_os = "linux")))]
fn imp() -> Option<OnBattery> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_laptop_low_on_battery_refuses_and_unknown_power_counts_as_mains() {
        let at = |n| Some(OnBattery { percent: Some(n) });
        assert!(refuses(at(29)).unwrap().starts_with("Plug the laptop in first"));
        assert_eq!(refuses(at(30)), None);
        assert_eq!(refuses(Some(OnBattery { percent: None })), None);
        assert_eq!(refuses(None), None);
        // Windows: battery, mains, unknown, no battery, unknown charge.
        assert_eq!(of_windows(0, 1, 25), at(25));
        assert_eq!(of_windows(1, 1, 25), None);
        assert_eq!(of_windows(255, 1, 25), None);
        assert_eq!(of_windows(0, 128, 255), None);
        assert_eq!(of_windows(0, 8, 255), Some(OnBattery { percent: None }));
    }

    #[test]
    fn linux_reads_mains_and_the_pcs_own_battery_only() {
        let root = std::env::temp_dir().join(format!("candela-pc-power-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let supply = |name: &str, files: &[(&str, &str)]| {
            let d = root.join(name);
            std::fs::create_dir_all(&d).unwrap();
            for (f, v) in files {
                std::fs::write(d.join(f), format!("{v}\n")).unwrap();
            }
        };
        // A desktop with only a mouse's battery: mains.
        supply("hidpp_battery_0", &[("type", "Battery"), ("scope", "Device"), ("status", "Discharging"), ("capacity", "12")]);
        assert_eq!(of_sysfs(&root), None);
        supply("BAT0", &[("type", "Battery"), ("status", "Discharging"), ("capacity", "22")]);
        assert_eq!(of_sysfs(&root), Some(OnBattery { percent: Some(22) }));
        supply("AC", &[("type", "Mains"), ("online", "1")]);
        assert_eq!(of_sysfs(&root), None);
        supply("AC", &[("type", "Mains"), ("online", "0")]);
        assert_eq!(of_sysfs(&root), Some(OnBattery { percent: Some(22) }));
        assert_eq!(of_sysfs(&root.join("nothing")), None);
        std::fs::remove_dir_all(&root).unwrap();
    }
}
