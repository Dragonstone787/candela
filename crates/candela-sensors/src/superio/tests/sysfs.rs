//! Linux (7.9): the hwmon files of a fake tree inside the checkout, every read and
//! write journaled in the order G12 and G13 spell out. The fake kernel refuses
//! `pwmN` while `pwmN_enable` isn't 0 or 1, as nct6775 and it87 do; like them it
//! reports `pwmN_enable` 0 for manual mode at duty 255, and refreshes what it
//! reports there at most every 1.5 s (a write of `pwmN_enable` shows at once).

use super::super::device::BoardFans;
use super::super::records::{Record, RecordFile, Saved};
use super::super::sysfs::{self, Files, HwmonChip, SysRoot, SysfsBackend};
use super::{FakeClock, Journal, Scratch, lines, lock};
use candela_core::{Device, FanSet};
use std::collections::HashMap;
use std::io;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// A `/sys` of its own.
struct Tree {
    root: SysRoot,
    base: PathBuf,
}

impl Tree {
    fn new(s: &Scratch, vendor: &str, board: &str) -> Self {
        let base = s.0.join("sys");
        let root = SysRoot {
            hwmon: base.join("class/hwmon"),
            it87_mmio: base.join("module/it87/parameters/mmio"),
            dmi: base.join("class/dmi/id"),
        };
        std::fs::create_dir_all(&root.hwmon).unwrap();
        std::fs::create_dir_all(&root.dmi).unwrap();
        std::fs::write(root.dmi.join("board_vendor"), format!("{vendor}\n")).unwrap();
        std::fs::write(root.dmi.join("board_name"), format!("{board}\n")).unwrap();
        Self { root, base }
    }

    /// `hwmonN` of platform device `device`, bound to `driver`, with `files`.
    fn hwmon(
        &self,
        n: u8,
        name: &str,
        device: &str,
        driver: &str,
        files: &[(&str, &str)],
    ) -> PathBuf {
        let dev = self.base.join("devices/platform").join(device);
        std::fs::create_dir_all(&dev).unwrap();
        let drv = self.base.join("bus/platform/drivers").join(driver);
        std::fs::create_dir_all(&drv).unwrap();
        if !dev.join("driver").exists() {
            symlink(&drv, dev.join("driver")).unwrap();
        }
        let dir = self.root.hwmon.join(format!("hwmon{n}"));
        std::fs::create_dir_all(&dir).unwrap();
        symlink(&dev, dir.join("device")).unwrap();
        std::fs::write(dir.join("name"), format!("{name}\n")).unwrap();
        for (f, v) in files {
            std::fs::write(dir.join(f), format!("{v}\n")).unwrap();
        }
        dir
    }
}

fn value(dir: &Path, file: &str) -> String {
    std::fs::read_to_string(dir.join(file))
        .unwrap()
        .trim()
        .to_string()
}

/// How often the drivers refresh what they report (nct6775: 1.5 s).
const REFRESH: Duration = Duration::from_millis(1500);

/// The kernel's side of the files.
struct Kernel {
    journal: Journal,
    /// Writes that fail: file, value ("" for any) and the error number.
    fail: Mutex<Vec<(String, String, i32)>>,
    clock: Arc<FakeClock>,
    /// What each `pwmN_enable` reports, and since when.
    shown: Mutex<HashMap<PathBuf, (String, Instant)>>,
}

impl Kernel {
    fn new(journal: &Journal, clock: &Arc<FakeClock>) -> Arc<Self> {
        Arc::new(Self {
            journal: Arc::clone(journal),
            fail: Mutex::default(),
            clock: Arc::clone(clock),
            shown: Mutex::default(),
        })
    }

    /// `pwmN_enable` as the driver reports it: 0 for manual at 255, refreshed at
    /// most every [`REFRESH`].
    fn enable(&self, path: &Path, stored: &str) -> String {
        let pwm = path.with_file_name(file_name(path).trim_end_matches("_enable"));
        let pwm = std::fs::read_to_string(pwm).unwrap_or_default();
        let now = if stored == "1" && pwm.trim() == "255" { "0" } else { stored };
        let at = super::super::Clock::now(&*self.clock);
        let mut shown = lock(&self.shown);
        match shown.get(path) {
            Some((v, since)) if at.duration_since(*since) < REFRESH => v.clone(),
            _ => {
                shown.insert(path.to_path_buf(), (now.to_string(), at));
                now.to_string()
            }
        }
    }

    fn fail(&self, file: &str, value: &str, errno: i32) {
        lock(&self.fail).push((file.into(), value.into(), errno));
    }

    fn log(&self, line: String) {
        lock(&self.journal).push(line);
    }
}

fn file_name(path: &Path) -> String {
    path.file_name().unwrap().to_string_lossy().into_owned()
}

impl Files for Kernel {
    fn read(&self, path: &Path) -> io::Result<String> {
        let mut r = std::fs::read_to_string(path);
        if file_name(path).ends_with("_enable")
            && let Ok(v) = &r
        {
            r = Ok(format!("{}\n", self.enable(path, v.trim())));
        }
        match &r {
            Ok(v) => self.log(format!("read {} = {}", file_name(path), v.trim())),
            Err(e) => self.log(format!("read {}: {e}", file_name(path))),
        }
        r
    }

    fn write(&self, path: &Path, value: &str) -> io::Result<()> {
        let name = file_name(path);
        if let Some(n) = name
            .strip_prefix("pwm")
            .filter(|n| n.chars().all(|c| c.is_ascii_digit()))
        {
            let enable = std::fs::read_to_string(path.with_file_name(format!("pwm{n}_enable")))
                .unwrap_or_default();
            if !matches!(enable.trim(), "0" | "1") {
                self.log(format!("write {name} {value}: busy"));
                return Err(io::Error::from_raw_os_error(16));
            }
        }
        let errno = lock(&self.fail)
            .iter()
            .find(|(f, v, _)| *f == name && (v.is_empty() || v == value))
            .map(|(_, _, e)| *e);
        if let Some(errno) = errno {
            self.log(format!("write {name} {value}: error {errno}"));
            return Err(io::Error::from_raw_os_error(errno));
        }
        self.log(format!("write {name} {value}"));
        if name.ends_with("_enable") {
            let at = super::super::Clock::now(&*self.clock);
            lock(&self.shown).insert(path.to_path_buf(), (value.to_string(), at));
        }
        std::fs::write(path, format!("{value}\n"))
    }
}

/// The fan device over the one driven hwmon device of `tree`.
fn device(tree: &Tree, kernel: &Arc<Kernel>, clock: &Arc<FakeClock>, records: &Path) -> BoardFans {
    let (mut chips, notes) = sysfs::find(&tree.root);
    assert_eq!(chips.len(), 1, "{notes:?}");
    let board = sysfs::board_name(&tree.root);
    let backend = SysfsBackend::new(
        tree.root.clone(),
        chips.remove(0),
        &board,
        Some(RecordFile::new(records.to_path_buf())),
        Arc::clone(kernel) as Arc<dyn Files>,
        Arc::clone(clock) as Arc<dyn super::super::Clock>,
    );
    BoardFans::new(Box::new(backend))
}

struct Linux {
    _s: Scratch,
    tree: Tree,
    journal: Journal,
    kernel: Arc<Kernel>,
    clock: Arc<FakeClock>,
    records: PathBuf,
}

impl Linux {
    fn new(what: &str, vendor: &str, board: &str) -> Self {
        let s = Scratch::new(what);
        let tree = Tree::new(&s, vendor, board);
        let journal: Journal = Arc::default();
        let records = s.0.join("superio-fans.json");
        let clock = FakeClock::new(Arc::clone(&journal));
        Self {
            tree,
            kernel: Kernel::new(&journal, &clock),
            clock,
            journal,
            records,
            _s: s,
        }
    }

    fn device(&self) -> BoardFans {
        device(&self.tree, &self.kernel, &self.clock, &self.records)
    }

    fn take(&self) -> Vec<String> {
        std::mem::take(&mut *lock(&self.journal))
    }

    fn records(&self) -> Vec<Record> {
        RecordFile::new(self.records.clone()).load()
    }
}

fn nct6799(l: &Linux, enable: &str, pwm: &str) -> PathBuf {
    l.tree.hwmon(
        3,
        "nct6799",
        "nct6775.656",
        "nct6775",
        &[
            ("pwm1", "100"),
            ("pwm1_enable", "5"),
            ("pwm2", pwm),
            ("pwm2_enable", enable),
            ("pwm2_mode", "1"),
            ("fan2_input", "1203"),
        ],
    )
}

#[test]
fn g12_nct6775_on_an_asus_board_header_2_to_50_percent_and_back() {
    let l = Linux::new("g12", "ASUSTeK COMPUTER INC.", "ROG CROSSHAIR X870E HERO");
    let dir = nct6799(&l, "5", "102");
    let (chips, _) = sysfs::find(&l.tree.root);
    let c: &HwmonChip = &chips[0];
    assert_eq!(
        (
            c.name.as_str(),
            c.device.as_str(),
            c.chip,
            c.base,
            c.outputs.as_slice()
        ),
        (
            "nct6799",
            "nct6775.656",
            "NCT6799D",
            0x290,
            [1u8, 2].as_slice()
        )
    );
    let mut dev = l.device();
    assert_eq!(dev.info().id, "superio:nct6775.656");
    let names: Vec<String> = dev.fan_channels().into_iter().map(|c| c.name).collect();
    assert_eq!(names, ["Chassis 1", "CPU"]);
    dev.set_fan("header2", FanSet::Duty(50.0)).unwrap();
    let readings = dev.fan_readings();
    assert_eq!(
        readings
            .iter()
            .find(|r| r.channel == "header2")
            .unwrap()
            .rpm,
        Some(1203)
    );
    dev.set_fan("header2", FanSet::Hardware).unwrap();
    // Candela also reads pwm2 and pwm2_enable in its round and reads the mode back
    // after handing it back.
    assert_eq!(
        l.take(),
        lines(
            "
            read pwm2_enable = 5
            read pwm2 = 102
            write pwm2_enable 1
            write pwm2 128
            read fan2_input = 1203
            read pwm2 = 128
            read pwm2_enable = 1
            write pwm2_enable 5
            read pwm2_enable = 5
            "
        )
    );
    assert_eq!(
        (value(&dir, "pwm2_enable"), value(&dir, "pwm2_mode")),
        ("5".into(), "1".into())
    );
    assert!(l.records().is_empty());
}

#[test]
fn g13_the_kernels_it87_on_an_it8689e_output_1() {
    let l = Linux::new(
        "g13",
        "Gigabyte Technology Co., Ltd.",
        "B650 AORUS ELITE AX",
    );
    let dir = l.tree.hwmon(
        2,
        "it8689",
        "it87.2624",
        "it87",
        &[("pwm1", "80"), ("pwm1_enable", "2")],
    );
    let mut dev = l.device();
    assert_eq!(dev.fan_channels()[0].name, "CPU");
    dev.set_fan("header1", FanSet::Duty(50.0)).unwrap();
    dev.set_fan("header1", FanSet::Hardware).unwrap();
    // G13, with the pwm1 read of 7.9 step 3.1 and the read-back of 7.5.
    assert_eq!(
        l.take(),
        lines(
            "
            read pwm1_enable = 2
            read pwm1 = 80
            write pwm1_enable 1
            write pwm1 128
            write pwm1_enable 2
            read pwm1_enable = 2
            "
        )
    );
    assert_eq!(value(&dir, "pwm1_enable"), "2");
    let rec = RecordFile::new(l.records.clone());
    assert!(rec.load().is_empty());
}

#[test]
fn the_out_of_tree_it87_and_other_drivers_are_read_only() {
    let l = Linux::new(
        "drivers",
        "Gigabyte Technology Co., Ltd.",
        "B650 AORUS ELITE AX",
    );
    l.tree.hwmon(
        2,
        "it8689",
        "it87.2624",
        "it87",
        &[("pwm1", "80"), ("pwm1_enable", "2")],
    );
    l.tree
        .hwmon(4, "nct6687", "nct6683.2592", "nct6683", &[("pwm1", "80")]);
    l.tree.hwmon(
        5,
        "it87952",
        "it87.2656",
        "it87",
        &[("pwm1", "80"), ("pwm1_enable", "2")],
    );
    l.tree.hwmon(
        6,
        "nct6798",
        "nct6775.672",
        "nct6683",
        &[("pwm1", "80"), ("pwm1_enable", "5")],
    );
    l.tree.hwmon(7, "k10temp", "k10temp.0", "k10temp", &[]);
    std::fs::create_dir_all(l.tree.root.it87_mmio.parent().unwrap()).unwrap();
    std::fs::write(&l.tree.root.it87_mmio, "N\n").unwrap();
    let (chips, notes) = sysfs::find(&l.tree.root);
    assert!(chips.is_empty(), "{chips:?}");
    assert_eq!(
        notes,
        [
            "it8689: the out-of-tree it87 driver is loaded: read only (open question 12)",
            // Changed in wave 2: the kernel's nct6683 on an NCT6687D is driven now
            // (open question 54), but only on MSI boards; this one is Gigabyte's.
            "nct6687: fan control only on MSI boards (open question 54): read only",
            "it87952: the second ITE chip is read only (open question 11)",
            "nct6798: bound to the \"nct6683\" driver, not nct6775: read only",
        ]
    );
    // Without the out-of-tree driver's file the first is driven.
    std::fs::remove_file(&l.tree.root.it87_mmio).unwrap();
    let (chips, _) = sysfs::find(&l.tree.root);
    assert_eq!(
        chips.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(),
        ["it8689"]
    );
}

/// An NCT6687D at hwmon4 under `driver`: `outputs` with `pwmN` (153 for header
/// 16, else 128) and `pwmN_enable` 2, and `fan16_input` 1200 (W8).
fn nct6687(l: &Linux, device: &str, driver: &str, outputs: &[u8]) -> PathBuf {
    let files: Vec<(String, String)> = outputs
        .iter()
        .flat_map(|n| {
            let pwm = if *n == 16 { "153" } else { "128" };
            [
                (format!("pwm{n}"), pwm.to_string()),
                (format!("pwm{n}_enable"), "2".to_string()),
            ]
        })
        .chain([("fan16_input".to_string(), "1200".to_string())])
        .collect();
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|(f, v)| (f.as_str(), v.as_str()))
        .collect();
    l.tree.hwmon(4, "nct6687", device, driver, &files)
}

const MSI: &str = "Micro-Star International Co., Ltd.";
const R_OUTPUTS: [u8; 8] = [1, 2, 11, 12, 13, 14, 15, 16];

#[test]
fn w8_the_kernels_nct6683_on_an_nct6687d_r_board_system_fan_1() {
    let l = Linux::new("w8", MSI, "MAG B850M MORTAR WIFI (MS-7E61)");
    let dir = nct6687(&l, "nct6683.2592", "nct6683", &R_OUTPUTS);
    let (chips, notes) = sysfs::find(&l.tree.root);
    assert!(notes.is_empty(), "{notes:?}");
    let c: &HwmonChip = &chips[0];
    assert_eq!(
        (
            c.name.as_str(),
            c.device.as_str(),
            c.chip,
            c.base,
            c.outputs.as_slice()
        ),
        (
            "nct6687",
            "nct6683.2592",
            "NCT6687D-R",
            0xA20,
            R_OUTPUTS.as_slice()
        )
    );
    let mut dev = l.device();
    let names: Vec<String> = dev.fan_channels().into_iter().map(|c| c.name).collect();
    assert_eq!(
        names,
        [
            "CPU Fan",
            "Pump Fan",
            "System Fan 6",
            "System Fan 5",
            "System Fan 4",
            "System Fan 3",
            "System Fan 2",
            "System Fan 1"
        ]
    );
    let notes = dev.capabilities().notes;
    assert!(
        notes
            .iter()
            .any(|n| n == "NCT6687D-R through the kernel's nct6683 driver (nct6683.2592)"),
        "{notes:?}"
    );
    assert!(
        notes.iter().any(|n| n
            == "Fan control on this board is experimental. Other fan programs must not run at the same time."),
        "{notes:?}"
    );
    dev.set_fan("header16", FanSet::Duty(50.0)).unwrap();
    let readings = dev.fan_readings();
    assert_eq!(
        readings
            .iter()
            .find(|r| r.channel == "header16")
            .unwrap()
            .rpm,
        Some(1200)
    );
    dev.set_fan("header16", FanSet::Hardware).unwrap();
    // W8, with Candela's reads of pwm16 and pwm16_enable in its round (as G12).
    assert_eq!(
        l.take(),
        lines(
            "
            read pwm16_enable = 2
            read pwm16 = 153
            write pwm16_enable 1
            write pwm16 128
            read fan16_input = 1200
            read pwm16 = 128
            read pwm16_enable = 1
            write pwm16_enable 2
            read pwm16_enable = 2
            "
        )
    );
    assert_eq!(value(&dir, "pwm16_enable"), "2");
    assert!(l.records().is_empty());
}

#[test]
fn the_nct6687d_is_driven_only_through_the_kernels_driver_on_its_map() {
    // The plain map: headers 1 to 8 on a board without the 800-series names.
    let l = Linux::new("w8-plain", MSI, "PRO X670-P WIFI (MS-7E27)");
    nct6687(&l, "nct6683.2592", "nct6683", &[1, 2, 3, 4, 5, 6, 7, 8]);
    let (chips, notes) = sysfs::find(&l.tree.root);
    assert!(notes.is_empty(), "{notes:?}");
    assert_eq!(
        (chips[0].chip, chips[0].outputs.as_slice()),
        ("NCT6687D", [1u8, 2, 3, 4, 5, 6, 7, 8].as_slice())
    );
    // The 800-series headers on an older board's name: the maps disagree.
    let l = Linux::new("w8-maps", MSI, "PRO X670-P WIFI (MS-7E27)");
    nct6687(&l, "nct6683.2592", "nct6683", &R_OUTPUTS);
    let (chips, notes) = sysfs::find(&l.tree.root);
    assert!(chips.is_empty(), "{chips:?}");
    assert_eq!(
        notes,
        ["nct6687: the kernel's headers and the board's name give different maps (open question 47): read only"]
    );
    // The out-of-tree nct6687 driver names its folder nct6687 too.
    let l = Linux::new("w8-oot", MSI, "MAG B850M MORTAR WIFI (MS-7E61)");
    nct6687(&l, "nct6687.2592", "nct6687", &R_OUTPUTS);
    let (chips, notes) = sysfs::find(&l.tree.root);
    assert!(chips.is_empty(), "{chips:?}");
    assert_eq!(
        notes,
        ["nct6687: bound to the \"nct6687\" driver, not nct6683: read only"]
    );
    // The NCT6686D stays read only, the kernel's tested board included.
    let l = Linux::new("w8-6686", "ASRock", "B850 Steel Legend WiFi");
    l.tree.hwmon(
        4,
        "nct6686",
        "nct6683.2592",
        "nct6683",
        &[("pwm1", "128"), ("pwm1_enable", "2")],
    );
    let (chips, notes) = sysfs::find(&l.tree.root);
    assert!(chips.is_empty(), "{chips:?}");
    assert_eq!(
        notes,
        ["nct6686: fan control of the NCT6686D is left out for now (open question 47)"]
    );
}

#[test]
fn a_header_manual_before_candela_gets_its_duty_back_and_its_mode_left() {
    let l = Linux::new("manual", "", "");
    let dir = nct6799(&l, "1", "200");
    let mut dev = l.device();
    dev.set_fan("header2", FanSet::Duty(50.0)).unwrap();
    let rec = &l.records()[0];
    assert_eq!(
        rec.saved,
        Saved::Sysfs {
            enable: 1,
            pwm: 200
        }
    );
    assert!(!rec.bios);
    l.take();
    dev.set_fan("header2", FanSet::Hardware).unwrap();
    // Read back (open question 45); this test used to stop at the write.
    assert_eq!(l.take(), ["write pwm2 200", "read pwm2 = 200"]);
    assert_eq!(
        (value(&dir, "pwm2_enable"), value(&dir, "pwm2")),
        ("1".into(), "200".into())
    );
}

#[test]
fn a_mode_the_kernel_refuses_back_ends_at_full_speed_and_keeps_the_record() {
    let l = Linux::new("refused", "", "");
    let dir = nct6799(&l, "5", "102");
    let mut dev = l.device();
    dev.set_fan("header2", FanSet::Duty(50.0)).unwrap();
    // 7.9: writing 5 back checks the curve and can fail with "invalid argument".
    l.kernel.fail("pwm2_enable", "5", 22);
    l.take();
    let e = dev.set_fan("header2", FanSet::Hardware).unwrap_err();
    assert!(e.to_string().contains("it now runs at full speed"), "{e}");
    let j = l.take();
    assert_eq!(
        j.iter()
            .filter(|x| *x == "write pwm2_enable 5: error 22")
            .count(),
        11
    );
    assert_eq!(j.iter().filter(|x| *x == "sleep 1000ms").count(), 10);
    // 254, the highest Candela writes, so pwm2_enable keeps reading 1.
    assert_eq!(j[j.len() - 2..], ["write pwm2_enable 1", "write pwm2 254"]);
    assert_eq!(
        (value(&dir, "pwm2_enable"), value(&dir, "pwm2")),
        ("1".into(), "254".into())
    );
    assert_eq!(l.records().len(), 1);
}

#[test]
fn no_permission_points_to_the_udev_rule() {
    let l = Linux::new("perm", "", "");
    let dir = nct6799(&l, "5", "102");
    l.kernel.fail("pwm2_enable", "", 13);
    let mut dev = l.device();
    let e = dev.set_fan("header2", FanSet::Duty(50.0)).unwrap_err();
    assert!(e.to_string().contains("docs/linux-permissions.md"), "{e}");
    assert_eq!(value(&dir, "pwm2_enable"), "5");
}

#[test]
fn a_header_another_program_took_is_left_to_it_on_linux() {
    let l = Linux::new("fight", "", "");
    let dir = nct6799(&l, "5", "102");
    let mut dev = l.device();
    dev.set_fan("header2", FanSet::Duty(50.0)).unwrap();
    dev.fan_readings();
    // Another program puts it back through the driver.
    l.kernel.write(&dir.join("pwm2_enable"), "5").unwrap();
    for _ in 0..2 {
        l.clock.advance(std::time::Duration::from_secs(1));
        dev.fan_readings();
    }
    l.take();
    l.clock.advance(std::time::Duration::from_secs(1));
    assert!(dev.set_fan("header2", FanSet::Duty(70.0)).is_err());
    dev.set_fan("header2", FanSet::Hardware).unwrap();
    assert!(l.take().iter().all(|x| !x.starts_with("write")));
    assert_eq!(l.records().len(), 1);
}

#[test]
fn a_header_still_held_after_the_device_was_turned_off_and_on_goes_back_on_linux() {
    let l = Linux::new("off-on", "", "");
    let dir = nct6799(&l, "5", "102");
    let mut dev = l.device();
    dev.set_fan("header2", FanSet::Duty(35.0)).unwrap();
    dev.set_fan("header2", FanSet::Release).unwrap();
    dev.stop().unwrap();
    let mut dev = l.device();
    dev.set_fan("header2", FanSet::Hardware).unwrap();
    assert_eq!(value(&dir, "pwm2_enable"), "5");
    assert!(l.records().is_empty());
}

/// A second later, a round.
fn tick(l: &Linux, dev: &mut BoardFans) {
    l.clock.advance(Duration::from_secs(1));
    dev.fan_readings();
}

/// What the kernel reports for `pwm2_enable` now.
fn shown_enable(l: &Linux, dir: &Path) -> String {
    l.kernel.read(&dir.join("pwm2_enable")).unwrap().trim().to_string()
}

#[test]
fn a_header_at_full_speed_and_down_again_stays_candelas_on_linux() {
    let l = Linux::new("full-speed", "", "");
    let dir = nct6799(&l, "5", "102");
    let mut dev = l.device();
    dev.set_fan("header2", FanSet::Duty(50.0)).unwrap();
    tick(&l, &mut dev);
    for step in 0..20 {
        l.clock.advance(Duration::from_secs(1));
        // 20 s of 100 %, then down 1 % a second.
        let percent = if step < 10 { 100.0 } else { 100.0 - (step - 9) as f32 };
        dev.set_fan("header2", FanSet::Duty(percent)).unwrap();
        dev.fan_readings();
        assert_eq!(shown_enable(&l, &dir), "1", "step {step}");
    }
    assert!(value(&dir, "pwm2").parse::<u8>().unwrap() < 254);
    dev.set_fan("header2", FanSet::Hardware).unwrap();
    assert_eq!(value(&dir, "pwm2_enable"), "5");
    assert!(l.records().is_empty());
}

#[test]
fn a_header_the_bios_runs_at_full_speed_goes_back_to_full_speed_on_linux() {
    let l = Linux::new("bios-full", "", "");
    let dir = nct6799(&l, "1", "255");
    assert_eq!(shown_enable(&l, &dir), "0");
    let mut dev = l.device();
    dev.set_fan("header2", FanSet::Duty(50.0)).unwrap();
    tick(&l, &mut dev);
    dev.set_fan("header2", FanSet::Hardware).unwrap();
    assert_eq!(value(&dir, "pwm2"), "255");
    l.clock.advance(REFRESH);
    assert_eq!(shown_enable(&l, &dir), "0");
    assert!(l.records().is_empty());
}

#[test]
fn a_header_an_older_version_left_at_255_is_handed_back_at_the_next_start() {
    let l = Linux::new("crash-255", "", "");
    let dir = nct6799(&l, "1", "255");
    RecordFile::new(l.records.clone())
        .put(Record {
            chip: "NCT6799D".into(),
            id: 0,
            base: 0x290,
            header: 2,
            saved: Saved::Sysfs {
                enable: 5,
                pwm: 102,
            },
            bios: true,
            lowest: 0,
            device: Some("nct6775.656".into()),
            slot: None,
            board: None,
        })
        .unwrap();
    let done = sysfs::recover_all(
        &l.tree.root,
        l.records.clone(),
        Arc::clone(&l.kernel) as Arc<dyn Files>,
        Arc::clone(&l.clock) as Arc<dyn super::super::Clock>,
    );
    assert_eq!(done, ["NCT6799D header 2: handed back to the board"]);
    assert_eq!(value(&dir, "pwm2_enable"), "5");
    assert!(l.records().is_empty());
}

#[test]
fn what_a_crash_left_on_linux_is_handed_back_at_the_next_start() {
    let l = Linux::new("crash", "", "");
    let dir = nct6799(&l, "1", "128");
    std::fs::write(dir.join("pwm1_enable"), "5\n").unwrap();
    let file = RecordFile::new(l.records.clone());
    let rec = |header, device: &str, saved| Record {
        chip: "NCT6799D".into(),
        id: 0,
        base: 0x290,
        header,
        saved,
        bios: true,
        lowest: 0,
        device: Some(device.into()),
        slot: None,
        board: None,
    };
    file.put(rec(
        2,
        "nct6775.656",
        Saved::Sysfs {
            enable: 5,
            pwm: 102,
        },
    ))
    .unwrap();
    file.put(rec(
        1,
        "nct6775.656",
        Saved::Sysfs {
            enable: 5,
            pwm: 100,
        },
    ))
    .unwrap();
    file.put(rec(2, "nct6775.2624", Saved::Sysfs { enable: 2, pwm: 80 }))
        .unwrap();
    let done = sysfs::recover_all(
        &l.tree.root,
        l.records.clone(),
        Arc::clone(&l.kernel) as Arc<dyn Files>,
        Arc::clone(&l.clock) as Arc<dyn super::super::Clock>,
    );
    assert_eq!(
        done,
        [
            "NCT6799D header 2: handed back to the board",
            "NCT6799D header 1: automatic already; its saved setting is dropped",
        ]
    );
    assert_eq!(value(&dir, "pwm2_enable"), "5");
    let left: Vec<Option<String>> = l.records().into_iter().map(|r| r.device).collect();
    assert_eq!(left, [Some("nct6775.2624".to_string())]);
}

#[test]
fn wake_finds_the_device_again_under_a_new_number() {
    let l = Linux::new("wake", "", "");
    let dir = nct6799(&l, "5", "102");
    let mut dev = l.device();
    dev.set_fan("header2", FanSet::Duty(50.0)).unwrap();
    dev.set_fan("header2", FanSet::Release).unwrap();
    dev.stop().unwrap();
    // The drivers don't restore the mode; the hwmon number changed.
    let moved = l.tree.root.hwmon.join("hwmon9");
    std::fs::rename(&dir, &moved).unwrap();
    l.take();
    dev.start().unwrap();
    let j = l.take();
    assert_eq!(j[0], "sleep 3000ms");
    assert!(j.contains(&"write pwm2_enable 5".to_string()), "{j:?}");
    assert_eq!(value(&moved, "pwm2_enable"), "5");
    assert!(l.records().is_empty());
    std::fs::write(moved.join("pwm2"), "90\n").unwrap();
    dev.set_fan("header2", FanSet::Duty(50.0)).unwrap();
    assert_eq!(l.records()[0].saved, Saved::Sysfs { enable: 5, pwm: 90 });
    assert_eq!(value(&moved, "pwm2"), "128");
}

#[test]
fn an_it8689_on_a_gigabyte_board_gets_no_fan_device() {
    // Open question 41: readings only there; elsewhere, and other chips there,
    // as before.
    for (vendor, name, device) in [
        ("Gigabyte Technology Co., Ltd.", "it8689", false),
        ("ASUSTeK COMPUTER INC.", "it8689", true),
        ("Gigabyte Technology Co., Ltd.", "it8628", true),
    ] {
        let l = Linux::new("gigabyte-linux", vendor, "SOME BOARD");
        l.tree.hwmon(
            2,
            name,
            "it87.2624",
            "it87",
            &[("pwm1", "80"), ("pwm1_enable", "2")],
        );
        let (devices, notes) = sysfs::devices_with(
            &l.tree.root,
            l.records.clone(),
            Arc::clone(&l.kernel) as Arc<dyn Files>,
            Arc::clone(&l.clock) as Arc<dyn super::super::Clock>,
        );
        assert_eq!(devices.len(), usize::from(device), "{vendor} {name}: {notes:?}");
        assert_eq!(
            notes.iter().any(|n| n.ends_with(
                "no fan control: taking over its headers isn't confirmed on Gigabyte boards; readings only"
            )),
            !device,
            "{notes:?}"
        );
        assert!(writes_in(&l.take()).is_empty());
    }
}

fn writes_in(journal: &[String]) -> Vec<String> {
    journal.iter().filter(|l| l.starts_with("write")).cloned().collect()
}

/// A sleep Linux doesn't announce: the board's firmware puts header 2 back as it
/// wishes (`enable`, `pwm`) and fan control's round comes before the wake is
/// noticed. Then the wake's stop and start (`DeviceManager::restart_all`), and a
/// minute of rounds. Header 2's files at the end, and what the rounds were told.
fn woken(what: &str, enable: &str, pwm: &str) -> (String, Vec<String>) {
    use std::time::Duration;
    let l = Linux::new(what, "", "");
    let dir = nct6799(&l, "5", "102");
    let mut dev = l.device();
    dev.start().unwrap();
    dev.set_fan("header2", FanSet::Duty(50.0)).unwrap();
    l.clock.advance(Duration::from_secs(1));
    dev.fan_readings();
    std::fs::write(dir.join("pwm2_enable"), format!("{enable}\n")).unwrap();
    std::fs::write(dir.join("pwm2"), format!("{pwm}\n")).unwrap();
    let mut said = Vec::new();
    for _ in 0..3 {
        l.clock.advance(Duration::from_secs(1));
        said.push(format!("{:?}", dev.set_fan("header2", FanSet::Duty(55.0)).is_ok()));
        dev.fan_readings();
    }
    let _ = dev.set_fan("header2", FanSet::Hardware);
    dev.stop().unwrap();
    dev.start().unwrap();
    for _ in 0..3 {
        l.clock.advance(Duration::from_secs(20));
        said.push(format!("{:?}", dev.set_fan("header2", FanSet::Duty(55.0)).is_ok()));
        dev.fan_readings();
    }
    (format!("pwm2_enable {} pwm2 {}", value(&dir, "pwm2_enable"), value(&dir, "pwm2")), said)
}

#[test]
fn after_a_wake_the_board_put_back_to_automatic_candela_takes_the_header_again() {
    let (files, said) = woken("woke-auto", "5", "102");
    assert_eq!(files, "pwm2_enable 1 pwm2 140");
    assert_eq!(said.last().map(String::as_str), Some("true"), "{said:?}");
}

