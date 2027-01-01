//! Linux hwmon: every chip under `/sys/class/hwmon` (CPU, motherboard Super
//! I/O, NVMe, DDR5 DIMMs, GPUs, fan controllers, a WireView driven by
//! wireviewd, ...), plus CPU package power from RAPL when it is readable.
//!
//! Chips are discovered once and re-checked every 30 s or when one disappears.
//! Attribute files stay open and are re-read with `pread`, which makes the
//! kernel produce a fresh value each time. Reads of USB-backed chips take a
//! couple of milliseconds each, so the source runs on its own thread (see
//! [`crate::poller`]); the kernel drivers bound each read with their own
//! timeouts. Drives are read less often, and a hard disk only while it works
//! ([`drive`]).
//!
//! This source only ever opens files for reading.

mod discover;
mod drive;
mod names;
mod powercap;

use crate::poller::BlockingSource;
use crate::util::{asleep, parse_int, read_trimmed};
use candela_core::{SensorKind, SensorReading};
use discover::ChipInfo;
use std::fs::File;
use std::io;
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// How often the chip list is checked for changes.
const RESCAN_EVERY: Duration = Duration::from_secs(30);
/// Attribute files kept open at most; beyond that files are opened per read.
const MAX_OPEN_FILES: usize = 256;

/// Where the source finds the kernel's files; tests point these into a temp dir.
#[derive(Clone, Debug)]
pub(crate) struct SysPaths {
    /// Normally `/sys/class/hwmon`.
    pub hwmon: PathBuf,
    /// Normally `/sys/class/powercap`.
    pub powercap: PathBuf,
    /// Normally `/proc/cpuinfo`.
    pub cpuinfo: PathBuf,
    /// Candidate locations of the PCI id database.
    pub pci_ids: Vec<PathBuf>,
}

impl Default for SysPaths {
    fn default() -> Self {
        Self {
            hwmon: PathBuf::from("/sys/class/hwmon"),
            powercap: PathBuf::from("/sys/class/powercap"),
            cpuinfo: PathBuf::from("/proc/cpuinfo"),
            pci_ids: [
                "/usr/share/hwdata/pci.ids",
                "/usr/share/misc/pci.ids",
                "/usr/share/pci.ids",
            ]
            .iter()
            .map(PathBuf::from)
            .collect(),
        }
    }
}

/// An attribute file, kept open between reads when allowed.
struct Attr {
    path: PathBuf,
    file: Option<File>,
}

impl Attr {
    fn new(path: PathBuf) -> Self {
        Self { path, file: None }
    }

    /// Reads the integer value; `keep_open` allows caching the file handle.
    fn read(&mut self, keep_open: bool) -> io::Result<i64> {
        let mut buf = [0u8; 64];
        let result = match &self.file {
            Some(f) => f.read_at(&mut buf, 0),
            None => {
                let f = File::open(&self.path)?;
                let n = f.read_at(&mut buf, 0);
                if keep_open && n.is_ok() {
                    self.file = Some(f);
                }
                n
            }
        };
        match result {
            Ok(n) => parse_int(&buf[..n])
                .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "not a number")),
            Err(e) => {
                self.file = None;
                Err(e)
            }
        }
    }
}

/// How a raw attribute value becomes a reading.
#[derive(Clone, Copy, Debug)]
struct Scale {
    kind: SensorKind,
    unit: &'static str,
    factor: f64,
}

impl Scale {
    const fn new(kind: SensorKind, unit: &'static str, factor: f64) -> Self {
        Self { kind, unit, factor }
    }
}

struct Channel {
    id: String,
    label: String,
    scale: Scale,
    attr: Attr,
}

struct Chip {
    canonical: PathBuf,
    key: String,
    hardware: String,
    channels: Vec<Channel>,
    /// A graphics card's `power/runtime_status`: a sleeping card isn't read, as
    /// that may wake it.
    power: Option<PathBuf>,
    /// A drive's chip has a pace of its own.
    drive: Option<drive::DriveChip>,
    /// A motherboard's Super I/O chip, whose inputs without a probe read 127 °C.
    board: bool,
}

impl Chip {
    /// Appends this chip's readings. Returns `false` if the chip is gone.
    fn read(&mut self, now: Instant, out: &mut Vec<SensorReading>, open_budget: &mut usize) -> bool {
        let Some(mut drive) = self.drive.take() else {
            return self.read_channels(out, open_budget);
        };
        let mut there = true;
        if drive.due(now) {
            let mut read = Vec::new();
            there = self.read_channels(&mut read, open_budget);
            drive.keep(read, &self.hardware, now);
        }
        out.extend_from_slice(drive.held());
        self.drive = Some(drive);
        there
    }

    fn read_channels(&mut self, out: &mut Vec<SensorReading>, open_budget: &mut usize) -> bool {
        if self.power.as_deref().is_some_and(asleep) {
            return true;
        }
        let mut gone = 0;
        for ch in &mut self.channels {
            let keep_open = ch.attr.file.is_some() || *open_budget > 0;
            let was_open = ch.attr.file.is_some();
            match ch.attr.read(keep_open) {
                Ok(raw) => {
                    if !was_open && ch.attr.file.is_some() {
                        *open_budget = open_budget.saturating_sub(1);
                    }
                    let value = raw as f64 * ch.scale.factor;
                    if plausible(ch.scale.kind, value) && !(self.board && unplugged(ch.scale.kind, value)) {
                        out.push(SensorReading {
                            id: ch.id.clone(),
                            hardware: self.hardware.clone(),
                            kind: ch.scale.kind,
                            label: ch.label.clone(),
                            value,
                            unit: ch.scale.unit.to_string(),
                        });
                    }
                }
                Err(e) => {
                    if was_open {
                        *open_budget += 1;
                    }
                    // ENODEV / ENOENT / ENXIO: the device went away.
                    if matches!(e.raw_os_error(), Some(2 | 6 | 19)) {
                        gone += 1;
                    }
                }
            }
        }
        self.channels.is_empty() || gone < self.channels.len()
    }
}

/// How long the PC has been running; a long time where that can't be read.
fn uptime() -> Duration {
    let text = read_trimmed(Path::new("/proc/uptime")).unwrap_or_default();
    let seconds = text.split('.').next().and_then(|s| s.parse().ok());
    Duration::from_secs(seconds.unwrap_or(u64::from(u32::MAX)))
}

/// Drops the values drivers report for unconnected sensors (-128 °C, 255.5 °C, ...).
fn plausible(kind: SensorKind, value: f64) -> bool {
    match kind {
        SensorKind::Temperature => (-100.0..=200.0).contains(&value),
        SensorKind::Fan => value >= 0.0,
        _ => value.is_finite(),
    }
}

/// A board chip's input without a probe: exactly 127 or 127.5 °C, which Candela's
/// Windows reader drops too.
fn unplugged(kind: SensorKind, value: f64) -> bool {
    kind == SensorKind::Temperature && (value == 127.0 || value == 127.5)
}

/// Channel types read from hwmon, with their sysfs units converted to Candela's.
fn scale_for(kind: &str, suffix: &str) -> Option<Scale> {
    use SensorKind as K;
    Some(match (kind, suffix) {
        ("temp", "input") => Scale::new(K::Temperature, "°C", 1e-3),
        ("in", "input") => Scale::new(K::Voltage, "V", 1e-3),
        ("curr", "input") => Scale::new(K::Current, "A", 1e-3),
        ("power", "input" | "average" | "cap") => Scale::new(K::Power, "W", 1e-6),
        // µJ to Wh.
        ("energy", "input") => Scale::new(K::Energy, "Wh", 1.0 / 3.6e9),
        ("fan", "input") => Scale::new(K::Fan, "RPM", 1.0),
        ("freq", "input") => Scale::new(K::Clock, "MHz", 1e-6),
        ("humidity", "input") => Scale::new(K::Other, "%", 1e-3),
        // pwm duty 0..255 to percent.
        ("pwm", "") => Scale::new(K::Load, "%", 100.0 / 255.0),
        _ => return None,
    })
}

/// Splits `temp1_input` into `("temp", 1, "input")` and `pwm2` into `("pwm", 2, "")`.
fn split_attr(file: &str) -> Option<(&str, u32, &str)> {
    let kind_end = file.find(|c: char| c.is_ascii_digit())?;
    let (kind, rest) = file.split_at(kind_end);
    let num_end = rest
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(rest.len());
    let index = rest[..num_end].parse().ok()?;
    let suffix = match &rest[num_end..] {
        "" => "",
        s => s.strip_prefix('_')?,
    };
    Some((kind, index, suffix))
}

/// Builds the channels of one chip from its attribute files.
fn channels_of(info: &ChipInfo, id_prefix: &str) -> Vec<Channel> {
    let Ok(dir) = std::fs::read_dir(&info.attr_dir) else {
        return Vec::new();
    };
    let files: Vec<String> = dir
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    let has = |name: &str| files.iter().any(|f| f == name);

    // (kind, index, suffix of the value file)
    let mut found: Vec<(String, u32, &'static str)> = Vec::new();
    for file in &files {
        let Some((kind, index, suffix)) = split_attr(file) else {
            continue;
        };
        let value_suffix: &'static str = match (kind, suffix) {
            ("power", "average") if has(&format!("power{index}_input")) => continue,
            (_, "input") => "input",
            ("power", "average") => "average",
            ("power", "cap") => "cap",
            ("pwm", "") => "",
            _ => continue,
        };
        if scale_for(kind, value_suffix).is_none() {
            continue;
        }
        // Sensors a driver reports as disabled. (For pwm, `_enable` is the
        // control mode instead.)
        let enable = info.attr_dir.join(format!("{kind}{index}_enable"));
        if kind != "pwm" && read_trimmed(&enable).is_some_and(|v| v == "0") {
            continue;
        }
        found.push((kind.to_string(), index, value_suffix));
    }
    found.sort_by(|a, b| {
        kind_order(&a.0)
            .cmp(&kind_order(&b.0))
            .then(a.1.cmp(&b.1))
            .then(a.2.cmp(b.2))
    });

    let mut channels = Vec::with_capacity(found.len());
    for (kind, index, suffix) in found {
        let Some(scale) = scale_for(&kind, suffix) else {
            continue;
        };
        let raw_label = read_trimmed(&info.attr_dir.join(format!("{kind}{index}_label")));
        let mut label = names::pretty_label(&info.name, &kind, index, raw_label.as_deref());
        if suffix == "cap" {
            label = if info.name.starts_with("wireview") {
                "PSU capability (sense pins)".to_string()
            } else {
                format!("{label} limit")
            };
        }
        let file = if suffix.is_empty() {
            format!("{kind}{index}")
        } else {
            format!("{kind}{index}_{suffix}")
        };
        let attr_name = match suffix {
            "input" | "average" | "" => format!("{kind}{index}"),
            other => format!("{kind}{index}_{other}"),
        };
        channels.push(Channel {
            id: format!("{id_prefix}/{attr_name}"),
            label,
            scale,
            attr: Attr::new(info.attr_dir.join(file)),
        });
    }
    if info.name == "amdgpu"
        && let Some(dev) = &info.device
    {
        channels.extend(amdgpu_extras(dev, id_prefix));
    }
    channels
}

fn kind_order(kind: &str) -> u8 {
    match kind {
        "temp" => 0,
        "fan" => 1,
        "pwm" => 2,
        "in" => 3,
        "curr" => 4,
        "power" => 5,
        "energy" => 6,
        "freq" => 7,
        _ => 8,
    }
}

/// GPU load and VRAM use, which amdgpu exposes next to (not inside) its hwmon chip.
fn amdgpu_extras(dev: &Path, id_prefix: &str) -> Vec<Channel> {
    const GB: f64 = 1.0 / (1024.0 * 1024.0 * 1024.0);
    let extras: [(&str, &str, &str, Scale); 4] = [
        (
            "gpu_busy_percent",
            "gpu_busy",
            "GPU load",
            Scale::new(SensorKind::Load, "%", 1.0),
        ),
        (
            "mem_busy_percent",
            "mem_busy",
            "Memory controller load",
            Scale::new(SensorKind::Load, "%", 1.0),
        ),
        (
            "mem_info_vram_used",
            "vram_used",
            "VRAM used",
            Scale::new(SensorKind::Data, "GB", GB),
        ),
        (
            "mem_info_vram_total",
            "vram_total",
            "VRAM total",
            Scale::new(SensorKind::Data, "GB", GB),
        ),
    ];
    extras
        .into_iter()
        .filter(|(file, ..)| dev.join(file).exists())
        .map(|(file, name, label, scale)| Channel {
            id: format!("{id_prefix}/{name}"),
            label: label.to_string(),
            scale,
            attr: Attr::new(dev.join(file)),
        })
        .collect()
}

/// The hwmon source.
pub(crate) struct HwmonSource {
    paths: SysPaths,
    names: names::Names,
    chips: Vec<Chip>,
    /// The `(entry, resolved path)` list the chips were built from.
    listing: Vec<(PathBuf, PathBuf)>,
    rapl: powercap::Rapl,
    last_scan: Instant,
    rescan_now: bool,
    open_budget: usize,
    capacity: usize,
}

impl HwmonSource {
    /// Discovers the chips under `paths`.
    pub(crate) fn new(paths: SysPaths) -> Self {
        let mut names = names::Names::new(paths.cpuinfo.clone(), paths.pci_ids.clone());
        let cpu = names.cpu_model().unwrap_or_else(|| "CPU".to_string());
        let rapl = powercap::Rapl::discover(&paths.powercap, &cpu);
        let mut source = Self {
            paths,
            names,
            chips: Vec::new(),
            listing: Vec::new(),
            rapl,
            last_scan: Instant::now(),
            rescan_now: false,
            open_budget: MAX_OPEN_FILES,
            capacity: 0,
        };
        source.scan();
        source
    }

    /// Whether there is nothing to read (no chips, no readable RAPL zone).
    pub(crate) fn is_empty(&self) -> bool {
        self.chips.is_empty() && self.rapl.is_empty()
    }

    /// Re-reads the chip list and rebuilds the chips if it changed.
    fn scan(&mut self) {
        self.last_scan = Instant::now();
        self.rescan_now = false;
        let listing = discover::list_entries(&self.paths.hwmon);
        if listing == self.listing && !self.chips.is_empty() {
            return;
        }
        let mut infos: Vec<ChipInfo> = listing
            .iter()
            .filter_map(|(entry, canonical)| discover::chip_info(entry, canonical))
            .collect();
        discover::assign_keys(&mut infos);

        // Hardware names, numbered when several chips of one kind share a name.
        let mut hardware: Vec<String> = infos
            .iter()
            .map(|info| {
                self.names.hardware_name(&names::ChipFacts {
                    name: &info.name,
                    device: info.device.as_deref(),
                    i2c_addr: info.i2c_addr,
                    hid_name: info.hid_name.as_deref(),
                })
            })
            .collect();
        self.names.release_pci_db();
        let base = hardware.clone();
        for i in 1..infos.len() {
            let same = (0..i)
                .filter(|&j| infos[j].name == infos[i].name && base[j] == base[i])
                .count();
            if same > 0 {
                hardware[i] = format!("{} #{}", base[i], same + 1);
            }
        }

        // Keep the open files of chips that did not change.
        let mut old: Vec<Chip> = std::mem::take(&mut self.chips);
        let mut chips = Vec::with_capacity(infos.len());
        for (info, hw) in infos.iter().zip(hardware) {
            let prefix = format!("hwmon/{}", info.key);
            let reuse = old.iter().position(|c| {
                c.canonical == info.canonical && c.key == info.key && c.hardware == hw
            });
            match reuse {
                Some(i) => chips.push(old.swap_remove(i)),
                None => chips.push(Chip {
                    canonical: info.canonical.clone(),
                    key: info.key.clone(),
                    hardware: hw,
                    channels: channels_of(info, &prefix),
                    board: names::superio_name(&info.name).is_some(),
                    drive: drive::DriveChip::of(&info.name, &info.attr_dir, info.device.as_deref(), &prefix, uptime(), Instant::now()),
                    power: matches!(info.name.as_str(), "amdgpu" | "radeon" | "nouveau" | "i915" | "xe")
                        .then(|| info.device.as_ref().map(|d| d.join("power/runtime_status")))
                        .flatten(),
                }),
            }
        }
        let open: usize = chips
            .iter()
            .flat_map(|c| &c.channels)
            .filter(|ch| ch.attr.file.is_some())
            .count();
        self.open_budget = MAX_OPEN_FILES.saturating_sub(open);
        tracing::debug!(
            "hwmon: {} chips: {}",
            chips.len(),
            infos
                .iter()
                .map(|i| i.key.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        );
        self.chips = chips;
        self.listing = listing;
    }
}

impl BlockingSource for HwmonSource {
    fn name(&self) -> &str {
        "hwmon"
    }

    fn poll(&mut self) -> anyhow::Result<Vec<SensorReading>> {
        if self.rescan_now || self.last_scan.elapsed() >= RESCAN_EVERY {
            self.scan();
        }
        self.poll_at(Instant::now())
    }
}

impl HwmonSource {
    fn poll_at(&mut self, now: Instant) -> anyhow::Result<Vec<SensorReading>> {
        let mut out = Vec::with_capacity(self.capacity);
        for chip in &mut self.chips {
            if !chip.read(now, &mut out, &mut self.open_budget) {
                self.rescan_now = true;
            }
        }
        self.rapl.read(&mut out);
        self.capacity = out.len();
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempTree;

    /// A fake sysfs with the chips of a typical AMD desktop.
    fn fake_sysfs(t: &TempTree, numbering: [u32; 8]) -> SysPaths {
        t.dir("sys/bus/pci");
        t.dir("sys/bus/platform");
        t.dir("sys/bus/i2c");
        t.dir("sys/bus/hid");
        t.dir("sys/class/nvme");
        t.dir("sys/bus/acpi");

        // Each chip: (device dir and its subsystem, or None; chip name; attribute files)
        type FakeChip<'a> = (Option<(String, &'a str)>, &'a str, Vec<(&'a str, &'a str)>);
        let pci = "sys/devices/pci0000:00";
        let chips: Vec<FakeChip<'_>> = vec![
            (
                Some((format!("{pci}/0000:00:18.3"), "pci")),
                "k10temp",
                vec![
                    ("temp1_input", "45250"),
                    ("temp1_label", "Tctl"),
                    ("temp3_input", "40125"),
                    ("temp3_label", "Tccd1"),
                ],
            ),
            (
                Some(("sys/devices/platform/nct6775.656".to_string(), "platform")),
                "nct6799",
                vec![
                    ("in0_input", "1104"),
                    ("fan2_input", "1200"),
                    ("pwm2", "128"),
                    ("temp7_input", "-128000"),
                    ("temp7_label", "AUXTIN3"),
                    ("temp5_input", "127000"),
                    ("temp6_input", "127500"),
                    ("temp1_input", "38000"),
                    ("temp1_label", "SYSTIN"),
                    ("in1_input", "1000"),
                    ("in1_enable", "0"),
                    ("fan2_min", "0"),
                    ("temp1_max", "80000"),
                ],
            ),
            (
                Some((
                    format!("{pci}/0000:00:01.2/0000:02:00.0/nvme/nvme0"),
                    "nvme",
                )),
                "nvme",
                vec![("temp1_input", "41850"), ("temp1_label", "Composite")],
            ),
            (
                Some((format!("{pci}/0000:00:14.0/i2c-1/1-0051"), "i2c")),
                "spd5118",
                vec![("temp1_input", "36500")],
            ),
            (
                Some((
                    format!("{pci}/0000:00:1e.0/0000:02:1b.0/usb2/2-1/2-1:1.0/0003:1B1C:0C10.0002"),
                    "hid",
                )),
                "corsaircpro",
                vec![
                    ("fan2_input", "964"),
                    ("fan2_label", "fan2 4pin"),
                    ("in0_input", "11949"),
                    ("pwm2", "77"),
                ],
            ),
            (None, "acpitz", vec![("temp1_input", "16800")]),
            (None, "acpitz", vec![("temp1_input", "27800")]),
            (
                Some((format!("{pci}/0000:00:03.1/0000:03:00.0"), "pci")),
                "amdgpu",
                vec![
                    ("temp1_input", "52000"),
                    ("temp1_label", "edge"),
                    ("temp2_input", "61000"),
                    ("temp2_label", "junction"),
                    ("power1_average", "45000000"),
                    ("power1_label", "PPT"),
                    ("power1_cap", "339000000"),
                    ("freq1_input", "2500000000"),
                    ("freq1_label", "sclk"),
                    ("energy1_input", "3600000000"),
                ],
            ),
        ];

        for (i, (device, name, files)) in chips.iter().enumerate() {
            let n = numbering[i];
            let hwmon_dir = match device {
                Some((dev, subsystem)) => {
                    t.dir(dev);
                    let bus = if *subsystem == "nvme" {
                        "sys/class/nvme".to_string()
                    } else {
                        format!("sys/bus/{subsystem}")
                    };
                    t.link(&format!("{dev}/subsystem"), &bus);
                    let dir = format!("{dev}/hwmon/hwmon{n}");
                    t.dir(&dir);
                    t.link(&format!("{dir}/device"), dev);
                    dir
                }
                None => {
                    let dir = format!("sys/devices/virtual/thermal/thermal_zone{i}/hwmon{n}");
                    t.dir(&dir);
                    dir
                }
            };
            t.file(&format!("{hwmon_dir}/name"), &format!("{name}\n"));
            for (file, value) in files {
                t.file(&format!("{hwmon_dir}/{file}"), &format!("{value}\n"));
            }
            t.link(&format!("sys/class/hwmon/hwmon{n}"), &hwmon_dir);
        }

        let nvme = format!("{pci}/0000:00:01.2/0000:02:00.0/nvme/nvme0");
        t.file(&format!("{nvme}/model"), "Samsung SSD 990 PRO 2TB\n");
        let hid = format!("{pci}/0000:00:1e.0/0000:02:1b.0/usb2/2-1/2-1:1.0/0003:1B1C:0C10.0002");
        t.file(
            &format!("{hid}/uevent"),
            "DRIVER=corsair-cpro\nHID_ID=0003:00001B1C:00000C10\nHID_NAME=Corsair Commander PRO\nHID_PHYS=usb-0000:02:1b.0-1/input0\nHID_UNIQ=020500F49318231B\n",
        );
        let gpu = format!("{pci}/0000:00:03.1/0000:03:00.0");
        for (file, value) in [
            ("vendor", "0x1002"),
            ("device", "0x744c"),
            ("subsystem_vendor", "0x1002"),
            ("subsystem_device", "0x0e3b"),
            ("gpu_busy_percent", "37"),
            ("mem_info_vram_used", "4294967296"),
            ("mem_info_vram_total", "25769803776"),
        ] {
            t.file(&format!("{gpu}/{file}"), &format!("{value}\n"));
        }
        t.file(
            "proc/cpuinfo",
            "processor\t: 0\nvendor_id\t: AuthenticAMD\nmodel name\t: AMD Ryzen 9 7950X3D 16-Core Processor\n",
        );
        t.file(
            "pci.ids",
            "1002  Advanced Micro Devices, Inc. [AMD/ATI]\n\t744c  Navi 31 [Radeon RX 7900 XT/7900 XTX]\n\t\t1002 0e3b  Radeon RX 7900 XTX\n",
        );
        SysPaths {
            hwmon: t.path("sys/class/hwmon"),
            powercap: t.path("sys/class/powercap"),
            cpuinfo: t.path("proc/cpuinfo"),
            pci_ids: vec![t.path("pci.ids")],
        }
    }

    fn find<'a>(readings: &'a [SensorReading], id: &str) -> &'a SensorReading {
        readings.iter().find(|r| r.id == id).unwrap_or_else(|| {
            panic!(
                "no reading {id}; have {:?}",
                readings.iter().map(|r| &r.id).collect::<Vec<_>>()
            )
        })
    }

    #[test]
    fn reads_a_fake_sysfs_tree() {
        let t = TempTree::new("hwmon");
        let paths = fake_sysfs(&t, [0, 1, 2, 3, 4, 5, 6, 7]);
        let mut src = HwmonSource::new(paths);
        let r = src.poll().expect("poll");

        let tctl = find(&r, "hwmon/k10temp-pci-00c3/temp1");
        assert_eq!(tctl.hardware, "AMD Ryzen 9 7950X3D");
        assert_eq!(tctl.label, "Tctl");
        assert_eq!(tctl.kind, SensorKind::Temperature);
        assert!((tctl.value - 45.25).abs() < 1e-9);
        assert_eq!(tctl.unit, "°C");

        let vcore = find(&r, "hwmon/nct6799-isa-0290/in0");
        assert_eq!(vcore.hardware, "Motherboard (Nuvoton NCT6799)");
        assert_eq!(vcore.label, "Voltage 0");
        assert!((vcore.value - 1.104).abs() < 1e-9);
        let fan = find(&r, "hwmon/nct6799-isa-0290/fan2");
        assert_eq!(
            (fan.value, fan.unit.as_str(), fan.label.as_str()),
            (1200.0, "RPM", "Fan 2")
        );
        let pwm = find(&r, "hwmon/nct6799-isa-0290/pwm2");
        assert!((pwm.value - 50.196).abs() < 0.01);
        assert_eq!(pwm.kind, SensorKind::Load);
        // Disabled channel, unconnected sensor and limit files are skipped.
        assert!(!r.iter().any(|x| x.id == "hwmon/nct6799-isa-0290/in1"));
        assert!(!r.iter().any(|x| x.id == "hwmon/nct6799-isa-0290/temp7"));
        // 127 °C on a board chip is an input without a probe, as on Windows.
        assert!(!r.iter().any(|x| x.id == "hwmon/nct6799-isa-0290/temp5"));
        assert!(!r.iter().any(|x| x.id == "hwmon/nct6799-isa-0290/temp6"));
        assert!(
            !r.iter()
                .any(|x| x.id.contains("_min") || x.id.contains("_max"))
        );

        let nvme = find(&r, "hwmon/nvme-pci-0200/temp1");
        assert_eq!(
            (nvme.hardware.as_str(), nvme.label.as_str()),
            ("Samsung SSD 990 PRO 2TB", "Composite")
        );

        let dimm = find(&r, "hwmon/spd5118-i2c-1-51/temp1");
        assert_eq!(dimm.hardware, "DDR5 DIMM 2");

        let cpro = find(&r, "hwmon/corsaircpro-hid-020500f49318231b/fan2");
        assert_eq!(cpro.hardware, "Corsair Commander Pro");
        assert_eq!(cpro.label, "Fan 2 (4-pin)");
        let v12 = find(&r, "hwmon/corsaircpro-hid-020500f49318231b/in0");
        assert_eq!(v12.label, "12V");
        assert!((v12.value - 11.949).abs() < 1e-9);

        let tz0 = find(&r, "hwmon/acpitz-virtual-0/temp1");
        let tz1 = find(&r, "hwmon/acpitz-virtual-1/temp1");
        assert_eq!(tz0.hardware, "ACPI thermal zone");
        assert_eq!(tz1.hardware, "ACPI thermal zone #2");

        let edge = find(&r, "hwmon/amdgpu-pci-0300/temp1");
        assert_eq!(edge.hardware, "AMD Radeon RX 7900 XTX");
        assert_eq!(edge.label, "Edge");
        let ppt = find(&r, "hwmon/amdgpu-pci-0300/power1");
        assert_eq!((ppt.value, ppt.label.as_str()), (45.0, "PPT"));
        let cap = find(&r, "hwmon/amdgpu-pci-0300/power1_cap");
        assert_eq!((cap.value, cap.label.as_str()), (339.0, "PPT limit"));
        let sclk = find(&r, "hwmon/amdgpu-pci-0300/freq1");
        assert_eq!((sclk.value, sclk.unit.as_str()), (2500.0, "MHz"));
        let energy = find(&r, "hwmon/amdgpu-pci-0300/energy1");
        assert!((energy.value - 1.0).abs() < 1e-9);
        assert_eq!(energy.unit, "Wh");
        assert_eq!(find(&r, "hwmon/amdgpu-pci-0300/gpu_busy").value, 37.0);
        assert!((find(&r, "hwmon/amdgpu-pci-0300/vram_used").value - 4.0).abs() < 1e-9);
        assert!((find(&r, "hwmon/amdgpu-pci-0300/vram_total").value - 24.0).abs() < 1e-9);

        // Ids are unique.
        let mut ids: Vec<&str> = r.iter().map(|x| x.id.as_str()).collect();
        ids.sort_unstable();
        let before = ids.len();
        ids.dedup();
        assert_eq!(before, ids.len());
    }

    /// Reading a sleeping card may wake it, so it isn't read until it runs again.
    #[test]
    fn a_sleeping_graphics_card_is_left_asleep() {
        let t = TempTree::new("hwmon-asleep");
        let mut src = HwmonSource::new(fake_sysfs(&t, [0, 1, 2, 3, 4, 5, 6, 7]));
        let gpu = |src: &mut HwmonSource| {
            src.poll().unwrap().iter().filter(|r| r.id.starts_with("hwmon/amdgpu")).count()
        };
        let running = gpu(&mut src);
        assert!(running > 0);
        let power = "sys/devices/pci0000:00/0000:00:03.1/0000:03:00.0/power";
        t.dir(power);
        t.file(&format!("{power}/runtime_status"), "suspended\n");
        assert_eq!(gpu(&mut src), 0);
        t.file(&format!("{power}/runtime_status"), "active\n");
        assert_eq!(gpu(&mut src), running);
    }

    /// A hard disk's chip next to its block device, and an NVMe drive's.
    #[test]
    fn drives_are_read_slowly_and_a_resting_disk_not_at_all() {
        let t = TempTree::new("hwmon-drives");
        t.dir("sys/bus/scsi");
        t.dir("sys/class/nvme");
        let scsi = "sys/devices/pci0000:00/0000:00:17.0/ata1/host0/target0:0:0/0:0:0:0";
        let nvme = "sys/devices/pci0000:00/0000:00:01.2/0000:02:00.0/nvme/nvme0";
        for (n, dev, name, subsystem, max) in [(0, scsi, "drivetemp", "sys/bus/scsi", "60000"), (1, nvme, "nvme", "sys/class/nvme", "82000")] {
            t.file(&format!("{dev}/hwmon/hwmon{n}/name"), name);
            t.file(&format!("{dev}/hwmon/hwmon{n}/temp1_input"), "38000");
            t.file(&format!("{dev}/hwmon/hwmon{n}/temp1_max"), max);
            t.file(&format!("{dev}/model"), "ACME Drive");
            t.link(&format!("{dev}/subsystem"), subsystem);
            t.link(&format!("{dev}/hwmon/hwmon{n}/device"), dev);
            t.link(&format!("sys/class/hwmon/hwmon{n}"), &format!("{dev}/hwmon/hwmon{n}"));
        }
        t.file(&format!("{scsi}/block/sda/queue/rotational"), "1");
        let stat = |sectors: u32| t.file(&format!("{scsi}/block/sda/stat"), &format!("1 0 {sectors} 4 1 0 0 0 0 0 0"));
        stat(8);
        let mut src = HwmonSource::new(SysPaths {
            hwmon: t.path("sys/class/hwmon"),
            powercap: t.path("none"),
            cpuinfo: t.path("none"),
            pci_ids: Vec::new(),
        });
        let t0 = Instant::now();
        // As on a PC that has been running for long, whatever this one's is.
        for c in &mut src.chips {
            c.drive = drive::DriveChip::of(c.key.split('-').next().unwrap(), &c.canonical, c.canonical.parent().unwrap().parent(), &format!("hwmon/{}", c.key), Duration::MAX, t0);
        }
        let mut at = |s: u64| {
            let r = src.poll_at(t0 + Duration::from_secs(s)).unwrap();
            let get = |id: &str| r.iter().find(|x| x.id == format!("hwmon/{id}")).map(|x| x.value);
            (get("drivetemp-scsi-0-0-0-0/temp1"), get("nvme-pci-0200/temp1"), get("nvme-pci-0200/temp1_max"))
        };
        assert_eq!(at(0), (None, Some(38.0), Some(82.0)), "the disk may sleep");
        t.file(&format!("{nvme}/hwmon/hwmon1/temp1_input"), "45000");
        assert_eq!(at(4).1, Some(38.0), "every 5 s");
        assert_eq!(at(5).1, Some(45.0));
        stat(16);
        assert_eq!(at(6).0, Some(38.0), "it was used");
        t.file(&format!("{scsi}/hwmon/hwmon0/temp1_input"), "41000");
        assert_eq!(at(35).0, Some(41.0));
        t.file(&format!("{scsi}/hwmon/hwmon0/temp1_input"), "30000");
        assert_eq!(at(36).0, Some(41.0));
        assert_eq!(at(3600).0, Some(41.0), "at rest: the last value");
        // An NVMe drive the kernel put to sleep stays asleep too.
        t.file("sys/devices/pci0000:00/0000:00:01.2/0000:02:00.0/power/runtime_status", "suspended");
        t.file(&format!("{nvme}/hwmon/hwmon1/temp1_input"), "50000");
        assert_eq!(at(3700).1, Some(45.0));
        t.file("sys/devices/pci0000:00/0000:00:01.2/0000:02:00.0/power/runtime_status", "active");
        assert_eq!(at(3701).1, Some(50.0));
    }

    #[test]
    fn ids_do_not_depend_on_hwmon_numbering() {
        let a = TempTree::new("hwmon-a");
        let b = TempTree::new("hwmon-b");
        let mut src_a = HwmonSource::new(fake_sysfs(&a, [0, 1, 2, 3, 4, 5, 6, 7]));
        let mut src_b = HwmonSource::new(fake_sysfs(&b, [7, 3, 5, 0, 6, 2, 4, 1]));
        let mut ids_a: Vec<String> = src_a.poll().unwrap().into_iter().map(|r| r.id).collect();
        let mut ids_b: Vec<String> = src_b.poll().unwrap().into_iter().map(|r| r.id).collect();
        ids_a.sort();
        ids_b.sort();
        assert_eq!(ids_a, ids_b);
    }

    #[test]
    fn rescans_when_chips_change() {
        let t = TempTree::new("hwmon-hotplug");
        let paths = fake_sysfs(&t, [0, 1, 2, 3, 4, 5, 6, 7]);
        let mut src = HwmonSource::new(paths);
        let before = src.poll().unwrap().len();
        // Unplug the Commander Pro: its directory disappears.
        std::fs::remove_file(t.path("sys/class/hwmon/hwmon4")).unwrap();
        std::fs::remove_dir_all(t.path(
            "sys/devices/pci0000:00/0000:00:1e.0/0000:02:1b.0/usb2/2-1/2-1:1.0/0003:1B1C:0C10.0002/hwmon",
        ))
        .unwrap();
        // (Real sysfs fails reads of removed chips, which triggers a rescan at
        // once; the files of this fake tree stay readable, so wait for the timer.)
        src.last_scan = Instant::now() - RESCAN_EVERY - Duration::from_secs(1);
        let after = src.poll().unwrap();
        assert!(after.len() < before);
        assert!(!after.iter().any(|r| r.id.contains("corsaircpro")));
        // The other chips keep their ids.
        assert!(after.iter().any(|r| r.id == "hwmon/k10temp-pci-00c3/temp1"));
    }

    #[test]
    fn splits_attribute_names() {
        assert_eq!(split_attr("temp1_input"), Some(("temp", 1, "input")));
        assert_eq!(split_attr("pwm2"), Some(("pwm", 2, "")));
        assert_eq!(split_attr("power1_average"), Some(("power", 1, "average")));
        assert_eq!(split_attr("in10_input"), Some(("in", 10, "input")));
        assert_eq!(split_attr("name"), None);
        assert_eq!(split_attr("pwm2x"), None);
    }

    /// Reads the real hwmon tree of the machine running the tests (on the dev VM
    /// that includes a Corsair Commander Pro). Only checks general properties.
    #[test]
    fn reads_this_machine() {
        let paths = SysPaths::default();
        if !paths.hwmon.exists() {
            return;
        }
        let mut src = HwmonSource::new(paths);
        let readings = src.poll().expect("poll");
        for r in &readings {
            assert!(
                r.id.starts_with("hwmon/") || r.id.starts_with("powercap/"),
                "{}",
                r.id
            );
            assert!(r.value.is_finite());
            assert!(!r.hardware.is_empty() && !r.label.is_empty());
        }
    }
}
