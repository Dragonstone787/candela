//! One Lian Li HydroShift LCD / Galahad II LCD / Vision AIO on HID, shared by its
//! screen ([`super::lianli_hid_lcd`]) and its lighting ([`super::lianli_aio_lighting`]).
//!
//! Screen and lighting talk to the AIO through the same HID interface, so they share
//! one open handle and one start-up. `connect` keeps the open AIOs by physical
//! unit: the first user opens the device, later ones get the same connection, and
//! the handle closes when the last one lets go. Either side can come and go without
//! disturbing the other.
//!
//! A connection on which the AIO went away (an exchange ended in `Disconnected`: it
//! was unplugged or reseated, or lost its power in sleep) is marked gone: every
//! later use of it fails at once, and `connect` skips it and opens the AIO afresh,
//! so a screen reopened after a reseat doesn't get the dead handle the lighting
//! still holds. The same goes for a handle that stopped working: a write that timed
//! out, or [`MISSED_REPLIES`] requests in a row without any report from an AIO that
//! answered before. After sleep [`woke`] tells every open connection that its AIO
//! may have lost its lighting, its speeds and its picture with its power.
//!
//! - **Start-up** (`AioConn::initialize`): the AIO needs about 10 s after it is
//!   opened before it answers reliably; then the firmware version is read (up to 30
//!   tries), a handshake returns pump and fan speeds and the coolant temperature, and
//!   after another 2 s the AIO takes commands. It runs once per connection, on the
//!   thread of whoever needs it first (the screen's `start`, or the lighting's own
//!   thread); others wait for it. If its runner gives up half-way (the lighting was
//!   turned off), the next caller takes over, and settling counts from when the
//!   device was opened.
//! - **Exchanges** (`AioConn::io`): the handle is locked for a whole exchange, such
//!   as all packets of a frame plus its acknowledgement, so lighting commands never
//!   land in the middle of a frame. Exchanges take turns first come, first served:
//!   a plain mutex isn't fair (on Windows a screen thread that lets go and asks
//!   again at once usually wins), so a lighting update could wait several screen
//!   frames. With turns it waits for at most the exchange in progress and the ones
//!   already queued before it (usually one screen frame).
//! - **Lighting commands** (`AioConn::send_rgb`): until the start-up is done they
//!   wait, keeping only the newest per command and pump scope, and go out in order
//!   when it is done. A command identical to the last one written on this connection
//!   is not written again (until the AIO is reset).
//! - **Pump and fan speed** (`AioConn::send_control`, `AioConn::poll_status`): a speed
//!   command goes out at once as one exchange when the start-up is done and the AIO
//!   has answered a firmware request or a handshake on this connection, and is
//!   refused (not held) before that; its sender ([`super::lianli_aio_fans`]) keeps
//!   it and sends it later. A status request (handshake) is sent only when nobody
//!   asked for one lately.
//!
//! # The allow-list
//!
//! [`Io::write`] is the only place a report reaches the AIO, and [`allowed`] runs right
//! before it. It lets out only the reports Candela's screen, lighting and fan control
//! build: the handshake, the firmware request, the screen's reset, its settings, its
//! frames and its availability check, and on the Galahad II LCD and Vision (the AIOs
//! whose lighting and cooling Candela drives, [`drives_cooler`]) the pump and fan
//! lights and speeds with the values Candela sends. Never the live fan frames (B-command
//! `14`), never the fans handed to the motherboard (`8B` with source 1), and on the fans
//! only the still colour: the third check (`docs/research/lianli.md`, T.6 and T.7) found
//! no public driver that sends the others to these AIOs.
//!
//! Adapted from lian-li-linux `crates/lianli-devices/src/hydroshift_lcd/`
//! (`controller.rs`, `initialization.rs`, `rgb.rs`; Copyright (c) 2026 sgtaziz, MIT
//! licence, see the NOTICE file of this crate): the report format, the start-up
//! sequence and its delays, one handle shared by screen and lighting, and holding
//! lighting commands back until the start-up is done (with its coalescing rule).

use crate::clock::Clock;
use crate::transport::HidIo;
use candela_core::products::lianli::galahad_ii::{FAN_LEDS_MAX, FAN_LEDS_MIN, FAN_MIN_DUTY, PUMP_FLOOR};
use candela_core::{DeviceError, DeviceResult};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};

pub(crate) const REPORT_A: u8 = 0x01;
pub(crate) const REPORT_B: u8 = 0x02;
pub(crate) const A_LEN: usize = 64;
pub(crate) const A_HEADER: usize = 6;
pub(crate) const B_LEN: usize = 1024;
pub(crate) const B_HEADER: usize = 11;
const B_PAYLOAD: usize = B_LEN - B_HEADER;
pub(crate) const INPUT_LEN: usize = 512;

pub(crate) const CMD_HANDSHAKE: u8 = 0x81;
pub(crate) const CMD_SET_PUMP_LIGHT: u8 = 0x83;
pub(crate) const CMD_SET_FAN_LIGHT: u8 = 0x85;
pub(crate) const CMD_GET_FIRMWARE: u8 = 0x86;
/// Pump speed, `[source, duty %]` (source 0: the AIO runs the duty, 1: the
/// motherboard's pump header drives it).
pub(crate) const CMD_SET_PUMP_SPEED: u8 = 0x8A;
/// Radiator fan speed, `[source, duty %]` like the pump's.
pub(crate) const CMD_SET_FAN_SPEED: u8 = 0x8B;
/// The screen's commands: reset (A), settings, a JPEG frame and the availability
/// check (B).
pub(crate) const CMD_RESET_DEVICE: u8 = 0x8E;
pub(crate) const CMD_LCD_CONTROL: u8 = 0x0C;
pub(crate) const CMD_SEND_JPEG: u8 = 0x0E;
pub(crate) const CMD_LCD_AVAILABLE: u8 = 0x17;

/// Pump-light scope byte for all of the pump head's LEDs.
pub(crate) const SCOPE_ALL: u8 = 2;
/// The still colour's mode byte, the only one the fans are sent.
pub(crate) const MODE_STATIC: u8 = 3;
/// The pump head's effects Candela sends (lian-li-linux's list without "voice", 12).
const PUMP_MODES: [u8; 15] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 14, 15, 16];

pub(crate) const READ_TIMEOUT: Duration = Duration::from_millis(1000);
pub(crate) const INIT_READ_TIMEOUT: Duration = Duration::from_millis(3000);
/// Longest single read inside a response wait.
pub(crate) const READ_SLICE: Duration = Duration::from_millis(100);
/// The AIO needs this long after being opened before it answers reliably.
pub(crate) const SETTLE: Duration = Duration::from_secs(10);
pub(crate) const FIRMWARE_ATTEMPTS: u32 = 30;
pub(crate) const FIRMWARE_RETRY: Duration = Duration::from_secs(2);
/// Pause between the handshake and the first command.
pub(crate) const SETTINGS_DELAY: Duration = Duration::from_secs(2);
/// How often a thread waiting for someone else's start-up checks whether to give up.
const WAIT_SLICE: Duration = Duration::from_millis(100);
/// After lighting commands: read at most this many waiting reports, each wait this
/// short.
const DRAIN_REPORTS: usize = 8;
const DRAIN_WAIT: Duration = Duration::from_millis(1);
/// How long a status request waits for its reply (as the screen's keepalive does);
/// a later reply is noted by whoever reads it.
const STATUS_READ: Duration = Duration::from_millis(20);
/// This many requests in a row without any report since, over at least
/// [`SILENT_FOR`] (screen and fan control may ask right after each other): the
/// connection is dead.
const MISSED_REPLIES: u32 = 3;
const SILENT_FOR: Duration = Duration::from_millis(1500);
/// After a wake the AIO may need as long as after it was opened before it takes
/// commands: what was sent sooner is sent once more then ([`AioConn::epoch`]).
pub(crate) const WAKE_SETTLE: Duration = Duration::from_secs(12);

/// The Galahad II LCD (`7391`) and Vision (`7395`): the AIOs whose lighting and
/// cooling Candela drives over this connection. On the HydroShift LCDs it drives the
/// screen alone.
pub(crate) fn drives_cooler(pid: u16) -> bool {
    matches!(pid, 0x7391 | 0x7395)
}

/// Whether report `r` may go out to the AIO with product id `pid` (see the module
/// docs), or why not.
pub(crate) fn allowed(pid: u16, r: &[u8]) -> Result<(), String> {
    let cooler = drives_cooler(pid);
    let ok = match (r.len(), r.first()) {
        (A_LEN, Some(&REPORT_A)) => {
            let len = usize::from(r[5]);
            let framed = r[2..5] == [0; 3] && len <= A_LEN - A_HEADER && r[A_HEADER + len..].iter().all(|&b| b == 0);
            let d = &r[A_HEADER..A_HEADER + len.min(A_LEN - A_HEADER)];
            let effect = |e: &[u8]| e[0] <= 4 && e[1] <= 4 && e[14] <= 1 && e[15] <= 1 && e[16] <= 1;
            framed
                && match r[1] {
                    CMD_HANDSHAKE | CMD_GET_FIRMWARE | CMD_RESET_DEVICE => len == 0,
                    CMD_SET_PUMP_LIGHT => {
                        cooler
                            && len == 19
                            && matches!(d[0], 0 | SCOPE_ALL)
                            && PUMP_MODES.contains(&d[1])
                            && effect(&d[2..])
                    }
                    CMD_SET_FAN_LIGHT => {
                        cooler
                            && len == 20
                            && d[0] == MODE_STATIC
                            && effect(&d[1..])
                            && d[18] == 0
                            && (FAN_LEDS_MIN..=FAN_LEDS_MAX).contains(&usize::from(d[19]))
                    }
                    CMD_SET_PUMP_SPEED => {
                        cooler && (matches!(d, [0, duty] if (PUMP_FLOOR..=100).contains(duty)) || d == [1, 100])
                    }
                    CMD_SET_FAN_SPEED => cooler && matches!(d, [0, duty] if (FAN_MIN_DUTY..=100).contains(duty)),
                    _ => false,
                }
        }
        (B_LEN, Some(&REPORT_B)) => matches!(r[1], CMD_LCD_CONTROL | CMD_SEND_JPEG | CMD_LCD_AVAILABLE),
        _ => false,
    };
    if ok {
        Ok(())
    } else {
        let head: Vec<String> = r.iter().take(8).map(|b| format!("{b:02X}")).collect();
        Err(format!("refused to send {} ({} bytes): not a report Candela sends to this AIO", head.join(" "), r.len()))
    }
}

/// One A-command report: `01 cmd 00 00 00 len data..`.
pub fn a_command(cmd: u8, data: &[u8]) -> [u8; A_LEN] {
    let mut p = [0u8; A_LEN];
    p[0] = REPORT_A;
    p[1] = cmd;
    let n = data.len().min(A_LEN - A_HEADER);
    p[5] = n as u8;
    p[A_HEADER..A_HEADER + n].copy_from_slice(&data[..n]);
    p
}

/// The B-command reports carrying `data` (at least one, even when empty):
/// `02 cmd size(4, BE) packet#(3, BE) len(2, BE) payload(<=1013)`, 1024 bytes each.
pub fn b_command(cmd: u8, data: &[u8]) -> Vec<[u8; B_LEN]> {
    let total = data.len() as u32;
    let mut out = Vec::new();
    let mut offset = 0;
    let mut packet: u32 = 0;
    loop {
        let n = (data.len() - offset).min(B_PAYLOAD);
        let mut p = [0u8; B_LEN];
        p[0] = REPORT_B;
        p[1] = cmd;
        p[2..6].copy_from_slice(&total.to_be_bytes());
        p[6..9].copy_from_slice(&packet.to_be_bytes()[1..]);
        p[9..11].copy_from_slice(&(n as u16).to_be_bytes());
        p[B_HEADER..B_HEADER + n].copy_from_slice(&data[offset..offset + n]);
        out.push(p);
        offset += n;
        packet += 1;
        if offset >= data.len() {
            return out;
        }
    }
}

/// Pump/fan status from a handshake (`81`) reply.
#[derive(Clone, Debug, PartialEq)]
pub struct Status {
    pub at: Instant,
    pub fan_rpm: u16,
    pub pump_rpm: u16,
    pub coolant_valid: bool,
    pub coolant_temp: f32,
}

pub(crate) fn parse_status(r: &[u8], at: Instant) -> Option<Status> {
    if r.len() < A_HEADER + 4 || r.get(1) != Some(&CMD_HANDSHAKE) || (r[5] as usize) < 4 {
        return None;
    }
    let len = r[5] as usize;
    let d = r.get(A_HEADER..A_HEADER + len)?;
    Some(Status {
        at,
        fan_rpm: u16::from_be_bytes([d[0], d[1]]),
        pump_rpm: u16::from_be_bytes([d[2], d[3]]),
        coolant_valid: len >= 5 && d[4] != 0,
        coolant_temp: if len >= 7 {
            d[5] as f32 + (d[6] % 10) as f32 / 10.0
        } else {
            0.0
        },
    })
}

pub(crate) fn firmware_text(r: &[u8]) -> DeviceResult<String> {
    let len = *r
        .get(5)
        .ok_or_else(|| DeviceError::Protocol("short firmware reply".into()))? as usize;
    let d = r
        .get(A_HEADER..A_HEADER + len)
        .ok_or_else(|| DeviceError::Protocol("truncated firmware reply".into()))?;
    Ok(String::from_utf8_lossy(d).trim_end_matches('\0').to_string())
}

/// A bounded wait for responses: a deadline and a cap on how many reports may be
/// read, so a chatty device cannot stretch it (as in lian-li-linux).
pub(crate) struct Responses {
    deadline: Instant,
    budget: usize,
}

/// What [`AioConn::send_rgb`] did with a command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Sent {
    Written,
    /// Held back until the start-up is done.
    Deferred,
    /// The same command was the last one written; nothing was sent.
    Unchanged,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Init {
    /// Not started yet, or its last runner gave up or failed.
    Idle,
    Running,
    Ready,
}

/// Lighting commands as `(command, payload)`.
type Commands = Vec<(u8, Vec<u8>)>;

struct Life {
    init: Init,
    firmware: Option<String>,
    /// Lighting commands held back until the start-up is done (or left over from a
    /// failed write), oldest first.
    pending: Commands,
    /// The last lighting command written per command and pump scope.
    applied: Commands,
    /// How often the AIO was reset (lighting set up for live frames must be redone).
    resets: u64,
    /// When the PC woke, until [`WAKE_SETTLE`] later.
    woke_at: Option<Instant>,
    /// How many wakes are that long ago.
    settled_wakes: u64,
}

/// What the AIO last said, or didn't.
#[derive(Default)]
struct Silence {
    /// It has answered a status request on this connection.
    heard: bool,
    /// Requests without any report since, and when the first of them was missed.
    missed: u32,
    since: Option<Instant>,
}

struct Shared {
    /// Model name, for logs.
    name: String,
    /// The AIO's product id, which the allow-list goes by; 0 for a screen alone.
    pid: u16,
    /// A reply that repeats its command (firmware or handshake) came on this
    /// connection: only then may speeds go out.
    answered: AtomicBool,
    clock: Arc<dyn Clock>,
    opened_at: Instant,
    /// Lock order: `life`, then `turns` (waiting for a turn), then `hid`, then
    /// `status`.
    life: Mutex<Life>,
    changed: Condvar,
    /// Whose turn it is on `hid` (see [`Turns`]).
    turns: Turns,
    hid: Mutex<Box<dyn HidIo>>,
    status: Mutex<Option<Status>>,
    /// The AIO went away or stopped answering. Never cleared (the next `connect`
    /// opens the AIO afresh); outside `life`, because exchanges set it while they
    /// hold `hid`.
    gone: AtomicBool,
    silence: Mutex<Silence>,
    /// Resets of the AIO by its screen since the LCD last reported itself available:
    /// kept by unit, so neither a screen started again nor a fresh connection starts
    /// the count afresh.
    lcd_resets: Arc<AtomicU32>,
}

fn lock<T: ?Sized>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// A ticket queue for the HID handle: every exchange draws the next ticket and
/// waits until it is served, so exchanges go in the order they were asked for.
#[derive(Default)]
struct Turns {
    /// `(next ticket to hand out, ticket being served)`.
    tickets: Mutex<(u64, u64)>,
    served: Condvar,
}

impl Turns {
    /// Waits for this caller's turn; the turn ends when the guard is dropped.
    fn take(&self) -> Turn<'_> {
        let mut t = lock(&self.tickets);
        let mine = t.0;
        t.0 += 1;
        while t.1 != mine {
            t = self.served.wait(t).unwrap_or_else(|e| e.into_inner());
        }
        Turn(self)
    }
}

/// One exchange's turn on the HID handle; passes it on when dropped (also on a
/// panic or an early return).
struct Turn<'a>(&'a Turns);

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        lock(&self.0.tickets).1 += 1;
        self.0.served.notify_all();
    }
}

/// Open AIOs by physical unit. Entries are weak: a connection closes when its last
/// user drops it, and its entry is pruned at the next lookup.
static OPEN: Mutex<Vec<(String, Weak<Shared>)>> = Mutex::new(Vec::new());

/// Each unit's `lcd_resets`, for the process's life.
static LCD_RESETS: Mutex<Vec<(String, Arc<AtomicU32>)>> = Mutex::new(Vec::new());

fn lcd_resets(key: &str) -> Arc<AtomicU32> {
    let mut all = lock(&LCD_RESETS);
    if let Some((_, n)) = all.iter().find(|(k, _)| k == key) {
        return Arc::clone(n);
    }
    let n = Arc::new(AtomicU32::new(0));
    all.push((key.to_string(), Arc::clone(&n)));
    n
}

/// The connection to the AIO with physical-unit key `key`: the open one if screen or
/// lighting already holds it, otherwise a new one from `open`. A connection the AIO
/// went away from is never handed out: its holders learn it from their next use.
pub(crate) fn connect(
    key: &str,
    name: &str,
    pid: u16,
    clock: Arc<dyn Clock>,
    open: impl FnOnce() -> DeviceResult<Box<dyn HidIo>>,
) -> DeviceResult<AioConn> {
    let mut open_aios = lock(&OPEN);
    open_aios.retain(|(_, w)| w.upgrade().is_some_and(|s| !s.is_gone()));
    if let Some(shared) = open_aios
        .iter()
        .find(|(k, _)| k == key)
        .and_then(|(_, w)| w.upgrade())
    {
        return Ok(AioConn(shared));
    }
    let conn = AioConn::with_resets(name, pid, open()?, clock, lcd_resets(key));
    open_aios.push((key.to_string(), Arc::downgrade(&conn.0)));
    Ok(conn)
}

/// The connection to the AIO with physical-unit key `key` if screen, lighting or fan
/// control holds it open (and the AIO hasn't gone away from it); never opens it.
/// Hold the result only briefly: the AIO stays open while it is held.
pub(crate) fn existing(key: &str) -> Option<AioConn> {
    lock(&OPEN)
        .iter()
        .filter(|(k, _)| k == key)
        .filter_map(|(_, w)| w.upgrade())
        .find(|s| !s.is_gone())
        .map(AioConn)
}

/// The system woke from sleep: every open AIO may have lost its power, and the
/// lighting it showed with it. Their next lighting commands are written even if
/// they equal the last ones, and live fan frames are set up again
/// ([`AioConn::note_reset`]); speeds and the screen's settings go out now and once
/// more when the AIO has settled ([`AioConn::epoch`]). The HydroShift II LCDs are
/// told too ([`super::lianli_usb_link::woke`]).
pub fn woke() {
    woke_where(|_| true);
    super::lianli_usb_link::woke();
}

/// Tells every open connection whose key `matches` that the system woke.
pub(crate) fn woke_where(matches: impl Fn(&str) -> bool) {
    let open: Vec<Arc<Shared>> = lock(&OPEN)
        .iter()
        .filter(|(k, _)| matches(k))
        .filter_map(|(_, w)| w.upgrade())
        .collect();
    for shared in open {
        let conn = AioConn(shared);
        conn.note_reset();
        lock(&conn.0.life).woke_at = Some(conn.0.clock.now());
    }
}

/// A handle on one AIO connection. Clones share it; the device closes when the last
/// clone is dropped.
#[derive(Clone)]
pub(crate) struct AioConn(Arc<Shared>);

/// Why a start-up ended early.
enum Halt {
    GaveUp,
    Failed(DeviceError),
}

fn gave_up() -> DeviceError {
    DeviceError::Io("AIO start-up abandoned".into())
}

impl AioConn {
    /// A connection outside the registry, on a handle that is already open (a screen
    /// opened on its own, tests), for the AIO with product id `pid` (0: only the screen's
    /// reports go out). Settling counts from now.
    pub(crate) fn private(name: &str, pid: u16, hid: Box<dyn HidIo>, clock: Arc<dyn Clock>) -> Self {
        Self::with_resets(name, pid, hid, clock, Arc::default())
    }

    fn with_resets(
        name: &str,
        pid: u16,
        hid: Box<dyn HidIo>,
        clock: Arc<dyn Clock>,
        lcd_resets: Arc<AtomicU32>,
    ) -> Self {
        let opened_at = clock.now();
        Self(Arc::new(Shared {
            name: name.to_string(),
            pid,
            answered: AtomicBool::new(false),
            clock,
            opened_at,
            life: Mutex::new(Life {
                init: Init::Idle,
                firmware: None,
                pending: Vec::new(),
                applied: Vec::new(),
                resets: 0,
                woke_at: None,
                settled_wakes: 0,
            }),
            changed: Condvar::new(),
            turns: Turns::default(),
            hid: Mutex::new(hid),
            status: Mutex::new(None),
            gone: AtomicBool::new(false),
            silence: Mutex::default(),
            lcd_resets,
        }))
    }

    /// The AIO went away from this connection, or stopped answering on it.
    pub(crate) fn is_gone(&self) -> bool {
        self.0.is_gone()
    }

    /// Resets by the screen since the LCD last reported itself available.
    pub(crate) fn lcd_resets(&self) -> &AtomicU32 {
        &self.0.lcd_resets
    }

    /// Runs the AIO's start-up, or waits while another thread runs it. Returns at
    /// once when it is done. `give_up` is asked between steps (at least every
    /// 100 ms while waiting); when it returns true this caller stops, and a start-up
    /// it was running is left for the next caller. Fails with
    /// [`DeviceError::Disconnected`] when the AIO went away.
    pub(crate) fn initialize(&self, give_up: &dyn Fn() -> bool) -> DeviceResult<()> {
        let s = &*self.0;
        loop {
            {
                let mut life = lock(&s.life);
                if s.is_gone() {
                    return Err(DeviceError::Disconnected);
                }
                match life.init {
                    Init::Ready => return Ok(()),
                    Init::Idle => {
                        life.init = Init::Running;
                        break;
                    }
                    Init::Running => drop(s.changed.wait_timeout(life, WAIT_SLICE)),
                }
            }
            // Never with `life` held: `give_up` may take its caller's own locks.
            if give_up() {
                return Err(gave_up());
            }
        }
        let mut runner = Runner { shared: s, done: false };
        let outcome = s.start_up(give_up);
        runner.finish(outcome)
    }

    /// The AIO has answered a firmware request or a handshake on this connection.
    pub(crate) fn answered(&self) -> bool {
        self.0.answered.load(Ordering::SeqCst)
    }

    /// The start-up is done (and the AIO hasn't gone away since).
    pub(crate) fn is_ready(&self) -> bool {
        lock(&self.0.life).init == Init::Ready && !self.0.is_gone()
    }

    pub(crate) fn firmware(&self) -> Option<String> {
        lock(&self.0.life).firmware.clone()
    }

    /// The last pump/fan status the AIO reported.
    pub(crate) fn status(&self) -> Option<Status> {
        lock(&self.0.status).clone()
    }

    /// Locks the HID handle for one exchange.
    pub(crate) fn io(&self) -> Io<'_> {
        self.0.io()
    }

    /// Sends a lighting command (`83` or `85`). Before the start-up is done it is
    /// held back (only the newest per command and pump scope is kept) and sent when
    /// the start-up ends; a command identical to the last one written is skipped.
    pub(crate) fn send_rgb(&self, cmd: u8, payload: &[u8]) -> DeviceResult<Sent> {
        let s = &*self.0;
        let mut life = lock(&s.life);
        if s.is_gone() {
            return Err(DeviceError::Disconnected);
        }
        match life.init {
            Init::Ready => {}
            Init::Idle | Init::Running => {
                defer(&mut life.pending, cmd, payload);
                return Ok(Sent::Deferred);
            }
        }
        if life.pending.is_empty() && life.applied.iter().any(|(c, d)| *c == cmd && d == payload) {
            return Ok(Sent::Unchanged);
        }
        defer(&mut life.pending, cmd, payload);
        s.flush(&mut life)?;
        Ok(Sent::Written)
    }

    /// Drops lighting commands that are still held back (the lighting stopped).
    pub(crate) fn forget_pending_rgb(&self) {
        lock(&self.0.life).pending.clear();
    }

    /// Sends a pump or fan speed command (`8A`/`8B`) now, as one exchange, and
    /// returns true. Before the start-up is done, and before the AIO has answered on
    /// this connection ([`AioConn::answered`]), nothing is sent and it returns false: the
    /// caller keeps the command and sends it later.
    pub(crate) fn send_control(&self, cmd: u8, data: &[u8]) -> DeviceResult<bool> {
        let s = &*self.0;
        let life = lock(&s.life);
        if s.is_gone() {
            return Err(DeviceError::Disconnected);
        }
        match life.init {
            Init::Ready if self.answered() => {}
            Init::Ready | Init::Idle | Init::Running => return Ok(false),
        }
        let mut io = s.io();
        io.write(&a_command(cmd, data))?;
        // Replies would otherwise pile up when only fan control has the AIO open.
        io.drain();
        drop(io);
        drop(life);
        Ok(true)
    }

    /// Asks for the pump/fan status (handshake `81`) unless one arrived less than
    /// `max_age` ago, and reads briefly for the reply. Nothing before the start-up is
    /// done.
    pub(crate) fn poll_status(&self, max_age: Duration) -> DeviceResult<()> {
        if self.0.is_gone() {
            return Err(DeviceError::Disconnected);
        }
        if !self.is_ready() {
            return Ok(());
        }
        let now = self.0.clock.now();
        if self.status().is_some_and(|s| now.saturating_duration_since(s.at) < max_age) {
            return Ok(());
        }
        let mut io = self.io();
        io.write(&a_command(CMD_HANDSHAKE, &[]))?;
        let mut buf = [0u8; INPUT_LEN];
        // The reply updates the shared status as it is read, here or later.
        match io.read(&mut buf, STATUS_READ) {
            Ok(_) => Ok(()),
            Err(DeviceError::Timeout) => {
                io.no_reply();
                Ok(())
            }
            Err(e) => Err(e),
        }
    }

    /// The AIO was reset: it may have changed its lighting and its speeds, so the next
    /// lighting commands are written even if they equal the last ones, and the speeds
    /// go out again ([`AioConn::epoch`]).
    pub(crate) fn note_reset(&self) {
        let mut life = lock(&self.0.life);
        life.applied.clear();
        life.resets += 1;
    }

    /// How many times the AIO was reset on this connection.
    #[cfg(test)]
    pub(crate) fn resets(&self) -> u64 {
        lock(&self.0.life).resets
    }

    /// Changes whenever the AIO may have lost its speeds or its screen's settings:
    /// with every reset and wake, and once more [`WAKE_SETTLE`] after a wake.
    pub(crate) fn epoch(&self) -> u64 {
        let now = self.0.clock.now();
        let mut life = lock(&self.0.life);
        if life
            .woke_at
            .is_some_and(|t| now.saturating_duration_since(t) >= WAKE_SETTLE)
        {
            life.woke_at = None;
            life.settled_wakes += 1;
        }
        life.resets + life.settled_wakes
    }

    #[cfg(test)]
    pub(crate) fn same_as(&self, other: &AioConn) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// Marks the start-up finished (or abandoned) and wakes the waiters, also when the
/// runner panics.
struct Runner<'a> {
    shared: &'a Shared,
    done: bool,
}

impl Runner<'_> {
    fn finish(&mut self, outcome: Result<(), Halt>) -> DeviceResult<()> {
        let s = self.shared;
        let mut life = lock(&s.life);
        let result = match outcome {
            Ok(()) => {
                if let Err(e) = s.flush(&mut life) {
                    tracing::warn!("{}: lighting commands held back for the start-up failed: {e}", s.name);
                }
                life.init = Init::Ready;
                Ok(())
            }
            Err(Halt::GaveUp) => {
                life.init = Init::Idle;
                Err(gave_up())
            }
            Err(Halt::Failed(e)) => {
                // A `Disconnected` marked the connection gone on its way here.
                life.init = Init::Idle;
                Err(e)
            }
        };
        self.done = true;
        drop(life);
        s.changed.notify_all();
        result
    }
}

impl Drop for Runner<'_> {
    fn drop(&mut self) {
        if !self.done {
            lock(&self.shared.life).init = Init::Idle;
            self.shared.changed.notify_all();
        }
    }
}

impl Shared {
    fn is_gone(&self) -> bool {
        self.gone.load(Ordering::SeqCst)
    }

    /// Marks the connection gone when `r` says the AIO went away.
    fn note_result<T>(&self, r: &DeviceResult<T>) {
        if matches!(r, Err(DeviceError::Disconnected)) && !self.gone.swap(true, Ordering::SeqCst) {
            tracing::info!("{}: the AIO went away; it is opened afresh once it is back", self.name);
        }
    }

    /// Marks the connection gone because its handle stopped working, `why`.
    fn give_up(&self, why: &str) {
        if !self.gone.swap(true, Ordering::SeqCst) {
            tracing::warn!("{}: {why}; the AIO is opened afresh", self.name);
        }
    }

    fn io(&self) -> Io<'_> {
        let turn = self.turns.take();
        Io {
            hid: lock(&self.hid),
            _turn: turn,
            shared: self,
        }
    }

    fn note_status(&self, r: &[u8]) {
        if let Some(s) = parse_status(r, self.clock.now()) {
            *lock(&self.status) = Some(s);
        }
    }

    /// Writes the held-back lighting commands in order. On a failed write that one
    /// and the ones after it stay queued for the next attempt.
    fn flush(&self, life: &mut Life) -> DeviceResult<()> {
        if life.pending.is_empty() {
            return Ok(());
        }
        let mut io = self.io();
        while let Some((cmd, data)) = life.pending.first() {
            io.write(&a_command(*cmd, data))?;
            let (cmd, data) = life.pending.remove(0);
            remember(&mut life.applied, cmd, data);
        }
        io.drain();
        Ok(())
    }

    /// lian-li-linux's start-up: settle, firmware, handshake, a pause.
    fn start_up(&self, give_up: &dyn Fn() -> bool) -> Result<(), Halt> {
        let settle = (self.opened_at + SETTLE).saturating_duration_since(self.clock.now());
        if !settle.is_zero() && !self.clock.sleep_unless(settle, give_up) {
            return Err(Halt::GaveUp);
        }
        if lock(&self.life).firmware.is_none() {
            for attempt in 1..=FIRMWARE_ATTEMPTS {
                if give_up() {
                    return Err(Halt::GaveUp);
                }
                let read = self.io().read_firmware(INIT_READ_TIMEOUT);
                match read {
                    Ok(fw) => {
                        tracing::info!("{}: firmware {fw}", self.name);
                        lock(&self.life).firmware = Some(fw);
                        break;
                    }
                    Err(DeviceError::Disconnected) => {
                        return Err(Halt::Failed(DeviceError::Disconnected));
                    }
                    Err(e) => {
                        if attempt % 5 == 0 {
                            tracing::warn!(
                                "{}: firmware read {attempt}/{FIRMWARE_ATTEMPTS} failed: {e}",
                                self.name
                            );
                        }
                        if !self.clock.sleep_unless(FIRMWARE_RETRY, give_up) {
                            return Err(Halt::GaveUp);
                        }
                    }
                }
            }
        }
        let handshake = self.io().handshake();
        match handshake {
            Ok(s) => tracing::info!(
                "{}: fan {} rpm, pump {} rpm, coolant {:.1} °C",
                self.name,
                s.fan_rpm,
                s.pump_rpm,
                s.coolant_temp
            ),
            Err(e) => tracing::warn!("{}: handshake failed: {e}", self.name),
        }
        if !self.clock.sleep_unless(SETTINGS_DELAY, give_up) {
            return Err(Halt::GaveUp);
        }
        Ok(())
    }
}

/// Keeps the newest held-back command per command and pump scope (lian-li-linux's
/// rule): a pump command for all LEDs (scope 2) replaces every pump command, one for
/// the inner (0) or outer (1) ring only that ring's.
fn defer(pending: &mut Commands, cmd: u8, data: &[u8]) {
    let scope = data.first().copied();
    pending.retain(|(old_cmd, old)| {
        *old_cmd != cmd
            || (cmd == CMD_SET_PUMP_LIGHT && scope != Some(SCOPE_ALL) && old.first().copied() != scope)
    });
    pending.push((cmd, data.to_vec()));
}

/// Records a written command: it supersedes the earlier one for the same command
/// and pump scope, and a pump command for one ring also supersedes the last one for
/// all LEDs (which no longer describes the whole pump head).
fn remember(applied: &mut Commands, cmd: u8, data: Vec<u8>) {
    let scope = data.first().copied();
    applied.retain(|(old_cmd, old)| {
        let old_scope = old.first().copied();
        *old_cmd != cmd
            || (cmd == CMD_SET_PUMP_LIGHT
                && scope != Some(SCOPE_ALL)
                && old_scope != scope
                && old_scope != Some(SCOPE_ALL))
    });
    applied.push((cmd, data));
}

/// The HID handle, locked for one exchange.
pub(crate) struct Io<'a> {
    // Fields drop in order: the handle is unlocked before the turn passes on.
    hid: MutexGuard<'a, Box<dyn HidIo>>,
    _turn: Turn<'a>,
    shared: &'a Shared,
}

impl Io<'_> {
    /// The only write to the AIO, for reports [`allowed`] lets through.
    pub(crate) fn write(&mut self, report: &[u8]) -> DeviceResult<()> {
        if self.shared.is_gone() {
            return Err(DeviceError::Disconnected);
        }
        allowed(self.shared.pid, report).map_err(DeviceError::Protocol)?;
        let r = self.hid.write(report);
        self.shared.note_result(&r);
        if matches!(r, Err(DeviceError::Timeout)) {
            self.shared.give_up("a write timed out");
        }
        r
    }

    /// Notes that a request got no reply in time (see [`MISSED_REPLIES`]).
    pub(crate) fn no_reply(&mut self) {
        let mut s = lock(&self.shared.silence);
        if !s.heard {
            return; // One that never answers these isn't worse than when it was opened.
        }
        let now = self.shared.clock.now();
        let since = *s.since.get_or_insert(now);
        s.missed += 1;
        if s.missed >= MISSED_REPLIES && now.saturating_duration_since(since) >= SILENT_FOR {
            self.shared.give_up("no reply to several requests in a row");
        }
    }

    /// Reads one input report, noting pump/fan status replies on the way.
    pub(crate) fn read(&mut self, buf: &mut [u8], timeout: Duration) -> DeviceResult<usize> {
        if self.shared.is_gone() {
            return Err(DeviceError::Disconnected);
        }
        let r = self.hid.read(buf, timeout);
        self.shared.note_result(&r);
        let n = r?;
        {
            let mut s = lock(&self.shared.silence);
            let status = n >= 2 && buf[..2] == [REPORT_A, CMD_HANDSHAKE];
            *s = Silence { heard: s.heard || status, missed: 0, since: None };
        }
        if n >= 2 && buf[0] == REPORT_A && matches!(buf[1], CMD_HANDSHAKE | CMD_GET_FIRMWARE) {
            self.shared.answered.store(true, Ordering::SeqCst);
        }
        self.shared.note_status(&buf[..n]);
        Ok(n)
    }

    /// Reads (a bounded number of) reports that are already waiting, such as replies
    /// to lighting commands: with only the lighting open nobody else reads them, and
    /// a backlog would confuse the screen's next exchanges.
    fn drain(&mut self) {
        let mut buf = [0u8; INPUT_LEN];
        for _ in 0..DRAIN_REPORTS {
            if self.read(&mut buf, DRAIN_WAIT).is_err() {
                return;
            }
        }
    }

    pub(crate) fn responses(&self, wait: Duration, budget: usize) -> Responses {
        Responses {
            deadline: self.shared.clock.now() + wait.max(Duration::from_millis(1)),
            budget,
        }
    }

    /// Reads one report within the wait. `Ok(None)` when a read slice timed out.
    pub(crate) fn read_some(&mut self, w: &mut Responses, buf: &mut [u8]) -> DeviceResult<Option<usize>> {
        let left = w.deadline.saturating_duration_since(self.shared.clock.now());
        if left.is_zero() {
            return Err(DeviceError::Timeout);
        }
        if w.budget == 0 {
            return Err(DeviceError::Protocol("too many unrelated reports".into()));
        }
        match self.read(buf, left.min(READ_SLICE)) {
            Ok(n) => {
                w.budget -= 1;
                Ok(Some(n))
            }
            Err(DeviceError::Timeout) => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// Waits for the reply to A-command `cmd`.
    pub(crate) fn a_reply(&mut self, cmd: u8, w: &mut Responses) -> DeviceResult<Vec<u8>> {
        let mut buf = [0u8; INPUT_LEN];
        loop {
            let Some(n) = self.read_some(w, &mut buf)? else {
                continue;
            };
            if n < 2 {
                return Err(DeviceError::Protocol("short reply".into()));
            }
            if buf[1] == cmd {
                return Ok(buf[..n].to_vec());
            }
        }
    }

    /// Waits for any non-status reply to a B-command; silence is not an error.
    pub(crate) fn read_ack(&mut self, wait: Duration) {
        let mut w = self.responses(wait, 16);
        let mut buf = [0u8; B_LEN];
        loop {
            match self.read_some(&mut w, &mut buf) {
                Ok(None) => continue,
                Ok(Some(n)) if n >= 2 && buf[1] == CMD_HANDSHAKE => continue,
                Ok(Some(_)) => return,
                Err(_) => return,
            }
        }
    }

    fn read_firmware(&mut self, wait: Duration) -> DeviceResult<String> {
        self.write(&a_command(CMD_GET_FIRMWARE, &[]))?;
        let mut w = self.responses(wait, 64);
        let version = firmware_text(&self.a_reply(CMD_GET_FIRMWARE, &mut w)?)?;
        // The build date follows; consume it within the same deadline.
        if let Ok(date) = self.a_reply(CMD_GET_FIRMWARE, &mut w) {
            tracing::debug!("{}: firmware date {:?}", self.shared.name, firmware_text(&date));
        }
        Ok(version)
    }

    fn handshake(&mut self) -> DeviceResult<Status> {
        self.write(&a_command(CMD_HANDSHAKE, &[]))?;
        let mut w = self.responses(READ_TIMEOUT, 64);
        let r = self.a_reply(CMD_HANDSHAKE, &mut w)?;
        parse_status(&r, self.shared.clock.now())
            .ok_or_else(|| DeviceError::Protocol("short handshake reply".into()))
    }
}

/// An AIO that answers firmware and handshake requests, for tests here and in the
/// screen and lighting modules.
#[cfg(test)]
pub(crate) mod testing {
    use super::*;
    use crate::transport::mock::{Event, MockBus, Reply};
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// fan 600 rpm, pump 2400 rpm, coolant valid, 37.5 °C.
    pub(crate) fn status_reply() -> Vec<u8> {
        vec![REPORT_A, CMD_HANDSHAKE, 0, 0, 0, 7, 0x02, 0x58, 0x09, 0x60, 1, 37, 5]
    }

    /// Replies to firmware (`1.6` and a date) and handshake requests, and to every
    /// B-command with a matching acknowledgement.
    pub(crate) fn answering(bus: &MockBus) {
        bus.respond(|e| match e {
            Event::HidWrite(p) if p[0] == REPORT_A && p[1] == CMD_GET_FIRMWARE => vec![
                Reply::Hid(vec![REPORT_A, CMD_GET_FIRMWARE, 0, 0, 0, 3, b'1', b'.', b'6']),
                Reply::Hid(vec![REPORT_A, CMD_GET_FIRMWARE, 0, 0, 0, 4, b'2', b'0', b'2', b'5']),
            ],
            Event::HidWrite(p) if p[0] == REPORT_A && p[1] == CMD_HANDSHAKE => vec![Reply::Hid(status_reply())],
            Event::HidWrite(p) if p[0] == REPORT_B => vec![Reply::Hid(vec![REPORT_B, p[1]])],
            _ => vec![],
        });
    }

    /// Connects to `key` through the registry on `bus`, counting real opens.
    pub(crate) fn connect_mock(key: &str, bus: &MockBus, opens: &Arc<AtomicUsize>) -> DeviceResult<AioConn> {
        let (bus2, opens) = (bus.clone(), Arc::clone(opens));
        connect(key, "Galahad II LCD", 0x7391, bus.clock(), move || {
            opens.fetch_add(1, Ordering::SeqCst);
            Ok(Box::new(bus2.hid()))
        })
    }

    /// A fan light payload the allow-list takes: the still colour `v, v, v` on 24 LEDs.
    pub(crate) fn fan_light(v: u8) -> [u8; 20] {
        let mut p = [0u8; 20];
        p[..6].copy_from_slice(&[MODE_STATIC, 4, 2, v, v, v]);
        p[19] = 24;
        p
    }

    /// A pump light payload the allow-list takes: scope 0, the still colour `v, v, v`.
    pub(crate) fn pump_light(v: u8) -> [u8; 19] {
        let mut p = [0u8; 19];
        p[..7].copy_from_slice(&[0, MODE_STATIC, 4, 2, v, v, v]);
        p
    }

    /// The lighting commands written, as `(command, payload)`.
    pub(crate) fn rgb_writes(bus: &MockBus) -> Vec<(u8, Vec<u8>)> {
        bus.hid_writes()
            .iter()
            .filter(|w| w[0] == REPORT_A && matches!(w[1], CMD_SET_PUMP_LIGHT | CMD_SET_FAN_LIGHT))
            .map(|w| (w[1], w[A_HEADER..A_HEADER + w[5] as usize].to_vec()))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::testing::*;
    use super::*;
    use crate::transport::mock::MockBus;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::mpsc;

    /// One packet of a screen frame, as the allow-list takes it.
    fn jpeg_packet() -> [u8; B_LEN] {
        b_command(CMD_SEND_JPEG, &[0xFF, 0xD8, 1, 2])[0]
    }

    fn private(bus: &MockBus) -> AioConn {
        AioConn::private("Galahad II LCD", 0x7391, Box::new(bus.hid()), bus.clock())
    }

    #[test]
    fn held_back_commands_keep_the_newest_per_command_and_scope() {
        // lian-li-linux's test of the same rule.
        let mut pending = Vec::new();
        for value in 0..100 {
            defer(&mut pending, CMD_SET_FAN_LIGHT, &[value]);
            for scope in [2, 0, 1] {
                defer(&mut pending, CMD_SET_PUMP_LIGHT, &[scope, value]);
            }
            assert_eq!(pending.len(), 4);
        }
        assert_eq!(pending[0], (CMD_SET_FAN_LIGHT, vec![99]));
        assert_eq!(pending[1], (CMD_SET_PUMP_LIGHT, vec![2, 99]));
        assert_eq!(pending[2], (CMD_SET_PUMP_LIGHT, vec![0, 99]));
        assert_eq!(pending[3], (CMD_SET_PUMP_LIGHT, vec![1, 99]));
        defer(&mut pending, CMD_SET_PUMP_LIGHT, &[2, 100]);
        assert_eq!(pending.len(), 2);
        assert_eq!(pending[1], (CMD_SET_PUMP_LIGHT, vec![2, 100]));
    }

    #[test]
    fn written_commands_remember_what_the_aio_shows() {
        let mut applied = Vec::new();
        remember(&mut applied, CMD_SET_PUMP_LIGHT, vec![2, 1]);
        remember(&mut applied, CMD_SET_FAN_LIGHT, vec![5]);
        remember(&mut applied, CMD_SET_PUMP_LIGHT, vec![1, 7]);
        // The outer ring changed, so "all LEDs" no longer holds.
        assert_eq!(applied, vec![(CMD_SET_FAN_LIGHT, vec![5]), (CMD_SET_PUMP_LIGHT, vec![1, 7])]);
        remember(&mut applied, CMD_SET_PUMP_LIGHT, vec![0, 3]);
        remember(&mut applied, CMD_SET_PUMP_LIGHT, vec![2, 4]);
        assert_eq!(applied, vec![(CMD_SET_FAN_LIGHT, vec![5]), (CMD_SET_PUMP_LIGHT, vec![2, 4])]);
    }

    #[test]
    fn lighting_waits_for_the_start_up_then_goes_out_in_order() {
        let bus = MockBus::new();
        answering(&bus);
        let conn = private(&bus);
        let pump = [2u8, 1, 4, 2, 255, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        assert_eq!(conn.send_rgb(CMD_SET_FAN_LIGHT, &fan_light(9)).unwrap(), Sent::Deferred);
        assert_eq!(conn.send_rgb(CMD_SET_PUMP_LIGHT, &pump).unwrap(), Sent::Deferred);
        assert_eq!(conn.send_rgb(CMD_SET_FAN_LIGHT, &fan_light(7)).unwrap(), Sent::Deferred);
        assert!(bus.hid_writes().is_empty(), "nothing before the start-up");

        conn.initialize(&|| false).unwrap();
        assert!(conn.is_ready());
        assert_eq!(conn.firmware().as_deref(), Some("1.6"));
        assert_eq!(conn.status().unwrap().pump_rpm, 2400);
        let cmds: Vec<u8> = bus.hid_writes().iter().map(|w| w[1]).collect();
        // Firmware, handshake, then the newest fan and pump commands in queue order.
        assert_eq!(cmds, vec![CMD_GET_FIRMWARE, CMD_HANDSHAKE, CMD_SET_PUMP_LIGHT, CMD_SET_FAN_LIGHT]);
        assert_eq!(rgb_writes(&bus), vec![(CMD_SET_PUMP_LIGHT, pump.to_vec()), (CMD_SET_FAN_LIGHT, fan_light(7).to_vec())]);
        assert_eq!(bus.sleeps(), vec![SETTLE, SETTINGS_DELAY]);
        let w = &bus.hid_writes()[2];
        assert_eq!((w.len(), w[0], w[5]), (64, REPORT_A, 19));

        // Once ready, commands go out at once, and an unchanged one not at all.
        bus.clear_events();
        assert_eq!(conn.send_rgb(CMD_SET_FAN_LIGHT, &fan_light(7)).unwrap(), Sent::Unchanged);
        assert_eq!(conn.send_rgb(CMD_SET_FAN_LIGHT, &fan_light(8)).unwrap(), Sent::Written);
        assert_eq!(rgb_writes(&bus), vec![(CMD_SET_FAN_LIGHT, fan_light(8).to_vec())]);
        conn.note_reset();
        assert_eq!(conn.send_rgb(CMD_SET_FAN_LIGHT, &fan_light(8)).unwrap(), Sent::Written, "again after a reset");
        // A second start-up request returns at once.
        bus.clear_events();
        conn.initialize(&|| false).unwrap();
        assert!(bus.events().is_empty());
    }

    #[test]
    fn replies_to_lighting_commands_do_not_pile_up() {
        let bus = MockBus::new();
        answering(&bus);
        let conn = private(&bus);
        conn.initialize(&|| false).unwrap();
        for _ in 0..20 {
            bus.push_hid(vec![REPORT_A, CMD_SET_FAN_LIGHT, 0, 0, 0, 1, 1]);
        }
        bus.push_hid(status_reply());
        conn.send_rgb(CMD_SET_FAN_LIGHT, &fan_light(3)).unwrap();
        assert_eq!(bus.pending_hid(), 21 - DRAIN_REPORTS, "a bounded drain");
        conn.send_rgb(CMD_SET_FAN_LIGHT, &fan_light(4)).unwrap();
        conn.send_rgb(CMD_SET_FAN_LIGHT, &fan_light(5)).unwrap();
        assert_eq!(bus.pending_hid(), 0);
        assert!(conn.status().is_some(), "status replies are still noted");
        // Every read in a drain is short.
        assert!(bus.events().iter().all(|e| match e {
            crate::transport::mock::Event::HidRead { timeout, .. } => *timeout <= READ_TIMEOUT,
            _ => true,
        }));
    }

    #[test]
    fn forgotten_commands_are_not_sent() {
        let bus = MockBus::new();
        answering(&bus);
        let conn = private(&bus);
        conn.send_rgb(CMD_SET_FAN_LIGHT, &fan_light(1)).unwrap();
        conn.forget_pending_rgb();
        conn.initialize(&|| false).unwrap();
        assert!(rgb_writes(&bus).is_empty());
    }

    #[test]
    fn a_failed_write_is_retried_with_the_next_command() {
        let bus = MockBus::new();
        answering(&bus);
        let conn = private(&bus);
        conn.initialize(&|| false).unwrap();
        bus.clear_events();
        bus.fail_hid_writes(1, crate::transport::mock::Fail::Stall);
        assert!(conn.send_rgb(CMD_SET_FAN_LIGHT, &fan_light(1)).is_err());
        assert_eq!(conn.send_rgb(CMD_SET_PUMP_LIGHT, &pump_light(2)).unwrap(), Sent::Written);
        let writes = rgb_writes(&bus);
        assert_eq!(writes.len(), 3, "failed attempt, retry, then the new one: {writes:?}");
        assert_eq!(writes[1], (CMD_SET_FAN_LIGHT, fan_light(1).to_vec()));
        assert_eq!(writes[2], (CMD_SET_PUMP_LIGHT, pump_light(2).to_vec()));
    }

    #[test]
    fn one_open_per_unit_whoever_comes_first() {
        let bus = MockBus::new();
        let opens = Arc::new(AtomicUsize::new(0));
        let key = "test:one_open_per_unit";
        let screen = connect_mock(key, &bus, &opens).unwrap();
        let lighting = connect_mock(key, &bus, &opens).unwrap();
        assert!(screen.same_as(&lighting));
        assert_eq!(opens.load(Ordering::SeqCst), 1);
        drop(screen);
        let again = connect_mock(key, &bus, &opens).unwrap();
        assert!(again.same_as(&lighting), "still open while the lighting holds it");
        drop((again, lighting));
        let fresh = connect_mock(key, &bus, &opens).unwrap();
        assert_eq!(opens.load(Ordering::SeqCst), 2, "opened again after everyone let go");
        let other = connect_mock("test:another_unit", &bus, &opens).unwrap();
        assert!(!other.same_as(&fresh));
        // A failed open leaves nothing behind.
        let failed = connect("test:fails", "x", 0x7391, bus.clock(), || Err(DeviceError::Io("busy".into())));
        assert!(failed.is_err());
        assert!(connect_mock("test:fails", &bus, &opens).is_ok());
    }

    #[test]
    fn the_start_up_runs_once_and_others_wait_for_it() {
        let bus = MockBus::new();
        let conn = private(&bus);
        // The runner is held inside the start-up until released.
        let (entered_tx, entered) = mpsc::channel();
        let (release, held) = mpsc::channel::<()>();
        let held = Mutex::new(held);
        let entered_tx = Mutex::new(entered_tx);
        bus.respond(move |e| {
            if matches!(e, crate::transport::mock::Event::HidWrite(p) if p[1] == CMD_GET_FIRMWARE) {
                let _ = lock(&entered_tx).send(());
                let _ = lock(&held).recv();
                return vec![
                    crate::transport::mock::Reply::Hid(vec![REPORT_A, CMD_GET_FIRMWARE, 0, 0, 0, 1, b'2']),
                ];
            }
            vec![]
        });
        let runner = conn.clone();
        let first = std::thread::spawn(move || runner.initialize(&|| false));
        entered.recv_timeout(Duration::from_secs(30)).unwrap();
        let waiter = conn.clone();
        let (done_tx, done) = mpsc::channel();
        let second = std::thread::spawn(move || done_tx.send(waiter.initialize(&|| false)).unwrap());
        assert!(done.recv_timeout(Duration::from_millis(150)).is_err(), "waits for the runner");
        release.send(()).unwrap();
        first.join().unwrap().unwrap();
        done.recv_timeout(Duration::from_secs(30)).unwrap().unwrap();
        second.join().unwrap();
        let fw = bus.hid_writes().iter().filter(|w| w[1] == CMD_GET_FIRMWARE).count();
        assert_eq!(fw, 1, "one start-up");
        assert_eq!(conn.firmware().as_deref(), Some("2"));
    }

    #[test]
    fn an_abandoned_start_up_is_taken_over() {
        let bus = MockBus::new();
        answering(&bus);
        let conn = private(&bus);
        // The runner gives up during the settle (before anything is written).
        assert!(conn.initialize(&|| true).is_err());
        assert!(!conn.is_ready());
        assert!(bus.hid_writes().is_empty());
        // 4 s later the next caller takes over; settling counts from the open.
        bus.clock().sleep(Duration::from_secs(4));
        let stop = AtomicBool::new(false);
        conn.initialize(&|| stop.load(Ordering::Relaxed)).unwrap();
        assert!(conn.is_ready());
        assert_eq!(
            bus.sleeps(),
            vec![Duration::from_secs(4), Duration::from_secs(6), SETTINGS_DELAY]
        );
        assert_eq!(conn.firmware().as_deref(), Some("1.6"));
    }

    #[test]
    fn a_connection_the_aio_went_away_from_is_never_handed_out_again() {
        let old = MockBus::new();
        answering(&old);
        let opens = Arc::new(AtomicUsize::new(0));
        let key = "test:gone_is_skipped";
        let screen = connect_mock(key, &old, &opens).unwrap();
        let lighting = connect_mock(key, &old, &opens).unwrap();
        screen.initialize(&|| false).unwrap();
        assert!(existing(key).is_some());
        // Reseated: the screen's next frame finds the handle dead.
        old.fail_hid_writes(1, crate::transport::mock::Fail::Disconnected);
        assert!(matches!(screen.io().write(&jpeg_packet()), Err(DeviceError::Disconnected)));
        drop(screen);
        // The lighting still holds the connection; every use of it fails at once,
        // without touching the dead handle.
        old.clear_events();
        assert!(matches!(lighting.send_rgb(CMD_SET_FAN_LIGHT, &fan_light(1)), Err(DeviceError::Disconnected)));
        assert!(matches!(lighting.send_control(CMD_SET_PUMP_SPEED, &[0, 60]), Err(DeviceError::Disconnected)));
        assert!(matches!(lighting.poll_status(Duration::ZERO), Err(DeviceError::Disconnected)));
        assert!(matches!(lighting.initialize(&|| false), Err(DeviceError::Disconnected)));
        assert!(!lighting.is_ready());
        assert!(old.events().is_empty());
        assert!(existing(key).is_none(), "fan control doesn't get it either");
        // The AIO is back: the screen opened again gets a fresh handle and start-up.
        let new = MockBus::new();
        answering(&new);
        let screen = connect_mock(key, &new, &opens).unwrap();
        assert_eq!(opens.load(Ordering::SeqCst), 2);
        assert!(!screen.same_as(&lighting));
        screen.initialize(&|| false).unwrap();
        assert_eq!(new.sleeps(), vec![SETTLE, SETTINGS_DELAY]);
        assert!(existing(key).is_some_and(|c| c.same_as(&screen)));
        // The next user joins the fresh connection.
        let fans = connect_mock(key, &new, &opens).unwrap();
        assert!(fans.same_as(&screen));
        assert_eq!(opens.load(Ordering::SeqCst), 2);
    }

    /// A HID handle whose reads find the device gone.
    struct GoneOnRead;

    impl HidIo for GoneOnRead {
        fn write(&mut self, _: &[u8]) -> DeviceResult<()> {
            Ok(())
        }

        fn read(&mut self, _: &mut [u8], _: Duration) -> DeviceResult<usize> {
            Err(DeviceError::Disconnected)
        }
    }

    #[test]
    fn a_read_that_finds_the_aio_gone_marks_the_connection_too() {
        let conn = AioConn::private("test", 0x7391, Box::new(GoneOnRead), Arc::new(crate::clock::SystemClock));
        let mut buf = [0u8; INPUT_LEN];
        assert!(matches!(conn.io().read(&mut buf, READ_SLICE), Err(DeviceError::Disconnected)));
        assert!(matches!(conn.send_rgb(CMD_SET_FAN_LIGHT, &fan_light(1)), Err(DeviceError::Disconnected)));
        assert!(matches!(conn.initialize(&|| false), Err(DeviceError::Disconnected)));
    }

    #[test]
    fn after_sleep_lighting_commands_are_written_again() {
        let bus = MockBus::new();
        answering(&bus);
        let opens = Arc::new(AtomicUsize::new(0));
        let key = "test:woke";
        let conn = connect_mock(key, &bus, &opens).unwrap();
        conn.initialize(&|| false).unwrap();
        assert_eq!(conn.send_rgb(CMD_SET_FAN_LIGHT, &fan_light(7)).unwrap(), Sent::Written);
        assert_eq!(conn.send_rgb(CMD_SET_FAN_LIGHT, &fan_light(7)).unwrap(), Sent::Unchanged);
        let resets = conn.resets();
        // What `woke` does, for this test's AIO only (other tests run alongside).
        woke_where(|k| k == key);
        // (Live fan frames, which this count once set up again, are gone: third check.)
        assert_eq!(conn.resets(), resets + 1, "the wake counts as a reset");
        assert_eq!(conn.send_rgb(CMD_SET_FAN_LIGHT, &fan_light(7)).unwrap(), Sent::Written, "the AIO may have lost it");
        woke_where(|k| k == "test:another_aio");
        assert_eq!(conn.resets(), resets + 1);
    }

    #[test]
    fn a_write_that_times_out_ends_the_connection_for_everyone() {
        let bus = MockBus::new();
        answering(&bus);
        let opens = Arc::new(AtomicUsize::new(0));
        let key = "test:write_timeout";
        let screen = connect_mock(key, &bus, &opens).unwrap();
        let fans = connect_mock(key, &bus, &opens).unwrap();
        screen.initialize(&|| false).unwrap();
        bus.fail_hid_writes(1, crate::transport::mock::Fail::Timeout);
        assert!(matches!(screen.io().write(&jpeg_packet()), Err(DeviceError::Timeout)));
        bus.clear_events();
        // Nobody writes to the handle again, neither as a command nor as an exchange.
        assert!(matches!(screen.io().write(&jpeg_packet()), Err(DeviceError::Disconnected)));
        assert!(matches!(fans.send_control(CMD_SET_PUMP_SPEED, &[0, 60]), Err(DeviceError::Disconnected)));
        assert!(bus.events().is_empty());
        // The next user gets a fresh handle, though both still hold the old one.
        let again = connect_mock(key, &bus, &opens).unwrap();
        assert_eq!(opens.load(Ordering::SeqCst), 2);
        again.initialize(&|| false).unwrap();
        assert!(again.send_control(CMD_SET_PUMP_SPEED, &[0, 60]).unwrap());
    }

    #[test]
    fn an_aio_that_stops_answering_ends_the_connection() {
        let bus = MockBus::new();
        answering(&bus);
        let conn = private(&bus);
        conn.initialize(&|| false).unwrap();
        let ask = || {
            bus.clock().sleep(Duration::from_secs(1));
            conn.poll_status(Duration::from_millis(500))
        };
        // Two missed replies, then one that came late: fine.
        bus.respond(|_| vec![]);
        ask().unwrap();
        ask().unwrap();
        bus.push_hid(status_reply());
        ask().unwrap();
        ask().unwrap();
        ask().unwrap();
        assert!(!conn.is_gone());
        // The third in a row.
        ask().unwrap();
        assert!(conn.is_gone());
        assert!(matches!(ask(), Err(DeviceError::Disconnected)));
    }

    #[test]
    fn only_a_lasting_silence_after_an_answer_counts() {
        let bus = MockBus::new();
        answering(&bus);
        let conn = private(&bus);
        conn.initialize(&|| false).unwrap();
        for _ in 0..10 {
            conn.io().no_reply(); // All at the same moment.
        }
        assert!(!conn.is_gone());
        // An AIO that never answered at all keeps its connection too.
        let mute = MockBus::new();
        let conn = private(&mute);
        conn.initialize(&|| false).unwrap();
        for _ in 0..10 {
            mute.clock().sleep(Duration::from_secs(1));
            conn.poll_status(Duration::ZERO).unwrap();
        }
        assert!(!conn.is_gone());
    }

    #[test]
    fn an_unplugged_aio_fails_everyone() {
        let bus = MockBus::new();
        bus.fail_hid_writes(1, crate::transport::mock::Fail::Disconnected);
        let conn = private(&bus);
        conn.send_rgb(CMD_SET_FAN_LIGHT, &fan_light(1)).unwrap();
        assert!(matches!(conn.initialize(&|| false), Err(DeviceError::Disconnected)));
        assert!(matches!(conn.initialize(&|| false), Err(DeviceError::Disconnected)));
        assert!(matches!(conn.send_rgb(CMD_SET_FAN_LIGHT, &fan_light(1)), Err(DeviceError::Disconnected)));
    }

    /// A HID handle that takes real time per report, like a busy USB link, and
    /// records the report id and command of every write.
    struct SlowHid {
        per_write: Duration,
        log: Arc<Mutex<Vec<(u8, u8)>>>,
    }

    impl HidIo for SlowHid {
        fn write(&mut self, report: &[u8]) -> DeviceResult<()> {
            std::thread::sleep(self.per_write);
            lock(&self.log).push((report[0], report[1]));
            Ok(())
        }

        fn read(&mut self, _: &mut [u8], _: Duration) -> DeviceResult<usize> {
            Err(DeviceError::Timeout)
        }
    }

    #[test]
    fn lighting_gets_its_turn_while_the_screen_streams_back_to_back() {
        // A screen frame of 20 packets at 1 ms each, sent back to back with no pause
        // between frames: with a plain mutex the screen thread lets go and takes the
        // handle again before a waiting lighting update wakes up.
        const FRAME_PACKETS: usize = 20;
        const UPDATES: usize = 10;
        let log = Arc::new(Mutex::new(Vec::new()));
        let hid = SlowHid { per_write: Duration::from_millis(1), log: log.clone() };
        let conn = AioConn::private("test", 0x7391, Box::new(hid), Arc::new(crate::clock::SystemClock));
        let streaming = Arc::new(AtomicBool::new(true));
        let screen = {
            let (conn, streaming) = (conn.clone(), streaming.clone());
            std::thread::spawn(move || {
                let mut frames = 0;
                while streaming.load(Ordering::Relaxed) {
                    let mut io = conn.io();
                    for _ in 0..FRAME_PACKETS {
                        io.write(&jpeg_packet()).unwrap();
                    }
                    drop(io);
                    frames += 1;
                }
                frames
            })
        };
        // Let the screen get going, then send lighting updates as fast as they go.
        std::thread::sleep(Duration::from_millis(30));
        let started = Instant::now();
        let mut longest = Duration::ZERO;
        for _ in 0..UPDATES {
            let asked = Instant::now();
            let mut io = conn.io();
            longest = longest.max(asked.elapsed());
            io.write(&a_command(CMD_SET_PUMP_LIGHT, &pump_light(1))).unwrap();
            drop(io);
        }
        let took = started.elapsed();
        streaming.store(false, Ordering::Relaxed);
        let frames = screen.join().unwrap();
        // Each update waited for about one screen frame (20 ms), never many.
        assert!(longest < Duration::from_millis(150), "an update waited {longest:?}");
        assert!(took < Duration::from_millis(1000), "{UPDATES} updates took {took:?}");
        assert!(frames >= UPDATES, "the screen kept streaming: {frames} frames");
        // No lighting packet landed inside a screen frame.
        let log = lock(&log);
        let mut run = 0;
        for &(id, _) in log.iter() {
            if id == REPORT_B {
                run += 1;
            } else {
                assert_eq!(run % FRAME_PACKETS, 0, "a lighting packet split a screen frame");
                run = 0;
            }
        }
        assert_eq!(log.iter().filter(|w| w.0 == REPORT_A).count(), UPDATES);
    }

    /// Third check (`docs/research/lianli.md` T.7): the live fan frames (B-command `14`),
    /// the fans handed to the motherboard (`8B` with source 1) and the fans' other
    /// effects can't go out to the Galahad II LCD or Vision; the HydroShift LCDs get the
    /// screen's reports only.
    #[test]
    fn the_allow_list_lets_out_only_what_candela_sends() {
        let a = |cmd: u8, data: &[u8]| a_command(cmd, data).to_vec();
        let b = |cmd: u8, data: &[u8]| b_command(cmd, data)[0].to_vec();
        let mut fan_effect = fan_light(9);
        fan_effect[0] = 1; // The rainbow, by lian-li-linux's numbers.
        let mut follow = fan_light(9);
        follow[18] = 1;
        let mut voice = pump_light(9);
        voice[1] = 12;
        let screen = [
            a(CMD_HANDSHAKE, &[]),
            a(CMD_GET_FIRMWARE, &[]),
            a(CMD_RESET_DEVICE, &[]),
            b(CMD_LCD_CONTROL, &[1, 50, 0, 0, 0, 0, 0, 24]),
            b(CMD_SEND_JPEG, &[0xFF, 0xD8, 1, 2]),
            b(CMD_LCD_AVAILABLE, &[]),
        ];
        let cooler = [
            a(CMD_SET_PUMP_LIGHT, &pump_light(9)),
            a(CMD_SET_FAN_LIGHT, &fan_light(9)),
            a(CMD_SET_PUMP_SPEED, &[0, 50]),
            a(CMD_SET_PUMP_SPEED, &[1, 100]),
            a(CMD_SET_FAN_SPEED, &[0, 10]),
            a(CMD_SET_FAN_SPEED, &[0, 100]),
        ];
        let never = [
            b(0x14, &[1, 255, 0, 0]),
            a(CMD_SET_FAN_SPEED, &[1, 100]),
            a(CMD_SET_FAN_SPEED, &[1, 0]),
            a(CMD_SET_FAN_SPEED, &[0, 9]),
            a(CMD_SET_PUMP_SPEED, &[0, 49]),
            a(CMD_SET_PUMP_SPEED, &[1, 50]),
            a(CMD_SET_PUMP_SPEED, &[2, 100]),
            a(CMD_SET_FAN_LIGHT, &fan_effect),
            a(CMD_SET_FAN_LIGHT, &follow),
            a(CMD_SET_PUMP_LIGHT, &voice),
            a(CMD_HANDSHAKE, &[1]),
            a(0x8C, &[]),
            a(0x14, &[]),
            fan_light(9).to_vec(),
        ];
        for pid in [0x7391, 0x7395] {
            for r in screen.iter().chain(&cooler) {
                assert_eq!(allowed(pid, r), Ok(()), "{pid:04x} {:02x?}", &r[..8]);
            }
            for r in &never {
                assert!(allowed(pid, r).is_err(), "{pid:04x} {:02x?}", &r[..8]);
            }
        }
        for pid in [0x7398, 0x7399, 0x739A, 0] {
            for r in &screen {
                assert_eq!(allowed(pid, r), Ok(()), "{pid:04x} {:02x?}", &r[..8]);
            }
            for r in cooler.iter().chain(&never) {
                assert!(allowed(pid, r).is_err(), "{pid:04x} {:02x?}", &r[..8]);
            }
        }
        // What is refused never reaches the AIO.
        let bus = MockBus::new();
        answering(&bus);
        let conn = private(&bus);
        conn.initialize(&|| false).unwrap();
        bus.clear_events();
        for r in &never {
            assert!(matches!(conn.io().write(r), Err(DeviceError::Protocol(_))));
        }
        assert!(conn.send_control(CMD_SET_FAN_SPEED, &[1, 100]).is_err());
        assert!(bus.hid_writes().is_empty());
    }

    /// Third check (T.7): no speed goes out before the AIO has answered the firmware
    /// request or a handshake on this connection.
    #[test]
    fn speeds_wait_for_the_aio_to_answer() {
        let bus = MockBus::new();
        let conn = private(&bus);
        // The start-up gives up asking and goes on; speeds don't.
        conn.initialize(&|| false).unwrap();
        assert!(conn.is_ready() && !conn.answered());
        bus.clear_events();
        assert!(!conn.send_control(CMD_SET_PUMP_SPEED, &[0, 80]).unwrap());
        assert!(bus.hid_writes().is_empty());
        // A reply to another command is no answer.
        bus.push_hid(vec![REPORT_A, CMD_SET_FAN_LIGHT, 0, 0, 0, 1, 1]);
        conn.poll_status(Duration::ZERO).unwrap();
        assert!(!conn.answered());
        bus.push_hid(status_reply());
        conn.poll_status(Duration::ZERO).unwrap();
        assert!(conn.answered());
        bus.clear_events();
        assert!(conn.send_control(CMD_SET_PUMP_SPEED, &[0, 80]).unwrap());
        assert_eq!(bus.hid_writes(), vec![a_command(CMD_SET_PUMP_SPEED, &[0, 80]).to_vec()]);
    }
}
