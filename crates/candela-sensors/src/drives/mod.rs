//! The PC's drives, without a driver and without administrator rights where the
//! system allows: how much each reads and writes, how full each volume is, and on
//! Windows each drive's temperature and health (`windows.rs`). On Linux the kernel's own hwmon chips give the
//! temperature (`crate::hwmon`) and the health takes root, so it isn't read.
//!
//! Ids: `drive/<model>-<hash>/temp`, `volume/c/used`. The hash is of the drive's
//! serial number, so the id stays the same in another slot or after a restart; the
//! number itself is never in an id, a name or the log.
//!
//! Nothing here writes to a drive. The speeds come from the system's own counters
//! each second; the temperature is read every [`TEMP_EVERY`],
//! the health every [`HEALTH_EVERY`] and the free space every [`SPACE_EVERY`]; hard
//! disks only while they work (`pace.rs`).

#[cfg(target_os = "linux")]
mod disks;
#[cfg(target_os = "linux")]
mod linux;
pub(crate) mod nvme;
pub(crate) mod pace;
// Built everywhere so its tests run anywhere; it reads on Windows only.
#[cfg_attr(not(windows), allow(dead_code))]
mod storage;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "linux")]
pub(crate) use linux::Drives;
#[cfg(windows)]
pub(crate) use windows::Drives;

use crate::rate::Rate;
use crate::util::{reading, sanitize_id, short_hash};
use candela_core::{SensorKind, SensorReading};
use nvme::Health;
use pace::{Paced, Rest};
use std::time::{Duration, Instant};
use storage::Temperature;

pub(crate) const TEMP_EVERY: Duration = Duration::from_secs(5);
const HEALTH_EVERY: Duration = Duration::from_secs(300);
const SPACE_EVERY: Duration = Duration::from_secs(60);
/// Volumes smaller than this hold nothing of the user's (boot and recovery ones).
const MIN_VOLUME: u64 = 1 << 30;

/// A drive's name from its vendor and model as the system has them. "ATA" and
/// "NVMe" say how it is connected, not who made it.
pub(crate) fn drive_name(vendor: Option<&str>, model: Option<&str>) -> String {
    match (vendor.map(str::trim), model.map(str::trim)) {
        (Some(v), Some(m)) if !v.is_empty() && !matches!(v, "ATA" | "NVMe") && !m.starts_with(v) => format!("{v} {m}"),
        (_, Some(m)) if !m.is_empty() => m.to_string(),
        _ => "Drive".to_string(),
    }
}

/// Whether a drive's own warning limit can be one.
pub(crate) fn plausible_limit(celsius: f64) -> bool {
    (40.0..=120.0).contains(&celsius)
}

/// What a drive is known by.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Identity {
    /// `drive/<model>-<hash>`.
    pub id: String,
    pub name: String,
}

/// The identities of drives given by name and serial number (or whatever else tells
/// two apart), in the order given: those of one model are numbered, as hwmon's are.
pub(crate) fn identities(drives: &[(String, String)]) -> Vec<Identity> {
    let mut out: Vec<Identity> = Vec::with_capacity(drives.len());
    for (i, (name, serial)) in drives.iter().enumerate() {
        let same = drives[..i].iter().filter(|(n, _)| n == name).count();
        let model = sanitize_id(&name.to_ascii_lowercase());
        let base = format!("drive/{model}-{}", short_hash(format!("{name}\n{serial}").as_bytes()));
        // Two that say the same number, or none.
        let twins = drives[..i].iter().filter(|d| *d == &drives[i]).count();
        out.push(Identity {
            id: if twins > 0 { format!("{base}-{}", twins + 1) } else { base },
            name: if same > 0 { format!("{name} #{}", same + 1) } else { name.clone() },
        });
    }
    out
}

/// How much a drive reads and writes.
#[derive(Debug, Default)]
pub(crate) struct Speed {
    read: Rate,
    written: Rate,
}

impl Speed {
    /// `transferred`: the bytes read and written so far, by the system's count.
    pub(crate) fn poll(&mut self, of: &Identity, transferred: (u64, u64), now: Instant, out: &mut Vec<SensorReading>) {
        let speeds = [("read", "Read", self.read.step(transferred.0, now)), ("write", "Write", self.written.step(transferred.1, now))];
        for (what, label, speed) in speeds {
            if let Some(bytes) = speed {
                out.push(reading(format!("{}/{what}", of.id), of.name.as_str(), SensorKind::Throughput, label, bytes / 1e6, "MB/s"));
            }
        }
    }
}

/// What a drive can be asked. Each answer is a command to the drive.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) trait Ask {
    fn temperature(&mut self) -> Option<Temperature>;
    fn health(&mut self) -> Option<Health>;
}

/// A drive, and what it last said.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) struct Drive<A> {
    pub identity: Identity,
    pub ask: A,
    /// A hard disk's rest; `None` for a drive without a motor.
    rest: Option<Rest>,
    temp: Paced<Temperature>,
    health: Paced<Health>,
    speed: Speed,
}

#[cfg_attr(not(windows), allow(dead_code))]
impl<A: Ask> Drive<A> {
    /// `spins`: a hard disk; `up`: how long the PC has been running.
    pub(crate) fn new(identity: Identity, ask: A, spins: bool, up: Duration, now: Instant) -> Self {
        Self {
            identity,
            ask,
            rest: spins.then(|| Rest::new(up, now)),
            temp: Paced::new(TEMP_EVERY),
            health: Paced::new(HEALTH_EVERY),
            speed: Speed::default(),
        }
    }

    /// Whether it may be asked something now.
    pub(crate) fn awake(&self, now: Instant) -> bool {
        self.rest.as_ref().is_none_or(|r| r.works(now))
    }

    /// Asks what is due and appends the readings. `transferred`: the bytes it read
    /// and wrote so far.
    pub(crate) fn poll(&mut self, transferred: Option<(u64, u64)>, now: Instant, out: &mut Vec<SensorReading>) {
        if let (Some(rest), Some((read, written))) = (&mut self.rest, transferred) {
            rest.saw(read.wrapping_add(written), now);
        }
        if self.awake(now) {
            if self.health.due(now) {
                let answer = self.ask.health();
                self.health.keep(answer, now);
            }
            if self.temp.due(now) {
                let answer = self.ask.temperature();
                self.temp.keep(answer, now);
            }
        }
        self.readings(out);
        if let Some(t) = transferred {
            self.speed.poll(&self.identity, t, now, out);
        }
    }

    fn readings(&self, out: &mut Vec<SensorReading>) {
        use SensorKind as K;
        let Identity { id, name } = &self.identity;
        let mut push = |what: &str, kind: K, label: &str, value: f64, unit: &str| {
            out.push(reading(format!("{id}/{what}"), name.as_str(), kind, label, value, unit));
        };
        if let Some(t) = self.temp.value() {
            push("temp", K::Temperature, "Temperature", t.now, "°C");
            if let Some(limit) = t.warn {
                push("temp_limit", K::Temperature, "Temperature limit", limit, "°C");
            }
        }
        if let Some(h) = self.health.value() {
            if let Some(v) = h.life_used {
                push("life_used", K::Load, "Life used", v, "%");
            }
            if let Some(v) = h.spare {
                push("spare", K::Load, "Spare left", v, "%");
            }
            push("warning", K::Other, "Health warning", f64::from(h.warnings), "");
        }
    }
}

/// How much of a volume is left, bytes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Space {
    pub used: u64,
    /// For the user: some systems keep a share for themselves.
    pub free: u64,
}

/// A volume: a drive letter or a mounted partition.
pub(crate) struct Volume {
    /// `c`, `home`.
    pub key: String,
    /// "C:", "/home".
    pub label: String,
    space: Paced<Space>,
    /// What had been written to where it is when its space was last read.
    written: Option<u64>,
}

impl Volume {
    pub(crate) fn new(key: String, label: String) -> Self {
        Self { key, label, space: Paced::new(SPACE_EVERY), written: None }
    }

    /// Whether nothing is known of its space yet.
    #[cfg(windows)]
    pub(crate) fn unread(&self) -> bool {
        self.space.value().is_none()
    }

    /// Reads its space when a minute has passed and something was written since
    /// (`written` grows with each write; `None`: not known).
    pub(crate) fn poll(&mut self, written: Option<u64>, now: Instant, read: impl FnOnce() -> Option<Space>) {
        if !self.space.due(now) {
            return;
        }
        let answer = match self.space.value() {
            Some(same) if written.is_some() && written == self.written => Some(*same),
            _ => read(),
        };
        self.written = written;
        self.space.keep(answer, now);
    }

    pub(crate) fn readings(&self, out: &mut Vec<SensorReading>) {
        const GIB: f64 = (1u64 << 30) as f64;
        let Some(s) = self.space.value() else {
            return;
        };
        let total = s.used.saturating_add(s.free);
        if total < MIN_VOLUME {
            return;
        }
        let id = |what: &str| format!("volume/{}/{what}", self.key);
        let used = s.used as f64 / total as f64 * 100.0;
        out.push(reading(id("used"), "Volumes", SensorKind::Load, format!("{} used", self.label), used, "%"));
        out.push(reading(id("free"), "Volumes", SensorKind::Data, format!("{} free", self.label), s.free as f64 / GIB, "GB"));
    }
}

/// A drive's temperature with the limit it is judged by.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DriveTemp<'a> {
    pub reading: &'a SensorReading,
    /// °C.
    pub limit: f64,
    /// The drive told the limit itself.
    pub own: bool,
}

/// What a drive that tells no limit is judged by, °C: an NVMe drive slows itself
/// down a little above, other SSDs and hard disks are made for up to about 70.
const NVME_LIMIT: f64 = 80.0;
const OTHER_LIMIT: f64 = 65.0;

/// The temperature of each drive Candela reads itself, with its limit.
pub fn drive_temps(readings: &[SensorReading]) -> Vec<DriveTemp<'_>> {
    let mut temps: Vec<(&str, DriveTemp<'_>)> = Vec::new();
    for r in readings {
        let Some((group, what)) = r.id.rsplit_once('/') else {
            continue;
        };
        let nvme = group.starts_with("hwmon/nvme");
        if (what == "temp" && group.starts_with("drive/")) || (what == "temp1" && (nvme || group.starts_with("hwmon/drivetemp"))) {
            let limit = if nvme { NVME_LIMIT } else { OTHER_LIMIT };
            temps.push((group, DriveTemp { reading: r, limit, own: false }));
        }
    }
    if temps.is_empty() {
        return Vec::new();
    }
    for r in readings {
        let Some((group, what)) = r.id.rsplit_once('/') else {
            continue;
        };
        let limit = matches!(what, "temp_limit" | "temp1_max");
        if !limit && what != "life_used" {
            continue;
        }
        if let Some((_, t)) = temps.iter_mut().find(|(g, _)| *g == group) {
            if limit {
                (t.limit, t.own) = (r.value, true);
            } else if !t.own {
                // Only NVMe drives count their life.
                t.limit = NVME_LIMIT;
            }
        }
    }
    temps.into_iter().map(|(_, t)| t).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(readings: &[SensorReading], id: &str) -> Option<f64> {
        readings.iter().find(|r| r.id.ends_with(id)).map(|r| r.value)
    }

    #[test]
    fn ids_hold_no_serial_number_and_stay_the_same() {
        let d = |name: &str, serial: &str| (name.to_string(), serial.to_string());
        let a = identities(&[d("Samsung SSD 990 PRO 2TB", "S6Z1NJ0W123456"), d("Samsung SSD 990 PRO 2TB", "S6Z1NJ0W999999"), d("ST4000DM004", "ZFN0AAAA")]);
        assert!(a[0].id.starts_with("drive/samsung_ssd_990_pro_2tb-"), "{}", a[0].id);
        assert_eq!(a[0].id.len(), "drive/samsung_ssd_990_pro_2tb-".len() + 8);
        let names: Vec<&str> = a.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names, ["Samsung SSD 990 PRO 2TB", "Samsung SSD 990 PRO 2TB #2", "ST4000DM004"]);
        assert!(a.iter().all(|i| !i.id.to_ascii_lowercase().contains("s6z1") && !i.id.contains("zfn0")));
        // Found in another order after a restart, or without one of them.
        let b = identities(&[d("ST4000DM004", "ZFN0AAAA"), d("Samsung SSD 990 PRO 2TB", "S6Z1NJ0W999999")]);
        assert_eq!((&b[0].id, &b[1].id), (&a[2].id, &a[1].id));
        // Two without a number still get an id each.
        let c = identities(&[d("Disk", ""), d("Disk", "")]);
        assert_eq!(c[1].id, format!("{}-2", c[0].id));
    }

    #[test]
    fn names_a_drive() {
        assert_eq!(drive_name(Some("ATA"), Some("ST4000DM004")), "ST4000DM004");
        assert_eq!(drive_name(Some("WD"), Some("My Passport")), "WD My Passport");
        assert_eq!(drive_name(Some("QEMU"), Some("QEMU HARDDISK")), "QEMU HARDDISK");
        assert_eq!(drive_name(None, Some("CT1000P5PSSD8 ")), "CT1000P5PSSD8");
        assert_eq!(drive_name(Some("ATA"), None), "Drive");
    }

    /// Counts what it is asked.
    #[derive(Default)]
    struct Fake {
        temps: u32,
        healths: u32,
    }

    impl Ask for Fake {
        fn temperature(&mut self) -> Option<Temperature> {
            self.temps += 1;
            Some(Temperature { now: 40.0 + f64::from(self.temps), warn: Some(82.0) })
        }
        fn health(&mut self) -> Option<Health> {
            self.healths += 1;
            Some(Health { warnings: 1, life_used: Some(3.0), spare: Some(100.0), temp: None })
        }
    }

    const S: Duration = Duration::from_secs(1);
    const DAY: Duration = Duration::from_secs(86_400);

    fn drive(spins: bool, t0: Instant) -> Drive<Fake> {
        let identity = Identity { id: "drive/x-1".into(), name: "X".into() };
        Drive::new(identity, Fake::default(), spins, DAY, t0)
    }

    #[test]
    fn a_drive_is_asked_slowly() {
        let t0 = Instant::now();
        let mut d = drive(false, t0);
        let mut last = Vec::new();
        for s in 0..300 {
            last.clear();
            d.poll(None, t0 + s * S, &mut last);
        }
        assert_eq!((d.ask.temps, d.ask.healths), (60, 1), "every 5 s and every 5 minutes");
        let ids: Vec<&str> = last.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, ["drive/x-1/temp", "drive/x-1/temp_limit", "drive/x-1/life_used", "drive/x-1/spare", "drive/x-1/warning"]);
        assert_eq!(at(&last, "/temp"), Some(100.0));
        assert!(last.iter().all(|r| r.hardware == "X"));
    }

    #[test]
    fn a_resting_hard_disk_is_left_alone() {
        let t0 = Instant::now();
        let mut d = drive(true, t0);
        let mut poll = |s: u32, bytes: u64| {
            let mut out = Vec::new();
            d.poll(Some((bytes, 0)), t0 + s * S, &mut out);
            (d.ask.temps, at(&out, "/temp"))
        };
        for s in 0..100 {
            assert_eq!(poll(s, 5), (0, None), "it may sleep");
        }
        assert_eq!(poll(100, 9), (1, Some(41.0)), "it reads something");
        for s in 101..130 {
            poll(s, 9);
        }
        let (asked, _) = poll(130, 9);
        assert_eq!(asked, 6);
        // Then never again, and the last value stays.
        for s in 131..2000 {
            assert_eq!(poll(s, 9), (6, Some(46.0)));
        }
        assert_eq!(poll(2000, 10).0, 7);
    }

    #[test]
    fn a_volumes_space_is_read_each_minute_if_something_was_written() {
        let t0 = Instant::now();
        let mut v = Volume::new("c".into(), "C:".into());
        let mut reads = 0;
        let mut poll = |s: u32, written: Option<u64>| {
            v.poll(written, t0 + s * S, || {
                reads += 1;
                Some(Space { used: 300 << 30, free: 100 << 30 })
            });
            reads
        };
        assert_eq!(poll(0, Some(1)), 1);
        assert_eq!(poll(59, Some(2)), 1);
        assert_eq!(poll(60, Some(2)), 2);
        assert_eq!(poll(120, Some(2)), 2, "nothing written");
        assert_eq!(poll(180, None), 3, "not known");
        let mut out = Vec::new();
        v.readings(&mut out);
        let seen: Vec<(&str, &str, f64, &str)> = out.iter().map(|r| (r.id.as_str(), r.label.as_str(), r.value, r.unit.as_str())).collect();
        assert_eq!(seen, [("volume/c/used", "C: used", 75.0, "%"), ("volume/c/free", "C: free", 100.0, "GB")]);
        // A recovery partition with a letter isn't worth a line.
        let mut small = Volume::new("d".into(), "D:".into());
        small.poll(None, t0, || Some(Space { used: 400 << 20, free: 100 << 20 }));
        out.clear();
        small.readings(&mut out);
        assert!(out.is_empty());
    }

    #[test]
    fn each_drives_temperature_has_a_limit() {
        let t = |id: &str, v: f64| reading(id, "X", SensorKind::Temperature, "", v, "°C");
        let readings = [
            t("hwmon/nvme-pci-0300/temp1", 50.0),
            t("hwmon/nvme-pci-0300/temp2", 60.0),
            t("hwmon/nvme-pci-0300/temp1_max", 82.0),
            t("hwmon/nvme-pci-0400/temp1", 51.0),
            t("hwmon/drivetemp-scsi-0-0-0-0/temp1", 38.0),
            t("hwmon/k10temp-pci-00c3/temp1", 70.0),
            t("drive/a-1/temp", 44.0),
            t("drive/b-2/temp", 45.0),
            t("drive/b-2/temp_limit", 85.0),
            t("drive/c-3/temp", 46.0),
            reading("drive/c-3/life_used", "X", SensorKind::Load, "", 3.0, "%"),
        ];
        let seen: Vec<(f64, f64, bool)> = drive_temps(&readings).iter().map(|d| (d.reading.value, d.limit, d.own)).collect();
        assert_eq!(seen, [(50.0, 82.0, true), (51.0, 80.0, false), (38.0, 65.0, false), (44.0, 65.0, false), (45.0, 85.0, true), (46.0, 80.0, false)]);
    }
}
