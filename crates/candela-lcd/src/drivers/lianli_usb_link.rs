//! The USB connection of Lian Li's screens with vendor id `0x1CBE`, shared on the
//! HydroShift II LCD by the screen and the pump and fan control, and the allow-list in
//! front of its only write.
//!
//! **Experimental**, untested on real hardware. Ported from lian-li-linux
//! (<https://github.com/sgtaziz/lian-li-linux>, commit 09b7ffecc8; Copyright (c) 2026
//! sgtaziz, MIT licence, see the NOTICE file of this crate):
//! `crates/lianli-devices/src/winusb/lcd/core.rs` (`LcdLink`: the handle the screen
//! and the HydroShift II's control share; `buffer_level`; `control_send_allowed` with
//! its levels and gaps) and the command list of `crates/lianli-devices/src/crypto.rs`.
//! The allow-list is Candela's own.
//!
//! # Sharing
//!
//! On the HydroShift II LCD the screen ([`super::lianli_usb_lcd`]) and the pump and
//! fans ([`super::lianli_h2_aio`]) talk over one interface. Whichever needs it first
//! opens it and registers it by the device's USB port; the other joins it
//! ([`connect`]). Every exchange (a write, its reply, draining the pipe) holds the
//! connection's lock, so no reply reaches the wrong command.
//!
//! # The panel's buffer and the pump and fan command
//!
//! The reply to a frame or to QueryBlock carries the panel's buffer level, which the
//! connection keeps: from the moment a frame or QueryBlock goes out it is unknown,
//! until a reply brings it. The screen streams while its last frame went
//! out less than 2 s ago ([`LinkIo::streaming`]). Both are kept behind the lock, so
//! whoever holds it sees every frame sent before.
//!
//! lian-li-linux found (usbmon) that a SyncPumpFan landing while the panel reports
//! level 3 or 4 in the middle of a stream hangs the panel's MCU: bulk IN goes silent,
//! sometimes until a power cycle. So while the screen streams, SyncPumpFan is held
//! ([`LinkIo::hold_cooling`]): the latest values replace the ones waiting, which keep
//! their place in time. It goes out ([`LinkIo::flush_cooling`]) only at a level of at
//! most 1, or at most 3 once it has waited 3 s (panels can sit at 3 for minutes, which
//! would starve it), and at least 3.6 s after the last one (L-Connect's cadence: the
//! firmware wedges under faster writes); an unknown level holds it. The screen tries
//! after each frame and the pump and fan control each time it is called. One that the
//! rule still holds after 3 s, the 3.6 s being over, is overdue
//! ([`LinkIo::cooling_overdue`]): the screen then gives it a window before its next
//! frame, waiting for the buffer to drain to 1, so the AIO is never left long enough
//! without a command to take its own control back. A panel that never reports its
//! level keeps it held while the screen streams, and the AIO keeps its own control.
//! Without a stream the rule doesn't apply: the pump and fan control paces the
//! command itself ([`super::lianli_h2_aio`]).
//!
//! # The allow-list
//!
//! [`LinkIo::write`] is the only place a packet reaches the device, and [`check`]
//! runs right before it. It decrypts the header and lets a packet through only if it
//! is one Candela sends to that model, with the parameters it sends it with:
//!
//! - every screen: GetVer, QueryBlock, brightness 0-100, a JPEG or PNG frame whose
//!   header declares its exact length and that fits the model's limit;
//! - StopPlay and the clock (SyncClock in mode 2, StopClock) on the models whose
//!   start-up sends them, the frame rate only at the one value the model's start-up
//!   sets, GetH264Block on the OLED Curve, Universal Screen and Vision 9.2";
//! - the OLED Curve's WarnSwitch off, frames hidden (none) and ClearPng; the Flex
//!   LCDs' third layer (a PNG at 0, 0);
//! - on the HydroShift II LCD: GetH2Params, and SyncPumpFan with its fixed prefix, a
//!   valid CRC and a pump value no slower than 1600 rpm (the pump floor);
//! - on the SL V3 and TL V2 LCD fans (the older header): GetVer, the frame rate 120,
//!   brightness 0-100, and a JPEG frame in the fixed 102,400-byte transfer.
//!
//! Nothing else goes out, so never lian-li-linux's other commands: the HydroShift II
//! ring light's upload (PushRgbData, `0xFC`: a loop the AIO plays on its own and may
//! keep, see [`super::lianli_h2_aio`]), reboot (`0x0B`), rotation (`0x0D`), the
//! start-up picture written to the device's storage (`0x28`), the hardware revision
//! (`0x80`), H.264 playback (`0x79`, `0x70`), desktop mode (`0x96`) or the wireless
//! theme (`0xF9`).

use super::lianli_crypto::{
    CMD_BRIGHTNESS, CMD_CLEAR_PNG, CMD_FRAME_RATE, CMD_GET_H2_PARAMS, CMD_GET_H264_BLOCK,
    CMD_GET_VER, CMD_HIDE_SHOW_FRAMES, CMD_PUSH_JPG, CMD_PUSH_PNG, CMD_PUSH_RGB_DATA,
    CMD_QUERY_BLOCK, CMD_SET_CLOCK, CMD_STOP_CLOCK, CMD_STOP_PLAY, CMD_SYNC_PUMP_FAN,
    CMD_WARN_SWITCH, HEADER_LEN, decrypt_header, decrypt_legacy_header,
    sync_pump_fan_params,
};
use crate::clock::Clock;
use crate::transport::BulkIo;
use candela_core::{DeviceError, DeviceResult};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};

pub(crate) const EP_OUT: u8 = 0x01;
pub(crate) const EP_IN: u8 = 0x81;
pub(crate) const REPLY_LEN: usize = 512;
/// Each read while draining stale replies.
pub(crate) const FLUSH_READ: Duration = Duration::from_millis(5);
/// The LCD fans' frames: header, JPEG and zeros, always this long.
pub(crate) const FAN_LCD_TRANSFER: usize = 102_400;
/// A command header's plaintext, before its padding.
const PLAINTEXT_LEN: usize = 500;
/// The pump's floor, lian-li-linux's `PUMP_MIN_RPM`.
pub(crate) const PUMP_MIN_RPM: u16 = 1600;
/// The pump's top speed, by model.
pub(crate) const PUMP_MAX_RPM_CIRCLE: u16 = 2500;
pub(crate) const PUMP_MAX_RPM_SQUARE: u16 = 3200;

/// Control commands' writes (lian-li-linux's `LCD_WRITE_TIMEOUT`).
pub(crate) const CONTROL_WRITE: Duration = Duration::from_millis(200);
/// SyncPumpFan's reply wait: at 50 ms a slower answer stayed queued and poisoned the
/// next read.
pub(crate) const SYNC_REPLY_WAIT: Duration = Duration::from_millis(250);
/// The screen streams while its last frame went out less than this long ago.
pub(crate) const STREAM_WINDOW: Duration = Duration::from_secs(2);
/// A held SyncPumpFan goes out at this buffer level or below (lian-li-linux's
/// `CONTROL_SAFE_LEVEL`)...
pub(crate) const CONTROL_SAFE_LEVEL: u8 = 1;
/// ...or at this one once it has waited [`CONTROL_RELAX_AFTER`]
/// (`CONTROL_RELAXED_LEVEL`): panels can hold level 3 for minutes.
pub(crate) const CONTROL_RELAXED_LEVEL: u8 = 3;
pub(crate) const CONTROL_RELAX_AFTER: Duration = Duration::from_secs(3);
/// The least time between two SyncPumpFan while the screen streams: L-Connect's
/// cadence; the firmware wedges under faster writes (`CONTROL_MIN_GAP`).
pub(crate) const CONTROL_MIN_GAP: Duration = Duration::from_millis(3_600);

/// Which model a connection serves, for the allow-list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// HydroShift II LCD Circle (`a021`) or Square (`a034`).
    H2Lcd { square: bool },
    /// HydroShift II OLED Curve (`a068`).
    OledCurve,
    /// Lancool 207 Digital (`a065`).
    Lancool207,
    /// Universal Screen 8.8" (`a088`) and Vision 9.2" (`a092`).
    Bar,
    /// TL Flex LCD (`a018`) and SL Infinity Flex LCD (`a019`).
    Flex,
    /// The screens of the SL V3 (`0005`) and TL V2 (`0006`) LCD fans, older headers.
    FanLcd,
}

impl Kind {
    /// The model's start-up stops the firmware's own playback (not the Flex LCDs).
    pub fn stop_play(self) -> bool {
        !matches!(self, Kind::Flex | Kind::FanLcd)
    }

    /// The one frame rate the model's start-up sets.
    pub fn frame_rate(self) -> Option<u8> {
        match self {
            Kind::H2Lcd { .. } => Some(30),
            Kind::Bar | Kind::FanLcd => Some(120),
            _ => None,
        }
    }

    fn sets_clock(self) -> bool {
        !matches!(self, Kind::Flex | Kind::FanLcd)
    }

    fn h264_block(self) -> bool {
        matches!(self, Kind::OledCurve | Kind::Bar)
    }

    /// The pump's PWM at its floor: the largest value SyncPumpFan may carry (a larger
    /// one is a slower pump).
    pub fn pump_pwm_floor(self) -> Option<u16> {
        match self {
            Kind::H2Lcd { square: true } => Some(1590),
            Kind::H2Lcd { square: false } => Some(1500),
            _ => None,
        }
    }
}

/// What a connection may carry: its model and the most a frame may take.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Allow {
    pub kind: Kind,
    pub max_payload: usize,
}

fn is_jpeg(data: &[u8]) -> bool {
    data.starts_with(&[0xFF, 0xD8])
}

fn is_png(data: &[u8]) -> bool {
    data.starts_with(b"\x89PNG\r\n\x1a\n")
}

fn zeros(data: &[u8]) -> bool {
    data.iter().all(|&b| b == 0)
}

fn be32(b: &[u8]) -> usize {
    u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize
}

/// SyncClock's eight bytes: year, month, day, hour, minute, second, mode 2.
fn clock_ok(p: &[u8]) -> bool {
    (1..=12).contains(&p[2])
        && (1..=31).contains(&p[3])
        && p[4] < 24
        && p[5] < 60
        && p[6] < 60
        && p[7] == 2
}

/// Whether `packet` may go out on a connection for `allow` (see the module docs): its
/// command byte, or the reason when not.
pub fn check(allow: &Allow, packet: &[u8]) -> Result<u8, String> {
    if allow.kind == Kind::FanLcd {
        return check_legacy(allow, packet);
    }
    let header = packet.get(..HEADER_LEN).ok_or("shorter than a header")?;
    let p = decrypt_header(header).ok_or("not a command header")?;
    if p.len() != PLAINTEXT_LEN || !zeros(&header[504..510]) || p[1] != 0 || p[2..4] != [0x1A, 0x6D]
    {
        return Err("not a command header".into());
    }
    let (cmd, params, payload) = (p[0], &p[8..], &packet[HEADER_LEN..]);
    let kind = allow.kind;
    let bare = |from: usize| zeros(&params[from..]) && payload.is_empty();
    let picture = |valid: fn(&[u8]) -> bool| {
        be32(params) == payload.len() && payload.len() <= allow.max_payload && valid(payload)
    };
    let ok = match cmd {
        CMD_GET_VER | CMD_QUERY_BLOCK => bare(0),
        CMD_STOP_PLAY => kind.stop_play() && bare(0),
        CMD_BRIGHTNESS => params[0] <= 100 && bare(1),
        CMD_FRAME_RATE => kind.frame_rate() == Some(params[0]) && bare(1),
        CMD_SET_CLOCK => kind.sets_clock() && clock_ok(&params[..8]) && bare(8),
        CMD_STOP_CLOCK => kind.sets_clock() && bare(0),
        CMD_GET_H264_BLOCK => kind.h264_block() && bare(0),
        CMD_WARN_SWITCH | CMD_HIDE_SHOW_FRAMES => kind == Kind::OledCurve && bare(0),
        CMD_CLEAR_PNG => match kind {
            Kind::OledCurve => bare(0),
            Kind::Flex => zeros(&params[4..]) && picture(is_png),
            _ => false,
        },
        CMD_PUSH_JPG => zeros(&params[4..]) && picture(is_jpeg),
        CMD_PUSH_PNG => zeros(&params[4..]) && picture(is_png),
        CMD_GET_H2_PARAMS => kind.pump_pwm_floor().is_some() && bare(0),
        CMD_SYNC_PUMP_FAN => kind.pump_pwm_floor().is_some_and(|floor| {
            let pwm = u16::from_be_bytes([params[4], params[5]]);
            let fans = [params[6], params[7], params[8]];
            params[..14] == sync_pump_fan_params(pwm, fans) && pwm <= floor && bare(14)
        }),
        _ => false,
    };
    if ok {
        Ok(cmd)
    } else {
        Err(format!(
            "command {cmd:#04x} isn't on the {kind:?} allow-list"
        ))
    }
}

/// The LCD fans' older headers: GetVer, frame rate 120, brightness, and a JPEG in
/// the fixed transfer, zeros after it.
fn check_legacy(allow: &Allow, packet: &[u8]) -> Result<u8, String> {
    let p = decrypt_legacy_header(packet).ok_or("not a command header")?;
    if p[1] != 0 || p[2..4] != [0x1A, 0x6D] {
        return Err("not a command header".into());
    }
    let (cmd, params) = (p[0], &p[8..]);
    let bare = |from: usize| zeros(&params[from..]) && packet.len() == HEADER_LEN;
    let ok = match cmd {
        CMD_GET_VER => bare(0),
        CMD_FRAME_RATE => Kind::FanLcd.frame_rate() == Some(params[0]) && bare(1),
        CMD_BRIGHTNESS => params[0] <= 100 && bare(1),
        CMD_PUSH_JPG => {
            let len = be32(params);
            packet.len() == FAN_LCD_TRANSFER
                && zeros(&params[4..])
                && len <= allow.max_payload
                && packet
                    .get(HEADER_LEN..HEADER_LEN + len)
                    .is_some_and(is_jpeg)
                && zeros(&packet[(HEADER_LEN + len).min(packet.len())..])
        }
        _ => false,
    };
    if ok {
        Ok(cmd)
    } else {
        Err(format!(
            "command {cmd:#04x} isn't on the LCD fans' allow-list"
        ))
    }
}

/// The buffer level in a frame or QueryBlock reply (byte 8). Replies to the cooling's
/// commands share the pipe and carry none.
pub(crate) fn buffer_level(reply: &[u8]) -> Option<u8> {
    match *reply.first()? {
        CMD_GET_H2_PARAMS | CMD_SYNC_PUMP_FAN | CMD_PUSH_RGB_DATA => None,
        _ => reply.get(8).copied(),
    }
}

/// lian-li-linux's `control_send_allowed`: whether a SyncPumpFan held `waited` while
/// the screen streams may go out at buffer `level`, `since_last` after the last one.
fn control_send_allowed(level: Option<u8>, waited: Duration, since_last: Option<Duration>) -> bool {
    if since_last.is_some_and(|gap| gap < CONTROL_MIN_GAP) {
        return false;
    }
    match level {
        Some(l) if l <= CONTROL_SAFE_LEVEL => true,
        Some(l) if l <= CONTROL_RELAXED_LEVEL => waited >= CONTROL_RELAX_AFTER,
        _ => false,
    }
}

/// A SyncPumpFan waiting for its moment: the packet, the four values it carries (as
/// the pump and fan control counts them) and since when one has been waiting.
struct Held {
    packet: Vec<u8>,
    values: [u8; 4],
    since: Instant,
}

/// The open handle, behind the connection's lock, with what the connection knows of
/// the panel's buffer and of the pump and fan command.
pub(crate) struct LinkIo {
    /// Model name, for logs.
    name: String,
    bulk: Box<dyn BulkIo>,
    allow: Allow,
    clock: Arc<dyn Clock>,
    /// The last write was a frame or QueryBlock: the next reply carries the level.
    awaiting_level: bool,
    /// The panel's buffer level, from the reply to the last frame or QueryBlock.
    level: Option<u8>,
    /// When the screen's last frame went out.
    last_frame: Option<Instant>,
    held: Option<Held>,
    /// When the last SyncPumpFan went out, and its values.
    sent: Option<(Instant, [u8; 4])>,
    /// A reply came to the last SyncPumpFan.
    answered: bool,
    /// Replies read so far, of any command.
    replies: u64,
    /// Frames and QueryBlocks in a row without any reply.
    unanswered: u32,
}

impl LinkIo {
    /// Sends `packet` whole, as one transfer, if the allow-list lets it: the only
    /// write to the device. A transfer cut short is an error; resuming it would
    /// desynchronise the firmware.
    pub fn write(&mut self, packet: &[u8], timeout: Duration) -> DeviceResult<()> {
        let cmd = check(&self.allow, packet)
            .map_err(|why| DeviceError::Protocol(format!("not sent: {why}")))?;
        let written = self.bulk.write(EP_OUT, packet, timeout);
        self.wrote(cmd, packet.len() > HEADER_LEN);
        let n = written?;
        if n != packet.len() {
            return Err(DeviceError::Io(format!(
                "write cut off after {n} of {} bytes",
                packet.len()
            )));
        }
        Ok(())
    }

    /// After a write, whole or not: a frame (any packet with a payload) fills the
    /// panel's buffer and the screen streams; after a frame or QueryBlock the level is
    /// unknown until the next reply.
    fn wrote(&mut self, cmd: u8, frame: bool) {
        if frame {
            self.last_frame = Some(self.clock.now());
        }
        self.awaiting_level = frame || cmd == CMD_QUERY_BLOCK;
        if self.awaiting_level {
            self.level = None;
        }
    }

    pub fn read(&mut self, buf: &mut [u8], timeout: Duration) -> DeviceResult<usize> {
        let read = self.bulk.read(EP_IN, buf, timeout);
        let awaited = std::mem::take(&mut self.awaiting_level);
        match &read {
            Ok(n) if *n > 0 => {
                self.replies += 1;
                self.unanswered = 0;
                if awaited {
                    self.level = buffer_level(&buf[..*n]);
                }
            }
            Ok(_) | Err(DeviceError::Timeout) if awaited => self.unanswered += 1,
            _ => {}
        }
        read
    }

    /// Replies read so far, to see whether anything answered in between.
    pub fn replies(&self) -> u64 {
        self.replies
    }

    /// Frames and QueryBlocks in a row without any reply.
    pub fn unanswered(&self) -> u32 {
        self.unanswered
    }

    /// One reply, or `None` when none came (or the read failed).
    pub fn reply(&mut self, timeout: Duration) -> Option<Vec<u8>> {
        let mut buf = [0u8; REPLY_LEN];
        match self.read(&mut buf, timeout) {
            Ok(n) if n > 0 => Some(buf[..n].to_vec()),
            _ => None,
        }
    }

    /// Drains replies that came late, so they don't reach the next command.
    pub fn read_flush(&mut self) {
        let mut buf = [0u8; REPLY_LEN];
        for _ in 0..64 {
            match self.bulk.read(EP_IN, &mut buf, FLUSH_READ) {
                Ok(n) if n > 0 => continue,
                _ => break,
            }
        }
    }

    /// Closes and reopens the handle; the panel's buffer level is unknown after.
    pub fn reopen(&mut self) -> DeviceResult<()> {
        self.awaiting_level = false;
        self.level = None;
        self.bulk.reopen()
    }

    pub fn clear_halt(&mut self, endpoint: u8) -> DeviceResult<()> {
        self.bulk.clear_halt(endpoint)
    }

    /// The panel's buffer level as the reply to the last frame or QueryBlock gave it;
    /// `None` while unknown.
    #[cfg(test)]
    pub fn level(&self) -> Option<u8> {
        self.level
    }

    /// Whether the screen streams: its last frame went out less than
    /// [`STREAM_WINDOW`] ago.
    pub fn streaming(&self) -> bool {
        self.last_frame
            .is_some_and(|at| self.clock.now().saturating_duration_since(at) < STREAM_WINDOW)
    }

    /// Holds a SyncPumpFan (`packet`, carrying `values`) for the next moment it may go
    /// out ([`Self::flush_cooling`]). It replaces one still waiting, whose place in
    /// time it keeps: newer values don't put off the relaxed level.
    pub fn hold_cooling(&mut self, packet: Vec<u8>, values: [u8; 4]) {
        let since = self
            .held
            .as_ref()
            .map_or_else(|| self.clock.now(), |h| h.since);
        self.held = Some(Held {
            packet,
            values,
            since,
        });
    }

    /// Whether a SyncPumpFan is held.
    pub fn cooling_held(&self) -> bool {
        self.held.is_some()
    }

    /// How long a SyncPumpFan has been held.
    pub fn cooling_waited(&self) -> Option<Duration> {
        let now = self.clock.now();
        self.held
            .as_ref()
            .map(|h| now.saturating_duration_since(h.since))
    }

    /// Sends the held SyncPumpFan if it may go out now: at once without a stream,
    /// otherwise as lian-li-linux's rule allows (see the module docs). Whether it went
    /// out.
    pub fn flush_cooling(&mut self) -> DeviceResult<bool> {
        let now = self.clock.now();
        let Some(waited) = self
            .held
            .as_ref()
            .map(|h| now.saturating_duration_since(h.since))
        else {
            return Ok(false);
        };
        let since_last = self.sent.map(|(at, _)| now.saturating_duration_since(at));
        if self.streaming() && !control_send_allowed(self.level, waited, since_last) {
            return Ok(false);
        }
        let Some(held) = self.held.take() else {
            return Ok(false);
        };
        tracing::debug!(
            "{}: the held pump and fan command goes out after {} ms, buffer level {:?}",
            self.name,
            waited.as_millis(),
            self.level
        );
        self.send_cooling(&held.packet, held.values)?;
        Ok(true)
    }

    /// Sends a SyncPumpFan carrying `values` now, reads its reply and drains the pipe.
    /// It supersedes one held. Whether a reply came (what it says isn't known, so
    /// any counts).
    pub fn send_cooling(&mut self, packet: &[u8], values: [u8; 4]) -> DeviceResult<bool> {
        self.held = None;
        self.answered = false;
        self.write(packet, CONTROL_WRITE)?;
        self.sent = Some((self.clock.now(), values));
        self.answered = self.reply(SYNC_REPLY_WAIT).is_some();
        self.read_flush();
        Ok(self.answered)
    }

    /// Whether a reply came to the last SyncPumpFan that went out.
    pub fn cooling_answered(&self) -> bool {
        self.answered
    }

    /// A held SyncPumpFan the rule has kept back [`CONTROL_RELAX_AFTER`] or longer,
    /// though [`CONTROL_MIN_GAP`] has passed since the last one: the screen gives it a
    /// window before its next frame.
    pub fn cooling_overdue(&self) -> bool {
        let now = self.clock.now();
        self.held
            .as_ref()
            .is_some_and(|h| now.saturating_duration_since(h.since) >= CONTROL_RELAX_AFTER)
            && self
                .sent
                .is_none_or(|(at, _)| now.saturating_duration_since(at) >= CONTROL_MIN_GAP)
    }

    /// When the last SyncPumpFan went out, and its values.
    pub fn cooling_sent(&self) -> Option<(Instant, [u8; 4])> {
        self.sent
    }

    /// Candela no longer sets the pump or fans: nothing held goes out. The last one
    /// that went out still counts, for the gap before the next.
    pub fn forget_cooling(&mut self) {
        self.held = None;
    }
}

fn lock<T: ?Sized>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// One device's connection. Clones of the `Arc` share it; the device closes when
/// the last one is dropped.
pub(crate) struct Link {
    io: Mutex<LinkIo>,
    /// The device went away: never handed out again.
    gone: AtomicBool,
    /// The panel was set up for commands (the screen's start-up or the control's
    /// wake-up, and it answered), since the handle was opened or the PC woke.
    armed: AtomicBool,
}

/// Open connections by device key. Weak: a connection closes when its last user
/// drops it, and its entry is pruned at the next lookup.
static OPEN: Mutex<Vec<(String, Weak<Link>)>> = Mutex::new(Vec::new());

/// The key a device is shared by: its ids and USB port.
pub(crate) fn device_key(vid: u16, pid: u16, location: &str) -> String {
    format!("{vid:04x}:{pid:04x}:{location}")
}

/// The connection to the device with `key`: the open one if the screen or the
/// control holds it, otherwise a new one from `open`. A connection the device went
/// away from is never handed out.
pub(crate) fn connect(
    key: &str,
    name: &str,
    allow: Allow,
    clock: Arc<dyn Clock>,
    open: impl FnOnce() -> DeviceResult<Box<dyn BulkIo>>,
) -> DeviceResult<Arc<Link>> {
    let mut open_links = lock(&OPEN);
    open_links.retain(|(_, w)| w.upgrade().is_some_and(|l| !l.is_gone()));
    if let Some(link) = open_links
        .iter()
        .find(|(k, _)| k == key)
        .and_then(|(_, w)| w.upgrade())
    {
        return Ok(link);
    }
    let link = Link::private(name, allow, open()?, clock);
    open_links.push((key.to_string(), Arc::downgrade(&link)));
    Ok(link)
}

/// The PC woke: every open panel may have lost its power, so it is set up for
/// commands again.
pub(crate) fn woke() {
    for link in lock(&OPEN).iter().filter_map(|(_, w)| w.upgrade()) {
        link.disarm();
    }
}

impl Link {
    /// A connection nobody else can join (tests, and before registering).
    pub(crate) fn private(
        name: &str,
        allow: Allow,
        bulk: Box<dyn BulkIo>,
        clock: Arc<dyn Clock>,
    ) -> Arc<Self> {
        Arc::new(Self {
            io: Mutex::new(LinkIo {
                name: name.to_string(),
                bulk,
                allow,
                clock,
                awaiting_level: false,
                level: None,
                last_frame: None,
                held: None,
                sent: None,
                answered: false,
                replies: 0,
                unanswered: 0,
            }),
            gone: AtomicBool::new(false),
            armed: AtomicBool::new(false),
        })
    }

    /// The handle, for one exchange. Hold it across the write, the reply and the
    /// drain, and no longer.
    pub(crate) fn lock(&self) -> MutexGuard<'_, LinkIo> {
        lock(&self.io)
    }

    pub(crate) fn is_gone(&self) -> bool {
        self.gone.load(Ordering::SeqCst)
    }

    pub(crate) fn mark_gone(&self) {
        self.gone.store(true, Ordering::SeqCst);
    }

    pub(crate) fn armed(&self) -> bool {
        self.armed.load(Ordering::SeqCst)
    }

    pub(crate) fn set_armed(&self) {
        self.armed.store(true, Ordering::SeqCst);
    }

    pub(crate) fn disarm(&self) {
        self.armed.store(false, Ordering::SeqCst);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::drivers::lianli_crypto::{PacketBuilder, crc16_ccitt};
    use crate::transport::mock::{Event, MockBus, Reply};
    use std::sync::atomic::AtomicU8;

    const ALL: [Kind; 7] = [
        Kind::H2Lcd { square: false },
        Kind::H2Lcd { square: true },
        Kind::OledCurve,
        Kind::Lancool207,
        Kind::Bar,
        Kind::Flex,
        Kind::FanLcd,
    ];

    fn allow(kind: Kind) -> Allow {
        Allow {
            kind,
            max_payload: 153_600,
        }
    }

    pub(crate) fn jpeg() -> Vec<u8> {
        let mut j = vec![0xFF, 0xD8, 0xFF, 0xE0];
        j.resize(100, 7);
        j
    }

    fn png() -> Vec<u8> {
        let mut p = b"\x89PNG\r\n\x1a\n".to_vec();
        p.resize(100, 7);
        p
    }

    pub(crate) fn framed(mut header: Vec<u8>, payload: &[u8]) -> Vec<u8> {
        header.extend_from_slice(payload);
        header
    }

    /// PushRgbData as lian-li-linux sends it (the length at parameter offset 4),
    /// with a payload of `len` bytes.
    fn ring_upload(b: &mut PacketBuilder, len: usize) -> Vec<u8> {
        let mut params = [0u8; 8];
        params[4..].copy_from_slice(&(len as u32).to_be_bytes());
        framed(b.header(CMD_PUSH_RGB_DATA, &params), &vec![0x11; len])
    }

    #[test]
    fn each_model_takes_only_its_own_commands() {
        let bus = MockBus::new();
        let mut b = PacketBuilder::new(bus.clock());
        let ok = |kind: Kind, packet: &[u8]| check(&allow(kind), packet).is_ok();
        for kind in ALL {
            let legacy = kind == Kind::FanLcd;
            let h2 = matches!(kind, Kind::H2Lcd { .. });
            // What every screen takes, in its header form.
            let get_ver = if legacy {
                b.legacy_get_ver()
            } else {
                b.get_ver()
            };
            assert_eq!(check(&allow(kind), &get_ver), Ok(CMD_GET_VER), "{kind:?}");
            let bright = if legacy {
                b.legacy_brightness(70)
            } else {
                b.brightness(70)
            };
            assert!(ok(kind, &bright), "{kind:?}");
            assert!(!ok(
                kind,
                &if legacy {
                    b.get_ver()
                } else {
                    b.legacy_get_ver()
                }
            ));
            // Frames: whole, of the declared length.
            if legacy {
                let mut frame = framed(b.legacy_push_jpg(100), &jpeg());
                frame.resize(FAN_LCD_TRANSFER, 0);
                assert!(ok(kind, &frame));
                let mut short = framed(b.legacy_push_jpg(100), &jpeg());
                short.resize(FAN_LCD_TRANSFER - 1, 0);
                assert!(!ok(kind, &short), "the fixed transfer length");
                let mut trailing = frame.clone();
                trailing[700] = 1;
                assert!(!ok(kind, &trailing), "zeros after the picture");
                let mut huge = framed(b.legacy_push_jpg(FAN_LCD_TRANSFER), &jpeg());
                huge.resize(FAN_LCD_TRANSFER, 0);
                assert!(!ok(kind, &huge), "longer than the transfer");
            } else {
                assert!(ok(kind, &framed(b.push_jpg(100), &jpeg())), "{kind:?}");
                assert!(ok(kind, &framed(b.push_png(100), &png())), "{kind:?}");
                assert!(
                    !ok(kind, &framed(b.push_jpg(99), &jpeg())),
                    "a wrong length"
                );
                assert!(!ok(kind, &framed(b.push_jpg(100), &png())), "not a JPEG");
                assert!(!ok(kind, &framed(b.push_png(100), &jpeg())), "not a PNG");
                assert!(!ok(kind, &b.push_jpg(0)), "no picture");
                let mut big = jpeg();
                big.resize(153_601, 0);
                assert!(
                    !ok(kind, &framed(b.push_jpg(big.len()), &big)),
                    "over the limit"
                );
                assert!(ok(kind, &b.query_block()));
            }
            // Per model.
            assert_eq!(ok(kind, &b.stop_play()), kind.stop_play(), "{kind:?}");
            assert_eq!(ok(kind, &b.stop_clock()), kind.sets_clock(), "{kind:?}");
            let civil = (2026, 12, 12, 9, 30, 0);
            assert_eq!(ok(kind, &b.sync_clock(civil, 2)), kind.sets_clock());
            assert!(!ok(kind, &b.sync_clock(civil, 1)), "mode 2 only");
            assert!(
                !ok(kind, &b.sync_clock((2026, 13, 12, 9, 30, 0), 2)),
                "a real date"
            );
            assert_eq!(ok(kind, &b.get_h264_block()), kind.h264_block(), "{kind:?}");
            assert_eq!(ok(kind, &b.warn_switch(false)), kind == Kind::OledCurve);
            assert!(!ok(kind, &b.warn_switch(true)), "never switched on");
            assert_eq!(
                ok(kind, &b.hide_show_frames_none()),
                kind == Kind::OledCurve
            );
            assert_eq!(ok(kind, &b.clear_png()), kind == Kind::OledCurve);
            let layer = framed(b.flex_layer(100, 0, 0), &png());
            assert_eq!(ok(kind, &layer), kind == Kind::Flex, "{kind:?}");
            assert!(
                !ok(kind, &framed(b.flex_layer(100, 4, 0), &png())),
                "at 0, 0 only"
            );
            for fps in [30, 60, 120] {
                let rate = if legacy {
                    b.legacy_frame_rate(fps)
                } else {
                    b.frame_rate(fps)
                };
                assert_eq!(
                    ok(kind, &rate),
                    kind.frame_rate() == Some(fps),
                    "{kind:?} {fps}"
                );
            }
            // The HydroShift II's pump and fans, on the HydroShift II only; its ring
            // light's upload nowhere.
            assert_eq!(ok(kind, &b.get_h2_params()), h2, "{kind:?}");
            assert_eq!(
                ok(kind, &b.sync_pump_fan(900, [128, 0, 255])),
                h2,
                "{kind:?}"
            );
            assert!(!ok(kind, &ring_upload(&mut b, 100)), "{kind:?}");
        }
    }

    #[test]
    fn the_ring_lights_upload_is_refused_like_any_unlisted_command() {
        let bus = MockBus::new();
        let mut b = PacketBuilder::new(bus.clock());
        for square in [false, true] {
            let link = Link::private(
                "test",
                allow(Kind::H2Lcd { square }),
                Box::new(bus.bulk()),
                bus.clock(),
            );
            for packet in [
                ring_upload(&mut b, 76),
                ring_upload(&mut b, 0),
                b.header(CMD_PUSH_RGB_DATA, &[]),
            ] {
                let r = link.lock().write(&packet, CONTROL_WRITE);
                match r {
                    Err(DeviceError::Protocol(why)) => {
                        assert!(why.contains("0xfc isn't on the"), "{why}")
                    }
                    other => panic!("{other:?}"),
                }
            }
        }
        assert!(bus.events().is_empty(), "nothing reached the device");
    }

    #[test]
    fn nothing_else_goes_out() {
        let bus = MockBus::new();
        let mut b = PacketBuilder::new(bus.clock());
        // The Square's floor is the higher PWM value: slower than either model's.
        let floor = Kind::H2Lcd { square: true }.pump_pwm_floor().unwrap();
        let mut forbidden = vec![
            // Reboot, rotation, the hardware revision, desktop mode, H.264 playback
            // and its player state, the wireless theme, in both header forms.
            b.header(0x0B, &[]),
            b.header(0x0D, &[1]),
            b.header(0x80, &[]),
            b.header(0x96, &[]),
            b.header(0x79, &[0, 0, 0, 16, 1, 0, 0, 0, 0, 0]),
            b.header(0x70, &[]),
            b.header(0xF9, &[1]),
            b.legacy_header(0x0B, &[]),
            b.legacy_header(0x0D, &[1]),
            b.legacy_header(0x80, &[]),
            // The start-up picture, written to the device's storage.
            framed(
                b.header(0x28, &[0, 0, 0, 8, 0, 0, 0, 100, b'b', b'o', b'o', b't']),
                &jpeg(),
            ),
            framed(b.legacy_header(0x28, &[0, 0, 0, 8, 0, 0, 0, 100]), &jpeg()),
            // The ring light's loop, which the AIO plays on its own.
            ring_upload(&mut b, 76),
            // Known commands with parameters Candela never sends.
            b.header(CMD_BRIGHTNESS, &[101]),
            b.header(CMD_GET_VER, &[1]),
            b.header(CMD_STOP_CLOCK, &[1]),
            b.header(CMD_QUERY_BLOCK, &[0, 0, 0, 1]),
            b.legacy_header(CMD_BRIGHTNESS, &[200]),
            b.legacy_header(CMD_GET_VER, &[1]),
            // A frame with something after the picture it declares.
            framed(b.push_jpg(100), &[jpeg(), vec![0]].concat()),
            // Not a header at all.
            vec![0u8; 512],
            vec![0x65; 100],
            Vec::new(),
            // The pump: no slower than its floor, and only with a valid CRC.
            b.sync_pump_fan(floor + 1, [50; 3]),
            b.sync_pump_fan(u16::MAX, [50; 3]),
        ];
        let mut params = sync_pump_fan_params(900, [50; 3]);
        params[13] ^= 1;
        forbidden.push(b.header(CMD_SYNC_PUMP_FAN, &params));
        let mut params = sync_pump_fan_params(900, [50; 3]);
        params[0] = 0xFE;
        let crc = crc16_ccitt(&params[..12]).to_be_bytes();
        params[12..].copy_from_slice(&crc);
        forbidden.push(b.header(CMD_SYNC_PUMP_FAN, &params));
        for kind in ALL {
            let link = Link::private("test", allow(kind), Box::new(bus.bulk()), bus.clock());
            for packet in &forbidden {
                let r = link.lock().write(packet, CONTROL_WRITE);
                assert!(
                    matches!(r, Err(DeviceError::Protocol(_))),
                    "{kind:?}: {r:?}"
                );
            }
        }
        // Each model's own floor: the Circle's is faster than the Square's.
        let circle = Kind::H2Lcd { square: false };
        let circle_floor = circle.pump_pwm_floor().unwrap();
        assert!(circle_floor < floor);
        let link = Link::private("test", allow(circle), Box::new(bus.bulk()), bus.clock());
        let r = link
            .lock()
            .write(&b.sync_pump_fan(circle_floor + 1, [50; 3]), CONTROL_WRITE);
        assert!(matches!(r, Err(DeviceError::Protocol(_))), "{r:?}");
        assert!(bus.events().is_empty(), "nothing reached the device");
        // What the allow-list checks is what goes out.
        let a = allow(Kind::H2Lcd { square: true });
        let link = Link::private("test", a, Box::new(bus.bulk()), bus.clock());
        let packet = b.get_ver();
        link.lock().write(&packet, CONTROL_WRITE).unwrap();
        assert_eq!(bus.bulk_writes(), vec![(EP_OUT, packet)]);
    }

    #[test]
    fn connections_are_shared_by_device_key_until_the_device_goes() {
        let bus = MockBus::new();
        let a = allow(Kind::H2Lcd { square: true });
        let key = device_key(0x1CBE, 0xA034, "usb test-share");
        let opens = std::sync::atomic::AtomicUsize::new(0);
        let open = || {
            opens.fetch_add(1, Ordering::SeqCst);
            Ok(Box::new(bus.bulk()) as Box<dyn BulkIo>)
        };
        let first = connect(&key, "test", a, bus.clock(), open).unwrap();
        let second = connect(&key, "test", a, bus.clock(), open).unwrap();
        assert!(Arc::ptr_eq(&first, &second));
        assert_eq!(opens.load(Ordering::SeqCst), 1);
        // After the PC slept the panel is set up again.
        first.set_armed();
        woke();
        assert!(!second.armed());
        first.mark_gone();
        let third = connect(&key, "test", a, bus.clock(), open).unwrap();
        assert!(!Arc::ptr_eq(&first, &third));
        assert_eq!(opens.load(Ordering::SeqCst), 2);
        drop((first, second, third));
        // Closed when the last user lets go.
        let _again = connect(&key, "test", a, bus.clock(), open).unwrap();
        assert_eq!(opens.load(Ordering::SeqCst), 3);
    }

    #[test]
    fn the_rule_is_lian_li_linuxs() {
        let fresh = Duration::from_millis(500);
        let overdue = CONTROL_RELAX_AFTER;
        // At 1 or below at once; at 2 or 3 only after 3 s; at 4 and unknown never.
        assert!(control_send_allowed(Some(0), fresh, None));
        assert!(control_send_allowed(Some(1), fresh, None));
        assert!(!control_send_allowed(Some(2), fresh, None));
        assert!(!control_send_allowed(Some(3), fresh, None));
        assert!(control_send_allowed(Some(3), overdue, None));
        assert!(!control_send_allowed(Some(4), overdue, None));
        assert!(!control_send_allowed(None, overdue, None));
        // L-Connect's spacing, whatever the level.
        let just_sent = Some(CONTROL_MIN_GAP - Duration::from_millis(1));
        assert!(!control_send_allowed(Some(0), fresh, just_sent));
        assert!(control_send_allowed(Some(0), fresh, Some(CONTROL_MIN_GAP)));
    }

    /// A panel that answers every command with its command byte, and frames and
    /// QueryBlock with the buffer level `level` holds at byte 8.
    pub(crate) fn panel_at(bus: &MockBus, level: Arc<AtomicU8>) {
        bus.respond(move |e| match e {
            Event::BulkWrite { data, .. } => {
                let cmd = decrypt_header(&data[..512]).map_or(0, |p| p[0]);
                let mut r = vec![0u8; 512];
                r[0] = cmd;
                match cmd {
                    CMD_GET_VER => r[8..20].copy_from_slice(b"lianlih2_1.7"),
                    CMD_PUSH_JPG | CMD_PUSH_PNG | CMD_QUERY_BLOCK => {
                        r[8] = level.load(Ordering::SeqCst)
                    }
                    _ => {}
                }
                vec![Reply::Bulk(r)]
            }
            _ => vec![],
        })
    }

    /// One exchange: the packet, its reply, the drain.
    fn exchange(link: &Link, packet: &[u8]) {
        let mut io = link.lock();
        io.write(packet, CONTROL_WRITE).unwrap();
        let _ = io.reply(CONTROL_WRITE);
        io.read_flush();
    }

    fn h2(bus: &MockBus) -> Arc<Link> {
        let a = allow(Kind::H2Lcd { square: true });
        Link::private("test", a, Box::new(bus.bulk()), bus.clock())
    }

    #[test]
    fn the_connection_keeps_the_panels_buffer_level() {
        let bus = MockBus::new();
        let level = Arc::new(AtomicU8::new(4));
        panel_at(&bus, level.clone());
        let link = h2(&bus);
        let mut b = PacketBuilder::new(bus.clock());
        assert_eq!(link.lock().level(), None);
        assert!(!link.lock().streaming());
        // A frame's reply brings the level, and the screen streams.
        exchange(&link, &framed(b.push_jpg(100), &jpeg()));
        assert_eq!(link.lock().level(), Some(4));
        assert!(link.lock().streaming());
        // QueryBlock's too; other commands' replies leave it alone.
        level.store(1, Ordering::SeqCst);
        exchange(&link, &b.query_block());
        assert_eq!(link.lock().level(), Some(1));
        level.store(3, Ordering::SeqCst);
        exchange(&link, &b.get_ver());
        exchange(&link, &b.get_h2_params());
        exchange(&link, &b.sync_pump_fan(900, [50; 3]));
        assert_eq!(link.lock().level(), Some(1));
        // A frame whose reply doesn't come, or comes from a cooling command, leaves it
        // unknown.
        bus.respond(|_| vec![]);
        exchange(&link, &framed(b.push_png(100), &png()));
        assert_eq!(link.lock().level(), None);
        bus.respond(|_| {
            let mut r = vec![0u8; 512];
            r[0] = CMD_SYNC_PUMP_FAN;
            r[8] = 1;
            vec![Reply::Bulk(r)]
        });
        exchange(&link, &framed(b.push_jpg(100), &jpeg()));
        assert_eq!(link.lock().level(), None);
        // The stream ends 2 s after the last frame; a reopened handle forgets the level.
        panel_at(&bus, level.clone());
        exchange(&link, &b.query_block());
        assert_eq!(link.lock().level(), Some(3));
        bus.clock().sleep(STREAM_WINDOW);
        assert!(!link.lock().streaming());
        link.lock().reopen().unwrap();
        assert_eq!(link.lock().level(), None);
    }

    fn syncs(bus: &MockBus) -> usize {
        bus.bulk_writes()
            .iter()
            .filter(|(_, d)| decrypt_header(&d[..512]).unwrap()[0] == CMD_SYNC_PUMP_FAN)
            .count()
    }

    #[test]
    fn a_held_command_keeps_its_place_and_goes_out_as_the_rule_allows() {
        let bus = MockBus::new();
        let level = Arc::new(AtomicU8::new(4));
        panel_at(&bus, level.clone());
        let link = h2(&bus);
        let mut b = PacketBuilder::new(bus.clock());
        let frame = |b: &mut PacketBuilder| exchange(&link, &framed(b.push_jpg(100), &jpeg()));
        // Nothing held: nothing to send.
        assert!(!link.lock().flush_cooling().unwrap());
        frame(&mut b);
        link.lock().hold_cooling(b.sync_pump_fan(900, [50; 3]), [1; 4]);
        assert!(!link.lock().flush_cooling().unwrap(), "level 4");
        // Newer values replace the held ones but not their place in time: 3 s after
        // the first, they go out at level 3.
        bus.clock().sleep(Duration::from_secs(2));
        level.store(3, Ordering::SeqCst);
        frame(&mut b);
        link.lock().hold_cooling(b.sync_pump_fan(800, [60; 3]), [2; 4]);
        assert!(!link.lock().flush_cooling().unwrap(), "level 3, 2 s");
        assert!(!link.lock().cooling_overdue());
        bus.clock().sleep(Duration::from_secs(1));
        frame(&mut b);
        bus.clear_events();
        assert!(link.lock().flush_cooling().unwrap(), "level 3, 3 s");
        assert_eq!(syncs(&bus), 1);
        let sent = decrypt_header(&bus.bulk_writes()[0].1).unwrap();
        assert_eq!(&sent[12..15], &[0x03, 0x20, 60], "the newer values");
        assert_eq!(link.lock().cooling_sent().map(|(_, v)| v), Some([2; 4]));
        // The next one waits 3.6 s after it, even at level 0, and nothing is overdue
        // before.
        level.store(0, Ordering::SeqCst);
        frame(&mut b);
        link.lock().hold_cooling(b.sync_pump_fan(800, [60; 3]), [3; 4]);
        bus.clock().sleep(CONTROL_MIN_GAP - Duration::from_millis(100));
        frame(&mut b);
        assert!(!link.lock().cooling_overdue());
        assert!(!link.lock().flush_cooling().unwrap());
        bus.clock().sleep(Duration::from_millis(100));
        assert!(link.lock().flush_cooling().unwrap());
        // Unknown levels hold it until it is overdue.
        bus.clock().sleep(CONTROL_MIN_GAP);
        frame(&mut b);
        link.lock().hold_cooling(b.sync_pump_fan(800, [60; 3]), [4; 4]);
        bus.respond(|_| vec![]);
        frame(&mut b);
        assert!(!link.lock().flush_cooling().unwrap());
        bus.clock().sleep(CONTROL_RELAX_AFTER);
        frame(&mut b);
        assert!(link.lock().cooling_overdue());
        assert!(!link.lock().flush_cooling().unwrap());
        // Without a stream it goes out at once; forgotten, nothing goes out.
        bus.clock().sleep(STREAM_WINDOW);
        assert!(link.lock().flush_cooling().unwrap());
        link.lock().hold_cooling(b.sync_pump_fan(800, [60; 3]), [5; 4]);
        link.lock().forget_cooling();
        assert!(!link.lock().flush_cooling().unwrap());
        assert_eq!(
            link.lock().cooling_sent().map(|(_, v)| v),
            Some([4; 4]),
            "the gap still counts from the last one"
        );
    }
}
