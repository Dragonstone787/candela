//! HWiNFO's shared memory (`Global\HWiNFO_SENS_SM2`), Windows only.
//!
//! The layout below follows the publicly documented structure that HWiNFO's
//! shared-memory readers use (little-endian, packed):
//!
//! | header field           | offset | type   |
//! |------------------------|--------|--------|
//! | signature              | 0      | 4 bytes: `HWiS` while active, `DAED` when stopped |
//! | version, revision      | 4, 8   | u32 (version 2 added UTF-8 strings, HWiNFO 7.33) |
//! | poll time              | 12     | i64, Unix seconds |
//! | sensor section         | 20     | u32 offset, u32 element size, u32 count |
//! | reading section        | 32     | u32 offset, u32 element size, u32 count |
//! | polling period         | 44     | u32 ms (newer versions) |
//!
//! A sensor element is `id: u32, instance: u32, name_original: [u8; 128],
//! name_user: [u8; 128]` (264 bytes), followed in version 2 by
//! `name_user_utf8: [u8; 128]` (392 bytes).
//!
//! A reading element is `type: u32, sensor_index: u32, id: u32,
//! label_original: [u8; 128], label_user: [u8; 128], unit: [u8; 16], value,
//! min, max, avg: f64` (316 bytes), followed in version 2 by
//! `label_user_utf8: [u8; 128], unit_utf8: [u8; 16]` (460 bytes).
//!
//! Element sizes are taken from the header, so newer versions that append
//! fields keep working. The legacy strings are in the ANSI code page of the
//! machine (decoded as Windows-1252); the UTF-8 fields are preferred when present.
//!
//! Parsing is a pure function over a byte slice and is tested on every
//! platform; only reading the section is Windows-specific.

// Only the Windows source uses the parser outside of tests.
#![cfg_attr(not(windows), allow(dead_code))]

use crate::util::reading;
use candela_core::{SensorKind, SensorReading};
use std::time::{Duration, Instant};

/// Name of HWiNFO's shared memory section.
pub(crate) const SHARED_MEMORY_NAME: &str = "Global\\HWiNFO_SENS_SM2";
/// Mutex HWiNFO holds while it updates the section.
pub(crate) const MUTEX_NAME: &str = "Global\\HWiNFO_SM2_MUTEX";

const HEADER_LEN: usize = 44;
const STRING_LEN: usize = 128;
const UNIT_LEN: usize = 16;
const SENSOR_LEGACY_LEN: usize = 8 + 2 * STRING_LEN;
const SENSOR_UTF8_LEN: usize = SENSOR_LEGACY_LEN + STRING_LEN;
const READING_LEGACY_LEN: usize = 12 + 2 * STRING_LEN + UNIT_LEN + 4 * 8;
const READING_UTF8_LEN: usize = READING_LEGACY_LEN + STRING_LEN + UNIT_LEN;
/// Offsets inside a reading element.
const R_LABEL_ORIG: usize = 12;
const R_LABEL_USER: usize = R_LABEL_ORIG + STRING_LEN;
const R_UNIT: usize = R_LABEL_USER + STRING_LEN;
const R_VALUE: usize = R_UNIT + UNIT_LEN;
const R_LABEL_UTF8: usize = READING_LEGACY_LEN;
const R_UNIT_UTF8: usize = R_LABEL_UTF8 + STRING_LEN;
/// More elements than this means the header is garbage.
const MAX_ELEMENTS: u32 = 1_000_000;
/// Labels are decoded again this often, to pick up renames.
const REDECODE_EVERY: Duration = Duration::from_secs(30);
/// The readings are dropped once HWiNFO's poll time hasn't moved for this long,
/// or five polling periods if that is longer: HWiNFO hung, or it crashed while
/// another program (Rainmeter, say) keeps the shared memory open.
const STALE_AFTER: Duration = Duration::from_secs(10);
/// The polling period when the header doesn't give one (HWiNFO's default).
const DEFAULT_PERIOD: Duration = Duration::from_secs(2);
/// Poll times before this (2017) aren't Unix times of a running HWiNFO.
const PLAUSIBLE_POLL_TIME: i64 = 1_500_000_000;

/// Why a shared memory image could not be used.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum HwinfoError {
    /// Shorter than the header, or sections outside the image.
    Truncated,
    /// HWiNFO stopped sharing (signature `DAED`, e.g. after the 12-hour limit
    /// of the free version).
    Inactive([u8; 4]),
    /// Element sizes smaller than the oldest layout.
    BadLayout,
    /// The poll time hasn't moved for this long: the values are old.
    Stale(Duration),
}

impl std::fmt::Display for HwinfoError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            HwinfoError::Truncated => write!(f, "HWiNFO shared memory is truncated"),
            HwinfoError::Inactive(sig) => write!(
                f,
                "HWiNFO shared memory is inactive (signature {:?}); the free version stops sharing after 12 hours, restart HWiNFO",
                String::from_utf8_lossy(sig)
            ),
            HwinfoError::BadLayout => write!(f, "HWiNFO shared memory has an unknown layout"),
            HwinfoError::Stale(d) => write!(
                f,
                "HWiNFO hasn't updated its readings for {} s (is it hung?); they are left out until it does",
                d.as_secs()
            ),
        }
    }
}

impl std::error::Error for HwinfoError {}

fn u32_at(b: &[u8], off: usize) -> u32 {
    b.get(off..off + 4)
        .and_then(|s| s.try_into().ok())
        .map_or(0, u32::from_le_bytes)
}

fn f64_at(b: &[u8], off: usize) -> f64 {
    b.get(off..off + 8)
        .and_then(|s| s.try_into().ok())
        .map_or(f64::NAN, f64::from_le_bytes)
}

/// The parsed header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Header {
    pub signature: [u8; 4],
    pub version: u32,
    pub revision: u32,
    pub sensor_offset: usize,
    pub sensor_size: usize,
    pub sensor_count: usize,
    pub reading_offset: usize,
    pub reading_size: usize,
    pub reading_count: usize,
    /// When HWiNFO last updated the readings, in Unix seconds.
    pub poll_time: i64,
    /// HWiNFO's polling period, when the header has it (newer versions).
    pub period: Option<Duration>,
}

impl Header {
    /// Reads the header; does not check the sections against the image size.
    pub(crate) fn parse(b: &[u8]) -> Result<Self, HwinfoError> {
        if b.len() < HEADER_LEN {
            return Err(HwinfoError::Truncated);
        }
        let count = |off| {
            let n = u32_at(b, off);
            if n > MAX_ELEMENTS {
                Err(HwinfoError::BadLayout)
            } else {
                Ok(n as usize)
            }
        };
        let sensor_offset = u32_at(b, 20) as usize;
        let reading_offset = u32_at(b, 32) as usize;
        // The polling period follows the oldest header, where the sections leave
        // room for it.
        let period = (sensor_offset.min(reading_offset) >= HEADER_LEN + 4)
            .then(|| u32_at(b, HEADER_LEN))
            .filter(|ms| (1..=600_000).contains(ms))
            .map(|ms| Duration::from_millis(u64::from(ms)));
        Ok(Self {
            signature: [b[0], b[1], b[2], b[3]],
            version: u32_at(b, 4),
            revision: u32_at(b, 8),
            sensor_offset,
            sensor_size: u32_at(b, 24) as usize,
            sensor_count: count(28)?,
            reading_offset,
            reading_size: u32_at(b, 36) as usize,
            reading_count: count(40)?,
            poll_time: b.get(12..20).and_then(|s| s.try_into().ok()).map_or(0, i64::from_le_bytes),
            period,
        })
    }

    /// How long the poll time may stand still before the values count as old.
    fn stale_after(&self) -> Duration {
        STALE_AFTER.max(5 * self.period.unwrap_or(DEFAULT_PERIOD))
    }

    /// Bytes needed to hold both sections (saturating, so garbage headers
    /// simply fail the size check).
    pub(crate) fn required_len(&self) -> usize {
        let end = |offset: usize, size: usize, count: usize| {
            (offset as u64).saturating_add((size as u64).saturating_mul(count as u64))
        };
        let sensors = end(self.sensor_offset, self.sensor_size, self.sensor_count);
        let readings = end(self.reading_offset, self.reading_size, self.reading_count);
        usize::try_from(sensors.max(readings))
            .unwrap_or(usize::MAX)
            .max(HEADER_LEN)
    }

    fn check(&self, len: usize) -> Result<(), HwinfoError> {
        if &self.signature != b"HWiS" {
            return Err(HwinfoError::Inactive(self.signature));
        }
        if (self.sensor_count > 0 && self.sensor_size < SENSOR_LEGACY_LEN)
            || (self.reading_count > 0 && self.reading_size < READING_LEGACY_LEN)
        {
            return Err(HwinfoError::BadLayout);
        }
        if self.required_len() > len {
            return Err(HwinfoError::Truncated);
        }
        Ok(())
    }
}

/// Bytes the whole image needs, from its first [`HEADER_LEN`] bytes.
pub(crate) fn required_len(header: &[u8]) -> Option<usize> {
    Header::parse(header).ok().map(|h| h.required_len())
}

/// Decodes a NUL-terminated legacy (Windows-1252) string.
fn decode_ansi(field: &[u8]) -> String {
    const HIGH: [char; 32] = [
        '\u{20AC}', '\u{81}', '\u{201A}', '\u{192}', '\u{201E}', '\u{2026}', '\u{2020}',
        '\u{2021}', '\u{2C6}', '\u{2030}', '\u{160}', '\u{2039}', '\u{152}', '\u{8D}', '\u{17D}',
        '\u{8F}', '\u{90}', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}', '\u{2022}', '\u{2013}',
        '\u{2014}', '\u{2DC}', '\u{2122}', '\u{161}', '\u{203A}', '\u{153}', '\u{9D}', '\u{17E}',
        '\u{178}',
    ];
    let end = field.iter().position(|&b| b == 0).unwrap_or(field.len());
    field[..end]
        .iter()
        .map(|&b| match b {
            0x80..=0x9F => HIGH[usize::from(b - 0x80)],
            _ => char::from(b),
        })
        .collect::<String>()
        .trim()
        .to_string()
}

/// Decodes a NUL-terminated UTF-8 string (invalid bytes replaced).
fn decode_utf8(field: &[u8]) -> String {
    let end = field.iter().position(|&b| b == 0).unwrap_or(field.len());
    String::from_utf8_lossy(&field[..end]).trim().to_string()
}

/// The user-visible text: the UTF-8 field when the layout has it and it is
/// set, else the legacy one.
fn pick(elem: &[u8], has_utf8: bool, utf8_off: usize, ansi_off: usize, len: usize) -> String {
    if has_utf8 && elem.len() >= utf8_off + len {
        let s = decode_utf8(&elem[utf8_off..utf8_off + len]);
        if !s.is_empty() {
            return s;
        }
    }
    decode_ansi(&elem[ansi_off..ansi_off + len])
}

/// A network adapter's speeds (`Network: …` as HWiNFO names the sensor, by its own
/// name or the one shown) in Mbit/s, as Candela's own adapters'; other units and
/// factors as they are.
fn network_speed(sensor: [&str; 2], kind: SensorKind, unit: String, factor: f64) -> (String, f64) {
    if kind == SensorKind::Throughput && unit == "MB/s" && sensor.iter().any(|s| s.starts_with("Network:")) {
        ("Mbit/s".into(), factor * crate::util::MBIT_PER_MB)
    } else {
        (unit, factor)
    }
}

/// Kind, unit and linear conversion (`value * factor + offset`) for a reading.
fn convert(reading_type: u32, unit: &str) -> (SensorKind, String, f64, f64) {
    use SensorKind as K;
    let same = |kind| (kind, unit.to_string(), 1.0, 0.0);
    match (reading_type, unit) {
        (1, "°F") => (K::Temperature, "°C".into(), 1.0 / 1.8, -32.0 / 1.8),
        (1, _) => same(K::Temperature),
        (2, "mV") => (K::Voltage, "V".into(), 1e-3, 0.0),
        (2, _) => same(K::Voltage),
        (3, _) => same(K::Fan),
        (4, "mA") => (K::Current, "A".into(), 1e-3, 0.0),
        (4, _) => same(K::Current),
        (5, "mW") => (K::Power, "W".into(), 1e-3, 0.0),
        (5, "kW") => (K::Power, "W".into(), 1e3, 0.0),
        (5, _) => same(K::Power),
        (6, "GHz") => (K::Clock, "MHz".into(), 1e3, 0.0),
        (6, _) => same(K::Clock),
        (7, _) => same(K::Load),
        (_, "KB") => (K::Data, "GB".into(), 1.0 / (1024.0 * 1024.0), 0.0),
        (_, "MB") => (K::Data, "GB".into(), 1.0 / 1024.0, 0.0),
        (_, "GB") => same(K::Data),
        (_, "TB") => (K::Data, "GB".into(), 1024.0, 0.0),
        (_, "KB/s") => (K::Throughput, "MB/s".into(), 1.0 / 1024.0, 0.0),
        (_, "MB/s") => same(K::Throughput),
        (_, "GB/s") => (K::Throughput, "MB/s".into(), 1024.0, 0.0),
        (_, "mWh") => (K::Energy, "Wh".into(), 1e-3, 0.0),
        (_, "Wh") => same(K::Energy),
        (_, "kWh") => (K::Energy, "Wh".into(), 1e3, 0.0),
        _ => same(K::Other),
    }
}

/// What does not change between updates of one reading element.
struct Cached {
    key: [u32; 5],
    id: String,
    hardware: String,
    label: String,
    unit: String,
    kind: SensorKind,
    factor: f64,
    offset: f64,
}

/// Turns shared memory images into readings. Decoded labels are cached per
/// element and only decoded again when the element changes or every 30 s.
pub(crate) struct Mapper {
    cache: Vec<Option<Cached>>,
    decoded_at: Instant,
    /// The last poll time seen, and when it was first seen.
    poll: Option<(i64, Instant)>,
    /// The poll time moved while this mapper watched (HWiNFO keeps it).
    poll_moves: bool,
}

/// The hardware and label a reading goes by: as HWiNFO shows them (`shown`), where the
/// user may have renamed them, unless Candela then no longer knew the reading for what
/// it is (`friendly`: the friendly signals it gives, "CPU Package Power" for
/// `cpu.power`): as HWiNFO names it itself (`own`) then. An empty name is the other's.
fn names<F: PartialEq + Default>(
    own: (String, String),
    shown: (String, String),
    friendly: impl Fn(&str, &str) -> F,
) -> (String, String) {
    let trimmed = |hardware: String| hardware.trim_end_matches(':').trim().to_string();
    let or = |a: String, b: &str| if a.is_empty() { b.to_string() } else { a };
    let shown = (trimmed(or(shown.0, &own.0)), or(shown.1, &own.1));
    let own = (trimmed(or(own.0, &shown.0)), or(own.1, &shown.1));
    if own == shown {
        return shown;
    }
    let known = friendly(&own.0, &own.1);
    if known != F::default() && known != friendly(&shown.0, &shown.1) { own } else { shown }
}

impl Mapper {
    pub(crate) fn new() -> Self {
        Self {
            cache: Vec::new(),
            decoded_at: Instant::now(),
            poll: None,
            poll_moves: false,
        }
    }

    /// Parses one image of the shared memory.
    pub(crate) fn map(&mut self, b: &[u8]) -> Result<Vec<SensorReading>, HwinfoError> {
        let wall = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX));
        self.map_at(b, Instant::now(), wall)
    }

    /// [`Mapper::map`] at `now`, the wall clock at `wall` Unix seconds.
    fn map_at(&mut self, b: &[u8], now: Instant, wall: i64) -> Result<Vec<SensorReading>, HwinfoError> {
        let h = Header::parse(b)?;
        h.check(b.len())?;
        self.check_fresh(&h, now, wall)?;
        if self.cache.len() != h.reading_count || self.decoded_at.elapsed() >= REDECODE_EVERY {
            self.cache.clear();
            self.cache.resize_with(h.reading_count, || None);
            self.decoded_at = Instant::now();
        }
        let sensor_utf8 = h.sensor_size >= SENSOR_UTF8_LEN;
        let reading_utf8 = h.reading_size >= READING_UTF8_LEN;
        let mut out = Vec::with_capacity(h.reading_count);
        for (i, slot) in self.cache.iter_mut().enumerate() {
            let start = h.reading_offset + i * h.reading_size;
            let elem = &b[start..start + h.reading_size];
            let reading_type = u32_at(elem, 0);
            let sensor_index = u32_at(elem, 4) as usize;
            let reading_id = u32_at(elem, 8);
            if reading_type == 0 || sensor_index >= h.sensor_count {
                continue;
            }
            let s_start = h.sensor_offset + sensor_index * h.sensor_size;
            let sensor = &b[s_start..s_start + h.sensor_size];
            let sensor_id = u32_at(sensor, 0);
            let sensor_instance = u32_at(sensor, 4);
            let key = [
                reading_type,
                sensor_index as u32,
                reading_id,
                sensor_id,
                sensor_instance,
            ];
            if slot.as_ref().is_none_or(|c| c.key != key) {
                let raw_unit = pick(elem, reading_utf8, R_UNIT_UTF8, R_UNIT, UNIT_LEN);
                let (kind, unit, factor, offset) = convert(reading_type, &raw_unit);
                let id = format!("hwinfo/{sensor_id:x}-{sensor_instance}/{reading_id:x}");
                // As HWiNFO names them itself, and as it shows them (renamed by the
                // user, or in its language).
                let own = (decode_ansi(&sensor[8..8 + STRING_LEN]), decode_ansi(&elem[R_LABEL_ORIG..R_LABEL_ORIG + STRING_LEN]));
                let shown = (
                    pick(sensor, sensor_utf8, SENSOR_LEGACY_LEN, 8 + STRING_LEN, STRING_LEN),
                    pick(elem, reading_utf8, R_LABEL_UTF8, R_LABEL_USER, STRING_LEN),
                );
                let (unit, factor) = network_speed([&own.0, &shown.0], kind, unit, factor);
                let (hardware, label) = names(own, shown, |hardware, label| {
                    crate::aliases::aliases(&[reading(id.clone(), hardware, kind, label, 50.0, &unit)])
                });
                *slot = Some(Cached {
                    key,
                    id,
                    hardware,
                    label,
                    unit,
                    kind,
                    factor,
                    offset,
                });
            }
            let Some(c) = slot.as_ref() else { continue };
            let value = f64_at(elem, R_VALUE) * c.factor + c.offset;
            if value.is_finite() {
                out.push(reading(
                    c.id.clone(),
                    c.hardware.clone(),
                    c.kind,
                    c.label.clone(),
                    value,
                    &c.unit,
                ));
            }
        }
        Ok(out)
    }

    /// The values are old when the poll time has stood still too long: once it was
    /// seen moving, or when it is that far behind the clock (HWiNFO hung before
    /// Candela looked). A poll time that was never seen moving and isn't a recent
    /// Unix time may simply not be kept by this version: never old then.
    fn check_fresh(&mut self, h: &Header, now: Instant, wall: i64) -> Result<(), HwinfoError> {
        match self.poll {
            Some((t, _)) if t == h.poll_time => {}
            Some(_) => {
                self.poll = Some((h.poll_time, now));
                self.poll_moves = true;
            }
            None => self.poll = Some((h.poll_time, now)),
        }
        let still = self.poll.map_or(Duration::ZERO, |(_, at)| now.saturating_duration_since(at));
        let limit = h.stale_after();
        let behind = (h.poll_time >= PLAUSIBLE_POLL_TIME)
            .then(|| u64::try_from(wall.saturating_sub(h.poll_time)).unwrap_or(0))
            .map(Duration::from_secs);
        if still > limit {
            if self.poll_moves {
                return Err(HwinfoError::Stale(still));
            }
            if let Some(behind) = behind
                && behind > limit
            {
                return Err(HwinfoError::Stale(behind));
            }
        }
        Ok(())
    }
}

#[cfg(windows)]
pub(crate) use source::HwinfoSource;

#[cfg(windows)]
mod source {
    use super::{HwinfoError, MUTEX_NAME, Mapper, SHARED_MEMORY_NAME, required_len};
    use crate::win::{NamedMutex, read_shared_memory};
    use candela_core::{SensorReading, SensorSource};
    use std::time::{Duration, Instant};

    /// Reads HWiNFO's shared memory on every `read()`; it is a memory copy, so
    /// this runs on the daemon's sensor thread. Zero readings while HWiNFO is
    /// not running or its shared memory support is off.
    pub(crate) struct HwinfoSource {
        mapper: Mapper,
        buf: Vec<u8>,
        mutex: Option<NamedMutex>,
        mutex_tried_at: Option<Instant>,
        was_running: bool,
    }

    impl HwinfoSource {
        pub(crate) fn new() -> Self {
            Self {
                mapper: Mapper::new(),
                buf: Vec::new(),
                mutex: None,
                mutex_tried_at: None,
                was_running: false,
            }
        }
    }

    impl SensorSource for HwinfoSource {
        fn name(&self) -> &str {
            "HWiNFO"
        }

        fn read(&mut self) -> anyhow::Result<Vec<SensorReading>> {
            if self.mutex.is_none()
                && self
                    .mutex_tried_at
                    .is_none_or(|t| t.elapsed() > Duration::from_secs(30))
            {
                self.mutex_tried_at = Some(Instant::now());
                self.mutex = NamedMutex::open(MUTEX_NAME).ok();
            }
            // HWiNFO holds its mutex while it writes; copy a consistent image.
            let guard = match &self.mutex {
                Some(m) => m.lock(Duration::from_millis(50)).ok().flatten(),
                None => None,
            };
            let found = read_shared_memory(SHARED_MEMORY_NAME, &mut self.buf, required_len);
            drop(guard);
            let found =
                found.map_err(|e| anyhow::anyhow!("cannot read HWiNFO shared memory: {e}"))?;
            if !found {
                if self.was_running {
                    tracing::info!("HWiNFO shared memory is gone");
                }
                self.was_running = false;
                self.mutex = None;
                return Ok(Vec::new());
            }
            if !self.was_running {
                tracing::info!("HWiNFO shared memory found");
                self.was_running = true;
            }
            self.mapper
                .map(&self.buf)
                .map_err(|e: HwinfoError| anyhow::anyhow!("{e}"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct SensorSpec<'a> {
        id: u32,
        instance: u32,
        name: &'a [u8],
        name_utf8: &'a str,
    }

    struct ReadingSpec<'a> {
        kind: u32,
        sensor: u32,
        id: u32,
        label_orig: &'a [u8],
        label_user: &'a [u8],
        unit: &'a [u8],
        value: f64,
        label_utf8: &'a str,
        unit_utf8: &'a str,
    }

    fn put(buf: &mut [u8], off: usize, bytes: &[u8]) {
        buf[off..off + bytes.len()].copy_from_slice(bytes);
    }

    /// Builds a shared memory image; `utf8` selects the version 2 layout.
    fn image(sensors: &[SensorSpec<'_>], readings: &[ReadingSpec<'_>], utf8: bool) -> Vec<u8> {
        let (s_len, r_len) = if utf8 {
            (SENSOR_UTF8_LEN, READING_UTF8_LEN)
        } else {
            (SENSOR_LEGACY_LEN, READING_LEGACY_LEN)
        };
        let header = 48;
        let s_off = header;
        let r_off = s_off + s_len * sensors.len();
        let mut b = vec![0u8; r_off + r_len * readings.len()];
        put(&mut b, 0, b"HWiS");
        put(&mut b, 4, &(if utf8 { 2u32 } else { 1 }).to_le_bytes());
        put(&mut b, 12, &1_765_000_000i64.to_le_bytes());
        for (off, v) in [
            (20, s_off),
            (24, s_len),
            (28, sensors.len()),
            (32, r_off),
            (36, r_len),
            (40, readings.len()),
            (44, 2000),
        ] {
            put(&mut b, off, &(v as u32).to_le_bytes());
        }
        for (i, s) in sensors.iter().enumerate() {
            let o = s_off + i * s_len;
            put(&mut b, o, &s.id.to_le_bytes());
            put(&mut b, o + 4, &s.instance.to_le_bytes());
            put(&mut b, o + 8, s.name);
            put(&mut b, o + 8 + STRING_LEN, s.name);
            if utf8 {
                put(&mut b, o + SENSOR_LEGACY_LEN, s.name_utf8.as_bytes());
            }
        }
        for (i, r) in readings.iter().enumerate() {
            let o = r_off + i * r_len;
            put(&mut b, o, &r.kind.to_le_bytes());
            put(&mut b, o + 4, &r.sensor.to_le_bytes());
            put(&mut b, o + 8, &r.id.to_le_bytes());
            put(&mut b, o + R_LABEL_ORIG, r.label_orig);
            put(&mut b, o + R_LABEL_USER, r.label_user);
            put(&mut b, o + R_UNIT, r.unit);
            put(&mut b, o + R_VALUE, &r.value.to_le_bytes());
            if utf8 {
                put(&mut b, o + R_LABEL_UTF8, r.label_utf8.as_bytes());
                put(&mut b, o + R_UNIT_UTF8, r.unit_utf8.as_bytes());
            }
        }
        b
    }

    fn sample(utf8: bool) -> Vec<u8> {
        let sensors = [
            SensorSpec {
                id: 0xf000_0300,
                instance: 0,
                name: b"CPU [#0]: AMD Ryzen 9 7950X3D: Enhanced",
                name_utf8: "CPU [#0]: AMD Ryzen 9 7950X3D: Enhanced",
            },
            SensorSpec {
                id: 0xe000_0100,
                instance: 0,
                name: b"GPU [#0]: NVIDIA GeForce RTX 5090: ",
                name_utf8: "GPU [#0]: NVIDIA GeForce RTX 5090: ",
            },
        ];
        let readings = [
            ReadingSpec {
                kind: 1,
                sensor: 0,
                id: 0x0100_0000,
                label_orig: b"CPU (Tctl/Tdie)",
                label_user: b"Temp\xe9rature CPU",
                unit: b"\xb0C",
                value: 71.5,
                label_utf8: "Température CPU",
                unit_utf8: "°C",
            },
            ReadingSpec {
                kind: 5,
                sensor: 0,
                id: 0x0800_0000,
                label_orig: b"CPU Package Power",
                label_user: b"CPU Package Power",
                unit: b"W",
                value: 120.25,
                label_utf8: "CPU Package Power",
                unit_utf8: "W",
            },
            ReadingSpec {
                kind: 1,
                sensor: 1,
                id: 0x0100_0001,
                label_orig: b"GPU Hot Spot Temperature",
                label_user: b"GPU Hot Spot Temperature",
                unit: b"\xb0F",
                value: 167.0,
                label_utf8: "GPU Hot Spot Temperature",
                unit_utf8: "°F",
            },
            ReadingSpec {
                kind: 8,
                sensor: 1,
                id: 0x0900_0002,
                label_orig: b"GPU Memory Allocated",
                label_user: b"GPU Memory Allocated",
                unit: b"MB",
                value: 12288.0,
                label_utf8: "GPU Memory Allocated",
                unit_utf8: "MB",
            },
            // Points at a sensor that does not exist: skipped.
            ReadingSpec {
                kind: 2,
                sensor: 9,
                id: 1,
                label_orig: b"Bogus",
                label_user: b"Bogus",
                unit: b"V",
                value: 1.0,
                label_utf8: "Bogus",
                unit_utf8: "V",
            },
        ];
        image(&sensors, &readings, utf8)
    }

    fn check_common(r: &[SensorReading]) {
        assert_eq!(r.len(), 4);
        let t = &r[0];
        assert_eq!(t.id, "hwinfo/f0000300-0/1000000");
        assert_eq!(t.hardware, "CPU [#0]: AMD Ryzen 9 7950X3D: Enhanced");
        assert_eq!(
            (t.kind, t.unit.as_str(), t.value),
            (SensorKind::Temperature, "°C", 71.5)
        );
        // HWiNFO's own name, not the one translated or renamed.
        assert_eq!(t.label, "CPU (Tctl/Tdie)");
        let p = &r[1];
        assert_eq!(
            (p.kind, p.value, p.label.as_str()),
            (SensorKind::Power, 120.25, "CPU Package Power")
        );
        let hot = &r[2];
        assert_eq!(hot.hardware, "GPU [#0]: NVIDIA GeForce RTX 5090");
        assert!((hot.value - 75.0).abs() < 1e-9, "°F converted to °C");
        assert_eq!(hot.unit, "°C");
        let mem = &r[3];
        assert_eq!(
            (mem.kind, mem.unit.as_str(), mem.value),
            (SensorKind::Data, "GB", 12.0)
        );
    }

    #[test]
    fn parses_the_utf8_layout() {
        let r = Mapper::new().map(&sample(true)).unwrap();
        check_common(&r);
    }

    /// A reading renamed in HWiNFO (or in its language) still gives the friendly
    /// values: the processor's temperature and power here.
    #[test]
    fn renamed_readings_are_still_recognised() {
        let r = Mapper::new().map(&sample(true)).unwrap();
        let friendly = crate::aliases::aliases(&r);
        let value = |name: &str| friendly.iter().find(|(n, _)| n == name).map(|(_, v)| *v);
        assert_eq!(value("cpu.temp"), Some(71.5));
        assert_eq!(value("cpu.power"), Some(120.25));
    }

    /// Where Candela knows a reading by its name it goes by HWiNFO's own; every other
    /// keeps the name the user gave it, which may say what it is ("Coolant").
    #[test]
    fn a_name_the_user_gave_stays_where_nothing_depends_on_it() {
        let of = |own: (&str, &str), shown: (&str, &str)| {
            let two = |(a, b): (&str, &str)| (a.to_string(), b.to_string());
            let friendly = |hardware: &str, label: &str| {
                let r = reading("hwinfo/1-0/1", hardware, SensorKind::Temperature, label, 50.0, "°C");
                crate::aliases::aliases(&[r])
            };
            names(two(own), two(shown), friendly).1
        };
        let board = "ASUS ROG CROSSHAIR X870E HERO";
        assert_eq!(of((board, "T_Sensor"), (board, "Coolant")), "Coolant");
        let cpu = "CPU [#0]: AMD Ryzen 9 9950X3D: Enhanced";
        assert_eq!(of((cpu, "CPU (Tctl/Tdie)"), (cpu, "Prozessor")), "CPU (Tctl/Tdie)");
        assert_eq!(of((cpu, "CPU (Tctl/Tdie)"), ("My CPU", "")), "CPU (Tctl/Tdie)");
        assert_eq!(of(("", ""), ("", "")), "");
    }

    /// A network adapter's speeds in Mbit/s; a drive's stay in MB/s.
    #[test]
    fn network_speeds_are_in_mbit_per_second() {
        let (k, unit, factor, _) = convert(0, "KB/s");
        let (unit, factor) = network_speed(["Network: Intel(R) Ethernet Controller I226-V", ""], k, unit, factor);
        assert_eq!(unit, "Mbit/s");
        assert!((factor * 1024.0 - 8.388608).abs() < 1e-9, "1 MB/s is 8.39 Mbit/s");
        assert_eq!(network_speed(["Drive: Samsung SSD 990 PRO 2TB", ""], k, "MB/s".into(), 1.0), ("MB/s".into(), 1.0));
        assert_eq!(network_speed(["", "Network: Wi-Fi"], SensorKind::Other, "%".into(), 1.0).0, "%");
    }

    #[test]
    fn parses_the_legacy_layout() {
        let r = Mapper::new().map(&sample(false)).unwrap();
        check_common(&r);
    }

    #[test]
    fn reuses_decoded_labels_and_notices_changes() {
        let mut m = Mapper::new();
        let mut img = sample(true);
        assert_eq!(m.map(&img).unwrap()[1].value, 120.25);
        // Only the value changes: the cached label is reused.
        let h = Header::parse(&img).unwrap();
        let v_off = h.reading_offset + h.reading_size + R_VALUE;
        img[v_off..v_off + 8].copy_from_slice(&99.5f64.to_le_bytes());
        assert_eq!(m.map(&img).unwrap()[1].value, 99.5);
        // The element now belongs to another reading id: decoded again.
        let id_off = h.reading_offset + h.reading_size + 8;
        img[id_off..id_off + 4].copy_from_slice(&0x0800_0001u32.to_le_bytes());
        assert_eq!(m.map(&img).unwrap()[1].id, "hwinfo/f0000300-0/8000001");
    }

    /// HWiNFO that hung, or crashed while another program keeps its memory open,
    /// leaves values that never change: they are dropped, not followed.
    #[test]
    fn old_readings_are_left_out() {
        let t0 = Instant::now();
        let at = |s: u64| t0 + Duration::from_secs(s);
        let wall = 1_765_000_000; // the sample's poll time
        let stale = |r: Result<Vec<SensorReading>, HwinfoError>| match r {
            Err(HwinfoError::Stale(d)) => Some(d.as_secs()),
            _ => None,
        };
        let mut m = Mapper::new();
        let mut b = sample(true);
        assert!(m.map_at(&b, at(0), wall).is_ok());
        put(&mut b, 12, &(wall + 2).to_le_bytes());
        assert!(m.map_at(&b, at(2), wall + 2).is_ok());
        // Polled every 2 s: 10 s standing still is the least before it counts.
        assert!(m.map_at(&b, at(12), wall + 12).is_ok());
        assert_eq!(stale(m.map_at(&b, at(13), wall + 13)), Some(11));
        assert!(HwinfoError::Stale(Duration::from_secs(11)).to_string().contains("11 s"));
        // It moves again: the values are back.
        put(&mut b, 12, &(wall + 14).to_le_bytes());
        assert_eq!(m.map_at(&b, at(14), wall + 14).map(|r| r.len()), Ok(4));
        // Polled every 5 s: five periods.
        put(&mut b, 44, &5000u32.to_le_bytes());
        assert!(m.map_at(&b, at(39), wall + 39).is_ok());
        assert_eq!(stale(m.map_at(&b, at(40), wall + 40)), Some(26));

        // Hung before Candela looked: far behind the clock.
        let mut late = Mapper::new();
        let b = sample(true);
        assert!(late.map_at(&b, at(0), wall + 3600).is_ok());
        assert_eq!(stale(late.map_at(&b, at(11), wall + 3611)), Some(3611));
        // A poll time that isn't kept (0) never makes the values old.
        let mut unkept = Mapper::new();
        let mut b = sample(true);
        put(&mut b, 12, &0i64.to_le_bytes());
        assert!(unkept.map_at(&b, at(0), wall).is_ok());
        assert!(unkept.map_at(&b, at(600), wall + 600).is_ok());
    }

    #[test]
    fn rejects_bad_images() {
        let mut m = Mapper::new();
        assert_eq!(m.map(&[0u8; 10]), Err(HwinfoError::Truncated));
        let mut img = sample(true);
        img[0..4].copy_from_slice(b"DAED");
        assert_eq!(m.map(&img), Err(HwinfoError::Inactive(*b"DAED")));
        let img = sample(true);
        assert_eq!(m.map(&img[..img.len() - 1]), Err(HwinfoError::Truncated));
        let mut img = sample(false);
        img[36..40].copy_from_slice(&100u32.to_le_bytes());
        assert_eq!(m.map(&img), Err(HwinfoError::BadLayout));
        let mut img = sample(false);
        img[40..44].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(m.map(&img), Err(HwinfoError::BadLayout));
        // Huge offsets and sizes do not overflow.
        let mut img = sample(false);
        img[32..40].copy_from_slice(&[0xFF; 8]);
        assert_eq!(m.map(&img), Err(HwinfoError::Truncated));
    }

    #[test]
    fn computes_the_required_length() {
        let img = sample(true);
        assert_eq!(required_len(&img[..48]), Some(img.len()));
        assert_eq!(required_len(&img[..10]), None);
    }

    #[test]
    fn decodes_ansi() {
        assert_eq!(decode_ansi(b"\x80 5\xb0C\0junk"), "€ 5°C");
        assert_eq!(decode_ansi(b"  plain  \0"), "plain");
    }
}
