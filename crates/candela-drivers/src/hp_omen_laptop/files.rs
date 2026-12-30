//! Linux: the four files of hp-omen-linux-module, an out-of-tree replacement of
//! Linux's own `hp-wmi` driver (section 3.2). Linux's own driver has no keyboard
//! colours, and only kernel code can call the BIOS method, so without that module's
//! files Candela has nothing to light these keyboards with: it loads, installs or asks
//! for no module, and shows nothing.
//!
//! Each file is one zone: six hex digits (`RRGGBB`) written set it, read give it.
//! The module reads the BIOS's colour table and writes it back for each file write,
//! so each zone written is one table write: one at a time, a second after the last
//! of any opening in this process (section 8; the time is the process's,
//! [`Process`]).

use super::gate::{Clock, EVERY, Process};
use candela_core::Rgb;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Where the module puts its files.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(super) const DIR: &str = "/sys/devices/platform/hp-wmi/rgb_zones";

/// The file of zone `z` (0–3; `zone00` is table offset 25, section 9).
fn file(dir: &Path, z: usize) -> PathBuf {
    dir.join(format!("zone{z:02}"))
}

/// A zone's colour as the file takes it (golden packet 7): six hex digits.
fn text(c: Rgb) -> String {
    format!("{:02X}{:02X}{:02X}", c.r, c.g, c.b)
}

/// A zone's colour as the file gives it: six hex digits, around them nothing but
/// white space. Anything else isn't a form the description knows.
fn colour(text: &str) -> Option<Rgb> {
    let t = text.trim();
    if t.len() != 6 || !t.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let at = |i: usize| u8::from_str_radix(&t[i..i + 2], 16).ok();
    Some(Rgb::new(at(0)?, at(2)?, at(4)?))
}

/// The four files, written at the pace of the table writes behind them.
pub(super) struct ZoneFiles<C> {
    dir: PathBuf,
    clock: C,
    /// What the openings in this process share: when the last file was written.
    process: Arc<Process>,
}

impl<C: Clock> ZoneFiles<C> {
    /// The module's files in `dir`, when all four are there, read as colours and may be
    /// written by Candela. Nothing is written.
    pub(super) fn open(dir: &Path, clock: C, process: Arc<Process>) -> Result<Self, String> {
        let files = Self { dir: dir.to_path_buf(), clock, process };
        files.read()?;
        for z in 0..4 {
            std::fs::OpenOptions::new().write(true).open(file(dir, z)).map_err(|e| {
                if e.kind() == std::io::ErrorKind::PermissionDenied {
                    format!("its files in {} belong to root, and Candela can't write them", dir.display())
                } else {
                    format!("{}: {e}", file(dir, z).display())
                }
            })?;
        }
        Ok(files)
    }

    /// The four zones' colours (z order).
    pub(super) fn read(&self) -> Result<[Rgb; 4], String> {
        let mut out = [Rgb::BLACK; 4];
        for (z, c) in out.iter_mut().enumerate() {
            let path = file(&self.dir, z);
            let read = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            *c = colour(&read).ok_or_else(|| format!("{} reads {:?}, not a colour", path.display(), read.trim()))?;
        }
        Ok(out)
    }

    /// Shows `want` (z order): the zones whose files read otherwise are written, one
    /// at a time, each at least a second after the last of any opening.
    pub(super) fn show(&mut self, want: [Rgb; 4]) -> Result<bool, String> {
        let now = self.read()?;
        let mut wrote = false;
        for z in (0..4).filter(|&z| now[z] != want[z]) {
            if let Some(at) = self.process.wrote() {
                let (now, next) = (self.clock.now(), at + EVERY);
                if now < next {
                    self.clock.sleep(next - now);
                }
            }
            self.process.writes(self.clock.now());
            let path = file(&self.dir, z);
            let mut f = std::fs::OpenOptions::new()
                .write(true)
                .truncate(true)
                .open(&path)
                .map_err(|e| format!("{}: {e}", path.display()))?;
            f.write_all(text(want[z]).as_bytes()).map_err(|e| format!("{}: {e}", path.display()))?;
            wrote = true;
        }
        Ok(wrote)
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::hp_omen_laptop::gate::tests::FakeClock;

    pub(in crate::hp_omen_laptop) fn folder(name: &str, zones: [&str; 4]) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("candela-hp-omen-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for (z, t) in zones.iter().enumerate() {
            std::fs::write(file(&dir, z), t).unwrap();
        }
        dir
    }

    fn files_in(dir: &Path) -> [String; 4] {
        std::array::from_fn(|z| std::fs::read_to_string(file(dir, z)).unwrap())
    }

    /// Golden packet 7: red on the right zone is `FF0000` in `zone00`.
    #[test]
    fn golden_packet_7_and_the_files_forms() {
        assert_eq!(text(Rgb::new(0xFF, 0, 0)), "FF0000");
        assert_eq!(file(Path::new(DIR), 0), Path::new("/sys/devices/platform/hp-wmi/rgb_zones/zone00"));
        assert_eq!(file(Path::new(DIR), 3), Path::new("/sys/devices/platform/hp-wmi/rgb_zones/zone03"));
        assert_eq!(colour("0000ff\n"), Some(Rgb::new(0, 0, 0xFF)));
        assert_eq!(colour(" 12AbCd "), Some(Rgb::new(0x12, 0xAB, 0xCD)));
        for wrong in ["", "FF00", "FF00000", "0xFF00", "#FF0000", "GG0000", "FF 00 00", "+F0000"] {
            assert_eq!(colour(wrong), None, "{wrong:?}");
        }
    }

    #[test]
    fn only_the_zones_that_differ_are_written_a_second_apart() {
        let dir = folder("show", ["0000FF\n", "0000FF\n", "0000FF\n", "0000FF\n"]);
        let clock = FakeClock::new();
        let start = clock.now();
        let mut f = ZoneFiles::open(&dir, clock.clone(), Arc::default()).unwrap();
        assert_eq!(files_in(&dir), ["0000FF\n", "0000FF\n", "0000FF\n", "0000FF\n"], "opening writes nothing");
        let blue = Rgb::new(0, 0, 0xFF);
        assert!(!f.show([blue; 4]).unwrap(), "what shows already isn't written");
        let red = Rgb::new(0xFF, 0, 0);
        assert!(f.show([red, blue, blue, red]).unwrap());
        assert_eq!(files_in(&dir), ["FF0000", "0000FF\n", "0000FF\n", "FF0000"]);
        // Two zones: the second a second after the first.
        assert_eq!(clock.now(), start + EVERY);
        assert!(f.show([red, red, blue, red]).unwrap());
        assert_eq!(clock.now(), start + EVERY * 2);
        assert_eq!(f.read().unwrap(), [red, red, blue, red]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The pace is the process's: a new opening's first write waits a second after
    /// the last of the one before.
    #[test]
    fn a_new_opening_waits_a_second_after_the_last_write() {
        let dir = folder("again", ["0000FF", "0000FF", "0000FF", "0000FF"]);
        let (clock, process) = (FakeClock::new(), Arc::<Process>::default());
        let mut first = ZoneFiles::open(&dir, clock.clone(), Arc::clone(&process)).unwrap();
        let red = Rgb::new(0xFF, 0, 0);
        let blue = Rgb::new(0, 0, 0xFF);
        assert!(first.show([red, blue, blue, blue]).unwrap());
        let wrote = clock.now();
        let mut second = ZoneFiles::open(&dir, clock.clone(), process).unwrap();
        clock.pass(EVERY / 4);
        assert!(second.show([blue; 4]).unwrap());
        assert_eq!(clock.now(), wrote + EVERY);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_or_unknown_files_are_not_opened() {
        let dir = folder("unknown", ["0000FF", "0000FF", "0000FF", "blue"]);
        let e = ZoneFiles::open(&dir, FakeClock::new(), Arc::default()).err().unwrap();
        assert!(e.contains("not a colour"), "{e}");
        std::fs::remove_file(file(&dir, 3)).unwrap();
        assert!(ZoneFiles::open(&dir, FakeClock::new(), Arc::default()).is_err());
        assert_eq!(files_in_three(&dir), ["0000FF", "0000FF", "0000FF"], "nothing written");
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn files_in_three(dir: &Path) -> [String; 3] {
        std::array::from_fn(|z| std::fs::read_to_string(file(dir, z)).unwrap())
    }
}
