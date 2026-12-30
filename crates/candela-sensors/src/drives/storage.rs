//! The bytes of Windows' storage queries (`IOCTL_STORAGE_QUERY_PROPERTY` and
//! friends), read by offset after Microsoft's structure definitions
//! (`winioctl.h`): built and tested everywhere, used on Windows, where
//! `windows.rs` checks the offsets against windows-sys' structures when it is
//! compiled.

use super::nvme::{HEALTH_LOG, HEALTH_LOG_LEN};

/// `STORAGE_PROPERTY_ID`s.
pub(crate) const DEVICE_PROPERTY: u32 = 0;
pub(crate) const SEEK_PENALTY_PROPERTY: u32 = 7;
pub(crate) const PROTOCOL_PROPERTY: u32 = 50;
pub(crate) const TEMPERATURE_PROPERTY: u32 = 52;

/// `STORAGE_BUS_TYPE`s.
const BUS_USB: u32 = 7;
const BUS_VIRTUAL: u32 = 14;
const BUS_FILE_BACKED: u32 = 15;
const BUS_NVME: u32 = 17;

/// `STORAGE_PROTOCOL_SPECIFIC_DATA`'s length.
pub(crate) const PROTOCOL_DATA_LEN: usize = 40;
/// The query's and the answer's two words before it.
pub(crate) const HEAD_LEN: usize = 8;
/// `STORAGE_TEMPERATURE_DATA_DESCRIPTOR` before its `TemperatureInfo`, and one of those.
pub(crate) const TEMPS_AT: usize = 24;
pub(crate) const TEMP_LEN: usize = 16;
/// `VOLUME_DISK_EXTENTS` before its `Extents`, and one of those.
pub(crate) const EXTENTS_AT: usize = 8;
pub(crate) const EXTENT_LEN: usize = 24;
/// `STORAGE_TEMPERATURE_VALUE_NOT_REPORTED`, 0x8000.
const NOT_REPORTED: i16 = i16::MIN;

fn bytes<const N: usize>(b: &[u8], at: usize) -> Option<[u8; N]> {
    b.get(at..at.checked_add(N)?)?.try_into().ok()
}
fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    bytes(b, at).map(u32::from_le_bytes)
}
fn i16_at(b: &[u8], at: usize) -> Option<i16> {
    bytes(b, at).map(i16::from_le_bytes)
}

/// A `STORAGE_PROPERTY_QUERY` for a property without parameters.
pub(crate) fn query(property: u32) -> [u8; 12] {
    let mut q = [0; 12];
    q[..4].copy_from_slice(&property.to_le_bytes());
    q
}

/// The query for the NVMe health log, with room for the answer: Windows wants one
/// buffer for both.
pub(crate) fn health_query() -> Vec<u8> {
    let mut q = vec![0; HEAD_LEN + PROTOCOL_DATA_LEN + HEALTH_LOG_LEN];
    // PropertyId and QueryType (standard), then the protocol's data: NVMe, a log
    // page, which one, its sub-value; where the page goes and how long it is.
    let words = [PROTOCOL_PROPERTY, 0, 3, 2, HEALTH_LOG, 0, PROTOCOL_DATA_LEN as u32, HEALTH_LOG_LEN as u32];
    for (i, w) in words.iter().enumerate() {
        q[i * 4..i * 4 + 4].copy_from_slice(&w.to_le_bytes());
    }
    q
}

/// The log page in the answer to [`health_query`] (`STORAGE_PROTOCOL_DATA_DESCRIPTOR`).
pub(crate) fn health_page(answer: &[u8]) -> Option<&[u8]> {
    let offset = u32_at(answer, HEAD_LEN + 16)? as usize;
    let len = u32_at(answer, HEAD_LEN + 20)? as usize;
    if offset < PROTOCOL_DATA_LEN || len < HEALTH_LOG_LEN {
        return None;
    }
    let at = HEAD_LEN.checked_add(offset)?;
    answer.get(at..at.checked_add(HEALTH_LOG_LEN)?)
}

/// What a drive is (`STORAGE_DEVICE_DESCRIPTOR`).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Device {
    pub name: String,
    pub serial: Option<String>,
    pub removable: bool,
    bus: u32,
}

impl Device {
    pub(crate) fn parse(b: &[u8]) -> Option<Self> {
        // An offset of 0 is a string there is none of.
        let text = |at: usize| {
            let from = u32_at(b, at)? as usize;
            let s = b.get(from..).filter(|_| from >= 36)?;
            let s = &s[..s.iter().position(|c| *c == 0).unwrap_or(s.len())];
            let s = String::from_utf8_lossy(s).trim().to_string();
            (!s.is_empty()).then_some(s)
        };
        Some(Self {
            name: super::drive_name(text(12).as_deref(), text(16).as_deref()),
            serial: text(24),
            removable: *b.get(10)? != 0,
            bus: u32_at(b, 28)?,
        })
    }

    /// A stick or a card reader, or a file that Windows shows as a drive: its real
    /// drive counts.
    pub(crate) fn skipped(&self) -> bool {
        self.removable || matches!(self.bus, BUS_VIRTUAL | BUS_FILE_BACKED)
    }

    pub(crate) fn usb(&self) -> bool {
        self.bus == BUS_USB
    }

    pub(crate) fn nvme(&self) -> bool {
        self.bus == BUS_NVME
    }
}

/// `DEVICE_SEEK_PENALTY_DESCRIPTOR`: whether it is a hard disk.
pub(crate) fn seek_penalty(b: &[u8]) -> Option<bool> {
    b.get(8).map(|v| *v != 0)
}

/// A drive's temperature and the limit it warns at, °C.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Temperature {
    pub now: f64,
    pub warn: Option<f64>,
}

/// `STORAGE_TEMPERATURE_DATA_DESCRIPTOR`: the overall temperature is the sensor of
/// index 0, else the first that reports.
pub(crate) fn temperature(b: &[u8]) -> Option<Temperature> {
    let said = |v: i16| (v != NOT_REPORTED).then_some(f64::from(v));
    let sensors: Vec<(u16, f64)> = (0..usize::from(i16_at(b, 12)?.max(0) as u16))
        .map_while(|i| {
            let at = TEMPS_AT + i * TEMP_LEN;
            Some((i16_at(b, at)? as u16, i16_at(b, at + 2)?))
        })
        .filter_map(|(index, v)| Some((index, said(v).filter(|t| (-40.0..=150.0).contains(t))?)))
        .collect();
    let now = sensors.iter().find(|s| s.0 == 0).or(sensors.first())?.1;
    Some(Temperature { now, warn: i16_at(b, 10).and_then(said).filter(|t| super::plausible_limit(*t)) })
}

/// `DISK_PERFORMANCE`: bytes read and written since the PC started.
pub(crate) fn transferred(b: &[u8]) -> Option<(u64, u64)> {
    Some((bytes(b, 0).map(u64::from_le_bytes)?, bytes(b, 8).map(u64::from_le_bytes)?))
}

/// `STORAGE_PREDICT_FAILURE`: whether the drive says it will fail.
pub(crate) fn predicts_failure(b: &[u8]) -> Option<bool> {
    u32_at(b, 0).map(|v| v != 0)
}

/// `VOLUME_DISK_EXTENTS`: the numbers of the drives a volume is on.
pub(crate) fn volume_disks(b: &[u8]) -> Vec<u32> {
    let n = u32_at(b, 0).unwrap_or(0) as usize;
    let mut out: Vec<u32> = (0..n).map_while(|i| u32_at(b, EXTENTS_AT + i * EXTENT_LEN)).collect();
    out.sort_unstable();
    out.dedup();
    out
}

#[cfg(test)]
mod tests {
    use super::super::nvme;
    use super::*;

    /// A `STORAGE_DEVICE_DESCRIPTOR` with its strings behind it, as disk drivers
    /// fill it: fixed fields to byte 36, then the texts by offset.
    fn descriptor(vendor: &str, product: &str, serial: &str, bus: u32, removable: bool) -> Vec<u8> {
        let mut b = vec![0u8; 36];
        b[..4].copy_from_slice(&40u32.to_le_bytes());
        b[10] = removable.into();
        b[28..32].copy_from_slice(&bus.to_le_bytes());
        for (at, text) in [(12, vendor), (16, product), (24, serial)] {
            if !text.is_empty() {
                let from = b.len() as u32;
                b[at..at + 4].copy_from_slice(&from.to_le_bytes());
                b.extend(text.bytes().chain([0]));
            }
        }
        let len = b.len() as u32;
        b[4..8].copy_from_slice(&len.to_le_bytes());
        b
    }

    #[test]
    fn reads_what_a_drive_is() {
        let d = Device::parse(&descriptor("NVMe    ", "Samsung SSD 990 PRO 2TB ", "0025_3854_31B0_0F5D.", 17, false)).unwrap();
        assert_eq!((d.name.as_str(), d.serial.as_deref()), ("Samsung SSD 990 PRO 2TB", Some("0025_3854_31B0_0F5D.")));
        assert!(d.nvme() && !d.usb() && !d.skipped());
        let d = Device::parse(&descriptor("", "ST4000DM004-2CV104", "    ZFN0AAAA", 11, false)).unwrap();
        assert_eq!((d.name.as_str(), d.serial.as_deref()), ("ST4000DM004-2CV104", Some("ZFN0AAAA")));
        let d = Device::parse(&descriptor("SanDisk ", "Extreme SSD", "", 7, false)).unwrap();
        assert_eq!((d.name.as_str(), d.serial.as_deref(), d.usb(), d.skipped()), ("SanDisk Extreme SSD", None, true, false));
        // A stick, and a mounted image of a disk.
        assert!(Device::parse(&descriptor("Generic", "Flash Disk", "1", 7, true)).unwrap().skipped());
        assert!(Device::parse(&descriptor("Msft", "Virtual Disk", "", 15, false)).unwrap().skipped());
        // No name at all, an offset outside the answer, a short answer.
        assert_eq!(Device::parse(&descriptor("", "", "", 11, false)).unwrap().name, "Drive");
        let mut bad = descriptor("", "X", "", 11, false);
        bad[16..20].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(Device::parse(&bad).unwrap().name, "Drive");
        assert_eq!(Device::parse(&[0; 20]), None);
    }

    /// Header (critical and warning limit, count), then 16 bytes per sensor.
    fn temps(critical: i16, warning: i16, sensors: &[(u16, i16)]) -> Vec<u8> {
        let mut b = vec![0u8; TEMPS_AT];
        b[8..10].copy_from_slice(&critical.to_le_bytes());
        b[10..12].copy_from_slice(&warning.to_le_bytes());
        b[12..14].copy_from_slice(&(sensors.len() as u16).to_le_bytes());
        for (index, t) in sensors {
            let mut s = [0u8; TEMP_LEN];
            s[..2].copy_from_slice(&index.to_le_bytes());
            s[2..4].copy_from_slice(&t.to_le_bytes());
            b.extend(s);
        }
        b
    }

    #[test]
    fn reads_the_temperature() {
        let t = |b: &[u8]| temperature(b).map(|t| (t.now, t.warn));
        assert_eq!(t(&temps(85, 82, &[(0, 41), (1, 41), (2, 52)])), Some((41.0, Some(82.0))));
        assert_eq!(t(&temps(NOT_REPORTED, NOT_REPORTED, &[(0, 33)])), Some((33.0, None)), "no limit told");
        assert_eq!(t(&temps(0, 0, &[(0, 33)])), Some((33.0, None)), "nor one of 0 °C");
        assert_eq!(t(&temps(85, 82, &[(1, NOT_REPORTED), (2, 50)])), Some((50.0, Some(82.0))));
        assert_eq!(t(&temps(85, 82, &[(0, NOT_REPORTED)])), None);
        assert_eq!(t(&temps(85, 82, &[])), None);
        // It counts more sensors than the answer holds.
        let mut cut = temps(85, 82, &[(0, 41), (1, 44)]);
        cut.truncate(TEMPS_AT + TEMP_LEN + 3);
        assert_eq!(t(&cut), Some((41.0, Some(82.0))));
        assert_eq!(t(&[0; 9]), None);
    }

    #[test]
    fn asks_for_the_health_log_and_finds_it() {
        let q = health_query();
        assert_eq!(q.len(), 8 + 40 + 512);
        let word = |b: &[u8], i: usize| u32_at(b, i * 4).unwrap();
        let words: Vec<u32> = (0..12).map(|i| word(&q, i)).collect();
        // Property 50, standard query; NVMe, log page 2, no sub-value; the page 40
        // bytes behind the start of the protocol's data, 512 long.
        assert_eq!(words, [50, 0, 3, 2, 2, 0, 40, 512, 0, 0, 0, 0]);
        // The answer: version and size, the same data, then the page.
        let mut answer = q.clone();
        answer[..4].copy_from_slice(&48u32.to_le_bytes());
        answer[4..8].copy_from_slice(&48u32.to_le_bytes());
        answer[48..].copy_from_slice(&nvme::tests::page(0, 314, 100, 10, 3));
        let h = nvme::parse(health_page(&answer).unwrap()).unwrap();
        assert_eq!((h.temp, h.life_used), (Some(41.0), Some(3.0)));
        assert_eq!(health_page(&answer[..500]), None, "cut off");
        answer[24..28].copy_from_slice(&4u32.to_le_bytes());
        assert_eq!(health_page(&answer), None, "an offset inside the header");
    }

    #[test]
    fn reads_the_small_answers() {
        assert_eq!(seek_penalty(&[12, 0, 0, 0, 12, 0, 0, 0, 1, 0, 0, 0]), Some(true));
        assert_eq!(seek_penalty(&[12, 0, 0, 0, 12, 0, 0, 0, 0, 0, 0, 0]), Some(false));
        assert_eq!(seek_penalty(&[0; 4]), None);
        let mut p = vec![0u8; 88];
        p[..8].copy_from_slice(&5_000_000_000u64.to_le_bytes());
        p[8..16].copy_from_slice(&7u64.to_le_bytes());
        assert_eq!(transferred(&p), Some((5_000_000_000, 7)));
        assert_eq!(predicts_failure(&[1, 0, 0, 0, 9]), Some(true));
        assert_eq!(predicts_failure(&[0; 516]), Some(false));
        // A striped volume on drives 2 and 0, one of them twice.
        let mut v = vec![0u8; EXTENTS_AT + 3 * EXTENT_LEN];
        v[0] = 3;
        for (i, d) in [2u8, 0, 2].into_iter().enumerate() {
            v[EXTENTS_AT + i * EXTENT_LEN] = d;
        }
        assert_eq!(volume_disks(&v), [0, 2]);
        assert_eq!(volume_disks(&[]), [0u32; 0]);
    }
}
