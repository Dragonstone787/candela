//! The temperature chips of drives (`nvme`, `drivetemp`). Reading one is a command
//! to the drive itself, so it is read every few seconds and not each second, and a
//! hard disk only while it works (`crate::drives::pace`): otherwise it would never
//! stop spinning, or start again to say how warm it is. In between the last values
//! stay.

use super::plausible;
use crate::drives::pace::{Paced, Rest};
use crate::drives::{TEMP_EVERY, plausible_limit};
use crate::util::{asleep, read_trimmed, reading};
use candela_core::{SensorKind, SensorReading};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// The pace of one drive's chip, and what it last read.
pub(super) struct DriveChip {
    values: Paced<Vec<SensorReading>>,
    /// A hard disk's transfer counts (`block/sda/stat`) and its rest.
    spins: Option<(PathBuf, Rest)>,
    /// The PCI device's `power/runtime_status`: a sleeping drive isn't woken.
    power: Option<PathBuf>,
    /// The attribute with the temperature the drive warns at, and its reading.
    limit: PathBuf,
    limit_id: String,
    /// Read once: it doesn't change.
    limit_read: Option<Option<f64>>,
}

impl DriveChip {
    /// For the chip `name` with its files in `attr_dir`, at `device`; `None` for a
    /// chip that isn't a drive's. `up`: how long the PC has been running.
    pub(super) fn of(name: &str, attr_dir: &Path, device: Option<&Path>, id_prefix: &str, up: Duration, now: Instant) -> Option<Self> {
        if !matches!(name, "nvme" | "drivetemp") {
            return None;
        }
        // An NVMe drive has no motor; of a SATA one its block device tells.
        let block = device.filter(|_| name == "drivetemp").and_then(|d| {
            let found = std::fs::read_dir(d.join("block")).ok()?.flatten().next();
            found.map(|e| e.path())
        });
        let spins = block.filter(|b| read_trimmed(&b.join("queue/rotational")).is_some_and(|v| v != "0"));
        Some(Self {
            values: Paced::new(TEMP_EVERY),
            spins: spins.map(|b| (b.join("stat"), Rest::new(up, now))),
            // An NVMe drive's `device` is `nvme0`, below its PCI device.
            power: device.filter(|_| name == "nvme").and_then(Path::parent).and_then(Path::parent).map(|d| d.join("power/runtime_status")),
            limit: attr_dir.join("temp1_max"),
            limit_id: format!("{id_prefix}/temp1_max"),
            limit_read: None,
        })
    }

    /// Whether the chip may be read now. Otherwise [`DriveChip::held`] has its values.
    pub(super) fn due(&mut self, now: Instant) -> bool {
        if let Some((stat, rest)) = &mut self.spins {
            // The kernel's own count: the disk isn't asked. Its temperature commands
            // don't count as transfers.
            let sectors = read_trimmed(stat).and_then(|s| sectors(&s));
            if let Some(n) = sectors {
                rest.saw(n, now);
            }
            if !rest.works(now) {
                return false;
            }
        }
        self.values.due(now) && !self.power.as_deref().is_some_and(asleep)
    }

    pub(super) fn held(&self) -> &[SensorReading] {
        self.values.value().map_or(&[], Vec::as_slice)
    }

    /// Keeps what the chip read `now`, with the drive's own warning limit.
    pub(super) fn keep(&mut self, mut read: Vec<SensorReading>, hardware: &str, now: Instant) {
        if !read.is_empty() {
            let limit = self.limit_read.get_or_insert_with(|| {
                let c = read_trimmed(&self.limit)?.parse::<f64>().ok()? * 1e-3;
                (plausible(SensorKind::Temperature, c) && plausible_limit(c)).then_some(c)
            });
            if let Some(c) = limit {
                read.push(reading(self.limit_id.as_str(), hardware, SensorKind::Temperature, "Temperature limit", *c, "°C"));
            }
        }
        self.values.keep((!read.is_empty()).then_some(read), now);
    }
}

/// Sectors read and written so far, from a block device's `stat`.
fn sectors(stat: &str) -> Option<u64> {
    let mut f = stat.split_ascii_whitespace();
    // Reads, reads merged, sectors read, ms reading, writes, writes merged, sectors written.
    let read: u64 = f.nth(2)?.parse().ok()?;
    let written: u64 = f.nth(3)?.parse().ok()?;
    Some(read.wrapping_add(written))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_the_sectors() {
        assert_eq!(sectors(" 497368 184487 14411244 91569 34508 360946 28205362 714917 0 1 2\n"), Some(14_411_244 + 28_205_362));
        assert_eq!(sectors("1 2 3"), None);
    }
}
