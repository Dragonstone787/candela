//! Linux: how much each drive reads and writes (`disks.rs`), and the free space of
//! each mounted partition, from the file systems the kernel has in memory. A drive's temperature comes from its hwmon chip
//! (`crate::hwmon`); its health takes root.

use super::disks::{self, Disk, sectors};
use super::{Space, Volume};
use crate::poller::BlockingSource;
use crate::util::sanitize_id;
use candela_core::SensorReading;
use std::ffi::CString;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// How often the drives and the mounted partitions are looked for.
const SCAN_EVERY: Duration = Duration::from_secs(60);

/// Where the kernel's files are; tests point these into a temp dir.
pub(crate) struct Paths {
    pub mounts: PathBuf,
    pub diskstats: PathBuf,
    pub block: PathBuf,
}

impl Default for Paths {
    fn default() -> Self {
        Self { mounts: "/proc/self/mounts".into(), diskstats: "/proc/diskstats".into(), block: "/sys/block".into() }
    }
}

/// A mounted partition.
struct Mounted {
    at: PathBuf,
    /// Its name in `/proc/diskstats` (`sda1`, `dm-0`).
    device: String,
    volume: Volume,
}

pub(crate) struct Drives {
    paths: Paths,
    space: fn(&Path) -> Option<Space>,
    disks: Vec<Disk>,
    mounted: Vec<Mounted>,
    scanned: Option<Instant>,
}

impl Drives {
    pub(crate) fn new() -> Self {
        Self::with(Paths::default(), space)
    }

    fn with(paths: Paths, space: fn(&Path) -> Option<Space>) -> Self {
        Self { paths, space, disks: Vec::new(), mounted: Vec::new(), scanned: None }
    }

    fn scan(&mut self) {
        self.disks = disks::find(&self.paths.block, std::mem::take(&mut self.disks));
        let text = std::fs::read_to_string(&self.paths.mounts).unwrap_or_default();
        let mut old = std::mem::take(&mut self.mounted);
        for (source, at) in partitions(&text) {
            // `/dev/mapper/vg-root` is a link to `/dev/dm-0`.
            let source = std::fs::canonicalize(&source).unwrap_or(source);
            let device = source.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let kept = old.iter().position(|m| m.at == at && m.device == device).map(|i| old.swap_remove(i));
            self.mounted.push(kept.unwrap_or_else(|| {
                let label = at.to_string_lossy().into_owned();
                let mut key = sanitize_id(&label.trim_start_matches('/').replace('/', "-"));
                if key.is_empty() {
                    key = "root".into();
                }
                Mounted { volume: Volume::new(key, label), at, device }
            }));
        }
    }

    fn poll_at(&mut self, now: Instant) -> Vec<SensorReading> {
        let stats = std::fs::read_to_string(&self.paths.diskstats).unwrap_or_default();
        let sectors = sectors(&stats);
        if self.scanned.is_none_or(|t| now.saturating_duration_since(t) >= SCAN_EVERY) {
            self.scan();
            self.scanned = Some(now);
            // Only then is a space due (each minute, too).
            for m in &mut self.mounted {
                let (space, at) = (self.space, &m.at);
                m.volume.poll(sectors.get(m.device.as_str()).map(|s| s.1), now, || space(at));
            }
        }
        let mut out = Vec::with_capacity((self.disks.len() + self.mounted.len()) * 2);
        disks::poll(&mut self.disks, &sectors, now, &mut out);
        for m in &self.mounted {
            m.volume.readings(&mut out);
        }
        out
    }
}

impl BlockingSource for Drives {
    fn name(&self) -> &str {
        "Drives"
    }

    fn poll(&mut self) -> anyhow::Result<Vec<SensorReading>> {
        Ok(self.poll_at(Instant::now()))
    }
}

/// The partitions in `/proc/self/mounts` that hold the user's files, each once, by
/// its shortest mount point: what is on a disk of this PC (`/dev/…`), so no network
/// share is asked, which could hang. Not the boot partitions and disk images.
fn partitions(mounts: &str) -> Vec<(PathBuf, PathBuf)> {
    let mut found: Vec<(PathBuf, PathBuf)> = Vec::new();
    for line in mounts.lines() {
        let mut fields = line.split(' ');
        let (Some(source), Some(at)) = (fields.next(), fields.next()) else {
            continue;
        };
        let at = unescape(at);
        let boot = ["/boot", "/efi", "/snap"].iter().any(|b| at.strip_prefix(b).is_some_and(|r| r.is_empty() || r.starts_with('/')));
        if !source.starts_with("/dev/") || source.starts_with("/dev/loop") || boot {
            continue;
        }
        let (source, at) = (PathBuf::from(unescape(source)), PathBuf::from(at));
        match found.iter_mut().find(|(s, _)| *s == source) {
            Some((_, first)) if at.as_os_str().len() < first.as_os_str().len() => *first = at,
            Some(_) => {}
            None => found.push((source, at)),
        }
    }
    found
}

/// The kernel writes a space in a path as `\040`.
fn unescape(field: &str) -> String {
    let mut out = field.to_string();
    for (code, c) in [("\\040", " "), ("\\011", "\t"), ("\\012", "\n"), ("\\134", "\\")] {
        if out.contains(code) {
            out = out.replace(code, c);
        }
    }
    out
}

/// The space of the file system mounted at `at`.
fn space(at: &Path) -> Option<Space> {
    let path = CString::new(at.as_os_str().as_bytes()).ok()?;
    // SAFETY: statvfs is plain numbers; all-zero is a valid value.
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: `path` is NUL-terminated and `s` is writable; both outlive the call.
    if unsafe { libc::statvfs(path.as_ptr(), &mut s) } != 0 {
        return None;
    }
    let block = s.f_frsize;
    // As `df` counts: root's reserve is neither used nor free.
    Some(Space { used: s.f_blocks.saturating_sub(s.f_bfree).saturating_mul(block), free: s.f_bavail.saturating_mul(block) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempTree;
    use std::sync::atomic::{AtomicU32, Ordering};

    const MOUNTS: &str = "sysfs /sys sysfs rw 0 0
/dev/mapper/vg-root / ext4 rw,relatime 0 0
/dev/nvme0n1p1 /boot/efi vfat rw 0 0
/dev/loop3 /snap/core/1 squashfs ro 0 0
/dev/sdb1 /var/lib/docker ext4 rw 0 0
/dev/sdb1 /mnt/data ext4 rw 0 0
nas:/share /mnt/nas nfs4 rw 0 0
/dev/sdc1 /media/me/My\\040Disk ntfs3 rw 0 0
/dev/sdd1 /bootleg ext4 rw 0 0
";

    #[test]
    fn finds_the_partitions_with_files() {
        let seen: Vec<(String, String)> = partitions(MOUNTS).into_iter().map(|(s, a)| (s.display().to_string(), a.display().to_string())).collect();
        let want = [("/dev/mapper/vg-root", "/"), ("/dev/sdb1", "/mnt/data"), ("/dev/sdc1", "/media/me/My Disk"), ("/dev/sdd1", "/bootleg")];
        assert_eq!(seen, want.map(|(a, b)| (a.to_string(), b.to_string())));
    }

    #[test]
    fn reads_each_partitions_space() {
        static READS: AtomicU32 = AtomicU32::new(0);
        fn fake(at: &Path) -> Option<Space> {
            READS.fetch_add(1, Ordering::SeqCst);
            let used = if at == Path::new("/") { 90 } else { 10 };
            Some(Space { used: used << 30, free: (100 - used) << 30 })
        }
        let t = TempTree::new("volumes");
        t.file("mounts", MOUNTS);
        let stats = |sdb1: u64| {
            t.file("diskstats", &format!("   8      17 sdb1 9 0 72 1 5 0 {sdb1} 3 0 1 1\n   8      33 sdc1 9 0 72 1 5 0 40 3 0 1 1\n 8 49 sdd1 9 0 72 1 5 0 40 3 0 1 1\n"));
        };
        stats(100);
        let mut d = Drives::with(Paths { mounts: t.path("mounts"), diskstats: t.path("diskstats"), block: t.path("block") }, fake);
        let t0 = Instant::now();
        let s = Duration::from_secs;
        let r = d.poll_at(t0);
        let seen: Vec<(&str, f64)> = r.iter().filter(|r| r.unit == "%").map(|r| (r.id.as_str(), r.value)).collect();
        assert_eq!(seen, [("volume/root/used", 90.0), ("volume/mnt-data/used", 10.0), ("volume/media-me-My_Disk/used", 10.0), ("volume/bootleg/used", 10.0)]);
        assert_eq!(READS.load(Ordering::SeqCst), 4);
        for i in 1..60 {
            assert_eq!(d.poll_at(t0 + s(i)).len(), 8);
        }
        assert_eq!(READS.load(Ordering::SeqCst), 4, "once a minute");
        // A minute later: the one that was written to, and the one nothing is known of
        // (its device has no line here).
        stats(108);
        d.poll_at(t0 + s(60));
        assert_eq!(READS.load(Ordering::SeqCst), 6);
        // Unmounted: gone at the next look.
        t.file("mounts", "/dev/sdb1 /mnt/data ext4 rw 0 0\n");
        assert_eq!(d.poll_at(t0 + s(120)).len(), 2);
    }

    /// This machine's own root partition, read-only.
    #[test]
    fn reads_a_real_file_system() {
        let s = space(Path::new("/")).expect("statvfs");
        assert!(s.used > 0 && s.used + s.free > 0);
        assert_eq!(space(Path::new("/does/not/exist")), None);
    }
}
