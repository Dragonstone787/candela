//! Test doubles: a scripted bus with simulated devices, simulated ENE and Corsair
//! controllers, and a fake system mutex. Nothing here touches hardware.

use crate::bus::{Bus, Checked, Op, Reply, abandoned_error, run_checked};
use crate::corsair_dram::crc8;
use crate::sysmutex::{Acquired, SystemMutex};
use candela_core::{DeviceError, DeviceResult};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// A device on the mock bus.
pub trait SimDevice: Send {
    fn handle(&mut self, op: &Op) -> DeviceResult<Reply>;
}

impl<F> SimDevice for F
where
    F: FnMut(&Op) -> DeviceResult<Reply> + Send,
{
    fn handle(&mut self, op: &Op) -> DeviceResult<Reply> {
        self(op)
    }
}

/// Consulted before the devices; `Some` replaces the device's answer.
type Hook = Arc<dyn Fn(&Op) -> Option<DeviceResult<Reply>> + Send + Sync>;

/// Runs before each hold of the bus: another program's transactions in between.
type Between = Arc<dyn Fn() + Send + Sync>;

/// Says which holds miss the bus's lock ([`MockBus::set_lock_miss`]).
type LockMiss = Arc<dyn Fn(&[Op]) -> bool + Send + Sync>;

#[derive(Default)]
struct MockState {
    devices: BTreeMap<u8, Box<dyn SimDevice>>,
    log: Vec<Op>,
    /// The transactions asked for in each hold of the bus: one per
    /// [`Bus::execute`], one per [`Bus::execute_all`] sequence (which stops at its
    /// first failure).
    holds: Vec<Vec<Op>>,
    hook: Option<Hook>,
    between: Option<Between>,
    /// Set by [`MockBus::lose`]: every transaction is `Disconnected`, and this is
    /// why ([`Bus::lost_because`]).
    lost: Option<String>,
    lock_miss: Option<LockMiss>,
    /// The last hold missed the lock ([`Bus::lock_missed`]).
    missed: bool,
    /// Says which holds never reach the bus ([`MockBus::set_not_run`]).
    not_run: Option<LockMiss>,
    /// The last hold never reached the bus ([`Bus::not_run`]).
    unreached: bool,
}

/// A bus with simulated devices at fixed addresses. Every transaction is logged;
/// addresses without a device do not acknowledge (an I/O error). Clones share the
/// same state, so a test can keep one after moving another into a driver.
#[derive(Clone, Default)]
pub struct MockBus {
    label: String,
    state: Arc<Mutex<MockState>>,
    /// Its [`Bus::abandoned_count`].
    abandoned: Arc<AtomicU64>,
    /// Set by [`MockBus::abandon_mutex`]: the next hold takes an abandoned lock.
    abandon_next: Arc<AtomicBool>,
}

impl MockBus {
    pub fn new(label: &str) -> Self {
        Self {
            label: label.to_string(),
            state: Arc::default(),
            abandoned: Arc::default(),
            abandon_next: Arc::default(),
        }
    }

    /// The next hold of the bus takes its lock as if it came from a program that
    /// ended holding it: counted, and a sequence with a write in it sent through
    /// [`Bus::execute_all_unless_abandoned`] doesn't go out.
    pub fn abandon_mutex(&self) {
        self.abandon_next.store(true, Ordering::Release);
    }

    /// Every hold of the bus so far, in order (see [`Bus::execute_all`]): a
    /// sequence's transactions as they were asked for, a checked one's
    /// ([`Bus::execute_checked`]) as they went out, its tail included.
    pub fn holds(&self) -> Vec<Vec<Op>> {
        lock(&self.state).holds.clone()
    }

    /// Puts a simulated device at `addr`.
    pub fn attach(&self, addr: u8, device: impl SimDevice + 'static) {
        lock(&self.state).devices.insert(addr, Box::new(device));
    }

    /// Installs a hook that can fail or delay transactions.
    pub fn set_hook(
        &self,
        hook: impl Fn(&Op) -> Option<DeviceResult<Reply>> + Send + Sync + 'static,
    ) {
        lock(&self.state).hook = Some(Arc::new(hook));
    }

    pub fn clear_hook(&self) {
        lock(&self.state).hook = None;
    }

    /// The bus is lost from now on, as a backend whose handle the driver
    /// invalidated: every transaction answers `Disconnected` and the backend says
    /// `why` ([`Bus::lost_because`]).
    pub fn lose(&self, why: &str) {
        lock(&self.state).lost = Some(why.to_string());
    }

    /// Another program keeps the bus's lock for every hold `miss` says yes to, as
    /// a sensor tool holding the global SMBus mutex past PawnIO's wait: such a hold
    /// sends nothing, isn't logged, and answers [`DeviceError::Timeout`] with
    /// [`Bus::lock_missed`] set.
    pub fn set_lock_miss(&self, miss: impl Fn(&[Op]) -> bool + Send + Sync + 'static) {
        lock(&self.state).lock_miss = Some(Arc::new(miss));
    }

    pub fn clear_lock_miss(&self) {
        lock(&self.state).lock_miss = None;
    }

    /// The backend can't reach the bus for every hold `not_run` says yes to, as
    /// PawnIO while the memory bus is paused: such a hold sends nothing, isn't
    /// logged, and answers an I/O error with [`Bus::not_run`] set.
    pub fn set_not_run(&self, not_run: impl Fn(&[Op]) -> bool + Send + Sync + 'static) {
        lock(&self.state).not_run = Some(Arc::new(not_run));
    }

    /// Installs what another program does on the bus between two holds of it
    /// (with PawnIO, between two holds of the global SMBus mutex).
    pub fn set_between(&self, between: impl Fn() + Send + Sync + 'static) {
        lock(&self.state).between = Some(Arc::new(between));
    }

    /// Every transaction so far, in order.
    pub fn log(&self) -> Vec<Op> {
        lock(&self.state).log.clone()
    }

    /// Returns and clears the log (and the holds).
    pub fn take_log(&self) -> Vec<Op> {
        let mut state = lock(&self.state);
        state.holds.clear();
        std::mem::take(&mut state.log)
    }
}

impl MockBus {
    /// One hold of the bus: `ops` in order, stopping at the first failure.
    fn hold(&mut self, ops: &[Op], unless_abandoned: bool) -> DeviceResult<Vec<Reply>> {
        let miss = lock(&self.state).lock_miss.clone();
        let missed = miss.is_some_and(|miss| miss(ops));
        lock(&self.state).missed = missed;
        if missed {
            return Err(DeviceError::Timeout);
        }
        let not_run = lock(&self.state).not_run.clone();
        let unreached = not_run.is_some_and(|not_run| not_run(ops));
        lock(&self.state).unreached = unreached;
        if unreached {
            return Err(DeviceError::Io("the bus is paused (mock)".into()));
        }
        if self.abandon_next.swap(false, Ordering::AcqRel) {
            self.abandoned.fetch_add(1, Ordering::AcqRel);
            if unless_abandoned && ops.iter().any(Op::is_write) {
                return Err(abandoned_error());
            }
        }
        let between = lock(&self.state).between.clone();
        if let Some(other) = between {
            other();
        }
        lock(&self.state).holds.push(ops.to_vec());
        ops.iter().map(|op| self.one(op)).collect()
    }

    fn one(&mut self, op: &Op) -> DeviceResult<Reply> {
        let hook = {
            let mut state = lock(&self.state);
            if state.lost.is_some() {
                return Err(DeviceError::Disconnected);
            }
            state.log.push(op.clone());
            state.hook.clone()
        };
        if let Some(result) = hook.and_then(|h| h(op)) {
            return result;
        }
        let mut state = lock(&self.state);
        match state.devices.get_mut(&op.addr()) {
            Some(device) => device.handle(op),
            None => Err(DeviceError::Io(format!(
                "no device acknowledged address 0x{:02x}",
                op.addr()
            ))),
        }
    }
}

impl Bus for MockBus {
    fn describe(&self) -> String {
        self.label.clone()
    }

    fn execute(&mut self, op: &Op) -> DeviceResult<Reply> {
        self.hold(std::slice::from_ref(op), false)?
            .pop()
            .ok_or_else(|| DeviceError::Protocol("no reply".into()))
    }

    fn execute_all(&mut self, ops: &[Op]) -> DeviceResult<Vec<Reply>> {
        self.hold(ops, false)
    }

    fn execute_all_unless_abandoned(&mut self, ops: &[Op]) -> DeviceResult<Vec<Reply>> {
        self.hold(ops, true)
    }

    /// One hold, like [`Bus::execute_all`]'s.
    fn execute_checked(&mut self, seq: &Checked) -> DeviceResult<Vec<Reply>> {
        lock(&self.state).missed = false;
        lock(&self.state).unreached = false;
        let between = lock(&self.state).between.clone();
        if let Some(other) = between {
            other();
        }
        let mut sent = Vec::new();
        let result = run_checked(seq, |op| {
            sent.push(op.clone());
            self.one(op)
        });
        lock(&self.state).holds.push(sent);
        result
    }

    fn abandoned_count(&self) -> Option<Arc<AtomicU64>> {
        Some(Arc::clone(&self.abandoned))
    }

    fn lost_because(&self) -> Option<String> {
        lock(&self.state).lost.clone()
    }

    fn lock_missed(&self) -> bool {
        lock(&self.state).missed
    }

    fn not_run(&self) -> bool {
        lock(&self.state).unreached
    }
}

/// State of a [`SimEne`].
pub struct EneState {
    /// The 64 KiB register space.
    pub regs: Vec<u8>,
    /// Register pointer, set by a word write to command 0x00.
    pub pointer: u16,
    /// Whether it answers an SMBus "receive byte".
    pub answers_receive_byte: bool,
    /// Whether SMBus block writes work (some adapters only do byte writes).
    pub block_writes: bool,
}

/// A simulated ENE (ASUS Aura) controller: register pointer, byte reads and
/// writes, block writes, and the 0xA0..=0xAF identification pattern.
#[derive(Clone)]
pub struct SimEne {
    state: Arc<Mutex<EneState>>,
}

impl SimEne {
    /// A controller reporting `version`, with `config` as its configuration table.
    pub fn new(version: &str, config: &[u8]) -> Self {
        let mut regs = vec![0u8; 0x1_0000];
        regs[0x1000..0x1000 + version.len()].copy_from_slice(version.as_bytes());
        regs[0x1C00..0x1C00 + config.len()].copy_from_slice(config);
        Self {
            state: Arc::new(Mutex::new(EneState {
                regs,
                pointer: 0,
                answers_receive_byte: true,
                block_writes: true,
            })),
        }
    }

    pub fn state(&self) -> MutexGuard<'_, EneState> {
        lock(&self.state)
    }

    pub fn reg(&self, reg: u16) -> u8 {
        self.state().regs[usize::from(reg)]
    }
}

impl SimDevice for SimEne {
    fn handle(&mut self, op: &Op) -> DeviceResult<Reply> {
        let mut s = lock(&self.state);
        match op {
            Op::ReadByte { .. } if s.answers_receive_byte => Ok(Reply::Byte(0x00)),
            Op::ReadByteData { cmd: 0x81, .. } => Ok(Reply::Byte(s.regs[usize::from(s.pointer)])),
            Op::ReadByteData { cmd, .. } if (0xA0..=0xAF).contains(cmd) => {
                Ok(Reply::Byte(cmd - 0xA0))
            }
            Op::ReadByteData { cmd: 0x00, .. } => Ok(Reply::Byte(0x00)),
            Op::WriteWordData {
                cmd: 0x00, value, ..
            } => {
                s.pointer = value.swap_bytes();
                Ok(Reply::Done)
            }
            Op::WriteByteData {
                cmd: 0x01, value, ..
            } => {
                let p = s.pointer;
                s.regs[usize::from(p)] = *value;
                s.pointer = p.wrapping_add(1);
                Ok(Reply::Done)
            }
            Op::WriteBlockData {
                cmd: 0x03, data, ..
            } if s.block_writes => {
                for &b in data {
                    let p = s.pointer;
                    s.regs[usize::from(p)] = b;
                    s.pointer = p.wrapping_add(1);
                }
                Ok(Reply::Done)
            }
            Op::WriteBlockData { cmd: 0x03, .. } => Err(DeviceError::Unsupported(
                "adapter cannot do SMBus block writes".into(),
            )),
            other => Err(DeviceError::Io(format!(
                "ENE controller does not answer {other:?}"
            ))),
        }
    }
}

/// State of a [`SimCorsairDram`].
pub struct DramState {
    /// Values of registers 0x43 and 0x44.
    pub signature: (u8, u8),
    /// The 32-byte device information block.
    pub info: [u8; 32],
    /// Checksum to report instead of the correct one.
    pub bad_checksum: Option<u8>,
    info_selected: bool,
    read_index: usize,
    /// Every block written to the direct colour registers: (register, bytes).
    pub frames: Vec<(u8, Vec<u8>)>,
}

/// A simulated Corsair DDR5 lighting controller.
#[derive(Clone)]
pub struct SimCorsairDram {
    state: Arc<Mutex<DramState>>,
}

impl SimCorsairDram {
    /// A controller with Corsair's vendor id, `pid`, firmware 1.0.18 and `protocol`.
    pub fn new(pid: u16, protocol: u8) -> Self {
        let mut info = [0u8; 32];
        info[0..2].copy_from_slice(&0x1B1Cu16.to_le_bytes());
        info[2..4].copy_from_slice(&pid.to_le_bytes());
        info[8] = 0;
        info[9] = 1;
        info[10..12].copy_from_slice(&18u16.to_le_bytes());
        info[28] = protocol;
        Self {
            state: Arc::new(Mutex::new(DramState {
                signature: (0x1B, 0x04),
                info,
                bad_checksum: None,
                info_selected: false,
                read_index: 0,
                frames: Vec::new(),
            })),
        }
    }

    pub fn state(&self) -> MutexGuard<'_, DramState> {
        lock(&self.state)
    }

    pub fn frames(&self) -> Vec<(u8, Vec<u8>)> {
        self.state().frames.clone()
    }

    /// Another program reads a byte of the selected block, as iCUE reading the
    /// stick's information does: the read position moves on.
    pub fn other_program_reads(&self) {
        let mut s = self.state();
        if s.info_selected {
            s.read_index += 1;
        }
    }
}

/// A raw SMBIOS table as Windows gives it: an 8-byte header, a type 17 structure
/// for each of `sticks` (slot, memory type, maker, maker id; the part number a
/// Corsair one), an empty slot and the end structure.
pub fn smbios_table(sticks: &[(&str, u8, &str, [u8; 2])]) -> Vec<u8> {
    let parts: Vec<(&str, u8, &str, [u8; 2], &str)> =
        sticks.iter().map(|&(slot, kind, maker, id)| (slot, kind, maker, id, "CMP32GX5M2X6600C32")).collect();
    smbios_table_with_parts(&parts)
}

/// [`smbios_table`] with each stick's part number given.
pub fn smbios_table_with_parts(sticks: &[(&str, u8, &str, [u8; 2], &str)]) -> Vec<u8> {
    let mut raw = vec![0u8; 8];
    for (i, (slot, kind, maker, id, part)) in sticks.iter().enumerate() {
        let mut s = vec![0u8; 0x2E];
        s[0] = 17;
        s[1] = 0x2E;
        s[2] = i as u8;
        s[0x0C..0x0E].copy_from_slice(&16384u16.to_le_bytes());
        s[0x10] = 1;
        s[0x12] = *kind;
        s[0x17] = 2;
        s[0x1A] = 3;
        s[0x2C] = id[0];
        s[0x2D] = id[1];
        raw.extend(s);
        for text in [*slot, maker, part] {
            raw.extend(text.as_bytes());
            raw.push(0);
        }
        raw.push(0);
    }
    let mut empty = vec![0u8; 0x2E];
    empty[0] = 17;
    empty[1] = 0x2E;
    raw.extend(empty);
    raw.extend([0, 0]);
    raw.extend([127, 4, 0, 0, 0, 0]);
    raw
}

impl SimDevice for SimCorsairDram {
    fn handle(&mut self, op: &Op) -> DeviceResult<Reply> {
        let mut s = lock(&self.state);
        match op {
            Op::ReadByteData { cmd: 0x43, .. } => Ok(Reply::Byte(s.signature.0)),
            Op::ReadByteData { cmd: 0x44, .. } => Ok(Reply::Byte(s.signature.1)),
            Op::WriteByteData {
                cmd: 0x61,
                value: 0,
                ..
            } => {
                s.info_selected = true;
                Ok(Reply::Done)
            }
            Op::WriteByteData {
                cmd: 0x21,
                value: 0,
                ..
            } => {
                s.read_index = 0;
                Ok(Reply::Done)
            }
            Op::ReadByteData { cmd: 0x40, .. } if s.info_selected && s.read_index < 32 => {
                let b = s.info[s.read_index];
                s.read_index += 1;
                Ok(Reply::Byte(b))
            }
            Op::ReadByteData { cmd: 0x42, .. } => {
                Ok(Reply::Byte(s.bad_checksum.unwrap_or_else(|| crc8(&s.info))))
            }
            Op::WriteBlockData {
                cmd: cmd @ (0x31 | 0x32),
                data,
                ..
            } => {
                s.frames.push((*cmd, data.clone()));
                Ok(Reply::Done)
            }
            other => Err(DeviceError::Io(format!(
                "Corsair controller does not answer {other:?}"
            ))),
        }
    }
}

/// A [`SystemMutex`] that records what happens to it in a shared journal.
#[derive(Clone)]
pub struct FakeMutex {
    journal: Arc<Mutex<Vec<String>>>,
    outcome: Arc<Mutex<Option<Acquired>>>,
    held: Arc<Mutex<bool>>,
}

impl FakeMutex {
    /// A mutex that is always free; events go to `journal`.
    pub fn new(journal: Arc<Mutex<Vec<String>>>) -> Self {
        Self {
            journal,
            outcome: Arc::new(Mutex::new(Some(Acquired::Clean))),
            held: Arc::default(),
        }
    }

    /// What the next acquisitions return; `None` simulates another program holding
    /// the mutex until the timeout.
    pub fn set_outcome(&self, outcome: Option<Acquired>) {
        *lock(&self.outcome) = outcome;
    }

    pub fn is_held(&self) -> bool {
        *lock(&self.held)
    }
}

impl SystemMutex for FakeMutex {
    fn acquire(&self, timeout: Duration) -> DeviceResult<Acquired> {
        let outcome = *lock(&self.outcome);
        match outcome {
            Some(got) => {
                let mut held = lock(&self.held);
                assert!(!*held, "mutex acquired twice");
                *held = true;
                lock(&self.journal).push(format!("lock {got:?}"));
                Ok(got)
            }
            None => {
                lock(&self.journal).push(format!("lock timed out after {timeout:?}"));
                Err(DeviceError::Timeout)
            }
        }
    }

    fn release(&self) {
        let mut held = lock(&self.held);
        assert!(*held, "mutex released without being held");
        *held = false;
        lock(&self.journal).push("unlock".into());
    }
}
