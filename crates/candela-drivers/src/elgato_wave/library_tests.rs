//! Tests of the Windows link through Elgato's driver library, against a mock of
//! the library (description `docs/protocols/elgato-wave-windows.md`, "Windows"
//! below; "W" points to `elgato-wave.md`): the golden calls of Windows section 13
//! byte for byte, the statuses of section 5, the listing rules of section 7, and
//! section 11 of both descriptions wherever a test can show it.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, mpsc};
use std::thread::ThreadId;
use std::time::{Duration, Instant};

use candela_core::{Device, DeviceError};
use serde_json::{Value, json};

use super::gate::Gate;
use super::library::{self, Call, Direction, Export, Kind, Library, RECORD_LEN, Record, status};
use super::library_link::{self, Driver, GUARD, LINUX_ONLY, LibLink, Loaded, NEEDS_DRIVER, UsbDevice, pair};
use super::models::{Model, VID};
use super::wire::{self, Fault, Link, Setup, Wire};
use super::*;

// ── The mock library ────────────────────────────────────────────────────────

/// What the mock library was asked, in order. The tests compare whole entries.
#[derive(Clone, Debug, PartialEq)]
enum Called {
    Find(String),
    Refresh,
    Count,
    Open(u32),
    /// The handle, and whether the record came zeroed.
    Record(u32, bool),
    /// The handle, the call and the buffer's length.
    Get(u32, Call, usize),
    Set(u32, Call, Vec<u8>),
    Close(u32),
    ApiVersion,
    Check(u32, u32),
    Text(u32),
    InstanceId(u32),
    DriverInfo,
}

/// A device in the mock driver's list.
#[derive(Clone)]
struct FakeDevice {
    record: [u8; RECORD_LEN],
    /// Its memory by entity, selector and channel.
    memory: HashMap<(u8, u8, u8), Vec<u8>>,
    /// A Wave:3, whose feature unit 6 follows a gain written into its block.
    mirror_gain: bool,
}

/// A call by direction, entity, selector and channel.
type Key = (Direction, u8, u8, u8);

struct FakeState {
    devices: Vec<FakeDevice>,
    /// Open handles and their devices; a refresh makes them all invalid.
    open: HashMap<u32, usize>,
    next_handle: u32,
    lacks: HashSet<Export>,
    /// The version check's answer.
    check: u32,
    api: u32,
    /// The refresh's status, if not the usual.
    refresh: Option<u32>,
    /// The device count, if not the list's length.
    count: Option<u32>,
    /// Calls that fail, and how.
    faults: HashMap<Key, u32>,
    /// A get's count of bytes, if not what it copied.
    get_count: Option<u32>,
    /// A set's count of bytes, if not the length.
    set_count: Option<u32>,
    /// The call that doesn't return until the test lets it.
    hang_on: Option<Key>,
    log: Vec<Called>,
    /// A call came in while another one ran.
    overlap: bool,
    threads: HashSet<ThreadId>,
}

impl Default for FakeState {
    fn default() -> Self {
        Self {
            devices: Vec::new(),
            open: HashMap::new(),
            next_handle: 0x10,
            lacks: HashSet::new(),
            check: 1,
            api: 0x0005_000C,
            refresh: None,
            count: None,
            faults: HashMap::new(),
            get_count: None,
            set_count: None,
            hang_on: None,
            log: Vec::new(),
            overlap: false,
            threads: HashSet::new(),
        }
    }
}

#[derive(Clone, Default)]
struct Fake {
    state: Arc<Mutex<FakeState>>,
    busy: Arc<AtomicBool>,
    /// Inside the call that hangs.
    hanging: Arc<AtomicBool>,
    hang: Arc<Mutex<Option<mpsc::Receiver<()>>>>,
}

impl Fake {
    fn with(devices: Vec<FakeDevice>) -> Self {
        let fake = Fake::default();
        fake.state().devices = devices;
        fake
    }

    fn state(&self) -> MutexGuard<'_, FakeState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn log(&self) -> Vec<Called> {
        self.state().log.clone()
    }

    fn clear(&self) {
        self.state().log.clear();
    }

    /// The gets: handle, call and buffer length.
    fn gets(&self) -> Vec<(u32, Call, usize)> {
        self.log()
            .into_iter()
            .filter_map(|c| match c {
                Called::Get(h, call, room) => Some((h, call, room)),
                _ => None,
            })
            .collect()
    }

    fn sets(&self) -> Vec<(u32, Call, Vec<u8>)> {
        self.log()
            .into_iter()
            .filter_map(|c| match c {
                Called::Set(h, call, data) => Some((h, call, data)),
                _ => None,
            })
            .collect()
    }

    fn count(&self, what: &Called) -> usize {
        self.log().iter().filter(|c| *c == what).count()
    }

    /// The audio-control calls that reached the library.
    fn calls(&self) -> usize {
        self.log().iter().filter(|c| matches!(c, Called::Get(..) | Called::Set(..))).count()
    }

    /// Makes the next call `key` hang until the returned sender is dropped.
    fn hang_on(&self, key: Key) -> mpsc::Sender<()> {
        let (tx, rx) = mpsc::channel();
        *self.hang.lock().unwrap() = Some(rx);
        self.state().hang_on = Some(key);
        tx
    }

    /// Waits until a call hangs.
    fn wait_for_hang(&self) {
        let begun = Instant::now();
        while !self.hanging.load(Ordering::SeqCst) {
            assert!(begun.elapsed() < Duration::from_secs(10), "no call hung");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// One call: notes overlapping calls and the thread, hangs if asked, logs.
    fn call<R>(&self, what: Called, key: Option<Key>, f: impl FnOnce(&mut FakeState) -> R) -> R {
        if self.busy.swap(true, Ordering::SeqCst) {
            self.state().overlap = true;
        }
        self.state().threads.insert(std::thread::current().id());
        if key.is_some() && self.state().hang_on == key {
            let rx = self.hang.lock().unwrap().take();
            if let Some(rx) = rx {
                self.hanging.store(true, Ordering::SeqCst);
                let _ = rx.recv();
                self.hanging.store(false, Ordering::SeqCst);
            }
        }
        let result = {
            let mut s = self.state();
            s.log.push(what);
            f(&mut s)
        };
        self.busy.store(false, Ordering::SeqCst);
        result
    }
}

impl Library for Fake {
    fn find(&mut self, export: Export) -> bool {
        self.call(Called::Find(export.name().to_string_lossy().into_owned()), None, |s| !s.lacks.contains(&export))
    }

    fn refresh(&mut self) -> u32 {
        self.call(Called::Refresh, None, |s| {
            s.open.clear();
            match s.refresh {
                Some(code) => code,
                None if s.devices.is_empty() => status::NO_DEVICES,
                None => status::OK,
            }
        })
    }

    fn count(&mut self) -> u32 {
        self.call(Called::Count, None, |s| s.count.unwrap_or(s.devices.len() as u32))
    }

    fn open(&mut self, index: u32, slot: &mut u64) -> u32 {
        self.call(Called::Open(index), None, |s| {
            if index as usize >= s.devices.len() {
                return status::NOT_PRESENT;
            }
            s.next_handle += 1;
            let h = s.next_handle;
            s.open.insert(h, index as usize);
            // Something in the upper half: only the low 32 bits are the handle.
            *slot = 0xA5A5_A5A5_0000_0000 | u64::from(h);
            status::OK
        })
    }

    fn record(&mut self, handle: u32, record: &mut [u8; RECORD_LEN]) -> u32 {
        let zeroed = record.iter().all(|&b| b == 0);
        self.call(Called::Record(handle, zeroed), None, |s| match s.open.get(&handle) {
            Some(&i) => {
                record.copy_from_slice(&s.devices[i].record);
                status::OK
            }
            None => status::HANDLE_INVALID,
        })
    }

    fn get(&mut self, handle: u32, call: &Call, data: &mut [u8], moved: &mut u32) -> u32 {
        let key = (call.direction, call.entity, call.selector, call.channel);
        self.call(Called::Get(handle, *call, data.len()), Some(key), |s| {
            let Some(&i) = s.open.get(&handle) else { return status::HANDLE_INVALID };
            if let Some(&code) = s.faults.get(&key) {
                return code;
            }
            let Some(answer) = s.devices[i].memory.get(&(call.entity, call.selector, call.channel)) else {
                return status::INVALID_REQUEST;
            };
            let n = answer.len().min(data.len());
            data[..n].copy_from_slice(&answer[..n]);
            *moved = s.get_count.unwrap_or(n as u32);
            status::OK
        })
    }

    fn set(&mut self, handle: u32, call: &Call, data: &[u8], moved: &mut u32) -> u32 {
        let key = (call.direction, call.entity, call.selector, call.channel);
        self.call(Called::Set(handle, *call, data.to_vec()), Some(key), |s| {
            let Some(&i) = s.open.get(&handle) else { return status::HANDLE_INVALID };
            if let Some(&code) = s.faults.get(&key) {
                return code;
            }
            let device = &mut s.devices[i];
            device.memory.insert((call.entity, call.selector, call.channel), data.to_vec());
            if device.mirror_gain && call.entity == 0x33 && call.channel == 0 {
                device.memory.insert((0x06, 0x02, 0x00), data[0..2].to_vec());
            }
            *moved = s.set_count.unwrap_or(data.len() as u32);
            status::OK
        })
    }

    fn close(&mut self, handle: u32) -> u32 {
        self.call(Called::Close(handle), None, |s| {
            s.open.remove(&handle).map_or(status::HANDLE_INVALID, |_| status::OK)
        })
    }

    fn api_version(&mut self) -> Option<u32> {
        self.call(Called::ApiVersion, None, |s| (!s.lacks.contains(&Export::ApiVersion)).then_some(s.api))
    }

    fn check_api_version(&mut self, major: u32, minor: u32) -> Option<u32> {
        self.call(Called::Check(major, minor), None, |s| {
            (!s.lacks.contains(&Export::CheckApiVersion)).then_some(s.check)
        })
    }

    fn status_text(&mut self, code: u32) -> Option<String> {
        self.call(Called::Text(code), None, |s| {
            (!s.lacks.contains(&Export::StatusText)).then(|| format!("status {code:08X}"))
        })
    }

    fn instance_id(&mut self, handle: u32) -> Option<String> {
        self.call(Called::InstanceId(handle), None, |s| {
            (!s.lacks.contains(&Export::InstanceId)).then(|| r"USB\VID_0FD9&PID_0070\SN1".to_string())
        })
    }

    fn driver_info(&mut self) -> Option<[u32; 6]> {
        self.call(Called::DriverInfo, None, |s| {
            (!s.lacks.contains(&Export::DriverInfo)).then_some([5, 12, 5, 62, 0, 0])
        })
    }
}

// ── Devices, USB and scans ──────────────────────────────────────────────────

/// A device record (Windows section 4.2).
fn record(vid: u32, pid: u32, release: u32, serial: &str) -> [u8; RECORD_LEN] {
    let mut r = [0u8; RECORD_LEN];
    r[0..4].copy_from_slice(&vid.to_le_bytes());
    r[4..8].copy_from_slice(&pid.to_le_bytes());
    r[8..12].copy_from_slice(&release.to_le_bytes());
    for (i, unit) in serial.encode_utf16().enumerate() {
        r[12 + 2 * i..14 + 2 * i].copy_from_slice(&unit.to_le_bytes());
    }
    r
}

/// The Wave:3 block of golden call 3: 25 dB, live, ClipGuard on, headphones at
/// −10 dB and not muted, 30 % microphone in the headphones, the dial on gain.
const G3: [u8; 16] = [0x00, 0x19, 0x00, 0xEC, 0x00, 0x01, 0x00, 0x00, 0xF6, 0x00, 0x00, 0x1E, 0x01, 0x00, 0x00, 0x00];

/// The Neo block of golden call 9: 20 dB, live, headphones at −24 dB, both
/// lights at 60 hex.
const G9: [u8; 19] = [
    0x00, 0x14, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xE8, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, //
    0x60, 0x60, 0x00,
];

fn wave3(serial: &str) -> FakeDevice {
    let mut info = vec![0u8; 64];
    info[21..24].copy_from_slice(&[0x01, 0x02, 0x04]);
    FakeDevice {
        record: record(0x0FD9, 0x0070, 0x0122, serial),
        memory: [
            ((0x33, 0x00, 0x00), G3.to_vec()),
            ((0x33, 0x00, 0x0A), info),
            ((0x06, 0x02, 0x00), vec![0x00, 0x19]),
            ((0x05, 0x02, 0x00), vec![0x00, 0xF6]),
        ]
        .into_iter()
        .collect(),
        mirror_gain: true,
    }
}

fn neo(serial: &str) -> FakeDevice {
    FakeDevice {
        record: record(0x0FD9, 0x0098, 0x0350, serial),
        memory: [((0x33, 0x00, 0x00), G9.to_vec())].into_iter().collect(),
        mirror_gain: false,
    }
}

/// Any device with a block 0000 and no serial number.
fn plain(vid: u32, pid: u32, block: Vec<u8>) -> FakeDevice {
    FakeDevice {
        record: record(vid, pid, 0x0100, ""),
        memory: [((0x33, 0x00, 0x00), block)].into_iter().collect(),
        mirror_gain: false,
    }
}

const BUS: &str = "PCIROOT(0)#PCI(1400)#USBROOT(0)";

/// A USB device with Elgato's vendor id as Windows would list it, at port
/// `port` of `bus`.
fn usb_on(bus: &str, pid: u16, port: u8, serial: Option<&str>) -> UsbDevice {
    let place = format!("{bus}-{port}");
    let path = super::on_windows(pid).then(|| format!("usb:{VID:04x}:{pid:04x}:{place}"));
    UsbDevice { pid, serial: serial.map(str::to_string), path, place, address: (bus.to_string(), port) }
}

fn usb(pid: u16, port: u8, serial: Option<&str>) -> UsbDevice {
    usb_on(BUS, pid, port, serial)
}

const FAST: Timing = Timing {
    settle: Duration::ZERO,
    quiet: Duration::ZERO,
    min_refresh: Duration::ZERO,
    min_meters: Duration::ZERO,
};

fn start_with(fake: &Fake, guard: Duration) -> Arc<Driver> {
    let (driver, _) = Driver::start(Box::new(fake.clone()), guard).expect("the mock library starts");
    fake.clear();
    driver
}

fn start(fake: &Fake) -> Arc<Driver> {
    start_with(fake, GUARD)
}

/// Waits until the library's thread takes requests again (after a hung call).
fn wait_for_thread(driver: &Driver) {
    let begun = Instant::now();
    while driver.run(|_| ()).is_err() {
        assert!(begun.elapsed() < Duration::from_secs(10), "the library's thread never came back");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn scan_with(driver: &Arc<Driver>, usb: &[UsbDevice], wanted: &dyn Fn(&str, (u16, u16)) -> bool) -> Detected {
    let d = driver.clone();
    library_link::detect(usb, &move || Loaded::Ready(d.clone()), wanted, FAST)
}

fn scan(driver: &Arc<Driver>, usb: &[UsbDevice]) -> Detected {
    scan_with(driver, usb, &|_, _| true)
}

fn only(found: Detected) -> Box<dyn Device> {
    assert_eq!(found.devices.len(), 1, "notes: {:?}", found.notes);
    found.devices.into_iter().next().expect("one device").device
}

/// A Wave:3 "SN1" opened through the mock.
fn open_wave3() -> (Fake, Arc<Driver>, Box<dyn Device>) {
    let fake = Fake::with(vec![wave3("SN1")]);
    let driver = start(&fake);
    let dev = only(scan(&driver, &[usb(0x0070, 3, Some("SN1"))]));
    (fake, driver, dev)
}

fn value(dev: &dyn Device, key: &str) -> Value {
    dev.options().into_iter().find(|o| o.key == key).map(|o| o.value).unwrap_or(Value::Null)
}

fn wire_of(call: &Call) -> [u8; 8] {
    call.wire().bytes()
}

/// The handle of the first device the mock opens.
const H: u32 = 0x11;

/// The Wave:3's block read of golden call 3.
fn block_read() -> Call {
    Call::of(&wire::class_read(0x0000, 16)).expect("a call")
}

// ── Section 13: golden calls ────────────────────────────────────────────────

#[test]
fn golden_1_the_library_check() {
    let fake = Fake::default();
    let (_driver, about) = Driver::start(Box::new(fake.clone()), GUARD).expect("starts");
    assert!(fake.log().contains(&Called::Check(5, 2)));
    assert!(fake.log().contains(&Called::ApiVersion));
    assert_eq!(library::api_text(0x0005_000C), "5.12");
    assert!(about.contains("API 5.12"), "{about}");
    assert!(about.contains("driver 5.62.0"), "{about}");
    // A check that says no: the library isn't used, so no device is offered.
    let fake = Fake::with(vec![wave3("SN1")]);
    fake.state().check = 0;
    let Err(why) = Driver::start(Box::new(fake.clone()), GUARD) else { panic!("a library that said no was used") };
    assert!(why.contains("5.2"), "{why}");
    let found = library_link::detect(
        &[usb(0x0070, 3, Some("SN1"))],
        &|| Loaded::Unusable(why.clone()),
        &|_, _| true,
        FAST,
    );
    assert!(found.devices.is_empty());
    assert!(found.notes.iter().any(|n| n.contains("Elgato Wave:3") && n.contains("5.2")), "{:?}", found.notes);
    assert!(!fake.log().iter().any(|c| matches!(c, Called::Refresh | Called::Open(_) | Called::Get(..))));
    // Only the low byte of the answer counts (section 14, question 19).
    for (answer, used) in [(0x0000_0100, false), (0xFFFF_FF01, true), (1, true)] {
        let fake = Fake::default();
        fake.state().check = answer;
        assert_eq!(Driver::start(Box::new(fake), GUARD).is_ok(), used, "{answer:08X}");
    }
    // Without the version functions there is nothing to check.
    let fake = Fake::default();
    fake.state().lacks.extend([Export::CheckApiVersion, Export::ApiVersion, Export::DriverInfo]);
    let (_driver, about) = Driver::start(Box::new(fake), GUARD).expect("starts without them");
    assert_eq!(about, "versions not told");
}

#[test]
fn golden_2_the_device_record() {
    let raw = record(0x0FD9, 0x0070, 0x0122, "SN1");
    assert_eq!(raw[..12], [0xD9, 0x0F, 0x00, 0x00, 0x70, 0x00, 0x00, 0x00, 0x22, 0x01, 0x00, 0x00]);
    assert_eq!(raw[12..20], [0x53, 0x00, 0x4E, 0x00, 0x31, 0x00, 0x00, 0x00]);
    let r = Record::parse(&raw);
    assert_eq!((r.vid, r.pid, r.bcd(), r.serial()), (0x0FD9, 0x0070, 0x0122, Some("SN1".to_string())));
    assert_eq!(r.model(), Some(Model::Wave3));
    let mut named = raw;
    for (i, unit) in "Wave:3".encode_utf16().enumerate() {
        named[524 + 2 * i..526 + 2 * i].copy_from_slice(&unit.to_le_bytes());
    }
    assert_eq!(Record::parse(&named).product, "Wave:3");
    let mut virtual_device = raw;
    virtual_device[4] = 0x96;
    assert_eq!(Record::parse(&virtual_device).model(), None);
    // Through a listing: the Wave:3 is kept, Wave Link's virtual device closed at
    // once, after its record, and nothing else is sent to it.
    let fake = Fake::with(vec![wave3("SN1"), plain(0x0FD9, 0x0096, G3.to_vec())]);
    let driver = start(&fake);
    let found = scan(&driver, &[usb(0x0070, 3, Some("SN1"))]);
    assert_eq!(found.devices.len(), 1);
    assert_eq!(
        fake.log()[..9],
        [
            Called::Refresh,
            Called::Count,
            Called::Open(0),
            Called::Record(H, true),
            Called::InstanceId(H),
            Called::Open(1),
            Called::Record(0x12, true),
            Called::Close(0x12),
            Called::Get(H, Call::of(&wire::class_read(0x000A, 64)).unwrap(), 64),
        ]
    );
    assert!(fake.gets().iter().all(|(h, _, _)| *h == H), "nothing is sent to the virtual device");
}

#[test]
fn golden_3_read_the_wave3_config() {
    let (fake, _driver, dev) = open_wave3();
    let (h, call, room) = fake.gets().into_iter().find(|(_, c, _)| *c == block_read()).expect("the block was read");
    assert_eq!((h, room), (H, 16), "a 16-byte buffer");
    assert_eq!(
        call,
        Call { direction: Direction::Get, entity: 0x33, request: 0x85, selector: 0, channel: 0, length: 16, timeout: 1000 }
    );
    assert_eq!(wire_of(&call), [0xA1, 0x85, 0x00, 0x00, 0x00, 0x33, 0x10, 0x00]);
    let dev = dev.as_ref();
    assert_eq!(value(dev, "gain"), json!(25.0));
    assert_eq!(value(dev, "mute"), json!(false));
    assert_eq!(value(dev, "clipguard"), json!(true));
    assert_eq!(value(dev, "headphones"), json!(-10.0));
    assert_eq!(value(dev, "headphones_muted"), json!(false));
    assert_eq!(value(dev, "mix"), json!(30.0));
}

#[test]
fn golden_4_mute_the_wave3() {
    let (fake, _driver, mut dev) = open_wave3();
    fake.clear();
    dev.set_option("mute", &json!(true)).expect("muted");
    let mut muted = G3;
    muted[4] = 0x01;
    let write = Call { direction: Direction::Set, request: 0x05, ..block_read() };
    assert_eq!(
        fake.log(),
        [Called::Get(H, block_read(), 16), Called::Set(H, write, muted.to_vec()), Called::Get(H, block_read(), 16)],
        "a fresh read, the whole block with byte 4 changed, the read-back"
    );
    assert_eq!(wire_of(&write), [0x21, 0x05, 0x00, 0x00, 0x00, 0x33, 0x10, 0x00]);
    assert_eq!(value(dev.as_ref(), "mute"), json!(true));
}

#[test]
fn golden_5_set_the_wave3_gain() {
    let (fake, _driver, mut dev) = open_wave3();
    fake.clear();
    dev.set_option("gain", &json!(30.5)).expect("the gain is taken");
    let sets = fake.sets();
    assert_eq!(sets.len(), 1);
    assert_eq!(
        sets[0].2,
        [0x80, 0x1E, 0x00, 0xEC, 0x00, 0x01, 0x00, 0x00, 0xF6, 0x00, 0x00, 0x1E, 0x01, 0x00, 0x00, 0x00]
    );
    assert_eq!(wire_of(&sets[0].1), [0x21, 0x05, 0x00, 0x00, 0x00, 0x33, 0x10, 0x00]);
    // Then feature unit 6, which answers 80 1E.
    let (_, last, _) = fake.gets().pop().expect("a read after the write");
    assert_eq!(wire_of(&last), [0xA1, 0x81, 0x00, 0x02, 0x00, 0x06, 0x02, 0x00]);
    assert_eq!(value(dev.as_ref(), "gain"), json!(30.5));
}

#[test]
fn golden_6_feature_unit_6() {
    let (fake, _driver, dev) = open_wave3();
    let (_, call, room) = fake.gets().into_iter().find(|(_, c, _)| c.entity == 0x06).expect("feature unit 6 was read");
    assert_eq!(
        call,
        Call { direction: Direction::Get, entity: 0x06, request: 0x81, selector: 0x02, channel: 0, length: 2, timeout: 1000 }
    );
    assert_eq!(room, 2);
    assert_eq!(wire_of(&call), [0xA1, 0x81, 0x00, 0x02, 0x00, 0x06, 0x02, 0x00]);
    // Linux sends it at index 0603; the library at 0600.
    assert_eq!(wire::wave3_gain_read().index, 0x0603);
    assert_eq!(Call::of(&wire::wave3_gain_read()).unwrap(), call);
    assert_eq!(value(dev.as_ref(), "gain"), json!(25.0));
}

#[test]
fn golden_7_feature_unit_5() {
    let setup = Setup { request_type: 0xA1, request: 0x81, value: 0x0200, index: 0x0503, length: 2 };
    let call = Call::of(&setup).unwrap();
    assert_eq!((call.entity, call.request, call.selector, call.channel, call.length), (0x05, 0x81, 0x02, 0x00, 2));
    assert_eq!(wire_of(&call), [0xA1, 0x81, 0x00, 0x02, 0x00, 0x05, 0x02, 0x00]);
    assert!(library::allowed(Model::Wave3, &call));
    assert!(!library::allowed(Model::Wave1, &call), "section 6 lists it for the Wave:3 only");
    // 00 F6 is −2560, −10 × 256.
    assert_eq!(f64::from(i16::from_le_bytes([0x00, 0xF6])) / 256.0, -10.0);
    // The driver takes the headphone level from the block, as on Linux: the gate
    // has no read of feature unit 5, so it never goes out.
    let (fake, _driver, _dev) = open_wave3();
    assert!(fake.gets().iter().all(|(_, c, _)| c.entity != 0x05));
}

#[test]
fn golden_8_the_device_information() {
    let (fake, _driver, dev) = open_wave3();
    let (_, call, room) = fake.gets().into_iter().find(|(_, c, _)| c.channel == 0x0A).expect("the information was read");
    assert_eq!(
        call,
        Call { direction: Direction::Get, entity: 0x33, request: 0x85, selector: 0, channel: 0x0A, length: 64, timeout: 1000 }
    );
    assert_eq!(room, 64);
    assert_eq!(wire_of(&call), [0xA1, 0x85, 0x0A, 0x00, 0x00, 0x33, 0x40, 0x00]);
    assert_eq!(dev.info().firmware.as_deref(), Some("1.2.4"));
}

#[test]
fn golden_9_read_the_neo_block() {
    let fake = Fake::with(vec![neo("NEO1")]);
    let driver = start(&fake);
    let dev = only(scan(&driver, &[usb(0x0098, 4, Some("NEO1"))]));
    let gets = fake.gets();
    assert_eq!(gets.len(), 1, "the Neo has one block and nothing else to read");
    let (_, call, room) = gets[0];
    assert_eq!(
        call,
        Call { direction: Direction::Get, entity: 0x33, request: 0x85, selector: 0, channel: 0, length: 19, timeout: 1000 }
    );
    assert_eq!(room, 19);
    // Linux sends A0 here, to the device; the library sends A1 to interface 0.
    assert_eq!(wire::neo_read().request_type, 0xA0);
    assert_eq!(wire_of(&call), [0xA1, 0x85, 0x00, 0x00, 0x00, 0x33, 0x13, 0x00]);
    let dev = dev.as_ref();
    assert_eq!(value(dev, "gain"), json!(20.0));
    assert_eq!(value(dev, "mute"), json!(false));
    assert_eq!(value(dev, "headphones"), json!(-24.0));
    assert_eq!(value(dev, "light_live"), json!(38.0));
    // Its firmware is its bcdDevice, from the record.
    assert_eq!(dev.info().firmware.as_deref(), Some("3.50"));
}

#[test]
fn golden_10_both_neo_lights_at_75_percent() {
    let fake = Fake::with(vec![neo("NEO1")]);
    let driver = start(&fake);
    let mut dev = only(scan(&driver, &[usb(0x0098, 4, Some("NEO1"))]));
    dev.set_option("light_live", &json!(75)).expect("set");
    dev.set_option("light_muted", &json!(75)).expect("set");
    let (h, call, data) = fake.sets().pop().expect("written");
    assert_eq!(h, H);
    assert_eq!(wire_of(&call), [0x21, 0x05, 0x00, 0x00, 0x00, 0x33, 0x13, 0x00]);
    let mut expected = G9;
    expected[16] = 0xBF;
    expected[17] = 0xBF;
    assert_eq!(data, expected);
    assert_eq!(value(dev.as_ref(), "light_muted"), json!(75.0));
}

#[test]
fn golden_11_unplugged_during_a_read() {
    let (fake, driver, mut dev) = open_wave3();
    fake.state().faults.insert((Direction::Get, 0x33, 0x00, 0x00), status::UNPLUGGED);
    fake.clear();
    assert!(matches!(dev.refresh(), Err(DeviceError::Disconnected)));
    assert_eq!(
        fake.log(),
        [Called::Get(H, block_read(), 16), Called::Text(status::UNPLUGGED), Called::Close(H)],
        "closed once, not retried"
    );
    // Nothing more goes out for it.
    assert!(matches!(dev.refresh(), Err(DeviceError::Disconnected)));
    assert!(dev.set_option("mute", &json!(true)).is_err());
    assert_eq!(fake.calls(), 1);
    // The next scan lists the devices again, though USB looks the same, and finds
    // it again with a new handle.
    fake.state().faults.clear();
    let again = only(scan(&driver, &[usb(0x0070, 3, Some("SN1"))]));
    assert_eq!(fake.count(&Called::Refresh), 1);
    assert_eq!(fake.count(&Called::Close(H)), 1, "its old handle isn't closed twice");
    assert!(fake.gets().last().is_some_and(|(h, _, _)| *h != H));
    assert_eq!(value(again.as_ref(), "gain"), json!(25.0));
}

#[test]
fn golden_12_a_refused_information_read() {
    for code in [status::INVALID_REQUEST, status::UNEXPECTED_ANSWER] {
        let fake = Fake::with(vec![wave3("SN1")]);
        fake.state().faults.insert((Direction::Get, 0x33, 0x00, 0x0A), code);
        let driver = start(&fake);
        let mut dev = only(scan(&driver, &[usb(0x0070, 3, Some("SN1"))]));
        assert_eq!(dev.info().firmware, None, "the firmware is unknown");
        assert_eq!(value(dev.as_ref(), "gain"), json!(25.0), "the settings are kept");
        assert_eq!(value(dev.as_ref(), "mute"), json!(false));
        // The information stays unavailable: it isn't asked again.
        dev.refresh().expect("refreshed");
        dev.refresh().expect("refreshed");
        assert_eq!(fake.gets().iter().filter(|(_, c, _)| c.channel == 0x0A).count(), 1, "{code:08X}");
        dev.set_option("mute", &json!(true)).expect("still writable");
    }
}

#[test]
fn golden_13_nothing_but_the_allow_list_is_looked_up() {
    let fake = Fake::with(vec![wave3("SN1"), neo("NEO1")]);
    let (driver, _) = Driver::start(Box::new(fake.clone()), GUARD).expect("starts");
    let found = scan(&driver, &[usb(0x0070, 3, Some("SN1")), usb(0x0098, 4, Some("NEO1"))]);
    let mut devices: Vec<Box<dyn Device>> = found.devices.into_iter().map(|f| f.device).collect();
    assert_eq!(devices.len(), 2);
    for dev in &mut devices {
        dev.set_option("mute", &json!(true)).expect("muted");
        dev.refresh().expect("refreshed");
    }
    devices[0].set_option("gain", &json!(30.5)).expect("the Wave:3's gain");
    devices[1].set_option("light_live", &json!(75)).expect("the Neo's light");
    let names: Vec<String> = fake
        .log()
        .into_iter()
        .filter_map(|c| match c {
            Called::Find(name) => Some(name),
            _ => None,
        })
        .collect();
    let allowed: Vec<String> = ALLOWED.iter().map(|n| format!("TUSBAUDIO_{n}")).collect();
    assert_eq!(names, allowed, "every allow-listed name once, in the allow-list's order, and nothing else");
}

// ── Section 11 of the Windows description: the library's functions ──────────

/// Section 11's allow-list, after `TUSBAUDIO_`.
const ALLOWED: [&str; 12] = [
    "EnumerateDevices",
    "GetDeviceCount",
    "OpenDeviceByIndex",
    "GetDeviceProperties",
    "AudioControlRequestGet",
    "AudioControlRequestSet",
    "CloseDevice",
    "GetApiVersion",
    "CheckApiVersion",
    "StatusCodeStringA",
    "GetDeviceInstanceIdString",
    "GetDriverInfo",
];

/// Section 11's functions that are never called, after `TUSBAUDIO_` (the two
/// registration functions have no prefix).
const NEVER: [&str; 71] = [
    "SetSampleRate",
    "SetCurrentClockSource",
    "SetCurrentStreamFormat",
    "SetDeviceStreamingMode",
    "SetASIOBufferPreferredSize",
    "SetPreferredASIODevice",
    "ClearPreferredASIODevice",
    "SetSoundDeviceProfile",
    "SetVirtualSoundDeviceProfile",
    "SetHwChannelHiddenFlags",
    "SetDspProperty",
    "EnablePeakMeters",
    "DisablePeakMeters",
    "ResetDriverStatistics",
    "SetVolume",
    "SetMute",
    "StartDfuDownload",
    "StartDfuUpload",
    "StartDfuRevertToFactoryImage",
    "EndDfuProc",
    "GetDfuStatus",
    "LoadFirmwareImageFromFile",
    "LoadFirmwareImageFromBuffer",
    "UnloadFirmwareImage",
    "GetFirmwareImage",
    "GetFirmwareImageSize",
    "DllRegisterServer",
    "DllUnregisterServer",
    "ClassVendorRequestIn",
    "ClassVendorRequestOut",
    "OpenDeviceByChannelIdString",
    "RegisterDeviceNotification",
    "ReadDeviceNotification",
    "RegisterPnpNotification",
    "UnregisterPnpNotification",
    "GetVolume",
    "GetMute",
    "GetVolumeMuteInfo",
    "GetChannelInfo",
    "GetChannelProperties",
    "GetChannelIdString",
    "GetChannelIndexForChannelIdString",
    "GetClockSourceStatus",
    "GetCurrentClockSource",
    "GetSupportedClockSources",
    "GetCurrentSampleRate",
    "GetSupportedSampleRates",
    "GetCurrentStreamFormat",
    "GetSupportedStreamFormats",
    "GetStreamFormatSelectionMode",
    "GetDeviceStreamingMode",
    "GetDeviceUsbMode",
    "GetDeviceContainerIdString",
    "GetUsbConfigDescriptor",
    "GetUsbStringDescriptorString",
    "GetASIOInstanceInfo",
    "GetASIOInstanceAllowed",
    "GetASIOInstanceCount",
    "GetASIOInstanceDetails",
    "GetASIORelation",
    "GetClientInfo",
    "GetControlPanelOptions",
    "GetCustomString",
    "GetExtendedInfo",
    "GetPeakMeters",
    "GetStreamChannelCount",
    "GetStreamChannelIds",
    "GetDspProperty",
    "QueryDeviceStatistics",
    "QueryDriverStatistics",
    "StatusCodeStringW",
];

const LIBRARY_RS: &str = include_str!("library.rs");
const LINK_RS: &str = include_str!("library_link.rs");
const WINDOWS_RS: &str = include_str!("library_win.rs");

/// A file's lines without its comments.
fn code(src: &str) -> Vec<&str> {
    src.lines().filter(|l| !l.trim_start().starts_with("//")).collect()
}

#[test]
fn only_the_allow_listed_functions_can_be_looked_up() {
    let names: Vec<String> = Export::ALL.iter().map(|e| e.name().to_string_lossy().into_owned()).collect();
    assert_eq!(names, ALLOWED.map(|n| format!("TUSBAUDIO_{n}")));
    let required: Vec<&str> =
        Export::ALL.iter().filter(|e| e.required()).map(|e| e.name().to_str().unwrap()).collect();
    assert_eq!(
        required,
        [
            "TUSBAUDIO_EnumerateDevices",
            "TUSBAUDIO_GetDeviceCount",
            "TUSBAUDIO_OpenDeviceByIndex",
            "TUSBAUDIO_GetDeviceProperties",
            "TUSBAUDIO_AudioControlRequestGet",
            "TUSBAUDIO_AudioControlRequestSet",
            "TUSBAUDIO_CloseDevice",
        ]
    );
    for (i, e) in Export::ALL.iter().enumerate() {
        assert_eq!(e.slot(), i);
    }
    // No function of the "never called" list is named anywhere in the Windows
    // link, comments included, so none can be looked up or called.
    for never in NEVER {
        for (file, src) in [("library.rs", LIBRARY_RS), ("library_link.rs", LINK_RS), ("library_win.rs", WINDOWS_RS)] {
            assert!(!src.contains(never), "{file} names {never}");
        }
        assert!(names.iter().all(|n| !n.contains(never)), "{never} is allow-listed");
    }
}

#[test]
fn the_loader_looks_up_functions_in_one_place_only() {
    let code = code(WINDOWS_RS);
    let lookups: Vec<&&str> = code.iter().filter(|l| l.contains("GetProcAddress(")).collect();
    assert_eq!(lookups.len(), 1, "{lookups:?}");
    assert!(lookups[0].contains("export.name()"), "{}", lookups[0]);
    for other in [LIBRARY_RS, LINK_RS] {
        assert!(!other.contains("GetProcAddress"));
        assert!(!other.contains("LoadLibrary"));
    }
    // By its full path, never by a bare name, with what it needs in turn from its
    // own folder and System32 only.
    let loads: Vec<&&str> = code.iter().filter(|l| l.contains("LoadLibrary")).collect();
    assert_eq!(loads.len(), 2, "the import and the one load: {loads:?}");
    assert!(WINDOWS_RS.contains("LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32"));
    assert!(WINDOWS_RS.contains("is_absolute() && p.is_file()"));
    for bad in ["LoadLibraryW", "LoadLibraryA", "LoadLibraryExA", "SetDllDirectory", "AddDllDirectory"] {
        assert!(!WINDOWS_RS.contains(bad), "{bad}");
    }
    // Program Files as Windows names it, never from the environment.
    assert!(WINDOWS_RS.contains("FOLDERID_ProgramFiles"));
    assert!(!WINDOWS_RS.contains("env::var"));
    // Nothing of the registry, the streaming driver's library or the firmware
    // updater's; nothing installed or copied; the real timing.
    let text = code.join("\n").to_lowercase();
    for bad in ["registry", "regset", "regcreate", "regdelete", "regopen", "audioasio", "dfu", "copyfile", "fs::copy"] {
        assert!(!text.contains(bad), "{bad}");
    }
    assert!(WINDOWS_RS.contains("Timing::REAL"));
    assert_eq!(library::FILE, "ElgatoUsbAudioapi_x64.dll");
    assert_eq!(library::FOLDER, ["Elgato", "WaveLinkDriver", "DriverSetup", "drivers"]);
}

#[test]
fn a_library_without_a_required_function_isnt_used() {
    for export in Export::ALL.into_iter().filter(|e| e.required()) {
        let fake = Fake::default();
        fake.state().lacks.insert(export);
        let Err(why) = Driver::start(Box::new(fake.clone()), GUARD) else { panic!("used without {export:?}") };
        assert!(why.contains(export.name().to_str().unwrap()), "{why}");
        assert!(!fake.log().iter().any(|c| matches!(c, Called::Refresh | Called::Check(..))));
    }
    // The optional ones may be missing.
    let fake = Fake::default();
    fake.state().lacks.extend(Export::ALL.into_iter().filter(|e| !e.required()));
    assert!(Driver::start(Box::new(fake), GUARD).is_ok());
}

// ── Section 3.4 and section 6: requests become calls ────────────────────────

#[test]
fn every_request_the_gate_passes_becomes_one_of_section_6s_calls() {
    let now = Instant::now();
    for model in Model::ALL {
        let gate = Gate::new(model, now);
        let requests: Vec<Setup> = gate.reads().into_iter().chain(gate.writes()).collect();
        assert!(!requests.is_empty(), "{model:?}");
        for setup in requests {
            let call = Call::of(&setup);
            if model.on_windows() {
                let call = call.unwrap_or_else(|e| panic!("{model:?} {setup}: {e}"));
                assert!(library::allowed(model, &call), "{model:?} {setup} → {call}");
                // On the wire: interface 0, index entity × 256 (3300, 0600).
                let wire = call.wire();
                assert_eq!(wire.index & 0xFF, 0, "{setup}");
                assert_eq!(wire.index >> 8, setup.index >> 8);
                assert_eq!((wire.value, wire.length, wire.request), (setup.value, setup.length, setup.request));
                assert_eq!(wire.request_type, if setup.reads() { 0xA1 } else { 0x21 });
            } else {
                // The MK.2 family's and the Pro's requests (form C) have no call.
                assert!(matches!(call, Err(Fault::Refused(_))), "{model:?} {setup}");
            }
        }
    }
}

#[test]
fn section_6_calls_and_nothing_else() {
    use Direction::{Get, Set};
    let c = |direction, entity, request, selector, channel, length| Call {
        direction,
        entity,
        request,
        selector,
        channel,
        length,
        timeout: 1000,
    };
    let rows: [(&[Model], Call); 12] = [
        (&[Model::Wave3, Model::Wave1], c(Get, 0x33, 0x85, 0, 0, 16)),
        (&[Model::Wave3, Model::Wave1], c(Set, 0x33, 0x05, 0, 0, 16)),
        (&[Model::Wave3, Model::Wave1], c(Get, 0x33, 0x85, 0, 0x0A, 64)),
        (&[Model::Wave3], c(Get, 0x06, 0x81, 0x02, 0, 2)),
        (&[Model::Wave3], c(Get, 0x05, 0x81, 0x02, 0, 2)),
        (&[Model::WaveXlr], c(Get, 0x33, 0x85, 0, 0, 34)),
        (&[Model::WaveXlr, Model::XlrDock], c(Set, 0x33, 0x05, 0, 0, 34)),
        (&[Model::WaveXlr, Model::XlrDock], c(Get, 0x33, 0x85, 0, 0x0A, 51)),
        (&[Model::XlrDock], c(Get, 0x33, 0x85, 0, 0, 64)),
        (&[Model::XlrDock], c(Set, 0x33, 0x05, 0, 0, 64)),
        (&[Model::Neo], c(Get, 0x33, 0x85, 0, 0, 19)),
        (&[Model::Neo], c(Set, 0x33, 0x05, 0, 0, 19)),
    ];
    for model in Model::ALL {
        for (models, call) in &rows {
            assert_eq!(library::allowed(model, call), models.contains(&model), "{model:?} {call}");
            // Another timeout, length, channel, selector or request is not allowed.
            for other in [
                Call { timeout: 500, ..*call },
                Call { length: call.length + 1, ..*call },
                Call { channel: 0x02, ..*call },
                Call { selector: 0x01, ..*call },
                Call { request: 0x04, ..*call },
            ] {
                assert!(!library::allowed(model, &other), "{model:?} {other}");
            }
        }
        // The information block written, the save (value 0002), the feature units
        // written, another block read: nowhere.
        for call in [
            c(Set, 0x33, 0x05, 0, 0x0A, 64),
            c(Set, 0x33, 0x05, 0, 0x0A, 51),
            c(Set, 0x33, 0x05, 0, 0x02, 16),
            c(Set, 0x33, 0x05, 0, 0x02, 34),
            c(Set, 0x33, 0x05, 0, 0x02, 19),
            c(Set, 0x06, 0x01, 0x02, 0, 2),
            c(Set, 0x05, 0x01, 0x02, 0, 2),
            c(Get, 0x33, 0x85, 0, 0x01, 16),
        ] {
            assert!(!library::allowed(model, &call), "{model:?} {call}");
        }
    }
}

#[test]
fn only_class_requests_to_an_interface_or_the_device_have_a_call() {
    for request_type in 0..=0xFFu8 {
        let setup = Setup { request_type, request: 0x85, value: 0, index: 0x3303, length: 16 };
        let ok = Call::of(&setup).is_ok();
        assert_eq!(ok, matches!(request_type, 0xA0 | 0xA1 | 0x20 | 0x21), "{request_type:02X}");
    }
}

// ── Sections 3.5 and 5: answers and statuses ────────────────────────────────

#[test]
fn statuses_mean_what_section_5_says() {
    let table = [
        (0x0000_0000, Kind::Done),
        (0xEE00_0003, Kind::Timeout),
        (0xEE00_0004, Kind::Stall),
        (0xEE00_0006, Kind::Busy),
        (0xEE00_0007, Kind::Busy),
        (0xEE00_0100, Kind::Busy),
        (0xEE00_0030, Kind::Stall),
        (0xEE00_0032, Kind::Denied),
        (0xEE00_0033, Kind::Gone),
        (0xEE00_0038, Kind::Gone),
        (0xEE00_0048, Kind::Gone),
        (0xEE00_0071, Kind::Gone),
        (0xEE00_0041, Kind::Mistake),
        (0xEE00_0042, Kind::Mistake),
        (0xEE00_0074, Kind::Mistake),
        (0xEE00_0060, Kind::Unfit),
        (0xEE00_0064, Kind::Stall),
        (0xEE00_1002, Kind::Other),
        (0xEE00_1004, Kind::Other),
        (0xEE00_0022, Kind::Other),
        (0xEF00_0004, Kind::Other),
        (0x1234_5678, Kind::Other),
    ];
    for (code, kind) in table {
        assert_eq!(library::kind(code), kind, "{code:08X}");
    }
    assert_eq!(library::fault(status::TIMEOUT, None), Fault::Timeout);
    assert_eq!(library::fault(status::INVALID_REQUEST, None), Fault::Stall);
    assert_eq!(library::fault(status::IN_USE, None), Fault::Busy);
    assert_eq!(library::fault(status::NOT_ALLOWED, None), Fault::Denied);
    assert_eq!(library::fault(status::UNPLUGGED, None), Fault::Gone);
    assert_eq!(
        library::fault(0xEF00_0004, Some("odd")),
        Fault::Other("Elgato's driver answered EF000004 (odd)".into())
    );
    // A refusal of the library's is never taken for Candela's own allow-list.
    for code in [status::NOT_SUPPORTED, status::UNEXPECTED_ANSWER] {
        assert!(!matches!(library::fault(code, None), Fault::Refused(_)));
    }
}

#[test]
fn a_short_read_is_a_block_of_unexpected_length_and_never_written() {
    let mut device = wave3("SN1");
    device.memory.insert((0x33, 0x00, 0x00), G3[..12].to_vec());
    let fake = Fake::with(vec![device]);
    let driver = start(&fake);
    let mut dev = only(scan(&driver, &[usb(0x0070, 3, Some("SN1"))]));
    assert!(dev.options().iter().all(|o| o.key != "mute"));
    assert!(dev.set_option("mute", &json!(true)).is_err());
    assert!(fake.sets().is_empty());
    let notes = dev.capabilities().notes;
    assert!(notes.iter().any(|n| n.contains("12 bytes instead of 16")), "{notes:?}");
}

#[test]
fn a_count_beyond_the_buffer_is_not_believed() {
    let (fake, _driver, mut dev) = open_wave3();
    fake.state().get_count = Some(17);
    assert!(dev.refresh().is_err());
    assert!(dev.set_option("mute", &json!(true)).is_err());
    assert!(fake.sets().is_empty());
}

#[test]
fn a_write_the_driver_counts_short_has_failed() {
    let (fake, _driver, mut dev) = open_wave3();
    fake.state().set_count = Some(10);
    let e = dev.set_option("mute", &json!(true)).expect_err("a short count");
    assert!(e.to_string().contains("sent 10 of 16 bytes"), "{e}");
}

#[test]
fn a_busy_driver_is_like_a_busy_interface() {
    let (fake, _driver, mut dev) = open_wave3();
    fake.state().faults.insert((Direction::Get, 0x33, 0x00, 0x00), status::IN_USE);
    assert!(dev.refresh().is_err());
    assert!(dev.options().is_empty());
    let notes = dev.capabilities().notes;
    assert!(notes.iter().any(|n| n.contains("Another program is using its settings")), "{notes:?}");
    // Tried again at the next read, and fine once the other program is done.
    fake.state().faults.clear();
    dev.refresh().expect("read again");
    assert_eq!(value(dev.as_ref(), "gain"), json!(25.0));
}

#[test]
fn a_mistake_is_never_sent_again() {
    let (fake, _driver, mut dev) = open_wave3();
    fake.state().faults.insert((Direction::Get, 0x33, 0x00, 0x00), status::BAD_LENGTH);
    fake.clear();
    assert!(dev.refresh().is_err());
    assert!(dev.refresh().is_err());
    assert!(dev.refresh().is_err());
    assert_eq!(fake.gets().iter().filter(|(_, c, _)| *c == block_read()).count(), 1);
}

#[test]
fn three_timeouts_in_a_row_and_the_device_is_left_alone() {
    // The Neo, which has one read: on the Wave:3 the feature unit's answer in
    // between would count as an answer.
    let fake = Fake::with(vec![neo("NEO1")]);
    let driver = start(&fake);
    let at = usb_on("TIMEOUT-BUS", 0x0098, 7, Some("NEO1"));
    let mut dev = only(scan(&driver, std::slice::from_ref(&at)));
    fake.state().faults.insert((Direction::Get, 0x33, 0x00, 0x00), status::TIMEOUT);
    assert!(matches!(dev.refresh(), Err(DeviceError::Timeout)));
    assert!(matches!(dev.refresh(), Err(DeviceError::Timeout)));
    assert!(matches!(dev.refresh(), Err(DeviceError::Disconnected)));
    drop(dev);
    // Until it comes back as a new USB device.
    let found = scan(&driver, std::slice::from_ref(&at));
    assert!(found.devices.is_empty());
    assert!(found.notes.iter().any(|n| n.contains("Wave Neo") && n.contains("unplug it")), "{:?}", found.notes);
}

#[test]
fn a_library_whose_version_doesnt_fit_is_no_longer_used() {
    let fake = Fake::with(vec![wave3("SN1"), neo("NEO1")]);
    let driver = start(&fake);
    let found = scan(&driver, &[usb(0x0070, 3, Some("SN1")), usb(0x0098, 4, Some("NEO1"))]);
    let mut devices: Vec<Box<dyn Device>> = found.devices.into_iter().map(|f| f.device).collect();
    fake.state().faults.insert((Direction::Get, 0x33, 0x00, 0x00), status::VERSION_MISMATCH);
    fake.clear();
    assert!(devices[0].refresh().is_err());
    // Every handle closed, once; nothing more is sent.
    assert_eq!(fake.count(&Called::Close(H)), 1);
    assert_eq!(fake.count(&Called::Close(0x12)), 1);
    let calls = fake.calls();
    assert!(devices[1].refresh().is_err());
    assert_eq!(fake.calls(), calls);
    let found = scan(&driver, &[usb(0x0070, 3, Some("SN1"))]);
    assert!(found.devices.is_empty());
    assert!(found.notes.iter().any(|n| n.contains("doesn't fit")), "{:?}", found.notes);
    assert_eq!(fake.count(&Called::Refresh), 0);
}

// ── Section 7: starting, listing, closing ───────────────────────────────────

#[test]
fn without_elgatos_driver_the_devices_say_so_and_nothing_else_happens() {
    let found = library_link::detect(&[usb(0x0070, 3, Some("SN1"))], &|| Loaded::Missing, &|_, _| true, FAST);
    assert!(found.devices.is_empty());
    assert_eq!(found.notes, [format!("Elgato Wave:3: {NEEDS_DRIVER}.")]);
    assert_eq!(found.notes[0], "Elgato Wave:3: needs Elgato's driver (installed with Wave Link).");
    assert_eq!(found.present, ["usb:0fd9:0070:PCIROOT(0)#PCI(1400)#USBROOT(0)-3"]);
    let found = library_link::detect(
        &[usb(0x0098, 4, None)],
        &|| Loaded::Failed("Access is denied".into()),
        &|_, _| true,
        FAST,
    );
    assert!(found.devices.is_empty());
    assert!(found.notes[0].contains("couldn't be loaded (Access is denied)"), "{:?}", found.notes);
    // With no first-generation Wave on USB the library isn't even looked for.
    let looked = AtomicBool::new(false);
    let load = || {
        looked.store(true, Ordering::SeqCst);
        Loaded::Missing
    };
    let found = library_link::detect(&[usb(0x0084, 5, None)], &load, &|_, _| true, FAST);
    assert!(!looked.load(Ordering::SeqCst));
    assert!(found.notes.is_empty() && found.present.is_empty());
}

#[test]
fn the_mk2_family_and_the_pro_are_left_out_on_windows() {
    for pid in [0x00C7, 0x00B6, 0x00CA, 0x00B4] {
        assert!(!super::on_windows(pid));
        let looked = AtomicBool::new(false);
        let load = || {
            looked.store(true, Ordering::SeqCst);
            Loaded::Missing
        };
        let found = library_link::detect(&[usb(pid, 2, Some("X1"))], &load, &|_, _| true, FAST);
        assert!(found.devices.is_empty() && found.present.is_empty());
        assert!(found.notes[0].ends_with(&format!("{LINUX_ONLY}.")), "{:?}", found.notes);
        assert!(!looked.load(Ordering::SeqCst));
    }
    for pid in [0x006E, 0x0070, 0x0098, 0x007D, 0x00A6] {
        assert!(super::on_windows(pid), "{pid:04X}");
    }
    for pid in [0x0071, 0x00C8, 0x0096, 0x0084, 0x0000] {
        assert!(!super::on_windows(pid), "{pid:04X}");
    }
}

#[test]
fn only_first_generation_waves_are_kept_from_the_list() {
    // Wave Link's virtual device, the update-mode ids, the MK.2 family, the Pro,
    // another Elgato device, and a Wave:3's id under other vendor ids.
    let others = [
        plain(0x0FD9, 0x0096, G3.to_vec()),
        plain(0x0FD9, 0x0071, G3.to_vec()),
        plain(0x0FD9, 0x00C8, G3.to_vec()),
        plain(0x0FD9, 0x00C7, G3.to_vec()),
        plain(0x0FD9, 0x00B6, G3.to_vec()),
        plain(0x0FD9, 0x00CA, G3.to_vec()),
        plain(0x0FD9, 0x00B4, G3.to_vec()),
        plain(0x0FD9, 0x0084, G3.to_vec()),
        plain(0x1234, 0x0070, G3.to_vec()),
        plain(0x0001_0FD9, 0x0070, G3.to_vec()),
    ];
    let fake = Fake::with(others.to_vec());
    let driver = start(&fake);
    let usb_list: Vec<UsbDevice> =
        [0x0070, 0x0071, 0x00C8, 0x00C7].into_iter().zip(2..).map(|(p, port)| usb(p, port, None)).collect();
    let found = scan(&driver, &usb_list);
    assert!(found.devices.is_empty());
    // Each one closed right after its record; nothing else sent to any.
    let log = fake.log();
    for handle in H..H + others.len() as u32 {
        assert_eq!(fake.count(&Called::Close(handle)), 1, "{handle:X}");
        let at = log.iter().position(|c| *c == Called::Record(handle, true)).expect("its record");
        assert_eq!(log[at + 1], Called::Close(handle));
    }
    assert_eq!(fake.calls(), 0);
    assert!(driver.run(|pool| pool.offers()).unwrap().is_empty());
}

#[test]
fn a_count_beyond_reason_is_capped() {
    let fake = Fake::with(vec![wave3("SN1")]);
    fake.state().count = Some(100_000);
    let driver = start(&fake);
    only(scan(&driver, &[usb(0x0070, 3, Some("SN1"))]));
    let opens = fake.log().iter().filter(|c| matches!(c, Called::Open(_))).count();
    assert_eq!(opens, library::MAX_DEVICES as usize);
}

#[test]
fn the_list_is_refreshed_only_when_usb_changes() {
    let fake = Fake::with(vec![wave3("SN1")]);
    let driver = start(&fake);
    let one = [usb(0x0070, 3, Some("SN1"))];
    let mut dev = only(scan(&driver, &one));
    assert_eq!(fake.count(&Called::Refresh), 1);
    // Unchanged: no refresh, and nothing opened again.
    for _ in 0..3 {
        assert!(scan(&driver, &one).devices.is_empty());
    }
    assert_eq!(fake.count(&Called::Refresh), 1);
    // A Neo plugged in: the Wave:3's handle is closed before the refresh, and it
    // goes on with its new one.
    fake.state().devices.push(neo("NEO1"));
    let two = [usb(0x0070, 3, Some("SN1")), usb(0x0098, 4, Some("NEO1"))];
    fake.clear();
    let found = scan(&driver, &two);
    assert_eq!(found.devices.len(), 1, "the Neo; the Wave:3 runs already");
    let log = fake.log();
    let closed = log.iter().position(|c| *c == Called::Close(H)).expect("closed");
    let refreshed = log.iter().position(|c| *c == Called::Refresh).expect("refreshed");
    assert!(closed < refreshed);
    dev.refresh().expect("the Wave:3 goes on");
    let (h, _, _) = fake.gets().pop().unwrap();
    assert_eq!(h, 0x12, "with its new handle");
    assert_eq!(fake.count(&Called::Refresh), 1);
    // The same Wave:3 plugged in elsewhere counts as a change.
    let moved = [usb(0x0070, 9, Some("SN1")), usb(0x0098, 4, Some("NEO1"))];
    scan(&driver, &moved);
    assert_eq!(fake.count(&Called::Refresh), 2);
    // And the device that was at the old place is gone.
    assert!(matches!(dev.refresh(), Err(DeviceError::Disconnected)));
}

#[test]
fn a_failed_listing_is_not_retried_in_a_loop() {
    let fake = Fake::with(vec![wave3("SN1")]);
    fake.state().refresh = Some(status::IN_USE);
    let driver = start(&fake);
    let one = [usb(0x0070, 3, Some("SN1"))];
    let found = scan(&driver, &one);
    assert!(found.devices.is_empty());
    assert!(found.notes.iter().any(|n| n.contains("listing its devices failed")), "{:?}", found.notes);
    assert_eq!(fake.count(&Called::Refresh), 1);
    assert_eq!(fake.count(&Called::Count), 0);
    // The next scan tries once more, and works.
    fake.state().refresh = None;
    only(scan(&driver, &one));
    assert_eq!(fake.count(&Called::Refresh), 2);
}

#[test]
fn a_wave_the_driver_doesnt_list_yet_is_looked_for_at_the_next_scan() {
    let fake = Fake::default();
    let driver = start(&fake);
    let one = [usb(0x0070, 3, Some("SN1"))];
    let found = scan(&driver, &one);
    assert!(found.devices.is_empty());
    assert!(found.notes.iter().any(|n| n.contains("doesn't list it (yet)")), "{:?}", found.notes);
    fake.state().devices.push(wave3("SN1"));
    let _dev = only(scan(&driver, &one));
    assert_eq!(fake.count(&Called::Refresh), 2);
    assert!(scan(&driver, &one).devices.is_empty());
    assert_eq!(fake.count(&Called::Refresh), 2, "listed now: no more refreshes");
}

#[test]
fn a_device_not_wanted_now_is_opened_at_a_later_scan_without_a_new_listing() {
    let fake = Fake::with(vec![wave3("SN1")]);
    let driver = start(&fake);
    let one = [usb(0x0070, 3, Some("SN1"))];
    let found = scan_with(&driver, &one, &|_, _| false);
    assert!(found.devices.is_empty());
    assert_eq!(found.present, ["usb:0fd9:0070:PCIROOT(0)#PCI(1400)#USBROOT(0)-3"]);
    let asked = Mutex::new(Vec::new());
    let found = scan_with(&driver, &one, &|path, ids| {
        asked.lock().unwrap().push((path.to_string(), ids));
        true
    });
    assert_eq!(found.devices.len(), 1);
    assert_eq!(found.devices[0].path, "usb:0fd9:0070:PCIROOT(0)#PCI(1400)#USBROOT(0)-3");
    assert_eq!(found.devices[0].ids, (0x0FD9, 0x0070));
    assert_eq!(*asked.lock().unwrap(), [(found.devices[0].path.clone(), (0x0FD9, 0x0070))]);
    assert_eq!(fake.count(&Called::Refresh), 1);
    // The id is the one Linux gives the same device.
    assert_eq!(found.devices[0].device.info().id, device_id(Model::Wave3, Some("SN1"), "1-2"));
}

#[test]
fn letting_a_device_go_closes_its_handle_and_the_next_scan_lists_again() {
    let (fake, driver, dev) = open_wave3();
    fake.clear();
    drop(dev);
    // A request after the one that let it go: that one is done.
    driver.run(|_| ()).expect("the thread runs");
    assert_eq!(fake.log(), [Called::Close(H)], "closed once, nothing else");
    fake.clear();
    let again = only(scan(&driver, &[usb(0x0070, 3, Some("SN1"))]));
    assert_eq!(fake.log()[0], Called::Refresh);
    assert_eq!(fake.count(&Called::Close(H)), 0);
    assert_eq!(value(again.as_ref(), "gain"), json!(25.0));
}

#[test]
fn stopping_a_device_keeps_its_handle_and_sends_nothing() {
    let (fake, _driver, mut dev) = open_wave3();
    fake.clear();
    dev.stop().expect("stopped");
    dev.start().expect("started");
    assert!(fake.log().is_empty(), "{:?}", fake.log());
    dev.refresh().expect("works on");
    assert!(fake.gets().iter().all(|(h, _, _)| *h == H));
}

#[test]
fn devices_are_told_apart_by_serial_number() {
    let a = usb(0x0070, 3, Some("A"));
    let b = usb(0x0070, 4, Some("B"));
    let listed = [(Model::Wave3, Some("B".to_string())), (Model::Wave3, Some("A".to_string()))];
    assert_eq!(pair(&listed, &[a.clone(), b.clone()]), [Some(1), Some(0)]);
    // Without serial numbers two alike can't be told apart.
    let a0 = usb(0x0070, 3, None);
    let b0 = usb(0x0070, 4, None);
    assert_eq!(pair(&[(Model::Wave3, None), (Model::Wave3, None)], &[a0.clone(), b0]), [None, None]);
    // One of its model needs none, on either side.
    assert_eq!(pair(&[(Model::Wave3, None)], std::slice::from_ref(&a)), [Some(0)]);
    assert_eq!(pair(&[(Model::Wave3, Some("A".into()))], std::slice::from_ref(&a0)), [Some(0)]);
    // Serial numbers that differ are two devices.
    assert_eq!(pair(&[(Model::Wave3, Some("C".into()))], std::slice::from_ref(&a)), [None]);
    // The model counts.
    assert_eq!(pair(&[(Model::Neo, Some("A".into()))], std::slice::from_ref(&a)), [None]);
    // Through a listing: two Wave:3s in the driver's order, each at its place.
    let fake = Fake::with(vec![wave3("B"), wave3("A")]);
    let driver = start(&fake);
    let found = scan(&driver, &[a, b]);
    let mut got: Vec<(String, Option<String>)> =
        found.devices.iter().map(|f| (f.path.clone(), f.device.info().serial.clone())).collect();
    got.sort();
    assert_eq!(
        got,
        [
            ("usb:0fd9:0070:PCIROOT(0)#PCI(1400)#USBROOT(0)-3".to_string(), Some("A".to_string())),
            ("usb:0fd9:0070:PCIROOT(0)#PCI(1400)#USBROOT(0)-4".to_string(), Some("B".to_string())),
        ]
    );
    // Two alike that can't be told apart are left alone.
    let fake = Fake::with(vec![wave3(""), wave3("")]);
    let driver = start(&fake);
    let found = scan(&driver, &[usb(0x0070, 3, None), usb(0x0070, 4, None)]);
    assert!(found.devices.is_empty());
    assert!(found.notes.iter().any(|n| n.contains("can't tell which USB device")), "{:?}", found.notes);
    assert_eq!(fake.count(&Called::Close(H)) + fake.count(&Called::Close(0x12)), 2);
    assert_eq!(fake.calls(), 0);
}

#[test]
fn the_xlr_dock_is_written_back_with_the_length_it_answered() {
    let mut block = vec![0u8; 34];
    block[0..2].copy_from_slice(&[0x00, 0x1E]);
    let fake = Fake::with(vec![plain(0x0FD9, 0x00A6, block)]);
    let driver = start(&fake);
    let mut dev = only(scan(&driver, &[usb(0x00A6, 5, None)]));
    let (_, read, room) = fake.gets()[0];
    assert_eq!((read.length, room), (64, 64), "asked for 64");
    dev.set_option("mute", &json!(true)).expect("muted");
    let (_, call, data) = fake.sets().pop().expect("written");
    assert_eq!((call.length, data.len()), (34, 34));
    assert_eq!(wire_of(&call), [0x21, 0x05, 0x00, 0x00, 0x00, 0x33, 0x22, 0x00]);
    assert_eq!(data[4], 0x01);
}

#[test]
fn the_wave_xlr_ring_goes_out_in_its_block() {
    let fake = Fake::with(vec![plain(0x0FD9, 0x007D, vec![0u8; 34])]);
    let driver = start(&fake);
    let mut dev = only(scan(&driver, &[usb(0x007D, 5, None)]));
    dev.set_option("ring_normal", &json!("#102030")).expect("set");
    let sets = fake.sets();
    assert_eq!(sets.len(), 1);
    let (_, call, data) = &sets[0];
    assert_eq!(wire_of(call), [0x21, 0x05, 0x00, 0x00, 0x00, 0x33, 0x22, 0x00]);
    let mut expected = vec![0u8; 34];
    for led in expected[18..27].chunks_mut(3) {
        led.copy_from_slice(&[0x10, 0x20, 0x30]);
    }
    assert_eq!(*data, expected);
}

#[test]
fn nothing_is_written_when_a_device_opens() {
    for (device, pid) in [
        (wave3("SN1"), 0x0070),
        (neo("NEO1"), 0x0098),
        (plain(0x0FD9, 0x007D, vec![0u8; 34]), 0x007D),
        (plain(0x0FD9, 0x00A6, vec![0u8; 64]), 0x00A6),
        (plain(0x0FD9, 0x006E, G3.to_vec()), 0x006E),
    ] {
        let fake = Fake::with(vec![device]);
        let driver = start(&fake);
        let mut dev = only(scan(&driver, &[usb(pid, 2, None)]));
        dev.refresh().expect("refreshed");
        dev.keepalive().expect("kept alive");
        assert!(fake.sets().is_empty(), "{pid:04X}");
        // The Wave:1's and the XLR Dock's information isn't read, as on Linux.
        if matches!(pid, 0x006E | 0x00A6) {
            assert!(fake.gets().iter().all(|(_, c, _)| c.channel != 0x0A), "{pid:04X}");
        }
    }
}

// ── Sections 3.3 and 7.7: one thread, and the guard ─────────────────────────

#[test]
fn calls_never_overlap_and_all_come_from_one_thread() {
    let fake = Fake::with(vec![wave3("SN1"), neo("NEO1")]);
    let driver = start(&fake);
    let found = scan(&driver, &[usb(0x0070, 3, Some("SN1")), usb(0x0098, 4, Some("NEO1"))]);
    let workers: Vec<_> = found
        .devices
        .into_iter()
        .map(|f| {
            let mut dev = f.device;
            std::thread::spawn(move || {
                for i in 0..20 {
                    dev.refresh().expect("refreshed");
                    dev.set_option("mute", &json!(i % 2 == 0)).expect("set");
                }
            })
        })
        .collect();
    for w in workers {
        w.join().expect("worker");
    }
    let s = fake.state();
    assert!(!s.overlap, "two calls at once");
    assert_eq!(s.threads.len(), 1, "every call from the library's one thread");
    assert!(!s.threads.contains(&std::thread::current().id()));
}

#[test]
fn a_call_that_never_returns_is_hung_and_nothing_is_sent_late() {
    let guard = Duration::from_secs(1);
    let fake = Fake::with(vec![wave3("SN1"), neo("NEO1")]);
    let driver = start_with(&fake, guard);
    let wave_at = usb_on("HUNG-BUS", 0x0070, 3, Some("SN1"));
    let neo_at = usb_on("HUNG-BUS", 0x0098, 4, Some("NEO1"));
    let found = scan(&driver, &[wave_at.clone(), neo_at.clone()]);
    let mut devices: Vec<Box<dyn Device>> = found.devices.into_iter().map(|f| f.device).collect();
    let mut neo_dev = devices.pop().expect("the Neo");
    let mut wave_dev = devices.pop().expect("the Wave:3");
    let release = fake.hang_on((Direction::Get, 0x33, 0x00, 0x00));
    fake.clear();
    let hung = std::thread::spawn(move || {
        let r = wave_dev.refresh();
        (r, wave_dev)
    });
    fake.wait_for_hang();
    // Queued behind the hung call: its caller gives up, and it is never sent.
    assert!(matches!(neo_dev.refresh(), Err(DeviceError::Io(_))));
    let (result, wave_dev) = hung.join().expect("joined");
    assert!(matches!(result, Err(DeviceError::Disconnected)), "{result:?}");
    // While the thread is stuck, nothing waits for it.
    let begun = Instant::now();
    assert!(matches!(neo_dev.refresh(), Err(DeviceError::Io(e)) if e.contains("stuck")));
    assert!(begun.elapsed() < guard / 2);
    // Once the call returns, the others go on; the late request was dropped.
    drop(release);
    wait_for_thread(&driver);
    neo_dev.refresh().expect("the Neo goes on");
    let neo_gets = fake.gets().iter().filter(|(_, c, _)| c.length == 19).count();
    assert_eq!(neo_gets, 1, "only the read after the hang ended");
    // The hung Wave:3 is left alone until it comes back as a new USB device.
    drop(wave_dev);
    let found = scan(&driver, &[wave_at, neo_at]);
    assert!(found.devices.is_empty());
    assert!(found.notes.iter().any(|n| n.contains("Wave:3") && n.contains("unplug it")), "{:?}", found.notes);
}

#[test]
fn the_guard_is_the_timeout_and_three_seconds() {
    assert_eq!(library::TIMEOUT_MS, 1000);
    assert_eq!(GUARD, Duration::from_secs(4));
}

// ── Section 11 of elgato-wave.md, through the Windows link ──────────────────

/// A link to the one device the mock lists, without the gate.
fn bare_link(device: FakeDevice, pid: u16) -> (Fake, LibLink) {
    let fake = Fake::with(vec![device]);
    let driver = start(&fake);
    let list = vec![usb(pid, 2, None)];
    driver.run(move |pool| pool.list_if_due(&list)).unwrap().unwrap();
    let id = driver.run(|pool| pool.offers()).unwrap()[0].id;
    assert!(driver.run(move |pool| pool.take(id)).unwrap());
    fake.clear();
    (fake, LibLink::for_tests(driver, id))
}

/// W11's requests that have a setup, and whether they read.
fn forbidden_requests() -> Vec<(&'static str, Setup, bool)> {
    let s = |request_type, request, value, index, length| Setup { request_type, request, value, index, length };
    vec![
        ("the Wave XLR's save", s(0x21, 0x05, 0x0002, 0x3303, 34), false),
        ("the save in W11's other form", s(0x22, 0x05, 0x0002, 0x3300, 34), false),
        ("a class write with another value", s(0x21, 0x05, 0x0001, 0x3303, 16), false),
        ("a class write to the device with another value", s(0x20, 0x05, 0x0002, 0x3300, 19), false),
        ("another block", s(0xA1, 0x85, 0x0002, 0x3303, 16), true),
        ("block 0001 of a first-generation model", s(0xA1, 0x85, 0x0001, 0x3303, 16), true),
        ("another block, written", s(0x21, 0x05, 0x0005, 0x3303, 16), false),
        ("the information block, written", s(0x21, 0x05, 0x000A, 0x3303, 64), false),
        ("a vendor read to a class model", s(0xC1, 0x01, 0x0000, 0x0303, 16), true),
        ("a vendor write to a class model", s(0x41, 0x01, 0x0000, 0x0303, 16), false),
        ("the Neo chip's raw memory read", s(0xC0, 0x25, 0x0000, 0xC1EB, 1), true),
        ("the Neo chip's raw memory write", s(0x40, 0x24, 0x0000, 0xC1EB, 1), false),
        ("the Neo's flash save", s(0x40, 0x24, 0x0000, 0xC224, 1), false),
        ("the Pro's commit", s(0x41, 0x01, 0x0003, 0x0103, 12), false),
        ("the MK.2 LED block", s(0x41, 0x01, 0x0016, 0x0103, 16), false),
        ("an MK.2 block not described", s(0xC1, 0x01, 0x0017, 0x0203, 16), true),
        ("alternate setting 1 of interface 3", s(0x01, 0x0B, 0x0001, 0x0003, 0), false),
        ("a configuration", s(0x00, 0x09, 0x0001, 0x0000, 0), false),
        ("a feature unit written", s(0x21, 0x01, 0x0200, 0x0603, 2), false),
        ("a request to the firmware update interface 4", s(0x21, 0x01, 0x0000, 0x0004, 6), false),
    ]
}

#[test]
fn section_11_requests_never_reach_the_library() {
    for (device, pid) in [
        (wave3("SN1"), 0x0070),
        (neo("NEO1"), 0x0098),
        (plain(0x0FD9, 0x007D, vec![0u8; 34]), 0x007D),
        (plain(0x0FD9, 0x00A6, vec![0u8; 64]), 0x00A6),
        (plain(0x0FD9, 0x006E, G3.to_vec()), 0x006E),
    ] {
        let (fake, mut link) = bare_link(device, pid);
        for (what, setup, reads) in forbidden_requests() {
            let result = if reads {
                link.read(&setup).map(|_| ())
            } else {
                link.write(&setup, &vec![0u8; usize::from(setup.length)])
            };
            assert!(matches!(result, Err(Fault::Refused(_))), "{pid:04X} {what}: {result:?}");
        }
        assert_eq!(fake.calls(), 0, "{pid:04X}: {:?}", fake.log());
        // A read sent as a write, or a write as a read, isn't sent either.
        assert!(link.write(&wire::class_read(0, 16), &[0; 16]).is_err());
        assert!(link.read(&wire::class_write(16)).is_err());
        assert!(link.write(&wire::class_write(16), &[0; 15]).is_err());
        assert_eq!(fake.calls(), 0);
        // There is no claim and no release: neither reaches the library.
        link.claim().expect("its handle is good");
        link.release();
        assert!(fake.log().is_empty(), "{:?}", fake.log());
    }
}

/// Writes that change `bytes` of a block read through the gate and the Windows
/// link, one at a time: the gate refuses each, so the library sees no set.
fn gate_refuses(device: FakeDevice, pid: u16, model: Model, len: u16, bytes: &[usize]) {
    let (fake, link) = bare_link(device, pid);
    let mut wire = Wire::new(Gate::new(model, Instant::now()), Box::new(link));
    for &at in bytes {
        let mut data = wire.read(&wire::class_read(0x0000, len)).expect("read");
        data[at] ^= 0x01;
        let result = wire.write(&wire::class_write(len), &data, &[(at, 0x01)]);
        assert!(matches!(result, Err(Fault::Refused(_))), "{model:?} byte {at}");
    }
    assert!(fake.sets().is_empty(), "{model:?}");
}

#[test]
fn the_gate_stands_before_the_windows_link() {
    // Phantom power (the Wave XLR's and the XLR Dock's byte 6) and the bytes W11
    // marks unknown, disputed or kept, as on Linux.
    gate_refuses(plain(0x0FD9, 0x007D, vec![0u8; 34]), 0x007D, Model::WaveXlr, 34, &[6, 2, 3, 7, 8, 11, 27, 28, 32]);
    gate_refuses(wave3("SN1"), 0x0070, Model::Wave3, 16, &[2, 3, 6, 13, 14, 15]);
    gate_refuses(plain(0x0FD9, 0x00A6, vec![0u8; 64]), 0x00A6, Model::XlrDock, 64, &[6, 2, 40]);
}
