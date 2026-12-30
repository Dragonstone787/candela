//! The bus layer every driver talks through.
//!
//! Drivers never call a backend directly. They send [`Op`]s through a
//! [`SharedBus`], which hands them to the backend ([`Bus`]) on a thread of its own.
//! That gives every transaction a hard deadline (a hung driver call cannot block a
//! device worker forever), serialises devices that share one bus, and gives one
//! place the power to refuse addresses: a `SharedBus` only ever forwards
//! transactions to the addresses it was created for.
//!
//! The memory bus ([`SharedBus::spawn_memory`]) has a second barrier under every
//! driver's own: whatever its callers ask, nothing is written to the SPDs and
//! DDR5 hubs (0x50-0x57), and nothing at all goes to the DDR4 page and protection
//! commands (0x30-0x37) or to the DDR5 power chips (0x40-0x4F)
//! (docs/protocols/dram-lighting.md, section 11).

use candela_core::{DeviceError, DeviceResult};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

/// Longest SMBus block (data bytes after the length byte).
pub const SMBUS_BLOCK_MAX: usize = 32;
/// Longest plain I²C read the bus layer accepts.
pub const I2C_READ_MAX: usize = 64;
/// Longest plain I²C write: the packet with every LED of a Colorful card
/// ([`crate::colorful_gpu`]), which has to go out whole. What a platform can't send in one
/// transfer its backend refuses itself (AMD's Windows driver takes 12 bytes, PawnIO
/// has no plain transfers).
pub const I2C_WRITE_MAX: usize = 122;
/// Deadline for one transaction, from queueing it to its reply. It covers
/// waiting for the global SMBus mutex and for transactions queued ahead.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(5);

/// One bus transaction. Addresses are 7-bit. (As JSON: what goes to the process of
/// [`crate::card_bus`].)
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Op {
    /// SMBus "receive byte": a one-byte read without a command.
    ReadByte {
        addr: u8,
    },
    ReadByteData {
        addr: u8,
        cmd: u8,
    },
    WriteByteData {
        addr: u8,
        cmd: u8,
        value: u8,
    },
    ReadWordData {
        addr: u8,
        cmd: u8,
    },
    /// The low byte of `value` goes on the wire first (SMBus order).
    WriteWordData {
        addr: u8,
        cmd: u8,
        value: u16,
    },
    ReadBlockData {
        addr: u8,
        cmd: u8,
    },
    /// SMBus block write: the length byte is sent before `data` (1..=32 bytes).
    WriteBlockData {
        addr: u8,
        cmd: u8,
        data: Vec<u8>,
    },
    /// Plain I²C read of `len` bytes.
    I2cRead {
        addr: u8,
        len: usize,
    },
    /// I²C block read (Linux's `I2C_SMBUS_I2C_BLOCK_DATA`): the command byte, a
    /// repeated start, then `len` bytes (1..=32) with no length byte in front.
    ReadI2cBlock {
        addr: u8,
        cmd: u8,
        len: usize,
    },
    /// Plain I²C write.
    I2cWrite {
        addr: u8,
        data: Vec<u8>,
    },
}

impl Op {
    /// The 7-bit device address.
    pub fn addr(&self) -> u8 {
        match self {
            Op::ReadByte { addr }
            | Op::ReadByteData { addr, .. }
            | Op::WriteByteData { addr, .. }
            | Op::ReadWordData { addr, .. }
            | Op::WriteWordData { addr, .. }
            | Op::ReadBlockData { addr, .. }
            | Op::WriteBlockData { addr, .. }
            | Op::I2cRead { addr, .. }
            | Op::I2cWrite { addr, .. }
            | Op::ReadI2cBlock { addr, .. } => *addr,
        }
    }

    /// Whether the transaction writes to the device.
    pub fn is_write(&self) -> bool {
        matches!(
            self,
            Op::WriteByteData { .. }
                | Op::WriteWordData { .. }
                | Op::WriteBlockData { .. }
                | Op::I2cWrite { .. }
        )
    }

    /// Bytes the transaction puts on the wire: address bytes (two for reads with a
    /// command, because of the repeated start), command, length and data.
    pub fn wire_bytes(&self) -> usize {
        match self {
            Op::ReadByte { .. } => 2,
            Op::ReadByteData { .. } => 4,
            Op::WriteByteData { .. } => 3,
            Op::ReadWordData { .. } => 5,
            Op::WriteWordData { .. } => 4,
            Op::ReadBlockData { .. } => 4 + SMBUS_BLOCK_MAX,
            Op::WriteBlockData { data, .. } => 3 + data.len(),
            Op::I2cRead { len, .. } => 1 + len,
            Op::I2cWrite { data, .. } => 1 + data.len(),
            Op::ReadI2cBlock { len, .. } => 3 + len,
        }
    }

    /// Checks the address and lengths before anything reaches a backend.
    pub fn validate(&self) -> DeviceResult<()> {
        let addr = self.addr();
        if addr > 0x7F {
            return Err(DeviceError::Protocol(format!(
                "0x{addr:02x} is not a 7-bit address"
            )));
        }
        let bad_len = |what: &str, len: usize, max: usize| {
            Err(DeviceError::Protocol(format!(
                "{what} of {len} bytes (1..={max} allowed)"
            )))
        };
        match self {
            Op::WriteBlockData { data, .. } if data.is_empty() || data.len() > SMBUS_BLOCK_MAX => {
                bad_len("SMBus block", data.len(), SMBUS_BLOCK_MAX)
            }
            Op::I2cWrite { data, .. } if data.is_empty() || data.len() > I2C_WRITE_MAX => {
                bad_len("I2C write", data.len(), I2C_WRITE_MAX)
            }
            Op::I2cRead { len, .. } if *len == 0 || *len > I2C_READ_MAX => {
                bad_len("I2C read", *len, I2C_READ_MAX)
            }
            Op::ReadI2cBlock { len, .. } if *len == 0 || *len > SMBUS_BLOCK_MAX => {
                bad_len("I2C block read", *len, SMBUS_BLOCK_MAX)
            }
            _ => Ok(()),
        }
    }
}

/// What a transaction returned.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Reply {
    Done,
    Byte(u8),
    Word(u16),
    Block(Vec<u8>),
}

impl Reply {
    fn mismatch(self, wanted: &str) -> DeviceError {
        DeviceError::Protocol(format!("bus returned {self:?}, expected {wanted}"))
    }

    pub fn into_byte(self) -> DeviceResult<u8> {
        match self {
            Reply::Byte(b) => Ok(b),
            other => Err(other.mismatch("a byte")),
        }
    }

    pub fn into_word(self) -> DeviceResult<u16> {
        match self {
            Reply::Word(w) => Ok(w),
            other => Err(other.mismatch("a word")),
        }
    }

    pub fn into_block(self) -> DeviceResult<Vec<u8>> {
        match self {
            Reply::Block(b) => Ok(b),
            other => Err(other.mismatch("a block")),
        }
    }

    pub fn into_done(self) -> DeviceResult<()> {
        match self {
            Reply::Done => Ok(()),
            other => Err(other.mismatch("nothing")),
        }
    }
}

/// One step of a [`Checked`] sequence: a transaction and, for a read, the replies it
/// may give (empty: any).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    pub op: Op,
    pub expect: Vec<Reply>,
}

impl Step {
    /// A transaction whose reply isn't checked.
    pub fn plain(op: Op) -> Self {
        Self { op, expect: Vec::new() }
    }

    /// A read that must give one of `replies`.
    pub fn expecting(op: Op, replies: Vec<Reply>) -> Self {
        Self { op, expect: replies }
    }
}

/// A sequence that checks what it reads, run in one hold of the bus
/// ([`Bus::execute_checked`]). Data only, so that it crosses to the bus thread as
/// it is: its steps go out in order and stop after a read that gives a reply its
/// step doesn't expect (nothing after it goes out, the tail neither); when a step's
/// transaction fails after the first step went through, the tail goes out in the
/// same hold, stopping at its own first failure, and the step's error is returned.
/// When the first step fails nothing reached the device, and no tail goes out.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Checked {
    pub steps: Vec<Step>,
    pub tail: Vec<Op>,
}

impl Checked {
    /// Every transaction it may send: the steps, then the tail.
    pub fn ops(&self) -> impl Iterator<Item = &Op> {
        self.steps.iter().map(|step| &step.op).chain(&self.tail)
    }
}

/// What a [`Checked`] sequence gave.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CheckedReplies {
    /// Every step went through, with these replies.
    Done(Vec<Reply>),
    /// Step `step` read `reply`, which it doesn't expect; nothing after it went out.
    Unexpected { step: usize, reply: Reply },
}

/// Runs `seq` with `execute` as [`Checked`] says. The replies are those of every
/// step, or end with the one a step didn't expect.
pub fn run_checked(
    seq: &Checked,
    mut execute: impl FnMut(&Op) -> DeviceResult<Reply>,
) -> DeviceResult<Vec<Reply>> {
    let mut replies = Vec::with_capacity(seq.steps.len());
    for (n, step) in seq.steps.iter().enumerate() {
        match execute(&step.op) {
            Ok(reply) => {
                let unexpected = !step.expect.is_empty() && !step.expect.contains(&reply);
                replies.push(reply);
                if unexpected {
                    return Ok(replies);
                }
            }
            Err(e) => {
                if n > 0 {
                    for op in &seq.tail {
                        if let Err(tail) = execute(op) {
                            tracing::warn!("{op:?}, after a failed step ({e}): {tail}");
                            break;
                        }
                    }
                }
                return Err(e);
            }
        }
    }
    Ok(replies)
}

/// An SMBus/I²C backend: NVAPI, PawnIO, Linux i2c-dev or the test mock.
pub trait Bus: Send {
    /// Where the bus is, for device locations and notes.
    fn describe(&self) -> String;

    /// Runs one transaction. Backends bound every call themselves where they can
    /// (mutex waits, driver timeouts); [`SharedBus`] adds a deadline on top.
    fn execute(&mut self, op: &Op) -> DeviceResult<Reply>;

    /// Runs `ops` in order as one sequence, stopping at the first failure. A
    /// backend that shares the bus with other programs through a lock holds it for
    /// the whole sequence (PawnIO: the global SMBus mutex), so nothing else comes
    /// between a register pointer and the data it points to. Default: one
    /// transaction after the other.
    fn execute_all(&mut self, ops: &[Op]) -> DeviceResult<Vec<Reply>> {
        ops.iter().map(|op| self.execute(op)).collect()
    }

    /// [`Bus::execute_all`], except that a sequence with a write in it sends
    /// nothing when the bus's lock came from a program that ended while holding it
    /// (the bus's state is unknown then): the backend counts it
    /// ([`Bus::abandoned_count`]) and returns an error. Default, for backends
    /// without such a lock: [`Bus::execute_all`].
    fn execute_all_unless_abandoned(&mut self, ops: &[Op]) -> DeviceResult<Vec<Reply>> {
        self.execute_all(ops)
    }

    /// Runs `seq` ([`Checked`]) as one sequence, held as [`Bus::execute_all`] holds
    /// one where the backend does that itself ([`crate::ports::Locked`], which every
    /// graphics card's port has). Default: one transaction after the other
    /// ([`run_checked`]); PawnIO, whose memory devices don't use it, takes its mutex
    /// for each of them.
    fn execute_checked(&mut self, seq: &Checked) -> DeviceResult<Vec<Reply>> {
        run_checked(seq, |op| self.execute(op))
    }

    /// The times the backend took the bus's lock from a program that ended while
    /// holding it (see [`crate::sysmutex::Acquired::Abandoned`]). `None` for
    /// backends without such a lock.
    fn abandoned_count(&self) -> Option<Arc<AtomicU64>> {
        None
    }

    /// Whether the call that just answered [`DeviceError::Timeout`] never got the
    /// bus's lock: another program kept it longer than the backend waits (PawnIO:
    /// [`crate::sysmutex::LOCK_TIMEOUT`]), so nothing of it went out. Asked on the
    /// bus thread right after such an answer. Default, for backends without such a
    /// lock: no.
    fn lock_missed(&self) -> bool {
        false
    }

    /// Whether the call that just failed never reached the bus: the backend
    /// couldn't run it (PawnIO: its module, let go while the memory bus is paused,
    /// isn't opened during the pause or couldn't be opened again), so nothing of it
    /// went out. Asked on the bus thread right after a failure. Default: no.
    fn not_run(&self) -> bool {
        false
    }

    /// Why the bus answered [`DeviceError::Disconnected`] last, in a few plain
    /// words ("the NVIDIA driver invalidated its handle to the card (NVAPI status
    /// -10)"). Asked on the bus thread right after such an answer. Default: no
    /// more is known.
    fn lost_because(&self) -> Option<String> {
        None
    }

    /// Nothing came for the bus for a while ([`MEMORY_IDLE`], memory bus only): a
    /// backend may let go of what it holds while [`memory_bus_paused`]. Default:
    /// nothing.
    fn idle(&mut self) {}
}

impl<B: Bus + ?Sized> Bus for Box<B> {
    fn describe(&self) -> String {
        (**self).describe()
    }

    fn execute(&mut self, op: &Op) -> DeviceResult<Reply> {
        (**self).execute(op)
    }

    fn execute_all(&mut self, ops: &[Op]) -> DeviceResult<Vec<Reply>> {
        (**self).execute_all(ops)
    }

    fn execute_all_unless_abandoned(&mut self, ops: &[Op]) -> DeviceResult<Vec<Reply>> {
        (**self).execute_all_unless_abandoned(ops)
    }

    fn execute_checked(&mut self, seq: &Checked) -> DeviceResult<Vec<Reply>> {
        (**self).execute_checked(seq)
    }

    fn abandoned_count(&self) -> Option<Arc<AtomicU64>> {
        (**self).abandoned_count()
    }

    fn lock_missed(&self) -> bool {
        (**self).lock_missed()
    }

    fn not_run(&self) -> bool {
        (**self).not_run()
    }

    fn lost_because(&self) -> Option<String> {
        (**self).lost_because()
    }

    fn idle(&mut self) {
        (**self).idle();
    }
}

/// Set while every device on the memory bus is paused ([`pause_memory_bus`]).
static MEMORY_BUS_PAUSED: AtomicBool = AtomicBool::new(false);

/// Stops (`true`) or resumes (`false`) the memory bus's use of PawnIO's kernel
/// driver, as `candela_sensors::pause_kernel_access` does for the CPU temperature
/// and the Super I/O chip: once the bus has had nothing to do for [`MEMORY_IDLE`],
/// its backend closes its PawnIO handle, which unloads its module, and opens it
/// again for the first transaction after the pause; while paused it opens nothing.
/// The service sets it while an auto-profile rule pauses every device on the
/// memory bus. Returns the previous setting.
pub fn pause_memory_bus(paused: bool) -> bool {
    MEMORY_BUS_PAUSED.swap(paused, Ordering::SeqCst)
}

/// Whether the memory bus is paused ([`pause_memory_bus`]).
pub fn memory_bus_paused() -> bool {
    MEMORY_BUS_PAUSED.load(Ordering::SeqCst)
}

/// How long the memory bus waits with nothing to do before it calls [`Bus::idle`]:
/// what its devices send as they are paused goes out first.
pub const MEMORY_IDLE: Duration = Duration::from_secs(2);

/// Why a bus whose transaction missed its deadline is no longer used.
fn timed_out(timeout: Duration) -> String {
    format!(
        "a transaction on the bus took longer than {} s, so Candela closed the bus (the driver may have stalled)",
        timeout.as_secs_f32()
    )
}

/// The SPD EEPROMs (DDR4) and DDR5 hubs: never written on a memory bus.
pub const MEMORY_SPD: std::ops::RangeInclusive<u8> = 0x50..=0x57;
/// DDR4's page and write-protection commands (0x30-0x37), which reach every SPD
/// at once, DDR5's power chips (0x40-0x4F), and 0x20-0x23, where Crucial's sticks
/// and a board device sit (2.10 of docs/protocols/dram-lighting.md): never touched
/// on a memory bus.
pub const MEMORY_UNTOUCHED: [std::ops::RangeInclusive<u8>; 3] = [0x30..=0x37, 0x40..=0x4F, 0x20..=0x23];

/// Why a memory bus refuses `op` whoever sends it, if it does (section 11 of
/// docs/protocols/dram-lighting.md).
pub fn memory_bus_refuses(op: &Op) -> Option<&'static str> {
    let addr = op.addr();
    if MEMORY_UNTOUCHED.iter().any(|r| r.contains(&addr)) {
        Some("nothing goes to the SPDs' page and protection commands, to the DDR5 power chips or to 0x20-0x23")
    } else if MEMORY_SPD.contains(&addr) && op.is_write() {
        Some("nothing is ever written to an SPD or a DDR5 hub")
    } else {
        None
    }
}

/// How a hold of the bus failed, for a driver that tells a busy bus from a
/// transfer that failed ([`SharedBus::hold_unless_abandoned`]).
#[derive(Clone, Debug)]
pub enum HoldError {
    /// Nothing of the hold went out: another program kept the bus's lock longer
    /// than the backend waits ([`Bus::lock_missed`]). It says nothing about the
    /// devices on the bus. The other methods answer [`DeviceError::Timeout`] for it.
    LockMissed,
    /// Nothing of the hold went out: the backend couldn't reach the bus
    /// ([`Bus::not_run`]). It says nothing about the devices on the bus. The other
    /// methods answer the error itself.
    NotRun(DeviceError),
    /// Anything else, as the other methods answer it.
    Failed(DeviceError),
}

impl From<HoldError> for DeviceError {
    fn from(e: HoldError) -> Self {
        match e {
            HoldError::LockMissed => DeviceError::Timeout,
            HoldError::NotRun(e) | HoldError::Failed(e) => e,
        }
    }
}

/// The error of a sequence [`Bus::execute_all_unless_abandoned`] didn't send.
pub fn abandoned_error() -> DeviceError {
    DeviceError::Protocol(
        "the SMBus mutex came from a program that ended while holding it, so the bus's state is \
         unknown; nothing was written"
            .into(),
    )
}

/// Seconds `ops` keep the bus busy at `bus_hz` (9 bits per byte plus start and
/// stop), plus `overhead_per_op` seconds of host overhead per transaction.
pub fn bus_seconds(ops: &[Op], bus_hz: f64, overhead_per_op: f64) -> f64 {
    ops.iter()
        .map(|op| (op.wire_bytes() * 9 + 2) as f64 / bus_hz + overhead_per_op)
        .sum()
}

/// Highest frame rate that keeps one device's share of the bus at or below
/// `budget` (0..1), clamped to `min..=max`.
pub fn paced_fps(frame_seconds: f64, budget: f64, min: f32, max: f32) -> f32 {
    if frame_seconds <= 0.0 {
        return max;
    }
    ((budget / frame_seconds) as f32).clamp(min, max)
}

/// How the bus thread runs a [`Job`].
#[derive(Clone, PartialEq, Eq)]
enum Run {
    /// One transaction ([`Bus::execute`]).
    One,
    /// A sequence ([`Bus::execute_all`]).
    Sequence,
    /// A sequence that writes nothing after an abandoned lock
    /// ([`Bus::execute_all_unless_abandoned`]).
    UnlessAbandoned,
    /// A sequence that checks what it reads ([`Bus::execute_checked`]); the job's
    /// transactions are its steps and its tail, for the checks before it is sent.
    Checked(Checked),
}

/// One transaction, or a sequence of them run as one.
struct Job {
    ops: Vec<Op>,
    run: Run,
    reply: mpsc::SyncSender<Answer>,
}

/// What the bus thread answers a [`Job`].
struct Answer {
    result: DeviceResult<Vec<Reply>>,
    /// The result is a timeout of a hold that never got the bus's lock
    /// ([`Bus::lock_missed`]).
    lock_missed: bool,
    /// The result is a failure of a hold that never reached the bus
    /// ([`Bus::not_run`]).
    not_run: bool,
}

struct Inner {
    jobs: mpsc::Sender<Job>,
    label: String,
    allowed: Vec<u8>,
    timeout: Duration,
    /// Set once a transaction missed its deadline: the backend may still be stuck
    /// in it, so nothing else is sent until the next rescan. Shared by every
    /// handle of the bus, [`SharedBus::restricted`] ones included.
    dead: Arc<AtomicBool>,
    /// Why the bus was lost, when it was: the backend's [`Bus::lost_because`], a
    /// missed deadline or the bus thread gone. Shared like `dead`.
    lost: Arc<Mutex<Option<String>>>,
    /// The backend's [`Bus::abandoned_count`].
    abandoned: Option<Arc<AtomicU64>>,
    /// The memory bus: [`memory_bus_refuses`] holds for every handle.
    memory: bool,
}

impl Inner {
    /// Records why the bus was lost, unless that is known already.
    fn lose(&self, why: impl FnOnce() -> String) {
        let mut lost = self.lost.lock().unwrap_or_else(|e| e.into_inner());
        if lost.is_none() {
            *lost = Some(why());
        }
    }
}

/// A handle to a bus served by its own thread. Clones share the bus.
#[derive(Clone)]
pub struct SharedBus {
    inner: Arc<Inner>,
}

impl fmt::Debug for SharedBus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SharedBus")
            .field("label", &self.inner.label)
            .field("allowed", &self.inner.allowed)
            .finish()
    }
}

impl SharedBus {
    /// Starts a thread serving `bus`. Only transactions to `allowed` addresses are
    /// ever forwarded to it.
    pub fn spawn(bus: Box<dyn Bus>, allowed: &[u8]) -> DeviceResult<Self> {
        Self::spawn_with_timeout(bus, allowed, DEFAULT_TIMEOUT)
    }

    /// [`SharedBus::spawn`] for the memory SMBus: this handle and every one
    /// [`SharedBus::restricted`] makes from it refuse what [`memory_bus_refuses`]
    /// names, whatever `allowed` says.
    pub fn spawn_memory(bus: Box<dyn Bus>, allowed: &[u8]) -> DeviceResult<Self> {
        Self::spawn_inner(bus, allowed, DEFAULT_TIMEOUT, Some(MEMORY_IDLE))
    }

    /// Like [`SharedBus::spawn`] with a custom per-transaction deadline.
    pub fn spawn_with_timeout(
        bus: Box<dyn Bus>,
        allowed: &[u8],
        timeout: Duration,
    ) -> DeviceResult<Self> {
        Self::spawn_inner(bus, allowed, timeout, None)
    }

    /// `idle`: the memory bus, which tells its backend each time nothing came for
    /// that long ([`Bus::idle`]).
    fn spawn_inner(
        mut bus: Box<dyn Bus>,
        allowed: &[u8],
        timeout: Duration,
        idle: Option<Duration>,
    ) -> DeviceResult<Self> {
        let memory = idle.is_some();
        let label = bus.describe();
        let abandoned = bus.abandoned_count();
        let lost: Arc<Mutex<Option<String>>> = Arc::default();
        let lost_on_thread = Arc::clone(&lost);
        let (jobs, queue) = mpsc::channel::<Job>();
        std::thread::Builder::new()
            .name("candela-smbus".into())
            .spawn(move || {
                // Ends when every SharedBus clone is gone; dropping `bus` then
                // closes the backend's handles.
                loop {
                    let job = match idle {
                        Some(wait) => match queue.recv_timeout(wait) {
                            Ok(job) => job,
                            Err(RecvTimeoutError::Timeout) => {
                                bus.idle();
                                continue;
                            }
                            Err(RecvTimeoutError::Disconnected) => break,
                        },
                        None => match queue.recv() {
                            Ok(job) => job,
                            Err(_) => break,
                        },
                    };
                    let result = match (job.run, job.ops.as_slice()) {
                        (Run::Checked(seq), _) => bus.execute_checked(&seq),
                        (Run::One, [op]) => bus.execute(op).map(|r| vec![r]),
                        (Run::UnlessAbandoned, ops) => bus.execute_all_unless_abandoned(ops),
                        (_, ops) => bus.execute_all(ops),
                    };
                    // The backend lost the bus: why, while it still knows.
                    if matches!(result, Err(DeviceError::Disconnected))
                        && let Some(why) = bus.lost_because()
                    {
                        *lost_on_thread.lock().unwrap_or_else(|e| e.into_inner()) = Some(why);
                    }
                    // Another program kept the lock: asked while the backend knows.
                    let lock_missed = matches!(result, Err(DeviceError::Timeout)) && bus.lock_missed();
                    // Or it never reached the bus.
                    let not_run = result.is_err() && !lock_missed && bus.not_run();
                    let _ = job.reply.send(Answer { result, lock_missed, not_run });
                }
            })
            .map_err(|e| DeviceError::Io(format!("cannot start the bus thread: {e}")))?;
        Ok(Self {
            inner: Arc::new(Inner {
                jobs,
                label,
                allowed: allowed.to_vec(),
                timeout,
                dead: Arc::new(AtomicBool::new(false)),
                lost,
                abandoned,
                memory,
            }),
        })
    }

    /// Another handle to the same bus (same thread, same deadline) that only
    /// forwards transactions to those of `allowed` this handle allows too: a
    /// driver gives each device a handle for its own addresses.
    pub fn restricted(&self, allowed: &[u8]) -> SharedBus {
        let inner = &*self.inner;
        let mut narrower: Vec<u8> = allowed
            .iter()
            .copied()
            .filter(|a| inner.allowed.contains(a))
            .collect();
        narrower.sort_unstable();
        narrower.dedup();
        SharedBus {
            inner: Arc::new(Inner {
                jobs: inner.jobs.clone(),
                label: inner.label.clone(),
                allowed: narrower,
                timeout: inner.timeout,
                dead: Arc::clone(&inner.dead),
                lost: Arc::clone(&inner.lost),
                abandoned: inner.abandoned.clone(),
                memory: inner.memory,
            }),
        }
    }

    /// Whether this is the memory bus ([`SharedBus::spawn_memory`]).
    pub fn is_memory_bus(&self) -> bool {
        self.inner.memory
    }

    /// The addresses this handle forwards transactions to.
    pub fn allowed(&self) -> &[u8] {
        &self.inner.allowed
    }

    /// The times the backend took the bus's lock from a program that ended while
    /// holding it, since the bus was opened (0 for backends without such a lock).
    pub fn abandoned_count(&self) -> u64 {
        self.inner
            .abandoned
            .as_ref()
            .map_or(0, |n| n.load(Ordering::Acquire))
    }

    /// Whether that happened at all since the bus was opened.
    pub fn mutex_abandoned(&self) -> bool {
        self.abandoned_count() > 0
    }

    /// Whether a transaction missed its deadline, so nothing is sent any more
    /// (until the next rescan opens the bus again).
    pub fn is_dead(&self) -> bool {
        self.inner.dead.load(Ordering::Acquire)
    }

    /// Why the bus was lost (a transaction missed its deadline, the backend's
    /// handle went stale, the bus thread ended), once it answered
    /// [`DeviceError::Disconnected`]; `None` while it works.
    pub fn lost_because(&self) -> Option<String> {
        let lost = self.inner.lost.lock().unwrap_or_else(|e| e.into_inner()).clone();
        lost.or_else(|| self.is_dead().then(|| timed_out(self.inner.timeout)))
    }

    /// Where the bus is.
    pub fn label(&self) -> &str {
        &self.inner.label
    }

    /// Runs one transaction on the bus thread and waits for its reply.
    pub fn execute(&self, op: Op) -> DeviceResult<Reply> {
        let mut replies = self.run(vec![op], Run::One)?;
        replies
            .pop()
            .ok_or_else(|| DeviceError::Protocol("the bus returned no reply".into()))
    }

    /// Runs `ops` as one sequence ([`Bus::execute_all`]): nothing else from this
    /// bus comes between them, and on PawnIO the global SMBus mutex is held for all
    /// of them. Every address is checked before anything is sent. Stops at the
    /// first failure.
    pub fn execute_all(&self, ops: Vec<Op>) -> DeviceResult<Vec<Reply>> {
        if ops.is_empty() {
            return Ok(Vec::new());
        }
        self.run(ops, Run::Sequence)
    }

    /// [`SharedBus::execute_all`], except that a sequence with a write in it is
    /// not sent when the bus's lock came from a program that ended while holding
    /// it ([`Bus::execute_all_unless_abandoned`]); [`SharedBus::abandoned_count`]
    /// tells when that happened.
    pub fn execute_all_unless_abandoned(&self, ops: Vec<Op>) -> DeviceResult<Vec<Reply>> {
        self.hold_unless_abandoned(ops).map_err(DeviceError::from)
    }

    /// [`SharedBus::execute_all_unless_abandoned`] that tells a hold the backend
    /// never sent because another program kept the bus's lock
    /// ([`HoldError::LockMissed`]) from one that failed.
    pub fn hold_unless_abandoned(&self, ops: Vec<Op>) -> Result<Vec<Reply>, HoldError> {
        if ops.is_empty() {
            return Ok(Vec::new());
        }
        self.run_noting(ops, Run::UnlessAbandoned)
    }

    /// Runs `seq` as one sequence that checks what it reads ([`Checked`],
    /// [`Bus::execute_checked`]). Every address of its steps and of its tail is checked
    /// before anything is sent, as for [`SharedBus::execute_all`].
    pub fn execute_checked(&self, seq: Checked) -> DeviceResult<CheckedReplies> {
        if seq.steps.is_empty() {
            return Ok(CheckedReplies::Done(Vec::new()));
        }
        let expected: Vec<Vec<Reply>> = seq.steps.iter().map(|step| step.expect.clone()).collect();
        let ops = seq.ops().cloned().collect();
        let replies = self.run(ops, Run::Checked(seq))?;
        // The run stopped at the first reply its step didn't expect, the last one.
        let unexpected = replies
            .iter()
            .zip(&expected)
            .position(|(reply, want)| !want.is_empty() && !want.contains(reply));
        Ok(match unexpected {
            Some(step) => CheckedReplies::Unexpected {
                step,
                reply: replies[step].clone(),
            },
            None => CheckedReplies::Done(replies),
        })
    }

    fn run(&self, ops: Vec<Op>, run: Run) -> DeviceResult<Vec<Reply>> {
        self.run_noting(ops, run).map_err(DeviceError::from)
    }

    fn run_noting(&self, ops: Vec<Op>, run: Run) -> Result<Vec<Reply>, HoldError> {
        match self.send_job(ops, run).map_err(HoldError::Failed)? {
            Answer { lock_missed: true, .. } => Err(HoldError::LockMissed),
            Answer { result, not_run: true, .. } => result.map_err(HoldError::NotRun),
            Answer { result, .. } => result.map_err(HoldError::Failed),
        }
    }

    /// Sends the job and waits for the bus thread's answer.
    fn send_job(&self, ops: Vec<Op>, run: Run) -> DeviceResult<Answer> {
        let inner = &*self.inner;
        for op in &ops {
            if !inner.allowed.contains(&op.addr()) {
                return Err(DeviceError::Protocol(format!(
                    "refusing to touch address 0x{:02x} on {}",
                    op.addr(),
                    inner.label
                )));
            }
            if inner.memory
                && let Some(why) = memory_bus_refuses(op)
            {
                tracing::warn!("{}: refused {op:?}: {why}", inner.label);
                return Err(DeviceError::Protocol(format!(
                    "refusing {op:?} on {}: {why}",
                    inner.label
                )));
            }
            op.validate()?;
        }
        if inner.dead.load(Ordering::Acquire) {
            return Err(DeviceError::Disconnected);
        }
        let (reply, answer) = mpsc::sync_channel(1);
        let gone = || "the bus's thread ended".to_string();
        if inner.jobs.send(Job { ops, run, reply }).is_err() {
            inner.lose(gone);
            return Err(DeviceError::Disconnected);
        }
        match answer.recv_timeout(inner.timeout) {
            Ok(answer) => Ok(answer),
            Err(RecvTimeoutError::Timeout) => {
                inner.dead.store(true, Ordering::Release);
                inner.lose(|| timed_out(inner.timeout));
                tracing::error!(
                    "{}: a transaction took longer than {:?}; the bus is not used again until it is opened afresh",
                    inner.label,
                    inner.timeout
                );
                Err(DeviceError::Timeout)
            }
            Err(RecvTimeoutError::Disconnected) => {
                inner.lose(gone);
                Err(DeviceError::Disconnected)
            }
        }
    }

    pub fn read_byte(&self, addr: u8) -> DeviceResult<u8> {
        self.execute(Op::ReadByte { addr })?.into_byte()
    }

    pub fn read_byte_data(&self, addr: u8, cmd: u8) -> DeviceResult<u8> {
        self.execute(Op::ReadByteData { addr, cmd })?.into_byte()
    }

    pub fn write_byte_data(&self, addr: u8, cmd: u8, value: u8) -> DeviceResult<()> {
        self.execute(Op::WriteByteData { addr, cmd, value })?
            .into_done()
    }

    pub fn read_word_data(&self, addr: u8, cmd: u8) -> DeviceResult<u16> {
        self.execute(Op::ReadWordData { addr, cmd })?.into_word()
    }

    pub fn write_word_data(&self, addr: u8, cmd: u8, value: u16) -> DeviceResult<()> {
        self.execute(Op::WriteWordData { addr, cmd, value })?
            .into_done()
    }

    pub fn read_block_data(&self, addr: u8, cmd: u8) -> DeviceResult<Vec<u8>> {
        self.execute(Op::ReadBlockData { addr, cmd })?.into_block()
    }

    pub fn write_block_data(&self, addr: u8, cmd: u8, data: &[u8]) -> DeviceResult<()> {
        self.execute(Op::WriteBlockData {
            addr,
            cmd,
            data: data.to_vec(),
        })?
        .into_done()
    }

    pub fn i2c_read(&self, addr: u8, len: usize) -> DeviceResult<Vec<u8>> {
        self.execute(Op::I2cRead { addr, len })?.into_block()
    }

    pub fn i2c_write(&self, addr: u8, data: &[u8]) -> DeviceResult<()> {
        self.execute(Op::I2cWrite {
            addr,
            data: data.to_vec(),
        })?
        .into_done()
    }

    pub fn read_i2c_block(&self, addr: u8, cmd: u8, len: usize) -> DeviceResult<Vec<u8>> {
        self.execute(Op::ReadI2cBlock { addr, cmd, len })?
            .into_block()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock::MockBus;

    /// A checked sequence: a read it expects lets the rest go out; one it doesn't
    /// expect stops it there, the tail neither going out; a step that fails after the
    /// first went through is followed by the tail in the same hold, stopping at the
    /// tail's own first failure; when the first step fails nothing more goes out; and
    /// a tail with a transaction the handle refuses keeps the whole from going out.
    #[test]
    fn a_checked_sequence_stops_at_a_wrong_answer_and_ends_with_its_tail() {
        let w = |cmd, value| Op::WriteByteData { addr: 0x4A, cmd, value };
        let r = |cmd| Op::ReadByteData { addr: 0x4A, cmd };
        // A register reads its own number.
        let rig = || {
            let mock = MockBus::new("card");
            mock.attach(0x4A, |op: &Op| {
                Ok(match *op {
                    Op::ReadByteData { cmd, .. } => Reply::Byte(cmd),
                    _ => Reply::Done,
                })
            });
            let bus = SharedBus::spawn(Box::new(mock.clone()), &[0x4A]).unwrap();
            (mock, bus)
        };
        let seq = |want: u8| Checked {
            steps: vec![
                Step::plain(w(0x0E, 0xE5)),
                Step::expecting(r(0x03), vec![Reply::Byte(0x99), Reply::Byte(want)]),
                Step::plain(w(0x09, 0xFF)),
            ],
            tail: vec![w(0x0E, 0xE0), w(0x0E, 0xF0)],
        };
        let fails = |cmd: u8, value: u8| {
            move |op: &Op| match *op {
                Op::WriteByteData { cmd: c, value: v, .. } if (c, v) == (cmd, value) => {
                    Some(Err(DeviceError::Io("no acknowledge".into())))
                }
                _ => None,
            }
        };

        let (mock, bus) = rig();
        assert_eq!(
            bus.execute_checked(seq(0x03)).unwrap(),
            CheckedReplies::Done(vec![Reply::Done, Reply::Byte(0x03), Reply::Done])
        );
        assert_eq!(mock.holds(), [vec![w(0x0E, 0xE5), r(0x03), w(0x09, 0xFF)]]);

        let (mock, bus) = rig();
        assert_eq!(
            bus.execute_checked(seq(0x04)).unwrap(),
            CheckedReplies::Unexpected { step: 1, reply: Reply::Byte(0x03) }
        );
        assert_eq!(mock.holds(), [vec![w(0x0E, 0xE5), r(0x03)]], "nothing after it");
        assert_eq!(mock.log(), [w(0x0E, 0xE5), r(0x03)]);

        // A wrong answer at the last step is told too.
        let (mock, bus) = rig();
        let mut last = seq(0x03);
        last.steps.push(Step::expecting(r(0x0E), vec![Reply::Byte(0x00)]));
        assert_eq!(
            bus.execute_checked(last).unwrap(),
            CheckedReplies::Unexpected { step: 3, reply: Reply::Byte(0x0E) }
        );
        assert_eq!(mock.holds().len(), 1);

        let (mock, bus) = rig();
        mock.set_hook(fails(0x09, 0xFF));
        assert!(matches!(bus.execute_checked(seq(0x03)), Err(DeviceError::Io(_))));
        let with_tail = vec![w(0x0E, 0xE5), r(0x03), w(0x09, 0xFF), w(0x0E, 0xE0), w(0x0E, 0xF0)];
        assert_eq!(mock.log(), with_tail);
        assert_eq!(mock.holds(), [with_tail], "the tail in the same hold");

        let (mock, bus) = rig();
        mock.set_hook(fails(0x0E, 0xE0));
        let mut late = seq(0x03);
        late.steps.push(Step::plain(w(0x0E, 0xE0)));
        assert!(bus.execute_checked(late).is_err());
        assert_eq!(
            mock.log(),
            [w(0x0E, 0xE5), r(0x03), w(0x09, 0xFF), w(0x0E, 0xE0), w(0x0E, 0xE0)],
            "the tail stops at its own first failure"
        );

        let (mock, bus) = rig();
        mock.set_hook(fails(0x0E, 0xE5));
        assert!(bus.execute_checked(seq(0x03)).is_err());
        assert_eq!(mock.holds(), [vec![w(0x0E, 0xE5)]], "no tail when nothing went through");

        let (mock, bus) = rig();
        let mut refused = seq(0x03);
        refused.tail.push(Op::WriteByteData { addr: 0x4B, cmd: 0x0E, value: 0xE0 });
        assert!(matches!(bus.execute_checked(refused), Err(DeviceError::Protocol(_))));
        assert_eq!(mock.log(), [], "nothing goes out");
        assert_eq!(bus.execute_checked(Checked::default()).unwrap(), CheckedReplies::Done(Vec::new()));
    }

    fn echo_device(mock: &MockBus, addr: u8) {
        mock.attach(addr, |op: &Op| {
            Ok(match op {
                Op::ReadByte { .. } | Op::ReadByteData { .. } => Reply::Byte(0x5A),
                Op::ReadWordData { .. } => Reply::Word(0x1234),
                Op::ReadBlockData { .. } => Reply::Block(vec![1, 2, 3]),
                Op::I2cRead { len, .. } | Op::ReadI2cBlock { len, .. } => {
                    Reply::Block(vec![7; *len])
                }
                _ => Reply::Done,
            })
        });
    }

    /// A backend that counts the times it was told it has nothing to do.
    struct Idler(Arc<AtomicU64>);

    impl Bus for Idler {
        fn describe(&self) -> String {
            "idler".into()
        }
        fn execute(&mut self, _: &Op) -> DeviceResult<Reply> {
            Ok(Reply::Done)
        }
        fn idle(&mut self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    #[test]
    fn only_the_memory_bus_is_told_when_it_has_nothing_to_do() {
        let told = Arc::new(AtomicU64::new(0));
        let tick = Some(Duration::from_millis(10));
        let idler = Box::new(Idler(Arc::clone(&told)));
        // (0x70: the memory bus refuses 0x20-0x23 since wave 2, so this used 0x20
        // before.)
        let memory = SharedBus::spawn_inner(idler, &[0x70], DEFAULT_TIMEOUT, tick).unwrap();
        assert!(memory.is_memory_bus());
        std::thread::sleep(Duration::from_millis(150));
        assert!(told.load(Ordering::SeqCst) >= 2, "idle {} times", told.load(Ordering::SeqCst));
        // It still serves its devices.
        memory.write_byte_data(0x70, 1, 2).unwrap();
        let other = Arc::new(AtomicU64::new(0));
        let plain = SharedBus::spawn(Box::new(Idler(Arc::clone(&other))), &[0x20]).unwrap();
        std::thread::sleep(Duration::from_millis(50));
        plain.write_byte_data(0x20, 1, 2).unwrap();
        assert_eq!(other.load(Ordering::SeqCst), 0);
        assert_eq!(MEMORY_IDLE, Duration::from_secs(2));
    }

    #[test]
    fn forwards_every_kind_of_transaction() {
        let mock = MockBus::new("test bus");
        echo_device(&mock, 0x20);
        let bus = SharedBus::spawn(Box::new(mock.clone()), &[0x20]).unwrap();
        assert_eq!(bus.label(), "test bus");
        assert_eq!(bus.read_byte(0x20).unwrap(), 0x5A);
        assert_eq!(bus.read_byte_data(0x20, 0x01).unwrap(), 0x5A);
        bus.write_byte_data(0x20, 0x02, 0x03).unwrap();
        assert_eq!(bus.read_word_data(0x20, 0x04).unwrap(), 0x1234);
        bus.write_word_data(0x20, 0x05, 0xBEEF).unwrap();
        assert_eq!(bus.read_block_data(0x20, 0x06).unwrap(), vec![1, 2, 3]);
        bus.write_block_data(0x20, 0x07, &[9, 8]).unwrap();
        assert_eq!(bus.i2c_read(0x20, 2).unwrap(), vec![7, 7]);
        bus.i2c_write(0x20, &[1]).unwrap();
        assert_eq!(bus.read_i2c_block(0x20, 0x80, 3).unwrap(), vec![7, 7, 7]);
        assert!(!Op::ReadI2cBlock { addr: 0x20, cmd: 0, len: 1 }.is_write());
        assert_eq!(
            mock.log(),
            vec![
                Op::ReadByte { addr: 0x20 },
                Op::ReadByteData {
                    addr: 0x20,
                    cmd: 0x01
                },
                Op::WriteByteData {
                    addr: 0x20,
                    cmd: 0x02,
                    value: 0x03
                },
                Op::ReadWordData {
                    addr: 0x20,
                    cmd: 0x04
                },
                Op::WriteWordData {
                    addr: 0x20,
                    cmd: 0x05,
                    value: 0xBEEF
                },
                Op::ReadBlockData {
                    addr: 0x20,
                    cmd: 0x06
                },
                Op::WriteBlockData {
                    addr: 0x20,
                    cmd: 0x07,
                    data: vec![9, 8]
                },
                Op::I2cRead { addr: 0x20, len: 2 },
                Op::I2cWrite {
                    addr: 0x20,
                    data: vec![1]
                },
                Op::ReadI2cBlock {
                    addr: 0x20,
                    cmd: 0x80,
                    len: 3
                },
            ]
        );
    }

    #[test]
    fn never_forwards_addresses_outside_the_allow_list() {
        let mock = MockBus::new("chipset");
        echo_device(&mock, 0x50);
        echo_device(&mock, 0x19);
        let bus = SharedBus::spawn(Box::new(mock.clone()), &[0x19]).unwrap();
        // SPD EEPROM: must never be reached, not even for a read.
        assert!(bus.read_byte_data(0x50, 0x00).is_err());
        assert!(bus.write_byte_data(0x57, 0x00, 0x00).is_err());
        assert!(bus.read_byte(0x18).is_err());
        assert!(mock.log().is_empty());
        bus.read_byte_data(0x19, 0x43).unwrap();
        assert_eq!(mock.log().len(), 1);
    }

    #[test]
    fn a_sequence_is_one_hold_and_checks_every_address_first() {
        let mock = MockBus::new("chipset");
        echo_device(&mock, 0x71);
        echo_device(&mock, 0x50);
        let bus = SharedBus::spawn(Box::new(mock.clone()), &[0x71]).unwrap();
        let pointer = Op::WriteWordData {
            addr: 0x71,
            cmd: 0,
            value: 0x2080,
        };
        let read = Op::ReadByteData {
            addr: 0x71,
            cmd: 0x81,
        };
        assert_eq!(
            bus.execute_all(vec![pointer.clone(), read.clone()]).unwrap(),
            [Reply::Done, Reply::Byte(0x5A)]
        );
        assert_eq!(mock.holds(), [vec![pointer.clone(), read.clone()]]);
        // One address outside the list refuses the whole sequence.
        let spd = Op::ReadByteData {
            addr: 0x50,
            cmd: 0x02,
        };
        assert!(bus.execute_all(vec![pointer, spd]).is_err());
        assert_eq!(mock.log().len(), 2);
        assert!(bus.execute_all(Vec::new()).unwrap().is_empty());
    }

    #[test]
    fn a_restricted_handle_never_widens_the_list() {
        let mock = MockBus::new("chipset");
        echo_device(&mock, 0x70);
        echo_device(&mock, 0x71);
        echo_device(&mock, 0x50);
        let bus = SharedBus::spawn(Box::new(mock.clone()), &[0x70, 0x71]).unwrap();
        let stick = bus.restricted(&[0x71, 0x50, 0x71]);
        assert_eq!(stick.allowed(), [0x71]);
        assert_eq!(stick.label(), "chipset");
        stick.read_byte(0x71).unwrap();
        assert!(stick.read_byte(0x70).is_err(), "the parent's other address");
        assert!(stick.read_byte(0x50).is_err(), "never in the parent's list");
        assert_eq!(mock.log(), [Op::ReadByte { addr: 0x71 }]);
        // The count of abandoned locks is the backend's, seen by every handle.
        assert!(!stick.mutex_abandoned());
        mock.abandon_mutex();
        bus.read_byte(0x70).unwrap();
        assert!(stick.mutex_abandoned() && bus.mutex_abandoned());
        assert_eq!(stick.abandoned_count(), 1);
    }

    #[test]
    fn after_an_abandoned_lock_a_guarded_sequence_writes_nothing() {
        let mock = MockBus::new("chipset");
        echo_device(&mock, 0x71);
        let bus = SharedBus::spawn(Box::new(mock.clone()), &[0x71]).unwrap();
        let pointer = Op::WriteWordData {
            addr: 0x71,
            cmd: 0,
            value: 0x2080,
        };
        let read = Op::ReadByteData {
            addr: 0x71,
            cmd: 0x81,
        };
        let presence = Op::ReadByte { addr: 0x71 };
        // The hold that takes the abandoned lock: writes refused, nothing sent.
        mock.abandon_mutex();
        assert!(bus.execute_all_unless_abandoned(vec![pointer.clone(), read.clone()]).is_err());
        assert!(mock.log().is_empty());
        assert_eq!(bus.abandoned_count(), 1);
        // Reads alone still go out in such a hold.
        mock.abandon_mutex();
        bus.execute_all_unless_abandoned(vec![presence.clone()]).unwrap();
        assert_eq!(mock.log(), [presence]);
        assert_eq!(bus.abandoned_count(), 2);
        // Later holds are sent as usual, and the plain sequence never refuses.
        bus.execute_all_unless_abandoned(vec![pointer.clone(), read.clone()]).unwrap();
        mock.abandon_mutex();
        bus.execute_all(vec![pointer, read]).unwrap();
        assert_eq!(mock.log().len(), 5);
        assert_eq!(bus.abandoned_count(), 3);
    }

    /// The memory bus's own barrier (section 14, question 35 of
    /// docs/protocols/dram-lighting.md): even with the addresses on its list, no
    /// handle writes an SPD or hub, and none touches 0x30-0x37 or 0x40-0x4F.
    #[test]
    fn the_memory_bus_refuses_spd_writes_the_page_protection_and_power_chips_and_0x20_to_0x23() {
        let mock = MockBus::new("memory");
        let every: Vec<u8> = (0x08..=0x77).collect();
        for &a in &every {
            echo_device(&mock, a);
        }
        let bus = SharedBus::spawn_memory(Box::new(mock.clone()), &every).unwrap();
        assert!(bus.is_memory_bus());
        let handles = [bus.clone(), bus.restricted(&every), bus.restricted(&[0x20, 0x23, 0x30, 0x37, 0x40, 0x4F, 0x50, 0x57])];
        let writes = |addr: u8| {
            vec![
                Op::WriteByteData { addr, cmd: 0x0B, value: 0x04 },
                Op::WriteWordData { addr, cmd: 0x00, value: 0 },
                Op::WriteBlockData { addr, cmd: 0x03, data: vec![1] },
                Op::I2cWrite { addr, data: vec![0] },
            ]
        };
        let reads = |addr: u8| {
            vec![
                Op::ReadByte { addr },
                Op::ReadByteData { addr, cmd: 0x00 },
                Op::ReadWordData { addr, cmd: 0x00 },
                Op::ReadBlockData { addr, cmd: 0x00 },
                Op::I2cRead { addr, len: 1 },
                Op::ReadI2cBlock { addr, cmd: 0, len: 1 },
            ]
        };
        for handle in &handles {
            for addr in (0x30..=0x37).chain(0x40..=0x4F).chain(0x20..=0x23) {
                for op in writes(addr).into_iter().chain(reads(addr)) {
                    assert!(handle.execute(op.clone()).is_err(), "{op:?}");
                    assert!(handle.execute_all(vec![op.clone()]).is_err(), "{op:?}");
                    assert!(handle.execute_all_unless_abandoned(vec![op.clone()]).is_err(), "{op:?}");
                }
            }
            for addr in 0x50..=0x57 {
                for op in writes(addr) {
                    assert!(handle.execute(op.clone()).is_err(), "{op:?}");
                    // One such write refuses the whole hold, reads before it included.
                    let hold = vec![Op::ReadByteData { addr, cmd: 0x02 }, op.clone()];
                    assert!(handle.execute_all(hold.clone()).is_err(), "{op:?}");
                    assert!(handle.execute_all_unless_abandoned(hold).is_err(), "{op:?}");
                }
            }
        }
        assert!(mock.log().is_empty(), "{:?}", mock.log());
        // What the memory drivers do send still goes out: the slot reads at the
        // SPDs, the sticks' own addresses.
        bus.read_byte_data(0x51, 0x02).unwrap();
        bus.read_byte_data(0x19, 0x43).unwrap();
        bus.write_word_data(0x71, 0x00, 0x2080).unwrap();
        bus.restricted(&[0x58]).write_byte_data(0x58, 0x61, 0x00).unwrap();
        assert_eq!(mock.log().len(), 4);
        // Another bus (a graphics card's) has no such barrier.
        let card = SharedBus::spawn(Box::new(mock.clone()), &[0x50]).unwrap();
        assert!(!card.is_memory_bus() && !card.restricted(&[0x50]).is_memory_bus());
        card.write_byte_data(0x50, 0x00, 0x00).unwrap();
    }

    #[test]
    fn rejects_bad_lengths_before_the_backend() {
        let mock = MockBus::new("b");
        echo_device(&mock, 0x20);
        let bus = SharedBus::spawn(Box::new(mock.clone()), &[0x20]).unwrap();
        assert!(bus.write_block_data(0x20, 0, &[]).is_err());
        assert!(bus.write_block_data(0x20, 0, &[0; 33]).is_err());
        assert!(bus.i2c_read(0x20, 0).is_err());
        assert!(bus.i2c_write(0x20, &[]).is_err());
        assert!(bus.i2c_write(0x20, &[0; 123]).is_err());
        assert!(bus.read_i2c_block(0x20, 0x80, 0).is_err());
        assert!(bus.read_i2c_block(0x20, 0x80, 33).is_err());
        assert!(mock.log().is_empty());
        bus.write_block_data(0x20, 0, &[0; 32]).unwrap();
    }

    /// Only a plain write may be longer than 64 bytes, and only where the platform
    /// takes it.
    #[test]
    fn only_a_plain_write_may_be_as_long_as_122_bytes() {
        let mock = MockBus::new("b");
        echo_device(&mock, 0x20);
        let bus = SharedBus::spawn(Box::new(mock.clone()), &[0x20]).unwrap();
        for len in 65..=130 {
            assert!(bus.i2c_read(0x20, len).is_err(), "read of {len}");
            assert!(bus.read_i2c_block(0x20, 0, len).is_err(), "block read of {len}");
            assert!(bus.write_block_data(0x20, 0, &vec![0; len]).is_err(), "block of {len}");
        }
        assert!(mock.log().is_empty());
        let long = Op::I2cWrite { addr: 0x20, data: (0..122).collect() };
        bus.execute(long.clone()).unwrap();
        assert_eq!(mock.log(), std::slice::from_ref(&long), "whole, in one transfer");
        // NVIDIA's cards take it in one call; AMD's Windows driver and the memory
        // bus have nothing for it.
        let nvidia = crate::nvapi::request(&long).unwrap();
        assert!(nvidia.register.is_none() && nvidia.data == (0..122).collect::<Vec<u8>>());
        assert!(crate::adl::request(&long).is_err());
        assert!(crate::adl::request(&Op::I2cWrite { addr: 0x20, data: vec![0; 13] }).is_err());
        assert!(crate::adl::request(&Op::I2cRead { addr: 0x20, len: 25 }).is_err());
        assert!(crate::pawnio::xfer_input(&long).is_err());
    }

    #[test]
    fn a_hung_transaction_times_out_and_retires_the_bus() {
        let mock = MockBus::new("slow");
        echo_device(&mock, 0x20);
        mock.set_hook(|op| {
            if op
                == &(Op::ReadByteData {
                    addr: 0x20,
                    cmd: 0x99,
                })
            {
                std::thread::sleep(Duration::from_millis(300));
            }
            None
        });
        let bus = SharedBus::spawn_with_timeout(
            Box::new(mock.clone()),
            &[0x20],
            Duration::from_millis(50),
        )
        .unwrap();
        assert_eq!(bus.read_byte_data(0x20, 0x01).unwrap(), 0x5A);
        assert_eq!(bus.lost_because(), None);
        assert!(matches!(
            bus.read_byte_data(0x20, 0x99),
            Err(DeviceError::Timeout)
        ));
        let why = bus.lost_because().unwrap();
        assert!(why.contains("took longer than 0.05 s") && why.contains("closed the bus"), "{why}");
        assert_eq!(bus.restricted(&[0x20]).lost_because(), Some(why));
        // Nothing more is sent once a call has hung, through any handle.
        assert!(matches!(
            bus.read_byte_data(0x20, 0x01),
            Err(DeviceError::Disconnected)
        ));
        assert!(matches!(
            bus.restricted(&[0x20]).read_byte_data(0x20, 0x01),
            Err(DeviceError::Disconnected)
        ));
        std::thread::sleep(Duration::from_millis(350));
        assert_eq!(mock.log().len(), 2);
    }

    #[test]
    fn errors_from_the_backend_come_back_unchanged() {
        let mock = MockBus::new("nack");
        let bus = SharedBus::spawn(Box::new(mock.clone()), &[0x30]).unwrap();
        // No device attached: the mock does not acknowledge.
        assert!(matches!(bus.read_byte(0x30), Err(DeviceError::Io(_))));
        assert_eq!(mock.log(), vec![Op::ReadByte { addr: 0x30 }]);
    }

    #[test]
    fn wire_estimates() {
        let ops = [
            Op::WriteWordData {
                addr: 1,
                cmd: 0,
                value: 0,
            },
            Op::WriteBlockData {
                addr: 1,
                cmd: 3,
                data: vec![0; 3],
            },
        ];
        assert_eq!(ops[0].wire_bytes(), 4);
        assert_eq!(ops[1].wire_bytes(), 6);
        // (4*9+2) + (6*9+2) = 94 bits at 94 kHz = 1 ms, plus 2 x 0.5 ms overhead.
        let s = bus_seconds(&ops, 94_000.0, 0.0005);
        assert!((s - 0.002).abs() < 1e-9);
        assert_eq!(paced_fps(0.01, 0.5, 1.0, 20.0), 20.0);
        assert_eq!(paced_fps(0.1, 0.5, 1.0, 20.0), 5.0);
        assert_eq!(paced_fps(10.0, 0.5, 2.0, 20.0), 2.0);
        assert_eq!(paced_fps(0.0, 0.5, 2.0, 20.0), 20.0);
    }
}
