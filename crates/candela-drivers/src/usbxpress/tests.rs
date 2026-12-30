//! Tests of the way in to Silicon Labs' USBXpress devices: the control requests of
//! `docs/protocols/corsair-axi.md` 3.5 byte for byte (golden packets G11 and G12)
//! and the gate of its section 11; the library's loader against a stand-in for the
//! PC's folders and one for the library (as the Elgato loader's tests do), and the
//! calls of its section 7 ("way 2") in order.

use super::library::{
    self, Ace, Calls, Entry, Export, Header, Held, Loaded, Memory, Rights, Runner, Shelf, Stamp, Text, Unused, Want, same_device,
};
use super::raw::{self, Controls};
use super::*;
use candela_core::DeviceError;
use nusb::transfer::TransferError;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::ThreadId;
use std::time::{Duration, Instant, SystemTime};

// ── Control requests ────────────────────────────────────────────────────────

/// What a stand-in interface was sent: set-up bytes and data.
#[derive(Default)]
struct Record(Vec<([u8; 8], Vec<u8>)>);

impl Controls for Record {
    fn out(&mut self, r: &Request) -> Result<(), TransferError> {
        self.0.push((r.setup(), r.data.to_vec()));
        Ok(())
    }
}

fn hex(s: &str) -> Vec<u8> {
    s.split_whitespace().map(|b| u8::from_str_radix(b, 16).unwrap()).collect()
}

fn sent(chip: Chip) -> Vec<(Vec<u8>, Vec<u8>)> {
    let mut to = Record::default();
    raw::opening(chip, &mut to).unwrap();
    to.0.into_iter().map(|(s, d)| (s.to_vec(), d)).collect()
}

#[test]
fn golden_11_the_serial_bridges_requests_in_their_order() {
    assert_eq!(
        sent(Chip::SerialBridge),
        [
            (hex("41 00 01 00 00 00 00 00"), vec![]),
            (hex("41 03 00 08 00 00 00 00"), vec![]),
            (hex("41 1E 00 00 00 00 04 00"), hex("00 C2 01 00")),
            (hex("41 12 0F 00 00 00 00 00"), vec![]),
        ]
    );
    assert_eq!(Chip::SerialBridge.empty().setup().to_vec(), hex("41 12 0F 00 00 00 00 00"));
    assert!(Chip::SerialBridge.takes_a_baud_rate());
}

#[test]
fn golden_12_the_firmwares_requests_in_their_order() {
    assert_eq!(
        sent(Chip::Firmware),
        [(hex("40 02 02 00 00 00 00 00"), vec![]), (hex("40 02 01 00 00 00 00 00"), vec![])]
    );
    assert_eq!(Chip::Firmware.empty().setup().to_vec(), hex("40 02 01 00 00 00 00 00"));
    assert!(!Chip::Firmware.takes_a_baud_rate());
}

/// Every request the gate lets through is one of the kind's own, exactly: over every
/// request type and request, with the values, indexes and data any source names.
#[test]
fn the_gate_lets_through_the_kinds_own_requests_and_nothing_else() {
    let values = [0x0000, 0x0001, 0x0002, 0x0004, 0x000C, 0x000F, 0x0800, 0x2000, 0x370B, 0xFFFF];
    let datas: [&[u8]; 4] = [&[], &[0x00, 0xC2, 0x01, 0x00], &[0x00, 0xC2, 0x01, 0x01], &[0x03]];
    for chip in [Chip::SerialBridge, Chip::Firmware] {
        let own: HashSet<([u8; 8], Vec<u8>)> = chip.opening().iter().map(|r| (r.setup(), r.data.to_vec())).collect();
        let mut passed = HashSet::new();
        for request_type in 0..=255u8 {
            for request in 0..=255u8 {
                for value in values {
                    for index in [0u16, 1] {
                        for data in datas {
                            if allowed(chip, request_type, request, value, index, data) {
                                let r = Request { request_type, request, value, index, data: &[] };
                                let mut setup = r.setup();
                                setup[6] = u8::try_from(data.len()).unwrap();
                                passed.insert((setup, data.to_vec()));
                            }
                        }
                    }
                }
            }
        }
        assert_eq!(passed, own, "{chip:?}");
    }
}

/// Section 11's rows on control requests, by their bytes.
#[test]
fn section_11s_control_requests_are_refused() {
    let refused = |chip, t, r, v, data: &[u8]| !allowed(chip, t, r, v, 0, data);
    for chip in [Chip::SerialBridge, Chip::Firmware] {
        // The part-number read, and every other use of vendor request FFh.
        for t in [0x40, 0x41, 0xC0, 0xC1] {
            for v in [0x370B, 0x370C, 0x3701, 0x0000, 0xFFFF] {
                assert!(refused(chip, t, 0xFF, v, &[]));
                assert!(refused(chip, t, 0xFF, v, &[0x00]));
            }
        }
    }
    let bridge = Chip::SerialBridge;
    // The UART disabled at the end (not sent), flow control, modem lines, break.
    assert!(refused(bridge, 0x41, 0x00, 0x0000, &[]));
    for request in [0x07, 0x13, 0x05, 0x19, 0x01] {
        assert!(refused(bridge, 0x41, request, 0x0000, &[]));
    }
    // Corsair's driver's other forms (AXi 3.5.1): to the device, enable with
    // FFFFh, the baud divisor, empty with 000Ch.
    assert!(refused(bridge, 0x40, 0x00, 0xFFFF, &[]));
    assert!(refused(bridge, 0x40, 0x01, 0x2000, &[]));
    assert!(refused(bridge, 0x40, 0x12, 0x000C, &[]));
    assert!(refused(bridge, 0x41, 0x12, 0x000C, &[]));
    // Another baud rate.
    assert!(refused(bridge, 0x41, 0x1E, 0x0000, &[0x80, 0x25, 0x00, 0x00]));
    let firmware = Chip::Firmware;
    // Not clear to send, request 00h with FFFFh, and the baud rate (AXi 3.5.2).
    assert!(refused(firmware, 0x40, 0x02, 0x0004, &[]));
    assert!(refused(firmware, 0x40, 0x00, 0xFFFF, &[]));
    assert!(refused(firmware, 0x41, 0x1E, 0x0000, &[0x00, 0xC2, 0x01, 0x00]));
    // Each kind's requests are refused to the other.
    assert!(refused(firmware, 0x41, 0x00, 0x0001, &[]));
    assert!(refused(bridge, 0x40, 0x02, 0x0002, &[]));
}

/// A request the gate refuses never reaches the device.
#[test]
fn a_refused_request_is_never_sent() {
    let mut to = Record::default();
    for chip in [Chip::SerialBridge, Chip::Firmware] {
        for r in [
            Request { request_type: 0xC0, request: 0xFF, value: 0x370B, index: 0, data: &[] },
            Request { request_type: 0x40, request: 0x02, value: 0x0004, index: 0, data: &[] },
            Request { request_type: 0x41, request: 0x00, value: 0x0000, index: 0, data: &[] },
        ] {
            assert!(matches!(raw::control(chip, &mut to, &r), Err(DeviceError::Protocol(_))));
        }
    }
    assert!(to.0.is_empty());
}

/// The raw way's source sends control requests in one place only, never clears a
/// halt (a request of its own), and never detaches a driver.
#[test]
fn the_raw_way_sends_control_requests_in_one_place_only() {
    let src = include_str!("raw.rs");
    let code: Vec<&str> = src.lines().filter(|l| !l.trim_start().starts_with("//")).collect();
    let code = code.join("\n");
    assert_eq!(code.matches(".control_out(").count(), 1);
    assert_eq!(code.matches("to.out(").count(), 1);
    for bad in ["control_in(", "clear_halt(", "detach", "reset(", "set_configuration", "set_alt_setting"] {
        assert!(!code.contains(bad), "{bad}");
    }
}

#[test]
fn what_went_wrong_on_raw_usb_is_said_in_words() {
    use nusb::ErrorKind;
    let said = |kind, os| raw::describe(kind, os, "code");
    assert_eq!(said(ErrorKind::Busy, None), raw::IN_USE);
    assert!(said(ErrorKind::Unsupported, None).contains("WinUSB"));
    assert!(said(ErrorKind::Disconnected, None).contains("unplugged"));
    if cfg!(windows) {
        assert_eq!(said(ErrorKind::PermissionDenied, None), raw::IN_USE);
    } else {
        assert!(said(ErrorKind::PermissionDenied, None).contains("udev"));
    }
}

// ── The library: a stand-in ─────────────────────────────────────────────────

/// A call to the stand-in library (also for the Asetek coolers' tests).
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Called {
    Find(String),
    Count,
    Text(u32, u32),
    Open(u32),
    Close(usize),
    Read(usize, usize),
    Write(usize, Vec<u8>),
    Flush(usize, u8, u8),
    Timeouts(u32, u32),
    Baud(usize, u32),
    LibraryVersion,
    DriverVersion,
}

#[derive(Clone)]
pub(crate) struct FakeDevice {
    pub(crate) vid: &'static str,
    pub(crate) pid: &'static str,
    pub(crate) link: &'static str,
    pub(crate) serial: &'static str,
}

pub(crate) struct FakeState {
    lacks: HashSet<Export>,
    library: (u32, u32),
    driver: (u32, u32),
    pub(crate) devices: Vec<FakeDevice>,
    /// What each read gives.
    pub(crate) answers: Vec<Vec<u8>>,
    /// The lists the next counts find, one each, before `devices` again.
    lists: Vec<Vec<FakeDevice>>,
    /// The next read takes this long.
    pub(crate) stall: Option<Duration>,
    /// The next open takes this long.
    pub(crate) open_stall: Option<Duration>,
    /// A device opened once can't be opened again until it is closed (as Corsair's
    /// driver is assumed to behave, `corsair-axi.md` section 12).
    pub(crate) one_open: bool,
    /// The handles open now.
    pub(crate) opened: HashSet<usize>,
    /// Reads that get an answer say "read timed out" (0x0D) with it, as the library does
    /// when fewer bytes came than were asked for.
    pub(crate) short: bool,
    pub(crate) log: Vec<Called>,
    /// When each write came.
    pub(crate) written_at: Vec<Instant>,
    threads: HashSet<ThreadId>,
}

#[derive(Clone)]
pub(crate) struct Fake(Arc<Mutex<FakeState>>);

impl Default for Fake {
    fn default() -> Self {
        Fake(Arc::new(Mutex::new(FakeState {
            lacks: HashSet::new(),
            library: (0x0003_0005, 0),
            driver: (0x0003_0003, 0),
            devices: vec![
                FakeDevice { vid: "1B1C", pid: "1C02", link: r"\\?\usb#vid_1b1c&pid_1c02#a1#{ae18aa60-7f6a-11d4-97dd-00010229b959}", serial: "A1" },
                FakeDevice { vid: "1B1C", pid: "1C11", link: r"\\?\usb#vid_1b1c&pid_1c11#b2#{ae18aa60-7f6a-11d4-97dd-00010229b959}", serial: "B2" },
            ],
            answers: Vec::new(),
            lists: Vec::new(),
            stall: None,
            open_stall: None,
            one_open: false,
            opened: HashSet::new(),
            short: false,
            log: Vec::new(),
            written_at: Vec::new(),
            threads: HashSet::new(),
        })))
    }
}

impl Fake {
    pub(crate) fn state(&self) -> MutexGuard<'_, FakeState> {
        self.0.lock().unwrap()
    }
    pub(crate) fn log(&self) -> Vec<Called> {
        self.state().log.clone()
    }
    fn called(&mut self, c: Called) -> MutexGuard<'_, FakeState> {
        let mut s = self.0.lock().unwrap();
        s.threads.insert(std::thread::current().id());
        s.log.push(c);
        s
    }
}

impl Calls for Fake {
    fn find(&mut self, export: Export) -> bool {
        let s = self.called(Called::Find(export.name().to_string_lossy().into_owned()));
        !s.lacks.contains(&export)
    }
    fn count(&mut self, n: &mut u32) -> u32 {
        let mut s = self.called(Called::Count);
        if !s.lists.is_empty() {
            s.devices = s.lists.remove(0);
        }
        *n = u32::try_from(s.devices.len()).unwrap();
        0
    }
    fn product_string(&mut self, index: u32, text: Text, room: &mut [u8; 256]) -> u32 {
        let s = self.called(Called::Text(index, text as u32));
        let Some(d) = s.devices.get(index as usize) else { return 0xFF };
        let t = match text {
            Text::Serial => d.serial,
            Text::Link => d.link,
            Text::Vid => d.vid,
            Text::Pid => d.pid,
        };
        room[..t.len()].copy_from_slice(t.as_bytes());
        0
    }
    fn open(&mut self, index: u32, handle: &mut usize) -> u32 {
        let stall = self.called(Called::Open(index)).open_stall.take();
        if let Some(d) = stall {
            std::thread::sleep(d);
        }
        let mut s = self.0.lock().unwrap();
        let h = 0x100 + index as usize;
        if s.one_open && s.opened.contains(&h) {
            return 0x04;
        }
        s.opened.insert(h);
        *handle = h;
        0
    }
    fn close(&mut self, handle: usize) -> u32 {
        self.called(Called::Close(handle)).opened.remove(&handle);
        0
    }
    fn read(&mut self, handle: usize, buf: &mut [u8], got: &mut u32) -> u32 {
        let stall = self.called(Called::Read(handle, buf.len())).stall.take();
        if let Some(d) = stall {
            std::thread::sleep(d);
        }
        let mut s = self.0.lock().unwrap();
        if s.answers.is_empty() {
            *got = 0;
            return 0x0D;
        }
        let a = s.answers.remove(0);
        // At most what was asked for; the rest is emptied with the next flush.
        let n = a.len().min(buf.len());
        buf[..n].copy_from_slice(&a[..n]);
        *got = u32::try_from(n).unwrap();
        if s.short { 0x0D } else { 0 }
    }
    fn write(&mut self, handle: usize, data: &[u8], sent: &mut u32) -> u32 {
        self.called(Called::Write(handle, data.to_vec())).written_at.push(Instant::now());
        *sent = u32::try_from(data.len()).unwrap();
        0
    }
    fn flush(&mut self, handle: usize, transmit: u8, receive: u8) -> u32 {
        drop(self.called(Called::Flush(handle, transmit, receive)));
        0
    }
    fn timeouts(&mut self, read_ms: u32, write_ms: u32) -> u32 {
        drop(self.called(Called::Timeouts(read_ms, write_ms)));
        0
    }
    fn baud(&mut self, handle: usize, baud: u32) -> u32 {
        drop(self.called(Called::Baud(handle, baud)));
        0
    }
    fn library_version(&mut self, high: &mut u32, low: &mut u32) -> u32 {
        let s = self.called(Called::LibraryVersion);
        (*high, *low) = s.library;
        0
    }
    fn driver_version(&mut self, high: &mut u32, low: &mut u32) -> u32 {
        let s = self.called(Called::DriverVersion);
        (*high, *low) = s.driver;
        0
    }
}

/// The PC's folders: a tree of entries with who may change them.
#[derive(Clone)]
struct Tree {
    roots: Vec<PathBuf>,
    entries: BTreeMap<PathBuf, (Entry, Rights)>,
    library: Fake,
    loads: Arc<Mutex<Vec<PathBuf>>>,
    /// Why Windows doesn't load the file, if it doesn't.
    fails: Option<&'static str>,
    /// The library of a copy, where it isn't [`Tree::library`].
    libraries: HashMap<PathBuf, Fake>,
    /// Where an open file says it is, where that isn't its path (it was swapped).
    moved: HashMap<PathBuf, PathBuf>,
    /// What an open file's handle says of who may change it, where that isn't what
    /// its path says.
    handle_rights: HashMap<PathBuf, Rights>,
    /// What a file's header says, where it isn't a 64-bit x86 library's.
    headers: HashMap<PathBuf, Header>,
    /// A file's size and change time, where the test gives one (a copy without one
    /// isn't remembered).
    stamps: HashMap<PathBuf, Stamp>,
    /// What the loader remembers, shared by the clones of a tree.
    memory: Arc<Mutex<Memory>>,
    /// The files held open now, and how many were held at each load.
    open: Arc<Mutex<usize>>,
    open_at_load: Arc<Mutex<Vec<usize>>>,
    /// How many folders were listed.
    listings: Arc<Mutex<usize>>,
}

/// A file a [`Tree`] holds open.
struct TreeHeld {
    path: PathBuf,
    rights: Rights,
    header: Header,
    open: Arc<Mutex<usize>>,
}

impl Held for TreeHeld {
    fn path(&self) -> Result<PathBuf, String> {
        Ok(self.path.clone())
    }
    fn rights(&self) -> Result<Rights, String> {
        Ok(self.rights.clone())
    }
    fn header(&self) -> Result<Header, String> {
        Ok(self.header)
    }
}

impl Drop for TreeHeld {
    fn drop(&mut self) {
        *self.open.lock().unwrap() -= 1;
    }
}

const ADMINS: &str = "S-1-5-32-544";
const SYSTEM: &str = "S-1-5-18";
const INSTALLER: &str = "S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464";
const USERS: &str = "S-1-5-32-545";
const AUTHENTICATED: &str = "S-1-5-11";
/// Read and run.
const READ: u32 = 0x0012_00A9;

fn allow(sid: &str, mask: u32) -> Ace {
    Ace::Allow { sid: sid.into(), mask, inherit_only: false }
}

/// What a folder under Program Files has: the trusted ones may do everything, the
/// users read, and what is made inside gets more (passed on only).
fn usual() -> Rights {
    Rights {
        owner: INSTALLER.into(),
        dacl: Some(vec![
            allow(INSTALLER, 0x001F_01FF),
            allow(SYSTEM, 0x001F_01FF),
            allow(ADMINS, 0x001F_01FF),
            allow(USERS, READ),
            Ace::Allow { sid: "S-1-3-0".into(), mask: 0x1000_0000, inherit_only: true },
            Ace::Deny,
        ]),
    }
}

/// The root of the drive: authenticated users may make new folders in it.
fn drive() -> Rights {
    let mut r = usual();
    r.dacl.as_mut().unwrap().push(allow(AUTHENTICATED, 0x0004));
    r.dacl.as_mut().unwrap().push(Ace::Allow { sid: AUTHENTICATED.into(), mask: 0x0013_01BF, inherit_only: true });
    r
}

/// The pretend drive's root: a full path on the system the tests run on.
const DRIVE: &str = if cfg!(windows) { r"C:\" } else { "/" };

/// A pretend path written with `/`, built from its parts: below [`DRIVE`] where it
/// starts with `/`, else relative.
fn p(s: &str) -> PathBuf {
    let mut path = if s.starts_with('/') { PathBuf::from(DRIVE) } else { PathBuf::new() };
    path.extend(s.split('/').filter(|part| !part.is_empty()));
    path
}

/// A pretend path as the loader's texts show it.
fn shown(s: &str) -> String {
    p(s).display().to_string()
}

/// What a 64-bit x86 library's header says.
const LIBRARY: Header = Header { machine: library::X86_64, magic: library::PE32_PLUS, flags: library::IS_LIBRARY };

impl Tree {
    /// `/pf/Corsair/iCUE/driver/siusbxp/SiUSBXp.dll` with the usual rights.
    fn new() -> Self {
        let mut t = Tree {
            roots: vec![p("/pf/Corsair/iCUE"), p("/pf/Corsair/iCUE5")],
            entries: BTreeMap::new(),
            library: Fake::default(),
            loads: Arc::default(),
            fails: None,
            libraries: HashMap::new(),
            moved: HashMap::new(),
            handle_rights: HashMap::new(),
            headers: HashMap::new(),
            stamps: HashMap::new(),
            memory: Arc::default(),
            open: Arc::default(),
            open_at_load: Arc::default(),
            listings: Arc::default(),
        };
        t.folder("/", drive());
        for f in ["/pf", "/pf/Corsair", "/pf/Corsair/iCUE", "/pf/Corsair/iCUE/driver", "/pf/Corsair/iCUE/driver/siusbxp"] {
            t.folder(f, usual());
        }
        t.file("/pf/Corsair/iCUE/driver/siusbxp/SiUSBXp.dll");
        t
    }
    fn folder(&mut self, path: &str, rights: Rights) {
        self.entries.insert(p(path), (Entry::Folder, rights));
    }
    fn file(&mut self, path: &str) {
        self.entries.insert(p(path), (Entry::File, usual()));
    }
    fn rights_of(&mut self, path: &str) -> &mut Rights {
        &mut self.entries.get_mut(&p(path)).unwrap().1
    }
    fn loads(&self) -> Vec<PathBuf> {
        self.loads.lock().unwrap().clone()
    }
}

impl Shelf for Tree {
    fn roots(&self) -> Vec<PathBuf> {
        self.roots.clone()
    }
    fn entry(&self, path: &Path) -> Entry {
        self.entries.get(path).map_or(Entry::Missing, |e| e.0)
    }
    fn children(&self, folder: &Path) -> Vec<(PathBuf, Entry)> {
        *self.listings.lock().unwrap() += 1;
        // Out of order on purpose: the loader sorts.
        let mut c: Vec<(PathBuf, Entry)> =
            self.entries.iter().filter(|(k, _)| k.parent() == Some(folder)).map(|(k, e)| (k.clone(), e.0)).collect();
        c.reverse();
        c
    }
    fn rights(&self, path: &Path) -> Result<Rights, String> {
        self.entries.get(path).map(|e| e.1.clone()).ok_or_else(|| "not there".into())
    }
    fn hold(&self, path: &Path) -> Result<Box<dyn Held>, String> {
        let Some((Entry::File, rights)) = self.entries.get(path) else {
            return Err("not a file".into());
        };
        *self.open.lock().unwrap() += 1;
        Ok(Box::new(TreeHeld {
            path: self.moved.get(path).cloned().unwrap_or_else(|| path.to_path_buf()),
            rights: self.handle_rights.get(path).cloned().unwrap_or_else(|| rights.clone()),
            header: self.headers.get(path).copied().unwrap_or(LIBRARY),
            open: Arc::clone(&self.open),
        }))
    }
    fn load(&self, path: &Path, held: &dyn Held) -> Result<Box<dyn Calls>, String> {
        assert!(same(&held.path().unwrap(), path), "the handle is the library's");
        self.loads.lock().unwrap().push(path.to_path_buf());
        self.open_at_load.lock().unwrap().push(*self.open.lock().unwrap());
        match self.fails {
            Some(why) => Err(why.into()),
            None => Ok(Box::new(self.libraries.get(path).cloned().unwrap_or_else(|| self.library.clone()))),
        }
    }
    fn stamp(&self, path: &Path) -> Option<Stamp> {
        self.stamps.get(path).copied()
    }
    fn memory(&self) -> &Mutex<Memory> {
        &self.memory
    }
}

fn same(a: &Path, b: &Path) -> bool {
    library::same_path(a, b)
}

fn refused(t: &Tree) -> String {
    match library::load_from(t) {
        Loaded::Refused(why) => why,
        other => panic!("not refused: {:?}", other.why()),
    }
}

fn unusable(t: &Tree) -> String {
    match library::load_from(t) {
        Loaded::Unusable(why) => why,
        other => panic!("not unusable: {:?}", other.why()),
    }
}

// ── The loader ──────────────────────────────────────────────────────────────

#[test]
fn a_library_in_folders_only_the_trusted_can_change_is_loaded() {
    let t = Tree::new();
    let Loaded::Ready(_) = library::load_from(&t) else { panic!("not loaded") };
    assert_eq!(t.loads(), [p("/pf/Corsair/iCUE/driver/siusbxp/SiUSBXp.dll")]);
    let log = t.library.log();
    let finds: Vec<String> =
        log.iter().filter_map(|c| if let Called::Find(n) = c { Some(n.clone()) } else { None }).collect();
    assert_eq!(finds, Export::ALL.map(|e| e.name().to_string_lossy().into_owned()));
    assert_eq!(&log[finds.len()..], [Called::LibraryVersion, Called::DriverVersion]);
}

#[test]
fn the_library_is_looked_for_only_below_the_icue_folders_and_not_too_deep() {
    let mut t = Tree::new();
    t.entries.clear();
    t.folder("/", drive());
    for f in ["/pf", "/pf/Corsair", "/pf/Corsair/iCUE", "/pf/Corsair/iCUE/a", "/pf/Corsair/iCUE/a/b", "/pf/Corsair/iCUE/a/b/c", "/pf/Corsair/iCUE/a/b/c/d"] {
        t.folder(f, usual());
    }
    // Too deep, through a link, by another name, beside the iCUE folders.
    t.file("/pf/Corsair/iCUE/a/b/c/d/SiUSBXp.dll");
    t.entries.insert(p("/pf/Corsair/iCUE/link"), (Entry::Link, usual()));
    t.file("/pf/Corsair/iCUE/link/SiUSBXp.dll");
    t.file("/pf/Corsair/iCUE/a/SiUSBXp.dll.bak");
    t.file("/pf/Corsair/SiUSBXp.dll");
    t.file("/pf/SiUSBXp.dll");
    assert!(matches!(library::load_from(&t), Loaded::Missing));
    assert!(t.loads().is_empty());
    // Three folders down, in any case of the name: found, level by level.
    t.file("/pf/Corsair/iCUE/a/b/c/siusbxp.DLL");
    t.file("/pf/Corsair/iCUE/a/b/SiUSBXp.dll");
    assert_eq!(library::find(&t), [p("/pf/Corsair/iCUE/a/b/SiUSBXp.dll"), p("/pf/Corsair/iCUE/a/b/c/siusbxp.DLL")]);
    // A copy Windows made for a second install is iCUE's too, in any case, by name
    // and not by the names' bytes; another name isn't.
    for f in ["/pf/Corsair/iCUE (1)", "/pf/Corsair/ICUE (12)", "/pf/Corsair/iCUE (x)", "/pf/Corsair/iCUE Old", "/pf/Corsair/iCUE(1)", "/pf/Corsair/iCUE (1234)", "/pf/Corsair/iCUE ()"] {
        t.folder(f, usual());
        t.file(&format!("{f}/SiUSBXp.dll"));
    }
    t.entries.insert(p("/pf/Corsair/iCUE (2)"), (Entry::Link, usual()));
    t.file("/pf/Corsair/iCUE (2)/SiUSBXp.dll");
    assert_eq!(
        library::find(&t),
        [
            p("/pf/Corsair/iCUE/a/b/SiUSBXp.dll"),
            p("/pf/Corsair/iCUE/a/b/c/siusbxp.DLL"),
            p("/pf/Corsair/iCUE (1)/SiUSBXp.dll"),
            p("/pf/Corsair/ICUE (12)/SiUSBXp.dll"),
        ]
    );
    // A relative root is never looked in.
    t.roots = vec![p("Corsair/iCUE")];
    t.entries.insert(p("Corsair/iCUE"), (Entry::Folder, usual()));
    t.file("Corsair/iCUE/SiUSBXp.dll");
    assert!(library::find(&t).is_empty());
    assert_eq!(library::DEPTH, 3);
}

#[test]
fn a_library_in_a_folder_a_user_can_change_isnt_loaded() {
    // The library's folder: a user may put a file in it.
    let mut t = Tree::new();
    t.rights_of("/pf/Corsair/iCUE/driver/siusbxp").dacl.as_mut().unwrap().push(allow(USERS, 0x0002));
    let why = refused(&t);
    assert!(why.contains("siusbxp can be changed by Users (S-1-5-32-545)"), "{why}");
    assert!(t.loads().is_empty());
    // The file itself: anyone may write it.
    let mut t = Tree::new();
    t.rights_of("/pf/Corsair/iCUE/driver/siusbxp/SiUSBXp.dll").dacl.as_mut().unwrap().push(allow("S-1-1-0", 0x0006));
    assert!(refused(&t).contains("Everyone"));
    // A folder above: a user may delete what is in it.
    let mut t = Tree::new();
    t.rights_of("/pf/Corsair").dacl.as_mut().unwrap().push(allow(AUTHENTICATED, 0x0040));
    assert!(refused(&t).contains(&format!("{} can be changed by Authenticated Users", shown("/pf/Corsair"))));
    // ... or change who may.
    let mut t = Tree::new();
    t.rights_of("/pf").dacl.as_mut().unwrap().push(allow("S-1-5-21-1-2-3-1001", 0x0004_0000));
    assert!(refused(&t).contains("S-1-5-21-1-2-3-1001"));
    // Owned by a user, or without an access list at all.
    let mut t = Tree::new();
    t.rights_of("/pf/Corsair/iCUE").owner = "S-1-5-21-1-2-3-1001".into();
    assert!(refused(&t).contains("its owner S-1-5-21-1-2-3-1001"));
    let mut t = Tree::new();
    t.rights_of("/pf/Corsair/iCUE/driver").dacl = None;
    assert!(refused(&t).contains("everyone"));
    // An entry of a kind the check doesn't read.
    let mut t = Tree::new();
    t.rights_of("/pf/Corsair/iCUE/driver").dacl.as_mut().unwrap().push(Ace::Other { kind: 0x09, inherit_only: false });
    assert!(refused(&t).contains("09"));
    // A link on the way.
    let mut t = Tree::new();
    t.entries.get_mut(&p("/pf/Corsair")).unwrap().0 = Entry::Link;
    assert!(refused(&t).contains(&format!("{} is a link", shown("/pf/Corsair"))));
    assert!(library::guarded(&t, &p("/pf/Corsair/iCUE/driver/siusbxp/SiUSBXp.dll")).unwrap_err().contains("is a link"));
    // The file itself a link.
    let mut t = Tree::new();
    t.entries.get_mut(&p("/pf/Corsair/iCUE/driver/siusbxp/SiUSBXp.dll")).unwrap().0 = Entry::Link;
    assert!(matches!(library::load_from(&t), Loaded::Missing), "a link isn't even found");
    let held = library::checked(&t, &p("/pf/Corsair/iCUE/driver/siusbxp/SiUSBXp.dll"));
    assert!(matches!(held, Err(Unused::Refused(w)) if w.contains("SiUSBXp.dll is a link")));
    // What doesn't count: new folders in the drive's root, rights only passed on, a
    // new file in a folder above, reading.
    let mut t = Tree::new();
    t.rights_of("/pf/Corsair").dacl.as_mut().unwrap().push(allow(USERS, 0x0002 | 0x0004 | READ));
    t.rights_of("/pf/Corsair/iCUE/driver/siusbxp").dacl.as_mut().unwrap().push(Ace::Allow {
        sid: USERS.into(),
        mask: 0x1000_0000,
        inherit_only: true,
    });
    t.rights_of("/pf/Corsair/iCUE/driver/siusbxp").dacl.as_mut().unwrap().push(Ace::Other { kind: 0x09, inherit_only: true });
    assert!(matches!(library::load_from(&t), Loaded::Ready(_)));
}

/// A path that changed between the search and the check isn't taken; a file Windows
/// doesn't load is said with its path. Both are looked at again at the next search,
/// a library that isn't usable is not.
#[test]
fn a_library_that_changed_or_doesnt_load_isnt_used() {
    let mut t = Tree::new();
    let gone = p("/pf/Corsair/iCUE/driver/siusbxp/Gone.dll");
    let refusal = |r: Result<Vec<Box<dyn Held>>, Unused>| match r {
        Err(Unused::Refused(why)) => why,
        Err(other) => panic!("{other:?}"),
        Ok(_) => panic!("passed"),
    };
    assert!(refusal(library::checked(&t, &gone)).contains("Gone.dll isn't what it was"));
    t.file("/pf/Corsair/iCUE/driver/now-a-file");
    let under = p("/pf/Corsair/iCUE/driver/now-a-file/SiUSBXp.dll");
    t.file("/pf/Corsair/iCUE/driver/now-a-file/SiUSBXp.dll");
    assert!(library::guarded(&t, &under).unwrap_err().contains("now-a-file isn't what it was"));
    let mut t = Tree::new();
    t.fails = Some("the file is damaged");
    let loaded = library::load_from(&t);
    let Loaded::Failed(why) = &loaded else { panic!("not failed: {:?}", loaded.why()) };
    assert_eq!(*why, format!("{} didn't load: the file is damaged", shown("/pf/Corsair/iCUE/driver/siusbxp/SiUSBXp.dll")));
    assert_eq!(*t.open.lock().unwrap(), 0, "no handle stays open");
    assert!(loaded.again());
    assert!(Loaded::Missing.again() && Loaded::Refused(String::new()).again());
    assert!(!Loaded::Unusable(String::new()).again());
}

#[test]
fn the_next_copy_is_taken_when_the_first_is_refused() {
    let mut t = Tree::new();
    t.folder("/pf/Corsair/iCUE5", usual());
    t.file("/pf/Corsair/iCUE5/SiUSBXp.dll");
    t.rights_of("/pf/Corsair/iCUE/driver/siusbxp").dacl.as_mut().unwrap().push(allow(USERS, 0x0002));
    assert!(matches!(library::load_from(&t), Loaded::Ready(_)));
    assert_eq!(t.loads(), [p("/pf/Corsair/iCUE5/SiUSBXp.dll")]);
}

/// What a user may hold on each object for the library to be refused, each right
/// alone; and rights that don't count.
#[test]
fn each_right_that_could_change_it_refuses_on_its_own() {
    const DELETE: u32 = 0x0001_0000;
    const WRITE_DAC: u32 = 0x0004_0000;
    const WRITE_OWNER: u32 = 0x0008_0000;
    const GENERIC_ALL: u32 = 0x1000_0000;
    const GENERIC_WRITE: u32 = 0x4000_0000;
    const WRITE_DATA: u32 = 0x0002;
    const APPEND_DATA: u32 = 0x0004;
    const WRITE_EA: u32 = 0x0010;
    const DELETE_CHILD: u32 = 0x0040;
    const WRITE_ATTRIBUTES: u32 = 0x0100;
    let above = [DELETE, WRITE_DAC, WRITE_OWNER, GENERIC_ALL, DELETE_CHILD];
    let written = [GENERIC_WRITE, WRITE_DATA, APPEND_DATA, WRITE_EA, WRITE_ATTRIBUTES];
    let folder: Vec<u32> = above.iter().chain(&written).copied().collect();
    let file: Vec<u32> = [DELETE, WRITE_DAC, WRITE_OWNER, GENERIC_ALL].iter().chain(&written).copied().collect();
    let cases: [(&str, &[u32]); 3] = [
        ("/pf/Corsair", &above),
        ("/pf/Corsair/iCUE/driver/siusbxp", &folder),
        ("/pf/Corsair/iCUE/driver/siusbxp/SiUSBXp.dll", &file),
    ];
    for (path, rights) in cases {
        for &right in rights {
            let mut t = Tree::new();
            t.rights_of(path).dacl.as_mut().unwrap().push(allow(USERS, right));
            let why = refused(&t);
            assert!(why.contains(&format!("{} can be changed by Users", shown(path))), "{path} {right:08X}: {why}");
            assert!(t.loads().is_empty());
        }
    }
    // What doesn't count: reading, and above the library's folder a new file or
    // folder, the attributes and the extended attributes.
    let mut t = Tree::new();
    t.rights_of("/pf/Corsair/iCUE/driver/siusbxp/SiUSBXp.dll").dacl.as_mut().unwrap().push(allow(USERS, READ));
    t.rights_of("/pf/Corsair/iCUE/driver/siusbxp").dacl.as_mut().unwrap().push(allow(USERS, READ));
    t.rights_of("/pf/Corsair").dacl.as_mut().unwrap().push(allow(USERS, READ | WRITE_DATA | APPEND_DATA | WRITE_EA | WRITE_ATTRIBUTES));
    assert!(matches!(library::load_from(&t), Loaded::Ready(_)));
}

/// Check 5 goes by the handle: the file that was checked is the file that is
/// loaded. One whose open handle says it is elsewhere isn't taken; who may change it
/// is read through the handle; the handles stay open until the load has returned.
#[test]
fn the_file_that_was_checked_is_the_file_that_is_loaded() {
    let file = p("/pf/Corsair/iCUE/driver/siusbxp/SiUSBXp.dll");
    let mut t = Tree::new();
    t.moved.insert(file.clone(), p("/Users/x/Downloads/SiUSBXp.dll"));
    assert!(refused(&t).contains("SiUSBXp.dll isn't what it was"));
    assert!(t.loads().is_empty());
    // The same path in another case is the same file.
    let mut t = Tree::new();
    t.moved.insert(file.clone(), p("/PF/corsair/ICUE/Driver/SIUSBXP/siusbxp.DLL"));
    assert!(matches!(library::load_from(&t), Loaded::Ready(_)));
    // Its path's rights are fine, its handle's aren't: refused.
    let mut t = Tree::new();
    let mut by_handle = usual();
    by_handle.dacl.as_mut().unwrap().push(allow(USERS, 0x0002));
    t.handle_rights.insert(file.clone(), by_handle);
    assert!(refused(&t).contains("SiUSBXp.dll can be changed by Users"));
    // Held while it loads, with the other library of its folder; let go after.
    let mut t = Tree::new();
    t.file("/pf/Corsair/iCUE/driver/siusbxp/SiLib.dll");
    assert!(matches!(library::load_from(&t), Loaded::Ready(_)));
    assert_eq!(*t.open_at_load.lock().unwrap(), [2]);
    assert_eq!(*t.open.lock().unwrap(), 0);
}

/// Check 5: Windows looks in the library's folder first for what it needs in turn,
/// by any name, so every other file there must pass the same check, the reason
/// naming it; the folders in it don't count.
#[test]
fn every_other_library_in_its_folder_passes_the_same_check() {
    let mut t = Tree::new();
    t.file("/pf/Corsair/iCUE/driver/siusbxp/helper.DLL");
    t.rights_of("/pf/Corsair/iCUE/driver/siusbxp/helper.DLL").dacl.as_mut().unwrap().push(allow(USERS, 0x0002));
    let why = refused(&t);
    assert!(why.contains("helper.DLL can be changed by Users"), "{why}");
    assert!(t.loads().is_empty());
    let mut t = Tree::new();
    t.entries.insert(p("/pf/Corsair/iCUE/driver/siusbxp/version.dll"), (Entry::Link, usual()));
    assert!(refused(&t).contains("version.dll is a link"));
    let mut t = Tree::new();
    t.file("/pf/Corsair/iCUE/driver/siusbxp/readme.txt");
    t.rights_of("/pf/Corsair/iCUE/driver/siusbxp/readme.txt").dacl.as_mut().unwrap().push(allow(USERS, 0x0002));
    let why = refused(&t);
    assert!(why.contains(&format!("{} can be changed by Users", shown("/pf/Corsair/iCUE/driver/siusbxp/readme.txt"))), "{why}");
    assert!(t.loads().is_empty());
    // A folder in it, even one a user may change, isn't looked at.
    let mut t = Tree::new();
    let mut open = usual();
    open.dacl.as_mut().unwrap().push(allow(USERS, 0x0002));
    t.folder("/pf/Corsair/iCUE/driver/siusbxp/x64", open);
    assert!(matches!(library::load_from(&t), Loaded::Ready(_)));
}

/// Check 5: a file that isn't a 64-bit library by its headers isn't loaded: the
/// optional header of a 32-bit image, a program's flags.
#[test]
fn a_file_whose_headers_dont_say_a_64_bit_library_isnt_loaded() {
    let file = p("/pf/Corsair/iCUE/driver/siusbxp/SiUSBXp.dll");
    let mut t = Tree::new();
    t.headers.insert(file.clone(), Header { magic: 0x010B, ..LIBRARY });
    assert_eq!(unusable(&t), format!("{} isn't a 64-bit x86 library (its optional header says 010B)", file.display()));
    let mut t = Tree::new();
    t.headers.insert(file.clone(), Header { flags: 0x0022, ..LIBRARY });
    assert_eq!(unusable(&t), format!("{} isn't a library: its header says a program", file.display()));
    assert!(t.loads().is_empty());
    // A library's flags among others: loaded.
    let mut t = Tree::new();
    t.headers.insert(file, Header { flags: 0x2022, ..LIBRARY });
    assert!(matches!(library::load_from(&t), Loaded::Ready(_)));
}

/// A refused copy is said when it is refused, also when a later copy loads: once per
/// path in a run of the service.
#[test]
fn a_refused_copy_is_said_once_even_when_a_later_one_loads() {
    let mut t = Tree::new();
    t.folder("/pf/Corsair/iCUE5", usual());
    t.file("/pf/Corsair/iCUE5/SiUSBXp.dll");
    t.rights_of("/pf/Corsair/iCUE/driver/siusbxp").dacl.as_mut().unwrap().push(allow(USERS, 0x0002));
    let said = || t.memory.lock().unwrap().said.iter().cloned().collect::<Vec<_>>();
    assert!(matches!(library::load_from(&t), Loaded::Ready(_)));
    assert_eq!(said(), [p("/pf/Corsair/iCUE/driver/siusbxp/SiUSBXp.dll")]);
    assert!(matches!(library::load_from(&t), Loaded::Ready(_)));
    assert_eq!(said(), [p("/pf/Corsair/iCUE/driver/siusbxp/SiUSBXp.dll")]);
    // A copy that isn't refused isn't in it.
    let t = Tree::new();
    assert!(matches!(library::load_from(&t), Loaded::Ready(_)));
    assert!(t.memory.lock().unwrap().said.is_empty());
}

/// An unusable copy is remembered by its path, size and change time: not opened
/// again until one of them changes. One that is refused or didn't load is.
#[test]
fn an_unusable_copy_isnt_looked_at_again_while_it_stays_the_same() {
    let file = p("/pf/Corsair/iCUE/driver/siusbxp/SiUSBXp.dll");
    let mut t = Tree::new();
    t.stamps.insert(file.clone(), (1000, SystemTime::UNIX_EPOCH));
    t.library.state().library = (0x0004_0002, 0);
    let first = unusable(&t);
    assert!(first.contains("its version 4.2.0.0 isn't 3.x"), "{first}");
    assert_eq!(t.loads(), std::slice::from_ref(&file));
    let listed = *t.listings.lock().unwrap();
    // The same file: the same reason, nothing opened, loaded or listed but the search.
    assert_eq!(unusable(&t), first);
    assert_eq!(t.loads(), std::slice::from_ref(&file));
    assert_eq!(*t.open_at_load.lock().unwrap(), [1]);
    let searched = *t.listings.lock().unwrap() - listed;
    assert!(matches!(library::load_from(&t), Loaded::Unusable(_)));
    assert_eq!(*t.listings.lock().unwrap() - listed, 2 * searched, "only the search lists folders");
    // A new size, or a new change time: looked at again, and now it works.
    t.library.state().library = (0x0003_0005, 0);
    t.stamps.insert(file.clone(), (1001, SystemTime::UNIX_EPOCH));
    assert!(matches!(library::load_from(&t), Loaded::Ready(_)));
    assert_eq!(t.loads(), [file.clone(), file.clone()]);
    let mut t2 = Tree::new();
    t2.stamps.insert(file.clone(), (1000, SystemTime::UNIX_EPOCH));
    t2.headers.insert(file.clone(), Header { machine: 0x014C, ..LIBRARY });
    assert!(unusable(&t2).contains("014C"));
    t2.headers.clear();
    assert!(unusable(&t2).contains("014C"), "the same file isn't opened again");
    t2.stamps.insert(file.clone(), (1000, SystemTime::UNIX_EPOCH + Duration::from_secs(1)));
    assert!(matches!(library::load_from(&t2), Loaded::Ready(_)));
    // Refused or not loaded: not remembered, looked at again.
    let mut t3 = Tree::new();
    t3.stamps.insert(file.clone(), (1000, SystemTime::UNIX_EPOCH));
    t3.fails = Some("damaged");
    assert!(matches!(library::load_from(&t3), Loaded::Failed(_)));
    assert!(matches!(library::load_from(&t3), Loaded::Failed(_)));
    assert_eq!(t3.loads().len(), 2);
    assert!(t3.memory.lock().unwrap().unusable.is_empty());
}

/// Every copy that passes the folders gets its try: one for another machine is
/// skipped without being loaded, one of another version is let go, and the next
/// one is used. When none works, every copy's reason is given, and only copies that
/// stay unusable keep it from being looked for again.
#[test]
fn each_copy_gets_its_try_until_one_works() {
    let x86 = p("/pf/Corsair/iCUE/driver/SiUSBXp.dll");
    let v4 = p("/pf/Corsair/iCUE/driver/siusbxp/SiUSBXp.dll");
    let good = p("/pf/Corsair/iCUE/driver/siusbxp/x64/SiUSBXp.dll");
    let mut t = Tree::new();
    t.folder("/pf/Corsair/iCUE/driver/siusbxp/x64", usual());
    t.file("/pf/Corsair/iCUE/driver/SiUSBXp.dll");
    t.file("/pf/Corsair/iCUE/driver/siusbxp/x64/SiUSBXp.dll");
    t.headers.insert(x86.clone(), Header { machine: 0x014C, ..LIBRARY });
    let newer = Fake::default();
    newer.state().library = (0x0004_0002, 0);
    t.libraries.insert(v4.clone(), newer);
    assert_eq!(library::find(&t), [x86.clone(), v4.clone(), good.clone()]);
    assert!(matches!(library::load_from(&t), Loaded::Ready(_)));
    assert_eq!(t.loads(), [v4.clone(), good.clone()], "the 32-bit copy is never loaded");
    // None works: each reason, and it stays so.
    let mut t2 = t.clone();
    t2.libraries.insert(good.clone(), t.libraries[&v4].clone());
    let why = unusable(&t2);
    assert!(why.contains(&format!("{} isn't a 64-bit x86 library (014C)", x86.display())), "{why}");
    assert!(why.contains(&format!("{}: its version 4.2.0.0 isn't 3.x", v4.display())), "{why}");
    assert!(why.contains(&format!("{}: its version 4.2.0.0 isn't 3.x", good.display())), "{why}");
    assert!(!Loaded::Unusable(why).again());
    // One refused among them: looked for again.
    let mut t3 = t2.clone();
    t3.rights_of("/pf/Corsair/iCUE/driver/siusbxp/x64").dacl.as_mut().unwrap().push(allow(USERS, 0x0002));
    let loaded = library::load_from(&t3);
    assert!(matches!(&loaded, Loaded::Refused(w) if w.contains("x64 can be changed by Users") && w.contains("4.2.0.0")));
    assert!(loaded.again());
    // One that didn't load: failed, looked for again.
    let mut t4 = t2.clone();
    t4.fails = Some("damaged");
    assert!(matches!(library::load_from(&t4), Loaded::Failed(w) if w.contains("didn't load: damaged") && w.contains("014C")));
}

/// The search goes level by level, the `driver…` folders first, opens at most
/// [`library::FOLDERS_MAX`] folders and only compares files by name: iCUE's
/// `driver\siusbxp` is found beside 20,000 files in capitalised folders, and what
/// it finds doesn't depend on the names' bytes.
#[test]
fn the_search_finds_driver_siusbxp_in_a_big_folder() {
    let mut t = Tree::new();
    for f in 0..100 {
        let folder = format!("/pf/Corsair/iCUE/Assets{f:03}");
        t.folder(&folder, usual());
        for n in 0..200 {
            t.file(&format!("{folder}/Image{n:03}.png"));
        }
    }
    assert_eq!(library::find(&t), [p("/pf/Corsair/iCUE/driver/siusbxp/SiUSBXp.dll")]);
    assert!(*t.listings.lock().unwrap() < 120, "folders listed: {}", t.listings.lock().unwrap());
    // Beyond the budget: not found.
    let mut t = Tree::new();
    for f in 0..library::FOLDERS_MAX {
        t.folder(&format!("/pf/Corsair/iCUE/A{f:04}"), usual());
    }
    assert!(library::find(&t).is_empty());
    // By name in any case, and "driver…" first, whatever the capitals.
    let mut t = Tree::new();
    t.entries.retain(|k, _| !k.starts_with(p("/pf/Corsair/iCUE/driver")));
    for f in ["/pf/Corsair/iCUE/b", "/pf/Corsair/iCUE/A", "/pf/Corsair/iCUE/C", "/pf/Corsair/iCUE/Drivers"] {
        t.folder(f, usual());
        t.file(&format!("{f}/SiUSBXp.dll"));
    }
    let names: Vec<String> = library::find(&t).iter().map(|f| f.parent().unwrap().display().to_string()).collect();
    assert_eq!(names, ["/pf/Corsair/iCUE/Drivers", "/pf/Corsair/iCUE/A", "/pf/Corsair/iCUE/b", "/pf/Corsair/iCUE/C"].map(shown));
}

#[test]
fn a_library_or_driver_of_another_version_isnt_used() {
    let t = Tree::new();
    t.library.state().library = (0x0004_0002, 0);
    assert!(unusable(&t).contains("its version 4.2.0.0 isn't 3.x"));
    let t = Tree::new();
    t.library.state().driver = (0x0004_0000, 0x0001_0000);
    assert!(unusable(&t).contains("the driver's version 4.0.1.0 isn't 3.x"));
    let t = Tree::new();
    t.library.state().library = (0x0002_0009, 0);
    assert!(unusable(&t).contains("isn't 3.x"));
    // Nothing but the lookups and the versions was asked.
    assert!(t.library.log().iter().all(|c| matches!(c, Called::Find(_) | Called::LibraryVersion | Called::DriverVersion)));
}

#[test]
fn a_library_without_one_of_the_calls_isnt_used() {
    for export in Export::ALL {
        let t = Tree::new();
        t.library.state().lacks.insert(export);
        let why = unusable(&t);
        assert!(why.contains(export.name().to_str().unwrap()), "{why}");
        assert!(!t.library.log().iter().any(|c| matches!(c, Called::LibraryVersion | Called::Count)));
    }
}

/// The allow-list of AXi 3.4.2 (without the part number): nothing else is named
/// in the Windows loader, so nothing else can be looked up.
#[test]
fn only_the_allow_listed_calls_can_be_looked_up() {
    let names: Vec<String> = Export::ALL.iter().map(|e| e.name().to_string_lossy().into_owned()).collect();
    assert_eq!(
        names,
        [
            "SI_GetNumDevices",
            "SI_GetProductString",
            "SI_Open",
            "SI_Close",
            "SI_Read",
            "SI_Write",
            "SI_FlushBuffers",
            "SI_SetTimeouts",
            "SI_SetBaudRate",
            "SI_GetDLLVersion",
            "SI_GetDriverVersion",
        ]
    );
    for (i, e) in Export::ALL.iter().enumerate() {
        assert_eq!(e.slot(), i);
    }
    // The loader itself, not its tests on Windows.
    let windows = include_str!("library_win.rs").split("#[cfg(test)]\nmod tests").next().unwrap();
    let code: Vec<&str> = windows.lines().filter(|l| !l.trim_start().starts_with("//")).collect();
    let lookups: Vec<&&str> = code.iter().filter(|l| l.contains("GetProcAddress(")).collect();
    assert_eq!(lookups.len(), 1, "{lookups:?}");
    assert!(lookups[0].contains("export.name()"));
    let text = code.join("\n");
    assert!(!text.contains("SI_"), "a call named outside the allow-list");
    // By its full path, with what it needs in turn from its own folder and System32
    // only; the program-files folders as Windows names them, never from the
    // environment, the current folder or FanControl's.
    assert_eq!(text.matches("LoadLibraryExW(").count(), 1);
    assert!(text.contains("LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32"));
    assert!(text.contains("path.is_absolute()"));
    // The file is held shared for reading only, without following a link, and read
    // through that handle: its path, owner and access list.
    assert!(text.contains(".share_mode(FILE_SHARE_READ)") && text.contains(".custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)"));
    assert!(text.contains("GetFinalPathNameByHandleW(self.handle()") && text.contains("GetSecurityInfo(\n                self.handle()"));
    assert!(text.contains("FOLDERID_ProgramFiles") && text.contains("FOLDERID_ProgramFilesX86"));
    let lower = text.to_lowercase();
    for bad in [
        "loadlibraryw",
        "loadlibrarya",
        "setdlldirectory",
        "adddlldirectory",
        "env::var",
        "current_dir",
        "fancontrol",
        "plugins",
        "registry",
        "regopen",
        "copyfile",
        "fs::copy",
        "fs::write",
    ] {
        assert!(!lower.contains(bad), "{bad}");
    }
    assert_eq!(library::FILE, "SiUSBXp.dll");
    assert_eq!(library::SERVICE, "SIUSBXP");
}

// ── The calls, on one thread ────────────────────────────────────────────────

fn runner(fake: &Fake) -> Arc<Runner> {
    Runner::start(Box::new(fake.clone()), library::GUARD).unwrap().0
}

fn want(pid: u16, instance: &str, chip: Chip) -> Want {
    Want { vid: 0x1B1C, pid, instance: instance.into(), serial: None, alone: true, chip, room: library::READ_ROOM }
}

/// The calls of an opening of the stand-in's device at `index` of its two (AXi
/// section 7, way 2): listed, then counted and read again right before the open,
/// and once more right after it; both timeouts, both buffers.
fn opening(index: u32) -> Vec<Called> {
    let listing = || {
        let mut calls = vec![Called::Count];
        for i in 0..2 {
            calls.extend([Called::Text(i, 3), Called::Text(i, 4), Called::Text(i, 2), Called::Text(i, 0)]);
        }
        calls
    };
    let handle = 0x100 + index as usize;
    let set_up = vec![Called::Timeouts(200, 200), Called::Flush(handle, 1, 1)];
    [listing(), listing(), vec![Called::Open(index)], listing(), set_up].concat()
}

/// AXi section 7, way 2: listed, matched by path, counted and read again, opened by
/// index, listed once more, both timeouts 200 ms, both buffers emptied, 115200 baud
/// on the serial bridge only.
#[test]
fn a_device_is_opened_as_section_7_says() {
    let fake = Fake::default();
    let r = runner(&fake);
    fake.state().log.clear();
    let pipe = library::LibPipe::open(&r, want(0x1C11, r"USB\VID_1B1C&PID_1C11\B2", Chip::Firmware)).unwrap();
    assert_eq!(fake.log(), opening(1));
    drop(pipe);
    // The close is posted: it has gone out once the next call returns.
    r.run(|_| ()).unwrap();
    fake.state().log.clear();
    let _pipe = library::LibPipe::open(&r, want(0x1C02, r"USB\VID_1B1C&PID_1C02\A1", Chip::SerialBridge)).unwrap();
    let mut expected = opening(0);
    expected.push(Called::Baud(0x100, 115_200));
    assert_eq!(fake.log(), expected);
    // A device the library doesn't list isn't opened.
    let Err(why) = library::LibPipe::open(&r, want(0x1C00, r"USB\VID_1B1C&PID_1C00\C3", Chip::SerialBridge)) else {
        panic!("opened")
    };
    assert!(why.contains("doesn't list it"));
}

/// Without a path that fits, the serial number decides, but only where one device
/// alone has it.
#[test]
fn ids_and_serial_decide_only_for_a_device_alone() {
    let fake = Fake::default();
    let r = runner(&fake);
    let mut w = want(0x1C11, r"USB\VID_1B1C&PID_1C11\OTHER", Chip::Firmware);
    w.serial = Some("B2".into());
    assert!(library::LibPipe::open(&r, w.clone()).is_ok());
    w.alone = false;
    assert!(library::LibPipe::open(&r, w.clone()).is_err());
    w.alone = true;
    w.serial = None;
    assert!(library::LibPipe::open(&r, w).is_err());
}

/// Counted and read again right before the open (section 7, way 2): a list that
/// changed in between, or a device that is no longer alone with its ids and serial
/// number, isn't opened; a device without a serial number is never taken by one.
#[test]
fn the_device_is_matched_again_right_before_it_is_opened() {
    let fake = Fake::default();
    let r = runner(&fake);
    let devices = fake.state().devices.clone();
    let swapped: Vec<FakeDevice> = devices.iter().rev().cloned().collect();
    fake.state().lists = vec![devices.clone(), swapped];
    let Err(why) = library::LibPipe::open(&r, want(0x1C11, r"USB\VID_1B1C&PID_1C11\B2", Chip::Firmware)) else {
        panic!("opened")
    };
    assert!(why.contains("changed its list"), "{why}");
    assert!(!fake.log().iter().any(|c| matches!(c, Called::Open(_))));
    // By serial number: a second device with it shows up before the open.
    let mut twin = devices[1].clone();
    twin.link = "";
    let mut alone = devices[1].clone();
    alone.link = "";
    fake.state().lists = vec![vec![devices[0].clone(), alone.clone()], vec![devices[0].clone(), alone, twin]];
    let mut w = want(0x1C11, r"USB\VID_1B1C&PID_1C11\OTHER", Chip::Firmware);
    w.serial = Some("B2".into());
    assert!(library::LibPipe::open(&r, w).is_err());
    // No serial number on either side: no match.
    let mut bare = devices[1].clone();
    (bare.link, bare.serial) = ("", "");
    fake.state().devices = vec![bare];
    let w = want(0x1C11, r"USB\VID_1B1C&PID_1C11\OTHER", Chip::Firmware);
    assert!(library::LibPipe::open(&r, w).is_err());
}

/// Listed once more right after the open, before anything goes to the device (AXi
/// section 7, way 2): a list with another device at the index, or another count,
/// closes the opening unused. None of the library's calls tells which device a
/// handle has.
#[test]
fn a_list_that_changed_during_the_open_closes_it_unused() {
    let fake = Fake::default();
    let r = runner(&fake);
    let devices = fake.state().devices.clone();
    let swapped: Vec<FakeDevice> = devices.iter().rev().cloned().collect();
    let one_more = [devices.clone(), vec![devices[0].clone()]].concat();
    let w = || want(0x1C11, r"USB\VID_1B1C&PID_1C11\B2", Chip::Firmware);
    for after in [swapped, vec![devices[1].clone()], one_more] {
        fake.state().log.clear();
        fake.state().lists = vec![devices.clone(), devices.clone(), after];
        let Err(why) = library::LibPipe::open(&r, w()) else { panic!("opened") };
        assert_eq!(why, library::CHANGED);
        let log = fake.log();
        let opened = log.iter().position(|c| *c == Called::Open(1)).expect("opened by index");
        let since: &[Called] = &log[opened + 1..];
        assert_eq!(since.last(), Some(&Called::Close(0x101)), "{log:?}");
        assert!(since.iter().all(|c| matches!(c, Called::Count | Called::Text(..) | Called::Close(_))), "{log:?}");
    }
    // The same list after the open: opened.
    fake.state().lists = vec![devices.clone(), devices.clone(), devices];
    fake.state().log.clear();
    let _pipe = library::LibPipe::open(&r, w()).unwrap();
    assert_eq!(fake.log(), opening(1));
}

/// A call the caller stopped waiting for: its opening is used no more. A call made
/// while it still runs fails at once and gives the library's thread nothing; one
/// close is queued behind it and no other. The device is then opened again by the
/// whole opening order (AXi section 7), as at the first open.
#[test]
fn after_a_call_that_was_given_up_the_device_is_opened_afresh() {
    const STALL: Duration = Duration::from_millis(1500);
    let fake = Fake::default();
    let r = Runner::start(Box::new(fake.clone()), Duration::from_millis(50)).unwrap().0;
    let w = || want(0x1C11, r"USB\VID_1B1C&PID_1C11\B2", Chip::Firmware);
    let mut pipe = library::LibPipe::open(&r, w()).unwrap();
    fake.state().log.clear();
    fake.state().stall = Some(STALL);
    let since = Instant::now();
    let mut buf = [0u8; 8];
    assert!(pipe.read(&mut buf, Duration::from_millis(10)).is_err());
    // While the stuck call still runs.
    let given_up = |r: DeviceResult<()>| matches!(r, Err(DeviceError::Io(w)) if w == library::GIVEN_UP);
    assert!(given_up(pipe.write(&[0x54, 0x59, 0x56, 0x00], Duration::from_millis(200))));
    assert!(given_up(pipe.discard()));
    assert!(given_up(pipe.empty()));
    assert!(given_up(pipe.read(&mut buf, Duration::from_millis(10)).map(drop)));
    let Err(why) = library::LibPipe::open(&r, w()) else { panic!("opened while stuck") };
    assert!(why.contains(library::STUCK), "{why}");
    drop(pipe);
    assert!(since.elapsed() < STALL - Duration::from_millis(100), "the stuck call is over: the test says nothing");
    // Once it is over: that call, the one close, and nothing else.
    let deadline = Instant::now() + Duration::from_secs(10);
    while r.run(|_| ()).is_err() {
        assert!(Instant::now() < deadline, "still stuck");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(fake.log(), [Called::Timeouts(10, 10), Called::Read(0x101, 8), Called::Close(0x101)]);
    // Opened again: the whole order, then the exchanges as usual.
    fake.state().log.clear();
    let mut pipe = library::LibPipe::open(&r, w()).unwrap();
    assert_eq!(fake.log(), opening(1));
    fake.state().log.clear();
    pipe.write(&[0x54, 0x59, 0x56, 0x00], Duration::from_millis(200)).unwrap();
    assert_eq!(fake.log(), [Called::Timeouts(200, 200), Called::Write(0x101, vec![0x54, 0x59, 0x56, 0x00])]);
}

/// An open the caller stopped waiting for may still run and succeed: the close of its
/// handle is queued behind it, so the device isn't left open with nobody to close it,
/// and the next opening finds it free (Corsair's driver opens a device once at a time).
#[test]
fn an_open_given_up_that_succeeds_later_is_closed() {
    const STALL: Duration = Duration::from_millis(600);
    let fake = Fake::default();
    fake.state().one_open = true;
    let r = Runner::start(Box::new(fake.clone()), Duration::from_millis(50)).unwrap().0;
    let w = || want(0x1C11, r"USB\VID_1B1C&PID_1C11\B2", Chip::Firmware);
    fake.state().log.clear();
    fake.state().open_stall = Some(STALL);
    let Err(why) = library::LibPipe::open(&r, w()) else { panic!("opened") };
    assert!(why.contains(library::STUCK), "{why}");
    let deadline = Instant::now() + Duration::from_secs(10);
    while r.run(|_| ()).is_err() {
        assert!(Instant::now() < deadline, "still stuck");
        std::thread::sleep(Duration::from_millis(20));
    }
    // The open went through after all, and its handle was closed right after it.
    let log = fake.log();
    let opened = log.iter().position(|c| *c == Called::Open(1)).expect("opened");
    assert_eq!(log.last(), Some(&Called::Close(0x101)), "{log:?}");
    assert!(log[opened..].iter().all(|c| !matches!(c, Called::Write(..) | Called::Read(..))), "{log:?}");
    assert!(fake.state().opened.is_empty());
    let mut pipe = library::LibPipe::open(&r, w()).unwrap();
    pipe.write(&[0x54, 0x59, 0x56, 0x00], Duration::from_millis(200)).unwrap();
}

/// The timeouts are one setting for the whole process: set right before each write
/// and read, with that exchange's limit. Every call from one thread; the library's
/// close when the device is let go.
#[test]
fn timeouts_go_out_right_before_each_exchange_on_one_thread() {
    let fake = Fake::default();
    let r = runner(&fake);
    let mut pipe = library::LibPipe::open(&r, want(0x1C11, r"USB\VID_1B1C&PID_1C11\B2", Chip::Firmware)).unwrap();
    fake.state().log.clear();
    fake.state().answers.push(vec![0xA8, 0x00]);
    pipe.write(&[0x54, 0x59, 0x56, 0x00], Duration::from_millis(200)).unwrap();
    let mut buf = [0u8; 34];
    assert_eq!(pipe.read(&mut buf, Duration::from_millis(2000)).unwrap(), 2);
    assert_eq!(&buf[..2], [0xA8, 0x00]);
    // Nothing more comes: the read says so, and the next discard empties the input.
    assert_eq!(pipe.read(&mut buf, Duration::from_millis(200)).unwrap(), 0);
    pipe.discard().unwrap();
    pipe.discard().unwrap();
    assert_eq!(
        fake.log(),
        [
            Called::Timeouts(200, 200),
            Called::Write(0x101, vec![0x54, 0x59, 0x56, 0x00]),
            Called::Timeouts(2000, 2000),
            Called::Read(0x101, 16),
            Called::Timeouts(200, 200),
            Called::Read(0x101, 16),
            Called::Flush(0x101, 0, 1),
        ]
    );
    pipe.empty().unwrap();
    drop(pipe);
    // The close is posted: it has gone out once the next call returns.
    r.run(|_| ()).unwrap();
    let log = fake.log();
    assert_eq!(&log[log.len() - 2..], [Called::Flush(0x101, 1, 1), Called::Close(0x101)]);
    assert_eq!(fake.state().threads.len(), 1, "every call from one thread");
}

#[test]
fn the_librarys_path_names_the_usb_device() {
    let instance = r"USB\VID_1B1C&PID_1C11\7&2F3A1B&0&2";
    assert!(same_device(r"\\?\usb#vid_1b1c&pid_1c11#7&2f3a1b&0&2#{ae18aa60-7f6a-11d4-97dd-00010229b959}", instance));
    assert!(same_device(r"\\.\USB#VID_1B1C&PID_1C11#7&2F3A1B&0&2", instance));
    assert!(!same_device(r"\\?\usb#vid_1b1c&pid_1c11#7&2f3a1b&0&3#{ae18aa60-7f6a-11d4-97dd-00010229b959}", instance));
    assert!(!same_device(r"\\?\usb#vid_1b1c&pid_1c02#7&2f3a1b&0&2#{x}", instance));
    assert!(!same_device("", instance));
}

#[test]
fn icues_folders_are_the_ones_the_service_knows() {
    assert_eq!(
        ICUE_FOLDERS,
        [r"Corsair\CORSAIR iCUE 4 Software", r"Corsair\Corsair iCUE5 Software", r"Corsair\New\Corsair iCUE5 Software"]
    );
}
