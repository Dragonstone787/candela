//! Installing new firmware on a package's device.
//!
//! Only a device that recovers is updated here: one with two slots that starts the old
//! version if the new one doesn't, or one that comes back in update mode, so that the
//! update can be repeated (`update.recovers` in `maker.json`). There are two ways:
//!
//! - The package's module does it (`candela_update`), in the same closed box as always,
//!   with a list of messages of its own ([`Update::messages`]).
//! - The device becomes a drive that takes a UF2 file ([`Update::drive`]): Candela sends one
//!   listed message, waits for the drive with that board's name and copies the file.
//!
//! Then the device restarts, once or several times. Only what it says itself counts: the
//! update is done when it is back and reports the new version.

use crate::connection::Connection;
use crate::device::{Found, MakerDevice};
use crate::firmware::FirmwareVersion;
use crate::manifest::{Product, SafeMessage, UsbMatch, check_text};
use crate::messages::{Allowed, Message};
use crate::package::Package;
use crate::sandbox::{Fault, Limit, Module};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::time::{Duration, Instant};

/// How often the module may be called for one update: with a restart into update mode there
/// are two, and one that didn't take is repeated.
const ROUNDS: usize = 4;
/// How long the device may take to come back.
const BACK: Duration = Duration::from_secs(90);
/// A device that was just updated may still be there for so long before it restarts.
const LEAVES: Duration = Duration::from_secs(10);
const LOOK_EVERY: Duration = Duration::from_millis(500);
/// How often a device whose update failed is looked for: the system notices only after a
/// moment that it was unplugged.
const GONE_LOOKS: u32 = 4;
/// How long one update may take, whatever the package says.
const MOST_MINUTES: u32 = 30;

/// Why the device survives an update that is cut off.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Recovers {
    /// It has two, and starts the old one while the new one isn't whole.
    TwoSlots,
    /// It comes back in update mode, and the update is repeated.
    UpdateMode,
}

/// How a product's firmware is installed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Update {
    pub recovers: Recovers,
    /// Its fans and pumps run on meanwhile. Needed for a product that has some.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cooling_goes_on: bool,
    /// How it is there in update mode, if that is another way.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub usb: Vec<UsbMatch>,
    /// Everything the module may send while it installs.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub messages: Vec<Message>,
    /// The `Board-ID` in the INFO_UF2.TXT of the drive it becomes, in place of the module.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drive: Option<String>,
    /// What makes it that drive.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub begin: Option<SafeMessage>,
    /// How long it takes, at most.
    #[serde(default = "five")]
    pub minutes: u32,
}

fn five() -> u32 {
    5
}

impl Update {
    pub(crate) fn check(&self, product: &Product) -> Result<(), String> {
        if !product.fans.is_empty() && !self.cooling_goes_on {
            return Err("a product with fans or a pump is only updated if they run on meanwhile (cooling_goes_on)".into());
        }
        if !(1..=MOST_MINUTES).contains(&self.minutes) {
            return Err(format!("minutes: 1 to {MOST_MINUTES}"));
        }
        if self.usb.len() > 8 {
            return Err("usb: at most 8 ids".into());
        }
        self.usb.iter().try_for_each(UsbMatch::check)?;
        product.reach("the update's message", self.messages.iter().map(|m| (m.report, m.starts.as_str())), true)?;
        let apart = |m: &Message| match Self::limited(m, product)? {
            Some(o) => Err(format!("the message {:?} may be the product's {:?}, which has a limit", m.starts, o.starts)),
            None => Ok(()),
        };
        match (&self.drive, &self.begin) {
            (None, None) => {
                if self.messages.is_empty() || self.messages.len() > crate::messages::MAX_MESSAGES {
                    return Err("messages: what the module sends while it installs".into());
                }
                if let Some(m) = self.messages.iter().find(|m| m.limits()) {
                    return Err(format!("the message {:?}: speeds, frees and stores belong to the product's messages", m.starts));
                }
                self.messages.iter().try_for_each(|m| m.check().and_then(|()| apart(m)))
            }
            (Some(drive), Some(begin)) if self.messages.is_empty() && self.usb.is_empty() => {
                check_text("drive", drive, 80, true)?;
                if self.recovers != Recovers::UpdateMode {
                    return Err("a device that becomes a drive recovers by update_mode".into());
                }
                product.reach("begin", std::iter::once((begin.report, begin.data.as_str())), false)?;
                let kind = begin.as_message()?;
                kind.check().and_then(|()| apart(&kind))
            }
            _ => Err("either messages (the module installs), or drive and begin (a UF2 file is copied)".into()),
        }
    }

    /// The product's message with a limit (a fan, the memory) that the device may take `m` for.
    fn limited<'a>(m: &Message, product: &'a Product) -> Result<Option<&'a Message>, String> {
        for o in product.messages.iter().filter(|o| o.limits()) {
            if m.may_be(o)? {
                return Ok(Some(o));
            }
        }
        Ok(None)
    }
}

/// How the device is there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Usual,
    /// Waiting for firmware.
    Update,
}

/// The device, open.
pub struct Present {
    pub mode: Mode,
    pub found: Found,
    pub io: Connection,
}

/// Where the device is looked for; tests have one of their own.
pub trait Bus {
    /// The device as it is there now, opened. `None` while it isn't, or doesn't open yet;
    /// an error ends the update.
    fn device(&mut self, product: &Product) -> Result<Option<Present>, String>;
    /// Whether it is there, also if it doesn't open.
    fn is_there(&mut self, product: &Product) -> Result<bool, String>;
    /// The drive with this `Board-ID`.
    fn drive(&mut self, board: &str) -> Result<Option<PathBuf>, String>;
    fn wait(&mut self, time: Duration);
    /// The clock the waits for the device go by: a look at its version opens the module,
    /// which takes time of its own.
    fn now(&mut self) -> Instant {
        Instant::now()
    }
}

/// How far it is, for whoever watches.
#[derive(Debug, Default)]
pub struct Progress {
    percent: AtomicU8,
    restarting: AtomicBool,
    wrote: AtomicBool,
}

impl Progress {
    pub fn percent(&self) -> u8 {
        self.percent.load(Ordering::Relaxed)
    }

    /// The device restarts, or is about to.
    pub fn restarting(&self) -> bool {
        self.restarting.load(Ordering::Relaxed)
    }

    /// Something for the update went to the device.
    pub fn wrote(&self) -> bool {
        self.wrote.load(Ordering::Relaxed)
    }

    pub(crate) fn set(&self, percent: i32) {
        self.percent.store(percent.clamp(0, 100) as u8, Ordering::Relaxed);
    }

    pub(crate) fn sent(&self) {
        self.wrote.store(true, Ordering::Relaxed);
    }
}

/// What is installed.
pub struct Job<'a> {
    pub package: &'a Package,
    pub product: &'a Product,
    pub to: FirmwareVersion,
    pub firmware: Arc<[u8]>,
    pub progress: Arc<Progress>,
    /// It goes on with an update that was cut off.
    pub again: bool,
}

/// Whether `file` is a whole UF2 file: blocks of 512 bytes, each with its marks.
pub fn is_uf2(file: &[u8]) -> bool {
    let whole = |b: &[u8]| b[..8] == *b"UF2\nWQ]\x9e" && b[508..] == [0x30, 0x6F, 0xB1, 0x0A];
    !file.is_empty() && file.len().is_multiple_of(512) && file.chunks_exact(512).all(whole)
}

/// Installs the firmware and waits until the device says that it has it.
pub fn run(job: &Job<'_>, bus: &mut dyn Bus) -> Result<(), String> {
    let update = job.product.update.as_ref().ok_or("the package doesn't say how this product is updated")?;
    if update.drive.is_some() && !is_uf2(&job.firmware) {
        return Err("the file isn't a whole UF2 file".into());
    }
    if let Some(board) = &update.drive {
        copy(job, bus, board, update)?;
        job.progress.restarting.store(true, Ordering::Relaxed);
        return match next(job, bus, Some(Mode::Usual))? {
            None => Ok(()),
            Some(_) => Err("the device didn't take the file".into()),
        };
    }
    // How it was there at the last call; nothing before the first.
    let mut before = None;
    for _ in 0..ROUNDS {
        let Some(present) = next(job, bus, before)? else { return Ok(()) };
        before = Some(present.mode);
        job.progress.restarting.store(false, Ordering::Relaxed);
        job.progress.set(0);
        install(job, update, present).map_err(|e| gone(job, bus, e))?;
        job.progress.restarting.store(true, Ordering::Relaxed);
    }
    // The last call may have been the one it took: one more look.
    if let Ok(None) = next(job, bus, before) {
        return Ok(());
    }
    Err("the device still doesn't have the new version, and each try went well as far as it says".into())
}

/// Why it failed, for the user: what a module or the system says of a device that was
/// unplugged meanwhile is of no use to anybody.
fn gone(job: &Job<'_>, bus: &mut dyn Bus, said: String) -> String {
    for _ in 0..GONE_LOOKS {
        // (An error of the look says nothing about the device.)
        if !bus.is_there(job.product).unwrap_or(true) {
            tracing::info!("{:?}: it went away during its update: {said:?}", job.product.name);
            return "it was unplugged, or switched itself off, before it was done".into();
        }
        bus.wait(LOOK_EVERY);
    }
    said
}

/// One call of the module on a practice device, for the demo: it never restarts, and keeps
/// its version.
pub fn rehearse(job: &Job<'_>, present: Present) -> Result<(), String> {
    let update = job.product.update.as_ref().ok_or("the package doesn't say how this product is updated")?;
    match &update.drive {
        None => install(job, update, present)?,
        Some(_) if !is_uf2(&job.firmware) => return Err("the file isn't a whole UF2 file".into()),
        Some(_) => {}
    }
    job.progress.set(100);
    Ok(())
}

/// Waits for the device: for the first call as it is, afterwards until it is back. `None`
/// when it has the new version.
fn next(job: &Job<'_>, bus: &mut dyn Bus, before: Option<Mode>) -> Result<Option<Present>, String> {
    let since = bus.now();
    // It went away since the last call, so what is there now isn't the state from before.
    let mut left = before.is_none();
    let mut said = None;
    // By the clock: the looks take time too.
    let mut waited = Duration::ZERO;
    while waited < BACK {
        match bus.device(job.product)? {
            None => left = true,
            Some(p) if p.mode == Mode::Update => {
                if before != Some(Mode::Update) || left || waited >= LEAVES {
                    return Ok(Some(p));
                }
            }
            Some(p) if before.is_none() => return Ok(Some(p)),
            Some(p) => match version(job, p) {
                Ok(v) if v.same(&job.to) => return Ok(None),
                Ok(v) => said = Some(format!("it still says that it has version {v}")),
                Err(e) => said = Some(e),
            },
        }
        bus.wait(LOOK_EVERY);
        waited = bus.now().saturating_duration_since(since);
    }
    Err(match said {
        Some(said) => format!("the device didn't come back with the new version: {said}"),
        None => "the device didn't come back".into(),
    })
}

/// The version the device says it has.
fn version(job: &Job<'_>, p: Present) -> Result<FirmwareVersion, String> {
    use candela_core::Device;
    let d = MakerDevice::open(job.package, job.product, p.found, p.io, false)?;
    let said = d.info().firmware.clone().ok_or("it doesn't say which version it has")?;
    FirmwareVersion::read(&said).ok_or_else(|| format!("its version {said:?} isn't one"))
}

/// Has the module install it.
fn install(job: &Job<'_>, update: &Update, p: Present) -> Result<(), String> {
    let name = job.product.module.as_deref().ok_or("the product has no module")?;
    let module = Module::new(job.package.file(name).ok_or("the module isn't in the package")?)?;
    let allowed = Allowed::updating(&update.messages, &job.product.messages, &job.product.fans)?;
    let mut running = module.start(p.io, allowed, &job.package.manifest.maker)?;
    running.give_firmware(Arc::clone(&job.firmware), Arc::clone(&job.progress));
    let said = format!(
        "product={}\nvid={:04x}\npid={:04x}\nmode={}\nto={}\nsize={}",
        job.product.id,
        p.found.vid,
        p.found.pid,
        if p.mode == Mode::Update { "update" } else { "usual" },
        job.to,
        job.firmware.len()
    );
    match running.call("candela_update", Some(said.as_bytes()), [0, 0], Limit::update(update.minutes)) {
        // (A device may restart before it answered the last message.)
        Ok(()) => Ok(()),
        Err(Fault::Lost(_)) if job.progress.percent() == 100 => Ok(()),
        Err(Fault::Failed(e) | Fault::Lost(e) | Fault::Crashed(e)) => Err(e),
        Err(Fault::Silent) => Err("the device didn't answer in time".into()),
    }
}

/// Has the device become a drive, unless it is one already, and copies the file there.
fn copy(job: &Job<'_>, bus: &mut dyn Bus, board: &str, update: &Update) -> Result<(), String> {
    if let Some(drive) = bus.drive(board)? {
        // (Many boards of different makers have the same name as a drive.)
        if !job.again || bus.is_there(job.product)? {
            return Err(format!("a drive ({board}) is there already, and it isn't this device: unplug it, and try again"));
        }
        return copy_to(job, &drive);
    }
    let begin = update.begin.as_ref().ok_or("begin is missing")?;
    let Some(Present { mut io, .. }) = next(job, bus, None)? else { return Ok(()) };
    let data = begin.bytes()?;
    job.progress.sent();
    // (It may be gone before it says that it understood.)
    let _ = io.send(begin.report, &data, Duration::from_secs(1));
    drop(io);
    copy_to(job, &wait_for_drive(bus, board)?)
}

fn wait_for_drive(bus: &mut dyn Bus, board: &str) -> Result<PathBuf, String> {
    let mut waited = Duration::ZERO;
    while waited < BACK {
        if let Some(drive) = bus.drive(board)? {
            return Ok(drive);
        }
        bus.wait(LOOK_EVERY);
        waited += LOOK_EVERY;
    }
    Err(format!("the device didn't come back as a drive ({board})"))
}

fn copy_to(job: &Job<'_>, drive: &Path) -> Result<(), String> {
    use std::io::Write;
    let path = drive.join("candela.uf2");
    let at = |e: std::io::Error| format!("{}: {e}", path.display());
    // A link on the drive is removed, never followed.
    match std::fs::remove_file(&path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(at(e)),
        _ => {}
    }
    let mut new = std::fs::OpenOptions::new();
    new.write(true).create_new(true);
    #[cfg(windows)]
    {
        const OPEN_REPARSE_POINT: u32 = 0x0020_0000;
        std::os::windows::fs::OpenOptionsExt::custom_flags(&mut new, OPEN_REPARSE_POINT);
    }
    let mut file = new.open(&path).map_err(at)?;
    job.progress.sent();
    let mut done = 0;
    for part in job.firmware.chunks(64 << 10) {
        file.write_all(part).map_err(at)?;
        done += part.len();
        job.progress.set((done * 100 / job.firmware.len()) as i32);
    }
    // (The drive goes away as soon as it has everything, often before this is answered.)
    let _ = file.sync_all();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use candela_drivers::hid_util::HidIo;
    use crate::package::tests::{files, seal};
    use crate::sign::SecretKey;
    use candela_core::{DeviceError, DeviceResult};
    use serde_json::{Value, json};
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::Mutex;

    /// A module for a device with a version `1.<n>.0`. Its update restarts the device in
    /// update mode, and there sends the file in parts of 32 bytes.
    const MODULE: &str = r#"(module
        (import "candela_1" "send" (func $send (param i32 i32 i32) (result i32)))
        (import "candela_1" "receive" (func $receive (param i32 i32 i32 i32) (result i32)))
        (import "candela_1" "describe" (func $describe (param i32 i32) (result i32)))
        (import "candela_1" "firmware" (func $firmware (param i32 i32 i32) (result i32)))
        (import "candela_1" "progress" (func $progress (param i32)))
        (memory (export "memory") 1)
        (data (i32.const 0) "{\"firmware\":\"1.0.0\",\"zones\":[{\"name\":\"a\",\"leds\":1}]}")
        (data (i32.const 3000) "\00\80") (data (i32.const 3010) "\00\b0") (data (i32.const 2048) "\00\b1") (data (i32.const 3020) "\00\b3")
        (func (export "candela_buffer") (param i32) (result i32) i32.const 1024)
        (func (export "candela_open") (param i32) (result i32)
          (drop (call $send (i32.const 0) (i32.const 3000) (i32.const 2)))
          (if (i32.lt_s (call $receive (i32.const 0) (i32.const 3100) (i32.const 1) (i32.const 10)) (i32.const 0)) (then (return (i32.const 1))))
          (i32.store8 (i32.const 15) (i32.add (i32.const 48) (i32.load8_u (i32.const 3100))))
          (call $describe (i32.const 0) (i32.const 52)))
        (func (export "candela_update") (param i32) (result i32) (local $at i32) (local $n i32)
          ;; "product=hub_pro\nvid=1209\npid=0001\nmode=usual"
          (if (i32.eq (i32.load8_u (i32.const 1064)) (i32.const 115))
            (then (return (i32.ne (call $send (i32.const 0) (i32.const 3010) (i32.const 2)) (i32.const 2)))))
          (loop $more
            (local.set $n (call $firmware (local.get $at) (i32.const 2050) (i32.const 32)))
            (if (i32.gt_s (local.get $n) (i32.const 0)) (then
              (if (i32.lt_s (call $send (i32.const 0) (i32.const 2048) (i32.add (local.get $n) (i32.const 2))) (i32.const 0)) (then (return (i32.const 1))))
              (local.set $at (i32.add (local.get $at) (local.get $n)))
              (call $progress (i32.div_u (local.get $at) (i32.const 10)))
              (br $more))))
          (i32.ne (call $send (i32.const 0) (i32.const 3020) (i32.const 2)) (i32.const 2))))"#;

    /// The device: its firmware is a file of 1000 bytes that ends in its number.
    #[derive(Default)]
    struct Hub {
        number: u8,
        updating: bool,
        got: Vec<u8>,
        /// How many more messages it takes until its plug is pulled.
        plug: Option<usize>,
        /// Looks until it is back.
        away: u32,
        answer: bool,
        begun: usize,
        /// Whole files it takes without leaving update mode, before one it keeps.
        refuses: usize,
    }

    #[derive(Clone)]
    struct Io(Arc<Mutex<Hub>>);

    impl HidIo for Io {
        fn write(&mut self, data: &[u8]) -> DeviceResult<usize> {
            let mut h = self.0.lock().unwrap();
            if h.away > 0 || h.plug == Some(0) {
                h.plug = Some(0);
                return Err(DeviceError::Disconnected);
            }
            h.plug = h.plug.map(|n| n - 1);
            match (data[1], h.updating) {
                (0x80, false) => h.answer = true,
                (0xB0, false) => (h.updating, h.away, h.number, h.begun) = (true, 3, 0, h.begun + 1),
                (0xB1, true) => h.got.extend(&data[2..]),
                (0xB3, true) => {
                    let got = std::mem::take(&mut h.got);
                    if got.len() == 1000 && h.refuses > 0 {
                        h.refuses -= 1;
                    } else if got.len() == 1000 {
                        (h.updating, h.away, h.number) = (false, 3, got[999]);
                    }
                }
                other => panic!("{other:02x?}"),
            }
            Ok(data.len())
        }
        fn read_timeout(&mut self, buf: &mut [u8], _: i32) -> DeviceResult<usize> {
            let mut h = self.0.lock().unwrap();
            if !std::mem::take(&mut h.answer) {
                return Err(DeviceError::Timeout);
            }
            buf[0] = h.number;
            Ok(1)
        }
        fn send_feature_report(&mut self, _: &[u8]) -> DeviceResult<()> {
            unreachable!()
        }
        fn get_feature_report(&mut self, _: &mut [u8]) -> DeviceResult<usize> {
            unreachable!()
        }
    }

    struct Desk {
        hub: Arc<Mutex<Hub>>,
        drive: Rc<RefCell<Option<PathBuf>>>,
        /// The drive is another device's.
        another: bool,
        again: bool,
        waited: Duration,
        /// The desk's clock starts here, and moves with the waits and the looks.
        t0: Instant,
        /// How long each look at the device takes (opening the module).
        look: Duration,
    }

    impl Bus for Desk {
        fn device(&mut self, _: &Product) -> Result<Option<Present>, String> {
            self.waited += self.look;
            let mut h = self.hub.lock().unwrap();
            if h.away > 0 {
                h.away -= 1;
                return Ok(None);
            }
            if h.updating && self.drive.borrow().is_some() {
                return Ok(None);
            }
            let mode = if h.updating { Mode::Update } else { Mode::Usual };
            let pid = if h.updating { 2 } else { 1 };
            let found = Found { vid: 0x1209, pid, ..Found::default() };
            Ok((h.plug != Some(0)).then(|| Present { mode, found, io: Connection::new(Some(Box::new(Io(Arc::clone(&self.hub)))), None) }))
        }
        fn is_there(&mut self, _: &Product) -> Result<bool, String> {
            let h = self.hub.lock().unwrap();
            Ok(h.plug != Some(0) && !(h.updating && self.drive.borrow().is_some()))
        }
        fn drive(&mut self, _: &str) -> Result<Option<PathBuf>, String> {
            Ok(self.drive.borrow().clone().filter(|_| self.another || self.hub.lock().unwrap().updating))
        }
        fn wait(&mut self, time: Duration) {
            self.waited += time;
        }
        fn now(&mut self) -> Instant {
            self.t0 + self.waited
        }
    }

    fn package(update: Value) -> Result<Package, String> {
        let manifest = json!({
            "format": crate::manifest::FORMAT_2, "maker": "example", "name": "Example", "version": "1.0.0",
            "products": [{ "id": "hub_pro", "name": "Hub Pro", "usb": [{ "vid": "1209", "pid": "0001" }], "module": "hub.wasm",
                "messages": [{ "report": "output", "starts": "00 80", "length": 2 }], "update": update }]
        });
        crate::Manifest::parse(manifest.to_string().as_bytes())?;
        let mut files = files(&manifest);
        files.insert("hub.wasm".into(), wat::parse_str(MODULE).unwrap());
        Package::open(&seal(&SecretKey::new().unwrap(), &files))
    }

    fn by_module() -> Value {
        json!({ "recovers": "update_mode", "usb": [{ "vid": "1209", "pid": "0002" }],
            "messages": [{ "report": "output", "starts": "00 b0", "length": 2 }, { "report": "output", "starts": "00 b1", "length": 34 },
                { "report": "output", "starts": "00 b3", "length": 2 }] })
    }

    fn desk() -> Desk {
        Desk { hub: Arc::new(Mutex::new(Hub { number: 2, ..Hub::default() })), drive: Rc::default(), another: false, again: false, waited: Duration::ZERO, t0: Instant::now(), look: Duration::ZERO }
    }

    /// Installs a file with version 1.4.0 as version `to`.
    fn installed(package: &Package, desk: &mut Desk, to: &str, file: &[u8]) -> (Result<(), String>, Arc<Progress>) {
        let progress = Arc::<Progress>::default();
        let job = Job {
            package,
            product: &package.manifest.products[0],
            to: FirmwareVersion::parse(to).unwrap(),
            firmware: file.into(),
            progress: Arc::clone(&progress),
            again: desk.again,
        };
        (run(&job, desk), progress)
    }

    #[test]
    fn a_device_is_updated_through_its_update_mode() {
        let package = package(by_module()).unwrap();
        let mut desk = desk();
        let (done, progress) = installed(&package, &mut desk, "1.4", &[4; 1000]);
        assert_eq!(done, Ok(()));
        assert!(progress.wrote() && progress.restarting() && progress.percent() == 100);
        let hub = desk.hub.lock().unwrap();
        assert_eq!((hub.number, hub.updating, hub.begun), (4, false, 1));
        assert!(desk.waited < Duration::from_secs(10), "{:?}", desk.waited);
    }

    #[test]
    fn an_update_that_is_cut_off_anywhere_can_be_repeated() {
        let package = package(by_module()).unwrap();
        let mut whole = 0;
        for plug in 0.. {
            let mut desk = desk();
            desk.hub.lock().unwrap().plug = Some(plug);
            let (done, _) = installed(&package, &mut desk, "1.4.0", &[4; 1000]);
            whole = plug;
            let Err(why) = done else { break };
            assert!(why.contains("unplugged") || why.contains("didn't come back"), "after {plug} messages: {why}");
            // The power is back.
            let mut hub = desk.hub.lock().unwrap();
            (hub.plug, hub.away) = (None, 0);
            hub.got.clear();
            drop(hub);
            assert_eq!(installed(&package, &mut desk, "1.4.0", &[4; 1000]).0, Ok(()), "cut off after {plug} messages");
        }
        // To update mode, 32 parts, the end, and the question for its version.
        assert_eq!(whole, 1 + 32 + 1 + 1);
    }

    #[test]
    fn a_device_that_takes_the_file_only_at_the_last_call_is_done() {
        let package = package(by_module()).unwrap();
        // To update mode, then the file three times: the third is kept.
        let mut desk = desk();
        desk.hub.lock().unwrap().refuses = 2;
        let (done, _) = installed(&package, &mut desk, "1.4.0", &[4; 1000]);
        assert_eq!(done, Ok(()));
        assert_eq!(desk.hub.lock().unwrap().number, 4);
        // One more refusal: four calls aren't enough, and that is said.
        let mut more = self::desk();
        more.hub.lock().unwrap().refuses = 3;
        let (done, _) = installed(&package, &mut more, "1.4.0", &[4; 1000]);
        assert!(done.unwrap_err().contains("still doesn't have the new version"));
    }

    #[test]
    fn the_wait_for_the_device_goes_by_the_clock() {
        let package = package(by_module()).unwrap();
        // It never comes back with the new version, and each look takes 5 seconds.
        let mut desk = desk();
        desk.look = Duration::from_secs(5);
        let (done, _) = installed(&package, &mut desk, "1.5.0", &[4; 1000]);
        assert!(done.unwrap_err().contains("still says that it has version 1.4.0"));
        // The first call, the second, then 90 seconds and one look past them.
        assert!(desk.waited < Duration::from_secs(150), "{:?}", desk.waited);
    }

    #[test]
    fn only_the_devices_own_word_counts() {
        let package = package(by_module()).unwrap();
        // The file holds another version than the list says.
        let (done, _) = installed(&package, &mut desk(), "1.5.0", &[4; 1000]);
        assert!(done.as_ref().unwrap_err().contains("still says that it has version 1.4.0"), "{done:?}");
        // One that isn't whole never makes the device leave update mode.
        let mut desk = desk();
        let (done, _) = installed(&package, &mut desk, "1.4.0", &[4; 999]);
        assert!(done.unwrap_err().contains("still doesn't have the new version"));
        assert!(desk.hub.lock().unwrap().updating);
    }

    #[test]
    fn a_device_that_becomes_a_drive_gets_the_file() {
        let uf2 = json!({ "recovers": "update_mode", "drive": "HUB-PRO", "begin": { "report": "output", "data": "00 b0", "length": 2 } });
        let package = package(uf2).unwrap();
        let dir = std::env::temp_dir().join(format!("candela-uf2-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut block = [0u8; 512];
        block[..8].copy_from_slice(b"UF2\nWQ]\x9e");
        block[508..].copy_from_slice(&[0x30, 0x6F, 0xB1, 0x0A]);
        let file = block.repeat(3);
        let mut d = desk();
        *d.drive.borrow_mut() = Some(dir.clone());
        assert!(installed(&package, &mut d, "1.4.0", &file[1..]).0.unwrap_err().contains("UF2"));
        d.another = true;
        for again in [false, true] {
            d.again = again;
            assert!(installed(&package, &mut d, "1.4.0", &file).0.unwrap_err().contains("it isn't this device"));
        }
        (d.another, d.again) = (false, false);
        // A link on the drive leads nowhere.
        #[cfg(unix)]
        std::os::unix::fs::symlink(dir.join("mine.txt"), dir.join("candela.uf2")).unwrap();
        std::fs::write(dir.join("mine.txt"), "mine").unwrap();
        // (This one never restarts by itself: what is copied is looked at.)
        assert!(installed(&package, &mut d, "1.4.0", &file).0.is_err());
        assert_eq!(std::fs::read(dir.join("candela.uf2")).unwrap(), file);
        assert_eq!(std::fs::read(dir.join("mine.txt")).unwrap(), b"mine");
        assert_eq!(d.hub.lock().unwrap().begun, 1);
        // It is a drive already: only one whose update was cut off is taken for it, and
        // nothing is sent.
        assert!(installed(&package, &mut d, "1.4.0", &file).0.unwrap_err().contains("it isn't this device"));
        d.again = true;
        d.hub.lock().unwrap().number = 4;
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(installed(&package, &mut d, "1.4.0", &file).0.unwrap_err().contains("candela.uf2"));
        assert_eq!(d.hub.lock().unwrap().begun, 1);
    }

    #[test]
    fn a_product_says_how_it_recovers() {
        let with = |key: &str, value: Value| {
            let mut u = by_module();
            u[key] = value;
            package(u).err()
        };
        assert_eq!(with("minutes", json!(10)), None);
        for (key, value) in [
            ("recovers", json!("hopefully")),
            ("minutes", json!(31)),
            ("messages", json!([])),
            ("messages", json!([{ "report": "output", "starts": "00 b1", "length": 34, "stores": true }])),
            ("drive", json!("X")),
            ("usb", json!([{ "vid": "1209", "pid": "0002", "usage_page": "0001", "usage": "0006" }])),
        ] {
            assert!(with(key, value.clone()).is_some(), "{key} {value}");
        }
    }

    #[test]
    fn an_update_stays_away_from_what_has_a_limit() {
        let with = |starts: &str, update: Value| {
            let manifest = json!({
                "format": crate::manifest::FORMAT_2, "maker": "example", "name": "Example", "version": "1.0.0",
                "products": [{ "id": "hub_pro", "name": "Hub Pro", "usb": [{ "vid": "1209", "pid": "0001" }], "module": "hub.wasm",
                    "messages": [{ "report": "output", "starts": "00 80", "length": 2 }, { "report": "output", "starts": starts, "length": 9, "stores": true }],
                    "update": update }]
            });
            crate::Manifest::parse(manifest.to_string().as_bytes())
        };
        let drive = json!({ "recovers": "update_mode", "drive": "HUB-PRO", "begin": { "report": "output_control", "data": "00 b0", "length": 3 } });
        for (update, free, taken) in [(by_module(), "00 b2", "00 b1 05"), (drive, "00 b0 01", "00 b0 00")] {
            assert!(with(free, update.clone()).is_ok(), "{free}");
            let refused = with(taken, update).unwrap_err();
            assert!(refused.contains("which has a limit"), "{refused}");
        }
        // Its data has to be as long as the product's that begins alike.
        let begins = |length: usize| {
            let drive = json!({ "recovers": "update_mode", "drive": "HUB", "begin": { "report": "data", "data": "10 01", "length": length } });
            let manifest = json!({
                "format": crate::manifest::FORMAT_2, "maker": "example", "name": "Example", "version": "1.0.0",
                "products": [{ "id": "hub_pro", "name": "Hub Pro", "usb": [{ "vid": "1209", "pid": "0001", "by": "bulk" }], "module": "hub.wasm",
                    "messages": [{ "report": "data", "starts": "10", "length": 9 }, { "report": "data", "starts": "20", "length": 9, "stores": true }],
                    "update": drive }]
            });
            crate::Manifest::parse(manifest.to_string().as_bytes()).map(|_| ())
        };
        assert_eq!(begins(9), Ok(()));
        assert!(begins(8).unwrap_err().contains("different lengths"));
        // The ids it has in update mode count as the package's own, and a new one is said.
        let (m, mut old) = (with("00 b2", by_module()).unwrap(), with("00 b2", by_module()).unwrap());
        assert!(m.usb_ids().contains(&(0x1209, 2)));
        old.products[0].update.as_mut().unwrap().usb.clear();
        let more = m.more_than(&old);
        assert!(more.contains(&crate::manifest::More::Usb { id: "1209:0002".into() }), "{more:?}");
    }
}
