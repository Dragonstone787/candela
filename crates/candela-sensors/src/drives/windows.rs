//! Windows: each drive through its device (`\\.\PhysicalDrive0`), opened without
//! read or write access, which is enough to ask about it: the control codes used
//! here carry `FILE_ANY_ACCESS` (checked below), so no administrator rights should
//! be needed. Where Windows refuses all the same, the drive is opened for reading
//! once, which takes them; without, its values are missing and nothing else happens.
//!
//! USB drives are opened for each question only, so that "Safely remove" isn't held
//! up, and aren't asked for a temperature or their health: their adapters answer
//! such commands in ways of their own.

use super::nvme::{self, Health, WILL_FAIL};
use super::storage::{self, Temperature};
use super::{Ask, Drive, Space, Volume};
use crate::poller::BlockingSource;
use crate::win::{Device, disk_space, drive_letters, uptime};
use candela_core::SensorReading;
use std::collections::HashMap;
use std::io;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::ERROR_ACCESS_DENIED;
use windows_sys::Win32::Storage::FileSystem::IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS;
use windows_sys::Win32::System::Ioctl::{IOCTL_DISK_PERFORMANCE, IOCTL_STORAGE_PREDICT_FAILURE, IOCTL_STORAGE_QUERY_PROPERTY};

/// How often drives and volumes are looked for.
const SCAN_EVERY: Duration = Duration::from_secs(60);
/// `\\.\PhysicalDrive0` to this many.
const MOST_DRIVES: u32 = 32;

/// The offsets `storage.rs` reads by, against Microsoft's structures.
const _: () = {
    use std::mem::{offset_of, size_of};
    use windows_sys::Win32::System::Ioctl as W;
    assert!(offset_of!(W::STORAGE_DEVICE_DESCRIPTOR, RemovableMedia) == 10);
    assert!(offset_of!(W::STORAGE_DEVICE_DESCRIPTOR, VendorIdOffset) == 12);
    assert!(offset_of!(W::STORAGE_DEVICE_DESCRIPTOR, ProductIdOffset) == 16);
    assert!(offset_of!(W::STORAGE_DEVICE_DESCRIPTOR, SerialNumberOffset) == 24);
    assert!(offset_of!(W::STORAGE_DEVICE_DESCRIPTOR, BusType) == 28);
    assert!(offset_of!(W::STORAGE_DEVICE_DESCRIPTOR, RawDeviceProperties) == 36);
    assert!(offset_of!(W::DEVICE_SEEK_PENALTY_DESCRIPTOR, IncursSeekPenalty) == 8);
    assert!(offset_of!(W::STORAGE_TEMPERATURE_DATA_DESCRIPTOR, WarningTemperature) == 10);
    assert!(offset_of!(W::STORAGE_TEMPERATURE_DATA_DESCRIPTOR, InfoCount) == 12);
    assert!(offset_of!(W::STORAGE_TEMPERATURE_DATA_DESCRIPTOR, TemperatureInfo) == storage::TEMPS_AT);
    assert!(size_of::<W::STORAGE_TEMPERATURE_INFO>() == storage::TEMP_LEN);
    assert!(offset_of!(W::STORAGE_TEMPERATURE_INFO, Temperature) == 2);
    assert!(offset_of!(W::STORAGE_PROPERTY_QUERY, AdditionalParameters) == storage::HEAD_LEN);
    assert!(offset_of!(W::STORAGE_PROTOCOL_DATA_DESCRIPTOR, ProtocolSpecificData) == storage::HEAD_LEN);
    assert!(size_of::<W::STORAGE_PROTOCOL_SPECIFIC_DATA>() == storage::PROTOCOL_DATA_LEN);
    assert!(offset_of!(W::STORAGE_PROTOCOL_SPECIFIC_DATA, ProtocolDataRequestValue) == 8);
    assert!(offset_of!(W::STORAGE_PROTOCOL_SPECIFIC_DATA, ProtocolDataOffset) == 16);
    assert!(offset_of!(W::STORAGE_PROTOCOL_SPECIFIC_DATA, ProtocolDataLength) == 20);
    assert!(offset_of!(W::DISK_PERFORMANCE, BytesWritten) == 8);
    assert!(offset_of!(W::VOLUME_DISK_EXTENTS, Extents) == storage::EXTENTS_AT);
    assert!(size_of::<W::DISK_EXTENT>() == storage::EXTENT_LEN);
    assert!(W::StorageDeviceProperty as u32 == storage::DEVICE_PROPERTY);
    assert!(W::StorageDeviceSeekPenaltyProperty as u32 == storage::SEEK_PENALTY_PROPERTY);
    assert!(W::StorageDeviceProtocolSpecificProperty as u32 == storage::PROTOCOL_PROPERTY);
    assert!(W::StorageDeviceTemperatureProperty as u32 == storage::TEMPERATURE_PROPERTY);
    // Bits 14 and 15 of a control code: the access its handle needs.
    assert!((IOCTL_STORAGE_QUERY_PROPERTY >> 14) & 3 == 0);
    assert!((IOCTL_STORAGE_PREDICT_FAILURE >> 14) & 3 == 0);
    assert!((IOCTL_DISK_PERFORMANCE >> 14) & 3 == 0);
    assert!((IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS >> 14) & 3 == 0);
};

/// One drive's device.
struct Port {
    path: String,
    /// Kept open, but for a USB drive.
    device: Option<Device>,
    /// Opened for reading, after Windows refused a question without.
    for_reading: bool,
    usb: bool,
    nvme: bool,
}

impl Port {
    fn new(path: String) -> Self {
        Self { path, device: None, for_reading: false, usb: false, nvme: false }
    }

    /// Asks the drive; the answer's bytes.
    fn ask(&mut self, code: u32, input: &[u8], room: usize) -> io::Result<Vec<u8>> {
        let device = match self.device.take() {
            Some(d) => d,
            None => Device::open(&self.path, self.for_reading)?,
        };
        let mut answer = device.control(code, input, room);
        let mut kept = device;
        let refused = |r: &io::Result<Vec<u8>>| r.as_ref().is_err_and(|e| e.raw_os_error() == Some(ERROR_ACCESS_DENIED as i32));
        if refused(&answer) && !self.for_reading {
            self.for_reading = true;
            if let Ok(d) = Device::open(&self.path, true) {
                answer = d.control(code, input, room);
                kept = d;
            }
        }
        if !self.usb {
            self.device = Some(kept);
        }
        answer
    }

    fn property(&mut self, property: u32, room: usize) -> Option<Vec<u8>> {
        self.ask(IOCTL_STORAGE_QUERY_PROPERTY, &storage::query(property), room).ok()
    }

    /// Bytes read and written since the PC started; Windows counts them, the drive
    /// isn't asked.
    fn transferred(&mut self) -> Option<(u64, u64)> {
        storage::transferred(&self.ask(IOCTL_DISK_PERFORMANCE, &[], 88).ok()?)
    }

    fn health_log(&mut self) -> Option<Health> {
        let query = storage::health_query();
        let answer = self.ask(IOCTL_STORAGE_QUERY_PROPERTY, &query, query.len()).ok()?;
        nvme::parse(storage::health_page(&answer)?)
    }
}

impl Ask for Port {
    fn temperature(&mut self) -> Option<Temperature> {
        if self.usb {
            return None;
        }
        let room = storage::TEMPS_AT + 16 * storage::TEMP_LEN;
        let told = self.property(storage::TEMPERATURE_PROPERTY, room).and_then(|b| storage::temperature(&b));
        if told.is_none() && self.nvme {
            return Some(Temperature { now: self.health_log()?.temp?, warn: None });
        }
        told
    }

    fn health(&mut self) -> Option<Health> {
        if self.usb {
            return None;
        }
        if self.nvme {
            return self.health_log();
        }
        let answer = self.ask(IOCTL_STORAGE_PREDICT_FAILURE, &[], 516).ok()?;
        let fails = storage::predicts_failure(&answer)?;
        Some(Health { warnings: if fails { WILL_FAIL } else { 0 }, ..Health::default() })
    }
}

pub(crate) struct Drives {
    /// Each with its number.
    drives: Vec<(u32, Drive<Port>)>,
    /// What `drives` was made from: number, name, serial number.
    found: Vec<(u32, String, String)>,
    /// Each with the numbers of the drives it is on.
    volumes: Vec<(Volume, Vec<u32>)>,
    scanned: Option<Instant>,
}

impl Drives {
    pub(crate) fn new() -> Self {
        Self { drives: Vec::new(), found: Vec::new(), volumes: Vec::new(), scanned: None }
    }

    fn scan(&mut self, now: Instant) {
        let mut found = Vec::new();
        let mut ports = Vec::new();
        for n in 0..MOST_DRIVES {
            let mut port = Port::new(format!(r"\\.\PhysicalDrive{n}"));
            // Windows has this from when the drive was connected.
            let Some(d) = port.property(storage::DEVICE_PROPERTY, 1024).and_then(|b| storage::Device::parse(&b)) else {
                continue;
            };
            if d.skipped() {
                continue;
            }
            (port.usb, port.nvme) = (d.usb(), d.nvme());
            if port.usb {
                port.device = None;
            }
            found.push((n, d.name, d.serial.unwrap_or_default()));
            ports.push(port);
        }
        if found != self.found {
            let names: Vec<&str> = found.iter().map(|f| f.1.as_str()).collect();
            tracing::debug!("drives: {}", names.join(", "));
            let of = found.iter().map(|(_, name, serial)| (name.clone(), serial.clone())).collect::<Vec<_>>();
            let drives = found.iter().zip(super::identities(&of)).zip(ports);
            self.drives = drives
                .map(|(((n, ..), identity), mut port)| {
                    let spins = port.property(storage::SEEK_PENALTY_PROPERTY, 12).and_then(|b| storage::seek_penalty(&b));
                    (*n, Drive::new(identity, port, spins.unwrap_or(false), uptime(), now))
                })
                .collect();
            self.found = found;
        }
        let mut old = std::mem::take(&mut self.volumes);
        for letter in drive_letters() {
            let key = letter.to_ascii_lowercase().to_string();
            let disks = Device::open(&format!(r"\\.\{letter}:"), false)
                .and_then(|d| d.control(IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS, &[], storage::EXTENTS_AT + 32 * storage::EXTENT_LEN))
                .map(|b| storage::volume_disks(&b))
                .unwrap_or_default();
            let volume = match old.iter().position(|(v, d)| v.key == key && *d == disks) {
                Some(i) => old.swap_remove(i).0,
                None => Volume::new(key, format!("{letter}:")),
            };
            self.volumes.push((volume, disks));
        }
    }
}

impl BlockingSource for Drives {
    fn name(&self) -> &str {
        "Drives"
    }

    fn poll(&mut self) -> anyhow::Result<Vec<SensorReading>> {
        let now = Instant::now();
        if self.scanned.is_none_or(|t| now.saturating_duration_since(t) >= SCAN_EVERY) {
            self.scan(now);
            self.scanned = Some(now);
        }
        let mut out = Vec::new();
        let mut written: HashMap<u32, u64> = HashMap::new();
        for (n, drive) in &mut self.drives {
            let transferred = drive.ask.transferred();
            written.extend(transferred.map(|t| (*n, t.1)));
            drive.poll(transferred, now, &mut out);
        }
        for (volume, disks) in &mut self.volumes {
            // Its space is in memory once it was used; before, a hard disk would start.
            let asleep = self.drives.iter().any(|(n, d)| disks.contains(n) && !d.awake(now));
            if !(asleep && volume.unread()) {
                let sum: Option<u64> = disks.iter().map(|n| written.get(n).copied()).sum();
                let letter = volume.label.clone();
                volume.poll(sum.filter(|_| !disks.is_empty()), now, || {
                    disk_space(&format!(r"{letter}\")).map(|(total, free)| Space { used: total.saturating_sub(free), free })
                });
            }
            volume.readings(&mut out);
        }
        Ok(out)
    }
}
