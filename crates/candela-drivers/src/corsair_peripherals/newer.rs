//! The newer protocol (sections 3.2, 3.4, 3.5, 4.4–4.6, 6.2, 7.7–7.9, 8.2, 9.2,
//! 10.3): one reply per message, colours written to a lighting resource through a
//! handle. On a device's own connection (prefix 08), behind a first-generation
//! receiver (prefix 08 + slot), and inside report 02 on the headsets and their
//! receivers.
//!
//! A receiver is one Candela device whose zones are the devices connected behind
//! it when it was opened (as in the Logitech driver). Every 10 s the receiver is
//! asked which slots are connected; a device that leaves gets nothing more, and
//! one that comes back is started again 5 s later and gets its colours in full
//! (7.8).
//!
//! # Keyboards of section 2.12 (4.9, 7.12)
//!
//! The VANGUARD, MAKR, GALLEON and CLIPPER keyboards are read with the message head
//! they are said to have before anything else, and left alone when they don't answer
//! to it. With the long head every message carries a session number: 00, or the one
//! the keyboard gave when Candela started a session, which it does for the boards
//! that want one and when a board says the session is over. The session is ended
//! when Candela stops. These boards are lit on resource 22 through handle 1, at 20
//! frames a second. One that gives no answer for 10 s while Candela lights it is
//! reported disconnected, so the service opens it again.
//!
//! # Headsets (report 02)
//!
//! The headsets and their receivers follow `corsair-headsets.md` where it
//! corrects or extends the description above (its section numbers are marked
//! "headsets"):
//!
//! - Their replies are input report 01, `01 ss cc st w0…` (headsets 3.2), not the
//!   request's layout in report 02. Before each request what is waiting is read
//!   and dropped, and up to 8 other reports are skipped after it (headsets 7.3
//!   step 5); notifications (report 03) met on the way are taken (headsets 4.3).
//! - Nothing switches their mode to read (headsets 7.3 step 4): software mode
//!   switches the mute button off and pops on the HS80 MAX. Candela takes it only
//!   while the user chose its colours for a lit headset (the `mode` option, off
//!   by default; question 6 there), and for the moment a change of the XT's
//!   settings takes (headsets 7.5).
//! - A receiver is pinged every 10 s, itself (08) and its headset (09), which
//!   tells whether the headset is there (headsets 7.7): it is off after 3 missed
//!   pings in a row, 2 s apart; a headset that comes back is read again 3 s later. A receiver that answered and then misses 3 pings in
//!   a row is reported disconnected, so the service opens it again once (headsets
//!   7.9: the HS80 MAX receiver can stop answering); the driver never loops.
//! - On a cable the prefix is 08 for the XT and 09 for the SE; for the others 09
//!   is tried first, then 08 (headsets 7.4).
//! - The HS80 v2 MAX leaves its microphone light to the program while Candela
//!   lights it (7.9): it is no LED of Candela's, and shows red while the microphone
//!   is muted. The mute is read every second then, and never otherwise that often.
//! - The headsets on resource 22 get a frame's length as 4.6 counts it; one that
//!   refuses it gets the length without the two header bytes (7.9).
//! - The XT's sidetone and auto-off are `on_device` options, written only when the
//!   user changes them, once nothing changed for 0.5 s (the project lead's rule),
//!   inside software mode and back (headsets 7.5). The write goes out from the
//!   keepalive, the only call that comes by itself, or at stop if the user stops
//!   Candela sooner. A refusal or a value read back otherwise is that call's error
//!   (the device's last error). A change made while the headset is away is
//!   refused with that reason, kept, and written once it is back.
//! - Microphone mute (A6 or 8E) is a status sensor, read with the battery and
//!   taken from notifications (headsets 10.2).

use super::extra::{self, Listener};
use super::gate::{self, Gate};
use super::headset::{self, Change, Notice, Settings};
use super::keys::{self, Region};
use super::models::{self, Audio, Head, Kind, Lights, Link, Model};
use super::{
    BOARD_FPS, Clock, FPS, Lamps, Meta, NOTE_EXTRA_KEYS, NOTE_FN_KEYS, NOTE_NOTHING_SAVED,
    NOTE_SLEEP, Port, Timing, V2_FPS, VID, device_kind, older, pause, zone_name,
};
use crate::hid_util::HidIo;
use candela_core::device::{Battery, Resend};
use candela_core::heard::HearsKeys;
use candela_core::sleep::{self, SleepLighting, SleepShow};
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceOption, DeviceResult, Rgb,
    SensorReading, ZoneInfo,
};
use serde_json::Value;
use std::ffi::CStr;
use std::ops::Range;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How messages travel: the report id in front (00: none, 3.2; 02: report 02,
/// 3.4) and the length after it (S, or report 02's length).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Framing {
    pub report_id: u8,
    pub len: usize,
}

// Commands (4.4).
const SET: u8 = 0x01;
const GET: u8 = 0x02;
const CLOSE: u8 = 0x05;
const WRITE: u8 = 0x06;
const MORE: u8 = 0x07;
const OPEN: u8 = 0x0D;
const PING: u8 = 0x12;
/// Starting and ending a session (4.9).
const SESSION: u8 = 0x1B;

// Properties (4.5).
const MODE: u8 = 0x03;
const LEVEL: u8 = 0x0F;
const STATE: u8 = 0x10;
const VENDOR: u8 = 0x11;
const PRODUCT: u8 = 0x12;
const FIRMWARE: u8 = 0x13;
const SLOTS: u8 = 0x36;
const LAYOUT: u8 = 0x41;

/// Mode values (4.5): the device's own lighting, the host's.
const HARDWARE: u8 = 0x01;
const SOFTWARE: u8 = 0x02;

/// The handle lighting is opened on (CK's choice, 4.4), and on the keyboards of
/// 2.12 (7.12 step 4).
const HANDLE: u8 = 0x00;
const BOARD_HANDLE: u8 = 0x01;

/// Statuses (section 5).
const OK: u8 = 0x00;
const ALREADY_OPEN: u8 = 0x03;

/// The long head's transport results (4.9): fine, busy, and a message that is
/// malformed or of a session that is over.
const DELIVERED: u8 = 0x00;
const BUSY: u8 = 0x01;
const SESSION_OVER: u8 = 0x0F;

/// Battery state 1: charging (4.5).
const CHARGING: u32 = 1;

/// The prefix of a device on its own connection, and of a receiver itself (3.5).
const OWN: u8 = 0x08;

/// Keepalive on a device's own connection: when nothing went out for 20 s (7.7).
const PING_CABLE: Duration = Duration::from_secs(20);
/// Behind a receiver: the receiver and every device, every 10 s (7.8 step 4).
const PING_RECEIVER: Duration = Duration::from_secs(10);
/// A receiver's connected slots are read this often (7.8 step 6).
const POLL_EVERY: Duration = Duration::from_secs(10);
const BATTERY_EVERY: Duration = Duration::from_secs(60);
/// Lighting a device didn't answer to is tried again after this long, twice as long
/// each time, up to [`RETRY_MAX`].
const RETRY: Duration = Duration::from_secs(5);
const RETRY_MAX: Duration = Duration::from_secs(60);
/// The wait before a device that connected is started (7.8 step 6, 8.2).
const APPEAR_SLIPSTREAM: Duration = Duration::from_secs(5);
const APPEAR_HEADSET: Duration = Duration::from_secs(3);
/// How often a receiver's timers run while no frame comes.
const TICK: Duration = Duration::from_secs(1);
/// Tries at a slot's product id (section 5).
const ID_TRIES: usize = 8;
/// Input reports skipped while waiting for one reply (3.2).
const MAX_SKIPPED: usize = 64;
/// A headset's: other reports skipped after a request before giving up
/// (headsets 7.3 step 5, section 8).
const HEADSET_SKIPPED: usize = 8;
/// Waiting reports read and dropped before a headset request, at most.
const DRAIN_MAX: usize = 64;
/// How often the mute is read while Candela shows it on the microphone light (7.9;
/// on Windows no notification tells it), and after a read without an answer.
const MUTE_EVERY: Duration = Duration::from_secs(1);
const MUTE_AGAIN: Duration = Duration::from_secs(10);
/// The microphone light of a muted headset (7.9).
const MUTED: Rgb = Rgb::new(0xFF, 0x00, 0x00);
/// Asks at a headset's battery when the value looks stale (headsets 7.3 step 6):
/// three in all.
const LEVEL_TRIES: usize = 3;
/// Pings in a row without an answer before a receiver is opened again (headsets
/// 7.9), and before its headset counts as off.
const MISSES: u32 = 3;
/// The next ping after one the headset missed.
const PING_AGAIN: Duration = Duration::from_secs(2);
/// A keyboard of 2.12 that gives no answer for this long while Candela lights it is
/// opened again.
const SILENT_MAX: Duration = Duration::from_secs(10);
/// A change of the XT's settings goes out once the user left them alone this
/// long (the project lead's rule for on-device settings).
const SETTLE: Duration = Duration::from_millis(500);
/// The keepalive a headset with settings asks for: the service calls it every
/// 200 ms (half of it), so a change goes out 0.5 to 0.7 s after the user's last.
const SETTINGS_TICK: Duration = Duration::from_millis(400);

const NOTE_BATTERY_ONLY: &str = "Candela reads its battery only; its lighting stays its own.";
const NOTE_HEADSET_UNLIT: &str = "Candela doesn't drive its lighting, which stays its own.";

/// A reply (4.4): its status and the bytes from offset 3.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Reply {
    status: u8,
    data: Vec<u8>,
}

impl Reply {
    /// A property's value, little-endian from byte 3.
    fn value(&self) -> u32 {
        let mut v = [0u8; 4];
        let n = self.data.len().min(4);
        v[..n].copy_from_slice(&self.data[..n]);
        u32::from_le_bytes(v)
    }
}

/// Firmware as property 13 gives it: major, minor, patch (4.5).
pub(super) fn version(value: u32) -> String {
    let b = value.to_le_bytes();
    format!("{}.{}.{}", b[0], b[1], u16::from_le_bytes([b[2], b[3]]))
}

/// The battery from properties 0F (0–1000) and 10 (10.3).
pub(super) fn battery_of(level: u32, state: Option<u32>) -> Battery {
    Battery {
        percent: ((level.min(1000) + 5) / 10) as u8,
        charging: state == Some(CHARGING),
    }
}

/// A full frame's data for `resource` (4.6): planar (01), one plane (10, each
/// colour's brightest channel), or 12 00 and triplets (22). `colors[k]` goes to
/// slot `index[k]`; slots without a colour are off.
pub(super) fn frame_data(resource: u8, slots: u16, index: &[u16], colors: &[Rgb]) -> Vec<u8> {
    let mut rgb = vec![Rgb::BLACK; usize::from(slots)];
    for (&i, &c) in index.iter().zip(colors) {
        if let Some(s) = rgb.get_mut(usize::from(i)) {
            *s = c;
        }
    }
    match resource {
        0x01 => {
            let mut out: Vec<u8> = rgb.iter().map(|c| c.r).collect();
            out.extend(rgb.iter().map(|c| c.g));
            out.extend(rgb.iter().map(|c| c.b));
            out
        }
        0x10 => rgb.iter().map(|&c| older::level(c)).collect(),
        _ => {
            let mut out = vec![0x12, 0x00];
            for c in &rgb {
                out.extend([c.r, c.g, c.b]);
            }
            out
        }
    }
}

/// A lit device's LEDs.
#[derive(Clone, Debug)]
struct TargetLamps {
    /// Where its colours are in Candela's frame.
    leds: Range<usize>,
    /// Its frame index of each of them; past them, slots that show the last one's
    /// colour ([`Lights::Padded`]).
    index: Vec<u16>,
    /// Its LED slot count: every frame covers all of them (4.6).
    slots: u16,
    /// The resource section 2 names for it.
    named: Option<u8>,
    /// Its last index is the microphone's mute light, which has no LED in Candela's
    /// frame: it shows the mute state (7.9).
    mute_light: bool,
    /// A frame's length leaves out the two header bytes of resource 22: what a
    /// headset gets once it refused the length with them (7.9).
    uncounted: bool,
    /// Its zone, until the device's zones are put together.
    zone: Option<ZoneInfo>,
}

/// One device this connection reaches: the device itself on its own connection,
/// or one behind a receiver.
#[derive(Clone, Debug)]
struct Target {
    prefix: u8,
    model: &'static Model,
    lamps: Option<TargetLamps>,
    connected: bool,
    /// Its mode was set to software by Candela.
    mode_taken: bool,
    /// The lighting resource open on handle 0.
    resource: Option<u8>,
    /// Lighting refused with a status section 5 says to stop on, until the next
    /// start.
    failed: bool,
    /// The times in a row its lighting got no answer, and when it is tried again.
    silent: u32,
    retry_at: Option<Instant>,
    /// When a device that came back is started (7.8 step 6).
    start_at: Option<Instant>,
    shown: Option<Vec<Rgb>>,
    battery: Option<Battery>,
    battery_due: Instant,
}

impl Target {
    fn new(
        prefix: u8,
        model: &'static Model,
        lights: Lights,
        region: Region,
        connected: bool,
        now: Instant,
    ) -> Self {
        let named = match model.link {
            Link::Newer { resource } | Link::Report02 { resource, .. } => resource,
            Link::Board { .. } => Some(0x22),
            _ => None,
        };
        let slots = match lights {
            Lights::NewerKeys { slots, .. } => slots.unwrap_or(keys::NEWER_BASE_SLOTS),
            Lights::Leds(names) => names.len() as u16,
            Lights::Padded { slots, .. } | Lights::MappedKeys { slots, .. } => slots,
            Lights::WithMuteLight(names) => names.len() as u16 + 1,
            _ => 0,
        };
        let lamps = Lamps::of(lights, region, zone_name(model.kind)).map(|l| TargetLamps {
            leds: 0..l.zone.led_count,
            index: match lights {
                Lights::Padded { slots, .. } => (0..slots).collect(),
                Lights::WithMuteLight(_) => (0..slots).collect(),
                _ => l.index,
            },
            slots,
            named,
            mute_light: matches!(lights, Lights::WithMuteLight(_)),
            uncounted: false,
            zone: Some(l.zone),
        });
        Self {
            prefix,
            model,
            lamps,
            connected,
            mode_taken: false,
            resource: None,
            failed: false,
            silent: 0,
            retry_at: None,
            start_at: None,
            shown: None,
            battery: None,
            battery_due: now + BATTERY_EVERY,
        }
    }

    /// It has lighting Candela drives now.
    fn painted(&self) -> bool {
        self.connected && self.resource.is_some() && !self.failed && self.lamps.is_some()
    }

    /// Forgets that its lighting failed: it is tried afresh.
    fn afresh(&mut self) {
        self.failed = false;
        self.silent = 0;
        self.retry_at = None;
    }
}

/// A receiver's own state.
#[derive(Clone, Debug)]
struct Receiver {
    /// A headset receiver (report 02): one member, slot 1.
    headset: bool,
    /// Its mode was set to software by Candela (7.8 step 1).
    taken: bool,
    next_ping: Instant,
    next_poll: Instant,
    /// Slots where a device was that Candela didn't open: at the opening, or turned up
    /// since (once per slot and opening, so a device Candela doesn't know makes no loop).
    unknown: Vec<u8>,
    /// Of those, the slots a device connected in after the opening: it gets its
    /// lighting when the receiver is opened again, which follows at once.
    late: Vec<u8>,
}

/// What Candela keeps of a headset (report 02) besides its lighting and battery
/// (headsets 1.2). Its one target is the headset.
#[derive(Clone, Debug)]
struct HeadsetState {
    audio: Audio,
    /// The user chose Candela's colours for it (question 6 of the headsets'
    /// description); otherwise it keeps its own lighting, in hardware mode.
    candela: bool,
    /// Its microphone is muted, as last read or notified; `None` unknown or away.
    muted: Option<bool>,
    /// When the mute is read again for its microphone light.
    mute_due: Instant,
    /// The XT's settings as last read.
    settings: Settings,
    /// Changes the user made that aren't written yet, and when the last came.
    pending: Vec<Change>,
    changed_at: Instant,
    /// The pending changes wait for the headset to come back.
    held: bool,
    /// The receiver answered a ping since it was opened, and the pings it
    /// missed in a row since (headsets 7.9).
    answered: bool,
    missed: u32,
    /// The pings its headset missed in a row while the receiver answered.
    headset_missed: u32,
    /// A presence notification (36) met while reading, for the timers.
    presence: Option<bool>,
    /// The receiver's own firmware.
    receiver_firmware: Option<String>,
}

impl HeadsetState {
    fn new(audio: Audio, now: Instant) -> Self {
        Self {
            audio,
            candela: false,
            muted: None,
            mute_due: now,
            settings: Settings::default(),
            pending: Vec::new(),
            changed_at: now,
            held: false,
            answered: false,
            missed: 0,
            headset_missed: 0,
            presence: None,
            receiver_firmware: None,
        }
    }

    /// The settings as the options show them: as read, with the user's pending
    /// changes made.
    fn shown(&self) -> Settings {
        let mut s = self.settings;
        for change in &self.pending {
            change.apply(&mut s);
        }
        s
    }

    /// Keeps `change`, in place of an earlier one to the same setting.
    fn keep(&mut self, change: Change, now: Instant) {
        self.pending.retain(|c| !c.same_setting(change));
        self.pending.push(change);
        self.changed_at = now;
    }
}

/// What Candela keeps of a keyboard of 2.12 besides its lighting.
#[derive(Clone, Copy, Debug)]
struct Board {
    head: Head,
    /// Its messages have the long head (4.9).
    long: bool,
    /// The session it gave, 00 without one.
    session: u8,
    /// Since when it answered nothing.
    silent_since: Option<Instant>,
}

/// Four bytes for the start of a session, any at all (4.9).
fn any_bytes() -> [u8; 4] {
    use std::hash::{BuildHasher, Hasher};
    if cfg!(test) {
        // G36's.
        return [0x11, 0x22, 0x33, 0x44];
    }
    let seed = std::hash::RandomState::new().build_hasher().finish();
    (seed as u32).to_le_bytes()
}

/// How opening the lighting resource ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Opened {
    /// This resource is open.
    On(u8),
    Refused,
    /// No reply: it may only be busy or out of reach for a moment.
    Silent,
}

/// How a write of the XT's settings ended (headsets 7.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Written {
    Done,
    /// A status other than 00 (after the one retry a status 09 gets).
    Refused(u8),
    /// No reply: the headset went off (step 8).
    Silent,
}

/// A device on the newer protocol, or a receiver with the devices behind it.
pub(super) struct NewerDevice<I: HidIo> {
    port: Port<I>,
    framing: Framing,
    timing: Timing,
    clock: Clock,
    info: DeviceInfo,
    zones: Vec<ZoneInfo>,
    receiver: Option<Receiver>,
    targets: Vec<Target>,
    started: bool,
    /// The last frame Candela gave, for a device that comes back.
    last: Option<Vec<Rgb>>,
    /// When the last message went out, by the clock (7.7 step 5).
    last_tx: Instant,
    notes: Vec<String>,
    /// A headset or its receiver (report 02).
    headset: Option<HeadsetState>,
    /// A keyboard of 2.12.
    board: Option<Board>,
    /// The extra keys of its keyboards, which they report while Candela lights them.
    extra: Option<Arc<Listener>>,
    /// Why it ended itself, so the service opens it again.
    lost: Option<&'static str>,
}

impl<I: HidIo> NewerDevice<I> {
    /// Reads what the device or receiver says about itself (7.1 step 4, 7.8 step
    /// 2) and builds it.
    pub(super) fn connect(
        io: I,
        framing: Framing,
        model: &'static Model,
        lights: Lights,
        meta: Meta,
        timing: Timing,
        clock: Clock,
    ) -> Result<(Self, Vec<String>), String> {
        let receiver = model.is_receiver();
        // A headset or its receiver: report 02 (3.4), and corsair-headsets.md.
        let audio = match model.link {
            Link::Report02 { audio, .. } if framing.report_id == 0x02 => Some(audio),
            _ => None,
        };
        let headset = audio.is_some();
        let board = match model.link {
            Link::Board { head, .. } => Some(Board {
                head,
                long: head != Head::Short,
                session: 0,
                silent_since: None,
            }),
            _ => None,
        };
        // No device is lit yet: until the targets are known, the gate lets out
        // no lighting message at all.
        let permits = match audio {
            Some(a) => gate::Newer::headset(
                framing.len,
                gate::Headset {
                    receiver,
                    cable: if receiver { None } else { a.cable },
                    mute: a.mute,
                    settings: a.settings,
                },
            ),
            None if board.is_some() => {
                gate::Newer::board(framing.len, board.is_some_and(|b| b.long))
            }
            None => {
                let last_prefix = if receiver { OWN + 7 } else { OWN };
                gate::Newer::new(framing.report_id, framing.len, last_prefix, [None; 8])
            }
        };
        let now = clock.now();
        let mut device = Self {
            port: Port::new(io, Gate::Newer(permits)),
            framing,
            timing,
            clock,
            info: meta.info(model.device_name(), device_kind(model.kind), None),
            zones: Vec::new(),
            receiver: receiver.then(|| Receiver {
                headset,
                taken: false,
                next_ping: now + PING_RECEIVER,
                next_poll: now + POLL_EVERY,
                unknown: Vec::new(),
                late: Vec::new(),
            }),
            targets: Vec::new(),
            started: false,
            last: None,
            last_tx: now,
            notes: Vec::new(),
            headset: audio.map(|a| HeadsetState::new(a, now)),
            board,
            extra: None,
            lost: None,
        };
        let found = match (headset, receiver) {
            (true, true) => device.find_headset(model, lights),
            (true, false) => device.identify_headset(model, lights),
            (false, true) => device.find_members(),
            (false, false) if board.is_some() => device.identify_board(model, lights),
            (false, false) => device.identify(model, lights),
        };
        found.map_err(|e| e.to_string())?;
        if receiver && !headset && device.targets.is_empty() {
            return Err("no device Candela knows is connected to it; it is looked at again at the next scan".into());
        }
        device.assemble(model);
        let notes = device.notes.clone();
        Ok((device, notes))
    }

    /// Its keyboards: the device itself, or those behind the receiver, as far as
    /// Candela lights them. Only these report their keys (corsair-keyboard-keys.md 3.2).
    fn keyboards(&self) -> impl Iterator<Item = &Target> {
        self.targets
            .iter()
            .filter(|t| t.model.kind == Kind::Keyboard && t.lamps.is_some())
    }

    /// The collection at `path` is where its keyboards report their keys, with the
    /// head their messages have (corsair-keyboard-keys.md 2.1, 4.5).
    pub(super) fn hear_keys(&mut self, path: Option<&CStr>) {
        let layout = match self.board {
            Some(b) if b.long => extra::Layout::Long,
            _ => extra::Layout::Short,
        };
        let keyboards = self.keyboards().map(|t| (t.prefix - OWN, t.model.pid));
        self.extra = extra::listener(path, layout, keyboards);
    }

    /// What it would listen to, for tests.
    #[cfg(test)]
    pub(super) fn extra(&self) -> Option<&Listener> {
        self.extra.as_deref()
    }

    /// The allow-list as it stands, for the tests of section 11.
    #[cfg(test)]
    pub(super) fn gate(&self) -> Gate {
        self.port.gate.clone()
    }

    /// The reply wait for anything but frame packets (8.2).
    fn wait(&self) -> Duration {
        if self.receiver.as_ref().is_some_and(|r| r.headset) {
            self.timing.headset_reply
        } else if let Some(b) = self.board.filter(|b| b.silent_since.is_none()) {
            // 7.12. One that has gone silent isn't waited for as long.
            if b.head == Head::Short {
                self.timing.makr_reply
            } else {
                self.timing.board_reply
            }
        } else {
            self.timing.reply
        }
    }

    /// Sends `body` (prefix, command, arguments), padded and with the report id
    /// in front, and waits up to `wait` for its reply: the first input report
    /// whose first two bytes repeat the request's. Key events and notifications
    /// (byte 1 = 01 with byte 2 = 36 or 10) are skipped (3.2, 7.8). What waits
    /// before the request is dropped: a late reply to an earlier request would pass
    /// for this one's. `None`: no reply came.
    fn exchange(&mut self, body: &[u8], wait: Duration) -> DeviceResult<Option<Reply>> {
        if self.headset.is_some() {
            return self.headset_exchange(body, wait);
        }
        let Some(board) = self.board else {
            return self.short_exchange(body, wait);
        };
        let reply = if board.long {
            self.long_exchange(body, wait)?
        } else {
            self.short_exchange(body, wait)?
        };
        self.heard(reply.is_some())?;
        Ok(reply)
    }

    /// Whether a keyboard of 2.12 answered: one that gives no answer for
    /// [`SILENT_MAX`] while Candela lights it is opened again by the service.
    fn heard(&mut self, answered: bool) -> DeviceResult<()> {
        let now = self.clock.now();
        let started = self.started;
        let Some(board) = self.board.as_mut() else {
            return Ok(());
        };
        if answered {
            board.silent_since = None;
            return Ok(());
        }
        let since = *board.silent_since.get_or_insert(now);
        if started && now.saturating_duration_since(since) >= SILENT_MAX {
            tracing::warn!(
                "{}: it stopped answering; Candela opens it again",
                self.info.name
            );
            return Err(DeviceError::Disconnected);
        }
        Ok(())
    }

    /// The pause before a message (7.12): frames are paced by their replies.
    fn gap(&self, body: &[u8]) -> Duration {
        if self.board.is_none() || matches!(body[1], WRITE | MORE) {
            Duration::ZERO
        } else {
            self.timing.board_gap
        }
    }

    /// [`Self::exchange`] with the long head (4.9). A session that is over is
    /// started again once and the message repeated, except for a frame's packets: a
    /// frame that broke off is refused here, and [`Self::paint`] takes the lighting
    /// again.
    fn long_exchange(&mut self, body: &[u8], wait: Duration) -> DeviceResult<Option<Reply>> {
        let mut answer = self.long_message(body, wait)?;
        let over = answer.as_ref().is_some_and(|a| a.0 == SESSION_OVER);
        if over && !matches!(body[1], WRITE | MORE) {
            self.begin_session()?;
            answer = self.long_message(body, wait)?;
        }
        Ok(match answer {
            Some((DELIVERED, reply)) => Some(reply),
            Some((BUSY, _)) | None => None,
            Some((status, reply)) => Some(Reply { status, ..reply }),
        })
    }

    /// Sends one message with the long head: `body` is the short head's, whose
    /// prefix gives way to address, answer wanted and session. Its reply is the
    /// first input report from the device itself that names the same command:
    /// the transport result, and the rest as the short head has it.
    fn long_message(&mut self, body: &[u8], wait: Duration) -> DeviceResult<Option<(u8, Reply)>> {
        self.drain()?;
        let session = self.board.map_or(0, |b| b.session);
        let mut report = vec![0u8; 1 + self.framing.len];
        report[1..4].copy_from_slice(&[0x00, 0x01, session]);
        report[4..3 + body.len()].copy_from_slice(&body[1..]);
        let gap = self.gap(body);
        self.port.send(&report, gap, false)?;
        self.last_tx = self.clock.now();
        let deadline = Instant::now() + wait;
        let mut buf = vec![0u8; 1 + self.framing.len];
        for _ in 0..MAX_SKIPPED {
            let left = deadline.saturating_duration_since(Instant::now());
            let n = match self.port.read(&mut buf, left) {
                Ok(n) => n,
                Err(DeviceError::Timeout) => return Ok(None),
                Err(e) => return Err(e),
            };
            let r = &buf[..n];
            if r.len() >= 5 && r[0] == 0x00 && r[3] == body[1] {
                let reply = Reply {
                    status: r[4],
                    data: r[5..].to_vec(),
                };
                return Ok(Some((r[1], reply)));
            }
        }
        Ok(None)
    }

    /// Keeps the session number for the messages to come, here and in the gate.
    fn set_session(&mut self, session: u8) {
        if let Some(b) = self.board.as_mut() {
            b.session = session;
        }
        if let Gate::Newer(g) = &mut self.port.gate {
            g.session = session;
        }
    }

    /// Starts a session and keeps the number the keyboard gives (4.9).
    fn begin_session(&mut self) -> DeviceResult<()> {
        self.set_session(0);
        let mut body = vec![OWN, SESSION, 0x01];
        body.extend(any_bytes());
        body.push(0x00);
        let wait = self.wait();
        match self.long_message(&body, wait)? {
            Some((DELIVERED, r)) if r.status == OK => {
                self.set_session(r.data.get(4).copied().unwrap_or(0));
            }
            Some((result, r)) => tracing::info!(
                "{}: it started no session (result {result:02X}, status {:02X})",
                self.info.name,
                r.status
            ),
            None => tracing::info!("{}: no reply when starting a session", self.info.name),
        }
        Ok(())
    }

    /// Ends the session, if one was started (7.12 step 6).
    fn end_session(&mut self) -> DeviceResult<()> {
        let session = self.board.map_or(0, |b| b.session);
        if session == 0 {
            return Ok(());
        }
        let wait = self.wait();
        let body = [OWN, SESSION, 0x02, 0x00, 0x00, 0x00, 0x00, session];
        let ended = self.long_message(&body, wait);
        self.set_session(0);
        ended.map(drop)
    }

    /// A session for a board that wants one first (2.12).
    fn wanted_session(&mut self) -> DeviceResult<()> {
        let wants = self.board.is_some_and(|b| {
            b.long && b.session == 0 && matches!(b.head, Head::LongWithSession | Head::Unsure)
        });
        if wants {
            self.begin_session()?;
        }
        Ok(())
    }

    /// Whether the keyboard answers the read of the framing's version with the long
    /// head (7.12 step 1). Any answer in that form proves the head.
    fn answers_long(&mut self, wait: Duration) -> DeviceResult<bool> {
        let property = [OWN, GET, 0x05, 0x01];
        let mut answer = self.long_message(&property, wait)?;
        if let Some((result, r)) = &answer
            && (*result == SESSION_OVER || r.status == ALREADY_OPEN)
        {
            // 4.9: on the first message, 03 asks for a session too.
            self.begin_session()?;
            answer = self.long_message(&property, wait)?;
        }
        let Some((DELIVERED, reply)) = answer else {
            return Ok(false);
        };
        if let (OK, [major, minor, ..]) = (reply.status, reply.data.as_slice()) {
            tracing::debug!("{}: framing version {major}.{minor}", self.info.name);
        }
        Ok(true)
    }

    /// A keyboard of 2.12 (7.12 steps 1 and 2): the head it answers to, its
    /// firmware and its layout, with reads and, where it asks for one, a session.
    /// One that doesn't answer with the head it should have is left alone.
    fn identify_board(&mut self, model: &'static Model, lights: Lights) -> DeviceResult<()> {
        let read = self.read_board();
        let ended = self.end_session();
        let (firmware, region) = read?;
        ended?;
        self.info.firmware = Some(version(firmware));
        let region = region.unwrap_or(Region::Ansi);
        let now = self.clock.now();
        self.targets
            .push(Target::new(OWN, model, lights, region, true, now));
        Ok(())
    }

    /// The reads of [`Self::identify_board`]: firmware and layout.
    fn read_board(&mut self) -> DeviceResult<(u32, Option<Region>)> {
        let unknown = || {
            DeviceError::Unsupported(super::left_alone("its board doesn't answer the way this model should (section 7.12)"))
        };
        let head = self.board.map_or(Head::Short, |b| b.head);
        if head != Head::Short {
            // The CLIPPER is asked with the short wait, as it may have the other head.
            let wait = if head == Head::Unsure {
                self.timing.reply
            } else {
                self.wait()
            };
            if self.answers_long(wait)? {
                self.wanted_session()?;
            } else if head == Head::Unsure {
                self.set_session(0);
                if let Some(b) = self.board.as_mut() {
                    b.long = false;
                }
                if let Gate::Newer(g) = &mut self.port.gate {
                    g.long = false;
                }
            } else {
                return Err(unknown());
            }
        }
        let firmware = self.get(OWN, FIRMWARE)?.ok_or_else(unknown)?;
        let region = self.get(OWN, LAYOUT)?.and_then(Region::newer);
        Ok((firmware, region))
    }

    /// [`Self::exchange`] with the short head (4.4).
    fn short_exchange(&mut self, body: &[u8], wait: Duration) -> DeviceResult<Option<Reply>> {
        self.drain()?;
        let mut report = vec![0u8; 1 + self.framing.len];
        report[0] = self.framing.report_id;
        report[1..1 + body.len()].copy_from_slice(body);
        let gap = self.gap(body);
        self.port.send(&report, gap, false)?;
        self.last_tx = self.clock.now();
        let deadline = Instant::now() + wait;
        let mut buf = vec![0u8; 1 + self.framing.len];
        for _ in 0..MAX_SKIPPED {
            let left = deadline.saturating_duration_since(Instant::now());
            let n = match self.port.read(&mut buf, left) {
                Ok(n) => n,
                Err(DeviceError::Timeout) => return Ok(None),
                Err(e) => return Err(e),
            };
            let r = match self.framing.report_id {
                0x00 => &buf[..n],
                id if n > 0 && buf[0] == id => &buf[1..n],
                _ => continue,
            };
            // A notification also has byte 1 = 01 (3.2); while a set's reply is
            // awaited, byte 2 = 10 or 36 (7.8 step 6) marks one, as no status has
            // those values (question 18).
            let notification = body[1] == SET && r.len() > 2 && matches!(r[2], 0x10 | 0x36);
            if r.len() >= 3 && r[0] == body[0] && r[1] == body[1] && !notification {
                return Ok(Some(Reply {
                    status: r[2],
                    data: r[3..].to_vec(),
                }));
            }
        }
        Ok(None)
    }

    /// [`Self::exchange`] for a headset (headsets 3.2, 7.3 step 5): reads and drops
    /// what is waiting, sends `body` in report 02, and takes the first input
    /// report 01 that echoes its command (from the right source behind a
    /// receiver), skipping up to 8 others; notifications among them are taken.
    fn headset_exchange(&mut self, body: &[u8], wait: Duration) -> DeviceResult<Option<Reply>> {
        self.drain()?;
        let mut report = vec![0u8; 1 + self.framing.len];
        report[0] = self.framing.report_id;
        report[1..1 + body.len()].copy_from_slice(body);
        self.port.send(&report, Duration::ZERO, false)?;
        self.last_tx = self.clock.now();
        let receiver = self.receiver.is_some();
        let deadline = Instant::now() + wait;
        let mut buf = vec![0u8; 1 + self.framing.len];
        for _ in 0..=HEADSET_SKIPPED {
            let left = deadline.saturating_duration_since(Instant::now());
            let n = match self.port.read(&mut buf, left) {
                Ok(n) => n,
                Err(DeviceError::Timeout) => return Ok(None),
                Err(e) => return Err(e),
            };
            if let Some((status, data)) = headset::reply(&buf[..n], body[0], body[1], receiver) {
                return Ok(Some(Reply { status, data }));
            }
            let report = buf[..n].to_vec();
            self.take_notice(&report);
        }
        Ok(None)
    }

    /// Reads the input reports waiting, without waiting, and takes the
    /// notifications among them (headsets 3.4, 4.3; on Windows they come on the
    /// other collection's handle, which Candela doesn't open, so none come here).
    fn drain(&mut self) -> DeviceResult<()> {
        let mut buf = vec![0u8; 1 + self.framing.len];
        for _ in 0..DRAIN_MAX {
            match self.port.read(&mut buf, Duration::ZERO) {
                Ok(n) => {
                    let report = buf[..n].to_vec();
                    self.take_notice(&report);
                }
                Err(DeviceError::Timeout) => return Ok(()),
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    /// Takes a headset's notification (headsets 4.3): the battery, its charge
    /// state and the mute go to the headset while it is there; a receiver's word
    /// that its headset came or went waits for the timers.
    fn take_notice(&mut self, report: &[u8]) {
        let receiver = self.receiver.is_some();
        let Some(h) = self.headset.as_mut() else {
            return;
        };
        let Some(notice) = headset::notice(report, h.audio.mute) else {
            return;
        };
        let Some(target) = self.targets.first_mut().filter(|t| t.connected) else {
            if let Notice::Present(on) = notice
                && receiver
            {
                h.presence = Some(on);
            }
            return;
        };
        match notice {
            Notice::Present(on) if receiver => h.presence = Some(on),
            Notice::Present(_) => {}
            Notice::Muted(muted) => h.muted = Some(muted),
            Notice::Level(level) if level <= 1000 => {
                let charging = target.battery.is_some_and(|b| b.charging);
                target.battery = Some(Battery {
                    charging,
                    ..battery_of(level, None)
                });
            }
            Notice::Level(_) => {}
            Notice::Charge(state) => {
                if let Some(b) = target.battery.as_mut() {
                    b.charging = state == CHARGING;
                }
            }
        }
    }

    /// Property `property` of the device at `prefix`; `None` without a reply or
    /// with a status other than 00.
    fn get(&mut self, prefix: u8, property: u8) -> DeviceResult<Option<u32>> {
        let wait = self.wait();
        Ok(match self.exchange(&[prefix, GET, property, 0x00], wait)? {
            Some(r) if r.status == OK => Some(r.value()),
            Some(r) => {
                tracing::debug!(
                    "{}: property {property:02X} through {prefix:02X}: status {:02X}",
                    self.info.name,
                    r.status
                );
                None
            }
            None => None,
        })
    }

    /// Sets the mode of the device at `prefix` (6.2); whether it said 00.
    fn set_mode(&mut self, prefix: u8, mode: u8) -> DeviceResult<bool> {
        let wait = self.wait();
        let reply = self.exchange(&[prefix, SET, MODE, 0x00, mode], wait)?;
        let ok = reply.as_ref().is_some_and(|r| r.status == OK);
        if !ok {
            tracing::info!(
                "{}: mode {mode:02X} through {prefix:02X}: {}",
                self.info.name,
                reply.map_or("no reply".to_string(), |r| format!(
                    "status {:02X}",
                    r.status
                ))
            );
        }
        Ok(ok)
    }

    /// Software mode for reading properties, as CK does (7.1 step 4): read the
    /// mode and switch only from another one. Whether it sent the switch, which is
    /// undone after the reads.
    fn software_for_reads(&mut self, prefix: u8) -> DeviceResult<bool> {
        if self.get(prefix, MODE)? == Some(u32::from(SOFTWARE)) {
            return Ok(false);
        }
        self.set_mode(prefix, SOFTWARE)?;
        Ok(true)
    }

    fn read_battery(&mut self, prefix: u8) -> DeviceResult<Option<Battery>> {
        let level = if self.headset.is_some() {
            self.headset_level(prefix)?
        } else {
            self.get(prefix, LEVEL)?
        };
        let Some(level) = level else {
            return Ok(None);
        };
        let state = self.get(prefix, STATE)?;
        Ok(Some(battery_of(level, state)))
    }

    /// A headset's battery level (headsets 7.3 step 6): a value of 0 or above 1000
    /// may answer another request, and is asked again, three times in all.
    fn headset_level(&mut self, prefix: u8) -> DeviceResult<Option<u32>> {
        for _ in 0..LEVEL_TRIES {
            match self.get(prefix, LEVEL)? {
                Some(level) if headset::plausible_level(level) => return Ok(Some(level)),
                Some(level) => tracing::debug!(
                    "{}: battery value {level} thrown away; asking again",
                    self.info.name
                ),
                None => return Ok(None),
            }
        }
        Ok(None)
    }

    // ---- Headsets (corsair-headsets.md) ----

    /// A headset receiver (headsets 7.3 step 2): its firmware, then whether the
    /// headset answers; if it does, about 1 s later its battery, charge state,
    /// mute, firmware and settings. Nothing switches a mode.
    fn find_headset(&mut self, model: &'static Model, lights: Lights) -> DeviceResult<()> {
        let firmware = self.get(OWN, FIRMWARE)?.map(version);
        if let Some(h) = self.headset.as_mut() {
            h.receiver_firmware = firmware;
        }
        let prefix = OWN + 1;
        let on = self.headset_answers(prefix)?;
        let now = self.clock.now();
        self.targets
            .push(Target::new(prefix, model, lights, Region::Ansi, on, now));
        if on {
            pause(self.timing.headset_settle);
            self.read_headset(0)?;
        } else {
            self.show_firmware(None);
            tracing::info!(
                "{}: no headset answers behind the receiver; Candela looks again every {} s",
                model.name,
                PING_RECEIVER.as_secs()
            );
        }
        Ok(())
    }

    /// A headset on its cable (headsets 7.3 step 3, 7.4): the prefix it answers
    /// on, then its battery, charge state, mute, firmware and settings.
    fn identify_headset(&mut self, model: &'static Model, lights: Lights) -> DeviceResult<()> {
        let known = self.headset.as_ref().and_then(|h| h.audio.cable);
        let prefix = match known {
            Some(p) => p,
            None => self.cable_prefix()?,
        };
        if let Gate::Newer(g) = &mut self.port.gate
            && let Some(permits) = g.headset.as_mut()
        {
            permits.cable = Some(prefix);
        }
        let now = self.clock.now();
        self.targets
            .push(Target::new(prefix, model, lights, Region::Ansi, true, now));
        self.read_headset(0)
    }

    /// The prefix a cable answers on, where no source says (headsets 7.4): 09
    /// first and 08 after silence, each with the short wait of section 8 there;
    /// 08, as on any device's own connection, when neither answers.
    fn cable_prefix(&mut self) -> DeviceResult<u8> {
        for prefix in [OWN + 1, OWN] {
            let reply = self.exchange(&[prefix, PING], self.timing.prefix_reply)?;
            if reply.is_some_and(|r| r.status == OK) {
                return Ok(prefix);
            }
        }
        tracing::info!(
            "{}: the headset answered neither prefix; Candela uses 08",
            self.info.name
        );
        Ok(OWN)
    }

    /// Whether the headset at `prefix` answers a ping (headsets 6.2, 7.7).
    fn headset_answers(&mut self, prefix: u8) -> DeviceResult<bool> {
        let wait = self.wait();
        Ok(self
            .exchange(&[prefix, PING], wait)?
            .is_some_and(|r| r.status == OK))
    }

    /// What is read of headset `t` at open and when it comes back (headsets 7.3
    /// step 2.4, 7.7, 10.1): battery, charge state and mute, its firmware, and the
    /// XT's settings.
    fn read_headset(&mut self, t: usize) -> DeviceResult<()> {
        let now = self.clock.now();
        self.targets[t].battery_due = now + BATTERY_EVERY;
        self.read_status(t)?;
        let prefix = self.targets[t].prefix;
        let firmware = self.get(prefix, FIRMWARE)?.map(version);
        self.show_firmware(firmware);
        self.read_settings(t)
    }

    /// Battery, charge state and mute of headset `t` (headsets 10.1).
    fn read_status(&mut self, t: usize) -> DeviceResult<()> {
        let prefix = self.targets[t].prefix;
        if let Some(b) = self.read_battery(prefix)? {
            self.targets[t].battery = Some(b);
        }
        self.read_mute(t).map(drop)
    }

    /// The mute of headset `t`; whether it said.
    fn read_mute(&mut self, t: usize) -> DeviceResult<bool> {
        let prefix = self.targets[t].prefix;
        let Some(property) = self.headset.as_ref().and_then(|h| h.audio.mute) else {
            return Ok(false);
        };
        let muted = match self.get(prefix, property)? {
            Some(0) => Some(false),
            Some(1) => Some(true),
            _ => None,
        };
        if let Some(h) = self.headset.as_mut()
            && muted.is_some()
        {
            h.muted = muted;
        }
        Ok(muted.is_some())
    }

    /// Follows the mute for the microphone light while Candela lights the headset
    /// (7.9); [`Self::paint`] shows it.
    fn follow_mute(&mut self, now: Instant) -> DeviceResult<()> {
        let shows = |t: &Target| t.painted() && t.lamps.as_ref().is_some_and(|l| l.mute_light);
        if self.headset.as_ref().is_some_and(|h| now >= h.mute_due)
            && self.targets.first().is_some_and(shows)
        {
            let said = self.read_mute(0)?;
            if let Some(h) = self.headset.as_mut() {
                h.mute_due = now + if said { MUTE_EVERY } else { MUTE_AGAIN };
            }
        }
        Ok(())
    }

    /// The XT's sidetone and auto-off as headset `t` has them (headsets 6.2).
    fn read_settings(&mut self, t: usize) -> DeviceResult<()> {
        if !self.headset.as_ref().is_some_and(|h| h.audio.settings) {
            return Ok(());
        }
        let prefix = self.targets[t].prefix;
        let mut read = Settings::default();
        for property in gate::XT_SETTINGS {
            if let Some(value) = self.get(prefix, property)? {
                read.take(property, value);
            }
        }
        if let Some(h) = self.headset.as_mut() {
            h.settings = read;
        }
        Ok(())
    }

    /// The firmware shown: the headset's and, behind a receiver, the receiver's.
    fn show_firmware(&mut self, headset: Option<String>) {
        let receiver = self
            .headset
            .as_ref()
            .and_then(|h| h.receiver_firmware.clone());
        let shown = match (headset, receiver) {
            (Some(h), Some(r)) => Some(format!("{h} (receiver {r})")),
            (Some(h), None) => Some(h),
            (None, Some(r)) => Some(format!("receiver {r}")),
            (None, None) => None,
        };
        if shown.is_some() {
            self.info.firmware = shown;
        }
    }

    /// The headset went off or out of range (headsets 7.7): nothing more goes to
    /// it, and what Candela knew of it is forgotten until it is back. Changes the
    /// user made that weren't written wait for it.
    fn headset_gone(&mut self, t: usize) {
        let target = &mut self.targets[t];
        tracing::info!(
            "Corsair {} is off or out of range",
            target.model.device_name()
        );
        target.connected = false;
        target.start_at = None;
        target.resource = None;
        target.mode_taken = false;
        target.shown = None;
        target.battery = None;
        if let Some(h) = self.headset.as_mut() {
            h.muted = None;
            h.settings = Settings::default();
            h.held |= !h.pending.is_empty();
        }
    }

    /// The headset answered (`on`) or not, by a ping or a notification: one that
    /// left is forgotten, one that came back is read 3 s later (headsets 7.7).
    fn headset_seen(&mut self, t: usize, on: bool, now: Instant) {
        if let Some(h) = self.headset.as_mut() {
            h.headset_missed = 0;
        }
        let target = &self.targets[t];
        let there = target.connected || target.start_at.is_some();
        if on && !there {
            tracing::info!(
                "Corsair {} is back; Candela reads it in {} s",
                target.model.device_name(),
                APPEAR_HEADSET.as_secs()
            );
            self.targets[t].start_at = Some(now + APPEAR_HEADSET);
        } else if !on && there {
            self.headset_gone(t);
        }
    }

    /// The headset is back, its wait over (headsets 7.7): read again, its
    /// lighting taken again if the user chose Candela's colours, and a change the
    /// user made while it was away written once.
    fn headset_back(&mut self, t: usize) -> DeviceResult<()> {
        let target = &mut self.targets[t];
        target.connected = true;
        target.afresh();
        self.read_headset(t)?;
        if let Some(h) = self.headset.as_mut() {
            h.held = false;
        }
        if self.started {
            self.light_headset()?;
        }
        Ok(())
    }

    /// The receiver's keepalive and the headset's presence (headsets 7.7, 7.9,
    /// section 8): a ping to the receiver, then to its headset. A receiver that
    /// answered before and then misses 3 in a row is reported disconnected, so the
    /// service closes it and opens it again; the headset isn't asked meanwhile. A
    /// headset that misses a ping is asked again 2 s later, and counts as off after
    /// 3 in a row; a status other than 00 says so at once.
    fn ping_receiver(&mut self, now: Instant) -> DeviceResult<()> {
        let wait = self.wait();
        let answered = self.exchange(&[OWN, PING], wait)?.is_some();
        let Some(h) = self.headset.as_mut() else {
            return Ok(());
        };
        if answered {
            h.answered = true;
            h.missed = 0;
        } else if h.answered {
            h.missed += 1;
            tracing::info!(
                "{}: the receiver missed {} ping(s) in a row",
                self.info.name,
                h.missed
            );
            if h.missed >= MISSES {
                tracing::warn!(
                    "{}: the receiver stopped answering; Candela opens it again",
                    self.info.name
                );
                return Err(DeviceError::Disconnected);
            }
            return Ok(());
        }
        let reply = self.exchange(&[OWN + 1, PING], wait)?;
        let target = &self.targets[0];
        let there = target.connected || target.start_at.is_some();
        if reply.is_none()
            && there
            && let (Some(h), Some(r)) = (self.headset.as_mut(), self.receiver.as_mut())
        {
            h.headset_missed += 1;
            if h.headset_missed < MISSES {
                r.next_ping = now + PING_AGAIN;
                return Ok(());
            }
        }
        self.headset_seen(0, reply.is_some_and(|r| r.status == OK), now);
        Ok(())
    }

    /// Candela's colours on the lit headset, while the user chose them (question 6
    /// of the headsets' description): the receiver and the headset to software
    /// mode, and the lighting resource opened (7.7, 7.8).
    fn light_headset(&mut self) -> DeviceResult<()> {
        if !self.headset.as_ref().is_some_and(|h| h.candela) {
            return Ok(());
        }
        let wanted = |t: &Target| {
            t.connected
                && t.lamps.is_some()
                && t.resource.is_none()
                && !t.failed
                && t.retry_at.is_none()
        };
        if !self.targets.iter().any(wanted) {
            return Ok(());
        }
        if let Some(r) = self.receiver.as_mut()
            && !r.taken
        {
            // 7.8 step 1.
            r.taken = true;
            self.set_mode(OWN, SOFTWARE)?;
        }
        for t in 0..self.targets.len() {
            if wanted(&self.targets[t]) {
                self.start_target(t)?;
            }
        }
        Ok(())
    }

    /// Hands the headset's lighting back: the handle closed and hardware mode for
    /// the headset, then for the receiver (7.7 step 6, 7.8 step 7).
    fn unlight_headset(&mut self) -> DeviceResult<()> {
        for t in 0..self.targets.len() {
            if self.targets[t].connected {
                self.stop_target(t)?;
            } else {
                let target = &mut self.targets[t];
                target.resource = None;
                target.mode_taken = false;
                target.shown = None;
            }
        }
        if self
            .receiver
            .as_mut()
            .is_some_and(|r| std::mem::take(&mut r.taken))
        {
            self.set_mode(OWN, HARDWARE)?;
        }
        Ok(())
    }

    /// Writes the user's pending changes of the XT's settings to headset `t`
    /// (headsets 7.5): software mode, the writes, the values read back, and
    /// control given back, also when a write failed. A status 09 retries once from
    /// the mode switch (step 7). Each change goes out once. A refusal, or a value
    /// read back otherwise, is an error, and the options show what the headset has
    /// (step 4). Silence behind a receiver means the headset went off (step 8,
    /// 7.7): its values are unknown until it is back, and the changes go out then;
    /// on its cable the old values stay. Either way the user is told.
    fn write_settings(&mut self, t: usize) -> DeviceResult<()> {
        let prefix = self.targets[t].prefix;
        let held = self.targets[t].mode_taken;
        let (changes, writes) = match self.headset.as_mut() {
            Some(h) => {
                let shown = h.shown();
                let read = h.settings;
                let changes: Vec<Change> = std::mem::take(&mut h.pending)
                    .into_iter()
                    .filter(|c| !c.shown(&read))
                    .collect();
                let writes = headset::writes(&changes, &shown);
                (changes, writes)
            }
            None => return Ok(()),
        };
        if writes.is_empty() {
            return Ok(());
        }
        let wait = self.wait();
        let mut switched = false;
        let mut outcome = Written::Done;
        'attempt: for attempt in 0..2 {
            if !held {
                // Step 2.
                match self.exchange(&[prefix, SET, MODE, 0x00, SOFTWARE], wait)? {
                    Some(r) if r.status == OK => switched = true,
                    Some(r) => {
                        switched = true;
                        outcome = Written::Refused(r.status);
                        break 'attempt;
                    }
                    None => {
                        outcome = Written::Silent;
                        break 'attempt;
                    }
                }
            }
            // Step 3.
            for &(property, value) in &writes {
                let mut body = vec![prefix, SET, property, 0x00];
                body.extend(value.to_le_bytes());
                match self.exchange(&body, wait)? {
                    Some(r) if r.status == OK => {}
                    // Step 7: the switch didn't take; once more from step 2.
                    Some(r) if r.status == headset::REFUSED && attempt == 0 => continue 'attempt,
                    Some(r) => {
                        outcome = Written::Refused(r.status);
                        break 'attempt;
                    }
                    None => {
                        outcome = Written::Silent;
                        break 'attempt;
                    }
                }
            }
            break;
        }
        if outcome != Written::Silent {
            // Step 4: what the headset has now.
            self.read_settings(t)?;
        }
        if switched {
            // Step 5, whatever happened.
            self.set_mode(prefix, HARDWARE)?;
        }
        let name = self.targets[t].model.device_name();
        let error = match outcome {
            Written::Done => {
                let read = self.headset.as_ref().map(|h| h.settings).unwrap_or_default();
                match headset::read_back_error(&writes, &read) {
                    Some(e) => DeviceError::Protocol(e),
                    None => return Ok(()),
                }
            }
            Written::Refused(status) => DeviceError::Protocol(format!(
                "the headset refused the change of its settings (status {status:02X}); they show \
                 what it has"
            )),
            Written::Silent if self.receiver.is_some() => {
                // Step 8 and 7.7: the headset went off. The changes go out once it
                // is back, unless the user changes them again meanwhile.
                if let Some(h) = self.headset.as_mut() {
                    for change in changes {
                        if !h.pending.iter().any(|c| c.same_setting(change)) {
                            h.pending.push(change);
                        }
                    }
                }
                self.headset_gone(t);
                DeviceError::Unsupported(headset::AWAY.into())
            }
            // Step 8 on its cable: the headset is the device itself, and no source
            // says what silence means there. The old values stay.
            Written::Silent => DeviceError::Protocol(
                "the headset didn't answer while Candela wrote its settings; they stay as they were"
                    .into(),
            ),
        };
        tracing::warn!("Corsair {name}: {error}");
        Err(error)
    }

    /// The user's pending changes of the XT's settings, written now (headsets
    /// 7.5), unless they wait for the headset to come back.
    fn write_pending(&mut self) -> DeviceResult<()> {
        let ready = self
            .headset
            .as_ref()
            .is_some_and(|h| !h.pending.is_empty() && !h.held);
        if ready && self.targets.first().is_some_and(|t| t.connected) {
            self.write_settings(0)?;
        }
        Ok(())
    }

    /// The timers of a headset or its receiver: notifications waiting, the
    /// receiver's pings, a headset coming back, the battery every 60 s, and the
    /// user's changes of the XT's settings once they settled.
    fn headset_tick(&mut self) -> DeviceResult<()> {
        let now = self.clock.now();
        self.drain()?;
        if self.targets.is_empty() {
            return Ok(());
        }
        if let Some(on) = self.headset.as_mut().and_then(|h| h.presence.take()) {
            self.headset_seen(0, on, now);
        }
        match self.receiver.as_ref().map(|r| r.next_ping) {
            Some(next) if now >= next => {
                if let Some(r) = self.receiver.as_mut() {
                    r.next_ping = now + PING_RECEIVER;
                }
                self.ping_receiver(now)?;
            }
            Some(_) => {}
            None => {
                // On its cable: the keepalive of 7.7 step 5 while Candela lights it.
                let target = &self.targets[0];
                if self.started
                    && target.mode_taken
                    && now.saturating_duration_since(self.last_tx) >= PING_CABLE
                {
                    let prefix = target.prefix;
                    self.ping(prefix)?;
                }
            }
        }
        if self.targets[0].start_at.is_some_and(|at| now >= at) {
            self.targets[0].start_at = None;
            self.headset_back(0)?;
        }
        self.retry_lighting()?;
        let target = &self.targets[0];
        if target.connected && now >= target.battery_due {
            self.targets[0].battery_due = now + BATTERY_EVERY;
            self.read_status(0)?;
        }
        self.follow_mute(now)?;
        let settled = self
            .headset
            .as_ref()
            .is_some_and(|h| now.saturating_duration_since(h.changed_at) >= SETTLE);
        if settled {
            self.write_pending()?;
        }
        Ok(())
    }

    /// Option `key` of a headset (headsets 1.3, question 6).
    fn set_headset_option(&mut self, key: &str, value: &Value) -> DeviceResult<()> {
        let lit = self.targets.iter().any(|t| t.lamps.is_some());
        let Some(h) = self.headset.as_mut() else {
            return Err(DeviceError::Unsupported(format!("no option {key}")));
        };
        match key {
            headset::OPT_MODE if lit => {
                let candela = headset::chooses_candela(value)?;
                if candela == h.candela {
                    return Ok(());
                }
                h.candela = candela;
                match (self.started, candela) {
                    (false, _) => Ok(()),
                    (true, true) => {
                        self.targets.iter_mut().for_each(Target::afresh);
                        self.light_headset()
                    }
                    (true, false) => self.unlight_headset(),
                }
            }
            headset::OPT_SIDETONE | headset::OPT_SIDETONE_LEVEL | headset::OPT_AUTO_OFF
                if h.audio.settings =>
            {
                // `None`: the value it has, or will have; nothing more to write.
                if let Some(change) = headset::change_of(key, value, &h.shown())? {
                    h.keep(change, self.clock.now());
                }
                if !self.targets.first().is_some_and(|t| t.connected) {
                    // Kept, and written once the headset is back.
                    h.held = !h.pending.is_empty();
                    return Err(DeviceError::Unsupported(headset::AWAY.into()));
                }
                Ok(())
            }
            _ => Err(DeviceError::Unsupported(format!("no option {key}"))),
        }
    }

    /// A device on its own connection (7.1 step 4): firmware, layout, battery.
    fn identify(&mut self, model: &'static Model, lights: Lights) -> DeviceResult<()> {
        let switched = self.software_for_reads(OWN)?;
        self.info.firmware = self.get(OWN, FIRMWARE)?.map(version);
        let region = match model.kind {
            Kind::Keyboard => self.get(OWN, LAYOUT)?.and_then(Region::newer),
            _ => None,
        };
        let now = self.clock.now();
        let mut target = Target::new(
            OWN,
            model,
            lights,
            region.unwrap_or(Region::Ansi),
            true,
            now,
        );
        if model.wireless {
            target.battery = self.read_battery(OWN)?;
        }
        if switched {
            self.set_mode(OWN, HARDWARE)?;
        }
        self.targets.push(target);
        Ok(())
    }

    /// A slot's vendor and product id (7.8 step 2), tried up to 8 times 120 ms
    /// apart: a device that has only just appeared may not answer at once
    /// (section 5). `None`: nothing answered there.
    fn slot_ids(&mut self, prefix: u8) -> DeviceResult<Option<(u16, u16)>> {
        for k in 0..ID_TRIES {
            if k > 0 {
                pause(self.timing.id_retry);
            }
            let vid = self.get(prefix, VENDOR)?;
            let pid = self.get(prefix, PRODUCT)?;
            if let (Some(vid), Some(pid)) = (vid, pid)
                && vid as u16 != 0xFFFF
                && pid as u16 != 0xFFFF
            {
                return Ok(Some((vid as u16, pid as u16)));
            }
        }
        Ok(None)
    }

    /// A keyboard's layout behind a receiver, in software mode as on a cable.
    fn member_layout(&mut self, prefix: u8) -> DeviceResult<Option<Region>> {
        let switched = self.software_for_reads(prefix)?;
        let region = self.get(prefix, LAYOUT)?.and_then(Region::newer);
        if switched {
            self.set_mode(prefix, HARDWARE)?;
        }
        Ok(region)
    }

    /// The devices behind a Slipstream receiver (7.8 steps 1 and 2). A headset
    /// receiver's one member is found by [`Self::find_headset`].
    fn find_members(&mut self) -> DeviceResult<()> {
        let switched = self.software_for_reads(OWN)?;
        let Some(mask) = self.get(OWN, SLOTS)? else {
            if switched {
                self.set_mode(OWN, HARDWARE)?;
            }
            return Err(DeviceError::Unsupported(
                "it didn't say which devices are connected to it (property 36)".into(),
            ));
        };
        let now = self.clock.now();
        for slot in 1..=7u8 {
            if mask & (1 << slot) == 0 {
                continue;
            }
            let prefix = OWN + slot;
            // A device that isn't opened now doesn't open the receiver again later.
            let unknown = |me: &mut Self| me.receiver.iter_mut().for_each(|r| r.unknown.push(slot));
            let Some((vid, pid)) = self.slot_ids(prefix)? else {
                unknown(self);
                continue;
            };
            let Some(member) = models::member(pid).filter(|_| vid == VID) else {
                unknown(self);
                self.notes.push(format!(
                    "A device Candela doesn't drive ({vid:04x}:{pid:04x}) is connected to it in slot {slot}; \
                     Candela leaves it alone."
                ));
                continue;
            };
            let region = match member.kind {
                Kind::Keyboard => self.member_layout(prefix)?,
                _ => None,
            };
            let mut target = Target::new(
                prefix,
                member,
                member.lights,
                region.unwrap_or(Region::Ansi),
                true,
                now,
            );
            target.battery = self.read_battery(prefix)?;
            self.targets.push(target);
        }
        if switched {
            self.set_mode(OWN, HARDWARE)?;
        }
        Ok(())
    }

    /// The zones (one per lit device, as in the Logitech driver), the name, and
    /// the gate's list of lit devices.
    fn assemble(&mut self, model: &'static Model) {
        let lit: Vec<usize> = (0..self.targets.len())
            .filter(|&t| self.targets[t].lamps.is_some())
            .collect();
        let mut at = 0;
        for (k, &t) in lit.iter().enumerate() {
            let target = &mut self.targets[t];
            let name = target.model.device_name();
            let Some(lamps) = target.lamps.as_mut() else {
                continue;
            };
            let Some(mut zone) = lamps.zone.take() else {
                continue;
            };
            if lit.len() > 1 {
                zone.name = name.to_string();
                let w = 1.0 / lit.len() as f32;
                zone = zone.with_rect([k as f32 * w, 0.0, w, 1.0]);
            }
            lamps.leds = at..at + zone.led_count;
            at += zone.led_count;
            if let Gate::Newer(g) = &mut self.port.gate {
                g.lit[usize::from(target.prefix - OWN)] = Some(lamps.slots);
            }
            self.zones.push(zone);
        }
        let names: Vec<&str> = self.targets.iter().map(|t| t.model.device_name()).collect();
        let (name, kind) = match self.targets.as_slice() {
            [t] => (t.model.device_name().to_string(), device_kind(t.model.kind)),
            _ if self.receiver.is_some() => (
                format!("{} ({})", model.device_name(), names.join(", ")),
                lit.first().map_or(DeviceKind::Other, |&t| {
                    device_kind(self.targets[t].model.kind)
                }),
            ),
            _ => (model.device_name().to_string(), device_kind(model.kind)),
        };
        self.info.name = name;
        self.info.kind = kind;
        for t in &self.targets {
            let name = t.model.device_name();
            if let Some(l) = &t.lamps {
                if matches!(t.model.lights, Lights::NewerKeys { slots: None, .. }) {
                    self.notes.push(format!(
                        "Corsair {name}: how many LED slots it has isn't known; Candela sends {} and lights the \
                         standard keys, so other keys and lights may stay dark.",
                        l.slots
                    ));
                }
                if matches!(t.model.lights, Lights::Leds(names) if names.contains(&"Microphone light"))
                {
                    self.notes.push(format!(
                        "Corsair {name}: its microphone light shows Candela's colour while Candela drives it, and \
                         doesn't turn red when the microphone is muted."
                    ));
                }
                if l.mute_light {
                    self.notes.push(format!(
                        "Corsair {name}: while Candela lights it, its microphone light is red when the \
                         microphone is muted and off otherwise."
                    ));
                }
            } else if self.headset.is_some() {
                self.notes
                    .push(format!("Corsair {name}: {NOTE_HEADSET_UNLIT}"));
            } else {
                self.notes
                    .push(format!("Corsair {name}: {NOTE_BATTERY_ONLY}"));
            }
        }
    }

    /// Takes the lighting of target `t` (7.7 steps 1 and 3; step 2's reads were
    /// done when it was opened). OLH also sends `p 01 03 00 01` first at every
    /// connection; CK doesn't, and Candela leaves it out.
    fn start_target(&mut self, t: usize) -> DeviceResult<()> {
        let target = &self.targets[t];
        let (Some(lamps), false) = (&target.lamps, target.failed) else {
            return Ok(());
        };
        let (prefix, named) = (target.prefix, lamps.named);
        self.targets[t].mode_taken = true;
        self.set_mode(prefix, SOFTWARE)?;
        if self.board.is_some() {
            // 7.12 step 3.
            pause(self.timing.board_settle);
        }
        let opened = self.open_lighting(prefix, named)?;
        let target = &mut self.targets[t];
        target.shown = None;
        // When not opened, it is handed back: its own lighting, rather than none
        // (7.7 step 6).
        match opened {
            Opened::On(resource) => {
                target.resource = Some(resource);
                target.silent = 0;
            }
            Opened::Refused => {
                target.failed = true;
                tracing::warn!(
                    "Corsair {}: no lighting resource could be opened; Candela hands it back",
                    target.model.device_name()
                );
                self.stop_target(t)?;
            }
            Opened::Silent => {
                let wait = RETRY_MAX.min(RETRY * (1 << target.silent.min(4)));
                target.silent += 1;
                tracing::info!(
                    "Corsair {}: no reply when opening its lighting; Candela tries again in {} s",
                    target.model.device_name(),
                    wait.as_secs()
                );
                self.stop_target(t)?;
                self.targets[t].retry_at = Some(self.clock.now() + wait);
            }
        }
        Ok(())
    }

    /// Tries the lighting again of the devices that didn't answer, once their wait
    /// is over.
    fn retry_lighting(&mut self) -> DeviceResult<()> {
        let now = self.clock.now();
        for t in 0..self.targets.len() {
            let target = &mut self.targets[t];
            if !self.started || !target.connected || target.retry_at.is_none_or(|at| now < at) {
                continue;
            }
            target.retry_at = None;
            if self.headset.is_some() {
                self.light_headset()?;
            } else {
                self.start_target(t)?;
            }
        }
        Ok(())
    }

    /// The handle lighting is opened on.
    fn handle(&self) -> u8 {
        if self.board.is_some() {
            BOARD_HANDLE
        } else {
            HANDLE
        }
    }

    /// Opens the lighting handle on the resource section 2 names, else on 01 and then 22;
    /// closes and opens again when the handle is still open (7.7 step 3).
    fn open_lighting(&mut self, prefix: u8, named: Option<u8>) -> DeviceResult<Opened> {
        let wait = self.wait();
        let tries: &[u8] = match named {
            Some(0x01) => &[0x01],
            Some(0x10) => &[0x10],
            // The K70 MAX: 22 only; its bar's 2E isn't described (question 19).
            Some(_) => &[0x22],
            None => &[0x01, 0x22],
        };
        let mut end = Opened::Refused;
        for &resource in tries {
            let open = [prefix, OPEN, self.handle(), resource, 0x00];
            let mut reply = self.exchange(&open, wait)?;
            if reply.as_ref().is_some_and(|r| r.status == ALREADY_OPEN) {
                self.exchange(&[prefix, CLOSE, 0x01, self.handle()], wait)?;
                reply = self.exchange(&open, wait)?;
            }
            match reply {
                Some(r) if r.status == OK => return Ok(Opened::On(resource)),
                Some(r) => tracing::info!(
                    "{}: resource {resource:02X} through {prefix:02X}: status {:02X}",
                    self.info.name,
                    r.status
                ),
                None => {
                    end = Opened::Silent;
                    tracing::info!(
                        "{}: resource {resource:02X} through {prefix:02X}: no reply",
                        self.info.name
                    );
                }
            }
        }
        Ok(end)
    }

    /// Hands target `t` back: closes its handle, then hardware mode (7.7 step 6).
    fn stop_target(&mut self, t: usize) -> DeviceResult<()> {
        let prefix = self.targets[t].prefix;
        let wait = self.wait();
        self.targets[t].shown = None;
        self.targets[t].retry_at = None;
        if self.targets[t].resource.take().is_some() {
            self.exchange(&[prefix, CLOSE, 0x01, self.handle()], wait)?;
        }
        if std::mem::take(&mut self.targets[t].mode_taken) {
            self.set_mode(prefix, HARDWARE)?;
        }
        Ok(())
    }

    /// One packet of a frame: whether it was taken. A status other than 00 marks
    /// its lighting as refused (section 5; [`Self::paint`]); a missing reply is logged and the
    /// frame goes on (8.2).
    fn packet(&mut self, t: usize, body: &[u8]) -> DeviceResult<bool> {
        match self.exchange(body, self.timing.frame_reply)? {
            Some(r) if r.status == OK => Ok(true),
            Some(r) => {
                tracing::warn!(
                    "Corsair {}: a frame was refused with status {:02X}",
                    self.targets[t].model.device_name(),
                    r.status
                );
                self.targets[t].failed = true;
                Ok(false)
            }
            None => {
                tracing::debug!("{}: no reply to a frame packet", self.info.name);
                Ok(false)
            }
        }
    }

    /// [`Self::write_colors`]; a headset that refuses the length of resource 22 gets
    /// the frame once more with the other one (7.9), and keeps it if it takes that.
    fn send_frame(&mut self, t: usize, colors: &[Rgb]) -> DeviceResult<bool> {
        let taken = self.write_colors(t, colors)?;
        let other = self.headset.is_some() && self.targets[t].resource == Some(0x22);
        if !(self.targets[t].failed && other) {
            return Ok(taken);
        }
        self.count_header(t);
        self.targets[t].failed = false;
        let taken = self.write_colors(t, colors)?;
        if self.targets[t].failed {
            self.count_header(t);
        }
        Ok(taken)
    }

    /// Switches whether a frame's length counts the header of resource 22.
    fn count_header(&mut self, t: usize) {
        if let Some(l) = self.targets[t].lamps.as_mut() {
            l.uncounted = !l.uncounted;
        }
    }

    /// Writes a full frame to target `t` (4.4, 7.7 step 4): the first packet with
    /// the length, then the rest, each waiting for its reply. Whether every packet
    /// was taken.
    fn write_colors(&mut self, t: usize, colors: &[Rgb]) -> DeviceResult<bool> {
        let target = &self.targets[t];
        let (Some(lamps), Some(resource)) = (&target.lamps, target.resource) else {
            return Ok(false);
        };
        let prefix = target.prefix;
        let mut colors = colors.to_vec();
        if let Some(&last) = colors.last() {
            colors.resize(lamps.index.len(), last);
        }
        let data = frame_data(resource, lamps.slots, &lamps.index, &colors);
        // The long head leaves two bytes less (4.9).
        let head = if self.board.is_some_and(|b| b.long) {
            2
        } else {
            0
        };
        let room = self.framing.len - head;
        let (first, more) = (room - 7, room - 3);
        let handle = self.handle();
        let total = data.len();
        let counted = total - if lamps.uncounted { 2 } else { 0 };
        let mut body = vec![prefix, WRITE, handle];
        body.extend((counted as u32).to_le_bytes());
        let mut at = total.min(first);
        body.extend(&data[..at]);
        let mut all = self.packet(t, &body)?;
        while at < total && !self.targets[t].failed {
            let end = (at + more).min(total);
            body.clear();
            body.extend([prefix, MORE, handle]);
            body.extend(&data[at..end]);
            all &= self.packet(t, &body)?;
            at = end;
        }
        Ok(all && !self.targets[t].failed)
    }

    /// Sends `colors` to every lit device whose colours differ from what it shows.
    fn paint(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        if !self.started {
            return Ok(());
        }
        for t in 0..self.targets.len() {
            let target = &self.targets[t];
            if !target.painted() {
                continue;
            }
            let Some(lamps) = target.lamps.as_ref() else {
                continue;
            };
            let Some(own) = colors.get(lamps.leds.clone()) else {
                continue;
            };
            let mut own = own.to_vec();
            if lamps.mute_light {
                let muted = self.headset.as_ref().and_then(|h| h.muted) == Some(true);
                own.push(if muted { MUTED } else { Rgb::BLACK });
            }
            if target.shown.as_ref() == Some(&own) {
                continue;
            }
            let mut taken = self.send_frame(t, &own)?;
            if self.targets[t].failed {
                // It may have restarted, or been out of reach for less than the 10 s
                // between two looks, and lost its mode and its handle: it is taken
                // once more.
                self.targets[t].failed = false;
                self.targets[t].resource = None;
                self.start_target(t)?;
                taken = self.targets[t].painted() && self.send_frame(t, &own)?;
            }
            // A frame that wasn't taken in full goes out again with the next one.
            self.targets[t].shown = taken.then_some(own);
            if self.targets[t].failed {
                // Section 5: no more lighting for it; it shows its own again.
                self.stop_target(t)?;
            }
        }
        Ok(())
    }

    fn ping(&mut self, prefix: u8) -> DeviceResult<()> {
        let wait = self.wait();
        self.exchange(&[prefix, PING], wait).map(drop)
    }

    /// Reads which slots are connected and follows devices that leave and come
    /// back (7.8 step 6).
    fn poll_slots(&mut self) -> DeviceResult<()> {
        let Some(mask) = self.get(OWN, SLOTS)? else {
            return Ok(());
        };
        if self.receiver.is_none() {
            return Ok(());
        }
        let wait = APPEAR_SLIPSTREAM;
        let now = self.clock.now();
        for target in &mut self.targets {
            let on = mask & (1 << (target.prefix - OWN)) != 0;
            let there = target.connected || target.start_at.is_some();
            if there && !on {
                tracing::info!("Corsair {} disconnected", target.model.device_name());
                target.connected = false;
                target.start_at = None;
                target.resource = None;
                target.mode_taken = false;
                target.shown = None;
                target.battery = None;
            } else if !there && on {
                tracing::info!(
                    "Corsair {} connected; Candela starts it in {} s",
                    target.model.device_name(),
                    wait.as_secs()
                );
                target.start_at = Some(now + wait);
            }
        }
        let known: Vec<u8> = self.targets.iter().map(|t| t.prefix - OWN).collect();
        let mut late = false;
        if let Some(receiver) = self.receiver.as_mut() {
            for slot in 1..=7u8 {
                if mask & (1 << slot) != 0
                    && !known.contains(&slot)
                    && !receiver.unknown.contains(&slot)
                {
                    receiver.unknown.push(slot);
                    receiver.late.push(slot);
                    late = true;
                    tracing::info!(
                        "{}: a device connected in slot {slot} after Candela opened the receiver; Candela \
                         opens the receiver again to light it",
                        self.info.name
                    );
                }
            }
        }
        if late {
            self.lost = Some("a device connected to it after Candela opened it; it is opened again to light it");
            return Err(DeviceError::Disconnected);
        }
        Ok(())
    }

    /// A device that came back behind a Slipstream receiver, once its wait is
    /// over: the same one as before, started again and given its colours. (A
    /// headset's is [`Self::headset_back`].)
    fn came_back(&mut self, t: usize) -> DeviceResult<()> {
        let (prefix, pid) = (self.targets[t].prefix, self.targets[t].model.pid);
        if self.slot_ids(prefix)? != Some((VID, pid)) {
            tracing::info!(
                "{}: another device is now in slot {}; Candela leaves it alone",
                self.info.name,
                prefix - OWN
            );
            return Ok(());
        }
        let now = self.clock.now();
        let target = &mut self.targets[t];
        target.connected = true;
        target.afresh();
        target.battery_due = now;
        if self.started {
            self.start_target(t)?;
        }
        Ok(())
    }

    /// The timers: keepalive, connections, devices coming back, battery.
    fn tick(&mut self) -> DeviceResult<()> {
        if self.headset.is_some() {
            return self.headset_tick();
        }
        let now = self.clock.now();
        if self.receiver.is_none() {
            // 7.7 step 5: when nothing else went out for 20 s, while Candela has
            // control.
            let taken = self.targets.iter().any(|t| t.mode_taken);
            if self.started && taken && now.saturating_duration_since(self.last_tx) >= PING_CABLE {
                self.ping(OWN)?;
            }
        } else {
            if self.receiver.as_ref().is_some_and(|r| now >= r.next_poll) {
                self.poll_slots()?;
                if let Some(r) = self.receiver.as_mut() {
                    r.next_poll = now + POLL_EVERY;
                }
            }
            if self
                .receiver
                .as_ref()
                .is_some_and(|r| r.taken && now >= r.next_ping)
            {
                // 7.8 step 4: the receiver and every device Candela has.
                self.ping(OWN)?;
                for t in 0..self.targets.len() {
                    if self.targets[t].connected && self.targets[t].mode_taken {
                        self.ping(self.targets[t].prefix)?;
                    }
                }
                if let Some(r) = self.receiver.as_mut() {
                    r.next_ping = now + PING_RECEIVER;
                }
            }
            for t in 0..self.targets.len() {
                if self.targets[t].start_at.is_some_and(|at| now >= at) {
                    self.targets[t].start_at = None;
                    self.came_back(t)?;
                }
            }
        }
        self.retry_lighting()?;
        // Battery: every 60 s (7.8 step 5); on a device's own connection only
        // while it is in software mode for Candela.
        for t in 0..self.targets.len() {
            let target = &self.targets[t];
            let due = target.model.wireless
                && target.connected
                && (self.receiver.is_some() || target.mode_taken)
                && now >= target.battery_due;
            if due {
                let prefix = target.prefix;
                self.targets[t].battery_due = now + BATTERY_EVERY;
                if let Some(b) = self.read_battery(prefix)? {
                    self.targets[t].battery = Some(b);
                }
            }
        }
        Ok(())
    }
}

impl<I: HidIo> Device for NewerDevice<I> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }

    fn capabilities(&self) -> Capabilities {
        let lit = self.targets.iter().any(|t| t.lamps.is_some());
        let settings = self.headset.as_ref().is_some_and(|h| h.audio.settings);
        let v2 = |t: &Target| t.lamps.as_ref().is_some_and(|l| l.named == Some(0x22));
        let mut caps = Capabilities::live(if self.board.is_some() {
            BOARD_FPS
        } else if self.headset.is_some() && self.targets.iter().any(v2) {
            V2_FPS
        } else {
            FPS
        });
        caps = match &self.receiver {
            // The XT, behind its receiver or on its cable: a change of its
            // settings goes out soon after it settled (the project lead's rule).
            _ if settings => caps.with_keepalive(SETTINGS_TICK),
            Some(_) => caps.with_keepalive(2 * TICK),
            // A headset's timers run every second, also on its cable: its
            // notifications, battery and settings (headsets 7.3, 7.5).
            None if self.headset.is_some() => caps.with_keepalive(2 * TICK),
            None if lit => caps.with_keepalive(PING_CABLE),
            None => caps,
        };
        if lit {
            caps = caps.with_note(NOTE_NOTHING_SAVED);
        }
        for note in &self.notes {
            caps = caps.with_note(note.clone());
        }
        for slot in self.receiver.iter().flat_map(|r| &r.late) {
            caps = caps.with_note(format!(
                "A device in slot {slot} was asleep or off when Candela opened the receiver: it gets lighting \
                 once the receiver is opened again (turn it off and on in Candela)."
            ));
        }
        if self.keyboards().next().is_some() {
            caps = caps.with_note(NOTE_FN_KEYS);
        }
        if self.extra.is_some() {
            caps = caps.with_note(NOTE_EXTRA_KEYS);
        }
        caps
    }

    fn start(&mut self) -> DeviceResult<()> {
        self.started = true;
        self.targets.iter_mut().for_each(Target::afresh);
        if let Some(b) = self.board.as_mut() {
            b.silent_since = None;
        }
        if self.headset.is_some() {
            // Software mode only for Candela's colours, while the user chose them
            // (question 6 of the headsets' description); nothing else at start.
            return self.light_headset();
        }
        if let Some(r) = self.receiver.as_mut() {
            // 7.8 step 1, also when the devices behind it are battery only: it is
            // read every 10 s, and reads want software mode (7.1 step 4). Their
            // own mode is set only for the devices Candela lights (step 3), so a
            // battery-only device is read in its own mode 01 (question 16).
            r.taken = true;
            self.set_mode(OWN, SOFTWARE)?;
        }
        self.wanted_session()?;
        for t in 0..self.targets.len() {
            if self.targets[t].connected {
                self.start_target(t)?;
            }
        }
        let now = self.clock.now();
        if let Some(r) = self.receiver.as_mut() {
            r.next_ping = now + PING_RECEIVER;
        }
        Ok(())
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        if colors.len() != self.total_leds() {
            return Err(DeviceError::Protocol(format!(
                "frame has {} colours, expected {}",
                colors.len(),
                self.total_leds()
            )));
        }
        self.last = Some(colors.to_vec());
        self.tick()?;
        self.paint(colors)
    }

    fn keepalive(&mut self) -> DeviceResult<()> {
        self.tick()?;
        // A device that came back, or missed a frame, gets the last one in full.
        match self.last.clone() {
            Some(last) => self.paint(&last),
            None => Ok(()),
        }
    }

    fn resend(&self) -> Resend {
        // Frames go out only when a colour changed; the ping keeps control.
        Resend::NEVER
    }

    fn forget_shown(&mut self) {
        for t in &mut self.targets {
            t.shown = None;
        }
    }

    fn options(&self) -> Vec<DeviceOption> {
        let Some(h) = &self.headset else {
            return Vec::new();
        };
        let mut out = Vec::new();
        if self.targets.iter().any(|t| t.lamps.is_some()) {
            out.push(headset::lighting_option(h.candela));
        }
        if h.audio.settings {
            // Null while the headset is away (headsets 7.7).
            let connected = self.targets.first().is_some_and(|t| t.connected);
            let shown = if connected {
                h.shown()
            } else {
                Settings::default()
            };
            out.extend(headset::settings_options(&shown));
        }
        out
    }

    fn set_option(&mut self, key: &str, value: &Value) -> DeviceResult<()> {
        self.set_headset_option(key, value)
    }

    fn sensor_readings(&mut self) -> Vec<SensorReading> {
        let connected = self.targets.first().is_some_and(|t| t.connected);
        match self.headset.as_ref().and_then(|h| h.muted) {
            Some(muted) if connected => vec![headset::muted_reading(
                &self.info.id,
                &self.info.name,
                muted,
            )],
            _ => Vec::new(),
        }
    }

    fn refresh(&mut self) -> DeviceResult<()> {
        if self.headset.is_some() {
            // Reads work in hardware mode (headsets 6.2): no switch.
            if self.targets.first().is_some_and(|t| t.connected) {
                self.read_status(0)?;
                self.read_settings(0)?;
                let now = self.clock.now();
                self.targets[0].battery_due = now + BATTERY_EVERY;
            }
            return Ok(());
        }
        if !self.targets.iter().any(|t| t.model.wireless) {
            // Nothing to read: only wireless devices have a battery.
            return Ok(());
        }
        let now = self.clock.now();
        // Reads want software mode (7.1 step 4): switched for them, and back,
        // unless Candela holds it already.
        let held = match &self.receiver {
            Some(r) => r.taken,
            None => self.targets.iter().any(|t| t.mode_taken),
        };
        let switched = !held && self.software_for_reads(OWN)?;
        for t in 0..self.targets.len() {
            let target = &self.targets[t];
            if target.model.wireless && target.connected {
                let prefix = target.prefix;
                self.targets[t].battery_due = now + BATTERY_EVERY;
                if let Some(b) = self.read_battery(prefix)? {
                    self.targets[t].battery = Some(b);
                }
            }
        }
        if switched {
            self.set_mode(OWN, HARDWARE)?;
        }
        Ok(())
    }

    fn battery(&self) -> Option<Battery> {
        // Behind a receiver: the emptiest of its devices.
        self.targets
            .iter()
            .filter(|t| t.connected)
            .filter_map(|t| t.battery)
            .min_by_key(|b| b.percent)
    }

    fn hears_keys(&self) -> Option<Arc<dyn HearsKeys>> {
        self.extra.clone().map(|e| e as Arc<dyn HearsKeys>)
    }

    fn lost_because(&self) -> Option<String> {
        self.lost.map(String::from)
    }

    fn warning(&self) -> Option<String> {
        let t = self
            .targets
            .iter()
            .find(|t| self.started && t.connected && (t.failed || t.silent > 1))?;
        let name = t.model.device_name();
        Some(if t.failed {
            format!("The {name} refused Candela's colours, so it shows its own lighting.")
        } else {
            format!(
                "The {name} doesn't answer when Candela sets its lighting. Candela keeps trying."
            )
        })
    }

    fn sleep_lighting(&self) -> SleepLighting {
        if self.targets.iter().all(|t| t.lamps.is_none()) {
            return SleepLighting::none("Candela doesn't drive its lighting.");
        }
        // 7.11: only its own effect is certain to hold while the PC sleeps.
        SleepLighting::none(NOTE_SLEEP).with_effect("own", "Its own lighting")
    }

    fn show_sleep(&mut self, show: &SleepShow<'_>) -> DeviceResult<()> {
        match *show {
            SleepShow::Effect("own") => self.stop(),
            _ => sleep::show_as_frames(self, show),
        }
    }

    fn stop(&mut self) -> DeviceResult<()> {
        self.started = false;
        if self.headset.is_some() {
            // A change the user made just before goes out now rather than being
            // lost (nothing else is written at stop); then the lighting is handed
            // back, if Candela had it.
            let written = self.write_pending();
            let unlit = self.unlight_headset();
            return written.and(unlit);
        }
        let mut first_err = None;
        for t in 0..self.targets.len() {
            if !self.targets[t].connected {
                let target = &mut self.targets[t];
                target.resource = None;
                target.mode_taken = false;
                target.shown = None;
                continue;
            }
            match self.stop_target(t) {
                Ok(()) => {}
                Err(DeviceError::Disconnected) => return Err(DeviceError::Disconnected),
                Err(e) => {
                    first_err.get_or_insert(e);
                }
            }
        }
        if self
            .receiver
            .as_mut()
            .is_some_and(|r| std::mem::take(&mut r.taken))
        {
            // 7.8 step 7.
            self.set_mode(OWN, HARDWARE)?;
        }
        self.end_session()?;
        first_err.map_or(Ok(()), Err)
    }
}
