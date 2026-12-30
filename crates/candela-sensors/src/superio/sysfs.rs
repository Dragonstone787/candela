//! Linux (7.9): the headers through the kernel's own drivers' files. Reading stays
//! with the hwmon source; this drives `pwmN` and `pwmN_enable` of the headers the
//! user hands over, and nothing else ([`FileGate`]).
//!
//! Driven: the nct6775 driver's classic chips (nct6779, nct6791 to nct6799) and
//! the kernel's it87 driver on the chips with 8-bit duty registers, first chip
//! only (it8613, it8620, it8628, it8689, it8721, it8728, it8771, it8772). The
//! kernel's it87 is told from the out-of-tree one by the missing
//! `/sys/module/it87/parameters/mmio`. And, experimental, MSI's NCT6687D through
//! the kernel's own nct6683 driver (open question 54): a hwmon folder named
//! nct6687 whose `device/driver` link names `nct6683` (the out-of-tree nct6687
//! driver stays read only), on a board whose maker is MSI, only the headers with a
//! `pwmN_enable` file, and only when those files and the board's name give the same
//! map (the kernel decides the map by the customer id, which Linux doesn't show:
//! `pwm1`, `pwm2`, `pwm11` to `pwm16` on an 800-series board, `pwm1` to `pwm8`
//! on the others). Its headers are taken over only from `pwmN_enable` 1 or 2,
//! the only values that driver has (W8). The curve, temperature-source and
//! step-time files it adds are never written. Everything else is read only.
//!
//! G12 and G13 spell the steps out. Candela also reads `pwmN` before the first
//! change (7.9 step 3.1; G13 leaves that read out) and reads `pwmN_enable` back
//! after a hand-back (7.5; G13 leaves that out too): open question 29.
//!
//! Manual mode at duty 255 reads as `pwmN_enable` 0 in nct6775 and it87 ("full
//! speed"), and the drivers refresh that value only every 1.5 s or so. So Candela
//! writes 254 at most ([`TOP`]: every chip it drives here has 8-bit duty
//! registers, which take 254 as it is), and `pwmN_enable` 1 keeps meaning
//! "Candela's". A header found at 0 is saved as what that means, manual at 255,
//! and a record whose header reads 0 at 255 (left by an older version) counts as
//! still manual.

use super::chips::{self, BoardName};
use super::device::{
    self, Backend, BoardFans, ChipInfo, Failure, HeaderNow, Snapshot, TakeResult, Watch,
};
use super::gate::{FileArmed, FileGate};
use super::headers::{self, Header};
use super::records::{Record, RecordFile, Saved};
use super::{Clock, RealClock};
use candela_core::{Device, DeviceError};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The highest duty Candela writes (see the module's header).
pub(crate) const TOP: u8 = 254;

/// Where the files are.
#[derive(Clone, Debug)]
pub(crate) struct SysRoot {
    /// `/sys/class/hwmon`.
    pub hwmon: PathBuf,
    /// `/sys/module/it87/parameters/mmio`.
    pub it87_mmio: PathBuf,
    /// `/sys/class/dmi/id`.
    pub dmi: PathBuf,
}

impl Default for SysRoot {
    fn default() -> Self {
        Self {
            hwmon: PathBuf::from("/sys/class/hwmon"),
            it87_mmio: PathBuf::from("/sys/module/it87/parameters/mmio"),
            dmi: PathBuf::from("/sys/class/dmi/id"),
        }
    }
}

/// File access, so that the tests can watch it and fail writes as the kernel does.
pub(crate) trait Files: Send + Sync {
    fn read(&self, path: &Path) -> std::io::Result<String>;
    fn write(&self, path: &Path, value: &str) -> std::io::Result<()>;
}

/// The real files.
pub(crate) struct RealFiles;

impl Files for RealFiles {
    fn read(&self, path: &Path) -> std::io::Result<String> {
        std::fs::read_to_string(path)
    }

    fn write(&self, path: &Path, value: &str) -> std::io::Result<()> {
        std::fs::write(path, value)
    }
}

/// hwmon device names Candela drives, the driver they must be bound to, and the
/// chip name section 9 knows them by.
pub(crate) const DRIVEN: &[(&str, &str, &str)] = &[
    ("nct6779", "nct6775", "NCT6779D"),
    ("nct6791", "nct6775", "NCT6791D"),
    ("nct6792", "nct6775", "NCT6792D"),
    ("nct6793", "nct6775", "NCT6793D"),
    ("nct6795", "nct6775", "NCT6795D"),
    ("nct6796", "nct6775", "NCT6796D"),
    ("nct6797", "nct6775", "NCT6797D"),
    ("nct6798", "nct6775", "NCT6798D"),
    ("nct6799", "nct6775", "NCT6799D"),
    ("it8613", "it87", "IT8613E"),
    ("it8620", "it87", "IT8620E"),
    ("it8628", "it87", "IT8628E"),
    ("it8689", "it87", "IT8689E"),
    ("it8721", "it87", "IT8721F"),
    ("it8728", "it87", "IT8728F"),
    ("it8771", "it87", "IT8771E"),
    ("it8772", "it87", "IT8772E"),
    // Open question 54; the chip's name depends on the board ([`ec_chip`]).
    ("nct6687", "nct6683", "NCT6687D"),
];

/// Open question 55 on Linux: the line behind the board's "?" for the NCT6687D
/// (MSI Center runs only on Windows, so it isn't named here).
const EC_EXPERIMENTAL: &str =
    "Fan control on this board is experimental. Other fan programs must not run at the same time.";

/// Super I/O device names that are read but not driven, and why.
const READ_ONLY: &[(&str, &str)] = &[
    (
        "nct6683",
        "fan control of the NCT6683D is left out (open question 47)",
    ),
    (
        "nct6686",
        "fan control of the NCT6686D is left out for now (open question 47)",
    ),
    (
        "it8790",
        "the second ITE chip is read only (open question 11)",
    ),
    (
        "it8792",
        "the second ITE chip is read only (open question 11)",
    ),
    (
        "it87952",
        "the second ITE chip is read only (open question 11)",
    ),
    ("nct6775", "the older Nuvoton chips are read only"),
    ("nct6776", "the older Nuvoton chips are read only"),
];

/// One hwmon device Candela may drive.
#[derive(Clone, Debug)]
pub(crate) struct HwmonChip {
    pub dir: PathBuf,
    pub name: String,
    /// The device folder's name (`nct6775.656`).
    pub device: String,
    pub chip: &'static str,
    /// The platform device number is the base address (7.9 step 1); 0 when not.
    pub base: u16,
    pub outputs: Vec<u8>,
}

fn link_name(path: &Path) -> Option<String> {
    let target = std::fs::read_link(path).ok()?;
    target.file_name()?.to_str().map(str::to_string)
}

fn read_trim(path: &Path) -> Option<String> {
    std::fs::read_to_string(path)
        .ok()
        .map(|s| s.trim().to_string())
}

/// The board's name from DMI.
pub(crate) fn board_name(root: &SysRoot) -> BoardName {
    BoardName::new(
        read_trim(&root.dmi.join("board_vendor")).unwrap_or_default(),
        read_trim(&root.dmi.join("board_name")).unwrap_or_default(),
    )
}

/// Open question 54: the NCT6687D's name on `board` and whether the headers the
/// kernel's driver offers (`outputs`) fit the map that name gives; why not if not.
fn ec_chip(board: &BoardName, outputs: &[u8]) -> Result<&'static str, String> {
    if !board.is_msi() {
        return Err("fan control only on MSI boards (open question 54): read only".into());
    }
    let (chip, map) = if chips::is_6687r(board) {
        ("NCT6687D-R", chips::EcMap::R)
    } else {
        ("NCT6687D", chips::EcMap::Plain)
    };
    if outputs.iter().all(|&n| map.drives(n - 1)) {
        Ok(chip)
    } else {
        Err("the kernel's headers and the board's name give different maps (open question 47): read only".into())
    }
}

/// 7.9 step 1: the hwmon devices Candela drives, and notes on the ones it doesn't.
pub(crate) fn find(root: &SysRoot) -> (Vec<HwmonChip>, Vec<String>) {
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(&root.hwmon)
        .map(|rd| rd.flatten().map(|e| e.path()).collect())
        .unwrap_or_default();
    dirs.sort();
    let mut chips = Vec::new();
    let mut notes = Vec::new();
    for dir in dirs {
        let Some(name) = read_trim(&dir.join("name")) else {
            continue;
        };
        if let Some((_, why)) = READ_ONLY.iter().find(|(n, _)| *n == name) {
            notes.push(format!("{name}: {why}"));
            continue;
        }
        let Some(&(_, want, chip)) = DRIVEN.iter().find(|(n, _, _)| *n == name) else {
            continue;
        };
        let device_dir = dir.join("device");
        let driver = link_name(&device_dir.join("driver")).unwrap_or_default();
        if driver != want {
            notes.push(format!(
                "{name}: bound to the {driver:?} driver, not {want}: read only"
            ));
            continue;
        }
        if want == "it87" && root.it87_mmio.exists() {
            notes.push(format!(
                "{name}: the out-of-tree it87 driver is loaded: read only (open question 12)"
            ));
            continue;
        }
        let device = std::fs::canonicalize(&device_dir)
            .ok()
            .and_then(|p| p.file_name().and_then(|n| n.to_str()).map(str::to_string))
            .unwrap_or_default();
        let base = device
            .rsplit_once('.')
            .and_then(|(_, n)| n.parse::<u16>().ok())
            .unwrap_or(0);
        // The NCT6687D-R's headers go up to 16 (its channels 10 to 15).
        let last = if name == "nct6687" { 16 } else { 7 };
        let outputs: Vec<u8> = (1..=last)
            .filter(|n| {
                dir.join(format!("pwm{n}")).exists() && dir.join(format!("pwm{n}_enable")).exists()
            })
            .collect();
        let chip = if name == "nct6687" {
            match ec_chip(&board_name(root), &outputs) {
                Ok(chip) => chip,
                Err(why) => {
                    notes.push(format!("{name}: {why}"));
                    continue;
                }
            }
        } else {
            chip
        };
        chips.push(HwmonChip {
            dir,
            name,
            device,
            chip,
            base,
            outputs,
        });
    }
    (chips, notes)
}

/// One hwmon device as a fan device's backend.
pub(crate) struct SysfsBackend {
    root: SysRoot,
    chip: HwmonChip,
    headers: Vec<Header>,
    gate: FileGate,
    records: Option<RecordFile>,
    /// The records of the headers taken over this session, also kept here: a
    /// hand-back doesn't depend on the file being readable at that moment.
    kept: HashMap<u8, Record>,
    files: Arc<dyn Files>,
    clock: Arc<dyn Clock>,
    last: Option<Snapshot>,
    seq: u64,
}

impl SysfsBackend {
    pub(crate) fn new(
        root: SysRoot,
        chip: HwmonChip,
        board: &BoardName,
        records: Option<RecordFile>,
        files: Arc<dyn Files>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        let headers = chip
            .outputs
            .iter()
            .filter_map(|&n| headers::header(chip.chip, false, board, n))
            .collect();
        Self {
            gate: FileGate::new(chip.dir.clone()),
            root,
            chip,
            headers,
            records,
            kept: HashMap::new(),
            files,
            clock,
            last: None,
            seq: 0,
        }
    }

    fn path(&self, file: &str) -> PathBuf {
        self.chip.dir.join(file)
    }

    fn read_num(&self, file: &str) -> Result<i64, String> {
        let path = self.path(file);
        let text = self
            .files
            .read(&path)
            .map_err(|e| format!("can't read {}: {e}", path.display()))?;
        text.trim()
            .parse()
            .map_err(|_| format!("{} reads {:?}", path.display(), text.trim()))
    }

    fn write(&self, file: &str, value: &str) -> Result<(), String> {
        let path = self.path(file);
        self.gate.check(&path, value)?;
        self.files.write(&path, value).map_err(|e| {
            if e.kind() == std::io::ErrorKind::PermissionDenied {
                format!(
                    "no permission to write {}: Candela's service needs root rights or the udev rule in docs/linux-permissions.md",
                    path.display()
                )
            } else {
                format!("writing {value} to {} failed: {e}", path.display())
            }
        })
    }

    /// The record of `header` on disk; an error when the file can't be read.
    fn record(&self, header: u8) -> Result<Option<Record>, String> {
        match &self.records {
            Some(file) => file.find(0, self.chip.base, header, Some(&self.chip.device)),
            None => Ok(None),
        }
    }

    /// The saved setting of `header`: from the file, or what this session kept
    /// when the file can't be read or lost it.
    fn saved_record(&self, header: u8) -> Result<Record, String> {
        match (self.record(header), self.kept.get(&header)) {
            (Ok(Some(r)), _) => Ok(r),
            (_, Some(r)) => Ok(r.clone()),
            (Ok(None), None) => Err("its saved setting isn't on disk any more".into()),
            (Err(e), None) => Err(e),
        }
    }

    /// One hand-back (7.9 step 5): the saved `pwmN_enable`, read back; or, when it
    /// was manual already, the saved `pwmN`.
    fn restore_once(&self, header: u8, saved: Saved) -> Result<(), String> {
        let Saved::Sysfs { enable, pwm } = saved else {
            return Err("saved bytes of another kind".into());
        };
        if enable == 1 {
            // Manual before Candela: the saved duty, read back (open question 45).
            let file = format!("pwm{header}");
            self.write(&file, &pwm.to_string())?;
            let back = self.read_num(&file)?;
            return if back == i64::from(pwm) {
                Ok(())
            } else {
                Err(format!("{file} reads {back} after writing {pwm}"))
            };
        }
        let file = format!("pwm{header}_enable");
        self.write(&file, &enable.to_string())?;
        let back = self.read_num(&file)?;
        if back == enable {
            Ok(())
        } else {
            Err(format!("{file} reads {back} after writing {enable}"))
        }
    }

    fn hand_back_with(&mut self, header: u8, retry: bool) -> Result<(), Failure> {
        match self.saved_record(header) {
            Ok(rec) => self.give_back(&rec, retry),
            // Nothing to give back: full speed rather than the last duty (the gate
            // refuses it for a header not taken over).
            Err(e) => {
                let full = self.full_speed(header);
                Err(Failure::new(
                    device::failed_message(&e, full.clone()),
                    full.is_ok(),
                ))
            }
        }
    }

    fn full_speed(&self, header: u8) -> Result<(), String> {
        self.write(&format!("pwm{header}_enable"), "1")?;
        self.write(&format!("pwm{header}"), &TOP.to_string())
    }

    /// 7.5 with retries (with `retry`); the record goes when it worked.
    fn give_back(&mut self, rec: &Record, retry: bool) -> Result<(), Failure> {
        let header = rec.header;
        self.gate.arm(FileArmed {
            header,
            saved_enable: match rec.saved {
                Saved::Sysfs { enable, .. } => enable,
                _ => 1,
            },
            saved_pwm: match rec.saved {
                Saved::Sysfs { pwm, .. } => pwm,
                _ => 255,
            },
            lowest: rec.lowest,
        });
        let clock = Arc::clone(&self.clock);
        let result = if retry {
            let mut once = || self.restore_once(header, rec.saved);
            device::retry(&*clock, &mut once)
        } else {
            self.restore_once(header, rec.saved)
        };
        match result {
            Ok(()) => {
                self.gate.disarm(header);
                self.kept.remove(&header);
                // The header is the board's again; a record left on disk is found
                // automatic at the next start and dropped then.
                if let Some(Err(e)) = self.records.as_ref().map(|f| f.remove(rec)) {
                    tracing::warn!("motherboard fans: header {header} was handed back, but {e}");
                }
                Ok(())
            }
            Err(e) => {
                let full = self.full_speed(header);
                Err(Failure::new(
                    device::failed_message(&e, full.clone()),
                    full.is_ok(),
                ))
            }
        }
    }
}

impl Backend for SysfsBackend {
    fn chip(&self) -> ChipInfo {
        let ec = self.chip.name == "nct6687";
        let mut details = vec![format!(
            "{} through the kernel's {} driver ({})",
            self.chip.chip,
            if ec {
                "nct6683"
            } else if self.chip.name.starts_with("nct") {
                "nct6775"
            } else {
                "it87"
            },
            self.chip.device
        )];
        // Open question 55: the line behind the board's "?".
        if ec {
            details.push(EC_EXPERIMENTAL.to_string());
        }
        ChipInfo {
            name: self.chip.chip.to_string(),
            maker: if self.chip.name.starts_with("nct") {
                "Nuvoton"
            } else {
                "ITE"
            }
            .to_string(),
            key: self.chip.device.clone(),
            location: format!(
                "hwmon {} ({}, {})",
                self.chip.name,
                self.chip.device,
                self.chip.dir.display()
            ),
            details,
            watch: Watch::ModeOnly,
        }
    }

    fn all_headers(&self) -> Vec<Header> {
        self.headers.clone()
    }

    fn headers(&self) -> Vec<Header> {
        self.headers.clone()
    }

    fn snapshot(&mut self, fresh: bool, managed: &[u8]) -> Option<Snapshot> {
        if fresh {
            let mut headers = Vec::new();
            for &n in managed {
                let rpm = self
                    .read_num(&format!("fan{n}_input"))
                    .ok()
                    .map(|v| v.max(0) as u32);
                let now = self
                    .read_num(&format!("pwm{n}"))
                    .ok()
                    .map(|v| v.clamp(0, 255) as u8);
                let manual = self
                    .read_num(&format!("pwm{n}_enable"))
                    .ok()
                    .map(|v| v == 1);
                headers.push((n, HeaderNow { rpm, now, manual }));
            }
            self.seq += 1;
            self.last = Some(Snapshot {
                seq: self.seq,
                headers,
            });
        }
        self.last.clone()
    }

    fn take_over(&mut self, header: u8, duty: u8, lowest: u8) -> Result<TakeResult, DeviceError> {
        let Some(file) = self.records.clone() else {
            return Err(DeviceError::Io(
                "the service didn't say where to keep the header's settings; nothing was written"
                    .into(),
            ));
        };
        let enable = self
            .read_num(&format!("pwm{header}_enable"))
            .map_err(DeviceError::Io)?;
        let pwm = self
            .read_num(&format!("pwm{header}"))
            .map_err(DeviceError::Io)?;
        let pwm = pwm.clamp(0, 255) as u8;
        // The kernel's nct6683 has only 1 (manual) and 2 (the firmware's curve).
        if self.chip.name == "nct6687" && !matches!(enable, 1 | 2) {
            return Err(DeviceError::Unsupported(format!(
                "pwm{header}_enable reads {enable}, not 1 or 2; nothing was written"
            )));
        }
        // 0 is manual at 255 (the module's header): handed back as that.
        let (enable, pwm) = if enable == 0 { (1, 255) } else { (enable, pwm) };
        let manual = enable == 1;
        let existing = self
            .record(header)
            .map_err(|e| DeviceError::Io(format!("{e}; nothing was written")))?
            .or_else(|| self.kept.get(&header).cloned());
        let (saved, bios) = match existing {
            Some(r) if manual => {
                self.kept.insert(header, r.clone());
                (r.saved, r.bios)
            }
            _ => {
                let saved = Saved::Sysfs { enable, pwm };
                let record = Record {
                    chip: self.chip.chip.to_string(),
                    id: 0,
                    base: self.chip.base,
                    header,
                    saved,
                    bios: !manual,
                    lowest,
                    device: Some(self.chip.device.clone()),
                    slot: None,
                    board: None,
                };
                file.put(record.clone())
                    .map_err(|e| DeviceError::Io(format!("{e}; nothing was written")))?;
                self.kept.insert(header, record);
                (saved, !manual)
            }
        };
        let Saved::Sysfs {
            enable: saved_enable,
            pwm: saved_pwm,
        } = saved
        else {
            return Err(DeviceError::Io("saved bytes of another kind".into()));
        };
        self.gate.arm(FileArmed {
            header,
            saved_enable,
            saved_pwm,
            lowest,
        });
        self.write(&format!("pwm{header}_enable"), "1")
            .map_err(DeviceError::Io)?;
        self.write(&format!("pwm{header}"), &duty.min(TOP).to_string())
            .map_err(DeviceError::Io)?;
        Ok(TakeResult {
            bios,
            now: None,
            manual: None,
            read_back: None,
        })
    }

    fn set_duty(&mut self, header: u8, duty: u8) -> Result<(), DeviceError> {
        self.write(&format!("pwm{header}"), &duty.min(TOP).to_string())
            .map_err(DeviceError::Io)
    }

    fn hand_back(&mut self, header: u8) -> Result<(), Failure> {
        self.hand_back_with(header, true)
    }

    fn hand_back_once(&mut self, header: u8) -> Result<(), Failure> {
        self.hand_back_with(header, false)
    }

    fn held(&mut self, header: u8) -> bool {
        self.saved_record(header).is_ok()
    }

    fn reopen(&mut self) -> Result<(), DeviceError> {
        // The hwmon numbers may change: find the same device again.
        let (chips, _) = find(&self.root);
        let Some(chip) = chips.into_iter().find(|c| c.device == self.chip.device) else {
            return Err(DeviceError::Io(format!(
                "{} wasn't found again",
                self.chip.device
            )));
        };
        self.gate = FileGate::new(chip.dir.clone());
        self.chip = chip;
        self.last = None;
        recover(self);
        Ok(())
    }

    fn close(&mut self) {}

    fn clock(&self) -> Arc<dyn Clock> {
        Arc::clone(&self.clock)
    }
}

/// 7.6 for one device's records: still manual at a duty Candela could have
/// written (at or above the record's lowest: open question 20), it is handed back.
fn recover(backend: &mut SysfsBackend) -> Vec<String> {
    let Some(file) = backend.records.clone() else {
        return Vec::new();
    };
    let records = match file.load_checked() {
        Ok(r) => r,
        Err(e) => {
            let msg = format!("the saved settings of the headers Candela had taken over: {e}; nothing was handed back");
            tracing::warn!("motherboard fans after the last run: {msg}");
            return vec![msg];
        }
    };
    let mut out = Vec::new();
    for rec in records {
        if rec.device.as_deref() != Some(backend.chip.device.as_str())
            || !matches!(rec.saved, Saved::Sysfs { .. })
        {
            continue;
        }
        let what = format!("{} header {}", rec.chip, rec.header);
        let enable = backend.read_num(&format!("pwm{}_enable", rec.header));
        let pwm = backend.read_num(&format!("pwm{}", rec.header));
        // 0 at 255 is manual too: an older version wrote 255.
        let manual = |e: i64, p: &Result<i64, String>| {
            e == 1 || (e == 0 && p.as_ref().is_ok_and(|&p| p == 255))
        };
        let msg = match (enable, pwm) {
            (Ok(e), ref p) if !manual(e, p) => match file.remove(&rec) {
                Ok(()) => format!("{what}: automatic already; its saved setting is dropped"),
                Err(e) => format!("{what}: automatic already; {e}"),
            },
            (Ok(_), Ok(p)) if p < i64::from(rec.lowest) => format!(
                "{what}: manual at a duty Candela doesn't write (another program's, 7.8); left alone, its saved setting kept"
            ),
            (Ok(_), Ok(_)) => match backend.give_back(&rec, true) {
                Ok(()) => format!("{what}: handed back to the board"),
                Err(f) => format!("{what}: {}", f.text),
            },
            (Err(e), _) | (_, Err(e)) => format!("{what}: {e}; its saved setting is kept"),
        };
        tracing::warn!("motherboard fans after the last run: {msg}");
        out.push(msg);
    }
    out
}

fn backends(
    root: &SysRoot,
    path: PathBuf,
    files: Arc<dyn Files>,
    clock: Arc<dyn Clock>,
) -> (Vec<SysfsBackend>, Vec<String>) {
    let (chips, notes) = find(root);
    let board = board_name(root);
    let backends = chips
        .into_iter()
        .map(|c| {
            SysfsBackend::new(
                root.clone(),
                c,
                &board,
                Some(RecordFile::new(path.clone())),
                Arc::clone(&files),
                Arc::clone(&clock),
            )
        })
        .collect();
    (backends, notes)
}

/// 7.6 at start, for every device found.
pub(crate) fn recover_at_start(root: &SysRoot, path: PathBuf) -> Vec<String> {
    recover_all(root, path, Arc::new(RealFiles), Arc::new(RealClock))
}

/// 7.6 for every device found, through `files`.
pub(crate) fn recover_all(
    root: &SysRoot,
    path: PathBuf,
    files: Arc<dyn Files>,
    clock: Arc<dyn Clock>,
) -> Vec<String> {
    let (mut list, _) = backends(root, path, files, clock);
    list.iter_mut().flat_map(recover).collect()
}

/// The fan devices of this PC on Linux. No device for an it8689 on a Gigabyte
/// board (open question 41); what a crash left there is still handed back.
pub(crate) fn devices(root: &SysRoot, path: PathBuf) -> (Vec<Box<dyn Device>>, Vec<String>) {
    devices_with(root, path, Arc::new(RealFiles), Arc::new(RealClock))
}

pub(crate) fn devices_with(
    root: &SysRoot,
    path: PathBuf,
    files: Arc<dyn Files>,
    clock: Arc<dyn Clock>,
) -> (Vec<Box<dyn Device>>, Vec<String>) {
    let (list, mut notes) = backends(root, path, files, clock);
    let gigabyte = board_name(root).maker_is("Gigabyte");
    let mut devices: Vec<Box<dyn Device>> = Vec::new();
    for b in list {
        if gigabyte && b.chip.chip == "IT8689E" {
            notes.push(format!("{}: {GIGABYTE_UNCONFIRMED}", b.chip.name));
        } else if !b.headers.is_empty() {
            devices.push(Box::new(BoardFans::new(Box::new(b))));
        }
    }
    (devices, notes)
}

/// Open question 41's note on Linux.
const GIGABYTE_UNCONFIRMED: &str =
    "no fan control: taking over its headers isn't confirmed on Gigabyte boards; readings only";
