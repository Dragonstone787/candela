//! Tests against a fake LPC bus: chips (configuration space, keys, the hardware
//! monitor's registers) behind a mock of the LpcIO module's functions, which
//! refuses ports outside the windows `find_bars` found as the real module does.
//! Every call goes to one journal, with the mutex's lock and unlock, in the
//! notation of section 13.

mod control;
mod gate;
mod golden;
mod misc;
mod msi;
mod third;
#[cfg(target_os = "linux")]
mod sysfs;

use super::Clock;
use super::board::{Board, Platform, Session};
use super::chips::BoardName;
use super::records::RecordFile;
use candela_smbus::mock::FakeMutex;
use candela_smbus::pawnio::{E_ACCESSDENIED, PawnIoExec};
use candela_smbus::sysmutex::SystemMutex;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

pub(super) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub(super) type Journal = Arc<Mutex<Vec<String>>>;

/// Time that moves only when something sleeps.
pub(super) struct FakeClock {
    now: Mutex<Instant>,
    journal: Journal,
}

impl FakeClock {
    pub(super) fn new(journal: Journal) -> Arc<Self> {
        Arc::new(Self {
            now: Mutex::new(Instant::now()),
            journal,
        })
    }

    pub(super) fn advance(&self, d: Duration) {
        *lock(&self.now) += d;
    }
}

impl Clock for FakeClock {
    fn now(&self) -> Instant {
        *lock(&self.now)
    }

    fn sleep(&self, d: Duration) {
        lock(&self.journal).push(format!("sleep {}ms", d.as_millis()));
        *lock(&self.now) += d;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Family {
    Nuvoton,
    Ite,
    Ec,
    Fintek,
}

/// One chip at a port pair.
pub(super) struct SioChip {
    pub family: Family,
    /// Configuration registers below 0x30 (0x20 and 0x21: the id).
    pub global: HashMap<u8, u8>,
    /// Per logical device: (device, register).
    pub ldn: HashMap<(u8, u8), u8>,
    pub selected: u8,
    keys: Vec<u8>,
    pub entered: bool,
    /// A second ITE chip: in configuration mode from the start.
    pub always_unlocked: bool,
    /// The IT8883 bridge: after the ITE key at 0x4E the id reads 0x8883.
    pub bridge_on_key: bool,
    pub base: u16,
    /// The hardware monitor: Nuvoton bank << 8 | register, ITE register, EC
    /// page << 8 | index.
    pub hm: HashMap<u16, u8>,
    index: u8,
    bank: u8,
    page: u8,
    /// EC: the page port reads busy this many more times.
    pub page_busy: u32,
    /// Mode and control writes don't stick (the board keeps control).
    pub board_keeps: bool,
    /// Nuvoton: the duty now follows the manual duty in manual mode.
    pub follows: bool,
    /// ITE: the index port gives this back instead of the register.
    pub echo_wrong: Option<u8>,
    /// Hardware monitor registers (as in `hm`) whose writes don't stick.
    pub ignores: Vec<u16>,
    /// Wrong reads to come: the next read of the register (as in `hm`) gives the
    /// value instead, once each.
    pub misreads: Vec<(u16, u8)>,
    /// EC layout: the fan engine (7.3.3.1).
    pub engine: FanEngine,
}

/// The EC layout's fan engine as 7.3.3.1 describes it: 0xCF8 reads 0x60 at rest
/// (no phase, locked, check finished); a request (0xA01 bit 7) opens a phase
/// (0xCF8 0x08, the request bit cleared, as on the board of 4.2); done (bit 6)
/// ends it (0xCF8 0x60, or 0xF4 when rejected; 0xA01 back to 0x00).
#[derive(Clone, Debug)]
pub(super) struct FanEngine {
    /// A request opens a phase.
    pub opens: bool,
    /// Done is answered.
    pub answers: bool,
    /// The next this many configurations are rejected.
    pub rejects: u32,
    /// The next this many phases close at their first channel write.
    pub loses: u32,
    /// A phase open now (another program's, question 50) closes after this many
    /// more reads of 0xCF8; none: it stays open.
    pub close_after: Option<u32>,
    /// The firmware writes this register when the next phase opens.
    pub on_open: Option<(u16, u8)>,
    /// The firmware writes these registers when it next accepts a change.
    pub on_done: Vec<(u16, u8)>,
    in_phase: bool,
}

impl Default for FanEngine {
    fn default() -> Self {
        Self {
            opens: true,
            answers: true,
            rejects: 0,
            loses: 0,
            close_after: None,
            on_open: None,
            on_done: Vec::new(),
            in_phase: false,
        }
    }
}

impl SioChip {
    fn new(family: Family, id: u16, device: u8, base: u16) -> Self {
        let mut global = HashMap::new();
        global.insert(0x20, (id >> 8) as u8);
        global.insert(0x21, id as u8);
        let mut ldn = HashMap::new();
        ldn.insert((device, 0x30), 0x01);
        ldn.insert((device, 0x60), (base >> 8) as u8);
        ldn.insert((device, 0x61), base as u8);
        Self {
            family,
            global,
            ldn,
            selected: 0,
            keys: Vec::new(),
            entered: false,
            always_unlocked: false,
            bridge_on_key: false,
            base,
            hm: HashMap::new(),
            index: 0,
            bank: 0,
            page: 0xFF,
            page_busy: 0,
            board_keeps: false,
            follows: true,
            echo_wrong: None,
            ignores: Vec::new(),
            misreads: Vec::new(),
            engine: FanEngine::default(),
        }
    }

    /// A Nuvoton classic chip with its vendor id and every header automatic
    /// (Smart Fan IV, tolerance 2) at duty 0x66.
    pub(super) fn nuvoton(id: u16, base: u16) -> Self {
        let mut c = Self::new(Family::Nuvoton, id, 0x0B, base);
        c.hm.insert(0x804F, 0x5C);
        c.hm.insert(0x004F, 0xA3);
        for (i, mode) in super::regs::nct::MODE.iter().enumerate() {
            c.hm.insert(*mode, 0x42);
            c.hm.insert(super::regs::nct::DUTY[i], 0x66);
        }
        c
    }

    pub(super) fn ite(id: u16, base: u16) -> Self {
        let mut c = Self::new(Family::Ite, id, 0x04, base);
        c.global.insert(0x22, 0x01);
        c.hm.insert(0x58, 0x90);
        c.hm.insert(0x00, 0x10);
        c.hm.insert(0x13, 0x77);
        // Outputs active high, as firmware sets them up (the polarity test, 4.4).
        c.hm.insert(0x14, 0x80);
        c.hm.insert(0x0C, 0x34);
        for (i, reg) in [0x15u16, 0x16, 0x17, 0x7F, 0xA7, 0xAF].iter().enumerate() {
            c.hm.insert(*reg, 0x80);
            c.hm.insert(u16::from(super::chips::ITE_DUTY[i]), 0x33);
        }
        c
    }

    pub(super) fn ec(id: u16, base: u16) -> Self {
        let mut c = Self::new(Family::Ec, id, 0x0B, base);
        c.hm.insert(0x602, 0x02);
        c.hm.insert(0x603, 0x01);
        // The fan engine at rest (4.2).
        c.hm.insert(0xCF8, 0x60);
        c.hm.insert(0xA01, 0x00);
        c
    }

    /// EC layout: a configuration phase someone else opened, closing after
    /// `close_after` more reads of 0xCF8 (none: it stays open).
    pub(super) fn open_phase(&mut self, close_after: Option<u32>) {
        self.hm.insert(0xCF8, 0x08);
        self.engine.in_phase = true;
        self.engine.close_after = close_after;
    }

    /// EC layout: a data write, through the fan engine.
    fn ec_data_write(&mut self, a: u16, v: u8) {
        if self.ignores.contains(&a) {
            return;
        }
        let was = self.hm.get(&0xA01).copied().unwrap_or(0);
        let e = &mut self.engine;
        if a != 0xA01 {
            self.hm.insert(a, v);
            if e.in_phase && e.loses > 0 {
                e.loses -= 1;
                e.in_phase = false;
                self.hm.insert(0xCF8, 0x60);
            }
            return;
        }
        if v & 0x80 != 0 && was & 0x80 == 0 && e.opens {
            e.in_phase = true;
            if let Some((a, v)) = e.on_open.take() {
                self.hm.insert(a, v);
            }
            self.hm.insert(0xA01, v & !0x80);
            self.hm.insert(0xCF8, 0x08);
        } else if v & 0x40 != 0 && was & 0x40 == 0 && e.in_phase && e.answers {
            e.in_phase = false;
            e.close_after = None;
            let status = if e.rejects > 0 {
                e.rejects -= 1;
                0xF4
            } else {
                0x60
            };
            let after = if status == 0x60 {
                std::mem::take(&mut e.on_done)
            } else {
                Vec::new()
            };
            self.hm.insert(0xA01, v & !0x40);
            self.hm.insert(0xCF8, status);
            for (a, v) in after {
                self.hm.insert(a, v);
            }
        } else {
            self.hm.insert(0xA01, v);
        }
    }

    /// EC layout: a read of 0xCF8 counts down a phase someone else holds open.
    fn ec_status_read(&mut self) {
        match self.engine.close_after {
            Some(0) => {
                self.engine.close_after = None;
                self.engine.in_phase = false;
                self.hm.insert(0xCF8, 0x60);
            }
            Some(n) => self.engine.close_after = Some(n - 1),
            None => {}
        }
    }

    pub(super) fn fintek(id: u16, base: u16) -> Self {
        let mut c = Self::new(Family::Fintek, id, 0x04, base);
        c.global.insert(0x23, 0x19);
        c.global.insert(0x24, 0x34);
        c
    }

    fn visible(&self) -> bool {
        self.entered || self.always_unlocked
    }

    fn locked_monitor(&self) -> bool {
        self.family == Family::Nuvoton && self.global.get(&0x28).copied().unwrap_or(0) & 0x10 != 0
    }

    fn config_read(&self, reg: u8) -> u8 {
        if !self.visible() {
            return 0xFF;
        }
        match reg {
            0x07 => self.selected,
            0x00..=0x2F => self.global.get(&reg).copied().unwrap_or(0),
            _ => self.ldn.get(&(self.selected, reg)).copied().unwrap_or(0),
        }
    }

    fn config_write(&mut self, reg: u8, value: u8) {
        if !self.visible() {
            return;
        }
        match reg {
            0x07 => self.selected = value,
            0x02 if self.family == Family::Ite && value == 0x02 => self.entered = false,
            0x00..=0x2F => {
                self.global.insert(reg, value);
            }
            _ => {
                self.ldn.insert((self.selected, reg), value);
            }
        }
    }

    fn key(&mut self, slot: u8, value: u8) {
        if value == 0xAA && matches!(self.family, Family::Nuvoton | Family::Fintek | Family::Ec) {
            self.entered = false;
            self.keys.clear();
            return;
        }
        self.keys.push(value);
        let ite_key: [u8; 4] = if slot == 0 {
            [0x87, 0x01, 0x55, 0x55]
        } else {
            [0x87, 0x01, 0x55, 0xAA]
        };
        if self.keys.ends_with(&[0x87, 0x87]) && self.family != Family::Ite {
            self.entered = true;
            self.keys.clear();
        } else if self.keys.ends_with(&ite_key) {
            if self.family == Family::Ite {
                self.entered = true;
            }
            if self.bridge_on_key {
                self.global.insert(0x20, 0x88);
                self.global.insert(0x21, 0x83);
            }
            self.keys.clear();
        }
    }

    fn misread(&mut self, a: u16) -> Option<u8> {
        let i = self.misreads.iter().position(|(r, _)| *r == a)?;
        Some(self.misreads.remove(i).1)
    }

    fn window_read(&mut self, offset: u16) -> u8 {
        match (self.family, offset) {
            (_, _) if self.locked_monitor() => 0xFF,
            (Family::Nuvoton, 5) | (Family::Fintek, 5) => self.index,
            (Family::Nuvoton, 6) => {
                if self.index == 0x4E {
                    self.bank
                } else {
                    let a = u16::from(self.bank) << 8 | u16::from(self.index);
                    self.misread(a)
                        .unwrap_or_else(|| self.hm.get(&a).copied().unwrap_or(0))
                }
            }
            (Family::Ite, 5) => self.echo_wrong.unwrap_or(self.index),
            (Family::Ite, 6) => {
                let bank = self.hm.get(&0x06).copied().unwrap_or(0) & 0x60;
                if self.index != 0x06 && bank != 0 {
                    0xEE
                } else {
                    let a = u16::from(self.index);
                    self.misread(a)
                        .unwrap_or_else(|| self.hm.get(&a).copied().unwrap_or(0))
                }
            }
            (Family::Ec, 4) => {
                if self.page_busy > 0 {
                    self.page_busy -= 1;
                    0x01
                } else {
                    self.page
                }
            }
            (Family::Ec, 6) => {
                let a = u16::from(self.page) << 8 | u16::from(self.index);
                if a == 0xCF8 {
                    self.ec_status_read();
                }
                self.misread(a)
                    .unwrap_or_else(|| self.hm.get(&a).copied().unwrap_or(0))
            }
            (Family::Fintek, 6) => self.hm.get(&u16::from(self.index)).copied().unwrap_or(0),
            _ => 0xFF,
        }
    }

    fn window_write(&mut self, offset: u16, value: u8) {
        match (self.family, offset) {
            (_, 5) => self.index = value,
            (Family::Ec, 4) => self.page = value,
            (Family::Ec, 6) => {
                let a = u16::from(self.page) << 8 | u16::from(self.index);
                self.ec_data_write(a, value);
            }
            (Family::Nuvoton, 6) if self.index == 0x4E => self.bank = value,
            (Family::Nuvoton, 6) => {
                let a = u16::from(self.bank) << 8 | u16::from(self.index);
                if self.board_keeps && super::regs::nct::MODE.contains(&a) || self.ignores.contains(&a) {
                    return;
                }
                self.hm.insert(a, value);
                self.follow();
            }
            (Family::Ite, 6) => {
                let control = [0x15u8, 0x16, 0x17, 0x7F, 0xA7, 0xAF, 0x1E, 0x1F, 0x92];
                if control.contains(&self.index) && self.board_keeps
                    || self.ignores.contains(&u16::from(self.index))
                {
                    return;
                }
                self.hm.insert(u16::from(self.index), value);
            }
            _ => {}
        }
    }

    /// Nuvoton: the duty now of a manual header is its manual duty.
    fn follow(&mut self) {
        if !self.follows {
            return;
        }
        let nct = &super::regs::nct::MODE;
        for (i, mode) in nct.iter().enumerate() {
            if self.hm.get(mode).copied().unwrap_or(0) & 0x70 == 0 {
                let duty = self
                    .hm
                    .get(&super::regs::nct::DUTY[i])
                    .copied()
                    .unwrap_or(0);
                self.hm.insert(super::regs::nct::DUTY_NOW[i], duty);
            }
        }
    }
}

/// What the module instances share: the two port pairs and their chips.
#[derive(Default)]
pub(super) struct Bus {
    pub chips: [Option<SioChip>; 2],
    /// Port calls that fail with access denied (the 0.2.12 base problem).
    pub deny: Vec<u16>,
    /// The records file: the first write after it appears is marked in the
    /// journal ("records on disk").
    pub watch: Option<PathBuf>,
    /// Fails one port call (not access denied) after this many more succeed.
    pub fail_in: Option<usize>,
    seen: bool,
}

impl Bus {
    fn mark(&mut self, journal: &Journal) {
        if !self.seen && self.watch.as_ref().is_some_and(|p| p.exists()) {
            self.seen = true;
            lock(journal).push("records on disk".into());
        }
    }
}

/// One LpcIO module instance.
pub(super) struct FakeModule {
    bus: Arc<Mutex<Bus>>,
    journal: Journal,
    slot: Option<u8>,
    windows: Vec<u16>,
}

const E_NOT_FOUND: u32 = 0x8007_0490;
/// A port call that failed for another reason than access.
const E_FAIL: u32 = 0x8000_4005;

impl FakeModule {
    fn log(&self, line: String) {
        lock(&self.journal).push(line);
    }

    fn allowed(&self, port: u16) -> bool {
        let index = if self.slot == Some(1) { 0x4E } else { 0x2E };
        port == index || port == index + 1 || self.windows.contains(&(port & !7))
    }
}

impl PawnIoExec for FakeModule {
    fn execute(&mut self, function: &str, input: &[u64], output: &mut [u64]) -> Result<usize, i32> {
        let name = function.trim_start_matches("ioctl_");
        let mut bus = lock(&self.bus);
        if name.ends_with("outb") {
            bus.mark(&self.journal);
        }
        let deny = bus.deny.clone();
        let mut fail = false;
        if matches!(name, "pio_inb" | "pio_outb") {
            let port = input[0] as u16;
            if self.allowed(port) && !deny.contains(&port) {
                fail = bus.fail_in == Some(0);
                bus.fail_in = bus.fail_in.and_then(|n| n.checked_sub(1));
            }
        }
        let slot = self.slot;
        let chip = slot.and_then(|s| bus.chips[usize::from(s)].as_mut());
        match name {
            "select_slot" => {
                drop(bus);
                self.slot = Some(input[0] as u8);
                self.windows.clear();
                self.log(format!("select_slot [{}]", input[0]));
                Ok(0)
            }
            "find_bars" => {
                let found = chip.filter(|c| c.visible()).map(|c| {
                    // Every base register pair of every device (the NCT6701D's at
                    // 0x64 included).
                    let bases: Vec<u16> = c
                        .ldn
                        .iter()
                        .filter(|((_, r), _)| *r == 0x60 || *r == 0x64)
                        .map(|((d, r), hi)| {
                            u16::from(*hi) << 8
                                | u16::from(c.ldn.get(&(*d, r + 1)).copied().unwrap_or(0))
                        })
                        .map(|b| b & !7)
                        .filter(|b| *b >= 0x100)
                        .collect();
                    c.selected = 0xFE;
                    bases
                });
                drop(bus);
                self.log("find_bars".into());
                match found {
                    Some(bases) => {
                        self.windows = bases;
                        Ok(0)
                    }
                    None => Err(E_NOT_FOUND as i32),
                }
            }
            "superio_inb" => {
                let reg = input[0] as u8;
                let v = chip.map_or(0xFF, |c| c.config_read(reg));
                drop(bus);
                output[0] = u64::from(v);
                self.log(format!("superio_inb [{reg:02X}] = [{v:02X}]"));
                Ok(1)
            }
            "superio_inw" => {
                let reg = input[0] as u8;
                let v = chip.map_or(0xFFFF, |c| {
                    u16::from(c.config_read(reg)) << 8
                        | u16::from(c.config_read(reg.wrapping_add(1)))
                });
                drop(bus);
                output[0] = u64::from(v);
                self.log(format!("superio_inw [{reg:02X}] = [{v:X}]"));
                Ok(1)
            }
            "superio_outb" => {
                let (reg, v) = (input[0] as u8, input[1] as u8);
                if let Some(c) = chip {
                    c.config_write(reg, v);
                }
                drop(bus);
                self.log(format!("superio_outb [{reg:02X}, {v:02X}]"));
                Ok(0)
            }
            "pio_inb" | "pio_outb" => {
                let port = input[0] as u16;
                let denied = !self.allowed(port) || deny.contains(&port);
                if denied {
                    drop(bus);
                    self.log(format!("{name} [{port:X}] = denied"));
                    return Err(E_ACCESSDENIED as i32);
                }
                if fail {
                    drop(bus);
                    self.log(format!("{name} [{port:X}] = failed"));
                    return Err(E_FAIL as i32);
                }
                let index = if slot == Some(1) { 0x4E } else { 0x2E };
                if name == "pio_inb" {
                    let v = match chip {
                        Some(c) if c.base <= port && port < c.base + 8 => {
                            c.window_read(port - c.base)
                        }
                        _ => 0xFF,
                    };
                    drop(bus);
                    output[0] = u64::from(v);
                    self.log(format!("pio_inb [{port:X}] = [{v:02X}]"));
                    Ok(1)
                } else {
                    let v = input[1] as u8;
                    if let Some(c) = chip {
                        if port == index {
                            c.key(slot.unwrap_or(0), v);
                        } else if c.base <= port && port < c.base + 8 {
                            c.window_write(port - c.base, v);
                        }
                    }
                    drop(bus);
                    self.log(format!("pio_outb [{port:X}, {v:02X}]"));
                    Ok(0)
                }
            }
            _ => Err(E_NOT_FOUND as i32),
        }
    }
}

/// A PC around the fake bus.
pub(super) struct Rig {
    pub bus: Arc<Mutex<Bus>>,
    pub journal: Journal,
    pub clock: Arc<FakeClock>,
    pub mutex: FakeMutex,
    pub board: BoardName,
    pub records: PathBuf,
    pub session: Arc<Mutex<Session>>,
}

static NEXT: AtomicU64 = AtomicU64::new(0);

/// A folder of its own inside the checkout's target folder, removed with the test.
pub(super) struct Scratch(pub PathBuf);

impl Scratch {
    pub(super) fn new(what: &str) -> Self {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/superio-tests")
            .join(format!(
                "{what}-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::SeqCst)
            ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct FakePlatform {
    bus: Arc<Mutex<Bus>>,
    journal: Journal,
    clock: Arc<FakeClock>,
    mutex: FakeMutex,
    board: BoardName,
}

impl Platform for FakePlatform {
    fn module(&mut self) -> Result<Box<dyn PawnIoExec>, String> {
        Ok(Box::new(FakeModule {
            bus: Arc::clone(&self.bus),
            journal: Arc::clone(&self.journal),
            slot: None,
            windows: Vec::new(),
        }))
    }

    fn mutex(&mut self) -> Result<Box<dyn SystemMutex>, String> {
        Ok(Box::new(self.mutex.clone()))
    }

    fn board(&mut self) -> BoardName {
        self.board.clone()
    }

    fn clock(&self) -> Arc<dyn Clock> {
        Arc::clone(&self.clock) as Arc<dyn Clock>
    }
}

impl Rig {
    pub(super) fn new(scratch: &Scratch, slot0: Option<SioChip>, slot1: Option<SioChip>) -> Self {
        let journal: Journal = Arc::default();
        let records = scratch.0.join("superio-fans.json");
        let bus = Arc::new(Mutex::new(Bus {
            chips: [slot0, slot1],
            watch: Some(records.clone()),
            ..Bus::default()
        }));
        Self {
            bus,
            clock: FakeClock::new(Arc::clone(&journal)),
            mutex: FakeMutex::new(Arc::clone(&journal)),
            journal,
            board: BoardName::default(),
            records,
            session: Arc::default(),
        }
    }

    fn platform(&self) -> FakePlatform {
        FakePlatform {
            bus: Arc::clone(&self.bus),
            journal: Arc::clone(&self.journal),
            clock: Arc::clone(&self.clock),
            mutex: self.mutex.clone(),
            board: self.board.clone(),
        }
    }

    pub(super) fn open(&self) -> Board {
        Board::open(
            Box::new(self.platform()),
            Some(RecordFile::new(self.records.clone())),
            Arc::clone(&self.session),
        )
        .unwrap()
    }

    /// Opens the board again, as the device does after it let go of it.
    pub(super) fn opener(&self) -> super::board::Opener {
        let (platform, records, session) = (
            self.platform(),
            self.records.clone(),
            Arc::clone(&self.session),
        );
        let platform = Mutex::new(platform);
        Box::new(move || {
            let p = lock(&platform);
            let fresh = FakePlatform {
                bus: Arc::clone(&p.bus),
                journal: Arc::clone(&p.journal),
                clock: Arc::clone(&p.clock),
                mutex: p.mutex.clone(),
                board: p.board.clone(),
            };
            Board::open(
                Box::new(fresh),
                Some(RecordFile::new(records.clone())),
                Arc::clone(&session),
            )
            .map(|b| (Arc::new(Mutex::new(b)), true))
        })
    }

    /// A fan device over chip `ci` of a board opened now.
    pub(super) fn device(&self) -> (Arc<Mutex<Board>>, super::device::BoardFans) {
        let board = Arc::new(Mutex::new(self.open()));
        let backend = super::board::LpcBackend::new(Arc::clone(&board), 0, self.opener()).unwrap();
        (board, super::device::BoardFans::new(Box::new(backend)))
    }

    pub(super) fn chip<T>(&self, slot: usize, f: impl FnOnce(&mut SioChip) -> T) -> T {
        f(lock(&self.bus).chips[slot].as_mut().unwrap())
    }

    /// The journal since the last call, emptied.
    pub(super) fn take(&self) -> Vec<String> {
        std::mem::take(&mut *lock(&self.journal))
    }

    pub(super) fn records(&self) -> Vec<super::records::Record> {
        RecordFile::new(self.records.clone()).load()
    }
}

/// Every write that went out in `journal`.
pub(super) fn writes(journal: &[String]) -> Vec<String> {
    journal
        .iter()
        .filter(|l| l.starts_with("pio_outb") || l.starts_with("superio_outb"))
        .cloned()
        .collect()
}

/// Section 13's notation for a list of lines.
pub(super) fn lines(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_string)
        .collect()
}

/// The lines of one hold: from the `n`th "lock" to its "unlock".
pub(super) fn hold(journal: &[String], n: usize) -> Vec<String> {
    let start = journal
        .iter()
        .enumerate()
        .filter(|(_, l)| l.starts_with("lock"))
        .nth(n)
        .map(|(i, _)| i)
        .expect("no such hold");
    let end = journal[start..].iter().position(|l| l == "unlock").unwrap() + start;
    journal[start + 1..end].to_vec()
}

/// The EC-layout data writes in `journal` as (address, value), following the
/// page and index selections at the window at `base`.
pub(super) fn ec_data_writes(journal: &[String], base: u16) -> Vec<(u16, u8)> {
    let parse = |line: &str, port: u16| {
        line.strip_prefix(&format!("pio_outb [{port:X}, "))
            .and_then(|v| u8::from_str_radix(v.trim_end_matches(']'), 16).ok())
    };
    let (mut page, mut index) = (0xFFu8, 0u8);
    let mut out = Vec::new();
    for line in journal {
        if let Some(v) = parse(line, base + 4) {
            page = v;
        } else if let Some(v) = parse(line, base + 5) {
            index = v;
        } else if let Some(v) = parse(line, base + 6) {
            out.push((u16::from(page) << 8 | u16::from(index), v));
        }
    }
    out
}

/// The values written to ITE register `reg` of the window at `base` in `journal`
/// (a data write while `reg` was the index last selected).
pub(super) fn ite_data_writes(journal: &[String], base: u16, reg: u8) -> Vec<u8> {
    let (index, data) = (
        format!("pio_outb [{:X}, ", base + 5),
        format!("pio_outb [{:X}, ", base + 6),
    );
    let mut selected = None;
    let mut out = Vec::new();
    for line in journal {
        let value = |prefix: &str| {
            line.strip_prefix(prefix)
                .and_then(|v| u8::from_str_radix(v.trim_end_matches(']'), 16).ok())
        };
        if let Some(v) = value(&index) {
            selected = Some(v);
        } else if let Some(v) = value(&data)
            && selected == Some(reg)
        {
            out.push(v);
        }
    }
    out
}
