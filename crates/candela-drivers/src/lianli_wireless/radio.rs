//! One L-Wireless SYNC controller: its two dongles, the devices its receiver
//! hears, and everything Candela sends over them. All of it runs under one lock,
//! so the transmitter only ever carries one RF frame at a time.
//!
//! What goes out, while at least one cluster's lighting is started or a speed is
//! held (nothing at all otherwise):
//! - every second, the master query on the master's channel and the clock
//!   broadcast;
//! - every half second, a device-list read from the receiver;
//! - a cluster's speed once the service set one, as seldom as L-Connect sends it
//!   (below): the first one and full speed at once, another one once it is more than
//!   [`PWM_TOLERANCE`] from the last one sent, and again a second later while the
//!   fans report another speed than theirs. When the service hasn't set it for
//!   10 s (its fan control stopped), full speed instead, until it does again. Let
//!   go of, it goes out [`LAST_SENDS`] times more; if the cluster isn't heard just
//!   then, as soon as it is. A water block's pump at once when it changes and every
//!   second, in its parameter frame (as L-Connect and lian-li-linux send that);
//! - a cluster's lighting as one-frame uploads, at most every 200 ms per cluster
//!   and 150 ms between any two uploads (lian-li-linux's live limits), evenly
//!   paced: the clusters streaming take turns on a fixed grid of slots, and each
//!   gets the lighting at its slot's moment (see `pacing.rs`);
//! - an upload the cluster doesn't report running yet (a frame of it was lost on
//!   the air) again, before any live frame: twice at once (its next turns, 120 ms
//!   or more after the last send ended, the device list read first in case the
//!   fans report it by now); then a still frame every second, five times, then
//!   every 5 s, and a loop after 1.5 s, three times, then every 10 s; and again
//!   when the cluster reports something else later (it was reset). L-Connect
//!   does much the same: it sends each change two to six times, about a quarter
//!   of a second apart, until the fans report it;
//! - a still frame again though the cluster reports running it, while the
//!   lighting stands still (a single-frame upload, no new frame for half a
//!   second, no loop playing or due, the cluster's lighting started): 0.3 s after
//!   its last send ended, a second after that, then every 5 s. The cluster
//!   reports the identity of what it runs, not whether all of it came through:
//!   a controller may take a new identity from the descriptor (sent four times)
//!   while a data chunk (sent once) is lost, and then shows wrong or partial
//!   colours it reports as right, which nothing new puts right while the
//!   lighting stands still (an upload it reports running isn't sent at all).
//!   Each refresh goes out under an identity of its own, the frame's salted
//!   with a counter ([`Upload::salted`]; the identity is only a tag the sender
//!   picks, which the device reports back), never the one the cluster reports,
//!   so it can't take the refresh for what it runs already and skip it; and
//!   each is confirmed by its own identity like any upload (sent again until
//!   the cluster reports it). A refresh takes a turn no live frame needs; one
//!   that has waited a second for that takes the next turn, within the live
//!   limits;
//! - instead of live frames, while a cluster's lighting repeats: one cycle of it
//!   as a looped animation, which the fans play smoothly on the master's clock
//!   until the frames stop matching it (see `live_loop.rs`; when they pause, the
//!   lighting stands still on the last one, which is held against the loop). The
//!   cycle is the engine's exact one when it has one ([`Radio::offer_cycle`]),
//!   otherwise one found in the live frames (searched once a second). Lighting
//!   that never repeats (fire) gets the engine's seamless loop instead: no phase
//!   to keep, and the live frames aren't held against it; it plays until the
//!   engine offers another. Nothing else goes up for half a second after a
//!   loop, but that loop again (lian-li-linux's pause).
//!
//! A speed frame can be seen, as far as is known: for about a second the fans show
//! a look of their own, not the one they were sent (lian-li-linux's issues 83 and
//! 149, SL-INF fans among them; the owner's fans flashed blue every 5 to 10 s,
//! which fits their new speeds; not proven). It is the bind frame as well, so a
//! guess is that they load what is saved in them; L-Connect saves each look there,
//! and there nobody would see it. They go on reporting the effect they were sent,
//! so nothing here notices. L-Connect sends one only while a slot reports a PWM
//! more than 5 from its target, once a second at most (FanControl.LianLi
//! `docs/wireless.md`, `NeedSyncPwm`): in the capture of it driving the owner's
//! fans at most 18 in 199 s, with 44 s without one. Candela sent one every second
//! (lian-li-linux's keepalive, against fans that fall back to a speed of their own)
//! and one for every step of a curve: 267 in 250 s. What the fans report shows such
//! a fall just as well, half a second later, so that is what a repeat waits for.
//! The V150 alone gets its speed every second, as from L-Connect.
//!
//! Frames to another device or of another kind wait 5 ms after the last one, 10 ms
//! after lighting data: lian-li-linux found that a device hearing a frame too soon
//! after another latches the earlier frame's bytes as its address and PWM
//! (`wireless/transport.rs`). Every RF frame is followed by 1 ms; its four USB
//! packets go out back to back, as L-Connect sends them.
//!
//! Only devices whose latest record names this master, on the master's channel,
//! at a receiver slot L-Connect hands out, and heard in the last 3 s, are sent
//! anything addressed. A speed frame restates the binding exactly as the device
//! reports it; nothing binds new devices, unbinds one or moves one elsewhere.
//!
//! The one exception puts a device back. A device bound to this master that
//! reports another channel, or a receiver slot outside 1-13, for three list
//! reads in a row (1.5 s) has latched bytes of a frame meant for something else
//! (see [`protocol::clock_frame`]). Nothing addressed reaches it there. With its
//! "Put it back" option on (the default) it gets lian-li-linux's bind frame
//! (`wireless/bind.rs` `build_bind_packet`, as in its issue 247, where this
//! brought such devices back without a power cycle): the speed frame naming the
//! controller's channel, the slot it last had here (or a free one, as
//! `get_rx_unused` picks), its bind index and its current PWMs, broadcast on the
//! channel it reports, six times 30 ms apart ([`Outgoing::Rebind`]), then the
//! same on the controller's channel: what a device reports is what it latched,
//! not always where it listens (the owner's fans stayed on channel 20 through
//! five tries sent there only). If it is still out of place, again after 2, 4, 8
//! and 16 s, and after five tries once a minute for as long as it stays away
//! (its fans may stand still); its warning then says to power-cycle it or open
//! L-Connect once.
//! Nothing is saved: lian-li-linux sends the flash commit (RF `0x15`) after a
//! bind; Candela never does, so a power cycle gives the device what L-Connect
//! last saved. The device's warning ([`Radio::warning`]) says what happens.
//!
//! Every 10 s each cluster's debug line says what reached it: live uploads a
//! second, loops, uploads sent again, refreshes, speed frames (and how many of
//! them carried a new speed), how many device-list reads found it out of reach or
//! without fans, and how often it reported another effect than the one it was sent.
//!
//! A fan group whose receiver reports no fans for a moment is still what it was
//! opened as: its speed goes on for the fans it had (an empty slot's PWM is 0, so
//! the count taken at its word would stop them all), and so does its lighting.
//!
//! Speed frames only ever
//! go to fans whose lowest safe duty lian-li-linux gives (SL-INF, SL V3, TL and
//! CL Wireless fans, a water block's fans, the Lancool V150's), and only while
//! the device still reports what it was opened as: other devices are lit only.
//!
//! Every packet goes out through [`Radio::transmit`], the one write, right after
//! the allow-list ([`protocol::gate`]) checked it.
//!
//! The timing and safety rules are ported from lian-li-linux (commit 09b7ffecc8,
//! Copyright (c) 2026 sgtaziz, MIT licence, see the module docs of [`super`]):
//! `crates/lianli-devices/src/wireless/transport.rs`, `controller.rs`,
//! `convergence.rs`, `discovery.rs` and `fan_speed.rs`,
//! `crates/lianli-daemon/src/controllers/rgb/live_wireless.rs`, and for a water
//! block's pump `crates/lianli-daemon/src/controllers/aio.rs` (its parameter frame
//! every second).

use super::kinds::{Family, Kind, WaterBlock, cl_filter};
use super::live_loop::{self, Cycle, Frame, Locked, MAX_LOOP_DIVISOR, MAX_LOOP_INTERVAL, Recorder, SLOT, STALL, Verdict};
use super::pacing::{self, Slots};
use super::protocol::{
    self, BROADCAST, DEFAULT_CHANNEL, HEADER_REPEATS, List, Mac, MasterReply, Outgoing, PACKET,
    RF_CLOCK, RF_DATA, RF_SET_RGB, Record, TYPE_FANS, Upload, mac_text,
};
use super::reach::{REACH, Reach};
use candela_core::{DeviceError, DeviceResult, FanSet, Playback};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

pub use super::protocol::Dongle;

/// The dongles' packet I/O, implemented over USB ([`super::usb::UsbDongles`]) and,
/// in tests, by a fake.
pub trait Dongles: Send {
    /// Sends one 64-byte packet.
    fn write(&mut self, to: Dongle, packet: &[u8; PACKET]) -> DeviceResult<()>;
    /// Reads one packet into `buf`, waiting at most `timeout`;
    /// [`DeviceError::Timeout`] when none came.
    fn read(
        &mut self,
        from: Dongle,
        buf: &mut [u8; PACKET],
        timeout: Duration,
    ) -> DeviceResult<usize>;
    /// Waits (pacing between packets).
    fn pause(&mut self, d: Duration);
}

impl<T: Dongles + ?Sized> Dongles for Box<T> {
    fn write(&mut self, to: Dongle, packet: &[u8; PACKET]) -> DeviceResult<()> {
        (**self).write(to, packet)
    }
    fn read(
        &mut self,
        from: Dongle,
        buf: &mut [u8; PACKET],
        timeout: Duration,
    ) -> DeviceResult<usize> {
        (**self).read(from, buf, timeout)
    }
    fn pause(&mut self, d: Duration) {
        (**self).pause(d)
    }
}

/// A write's error as the radio counts it: a write the dongle didn't take in
/// time is a failure like any other ([`Radio::note`] counts it towards giving
/// the controller up, and a speed's caller sees it), never the quiet
/// [`DeviceError::Timeout`] of a reply that didn't come; otherwise a dongle that
/// stopped taking packets would keep counting as working while no speed, no
/// keep-alive and no lighting reaches the fans.
fn write_failure(e: DeviceError) -> DeviceError {
    match e {
        DeviceError::Timeout => DeviceError::Io("a write to the dongle timed out".into()),
        e => e,
    }
}

/// The master query and the clock broadcast go out this often (L-Connect's
/// one-second loop; research note §3.6).
pub const QUERY_EVERY: Duration = Duration::from_secs(1);
pub const CLOCK_EVERY: Duration = Duration::from_secs(1);
/// The device list is read this often (lian-li-linux polls every 500 ms).
pub const LIST_EVERY: Duration = Duration::from_millis(500);
/// A speed is sent again this often: a fan group's while it reports another one (as
/// L-Connect does), a pump's and the V150's always.
pub const PWM_AGAIN: Duration = Duration::from_secs(1);
/// A PWM this close to the one a fan group was last sent, or reports, is left at that
/// (L-Connect's `NeedSyncPwm`): 2 %, and each speed frame can be seen in the lighting
/// (see the module docs).
pub const PWM_TOLERANCE: u16 = 5;
/// A group reports another speed than its own on this many list reads in a row (1 s)
/// before it gets it again: it takes a moment to report a new one, and a read alone can
/// be wrong.
const OFF_SPEED_READS: u32 = 2;
/// A speed whose frame failed is tried again after this.
const PWM_RETRY: Duration = Duration::from_millis(200);
/// A duty the service hasn't set again for this long is stale: the service's fan
/// control sets every managed channel about once a second, so its silence means it
/// (or the device's worker) has stopped, and nothing follows the temperatures any
/// more. The fans then get [`STALE_DUTY`] instead of the last duty, until the
/// service sets one again.
pub const STALE_AFTER: Duration = Duration::from_secs(10);
/// What a stale cluster runs at: full speed. What these fans do once speed frames
/// stop ("their hardware-default speed", lian-li-linux) is not known and follows no
/// temperature, and the last duty may be a quiet one set for a cool PC; full speed
/// is the only setting that is safe whatever happens meanwhile, and only costs
/// noise until fan control is back.
pub const STALE_DUTY: f32 = 100.0;
/// Live lighting limits (lian-li-linux `live_wireless.rs`): per cluster, and
/// between any two uploads.
pub const FRAME_GAP: Duration = Duration::from_millis(200);
pub const UPLOAD_SPACING: Duration = Duration::from_millis(150);
/// An upload the cluster doesn't report running yet goes out again this long
/// after the last send of it ended, at most [`QUICK_REPEATS`] times, so a frame
/// lost on the air costs a fraction of a second. L-Connect does the same: in a
/// capture of it, every change of lighting went out two to six times, 220 to
/// 270 ms apart from start to start, while the fans didn't report it (research
/// note §3.4). Then a still frame goes out again every [`STILL_RESEND`], up to
/// [`STILL_RESENDS`] times, then every [`REFRESH_EVERY`]; a loop (dozens of
/// chunks, not one or two) after [`RESEND_AFTER`], up to [`MAX_RESENDS`] times,
/// then every [`RESEND_BACKOFF`].
const REPEAT_GAP: Duration = Duration::from_millis(120);
const QUICK_REPEATS: u32 = 2;
const STILL_RESEND: Duration = Duration::from_secs(1);
const STILL_RESENDS: u32 = 5;
const RESEND_AFTER: Duration = Duration::from_millis(1500);
/// A still frame the cluster reports running goes out again all the same,
/// under a new identity (see [`Radio::refresh_at`]): [`REFRESH_FIRST`] after
/// its last send ended once the lighting stands still ([`STALL`] without a new
/// frame), then [`REFRESH_SECOND`] after that, then every [`REFRESH_EVERY`]
/// while it stays still. It waits for a turn no live frame needs, at most
/// [`REFRESH_YIELD`], then takes the next one.
const REFRESH_FIRST: Duration = Duration::from_millis(300);
const REFRESH_SECOND: Duration = Duration::from_secs(1);
const REFRESH_EVERY: Duration = Duration::from_secs(5);
const REFRESH_YIELD: Duration = Duration::from_secs(1);
/// A cluster's frames are checked for a repeating period this often; after a loop
/// that couldn't be uploaded, only after [`LOCK_RETRY`] (lian-li-linux).
const DETECT_EVERY: Duration = Duration::from_secs(1);
const LOCK_RETRY: Duration = Duration::from_secs(10);
/// Nothing else is uploaded this long after a loop (lian-li-linux), but that
/// loop again (see [`REPEAT_GAP`]).
const LOOP_UPLOAD_PAUSE: Duration = Duration::from_millis(500);
/// A cluster that got a new frame this recently streams live frames, and takes
/// its turns on the slot grid (see `pacing.rs`).
const STREAMING: Duration = Duration::from_secs(1);
/// A live upload shows the lighting as it was this long before its slot, so
/// there is a frame on either side of that moment to blend (frames come every
/// 50 ms).
const LIVE_LAG: Duration = Duration::from_millis(60);
/// Frames kept for that.
const RECENT_FRAMES: usize = 8;
/// Live frames in a row matching the engine's cycle again (after a flash) before
/// it goes up again as a loop.
const EXACT_MATCHES: u8 = 10;
/// Live uploads are counted over this long for [`Radio::playback`].
const RATE_WINDOW: Duration = Duration::from_secs(3);
/// Searches in a row that find no period before a drifting loop is let go.
const MAX_RELOCK_FAILURES: u8 = 3;
const MAX_RESENDS: u32 = 3;
const RESEND_BACKOFF: Duration = Duration::from_secs(10);
/// Pacing: after each RF frame, between descriptor repeats (L-Connect's 20 ms),
/// before a frame to another device or of another kind (lian-li-linux). A
/// frame's four USB packets go out back to back: a capture of L-Connect has them
/// about 0.1 ms apart and no pause between the frames of one upload, where
/// lian-li-linux waits 1 ms after every packet (an upload of 60 frames took
/// 240 such pauses, now 60).
pub const FRAME_PAUSE: Duration = Duration::from_millis(1);
pub const HEADER_PAUSE: Duration = Duration::from_millis(20);
pub const GAP_AFTER_RGB: Duration = Duration::from_millis(10);
pub const GAP_BETWEEN_FRAMES: Duration = Duration::from_millis(5);
/// A record older than this is stale: nothing is sent to its device and its speed
/// isn't shown (lian-li-linux `ACK_FRESHNESS`).
pub const FRESH: Duration = Duration::from_secs(3);
/// A device missing from this many list reads in a row is dropped, and the
/// devices after it move up in the binding order (L-Connect's countdown of 30).
const DROP_AFTER: u32 = 30;
/// Waiting for the master's reply: at the start (lian-li-linux), and each second.
const CONNECT_QUERY_TIMEOUT: Duration = Duration::from_millis(500);
const QUERY_TIMEOUT: Duration = Duration::from_millis(100);
/// Reading the device list: the first packet, then each further one, until the
/// receiver goes quiet (lian-li-linux `read_silence_checked`).
const LIST_FIRST: Duration = Duration::from_millis(100);
const LIST_NEXT: Duration = Duration::from_millis(10);
/// Discarding stale packets before a request.
const FLUSH_TIMEOUT: Duration = Duration::from_millis(5);
/// At the start the list is read until two reads agree, half a second apart, at
/// most this often (FanControl.LianLi).
const SETTLE_READS: usize = 4;
const SETTLE_PAUSE: Duration = Duration::from_millis(500);
/// Failed transfers in a row before the controller is given up.
const MAX_ERRORS: u32 = 10;
/// A device bound to this master that reports another channel, or a receiver
/// slot L-Connect never hands out, on this many list reads in a row (1.5 s) is
/// out of place (lian-li-linux believes an address after three sightings too).
const MOVED_AFTER: u32 = 3;
/// A receiver that reports no fans on this many list reads in a row (5 s) has lost
/// them: its device's warning says so. A read or a few without fans are noise: the
/// receiver counts them anew now and then (the owner's group said "0 fans" with its
/// address and fan types intact; lian-li-linux's pull request 334 saw the same).
const NO_FANS_AFTER: u32 = 10;
/// A device bound to this controller that it can't light as it is now, on this many
/// list reads in a row (1.5 s), has the controller opened anew (see
/// [`Radio::check_late`]): one heard only after it was opened (after a sleep that cut
/// its power, or added since), or a cluster that reports other fans than it was
/// opened with.
const LATE_AFTER: u32 = 3;
/// Rebinds in quick succession per spell out of place, the first right away, the
/// next after [`REBIND_RETRY`], doubling (2, 4, 8, 16 s); then one every
/// [`REBIND_SLOW`] until it is back (lian-li-linux goes on as well, every 30 s to
/// 10 minutes).
pub const REBIND_TRIES: u32 = 5;
const REBIND_RETRY: Duration = Duration::from_secs(2);
const REBIND_SLOW: Duration = Duration::from_secs(60);
/// A rebind's frame goes out this many times on a channel, this far apart
/// (lian-li-linux `send_bind_packet`: six times, 30 ms apart).
const REBIND_REPEATS: usize = 6;
const REBIND_GAP: Duration = Duration::from_millis(30);
/// The speed a line is left at goes out this many times, this far apart: nothing is
/// sent after it that would make up for a lost frame.
const LAST_SENDS: usize = 3;
const LAST_GAP: Duration = Duration::from_millis(30);
/// Each cluster's rate line goes to the debug log this often.
const RATE_LOG_EVERY: Duration = Duration::from_secs(10);

/// What Candela does with a cluster's speed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Speed {
    /// Never set since it was opened, or released: nothing is sent.
    Untouched,
    /// Sent and refreshed: `wire` (the fans' PWM, the pump's timer) for
    /// `percent`, as shown.
    Duty { wire: u16, percent: f32 },
    /// Handed back: nothing is sent, so the fans run as they do without software.
    Hardware,
}

/// One of a device's speed controls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Line {
    /// Its fans, in speed frames.
    Fans,
    /// A water block's pump, in parameter frames.
    Pump,
}

/// What Candela may set on a device: its fans' speed, with their floor
/// (percent), and a water block's pump. Without either, no speed or parameter
/// frame ever goes to it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Control {
    pub fans: Option<u8>,
    pub pump: Option<WaterBlock>,
}

/// One speed control of a device: what Candela does with it, and when it last
/// went out.
#[derive(Clone, Debug)]
struct Drive {
    /// The lowest duty it is sent, percent; `None` when Candela never sets it.
    floor: Option<f32>,
    speed: Speed,
    sent: Option<Instant>,
    dirty: bool,
    /// When the service last set a duty (see [`STALE_AFTER`]).
    set: Option<Instant>,
    /// The duty is stale: [`STALE_DUTY`] goes out instead.
    stale: bool,
    /// Let go of before its duty was out: it holds until that is.
    leaving: bool,
    /// What its last frame carried.
    out: Option<u16>,
}

impl Drive {
    fn new(floor: Option<f32>) -> Self {
        Self {
            floor,
            speed: Speed::Untouched,
            sent: None,
            dirty: false,
            set: None,
            stale: false,
            leaving: false,
            out: None,
        }
    }

    /// `wire` is to go out at once: the first speed, full speed, or one that isn't
    /// within `tolerance` of what its last frame carried.
    fn moves_to(&self, wire: u16, tolerance: u16) -> bool {
        self.out.is_none_or(|out| {
            out != wire && (out.abs_diff(wire) > tolerance || wire == u16::from(u8::MAX))
        })
    }

    /// It holds a duty (Candela sends it).
    fn holds(&self) -> bool {
        matches!(self.speed, Speed::Duty { .. })
    }

    /// The duty shown: the stale one while it goes out.
    fn shown(&self) -> Option<f32> {
        match self.speed {
            Speed::Duty { .. } if self.stale => Some(STALE_DUTY),
            Speed::Duty { percent, .. } => Some(percent),
            Speed::Untouched | Speed::Hardware => None,
        }
    }
}

/// A device the receiver has heard, in the order first heard.
#[derive(Clone, Debug)]
pub struct Heard {
    pub rec: Record,
    pub at: Instant,
    missed: u32,
}

/// The last upload to a cluster: a frame, or a loop.
#[derive(Clone, Debug)]
struct Shown {
    upload: Upload,
    /// Its identity as sent: the lighting's own ([`Upload::new`]), or salted
    /// for a refresh ([`Upload::salted`]).
    effect: [u8; 4],
    /// The lighting's own identity, whatever it went out under: the cluster
    /// shows this lighting already when a new upload has it.
    content: [u8; 4],
    /// The salt of `effect` (0: none).
    salt: u8,
    /// When its last send ended.
    ended: Instant,
    /// The cluster reported running it.
    confirmed: bool,
    resends: u32,
    /// A still frame's refreshes so far (see [`Radio::refresh_at`]).
    refreshes: u32,
}

/// A device bound to this master that reports itself out of place: another
/// channel than the controller's, or a receiver slot L-Connect never hands out.
#[derive(Clone, Debug)]
struct Moved {
    /// Where it says it is.
    channel: u8,
    rx: u8,
    /// List reads in a row that said so ([`MOVED_AFTER`]).
    reads: u32,
    /// Rebinds sent, and when the next is due.
    tries: u32,
    next: Option<Instant>,
    /// [`REBIND_TRIES`] went out and it is still out of place (or there is no
    /// slot for it): one try every [`REBIND_SLOW`] from here on.
    stubborn: bool,
}

/// What a cluster got over the last [`RATE_LOG_EVERY`], for the debug log.
#[derive(Clone, Debug)]
struct Tally {
    since: Instant,
    live: u32,
    loops: u32,
    again: u32,
    refreshes: u32,
    speeds: u32,
    /// How many of those carried another speed than the one before.
    changes: u32,
    /// How many went out again because it reported another speed.
    corrected: u32,
    reads: u32,
    unreachable: u32,
    /// List reads in which it reported no fans.
    no_fans: u32,
    /// Times it reported another effect than the one it was sent.
    strayed: u32,
}

impl Tally {
    fn new(now: Instant) -> Self {
        Self {
            since: now,
            live: 0,
            loops: 0,
            again: 0,
            refreshes: 0,
            speeds: 0,
            changes: 0,
            corrected: 0,
            reads: 0,
            unreachable: 0,
            no_fans: 0,
            strayed: 0,
        }
    }

    /// The line once [`RATE_LOG_EVERY`] has passed (and a fresh start), else
    /// `None`: what reached the fans and how the lighting plays (`playback`).
    fn line(&mut self, now: Instant, playback: &Playback) -> Option<String> {
        let over = now.saturating_duration_since(self.since);
        if over < RATE_LOG_EVERY {
            return None;
        }
        let secs = over.as_secs_f64();
        let how = match playback {
            Playback::Loop { frames, fps, seamless, .. } => format!(
                "playing a {}loop of {frames} frames ({fps:.1} a second) on its own",
                if *seamless { "seamless " } else { "" }
            ),
            Playback::Live { max_fps, reason, .. } => format!(
                "live, at most {max_fps:.1} a second{}",
                reason.as_ref().map(|r| format!(" (no loop: {r})")).unwrap_or_default()
            ),
            // Not one of the fans' (the wired SL-INF hub's).
            Playback::Builtin { what, .. } => format!("running {what} on its own"),
        };
        let line = format!(
            "{:.1} live uploads a second over {secs:.0} s, {how}; {} live frames, {} loops, {} sent again, \
             {} refreshes; {} speed frames, {} of them a new speed, {} because it reported another; not reachable at \
             {} of {} device-list reads, no fans reported at {}, another effect {} times",
            f64::from(self.live) / secs,
            self.live,
            self.loops,
            self.again,
            self.refreshes,
            self.speeds,
            self.changes,
            self.corrected,
            self.unreachable,
            self.reads,
            self.no_fans,
            self.strayed,
        );
        *self = Tally::new(now);
        Some(line)
    }
}

/// Why an upload goes out (see [`Radio::send_upload`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sending {
    /// New lighting: a live frame, a loop.
    New,
    /// The last upload once more: the cluster doesn't report running it.
    Again,
    /// A still frame once more, though the cluster reports running it, under a
    /// new identity: salted with this.
    Refresh(u8),
}

/// Why a device whose lighting follows the motherboard doesn't show Candela's colours.
pub(crate) const MB_LIGHT: &str = "Its lighting follows the motherboard's ARGB header. Turn off sync in \
    L-Connect for Candela's colours to show.";

/// A Candela device: one cluster of wireless fans, or another wireless device
/// (a water block, a strip, a case's fans, a screen's ring).
#[derive(Clone, Debug)]
pub struct Cluster {
    pub mac: Mac,
    /// What it is, for logs (`"SL-INF Wireless"`).
    label: String,
    /// What it was opened as: nothing is sent to it while it reports something
    /// else (its floor and its LEDs are those of what it was).
    kind: Kind,
    /// Its layout when it was opened; uploads stop if it reports another.
    pub fans: u8,
    pub right: bool,
    /// The first fan's type code when it was opened.
    fan_type: u8,
    /// Its lighting is started (between `start` and `stop`).
    pub active: bool,
    /// The newest frame (wire order), and whether it still has to go out.
    wanted: Option<Vec<u8>>,
    pending: bool,
    shown: Option<Shown>,
    last_upload: Option<Instant>,
    /// Its fans' speed: speed frames.
    fan_speed: Drive,
    /// A water block's pump: parameter frames.
    pump_speed: Drive,
    pump: Option<WaterBlock>,
    /// Whether it could be reached at the last list read, for logging changes.
    reachable: bool,
    layout_warned: bool,
    /// List reads in a row in which it reported no fans (see [`NO_FANS_AFTER`]).
    no_fans: u32,
    /// List reads in a row in which it reported other fans than it was opened with
    /// (see [`LATE_AFTER`]).
    other_fans: u32,
    /// The speed (the wire's) its last speed frame carried.
    last_wire: Option<u16>,
    /// List reads in a row, since that frame, in which it reported another speed than
    /// its own (see [`OFF_SPEED_READS`]).
    off_speed: u32,
    /// Its recent frames, to find a repeating period.
    recorder: Recorder,
    /// The loop it plays instead of live frames, while they match it.
    locked: Option<Locked>,
    next_detect: Instant,
    /// Its latest frames with the moments they came, oldest first, to show the
    /// lighting at a slot's moment.
    recent: VecDeque<(Instant, Frame)>,
    /// When its newest frame came.
    last_frame: Option<Instant>,
    /// When that frame was last held against its loop, while the frames pause
    /// (see [`Radio::check_still`]).
    held: Option<Instant>,
    /// The engine's exact cycle of its lighting, while there is one.
    exact: Option<Cycle>,
    /// That cycle is to go up as a loop.
    exact_due: bool,
    /// Live frames in a row that matched it while it wasn't played.
    exact_matches: u8,
    /// Why its lighting isn't played as a loop, when that is known.
    no_loop: Option<String>,
    /// When its live uploads went out, over the last [`RATE_WINDOW`].
    live_sent: VecDeque<Instant>,
    /// Out of place ([`Moved`]) Candela sends it back with lian-li-linux's bind
    /// frame (the device's "Put it back" option).
    put_back: bool,
    /// The receiver slot it last reported on the controller's channel.
    home: Option<u8>,
    moved: Option<Moved>,
    /// When it was last heard.
    heard: Option<Instant>,
    tally: Tally,
}

impl Cluster {
    fn new(rec: &Record, label: String, control: Control) -> Self {
        Self {
            mac: rec.mac,
            label,
            kind: Kind::of(rec),
            fans: rec.fans,
            right: rec.right,
            fan_type: rec.fan_type(),
            active: false,
            wanted: None,
            pending: false,
            shown: None,
            last_upload: None,
            fan_speed: Drive::new(control.fans.map(f32::from)),
            pump_speed: Drive::new(control.pump.map(WaterBlock::pump_floor)),
            pump: control.pump,
            reachable: true,
            layout_warned: false,
            no_fans: 0,
            other_fans: 0,
            last_wire: None,
            off_speed: 0,
            recorder: Recorder::new(),
            locked: None,
            next_detect: Instant::now() + DETECT_EVERY,
            recent: VecDeque::new(),
            last_frame: None,
            held: None,
            exact: None,
            exact_due: false,
            exact_matches: 0,
            no_loop: None,
            live_sent: VecDeque::new(),
            put_back: true,
            home: rec.valid_address().then_some(rec.rx),
            moved: None,
            heard: Some(Instant::now()),
            tally: Tally::new(Instant::now()),
        }
    }

    /// Goes back to live frames (the newest one goes out next).
    fn unlock(&mut self, why: &str, now: Instant) {
        if self.locked.take().is_some() {
            tracing::debug!("{}: {why}; back to live frames", self.name());
            self.pending = self.wanted.is_some();
            self.next_detect = now + DETECT_EVERY;
        }
    }

    /// When its newest frame is next held against its loop (see
    /// [`Radio::check_still`]): while it plays one found in its frames, once they
    /// have paused for [`STALL`], then every slot.
    fn still_check(&self) -> Option<Instant> {
        let last = self.last_frame?;
        self.locked.as_ref().filter(|l| !l.exact)?;
        Some(self.held.map_or(last + STALL, |t| t + SLOT))
    }

    /// Its frames should be searched for a period now.
    fn wants_detection(&self, now: Instant) -> bool {
        self.active
            && !self.exact_due
            && now >= self.next_detect
            && self.recorder.is_live(now)
            && self.locked.as_ref().is_none_or(|l| l.wants_relock(now))
    }

    fn name(&self) -> String {
        format!("{} {}", self.label, mac_text(&self.mac))
    }

    /// `rec` is still what it was opened as: the same kind of device, and for a
    /// fan group the same family (all the codes of a family count as one: they
    /// share their floor and their layout; a code no family has only as itself).
    /// A group that reports no fans at the moment ([`Cluster::counts_none`]) says
    /// nothing about them: it still is what it was.
    fn same_kind(&self, rec: &Record) -> bool {
        if self.counts_none(rec) {
            return true;
        }
        match (self.kind, Kind::of(rec)) {
            (Kind::Fans(Family::Other), Kind::Fans(Family::Other)) => rec.fan_type() == self.fan_type,
            (was, is) => was == is,
        }
    }

    /// `rec` still has the LEDs it was opened with: the same kind and, where its
    /// fans carry them, as many fans with the receiver on the same side, so its
    /// frames still fit.
    fn same_fans(&self, rec: &Record) -> bool {
        self.counts_none(rec)
            || self.same_kind(rec)
                && (!self.kind.lit_by_fans() || (rec.fans, rec.right) == (self.fans, self.right))
    }

    /// `rec` reports no fans on a group opened with some: its count says nothing
    /// (see [`NO_FANS_AFTER`]), nor do the fan types and the side that go with it.
    fn counts_none(&self, rec: &Record) -> bool {
        rec.fans == 0 && self.fans > 0 && rec.kind == TYPE_FANS && matches!(self.kind, Kind::Fans(_))
    }

    /// The fans a speed frame is for: as many as `rec` reports, or as it was opened
    /// with while it reports none. An empty slot's PWM is 0, so taking "no fans" at
    /// its word would tell every fan to stop.
    fn fans_to_drive(&self, rec: &Record) -> u8 {
        if rec.fans == 0 { self.fans } else { rec.fans }
    }

    fn drive(&self, line: Line) -> &Drive {
        match line {
            Line::Fans => &self.fan_speed,
            Line::Pump => &self.pump_speed,
        }
    }

    fn drive_mut(&mut self, line: Line) -> &mut Drive {
        match line {
            Line::Fans => &mut self.fan_speed,
            Line::Pump => &mut self.pump_speed,
        }
    }

    /// `line` only goes out when it has to, as L-Connect sends it (see the module
    /// docs). The V150 gets its speed every second from L-Connect too.
    fn spares(&self, line: Line) -> bool {
        line == Line::Fans && self.kind != Kind::LancoolV150
    }

    /// `rec` reports another speed than the group's own on one of its fans.
    fn off_its_speed(&self, rec: &Record) -> bool {
        let d = &self.fan_speed;
        let Speed::Duty { wire, .. } = d.speed else {
            return false;
        };
        let wire = if d.stale { self.wire(Line::Fans, STALE_DUTY) } else { wire };
        rec.pwm
            .iter()
            .take(usize::from(self.fans_to_drive(rec)))
            .any(|pwm| u16::from(*pwm).abs_diff(wire) > PWM_TOLERANCE)
    }

    /// What goes out for `percent` on `line`: the fans' PWM byte (after their
    /// floor, and the CL's filter), the pump's timer.
    fn wire(&self, line: Line, percent: f32) -> u16 {
        match (line, self.pump) {
            (Line::Pump, Some(wb)) => wb.pump_timer(wb.pump_rpm(percent)),
            _ => {
                let floor = self.fan_speed.floor.unwrap_or(100.0) as u8;
                let pwm = protocol::pwm_for(percent, floor);
                let filtered = matches!(self.kind, Kind::Fans(f) if f.filtered());
                u16::from(if filtered { cl_filter(pwm) } else { pwm })
            }
        }
    }
}

/// Why the controller was given up.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Failure {
    Disconnected,
    Io(String),
}

/// One controller under Candela's control.
pub struct Radio<D> {
    io: D,
    /// For logs: `"L-Wireless SYNC (usb 1-4)"`.
    name: String,
    master: Option<Mac>,
    channel: u8,
    tx_firmware: Option<u16>,
    table: Vec<Heard>,
    pages: u8,
    /// The last RF frame: its target, command and when it went out.
    pacer: Option<(Mac, u8, Instant)>,
    next_query: Option<Instant>,
    next_list: Option<Instant>,
    /// When the device list was last read.
    listed: Option<Instant>,
    next_clock: Option<Instant>,
    last_upload: Option<Instant>,
    /// No upload before this but to this cluster (after its loop).
    quiet: Option<(usize, Instant)>,
    /// The grid uploads go out on, while any cluster's lighting is started.
    slots: Option<Slots>,
    clusters: Vec<Cluster>,
    /// Failures in a row, of the transmitter and of the receiver.
    errors: [u32; 2],
    failed: Option<Failure>,
    /// Told what the radio drives.
    pub reach: &'static Reach,
    /// A cluster was started since the controller was opened.
    used: bool,
    /// The devices it could have lit when it was opened, whether or not they got a
    /// cluster; `None` while it is being opened.
    opened_with: Option<Vec<Mac>>,
    /// Devices it could light heard since, without a cluster: list reads in a row.
    late: Vec<(Mac, u32)>,
    /// The devices it was given up for, so it is opened anew: once each.
    reopened_for: Vec<Mac>,
}

/// The most common valid channel among `records`, preferring L-Connect's default
/// on a tie, then the lowest.
fn majority_channel<'a>(records: impl Iterator<Item = &'a Record>) -> Option<u8> {
    let mut counts = [0usize; 40];
    for r in records.filter(|r| r.valid_address()) {
        counts[usize::from(r.channel)] += 1;
    }
    let best = *counts.iter().max()?;
    if best == 0 {
        return None;
    }
    if counts[usize::from(DEFAULT_CHANNEL)] == best {
        return Some(DEFAULT_CHANNEL);
    }
    counts.iter().position(|&c| c == best).map(|c| c as u8)
}

impl<D: Dongles> Radio<D> {
    pub fn new(io: D, name: impl Into<String>) -> Self {
        Self {
            io,
            name: name.into(),
            master: None,
            channel: DEFAULT_CHANNEL,
            tx_firmware: None,
            table: Vec::new(),
            pages: 1,
            pacer: None,
            next_query: None,
            next_list: None,
            listed: None,
            next_clock: None,
            last_upload: None,
            quiet: None,
            slots: None,
            clusters: Vec::new(),
            errors: [0; 2],
            failed: None,
            reach: &REACH,
            opened_with: None,
            late: Vec::new(),
            reopened_for: Vec::new(),
            used: false,
        }
    }

    pub fn master(&self) -> Option<Mac> {
        self.master
    }

    pub fn channel(&self) -> u8 {
        self.channel
    }

    #[cfg(test)]
    pub fn tx_firmware(&self) -> Option<u16> {
        self.tx_firmware
    }

    /// Every device heard, in the order first heard.
    pub fn table(&self) -> &[Heard] {
        &self.table
    }

    /// Finds the master and the devices bound to it, sending nothing but the
    /// master query (which also sets the transmitter's working channel) and
    /// device-list reads:
    /// 1. the list first, which needs no master: the channel its bound devices
    ///    report is where their master works, so the first query doesn't move the
    ///    transmitter off it (L-Connect and lian-li-linux start on channel 8,
    ///    the fallback when nothing is heard yet);
    /// 2. the master query, up to three times;
    /// 3. the list until two reads agree;
    /// 4. the channel of the devices bound to this master, if another, sent with
    ///    one more query.
    pub fn connect(&mut self) -> DeviceResult<()> {
        let now = Instant::now();
        let first = self.read_list().ok();
        if let Some(list) = &first {
            self.update_table(list, now);
        }
        self.channel = majority_channel(
            self.table
                .iter()
                .map(|h| &h.rec)
                .filter(|r| r.master != [0; 6]),
        )
        .unwrap_or(DEFAULT_CHANNEL);
        let mut reply: Option<MasterReply> = None;
        let mut last_err = None;
        for _ in 0..3 {
            match self.query_master(CONNECT_QUERY_TIMEOUT) {
                Ok(Some(r)) => {
                    reply = Some(r);
                    break;
                }
                Ok(None) => {}
                Err(e) => last_err = Some(e),
            }
        }
        let Some(reply) = reply else {
            return Err(last_err.unwrap_or_else(|| {
                DeviceError::Protocol("the transmitter doesn't answer the master query".into())
            }));
        };
        self.master = Some(reply.mac);
        self.tx_firmware = Some(reply.firmware);
        let mut seen: Option<Vec<Mac>> = first.map(|l| l.records.iter().map(|r| r.mac).collect());
        let mut list_err = None;
        for _ in 0..SETTLE_READS {
            self.io.pause(SETTLE_PAUSE);
            let list = match self.read_list() {
                Ok(list) => list,
                Err(e) => {
                    list_err = Some(e);
                    continue;
                }
            };
            self.update_table(&list, Instant::now());
            let macs: Vec<Mac> = list.records.iter().map(|r| r.mac).collect();
            if seen.as_ref() == Some(&macs) {
                break;
            }
            seen = Some(macs);
        }
        if seen.is_none()
            && let Some(e) = list_err
        {
            return Err(e);
        }
        let ours = majority_channel(
            self.table
                .iter()
                .map(|h| &h.rec)
                .filter(|r| r.bound_to(&reply.mac)),
        );
        if let Some(channel) = ours
            && channel != self.channel
        {
            tracing::info!(
                "{}: the devices bound to {} are on channel {channel}; working there",
                self.name,
                mac_text(&reply.mac)
            );
            self.channel = channel;
            if self.query_master(CONNECT_QUERY_TIMEOUT)?.is_none() {
                tracing::debug!(
                    "{}: no reply to the master query on channel {channel}",
                    self.name
                );
            }
        }
        self.opened_with = Some(
            self.table
                .iter()
                .filter(|h| self.lightable(&h.rec))
                .map(|h| h.rec.mac)
                .collect(),
        );
        tracing::info!(
            "{}: master {} on channel {}, transmitter firmware {:#06x}, {} device(s) heard",
            self.name,
            mac_text(&reply.mac),
            self.channel,
            reply.firmware,
            self.table.len()
        );
        Ok(())
    }

    /// Adds a Candela device for the device `rec`, named `label` in logs, with
    /// what Candela may set on it (`control`): without fans or a pump there, no
    /// speed or parameter frame ever goes to it.
    pub fn add_cluster(&mut self, rec: &Record, label: impl Into<String>, control: Control) -> usize {
        self.clusters.push(Cluster::new(rec, label.into(), control));
        self.clusters.len() - 1
    }

    /// Whether the cluster is sent back when it reports itself out of place
    /// (see [`Radio::put_back`]).
    pub fn set_put_back(&mut self, idx: usize, on: bool) {
        self.clusters[idx].put_back = on;
    }

    /// What the user should know about the cluster now, if anything: out of
    /// place (and what Candela does about it), not heard, bound to another
    /// controller, or reporting other fans than it was opened with.
    pub fn warning(&self, idx: usize, now: Instant) -> Option<String> {
        let c = &self.clusters[idx];
        if let Some(m) = c.moved.as_ref().filter(|m| m.reads >= MOVED_AFTER) {
            let what = format!(
                "Bound to this controller, but it reports channel {} and receiver slot {} (the controller is on \
                 channel {}, and slots go from 1 to 13), so nothing reaches it.",
                m.channel, m.rx, self.channel
            );
            let doing = if !c.put_back {
                "Turn on \"Put it back\" in its settings, or open L-Connect once and quit it again.".to_string()
            } else if m.stubborn {
                format!(
                    "{}Candela keeps trying to bring it back, without success so far. Shut the PC down fully for a \
                     minute (switch the power supply off), or open L-Connect once and quit it again.",
                    if c.fan_speed.floor.is_some() { "Check that its fans turn. " } else { "" }
                )
            } else {
                format!(
                    "Candela is sending it back to channel {}, as L-Connect would (try {} of {REBIND_TRIES}).",
                    self.channel,
                    m.tries.max(1)
                )
            };
            return Some(format!("{what} {doing}"));
        }
        // The same words while it stays quiet (no running count of seconds): the
        // service logs a warning each time it changes.
        let quiet = || {
            format!(
                "Not heard for more than {} s: out of the receiver's range, without power, or no longer paired. \
                 Nothing is sent to it meanwhile; it gets its lighting and speed back as soon as it is heard again.",
                FRESH.as_secs()
            )
        };
        let master = self.master?;
        let Some(h) = self.table.iter().find(|h| h.rec.mac == c.mac) else {
            return Some(quiet());
        };
        if now.saturating_duration_since(h.at) > FRESH {
            return Some(quiet());
        }
        if !h.rec.bound_to(&master) {
            let whose = if h.rec.master == [0; 6] {
                "no controller".to_string()
            } else {
                format!("another controller ({})", mac_text(&h.rec.master))
            };
            return Some(format!(
                "It now reports {whose} as its master, not this one ({}): nothing is sent to it. Bind it to this \
                 controller again in L-Connect.",
                mac_text(&master)
            ));
        }
        if c.no_fans >= NO_FANS_AFTER {
            return Some(format!(
                "Its receiver reports no fans (it had {}). Check that they turn, and the plug between the fans and \
                 the receiver. Candela goes on sending them their speed.",
                c.fans
            ));
        }
        if !c.same_fans(&h.rec) {
            return Some(format!(
                "It now reports {} fan(s) of type {} with the receiver on the {}: its lighting stopped. Candela \
                 opens the controller again by itself to light them as they are now, at most once in ten \
                 minutes; Reconnect does it at once.",
                h.rec.fans,
                h.rec.fan_type(),
                if h.rec.right { "right" } else { "left" }
            ));
        }
        // As its newest record says, so the warning goes once sync is off.
        h.rec.mb_light.then(|| MB_LIGHT.to_string())
    }

    /// `rec` is bound to this controller and of a kind that opening it lights (as
    /// the opener decides: a known kind, and fans only as a group of one to four).
    fn lightable(&self, rec: &Record) -> bool {
        self.master.is_some_and(|m| rec.bound_to(&m))
            && match Kind::of(rec) {
                Kind::Unknown(_) => false,
                Kind::Fans(_) => rec.is_fan_group(),
                _ => true,
            }
    }

    /// Devices heard late: one bound to this controller that it could light but has
    /// no cluster for (it wasn't heard, or not as such, when the controller was
    /// opened), or a started cluster that reports other fans than it was opened with,
    /// for [`LATE_AFTER`] list reads in a row, gives the controller up as lost, so
    /// the service opens it anew and takes the device in as it is now. Once per
    /// device, and at most once in [`super::reach::REOPEN_EVERY`] by itself
    /// ([`Reach::may_reopen`]); until then it waits. Left out: clusters not started
    /// (turned off in Candela), devices of a kind it doesn't light, and those it
    /// could have lit when it was opened but didn't (no layout fits them): opening
    /// it anew wouldn't light them either.
    fn check_late(&mut self, now: Instant) {
        let Some(opened_with) = &self.opened_with else {
            return;
        };
        let mut heard_late = Vec::new();
        let mut due: Vec<(Mac, String)> = Vec::new();
        for h in self.table.iter().filter(|h| h.missed == 0 && self.lightable(&h.rec)) {
            let mac = h.rec.mac;
            if opened_with.contains(&mac) || self.clusters.iter().any(|c| c.mac == mac) {
                continue;
            }
            let reads = self.late.iter().find(|l| l.0 == mac).map_or(0, |l| l.1) + 1;
            heard_late.push((mac, reads));
            if reads >= LATE_AFTER {
                let what = format!("{} {}", Kind::of(&h.rec).name(), mac_text(&mac));
                due.push((mac, format!("{what} is bound to it but was heard only after it was opened")));
            }
        }
        self.late = heard_late;
        for idx in 0..self.clusters.len() {
            let heard = self
                .table
                .iter()
                .find(|h| h.rec.mac == self.clusters[idx].mac && h.missed == 0)
                .map(|h| h.rec.clone());
            let other = heard.as_ref().is_some_and(|r| {
                self.clusters[idx].active && self.lightable(r) && !self.clusters[idx].same_fans(r)
            });
            let c = &mut self.clusters[idx];
            match &heard {
                Some(_) if other => c.other_fans += 1,
                Some(_) => c.other_fans = 0,
                // Not heard this time: says nothing either way.
                None => {}
            }
            if c.other_fans >= LATE_AFTER {
                due.push((c.mac, format!("{} reports other fans than it was opened with", c.name())));
            }
        }
        due.retain(|d| !self.reopened_for.contains(&d.0));
        let Some((mac, why)) = due.into_iter().next() else {
            return;
        };
        if self.failed.is_some() || !self.reach.may_reopen(now) {
            return;
        }
        tracing::warn!("{}: {why}; opening the controller again to light it", self.name);
        self.reopened_for.push(mac);
        self.failed = Some(Failure::Disconnected);
    }

    /// The controller can't be used any more.
    pub fn failure(&self) -> Option<DeviceError> {
        self.failed.as_ref().map(|f| match f {
            Failure::Disconnected => DeviceError::Disconnected,
            Failure::Io(e) => DeviceError::Io(e.clone()),
        })
    }

    /// Gives the controller up: every cluster's next call fails with `why`, so
    /// its device worker reopens it.
    pub fn give_up(&mut self, why: impl Into<String>) {
        if self.failed.is_none() {
            self.failed = Some(Failure::Io(why.into()));
        }
    }

    pub fn start(&mut self, idx: usize) {
        self.used = true;
        self.clusters[idx].active = true;
        self.reach.driven(self.clusters[idx].mac, Instant::now());
        // Not before: a look for devices opens the controller also when its devices are
        // turned off in Candela, and until one starts nothing is driven by it.
        self.reach.elsewhere(false);
    }

    /// The last device is gone, and the dongles are about to close: another program may
    /// use the controller then, if Candela did. It isn't left to one when it failed
    /// (unplugged), nor when nothing was ever started: its devices are turned off in
    /// Candela, which leaves the fans to their own USB cable.
    pub fn let_go(&self) {
        self.reach.elsewhere(self.used && self.failed.is_none());
    }

    /// Stops the cluster's lighting: nothing more is uploaded to it. The device
    /// keeps showing the last frame.
    pub fn stop(&mut self, idx: usize) {
        let c = &mut self.clusters[idx];
        self.reach.stopped(&c.mac);
        c.active = false;
        c.wanted = None;
        c.pending = false;
        c.recorder = Recorder::new();
        c.locked = None;
        c.recent.clear();
        c.last_frame = None;
        c.held = None;
        c.exact = None;
        c.exact_due = false;
        c.exact_matches = 0;
        c.no_loop = None;
        c.live_sent.clear();
    }

    /// The cluster's newest frame (wire order), shown from now on.
    #[cfg(test)]
    pub fn set_frame(&mut self, idx: usize, raw: Vec<u8>) {
        self.set_frame_at(idx, raw, Instant::now());
    }

    /// The cluster's frame shown from `at` on: recorded, and uploaded unless the
    /// loop the cluster plays shows it already.
    pub fn set_frame_at(&mut self, idx: usize, raw: Vec<u8>, at: Instant) {
        let c = &mut self.clusters[idx];
        let frame: Frame = raw.as_slice().into();
        c.recorder.push(at, frame.clone());
        if c.recent.len() >= RECENT_FRAMES {
            c.recent.pop_front();
        }
        c.recent.push_back((at, frame));
        c.last_frame = Some(c.last_frame.map_or(at, |t| t.max(at)));
        c.held = None;
        let verdict = c.locked.as_mut().map(|l| l.observe(at, &raw));
        // The engine's cycle, not played (a flash broke it): again once the
        // lighting follows it again.
        if c.locked.is_none() && !c.exact_due && let Some(exact) = c.exact.as_ref().filter(|e| !e.seamless) {
            c.exact_matches = if exact.distance(at, &raw) <= exact.tolerance { c.exact_matches.saturating_add(1) } else { 0 };
            if c.exact_matches >= EXACT_MATCHES {
                c.exact_due = true;
                c.exact_matches = 0;
            }
        }
        c.wanted = Some(raw);
        match verdict {
            Some(Verdict::Broken) => c.unlock("the lighting stopped matching its loop", at),
            Some(Verdict::Holding | Verdict::Drifting) => {}
            None => c.pending = true,
        }
    }

    /// Whether the cluster plays a loop now.
    #[cfg(test)]
    pub fn looping(&self, idx: usize) -> bool {
        self.clusters[idx].locked.is_some()
    }

    /// The engine's cycle of the cluster's lighting (frames in wire order), exact
    /// or seamless, to go up as a loop at the next chance unless the fans play it
    /// already; or why there is none, for [`Radio::playback`]. The live frames
    /// keep checking an exact loop as before, and the search of the live frames
    /// for a period goes on meanwhile (it finds what the engine can't foresee). A
    /// seamless loop plays until the engine offers something else.
    pub fn offer_cycle(&mut self, idx: usize, offer: Result<Cycle, String>, now: Instant) {
        let c = &mut self.clusters[idx];
        c.exact_matches = 0;
        match offer {
            Ok(cycle) => {
                let playing = c.locked.as_ref().is_some_and(|l| {
                    l.exact && if cycle.seamless { l.cycle.seamless && live_loop::same_frames(&l.cycle.frames, &cycle.frames) } else { l.cycle.same_as(&cycle) }
                });
                c.exact_due = !playing;
                c.exact = Some(cycle);
                c.no_loop = None;
            }
            Err(why) => {
                if c.locked.as_ref().is_some_and(|l| l.exact) {
                    c.unlock(&why, now);
                }
                c.exact = None;
                c.exact_due = false;
                c.no_loop = Some(why);
            }
        }
    }

    /// How the cluster shows its lighting now: as a loop, or live, at the rate its
    /// turns on the slot grid give it, and why.
    pub fn playback(&self, idx: usize, now: Instant) -> Playback {
        let c = &self.clusters[idx];
        if let Some(l) = &c.locked {
            let period_s = l.cycle.period.as_secs_f32();
            return Playback::Loop {
                frames: l.frames,
                period_s,
                fps: l.frames as f32 / period_s.max(0.001),
                seamless: l.cycle.seamless,
            };
        }
        let streaming = self.streaming(now);
        let live = streaming.len() + usize::from(!streaming.contains(&idx));
        let sent = c.live_sent.iter().filter(|t| now.saturating_duration_since(**t) <= RATE_WINDOW).count();
        let reason = if c.exact_due {
            Some("a loop of it is about to go up to the fans".to_string())
        } else {
            c.no_loop.clone()
        };
        Playback::Live {
            fps: sent as f32 / RATE_WINDOW.as_secs_f32(),
            max_fps: pacing::cluster_rate(live),
            reason,
        }
    }

    /// Sets the cluster's fans' speed: another duty goes out at once (when the
    /// cluster can be reached), one within [`PWM_TOLERANCE`] of the last not at all.
    /// `Hardware` stops the sending, and so does `Release` once the duty is out;
    /// until then it fails, and the radio goes on trying.
    pub fn set_speed(&mut self, idx: usize, set: FanSet, now: Instant) -> DeviceResult<()> {
        self.set_line(idx, Line::Fans, set, now)
    }

    /// Sets a water block's pump, as [`Radio::set_speed`] its fans.
    pub fn set_pump(&mut self, idx: usize, set: FanSet, now: Instant) -> DeviceResult<()> {
        self.set_line(idx, Line::Pump, set, now)
    }

    fn set_line(&mut self, idx: usize, line: Line, set: FanSet, now: Instant) -> DeviceResult<()> {
        let c = &mut self.clusters[idx];
        let Some(floor) = c.drive(line).floor else {
            return match set {
                FanSet::Duty(_) => Err(DeviceError::Unsupported(format!(
                    "{}: no {} control (its lowest safe speed is not known)",
                    c.name(),
                    if line == Line::Pump { "pump" } else { "speed" }
                ))),
                // Handing back and releasing send nothing either way.
                FanSet::Hardware | FanSet::Release => Ok(()),
            };
        };
        match set {
            FanSet::Duty(d) => {
                let percent = if d.is_nan() { 100.0 } else { d.clamp(floor, 100.0) };
                let wire = c.wire(line, percent);
                let name = c.name();
                let tolerance = if c.spares(line) { PWM_TOLERANCE } else { 0 };
                let drive = c.drive_mut(line);
                // Fresh again after the safe duty went out: the service's duty at once.
                let new = !matches!(drive.speed, Speed::Duty { wire: w, .. } if w == wire);
                if drive.stale || new && drive.moves_to(wire, tolerance) {
                    drive.dirty = true;
                    drive.sent = None;
                }
                if drive.stale {
                    tracing::info!("{name}: fan control is back; its speed again");
                    drive.stale = false;
                }
                drive.speed = Speed::Duty { wire, percent };
                drive.set = Some(now);
                drive.leaving = false;
                if drive.dirty && self.line_due(idx, line, now) {
                    let r = self.send_line(idx, line, now);
                    if matches!(r, Err(DeviceError::Disconnected)) {
                        tracing::warn!("{}: a dongle was unplugged", self.name);
                        self.failed = Some(Failure::Disconnected);
                    }
                    return r;
                }
            }
            FanSet::Hardware => {
                let drive = c.drive_mut(line);
                *drive = Drive::new(drive.floor);
                drive.speed = Speed::Hardware;
            }
            FanSet::Release => {
                let drive = c.drive_mut(line);
                if drive.holds() && self.failed.is_none() {
                    drive.leaving = true;
                    let dirty = drive.dirty;
                    if self.line_live(idx, line, now) {
                        return self.leave_line(idx, line, now);
                    }
                    if dirty {
                        return Err(DeviceError::Io(
                            "it isn't heard, so the speed to leave it at hasn't gone out yet".into(),
                        ));
                    }
                }
                let drive = self.clusters[idx].drive_mut(line);
                *drive = Drive::new(drive.floor);
            }
        }
        Ok(())
    }

    /// Sends `line`'s speed for the last time and lets go of it.
    fn leave_line(&mut self, idx: usize, line: Line, now: Instant) -> DeviceResult<()> {
        for k in 0..LAST_SENDS {
            if k > 0 {
                self.io.pause(LAST_GAP);
            }
            self.send_line(idx, line, now)?;
        }
        let drive = self.clusters[idx].drive_mut(line);
        *drive = Drive::new(drive.floor);
        Ok(())
    }

    /// Speeds the service hasn't set for [`STALE_AFTER`] go to [`STALE_DUTY`] at
    /// once (and stay there until it sets one again).
    fn check_stale(&mut self, now: Instant) {
        for c in &mut self.clusters {
            let name = c.name();
            for line in [Line::Fans, Line::Pump] {
                let drive = c.drive_mut(line);
                let stale = drive.holds()
                    && !drive.leaving
                    && drive.set.is_some_and(|t| now.saturating_duration_since(t) >= STALE_AFTER);
                if stale && !drive.stale {
                    tracing::warn!(
                        "{name}: fan control hasn't set its {} for {} s; running it at {STALE_DUTY} % until it does",
                        if line == Line::Pump { "pump" } else { "speed" },
                        STALE_AFTER.as_secs()
                    );
                    drive.stale = true;
                    drive.dirty = true;
                    drive.sent = None;
                }
            }
        }
    }

    /// The cluster's latest record while it is fresh.
    fn fresh(&self, idx: usize, now: Instant) -> Option<&Record> {
        let mac = self.clusters[idx].mac;
        self.table
            .iter()
            .find(|h| h.rec.mac == mac && now.saturating_duration_since(h.at) <= FRESH)
            .map(|h| &h.rec)
    }

    /// The cluster's fans' speed (the slowest fitted fan's, so that one that
    /// stands still shows) while its record is fresh, and the duty Candela set.
    pub fn reading(&self, idx: usize, now: Instant) -> (Option<u32>, Option<f32>) {
        let rpm = self.fresh(idx, now).map(|r| u32::from(r.slowest_fan()));
        (rpm, self.clusters[idx].fan_speed.shown())
    }

    /// A water block's pump speed (its fourth slot) while its record is fresh,
    /// and the duty Candela set.
    pub fn pump_reading(&self, idx: usize, now: Instant) -> (Option<u32>, Option<f32>) {
        let rpm = self.fresh(idx, now).map(|r| u32::from(r.rpm[3]));
        (rpm, self.clusters[idx].pump_speed.shown())
    }

    /// A water block's coolant temperature, °C, while its record is fresh.
    pub fn coolant(&self, idx: usize, now: Instant) -> Option<u8> {
        self.fresh(idx, now).and_then(Record::coolant)
    }

    /// Something is to go out: a cluster's lighting is started, or a speed held.
    fn busy(&self) -> bool {
        self.clusters
            .iter()
            .any(|c| c.active || c.fan_speed.holds() || c.pump_speed.holds())
    }

    /// Does what is due at `now` and returns when to come back. Idle (no I/O at
    /// all) while no cluster's lighting is started and no speed is held.
    pub fn service(&mut self, now: Instant) -> Instant {
        if self.failed.is_some() || !self.busy() {
            self.next_query = None;
            self.next_list = None;
            self.next_clock = None;
            return now + Duration::from_secs(3600);
        }
        if self.next_query.is_none_or(|t| now >= t) {
            self.next_query = Some(now + QUERY_EVERY);
            let r = self.periodic_query();
            self.note(Dongle::Tx, r);
        }
        if self.next_list.is_none_or(|t| now >= t) {
            self.next_list = Some(now + LIST_EVERY);
            self.listed = Some(now);
            let r = self.read_list().map(|list| self.update_table(&list, now));
            self.note(Dongle::Rx, r);
        }
        if self.next_clock.is_none_or(|t| now >= t) {
            self.next_clock = Some(now + CLOCK_EVERY);
            let r = self.send_clock();
            self.note(Dongle::Tx, r);
        }
        for idx in 0..self.clusters.len() {
            if self.put_back_due(idx, now) {
                let r = self.put_back(idx, now);
                self.note(Dongle::Tx, r);
            }
        }
        self.log_rates(now);
        self.check_stale(now);
        self.check_still(now);
        for idx in 0..self.clusters.len() {
            for line in [Line::Fans, Line::Pump] {
                if self.line_due(idx, line, now) {
                    let r = if self.clusters[idx].drive(line).leaving {
                        self.leave_line(idx, line, now)
                    } else {
                        self.send_line(idx, line, now)
                    };
                    self.note(Dongle::Tx, r);
                }
            }
        }
        if let Some((k, at, live)) = self.due_slot(now) {
            // A slot nothing needed says nothing about the dongles.
            match self.use_slot(k, at, &live, now) {
                Ok(false) => {}
                r => self.note(Dongle::Tx, r.map(|_| ())),
            }
        }
        self.next_wake(now)
    }

    /// A loop found in the live frames plays while they follow it. The frames
    /// pause while the lighting stands still (an unchanged frame isn't handed over
    /// again), so once they have paused for [`STALL`], the last one is held
    /// against the loop every slot as if it came again: lighting that rests every
    /// lap as its loop does (a blink's dark half) keeps the loop, and lighting
    /// that stopped ends it as soon as the loop moves on, and its frame goes out.
    /// The engine ends its own cycles itself.
    fn check_still(&mut self, now: Instant) {
        for c in &mut self.clusters {
            if c.still_check().is_none_or(|t| now < t) {
                continue;
            }
            c.held = Some(now);
            let (Some(l), Some((_, frame))) = (c.locked.as_mut(), c.recent.back()) else {
                continue;
            };
            if l.observe(now, frame) == Verdict::Broken {
                c.unlock("the lighting stands still", now);
            }
        }
    }

    /// The clusters streaming live frames, in order: lit, not playing a loop, and
    /// given a frame lately (or one still to go out).
    fn streaming(&self, now: Instant) -> Vec<usize> {
        (0..self.clusters.len())
            .filter(|&i| {
                let c = &self.clusters[i];
                c.active
                    && c.locked.is_none()
                    && (c.pending || c.last_frame.is_some_and(|t| now.saturating_duration_since(t) <= STREAMING))
            })
            .collect()
    }

    /// The slot due now, if one is: its number, its moment, and the clusters
    /// streaming (whose turns the grid gives). A new grid starts whenever as many
    /// clusters stream as before no more.
    fn due_slot(&mut self, now: Instant) -> Option<(u64, Instant, Vec<usize>)> {
        if !self.clusters.iter().any(|c| c.active) {
            self.slots = None;
            return None;
        }
        let live = self.streaming(now);
        if self.slots.as_ref().is_none_or(|s| s.live() != live.len()) {
            let start = self.last_upload.map_or(now, |t| now.max(t + UPLOAD_SPACING));
            self.slots = Some(Slots::new(start, live.len()));
        }
        let slots = self.slots.as_mut()?;
        let (k, at) = slots.due(now)?;
        slots.done(k);
        Some((k, at, live))
    }

    /// Uses slot `k` (at `at`): a loop to upload goes first, then an upload the
    /// cluster doesn't report yet, sent again (live frames come again anyway, a
    /// lost loop or still frame wouldn't), then a still frame's refresh that has
    /// waited [`REFRESH_YIELD`] for a turn, then the live frame of the streaming
    /// cluster whose turn it is, then the first frame of a cluster not streaming
    /// yet, then a still frame's refresh. In the quiet after a loop, only that
    /// loop again. Slot times stand for the uploads' times, so a radio that looks
    /// in a little late keeps the pace. Whether anything went out.
    fn use_slot(&mut self, k: u64, at: Instant, live: &[usize], now: Instant) -> DeviceResult<bool> {
        if self.last_upload.is_some_and(|t| at < t + UPLOAD_SPACING) {
            return Ok(false);
        }
        let quiet = self.quiet.filter(|q| now < q.1).map(|q| q.0);
        if quiet.is_none()
            && let Some(idx) = self.lock_candidate(now)
            && self.try_lock(idx, now)?
        {
            return Ok(true);
        }
        if self.send_again(quiet, at, now)? {
            return Ok(true);
        }
        if quiet.is_some() {
            return Ok(false);
        }
        if self.refresh(at, REFRESH_YIELD)? {
            return Ok(true);
        }
        let owner = self.slots.as_ref().and_then(|s| s.owner(k)).and_then(|i| live.get(i).copied());
        let newcomer = || {
            (0..self.clusters.len())
                .filter(|i| !live.contains(i) && self.wants_live(*i, at))
                .min_by_key(|&i| self.clusters[i].last_upload)
        };
        if let Some(idx) = owner.filter(|&i| self.wants_live(i, at)).or_else(newcomer) {
            // A cluster that shows that frame already leaves the slot to one sent again.
            return Ok(self.upload_live(idx, at)? || self.send_again(None, at, now)? || self.refresh(at, Duration::ZERO)?);
        }
        self.refresh(at, Duration::ZERO)
    }

    /// Refreshes a still frame that has been due at `at` for at least `waited`,
    /// if one has: the cluster's last upload once more, salted anew
    /// ([`Upload::salted`]) so the cluster takes it whatever it reports running.
    /// Whether one went out.
    fn refresh(&mut self, at: Instant, waited: Duration) -> DeviceResult<bool> {
        let due = (0..self.clusters.len())
            .filter(|&i| self.refresh_at(i, at).is_some_and(|t| at >= t + waited))
            .min_by_key(|&i| self.clusters[i].last_upload);
        let Some(idx) = due else {
            return Ok(false);
        };
        let Some(s) = self.clusters[idx].shown.as_ref() else {
            return Ok(false);
        };
        let salt = s.salt.wrapping_add(1).max(1);
        let up = s.upload.salted(salt);
        self.send_upload(idx, up, Sending::Refresh(salt), at).map(|()| true)
    }

    /// When the cluster's still frame is next due to go out again though the
    /// cluster reports running it, if it is one: a single-frame upload,
    /// confirmed, the cluster's lighting started, not playing (or about to play)
    /// a loop, no live frame to go out, and no new frame for [`STALL`]. A frame
    /// partly lost on the air can still be reported as running (the descriptor
    /// came through, with the identity, but a data chunk didn't), and then the
    /// fans show wrong or partial colours that nothing new would put right while
    /// the lighting stands still. So it goes out again [`REFRESH_FIRST`] after its
    /// last send ended, then [`REFRESH_SECOND`] after that, then every
    /// [`REFRESH_EVERY`]; each under a new identity, so the cluster can't take it
    /// for what it runs already, and each confirmed by that identity (until it
    /// is, the cluster gets it again as any upload it doesn't report). Only on
    /// the cluster's live turns: [`FRAME_GAP`] after its last upload, and while
    /// it can be reached and still has the LEDs it was opened with.
    fn refresh_at(&self, idx: usize, at: Instant) -> Option<Instant> {
        let c = &self.clusters[idx];
        let s = c.shown.as_ref().filter(|s| s.confirmed && s.upload.frame_count == 1)?;
        if !c.active || c.pending || c.locked.is_some() || c.exact_due {
            return None;
        }
        let wait = match s.refreshes {
            0 => REFRESH_FIRST,
            1 => REFRESH_SECOND,
            _ => REFRESH_EVERY,
        };
        let due = (c.last_frame? + STALL).max(s.ended + wait);
        let due = c.last_upload.map_or(due, |t| due.max(t + FRAME_GAP));
        self.target(idx, at).is_some_and(|rec| c.same_fans(rec)).then_some(due)
    }

    /// Sends an upload again that a cluster doesn't report yet, if one is due at
    /// `at` (in the quiet after a loop, only that loop: `quiet`). The device list
    /// is read first, unless it was since that upload last went out: the fans may
    /// report it by now (a failed read is the regular read's to count). Whether
    /// one went out.
    fn send_again(&mut self, quiet: Option<usize>, at: Instant, now: Instant) -> DeviceResult<bool> {
        let due = |radio: &Self| {
            (0..radio.clusters.len())
                .filter(|&i| quiet.is_none_or(|q| q == i) && radio.resend_due(i, at))
                .min_by_key(|&i| radio.clusters[i].last_upload)
        };
        if let Some(idx) = due(self)
            && let Some(ended) = self.clusters[idx].shown.as_ref().map(|s| s.ended)
            && self.listed.is_none_or(|t| t < ended)
        {
            self.listed = Some(now);
            if let Ok(list) = self.read_list() {
                self.update_table(&list, now);
            }
        }
        let Some(idx) = due(self) else {
            return Ok(false);
        };
        let Some(up) = self.clusters[idx].shown.as_ref().map(|s| s.upload.clone()) else {
            return Ok(false);
        };
        self.send_upload(idx, up, Sending::Again, at).map(|()| true)
    }

    /// The cluster has a live frame to go out at `at`, and may get it.
    fn wants_live(&self, idx: usize, at: Instant) -> bool {
        let c = &self.clusters[idx];
        c.active
            && c.pending
            && c.locked.is_none()
            && c.wanted.is_some()
            && c.last_upload.is_none_or(|t| at >= t + FRAME_GAP)
            && self.target(idx, at).is_some_and(|rec| c.same_fans(rec))
    }

    /// The cluster's last upload is due to go out again at `at`: it doesn't report
    /// running it (120 ms after a send ends, twice; then a still frame every
    /// second, five times, then every 5 s; a loop after 1.5 s, three times, then
    /// every 10 s).
    fn resend_due(&self, idx: usize, at: Instant) -> bool {
        let c = &self.clusters[idx];
        let Some(s) = c.shown.as_ref().filter(|s| !s.confirmed) else {
            return false;
        };
        let still = s.upload.frame_count == 1;
        let wait = if s.resends < QUICK_REPEATS {
            REPEAT_GAP
        } else if still && s.resends < QUICK_REPEATS + STILL_RESENDS {
            STILL_RESEND
        } else if still {
            REFRESH_EVERY
        } else if s.resends < QUICK_REPEATS + MAX_RESENDS {
            RESEND_AFTER
        } else {
            RESEND_BACKOFF
        };
        c.active
            && !(c.pending && c.locked.is_none())
            && at >= s.ended + wait
            && c.last_upload.is_none_or(|t| at >= t + FRAME_GAP)
            && self.target(idx, at).is_some_and(|rec| c.same_fans(rec))
    }

    /// Uploads the cluster's lighting as it was at slot time `at` (less
    /// [`LIVE_LAG`]), unless the cluster shows that already. It stays due while a
    /// newer frame came after that moment. Whether it tried.
    fn upload_live(&mut self, idx: usize, at: Instant) -> DeviceResult<bool> {
        let c = &mut self.clusters[idx];
        let moment = at.checked_sub(LIVE_LAG).unwrap_or(at);
        let newer = c.last_frame.is_some_and(|t| t > moment);
        let Some(raw) = live_loop::frame_at(&c.recent, moment).or_else(|| c.wanted.clone()) else {
            c.pending = false;
            return Ok(false);
        };
        let up = match Upload::new(&raw) {
            Ok(up) => up,
            Err(e) => {
                tracing::warn!("{}: {e}", c.name());
                c.pending = false;
                return Ok(false);
            }
        };
        if c.shown.as_ref().is_some_and(|s| s.content == up.effect) {
            c.pending = newer;
            return Ok(false);
        }
        let r = self.send_upload(idx, up, Sending::New, at);
        self.clusters[idx].pending = newer || r.is_err();
        r.map(|()| true)
    }

    /// A cluster with a loop to upload now: the engine's cycle first, then one
    /// whose frames are due to be searched for a period.
    fn lock_candidate(&self, now: Instant) -> Option<usize> {
        let ready = |i: usize| self.target(i, now).is_some_and(|rec| self.clusters[i].same_fans(rec));
        (0..self.clusters.len())
            .find(|&i| self.clusters[i].active && self.clusters[i].exact_due && ready(i))
            .or_else(|| (0..self.clusters.len()).find(|&i| self.clusters[i].wants_detection(now) && ready(i)))
    }

    /// Uploads a loop to the cluster, in step with the master's clock: the
    /// engine's exact cycle when one is due (or, when the loop drifted from the
    /// live frames, the same cycle started again where they stand), otherwise one
    /// period of its recent frames when they repeat. Whether it went out.
    fn try_lock(&mut self, idx: usize, now: Instant) -> DeviceResult<bool> {
        let c = &mut self.clusters[idx];
        c.next_detect = now + DETECT_EVERY;
        let relock = !c.exact_due && c.locked.as_ref().is_some_and(|l| l.exact && !l.cycle.seamless);
        let exact = c.exact_due || relock;
        let cycle = if c.exact_due {
            c.exact_due = false;
            c.exact.clone()
        } else if relock {
            c.locked.as_ref().zip(c.recent.back()).map(|(l, (at, frame))| l.cycle.rephased(*at, frame))
        } else {
            c.recorder.detect()
        };
        let Some(cycle) = cycle else {
            if let Some(l) = c.locked.as_mut() {
                l.relock_failures += 1;
                if l.relock_failures >= MAX_RELOCK_FAILURES {
                    c.unlock("the lighting stopped repeating", now);
                }
            }
            return Ok(false);
        };
        let fitted = if cycle.seamless {
            // Its phase doesn't matter: no need for the master's clock.
            live_loop::seamless_upload(&cycle.frames, cycle.period)
        } else {
            // The master's clock now: the loop starts where the live frames are.
            let Some(reply) = self.query_master(QUERY_TIMEOUT)? else {
                let c = &mut self.clusters[idx];
                c.next_detect = now + LOCK_RETRY;
                c.exact_due |= exact && !relock;
                return Ok(false);
            };
            fit_cycle(&cycle, (reply.clock, Instant::now()))
        };
        let up = match fitted {
            Ok(up) => up,
            Err(e) => {
                let c = &mut self.clusters[idx];
                tracing::debug!("{}: the lighting repeats every {} ms, but not as a loop: {e}", c.name(), cycle.period.as_millis());
                c.next_detect = now + LOCK_RETRY;
                if exact {
                    c.no_loop = Some(if e.contains("apart") {
                        "its cycle is too long for a loop on the fans".into()
                    } else {
                        "a loop of it doesn't fit in the fans' memory".into()
                    });
                }
                return Ok(false);
            }
        };
        tracing::debug!(
            "{}: the lighting repeats every {} ms ({}); the fans play it as a loop of {} frames",
            self.clusters[idx].name(),
            cycle.period.as_millis(),
            if exact { "the engine's cycle" } else { "found in its frames" },
            up.frame_count
        );
        let c = &mut self.clusters[idx];
        let mut locked = Locked::new(cycle, now);
        locked.exact = exact;
        locked.frames = usize::from(up.frame_count);
        c.locked = Some(locked);
        c.pending = false;
        self.send_upload(idx, up, Sending::New, now)?;
        self.quiet = Some((idx, now + LOOP_UPLOAD_PAUSE));
        Ok(true)
    }

    /// Counts a failed transfer of `dongle`; too many of one dongle in a row (the
    /// other one may work all the while), or an unplugged one, give the controller
    /// up.
    fn note(&mut self, dongle: Dongle, r: DeviceResult<()>) {
        let errors = &mut self.errors[usize::from(dongle == Dongle::Rx)];
        match r {
            Ok(()) => *errors = 0,
            // A reply that didn't come in time: asked again next time.
            Err(DeviceError::Timeout) => {}
            Err(DeviceError::Disconnected) => {
                tracing::warn!("{}: a dongle was unplugged", self.name);
                self.failed = Some(Failure::Disconnected);
            }
            Err(e) => {
                *errors += 1;
                if *errors == 1 {
                    tracing::warn!("{}: {e}", self.name);
                } else {
                    tracing::debug!("{}: {e} ({errors} in a row)", self.name);
                }
                if *errors >= MAX_ERRORS {
                    tracing::warn!(
                        "{}: giving up after {errors} failures in a row",
                        self.name
                    );
                    self.failed = Some(Failure::Io(e.to_string()));
                }
            }
        }
    }

    /// Discards packets a dongle sent before the request about to go out.
    fn flush(&mut self, from: Dongle) {
        let mut buf = [0u8; PACKET];
        for _ in 0..64 {
            match self.io.read(from, &mut buf, FLUSH_TIMEOUT) {
                Ok(n) if n > 0 => continue,
                _ => break,
            }
        }
    }

    /// The driver's one write: `out`'s packets, once the allow-list
    /// ([`protocol::gate`]) let it through; nothing of what it stops. A write
    /// that timed out is a failed write ([`write_failure`]), not a reply that
    /// didn't come.
    fn transmit(&mut self, out: &Outgoing) -> DeviceResult<()> {
        let (to, packets) = protocol::gate(out).map_err(|e| DeviceError::Protocol(format!("not sent, not on the allow-list: {e}")))?;
        packets.iter().try_for_each(|p| self.io.write(to, p)).map_err(write_failure)
    }

    /// The master query on the current channel; `None` without a valid reply.
    fn query_master(&mut self, timeout: Duration) -> DeviceResult<Option<MasterReply>> {
        self.flush(Dongle::Tx);
        self.transmit(&Outgoing::MasterQuery { channel: self.channel })?;
        let mut buf = [0u8; PACKET];
        match self.io.read(Dongle::Tx, &mut buf, timeout) {
            Ok(n) => Ok(protocol::parse_master_reply(&buf[..n])),
            Err(DeviceError::Timeout) => Ok(None),
            Err(e) => Err(e),
        }
    }

    fn periodic_query(&mut self) -> DeviceResult<()> {
        match self.query_master(QUERY_TIMEOUT)? {
            Some(reply) if Some(reply.mac) != self.master => {
                // L-Connect takes the address the transmitter reports; devices bound
                // to the old one are sent nothing from now on.
                tracing::warn!(
                    "{}: the transmitter now reports master {} (was {})",
                    self.name,
                    mac_text(&reply.mac),
                    self.master.map(|m| mac_text(&m)).unwrap_or_default()
                );
                self.master = Some(reply.mac);
            }
            Some(_) => {}
            None => tracing::debug!("{}: no reply to the master query", self.name),
        }
        Ok(())
    }

    fn read_list(&mut self) -> DeviceResult<List> {
        self.flush(Dongle::Rx);
        let pages = self.pages;
        self.transmit(&Outgoing::List { pages })?;
        let cap = usize::from(pages) * 512;
        let mut reply = Vec::with_capacity(cap);
        let mut packet = [0u8; PACKET];
        let mut timeout = LIST_FIRST;
        while reply.len() < cap {
            match self.io.read(Dongle::Rx, &mut packet, timeout) {
                Ok(0) | Err(DeviceError::Timeout) => break,
                Ok(n) => {
                    reply.extend_from_slice(&packet[..n]);
                    timeout = LIST_NEXT;
                }
                Err(e) => return Err(e),
            }
        }
        let list = protocol::parse_list(&reply, pages).map_err(DeviceError::Protocol)?;
        self.pages = list.pages();
        Ok(list)
    }

    /// Takes a list read: refreshes the devices heard, appends new ones, drops
    /// those gone too long; notes which uploads the clusters now run.
    fn update_table(&mut self, list: &List, now: Instant) {
        for h in &mut self.table {
            h.missed += 1;
        }
        for rec in &list.records {
            match self.table.iter_mut().find(|h| h.rec.mac == rec.mac) {
                Some(h) => {
                    h.rec = rec.clone();
                    h.at = now;
                    h.missed = 0;
                }
                None => self.table.push(Heard {
                    rec: rec.clone(),
                    at: now,
                    missed: 0,
                }),
            }
        }
        self.table.retain(|h| h.missed < DROP_AFTER);
        for idx in 0..self.clusters.len() {
            let reachable = self.target(idx, now).is_some();
            let heard = self
                .table
                .iter()
                .find(|h| h.rec.mac == self.clusters[idx].mac && h.missed == 0)
                .map(|h| h.rec.clone());
            self.track_place(idx, heard.as_ref(), now);
            let c = &mut self.clusters[idx];
            // One it hears but may not send to (out of place, bound elsewhere since, other
            // fans now) isn't driven by it.
            if c.active && reachable && heard.is_some_and(|r| c.same_kind(&r)) {
                self.reach.driven(c.mac, now);
            }
            c.tally.reads += 1;
            c.tally.unreachable += u32::from(!reachable);
            if reachable != c.reachable {
                if reachable {
                    tracing::info!("{}: reachable again; its lighting and speed go out again", c.name());
                } else {
                    tracing::warn!(
                        "{}: not reachable (not heard, or not at a valid address on channel {} bound to this \
                         controller); nothing is sent to it until it is",
                        c.name(),
                        self.channel
                    );
                }
                c.reachable = reachable;
            }
            let Some(h) = self
                .table
                .iter()
                .find(|h| h.rec.mac == c.mac && h.missed == 0)
            else {
                continue;
            };
            if c.counts_none(&h.rec) {
                c.no_fans += 1;
                c.tally.no_fans += 1;
                if c.no_fans == 1 {
                    tracing::debug!("{}: reports no fans in this list read: {:?}", c.name(), h.rec);
                } else if c.no_fans == NO_FANS_AFTER {
                    tracing::warn!(
                        "{}: has reported no fans for {NO_FANS_AFTER} list reads in a row; its speed and lighting \
                         go on for the {} it was opened with",
                        c.name(),
                        c.fans
                    );
                }
            } else {
                if c.no_fans >= NO_FANS_AFTER {
                    tracing::info!("{}: reports its fans again", c.name());
                }
                c.no_fans = 0;
            }
            c.off_speed = if c.off_its_speed(&h.rec) { c.off_speed + 1 } else { 0 };
            if !c.same_fans(&h.rec) && !c.layout_warned {
                tracing::warn!(
                    "{}: now reports device type {}, {} fan(s) of type {} with the receiver on the {}; \
                     its lighting stopped",
                    c.name(),
                    h.rec.kind,
                    h.rec.fans,
                    h.rec.fan_type(),
                    if h.rec.right { "right" } else { "left" }
                );
                c.layout_warned = true;
            }
            let name = c.name();
            if let Some(shown) = &mut c.shown {
                if h.rec.effect == shown.effect {
                    shown.confirmed = true;
                    shown.resends = 0;
                } else if shown.confirmed {
                    // It runs something else now (a reset): send ours again.
                    tracing::debug!("{name}: reports another effect; sending its frame again");
                    shown.confirmed = false;
                    c.tally.strayed += 1;
                }
            }
        }
        self.check_late(now);
    }

    /// Follows where the cluster says it is, from `rec`, its record in this list
    /// read (`None`: not heard this time): back in place, or out of place
    /// ([`Moved`], believed after [`MOVED_AFTER`] reads in a row). A device of
    /// another master, or of none, isn't Candela's to move.
    fn track_place(&mut self, idx: usize, rec: Option<&Record>, now: Instant) {
        let (master, channel) = (self.master, self.channel);
        let c = &mut self.clusters[idx];
        let Some(rec) = rec else {
            return;
        };
        c.heard = Some(now);
        if !master.is_some_and(|m| rec.bound_to(&m)) {
            c.moved = None;
            return;
        }
        if rec.valid_address() && rec.channel == channel {
            c.home = Some(rec.rx);
            if let Some(m) = c.moved.take().filter(|m| m.reads >= MOVED_AFTER) {
                let how = match m.tries {
                    0 => "by itself".to_string(),
                    1 => "after one rebind".to_string(),
                    n => format!("after {n} rebinds"),
                };
                tracing::info!("{}: back on channel {channel}, receiver slot {} ({how})", c.name(), rec.rx);
            }
            return;
        }
        let m = c.moved.get_or_insert(Moved {
            channel: rec.channel,
            rx: rec.rx,
            reads: 0,
            tries: 0,
            next: None,
            stubborn: false,
        });
        (m.channel, m.rx) = (rec.channel, rec.rx);
        m.reads += 1;
        if m.reads == MOVED_AFTER {
            tracing::warn!(
                "{}: bound to this controller but reports channel {} and receiver slot {} (the controller is on \
                 channel {channel}), PWMs {:?}, {:?} rpm; {}",
                c.name(),
                rec.channel,
                rec.rx,
                rec.pwm,
                rec.rpm,
                if c.put_back {
                    "sending it back with lian-li-linux's bind frame (nothing is saved)"
                } else {
                    "left alone: its \"Put it back\" option is off"
                }
            );
        }
    }

    /// The cluster is to be sent back now: out of place for [`MOVED_AFTER`]
    /// reads, its "Put it back" on, its next try due, still the device it was
    /// opened as, heard lately and bound to this master.
    fn put_back_due(&self, idx: usize, now: Instant) -> bool {
        let c = &self.clusters[idx];
        let due = c.put_back
            && c.moved.as_ref().is_some_and(|m| {
                m.reads >= MOVED_AFTER && m.next.is_none_or(|t| now >= t)
            });
        due && self
            .master
            .zip(self.fresh(idx, now))
            .is_some_and(|(master, rec)| rec.bound_to(&master) && c.same_kind(rec))
    }

    /// Sends the cluster back to the controller's channel, at a free receiver
    /// slot (the one it last had here when that is free), with lian-li-linux's
    /// bind frame: the speed frame naming that slot and channel, broadcast on the
    /// channel the device reports and on the controller's, six times 30 ms apart on
    /// each ([`Outgoing::Rebind`]). Nothing is saved: never the flash commit (RF
    /// `0x15`) lian-li-linux sends after a bind. Tried [`REBIND_TRIES`] times,
    /// waiting longer each time, then every [`REBIND_SLOW`] (the device's warning
    /// says what else to do).
    fn put_back(&mut self, idx: usize, now: Instant) -> DeviceResult<()> {
        let (Some(master), Some(rec)) = (self.master, self.fresh(idx, now).cloned()) else {
            return Ok(());
        };
        let name = self.clusters[idx].name();
        let tries = self.clusters[idx].moved.as_ref().map_or(0, |m| m.tries);
        let slot = self.free_slot(idx);
        let index = self.bind_index(&rec.mac);
        let pwms = self.rebind_pwms(idx, &rec);
        let channel = self.channel;
        let frame = slot.zip(index).and_then(|(slot, index)| protocol::speed_frame(&rec.mac, &master, slot, channel, index, pwms));
        let Some(m) = self.clusters[idx].moved.as_mut() else {
            return Ok(());
        };
        let quick = tries < REBIND_TRIES && frame.is_some();
        m.next = Some(now + if quick { REBIND_RETRY * (1 << tries) } else { REBIND_SLOW });
        if !quick && !m.stubborn {
            m.stubborn = true;
            tracing::warn!(
                "{name}: still reports channel {} and receiver slot {}, PWMs {:?}, {:?} rpm; {} (switching its power \
                 off and on, or opening L-Connect once, helps too)",
                rec.channel,
                rec.rx,
                rec.pwm,
                rec.rpm,
                if frame.is_some() {
                    format!("{tries} rebinds didn't help, one every {} s from now on", REBIND_SLOW.as_secs())
                } else {
                    "no free receiver slot to send it back to".to_string()
                }
            );
        }
        let Some(frame) = frame else {
            return Ok(());
        };
        m.tries = tries.saturating_add(1);
        // The channel it reports, as lian-li-linux sends a bind, when a dongle can
        // work on it; and the controller's, where it may listen all the same.
        let reported = Some(rec.channel).filter(|&on| on != channel && protocol::valid_channel(on));
        let on: Vec<u8> = reported.into_iter().chain([channel]).collect();
        if quick {
            tracing::info!(
                "{name}: sending it back from channel {}, slot {} to channel {channel}, slot {} (try {} of \
                 {REBIND_TRIES}; bind index {}, PWMs {:?}, sent on channels {on:?}; nothing is saved)",
                rec.channel,
                rec.rx,
                frame[14],
                m.tries,
                frame[16],
                &frame[17..21],
            );
        }
        for (k, &on) in on.iter().flat_map(|on| std::iter::repeat_n(on, REBIND_REPEATS)).enumerate() {
            if k > 0 {
                self.io.pause(REBIND_GAP);
            }
            self.paced(&frame, &Outgoing::Rebind { frame: &frame, channel: on })?;
        }
        Ok(())
    }

    /// A receiver slot to send the cluster back to: the one it last had on the
    /// controller's channel if no other device bound here reports it, else the
    /// first free one after the highest in use, wrapping round (lian-li-linux
    /// `get_rx_unused`); `None` when all 13 are taken.
    fn free_slot(&self, idx: usize) -> Option<u8> {
        let master = self.master?;
        let mac = self.clusters[idx].mac;
        let others: Vec<u8> = self
            .table
            .iter()
            .filter(|h| h.rec.mac != mac && h.rec.bound_to(&master))
            .map(|h| h.rec.rx)
            .collect();
        let free = |rx: u8| protocol::valid_slot(rx) && !others.contains(&rx);
        if let Some(home) = self.clusters[idx].home.filter(|&rx| free(rx)) {
            return Some(home);
        }
        let start = others.iter().copied().filter(|&rx| protocol::valid_slot(rx)).max().unwrap_or(0) + 1;
        (start..14).chain(1..14).find(|&rx| free(rx))
    }

    /// The PWMs a rebind carries (its fans run at them from then on): what the
    /// speed frame would carry while Candela sets the speed; otherwise what the
    /// device reports running, raised to its fans' floor where one is known
    /// (lian-li-linux sends what the device reports), slots it reports 0 for
    /// left at 0.
    fn rebind_pwms(&self, idx: usize, rec: &Record) -> [u8; 4] {
        let c = &self.clusters[idx];
        if let Speed::Duty { wire, .. } = c.fan_speed.speed {
            let wire = if c.fan_speed.stale { c.wire(Line::Fans, STALE_DUTY) } else { wire };
            let pwm = u8::try_from(wire).unwrap_or(u8::MAX);
            let fans = c.fans_to_drive(rec);
            return if matches!(c.kind, Kind::WaterBlock(_)) {
                protocol::water_block_pwms(pwm, fans)
            } else {
                protocol::slot_pwms(pwm, fans)
            };
        }
        let floor = c.fan_speed.floor.map_or(protocol::LOWEST_PWM, |f| protocol::pwm_for(f, f as u8));
        rec.pwm.map(|p| if p == 0 { 0 } else { p.max(floor) })
    }

    /// Each cluster's rate line, every [`RATE_LOG_EVERY`] (see [`Tally`]).
    fn log_rates(&mut self, now: Instant) {
        for idx in 0..self.clusters.len() {
            if now.saturating_duration_since(self.clusters[idx].tally.since) < RATE_LOG_EVERY {
                continue;
            }
            let playback = self.playback(idx, now);
            let c = &mut self.clusters[idx];
            if let Some(line) = c.tally.line(now, &playback) {
                tracing::debug!("{}: {line}", c.name());
            }
        }
    }

    /// The cluster's record if it may be sent addressed frames now: fresh, bound to
    /// this master, on its channel, at a valid receiver slot.
    fn target(&self, idx: usize, now: Instant) -> Option<&Record> {
        let master = self.master?;
        let mac = self.clusters[idx].mac;
        self.table
            .iter()
            .find(|h| h.rec.mac == mac)
            .filter(|h| now.saturating_duration_since(h.at) <= FRESH)
            .map(|h| &h.rec)
            .filter(|r| r.bound_to(&master) && r.valid_address() && r.channel == self.channel)
    }

    /// The device's 1-based position among the devices bound to this master, in
    /// the order first heard (lian-li-linux `next_slot_index`).
    fn bind_index(&self, mac: &Mac) -> Option<u8> {
        let master = self.master?;
        self.table
            .iter()
            .filter(|h| h.rec.bound_to(&master))
            .position(|h| h.rec.mac == *mac)
            .map(|p| (p + 1).min(255) as u8)
    }

    /// Sends one RF frame as four packets back to back, paced.
    fn send_frame(&mut self, frame: &[u8; RF_DATA], channel: u8, rx: u8) -> DeviceResult<()> {
        self.paced(frame, &Outgoing::Rf { frame, channel, rx })
    }

    /// Sends `out`, whose RF frame is `frame`, after the air gap a frame to
    /// another device or of another kind needs, then pauses [`FRAME_PAUSE`].
    fn paced(&mut self, frame: &[u8; RF_DATA], out: &Outgoing) -> DeviceResult<()> {
        let target: Mac = frame[2..8].try_into().unwrap_or_default();
        let op = frame[1];
        if let Some((t, o, at)) = self.pacer
            && (t, o) != (target, op)
        {
            // The clock is the one frame every device hears: as long as after
            // lighting, so none takes its bytes for those of its own frame.
            let gap = if matches!(o, RF_SET_RGB | RF_CLOCK) {
                GAP_AFTER_RGB
            } else {
                GAP_BETWEEN_FRAMES
            };
            let since = at.elapsed();
            if since < gap {
                self.io.pause(gap - since);
            }
        }
        let result = self.transmit(out);
        if result.is_ok() {
            self.io.pause(FRAME_PAUSE);
        }
        self.pacer = Some((target, op, Instant::now()));
        result
    }

    fn send_clock(&mut self) -> DeviceResult<()> {
        let Some(master) = self.master else {
            return Ok(());
        };
        self.send_frame(&protocol::clock_frame(&master, self.channel), self.channel, BROADCAST)
    }

    /// The cluster takes `line`'s frames now: its speed was set, and it can be
    /// reached. Never a device that no longer reports what it was opened as
    /// (fans swapped for another type since): the floor is theirs.
    fn line_live(&self, idx: usize, line: Line, now: Instant) -> bool {
        let c = &self.clusters[idx];
        c.drive(line).floor.is_some()
            && c.drive(line).holds()
            && self.target(idx, now).is_some_and(|r| c.same_kind(r))
    }

    /// When `line`'s speed should go out next, while it is live.
    fn line_next(&self, idx: usize, line: Line, now: Instant) -> Option<Instant> {
        let c = &self.clusters[idx];
        let d = c.drive(line);
        if !d.dirty && c.spares(line) && c.off_speed < OFF_SPEED_READS {
            return None;
        }
        let wait = if d.dirty { PWM_RETRY } else { PWM_AGAIN };
        self.line_live(idx, line, now)
            .then(|| d.sent.map_or(now, |t| t + wait))
    }

    /// `line`'s speed should go out now.
    fn line_due(&self, idx: usize, line: Line, now: Instant) -> bool {
        self.line_next(idx, line, now).is_some_and(|t| now >= t)
    }

    /// Sends `line`'s speed: the fans' speed frame, the pump's parameter frame.
    fn send_line(&mut self, idx: usize, line: Line, now: Instant) -> DeviceResult<()> {
        let c = &self.clusters[idx];
        let d = c.drive(line);
        let Speed::Duty { wire, .. } = d.speed else {
            return Ok(());
        };
        let wire = if d.stale { c.wire(line, STALE_DUTY) } else { wire };
        let water_block = matches!(c.kind, Kind::WaterBlock(_));
        let (Some(master), Some(rec)) = (self.master, self.target(idx, now)) else {
            return Ok(());
        };
        let (mac, rx, channel, fans) = (rec.mac, rec.rx, rec.channel, c.fans_to_drive(rec));
        let frame = self.bind_index(&mac).and_then(|index| match line {
            Line::Fans => {
                let pwm = u8::try_from(wire).unwrap_or(u8::MAX);
                let pwms = if water_block {
                    protocol::water_block_pwms(pwm, fans)
                } else {
                    protocol::slot_pwms(pwm, fans)
                };
                protocol::speed_frame(&mac, &master, rx, channel, index, pwms)
            }
            Line::Pump => protocol::pump_frame(&mac, &master, rx, channel, index, wire),
        });
        let Some(frame) = frame else {
            return Ok(());
        };
        let (pwm, rpm) = (rec.pwm, rec.rpm);
        // Noted first, so a failed frame is retried after a pause, not at once.
        self.clusters[idx].drive_mut(line).sent = Some(now);
        self.send_frame(&frame, channel, rx)?;
        let c = &mut self.clusters[idx];
        let drive = c.drive_mut(line);
        drive.dirty = false;
        drive.out = Some(wire);
        c.tally.speeds += 1;
        if line == Line::Fans {
            let new = c.last_wire != Some(wire);
            let corrects = !new && c.off_speed >= OFF_SPEED_READS;
            // Each can be seen in the lighting: when they went out is worth knowing. (A
            // group that never reports its speed gets it every second: once per line.)
            if new || corrects && c.tally.corrected == 0 {
                tracing::debug!(
                    "{}: speed frame with PWM {wire} (before: {:?}); it reports PWM {pwm:?}, {rpm:?} rpm",
                    c.name(),
                    c.last_wire
                );
            }
            c.tally.changes += u32::from(new && c.last_wire.is_some());
            c.tally.corrected += u32::from(corrects);
            c.last_wire = Some(wire);
            c.off_speed = 0;
        }
        Ok(())
    }

    /// Sends `up` to the cluster, as `why` says: new lighting, its last upload
    /// once more, or a refresh of it (`up` salted with `salt`).
    fn send_upload(&mut self, idx: usize, up: Upload, why: Sending, now: Instant) -> DeviceResult<()> {
        let (Some(master), Some(rec)) = (self.master, self.target(idx, now)) else {
            return Ok(());
        };
        let (mac, rx, channel, running) = (rec.mac, rec.rx, rec.channel, rec.effect);
        let c = &mut self.clusters[idx];
        let last = c.shown.as_ref();
        let (content, salt, resends, refreshes) = match (why, last) {
            (Sending::Again, Some(s)) => (s.content, s.salt, s.resends + 1, s.refreshes),
            (Sending::Refresh(salt), Some(s)) => (s.content, salt, 0, s.refreshes + 1),
            _ => (up.effect, 0, 0, 0),
        };
        if why == Sending::New {
            c.pending = false;
        }
        let mut shown = Shown {
            effect: up.effect,
            content,
            salt,
            upload: up.clone(),
            ended: now,
            confirmed: false,
            resends,
            refreshes,
        };
        if running == up.effect {
            // It runs exactly this already (lian-li-linux skips such uploads
            // too). Should part of it have been lost on the air, a still frame's
            // refresh puts that right.
            shown.confirmed = true;
            shown.resends = 0;
            c.shown = Some(shown);
            return Ok(());
        }
        c.last_upload = Some(now);
        match why {
            Sending::New if up.frame_count == 1 => c.tally.live += 1,
            Sending::New => c.tally.loops += 1,
            Sending::Again => c.tally.again += 1,
            Sending::Refresh(_) => c.tally.refreshes += 1,
        }
        if why == Sending::New && up.frame_count == 1 {
            c.live_sent.push_back(now);
            while c.live_sent.front().is_some_and(|t| now.saturating_duration_since(*t) > RATE_WINDOW) {
                c.live_sent.pop_front();
            }
        }
        c.shown = Some(shown);
        self.last_upload = Some(now);
        let started = Instant::now();
        let sent = self.send_upload_frames(&up, &mac, &master, channel, rx);
        if let Some(s) = self.clusters[idx].shown.as_mut() {
            s.ended = now + started.elapsed();
        }
        sent
    }

    /// An upload's RF frames: the descriptor four times, then the data.
    fn send_upload_frames(&mut self, up: &Upload, mac: &Mac, master: &Mac, channel: u8, rx: u8) -> DeviceResult<()> {
        for repeat in 0..HEADER_REPEATS {
            self.send_frame(&up.frame(mac, master, 0), channel, rx)?;
            if repeat + 1 < HEADER_REPEATS {
                self.io.pause(HEADER_PAUSE);
            }
        }
        for index in 1..up.chunks() {
            self.send_frame(&up.frame(mac, master, index), channel, rx)?;
        }
        Ok(())
    }

    /// The earliest moment something is due.
    fn next_wake(&self, now: Instant) -> Instant {
        let mut next = [self.next_query, self.next_list, self.next_clock]
            .into_iter()
            .flatten()
            .min()
            .unwrap_or(now + QUERY_EVERY);
        for idx in 0..self.clusters.len() {
            for line in [Line::Fans, Line::Pump] {
                if let Some(t) = self.line_next(idx, line, now) {
                    next = next.min(t);
                }
            }
        }
        // Uploads and loops go out on the slot grid.
        if self.clusters.iter().any(|c| c.active) {
            next = next.min(self.slots.as_ref().map_or(now, Slots::next_time));
        }
        for t in self.clusters.iter().filter_map(Cluster::still_check) {
            next = next.min(t);
        }
        next.max(now)
    }
}

/// One period of frames as a loop the device can hold: every slot, or every
/// second, third or fourth until it compresses small enough, with its frames at
/// most [`MAX_LOOP_INTERVAL`] apart, rotated to start in step with `clock` (the
/// master's ticks and when they were read). lian-li-linux `fit_cycle`.
fn fit_cycle(cycle: &Cycle, clock: (u32, Instant)) -> Result<Upload, String> {
    let mut last = Err("the loop's frames would be too far apart".to_string());
    for divisor in 1..=MAX_LOOP_DIVISOR {
        let count = cycle.frames.len() / divisor;
        if count < 2 || cycle.period / count as u32 > MAX_LOOP_INTERVAL {
            break;
        }
        let interval_hundredths = (cycle.period.as_secs_f64() / count as f64 * 160_000.0).round() as u32;
        let frames = live_loop::phase_aligned(&cycle.resampled(count), cycle.start, interval_hundredths, clock);
        let refs: Vec<&[u8]> = frames.iter().map(|f| &f[..]).collect();
        match Upload::animation(&refs, interval_hundredths) {
            Ok(up) => return Ok(up),
            Err(e) => last = Err(e),
        }
    }
    last
}

/// A fake dongle pair for tests: a transmitter that answers the master query and a
/// receiver that reports the records it is given.
#[cfg(test)]
pub mod fake {
    use super::*;
    use std::collections::VecDeque;
    use std::sync::{Arc, Mutex, MutexGuard};

    #[derive(Default)]
    pub struct State {
        /// What the master query answers (`None`: silence).
        pub master: Option<Mac>,
        pub firmware: u16,
        /// The receiver's records, in its order.
        pub records: Vec<[u8; protocol::RECORD_LEN]>,
        /// Every packet written, in order.
        pub writes: Vec<(Dongle, [u8; PACKET])>,
        /// Every pause asked for.
        pub pauses: Vec<Duration>,
        /// How many packets had been written when each of those pauses came.
        pub pause_at: Vec<usize>,
        /// The fans at the other end of the radio, if the test wants them to run
        /// what they are sent (see [`Fans`]); otherwise a test says by hand what
        /// they run.
        pub fans: Option<Fans>,
        /// Writes fail with this from now on.
        pub fail: Option<fn() -> DeviceError>,
        /// Writes panic from now on (a bug in the radio thread).
        pub panic: bool,
        /// This many list requests are answered with no devices.
        pub silent_lists: usize,
        /// This many list requests get no answer at all.
        pub mute_lists: usize,
        tx_in: VecDeque<Vec<u8>>,
        rx_in: VecDeque<Vec<u8>>,
    }

    /// Which RF frames are lost on the air: those it returns true for.
    pub type Loss = Box<dyn FnMut(&[u8; RF_DATA]) -> bool + Send>;

    /// What the fans make of the RF frames they hear: their record reports the PWMs of
    /// a speed frame; and a lighting upload runs once its descriptor and every data
    /// chunk came through, from one send or from several (a send again fills in what was lost), and from then on their
    /// record reports its effect and they show its lighting. Frames can be lost
    /// on the air; and the fans can be made to report an effect as soon as they
    /// hear its descriptor, showing its lighting only once it is whole.
    #[derive(Default)]
    pub struct Fans {
        /// RF frames for which this returns true are lost on the air: the
        /// transmitter took them, the fans never heard them.
        pub lose: Option<Loss>,
        /// They report a new effect as soon as its descriptor comes through,
        /// while its data may still be missing (and their colours wrong).
        pub early: bool,
        /// The packets of the RF frame coming in.
        partial: Vec<[u8; PACKET]>,
        /// The upload each cluster is putting together.
        heard: Vec<Assembly>,
        /// What each cluster shows: the compressed lighting of the upload it
        /// runs, or `None` while that one's data is incomplete.
        showing: Vec<(Mac, Option<Vec<u8>>)>,
    }

    /// An upload a cluster is putting together: its address, its effect, its
    /// chunks in all, its compressed length, and the data chunks heard so far.
    struct Assembly {
        mac: Mac,
        effect: [u8; 4],
        chunks: u8,
        len: usize,
        data: Vec<(u8, Vec<u8>)>,
    }

    impl Fans {
        /// Takes a packet to the transmitter: the whole RF frame once its last
        /// packet is in.
        fn packet(&mut self, p: &[u8; PACKET]) -> Option<[u8; RF_DATA]> {
            if p[1] == 0 {
                self.partial.clear();
            }
            if usize::from(p[1]) != self.partial.len() {
                self.partial.clear();
                return None;
            }
            self.partial.push(*p);
            if self.partial.len() < 4 {
                return None;
            }
            let mut f = [0u8; RF_DATA];
            for (k, p) in self.partial.iter().enumerate() {
                f[k * protocol::RF_CHUNK..(k + 1) * protocol::RF_CHUNK].copy_from_slice(&p[4..]);
            }
            self.partial.clear();
            Some(f)
        }

        fn show(&mut self, mac: Mac, lighting: Option<Vec<u8>>) {
            match self.showing.iter_mut().find(|s| s.0 == mac) {
                Some(s) => s.1 = lighting,
                None => self.showing.push((mac, lighting)),
            }
        }

        /// Hears an RF frame: the cluster and the effect it reports from now on, if
        /// that frame completes an upload (or, `early`, starts one).
        fn hear(&mut self, f: &[u8; RF_DATA]) -> Option<(Mac, [u8; 4])> {
            if f[1] != RF_SET_RGB {
                return None;
            }
            let mac: Mac = f[2..8].try_into().ok()?;
            let effect: [u8; 4] = f[14..18].try_into().ok()?;
            let (index, chunks) = (f[18], f[19]);
            let at = self.heard.iter().position(|h| h.mac == mac);
            if index == 0 {
                // A descriptor: another effect starts afresh, the same one goes on.
                let len = u32::from_be_bytes([f[20], f[21], f[22], f[23]]) as usize;
                let fresh = Assembly { mac, effect, chunks, len, data: Vec::new() };
                let new = match at {
                    Some(i) if self.heard[i].effect == effect => false,
                    Some(i) => {
                        self.heard[i] = fresh;
                        true
                    }
                    None => {
                        self.heard.push(fresh);
                        true
                    }
                };
                if new && self.early {
                    self.show(mac, None);
                    return Some((mac, effect));
                }
            } else if let Some(i) = at.filter(|&i| self.heard[i].effect == effect)
                && !self.heard[i].data.iter().any(|d| d.0 == index)
            {
                self.heard[i].data.push((index, f[20..20 + protocol::UPLOAD_CHUNK].to_vec()));
            }
            let h = self.heard.iter().find(|h| h.mac == mac && h.effect == effect)?;
            if !(1..h.chunks).all(|k| h.data.iter().any(|d| d.0 == k)) {
                return None;
            }
            let mut data = h.data.clone();
            data.sort_by_key(|d| d.0);
            let mut lighting: Vec<u8> = data.into_iter().flat_map(|d| d.1).collect();
            lighting.truncate(h.len);
            self.show(mac, Some(lighting));
            Some((mac, effect))
        }
    }

    /// A handle to the fake's state; clones share it.
    #[derive(Clone, Default)]
    pub struct Fake(pub Arc<Mutex<State>>);

    impl Fake {
        pub fn new(master: Mac, records: Vec<[u8; protocol::RECORD_LEN]>) -> Self {
            let f = Fake::default();
            {
                let mut s = f.state();
                s.master = Some(master);
                s.firmware = 0x0105;
                s.records = records;
            }
            f
        }

        pub fn state(&self) -> MutexGuard<'_, State> {
            self.0.lock().unwrap_or_else(|e| e.into_inner())
        }

        /// The RF frames sent so far: channel, receiver slot, the 240 bytes. Only
        /// whole frames: the radio thread may be in the middle of one (its packets
        /// go out one by one), and a frame cut short by a failing write never
        /// completes; both are left out rather than read as garbled frames.
        pub fn frames(&self) -> Vec<(u8, u8, [u8; RF_DATA])> {
            let s = self.state();
            let tx = s
                .writes
                .iter()
                .filter(|(d, p)| *d == Dongle::Tx && p[0] == protocol::USB_SEND_RF)
                .map(|(_, p)| p);
            let mut out = Vec::new();
            let mut frame: Vec<&[u8; PACKET]> = Vec::with_capacity(4);
            for p in tx {
                // Chunk 0 starts a frame; a chunk out of turn ends a cut-short one.
                if p[1] == 0 || usize::from(p[1]) != frame.len() {
                    frame.clear();
                    if p[1] != 0 {
                        continue;
                    }
                }
                frame.push(p);
                if frame.len() < 4 {
                    continue;
                }
                let mut f = [0u8; RF_DATA];
                for (k, p) in frame.iter().enumerate() {
                    assert_eq!(
                        (p[2], p[3]),
                        (frame[0][2], frame[0][3]),
                        "one channel and slot per frame"
                    );
                    f[k * 60..(k + 1) * 60].copy_from_slice(&p[4..]);
                }
                out.push((frame[0][2], frame[0][3], f));
                frame.clear();
            }
            out
        }

        /// Master queries sent, by channel.
        pub fn queries(&self) -> Vec<u8> {
            self.state()
                .writes
                .iter()
                .filter(|(d, p)| *d == Dongle::Tx && p[0] == protocol::USB_GET_MAC)
                .map(|(_, p)| p[1])
                .collect()
        }

        pub fn list_reads(&self) -> usize {
            self.state()
                .writes
                .iter()
                .filter(|(d, _)| *d == Dongle::Rx)
                .count()
        }

        pub fn clear(&self) {
            let mut s = self.state();
            s.writes.clear();
            s.pauses.clear();
            s.pause_at.clear();
        }

        /// The fans run what they are sent whole, and report it (see [`Fans`]).
        pub fn with_fans(self) -> Self {
            self.state().fans = Some(Fans::default());
            self
        }

        /// The fans lose the RF frames for which `lose` returns true.
        pub fn lose(&self, lose: impl FnMut(&[u8; RF_DATA]) -> bool + Send + 'static) {
            self.state().fans.get_or_insert_with(Fans::default).lose = Some(Box::new(lose));
        }

        /// The fans report a new effect as soon as they hear its descriptor
        /// (see [`Fans::early`]).
        pub fn early(&self) {
            self.state().fans.get_or_insert_with(Fans::default).early = true;
        }

        /// The compressed lighting the cluster `mac` shows whole, if it does.
        pub fn showing(&self, mac: Mac) -> Option<Vec<u8>> {
            self.state().fans.as_ref()?.showing.iter().find(|s| s.0 == mac)?.1.clone()
        }

        /// The effect the cluster `mac` reports running.
        pub fn running(&self, mac: Mac) -> Option<[u8; 4]> {
            self.state()
                .records
                .iter()
                .find(|r| r[..6] == mac)
                .map(|r| [r[20], r[21], r[22], r[23]])
        }
    }

    impl Dongles for Fake {
        fn write(&mut self, to: Dongle, packet: &[u8; PACKET]) -> DeviceResult<()> {
            let mut s = self.state();
            if let Some(fail) = s.fail {
                return Err(fail());
            }
            if s.panic {
                drop(s);
                panic!("a bug in the radio thread");
            }
            s.writes.push((to, *packet));
            if to == Dongle::Tx && packet[0] == protocol::USB_SEND_RF {
                let heard = s.fans.as_mut().and_then(|fans| {
                    let f = fans.packet(packet)?;
                    (!fans.lose.as_mut().is_some_and(|lose| lose(&f))).then(|| (f, fans.hear(&f)))
                });
                if let Some((f, runs)) = heard {
                    if let Some((mac, effect)) = runs {
                        for r in s.records.iter_mut().filter(|r| r[..6] == mac) {
                            r[20..24].copy_from_slice(&effect);
                        }
                    }
                    if f[1] == protocol::RF_PWM {
                        for r in s.records.iter_mut().filter(|r| r[..6] == f[2..8]) {
                            r[36..40].copy_from_slice(&f[17..21]);
                        }
                    }
                }
            }
            match (to, packet[0]) {
                (Dongle::Tx, protocol::USB_GET_MAC) => {
                    if let Some(mac) = s.master {
                        let mut r = vec![0u8; PACKET];
                        r[0] = protocol::USB_GET_MAC;
                        r[1..7].copy_from_slice(&mac);
                        r[7..11].copy_from_slice(&0x0012_3456u32.to_be_bytes());
                        r[11..13].copy_from_slice(&s.firmware.to_be_bytes());
                        s.tx_in.push_back(r);
                    }
                }
                (Dongle::Rx, protocol::USB_SEND_RF) if s.mute_lists > 0 => s.mute_lists -= 1,
                (Dongle::Rx, protocol::USB_SEND_RF) => {
                    let pages = usize::from(packet[1].max(1));
                    let silent = s.silent_lists > 0;
                    s.silent_lists = s.silent_lists.saturating_sub(1);
                    let records: Vec<[u8; protocol::RECORD_LEN]> = if silent {
                        Vec::new()
                    } else {
                        s.records.clone()
                    };
                    let mut reply = vec![protocol::USB_SEND_RF, records.len() as u8, 0x80, 0x07];
                    for r in records.iter().take(pages * 10) {
                        reply.extend_from_slice(r);
                    }
                    reply.resize(reply.len().div_ceil(PACKET) * PACKET, 0);
                    for p in reply.chunks(PACKET) {
                        s.rx_in.push_back(p.to_vec());
                    }
                }
                _ => {}
            }
            Ok(())
        }

        fn read(
            &mut self,
            from: Dongle,
            buf: &mut [u8; PACKET],
            _timeout: Duration,
        ) -> DeviceResult<usize> {
            let mut s = self.state();
            let queue = match from {
                Dongle::Tx => &mut s.tx_in,
                Dongle::Rx => &mut s.rx_in,
            };
            match queue.pop_front() {
                Some(p) => {
                    buf[..p.len()].copy_from_slice(&p);
                    Ok(p.len())
                }
                None => Err(DeviceError::Timeout),
            }
        }

        fn pause(&mut self, d: Duration) {
            let mut s = self.state();
            let at = s.writes.len();
            s.pauses.push(d);
            s.pause_at.push(at);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::Fake;
    use super::*;
    use crate::lianli_wireless::protocol::{RECORD_LEN, SL_INF_MIN_DUTY};

    /// An SL-INF Wireless cluster's control: its fans, L-Connect's floor.
    const SL_INF: Control = Control { fans: Some(SL_INF_MIN_DUTY), pump: None };

    const MASTER: Mac = [0xA0, 1, 2, 3, 4, 5];
    const OTHER: Mac = [0xB0, 9, 9, 9, 9, 9];

    fn rec(mac: Mac, master: Mac, channel: u8, rx: u8, fans_raw: u8, kind: u8) -> [u8; RECORD_LEN] {
        let mut r = [0u8; RECORD_LEN];
        r[..6].copy_from_slice(&mac);
        r[6..12].copy_from_slice(&master);
        r[12] = channel;
        r[13] = rx;
        r[19] = fans_raw;
        r[24..28].copy_from_slice(&[kind; 4]);
        r[41] = protocol::RECORD_MARKER;
        r
    }

    /// A controller whose receiver hears `records`, connected, with one cluster
    /// per SL-INF record bound to it, all started.
    fn connected(records: Vec<[u8; RECORD_LEN]>) -> (Radio<Fake>, Fake) {
        let fake = Fake::new(MASTER, records);
        let mut radio = Radio::new(fake.clone(), "test");
        radio.reach = own_reach();
        radio.connect().unwrap();
        let clusters: Vec<Record> = radio
            .table()
            .iter()
            .map(|h| h.rec.clone())
            .filter(|r| r.is_sl_inf() && r.bound_to(&MASTER))
            .collect();
        for r in &clusters {
            let i = radio.add_cluster(r, "SL-INF Wireless", SL_INF);
            radio.start(i);
        }
        fake.clear();
        (radio, fake)
    }

    #[test]
    fn connecting_reads_first_and_never_moves_the_fans() {
        // The fans are on channel 10: the first query asks for 10, not 8.
        let fake = Fake::new(
            MASTER,
            vec![
                rec([1; 6], MASTER, 10, 1, 3, 36),
                rec([2; 6], OTHER, 10, 2, 2, 36),
            ],
        );
        let mut radio = Radio::new(fake.clone(), "test");
        radio.connect().unwrap();
        let s = fake.state();
        assert_eq!(
            s.writes[0].0,
            Dongle::Rx,
            "the receiver is read before anything is sent"
        );
        drop(s);
        assert_eq!(fake.queries(), [10]);
        assert_eq!(
            (radio.master(), radio.channel(), radio.tx_firmware()),
            (Some(MASTER), 10, Some(0x0105))
        );
        // Nothing but queries and list reads: no RF frame at all.
        assert!(fake.frames().is_empty());
        assert_eq!(radio.table().len(), 2);

        // Nothing heard before the master runs: channel 8, then where its fans are.
        let fake = Fake::new(MASTER, vec![rec([1; 6], MASTER, 12, 1, 3, 36)]);
        fake.state().silent_lists = 1;
        let mut radio = Radio::new(fake.clone(), "test");
        radio.connect().unwrap();
        assert_eq!(radio.channel(), 12);
        assert_eq!(
            fake.queries(),
            [8, 12],
            "the default first, then the fans' channel"
        );
    }

    #[test]
    fn a_missed_list_read_doesnt_abort_the_connection() {
        let fake = Fake::new(MASTER, vec![rec([1; 6], MASTER, 8, 1, 3, 36)]);
        // The first two reads come back empty-handed (no reply at all).
        fake.state().mute_lists = 2;
        let mut radio = Radio::new(fake.clone(), "test");
        radio.connect().unwrap();
        assert_eq!(radio.table().len(), 1);
        // A receiver that never answers fails it.
        let fake = Fake::new(MASTER, vec![rec([1; 6], MASTER, 8, 1, 3, 36)]);
        fake.state().mute_lists = 100;
        assert!(Radio::new(fake, "test").connect().is_err());
    }

    #[test]
    fn a_silent_transmitter_fails_the_connection() {
        let fake = Fake::new(MASTER, vec![rec([1; 6], MASTER, 8, 1, 3, 36)]);
        fake.state().master = None;
        let mut radio = Radio::new(fake.clone(), "test");
        assert!(radio.connect().is_err());
        assert_eq!(fake.queries(), [8, 8, 8], "three tries");
    }

    #[test]
    fn nothing_goes_out_while_no_lighting_is_started() {
        let (mut radio, fake) = connected(vec![rec([1; 6], MASTER, 8, 1, 3, 36)]);
        radio.stop(0);
        let t0 = Instant::now();
        for k in 0..10 {
            radio.service(t0 + Duration::from_millis(500 * k));
        }
        assert!(
            fake.state().writes.is_empty(),
            "no clock, no list, no query"
        );
        // A speed set while stopped (the service's exit setting) still goes out.
        radio.set_speed(0, FanSet::Duty(40.0), t0).unwrap();
        assert_eq!(fake.frames().len(), 1);
    }

    #[test]
    fn the_clock_and_the_query_go_out_every_second() {
        let (mut radio, fake) = connected(vec![rec([1; 6], MASTER, 8, 1, 3, 36)]);
        let t0 = Instant::now();
        let mut t = t0;
        while t < t0 + Duration::from_millis(5_100) {
            let next = radio.service(t);
            assert!(next > t, "always a moment ahead");
            t = next;
        }
        let clocks: Vec<_> = fake
            .frames()
            .into_iter()
            .filter(|f| f.2[1] == protocol::RF_CLOCK)
            .collect();
        assert_eq!(clocks.len(), 6, "t = 0, 1, ..., 5 s");
        for (channel, rx, f) in &clocks {
            assert_eq!((*channel, *rx), (8, BROADCAST));
            assert_eq!(*f, protocol::clock_frame(&MASTER, 8));
        }
        assert_eq!(fake.queries().len(), 6);
        assert_eq!(fake.list_reads(), 11, "every half second");
    }

    #[test]
    fn speed_waits_for_the_service_then_follows_l_connects_rules() {
        let (mut radio, fake) = connected(vec![
            rec([7; 6], OTHER, 8, 1, 2, 36),
            rec([1; 6], MASTER, 8, 2, 3, 36),
            rec([2; 6], MASTER, 8, 3, 13, 37),
        ]);
        let t0 = Instant::now();
        radio.service(t0);
        assert!(
            fake.frames().iter().all(|f| f.2[1] != protocol::RF_PWM),
            "no speed before the service sets one"
        );
        fake.clear();
        // Cluster 2 (second bound to this master): index 2, its own slot.
        radio.set_speed(1, FanSet::Duty(50.0), t0).unwrap();
        let frames = fake.frames();
        assert_eq!(frames.len(), 1, "a new duty goes out at once");
        let (channel, rx, f) = &frames[0];
        assert_eq!((*channel, *rx), (8, 3));
        assert_eq!(
            &f[..21],
            &[
                0x12, 0x10, 2, 2, 2, 2, 2, 2, 0xA0, 1, 2, 3, 4, 5, 3, 8, 2, 127, 127, 127, 0
            ]
        );
        assert!(f[21..].iter().all(|&b| b == 0));
        fake.clear();
        // The same duty: again a second later, as these fans never report it.
        radio
            .set_speed(1, FanSet::Duty(50.1), t0 + Duration::from_millis(100))
            .unwrap();
        assert!(fake.frames().is_empty());
        radio.service(t0 + Duration::from_millis(500));
        assert!(fake.frames().iter().all(|f| f.2[1] != protocol::RF_PWM));
        radio.service(t0 + Duration::from_millis(1000));
        let pwm: Vec<_> = fake
            .frames()
            .into_iter()
            .filter(|f| f.2[1] == protocol::RF_PWM)
            .collect();
        assert_eq!(pwm.len(), 1, "sent again");
        fake.clear();
        // 0 % goes out as the 11 % floor, never 0.
        radio
            .set_speed(0, FanSet::Duty(0.0), t0 + Duration::from_millis(1100))
            .unwrap();
        let f = fake.frames()[0].2;
        assert_eq!(
            (f[16], &f[17..21]),
            (1, &[28, 28, 28, 0][..]),
            "index 1, floor PWM 28"
        );
        fake.clear();
        // Hardware and Release stop the sending, Release after the last speed.
        radio
            .set_speed(0, FanSet::Hardware, t0 + Duration::from_millis(1200))
            .unwrap();
        radio
            .set_speed(1, FanSet::Release, t0 + Duration::from_millis(1200))
            .unwrap();
        assert_eq!(pwms(&fake), [127; LAST_SENDS]);
        fake.clear();
        for k in 0..6 {
            radio.service(t0 + Duration::from_millis(1500 + 500 * k));
        }
        assert!(fake.frames().iter().all(|f| f.2[1] != protocol::RF_PWM));
        assert_eq!(radio.reading(0, t0 + Duration::from_secs(4)).1, None);
    }

    /// The PWMs of the speed frames sent so far.
    fn pwms(fake: &Fake) -> Vec<u8> {
        fake.frames()
            .into_iter()
            .filter(|f| f.2[1] == protocol::RF_PWM)
            .map(|f| f.2[17])
            .collect()
    }

    /// Runs the radio for `ms`, half a second at a time, with fan control setting
    /// cluster 0 to what `duty` gives for the second it is.
    fn drive(radio: &mut Radio<Fake>, t0: Instant, ms: std::ops::Range<u64>, duty: impl Fn(u64) -> f32) {
        for k in ms.step_by(500) {
            let now = t0 + Duration::from_millis(k);
            if k % 1000 == 0 {
                radio.set_speed(0, FanSet::Duty(duty(k / 1000)), now).unwrap();
            }
            radio.service(now);
        }
    }

    #[test]
    fn a_speed_the_fans_report_isnt_sent_again() {
        let (mut radio, fake) = connected(vec![rec([1; 6], MASTER, 8, 1, 3, 36)]);
        let fake = fake.with_fans();
        let t0 = Instant::now();
        // A curve that hovers around 50 % (PWM 127): one frame, and none after it.
        drive(&mut radio, t0, 0..60_000, |s| 50.0 + ((s % 3) as f32 - 1.0) * 0.9);
        assert_eq!(pwms(&fake).len(), 1, "{:?}", pwms(&fake));
        assert_eq!(radio.reading(0, t0 + Duration::from_secs(59)).1, Some(50.9), "shown as asked for");
        fake.clear();
        // Small steps add up to one that goes out, held against what was sent.
        drive(&mut radio, t0, 60_000..70_000, |s| 50.0 + (s - 60) as f32);
        assert_eq!(pwms(&fake), [132, 140, 147]);
        fake.clear();
        // Full speed goes out however small the step is, and so does a big one.
        drive(&mut radio, t0, 70_000..75_000, |_| 99.0);
        drive(&mut radio, t0, 75_000..80_000, |_| 100.0);
        drive(&mut radio, t0, 80_000..85_000, |_| 30.0);
        assert_eq!(pwms(&fake), [252, 255, 76]);
    }

    #[test]
    fn fans_that_report_another_speed_get_theirs_again_within_a_second() {
        let (mut radio, fake) = connected(vec![rec([1; 6], MASTER, 8, 1, 3, 36)]);
        let fake = fake.with_fans();
        let t0 = Instant::now();
        drive(&mut radio, t0, 0..5_000, |_| 50.0);
        assert_eq!(pwms(&fake), [127]);
        fake.clear();
        // They fell back to a speed of their own (one fan of them is enough).
        fake.state().records[0][37] = 0;
        drive(&mut radio, t0, 5_000..6_000, |_| 50.0);
        assert_eq!(pwms(&fake), [127]);
        drive(&mut radio, t0, 6_000..20_000, |_| 50.0);
        assert_eq!(pwms(&fake), [127], "they took it");
        // One read alone that says otherwise is noise; so is one that lists no fans.
        fake.clear();
        for (byte, wrong, right) in [(36, 0, 127), (19, 0, 3)] {
            fake.state().records[0][byte] = wrong;
            drive(&mut radio, t0, 20_000..20_500, |_| 50.0);
            fake.state().records[0][byte] = right;
            drive(&mut radio, t0, 20_500..23_000, |_| 50.0);
        }
        assert!(pwms(&fake).is_empty(), "{:?}", pwms(&fake));
        // A frame lost on the air goes out again, until they report it.
        let mut lost = 2;
        fake.lose(move |f| {
            let lose = f[1] == protocol::RF_PWM && lost > 0;
            lost -= u32::from(lose);
            lose
        });
        drive(&mut radio, t0, 23_000..40_000, |_| 80.0);
        assert_eq!(pwms(&fake), [204; 3]);
    }

    #[test]
    fn a_v150_gets_its_speed_every_second() {
        let mut v150 = rec([1; 6], MASTER, 8, 1, 3, 1);
        v150[18] = 66;
        let fake = Fake::new(MASTER, vec![v150]).with_fans();
        let mut radio = Radio::new(fake.clone(), "test");
        radio.connect().unwrap();
        let rec = radio.table()[0].rec.clone();
        radio.add_cluster(&rec, "V150", Control { fans: Some(10), pump: None });
        drive(&mut radio, Instant::now(), 0..10_000, |_| 50.0);
        assert_eq!(pwms(&fake), [127; 10]);
    }

    #[test]
    fn a_duty_nobody_sets_any_more_goes_to_full_speed_until_it_is_set_again() {
        let (mut radio, fake) = connected(vec![rec([1; 6], MASTER, 8, 1, 3, 36)]);
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        let quiet = protocol::pwm_for(40.0, SL_INF_MIN_DUTY);
        let full = protocol::pwm_for(STALE_DUTY, SL_INF_MIN_DUTY);
        radio.set_speed(0, FanSet::Duty(40.0), t0).unwrap();
        // Set every second, as fan control does. (These fans never report their speed,
        // so it is sent again and again.)
        for s in 1..=12 {
            radio.set_speed(0, FanSet::Duty(40.0), at(s * 1000)).unwrap();
            radio.service(at(s * 1000));
        }
        assert!(pwms(&fake).iter().all(|p| *p == quiet), "{:?}", pwms(&fake));
        assert_eq!(radio.reading(0, at(12_000)).1, Some(40.0));
        fake.clear();
        // Fan control stops: the old duty stays for 10 s...
        for s in 13..=21 {
            radio.service(at(s * 1000));
        }
        assert!(pwms(&fake).iter().all(|p| *p == quiet));
        // ...then full speed at once, and it stays.
        fake.clear();
        radio.service(at(22_000));
        assert_eq!(pwms(&fake), [full]);
        for k in 1..=6 {
            radio.service(at(22_000 + k * 500));
        }
        assert_eq!(pwms(&fake), [full; 4]);
        assert_eq!(radio.reading(0, at(25_000)).1, Some(STALE_DUTY), "shown as it runs");
        // Fan control is back with the same duty: it goes out at once.
        fake.clear();
        radio.set_speed(0, FanSet::Duty(40.0), at(25_100)).unwrap();
        assert_eq!(pwms(&fake), [quiet]);
        assert_eq!(radio.reading(0, at(25_100)).1, Some(40.0));
        // Handed back or released: nothing more, stale or not.
        radio.set_speed(0, FanSet::Hardware, at(25_200)).unwrap();
        fake.clear();
        for s in 26..=60 {
            radio.service(at(s * 1000));
        }
        assert!(pwms(&fake).is_empty());
    }

    /// A water block with fans on a fake controller, its lighting not started: nobody
    /// has read the list since the opening.
    fn cooler(t0: Instant) -> (Radio<Fake>, Fake) {
        let mut rec = rec([3; 6], MASTER, 8, 2, 2, 41);
        (rec[18], rec[27]) = (11, 30);
        let fake = Fake::new(MASTER, vec![rec]);
        let mut radio = Radio::new(fake.clone(), "test");
        radio.connect().unwrap();
        let rec = radio.table()[0].rec.clone();
        radio.add_cluster(&rec, "HydroShift", Control { fans: Some(10), pump: Some(WaterBlock::Square) });
        radio.service(t0);
        fake.clear();
        (radio, fake)
    }

    /// The speeds sent, the fans' and the pump's.
    fn speeds(fake: &Fake) -> (Vec<u8>, usize) {
        let pump = fake.frames().iter().filter(|f| f.2[1] == protocol::RF_AIO_PARAMS).count();
        (pwms(fake), pump)
    }

    #[test]
    fn a_line_is_let_go_of_once_its_speed_is_out() {
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        let (mut radio, fake) = cooler(t0);
        let heard = std::mem::take(&mut fake.state().records);
        let run = |radio: &mut Radio<Fake>, ms: std::ops::Range<u64>| {
            for k in ms.step_by(100) {
                radio.service(at(k));
            }
        };
        // Not heard since a while: nothing goes out, and nobody hears otherwise.
        for (line, speed) in [(Line::Fans, 100.0), (Line::Pump, 60.0)] {
            radio.set_line(0, line, FanSet::Duty(speed), at(5000)).unwrap();
            assert!(matches!(radio.set_line(0, line, FanSet::Release, at(5000)), Err(DeviceError::Io(_))));
        }
        // The service has given up. It is heard again much later: they get what they
        // were to be left at, and that is all.
        run(&mut radio, 5000..60_000);
        assert_eq!(speeds(&fake), (vec![], 0));
        let wire = radio.clusters[0].wire(Line::Pump, 60.0);
        assert!(matches!(radio.clusters[0].pump_speed.speed, Speed::Duty { wire: w, .. } if w == wire));
        assert!(!radio.clusters[0].pump_speed.stale && !radio.clusters[0].fan_speed.stale);
        fake.state().records = heard.clone();
        run(&mut radio, 60_000..61_000);
        assert_eq!(speeds(&fake), (vec![255; LAST_SENDS], LAST_SENDS));
        assert!(!radio.busy());
        fake.clear();
        run(&mut radio, 61_000..90_000);
        assert!(fake.frames().is_empty());

        // Set again before that, it is held as ever.
        fake.state().records.clear();
        radio.set_speed(0, FanSet::Duty(20.0), at(90_000)).unwrap();
        assert!(radio.set_speed(0, FanSet::Release, at(90_000)).is_err());
        radio.set_speed(0, FanSet::Duty(30.0), at(90_100)).unwrap();
        fake.state().records = heard;
        run(&mut radio, 90_100..92_500);
        assert_eq!(speeds(&fake).0, vec![76; 3], "at once, then every second");
        // Heard: gone out by the time the service hears that it is done.
        fake.clear();
        radio.set_speed(0, FanSet::Duty(50.0), at(92_500)).unwrap();
        radio.set_speed(0, FanSet::Release, at(92_500)).unwrap();
        assert_eq!(speeds(&fake).0, vec![127; 1 + LAST_SENDS]);
        assert!(!radio.busy());
        // A frame that fails keeps it, and isn't noted as sent.
        radio.set_speed(0, FanSet::Duty(50.0), at(92_600)).unwrap();
        fake.state().fail = Some(|| DeviceError::Io("pipe".into()));
        assert!(radio.set_speed(0, FanSet::Release, at(92_600)).is_err());
        assert!(radio.busy());
        fake.state().fail = None;
        radio.set_speed(0, FanSet::Release, at(92_700)).unwrap();
        assert!(!radio.busy());
        // A controller that was given up isn't asked any more.
        radio.set_speed(0, FanSet::Duty(50.0), at(92_800)).unwrap();
        radio.give_up("gone");
        fake.clear();
        radio.set_speed(0, FanSet::Release, at(92_800)).unwrap();
        assert!(fake.frames().is_empty());
    }

    #[test]
    fn a_frame_still_going_out_is_not_read_yet() {
        let fake = Fake::default();
        let frame = [7u8; RF_DATA];
        let mut io = fake.clone();
        let packets = protocol::rf_packets(&frame, 8, 1);
        for p in &packets {
            io.write(Dongle::Tx, p).unwrap();
        }
        // The next frame's first two packets: the radio thread is between them.
        for p in &packets[..2] {
            io.write(Dongle::Tx, p).unwrap();
        }
        assert_eq!(fake.frames(), [(8, 1, frame)]);
        // A frame cut short (its write failed) is skipped, the next one read.
        for p in &packets {
            io.write(Dongle::Tx, p).unwrap();
        }
        assert_eq!(fake.frames().len(), 2);
    }

    #[test]
    fn clusters_without_fan_control_never_get_a_speed() {
        // A fan type no driver knows (200).
        let fake = Fake::new(MASTER, vec![rec([1; 6], MASTER, 8, 1, 2, 200)]);
        let mut radio = Radio::new(fake.clone(), "test");
        radio.connect().unwrap();
        let r = radio.table()[0].rec.clone();
        let i = radio.add_cluster(&r, "Wireless fans", Control::default());
        radio.start(i);
        fake.clear();
        let t0 = Instant::now();
        assert!(matches!(
            radio.set_speed(i, FanSet::Duty(60.0), t0),
            Err(DeviceError::Unsupported(_))
        ));
        // Handing back and releasing are fine: they send nothing anyway.
        radio.set_speed(i, FanSet::Hardware, t0).unwrap();
        radio.set_speed(i, FanSet::Release, t0).unwrap();
        // Its lighting goes out as any cluster's.
        radio.set_frame(i, vec![7; 2 * 26 * 3]);
        for k in 0..6 {
            radio.service(t0 + Duration::from_millis(500 * k));
        }
        let frames = fake.frames();
        assert!(frames.iter().all(|f| f.2[1] != protocol::RF_PWM));
        assert!(frames.iter().any(|f| f.2[1] == RF_SET_RGB));
        assert_eq!(radio.reading(i, t0).1, None);
    }

    #[test]
    fn fans_swapped_for_another_type_get_nothing_more() {
        let (mut radio, fake) = connected(vec![rec([1; 6], MASTER, 8, 1, 2, 36)]);
        let t0 = Instant::now();
        radio.set_speed(0, FanSet::Duty(50.0), t0).unwrap();
        assert!(fake.frames().iter().any(|f| f.2[1] == protocol::RF_PWM));
        // Another SL-INF Wireless type changes nothing.
        fake.state().records = vec![rec([1; 6], MASTER, 8, 1, 2, 38)];
        fake.clear();
        radio.set_frame(0, vec![1; 88 * 3]);
        for k in 0..4 {
            radio.service(t0 + Duration::from_millis(500 * k));
        }
        let frames = fake.frames();
        assert!(frames.iter().any(|f| f.2[1] == protocol::RF_PWM));
        assert!(frames.iter().any(|f| f.2[1] == RF_SET_RGB));
        // Another kind of fan: neither its speed nor frames made for SL-INF fans.
        fake.state().records = vec![rec([1; 6], MASTER, 8, 1, 2, 42)];
        radio.service(t0 + Duration::from_millis(2500));
        fake.clear();
        radio.set_frame(0, vec![2; 88 * 3]);
        for k in 0..8 {
            radio.service(t0 + Duration::from_millis(3000 + 500 * k));
        }
        let frames = fake.frames();
        assert!(
            frames.iter().all(|f| f.2[1] == protocol::RF_CLOCK),
            "{:?}",
            frames.iter().map(|f| f.2[1]).collect::<Vec<_>>()
        );
    }

    /// A reach of the test's own (the process has one), so no other test's
    /// reopening counts against its ten minutes.
    fn own_reach() -> &'static Reach {
        Box::leak(Box::new(Reach::new(|| Some(true))))
    }

    /// `n` list reads, half a second apart, from `t`.
    fn reads(radio: &mut Radio<Fake>, t: Instant, n: u64) {
        for k in 0..n {
            radio.service(t + Duration::from_millis(500 * k));
        }
    }

    /// Fans heard only after the controller was opened (after a sleep that cut their
    /// power, or added since) have it opened anew, so they are lit; never again and
    /// again: at most once in ten minutes for the whole process.
    #[test]
    fn fans_heard_late_have_the_controller_opened_anew_at_most_every_ten_minutes() {
        let reach = own_reach();
        let late = |fake: &Fake| {
            fake.state().records = vec![rec([1; 6], MASTER, 8, 1, 3, 37), rec([2; 6], MASTER, 8, 2, 3, 37)];
        };
        let (mut radio, fake) = connected(vec![rec([1; 6], MASTER, 8, 1, 3, 37)]);
        radio.reach = reach;
        late(&fake);
        let t0 = Instant::now();
        reads(&mut radio, t0, u64::from(LATE_AFTER) - 1);
        assert!(radio.failure().is_none());
        radio.service(t0 + Duration::from_millis(500 * u64::from(LATE_AFTER - 1)));
        assert!(matches!(radio.failure(), Some(DeviceError::Disconnected)));
        // Opened anew with the fans there: they get a cluster, nothing more happens.
        let (mut radio, fake) = connected(vec![rec([1; 6], MASTER, 8, 1, 3, 37), rec([2; 6], MASTER, 8, 2, 3, 37)]);
        radio.reach = reach;
        reads(&mut radio, t0, 10);
        assert!(radio.failure().is_none());
        // Another device that comes and goes within the ten minutes waits for them.
        fake.state().records.push(rec([3; 6], MASTER, 8, 3, 3, 37));
        reads(&mut radio, t0 + Duration::from_secs(10), 10);
        assert!(radio.failure().is_none());
        reads(&mut radio, t0 + super::super::reach::REOPEN_EVERY + Duration::from_secs(5), 1);
        assert!(matches!(radio.failure(), Some(DeviceError::Disconnected)));
    }

    /// Only what opening it anew would light counts, so it can't go round in a loop.
    #[test]
    fn devices_it_cant_light_or_didnt_light_when_opened_never_have_it_opened_anew() {
        // Fans of a type its SL-INF test clusters leave alone, heard when it was opened.
        let (mut radio, fake) = connected(vec![rec([1; 6], MASTER, 8, 1, 3, 37), rec([2; 6], MASTER, 8, 2, 3, 99)]);
        let mut unknown = rec([3; 6], MASTER, 8, 3, 3, 37);
        unknown[18] = 99;
        let mut records = fake.state().records.clone();
        records.extend([
            // A device of a kind it doesn't know.
            unknown,
            // Fans bound to another controller, and to none.
            rec([4; 6], OTHER, 8, 4, 3, 37),
            rec([5; 6], [0; 6], 8, 5, 3, 37),
            // A receiver without fans.
            rec([6; 6], MASTER, 8, 6, 0, 37),
        ]);
        fake.state().records = records;
        reads(&mut radio, Instant::now(), 10);
        assert!(radio.failure().is_none());
    }

    /// A started cluster that reports other fans than it was opened with for three
    /// reads in a row has the controller opened anew; one turned off in Candela, or a
    /// read or two, doesn't.
    #[test]
    fn a_cluster_with_other_fans_has_the_controller_opened_anew_unless_it_is_turned_off() {
        let other = |fake: &Fake, fans: u8| fake.state().records = vec![rec([1; 6], MASTER, 8, 1, fans, 37)];
        let t0 = Instant::now();
        let (mut radio, fake) = connected(vec![rec([1; 6], MASTER, 8, 1, 3, 37)]);
        // Turned off in Candela, its speed still held: never.
        radio.stop(0);
        radio.set_speed(0, FanSet::Duty(50.0), t0).unwrap();
        other(&fake, 4);
        reads(&mut radio, t0, 10);
        assert!(radio.failure().is_none());
        // Started: two reads, one as before, two again: not three in a row.
        radio.start(0);
        let t1 = t0 + Duration::from_secs(10);
        reads(&mut radio, t1, 2);
        other(&fake, 3);
        reads(&mut radio, t1 + Duration::from_secs(2), 1);
        other(&fake, 4);
        reads(&mut radio, t1 + Duration::from_secs(4), 2);
        assert!(radio.failure().is_none());
        radio.service(t1 + Duration::from_secs(6));
        assert!(matches!(radio.failure(), Some(DeviceError::Disconnected)));
        assert!(radio.warning(0, t1 + Duration::from_secs(6)).unwrap().contains("Reconnect does it at once"));
    }

    /// Every speed frame's four PWMs sent so far.
    fn slots(fake: &Fake) -> Vec<[u8; 4]> {
        let speeds = fake.frames().into_iter().filter(|f| f.2[1] == protocol::RF_PWM);
        speeds.map(|f| f.2[17..21].try_into().unwrap()).collect()
    }

    /// The owner's log of 2026-12-28: "now reports device type 0, 0 fan(s) of type 37",
    /// with everything else in place. Taken at its word, every fan got a PWM of 0.
    #[test]
    fn a_group_that_reports_no_fans_for_a_moment_is_never_told_to_stop() {
        // With its receiver on the right (13), as with none; its types kept or lost.
        for (raw, types) in [(3, 37), (13, 37), (3, 0)] {
            let (mut radio, fake) = connected(vec![rec([1; 6], MASTER, 8, 1, raw, 37)]);
            let t0 = Instant::now();
            let at = |ms: u64| t0 + Duration::from_millis(ms);
            let half = protocol::pwm_for(50.0, SL_INF_MIN_DUTY);
            radio.set_speed(0, FanSet::Duty(50.0), t0).unwrap();
            radio.service(t0);
            fake.state().records = vec![rec([1; 6], MASTER, 8, 1, 0, types)];
            fake.clear();
            // Its speed goes on, a new one too, and its lighting.
            for k in 1..=4 {
                radio.service(at(500 * k));
            }
            assert_eq!(slots(&fake), [[half, half, half, 0]; 2], "raw count {raw}, types {types}");
            let more = protocol::pwm_for(70.0, SL_INF_MIN_DUTY);
            radio.set_speed(0, FanSet::Duty(70.0), at(2100)).unwrap();
            assert_eq!(slots(&fake).last(), Some(&[more, more, more, 0]));
            radio.set_frame_at(0, vec![9; 3 * 44 * 3], at(2200));
            for k in 0..4 {
                radio.service(at(2500 + 200 * k));
            }
            assert!(fake.frames().iter().any(|f| f.2[1] == RF_SET_RGB));
            assert!(slots(&fake).iter().all(|p| p[..3].iter().all(|&b| b >= half)), "{:?}", slots(&fake));
            // Nothing to say yet: a moment without fans is the receiver's noise.
            assert_eq!(radio.warning(0, at(3100)), None);
        }
    }

    #[test]
    fn a_group_without_fans_for_long_says_so_until_they_are_back() {
        let (mut radio, fake) = connected(vec![rec([1; 6], MASTER, 8, 1, 3, 37)]);
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        radio.set_speed(0, FanSet::Duty(50.0), t0).unwrap();
        fake.state().records = vec![rec([1; 6], MASTER, 8, 1, 0, 37)];
        for k in 0..u64::from(NO_FANS_AFTER) - 1 {
            radio.service(at(500 * k));
        }
        assert_eq!(radio.warning(0, at(4100)), None);
        radio.set_speed(0, FanSet::Duty(50.0), at(4500)).unwrap();
        radio.service(at(4500));
        let w = radio.warning(0, at(4600)).unwrap();
        assert!(w.contains("reports no fans (it had 3)"), "{w}");
        fake.state().records = vec![rec([1; 6], MASTER, 8, 1, 3, 37)];
        radio.service(at(5000));
        assert_eq!(radio.warning(0, at(5100)), None);
    }

    /// Sent back to its place while it reports no fans, it isn't told to stop either.
    #[test]
    fn a_rebind_while_no_fans_are_reported_keeps_their_speed() {
        let (mut radio, fake) = connected(vec![rec([1; 6], MASTER, 8, 2, 3, 37)]);
        let t0 = Instant::now();
        let half = protocol::pwm_for(50.0, SL_INF_MIN_DUTY);
        radio.set_speed(0, FanSet::Duty(50.0), t0).unwrap();
        radio.service(t0);
        fake.state().records = vec![rec([1; 6], MASTER, 8, 20, 0, 37)];
        fake.clear();
        for k in 1..=4 {
            radio.service(t0 + Duration::from_millis(500 * k));
        }
        let sent = rebinds(&fake);
        assert!(!sent.is_empty());
        assert!(sent.iter().all(|(_, f)| f[17..21] == [half, half, half, 0]), "{:?}", &sent[0].1[14..21]);
    }

    #[test]
    fn devices_of_other_masters_or_odd_addresses_are_never_addressed() {
        let (mut radio, fake) = connected(vec![rec([1; 6], MASTER, 8, 1, 3, 36)]);
        let t0 = Instant::now();
        radio.set_speed(0, FanSet::Duty(60.0), t0).unwrap();
        radio.set_frame(0, vec![1; 132 * 3]);
        fake.clear();
        // Now it reports another master: no speed, no lighting, only broadcasts.
        fake.state().records = vec![rec([1; 6], OTHER, 8, 1, 3, 36)];
        for k in 0..8 {
            radio.service(t0 + Duration::from_millis(500 * k));
        }
        let frames = fake.frames();
        assert!(
            frames.iter().all(|f| f.2[1] == protocol::RF_CLOCK),
            "{:?}",
            frames.iter().map(|f| f.2[1]).collect::<Vec<_>>()
        );
        // A device bound here at a receiver slot L-Connect never hands out, or on
        // another channel, gets no speed or lighting either: only, with "Put it
        // back" (on by default), the rebind, broadcast; with it off, nothing.
        for put_back in [true, false] {
            radio.set_put_back(0, put_back);
            for (k0, bad) in [rec([1; 6], MASTER, 8, 0x47, 3, 36), rec([1; 6], MASTER, 9, 1, 3, 36)].into_iter().enumerate() {
                radio.clusters[0].moved = None;
                fake.state().records = vec![bad];
                fake.clear();
                let from = 4000 + 10_000 * (k0 as u64 + 2 * u64::from(put_back));
                for k in 0..8 {
                    radio.service(t0 + Duration::from_millis(from + 500 * k));
                }
                let frames = fake.frames();
                assert!(frames.iter().all(|f| f.2[1] == protocol::RF_CLOCK || (put_back && f.1 == BROADCAST && f.2[1] == protocol::RF_PWM)));
                assert_eq!(frames.iter().any(|f| f.2[1] == protocol::RF_PWM), put_back);
            }
        }
    }

    /// The rebinds sent so far: (channel sent on, the frame).
    fn rebinds(fake: &Fake) -> Vec<(u8, [u8; RF_DATA])> {
        fake.frames()
            .into_iter()
            .filter(|f| f.1 == BROADCAST && f.2[1] == protocol::RF_PWM)
            .map(|f| (f.0, f.2))
            .collect()
    }

    #[test]
    fn a_device_that_latched_the_clock_filler_is_sent_back_and_nothing_is_saved() {
        // The owner's case: bound here, on channel 8 at slot 1, then reporting
        // channel 20 and slot 20 (0x14, the clock frame's filler).
        let (mut radio, fake) = connected(vec![
            rec([1; 6], MASTER, 8, 1, 3, 36),
            rec([2; 6], MASTER, 8, 2, 3, 36),
        ]);
        let t0 = Instant::now();
        radio.service(t0);
        assert_eq!(radio.warning(0, t0), None);
        fake.state().records = vec![rec([1; 6], MASTER, 20, 20, 3, 36), rec([2; 6], MASTER, 8, 2, 3, 36)];
        fake.clear();
        let at = |k: u64| t0 + Duration::from_millis(500 * k);
        // Two odd reads: not believed yet, nothing sent, no warning.
        for k in 1..=2 {
            radio.service(at(k));
        }
        assert!(rebinds(&fake).is_empty());
        assert_eq!(radio.warning(0, at(2)), None);
        // The third: believed, sent back.
        radio.service(at(3));
        let sent = rebinds(&fake);
        let on: Vec<u8> = sent.iter().map(|s| s.0).collect();
        assert_eq!(on, [[20; REBIND_REPEATS], [8; REBIND_REPEATS]].concat(), "where it says it is, then here");
        let pwms = sent[0].1[17..21].to_vec();
        for (_, f) in &sent {
            assert_eq!(f[..2], [protocol::RF_SELECT, protocol::RF_PWM]);
            assert_eq!((f[2..8].to_vec(), f[8..14].to_vec()), ([1u8; 6].to_vec(), MASTER.to_vec()));
            assert_eq!((f[14], f[15], f[16]), (1, 8, 1), "its old slot, the controller's channel, its index");
            assert_eq!(f[17..21].to_vec(), pwms);
            assert!(f[21..].iter().all(|&b| b == 0));
        }
        assert!(pwms.iter().all(|&p| p == 0 || p >= protocol::LOWEST_PWM));
        let gaps = fake.state().pauses.iter().filter(|&&d| d == REBIND_GAP).count();
        assert_eq!(gaps, 2 * REBIND_REPEATS - 1, "six sends on each, 30 ms apart");
        let w = radio.warning(0, at(3)).unwrap();
        assert!(w.contains("channel 20 and receiver slot 20"), "{w}");
        assert!(w.contains("try 1 of 5"), "{w}");
        assert_eq!(radio.warning(1, at(3)), None, "the other device is fine");
        // It stays put: tried again 2, 4, 8 and 16 s later, then, 32 s after the
        // fifth try, once a minute for as long as it is away.
        let mut tries = vec![at(3)];
        let mut n = sent.len();
        for k in 4..=500 {
            radio.service(at(k));
            let now = rebinds(&fake).len();
            if now > n {
                assert_eq!(now - n, 2 * REBIND_REPEATS);
                tries.push(at(k));
                n = now;
            }
        }
        let waits: Vec<u64> = tries.windows(2).map(|w| (w[1] - w[0]).as_secs()).collect();
        assert_eq!(waits, [2, 4, 8, 16, 32, 60, 60, 60]);
        let w = radio.warning(0, at(500)).unwrap();
        assert!(w.contains("Check that its fans turn") && w.contains("keeps trying") && w.contains("L-Connect"), "{w}");
        assert_eq!(radio.warning(0, at(300)), Some(w), "steady words");
        // Never anything saved, never anything else the sources warn about.
        let frames = fake.frames();
        assert!(frames.iter().all(|f| !protocol::NEVER_SENT.contains(&f.2[1])));
        // Nothing addressed to it while it is away.
        assert!(!frames.iter().any(|f| f.1 == 20 || (f.1 != BROADCAST && f.2[2..8] == [1; 6])));
        // Back (here after a power cycle): its warning goes, its speed resumes.
        radio.set_speed(0, FanSet::Duty(60.0), at(500)).unwrap();
        fake.state().records = vec![rec([1; 6], MASTER, 8, 1, 3, 36), rec([2; 6], MASTER, 8, 2, 3, 36)];
        fake.clear();
        for k in 501..=504 {
            radio.service(at(k));
        }
        assert_eq!(radio.warning(0, at(504)), None);
        let frames = fake.frames();
        assert!(frames.iter().any(|f| (f.0, f.1) == (8, 1) && f.2[1] == protocol::RF_PWM && f.2[2..8] == [1; 6]));
        assert!(rebinds(&fake).is_empty());
    }

    #[test]
    fn a_rebind_takes_a_free_slot_and_stops_when_the_device_is_back() {
        // No slot known for it here: the first free one after the highest in use.
        let (mut radio, fake) = connected(vec![rec([2; 6], MASTER, 8, 3, 3, 36)]);
        let cluster = protocol::parse_record(&rec([1; 6], MASTER, 20, 20, 3, 36)).unwrap();
        let idx = radio.add_cluster(&cluster, "SL-INF Wireless", SL_INF);
        radio.start(idx);
        fake.state().records = vec![rec([2; 6], MASTER, 8, 3, 3, 36), rec([1; 6], MASTER, 20, 20, 3, 36)];
        let t0 = Instant::now();
        for k in 0..3 {
            radio.service(t0 + Duration::from_millis(500 * k));
        }
        let sent = rebinds(&fake);
        assert_eq!(sent.len(), 2 * REBIND_REPEATS);
        assert_eq!((sent[0].1[14], sent[0].1[15], sent[0].1[16]), (4, 8, 2));
        // It answers the first try: no second one.
        fake.state().records = vec![rec([2; 6], MASTER, 8, 3, 3, 36), rec([1; 6], MASTER, 8, 4, 3, 36)];
        for k in 3..40 {
            radio.service(t0 + Duration::from_millis(500 * k));
        }
        assert_eq!(rebinds(&fake).len(), 2 * REBIND_REPEATS);
        assert_eq!(radio.warning(idx, t0 + Duration::from_secs(20)), None);
        // A device on a channel no dongle can use gets it on the controller's.
        fake.state().records = vec![rec([2; 6], MASTER, 8, 3, 3, 36), rec([1; 6], MASTER, 0x47, 4, 3, 36)];
        fake.clear();
        for k in 40..43 {
            radio.service(t0 + Duration::from_millis(500 * k));
        }
        let sent = rebinds(&fake);
        assert_eq!(sent.len(), REBIND_REPEATS);
        assert!(sent.iter().all(|(on, f)| *on == 8 && (f[14], f[15]) == (4, 8)));
    }

    #[test]
    fn with_put_back_off_a_moved_device_is_only_reported() {
        let (mut radio, fake) = connected(vec![rec([1; 6], MASTER, 8, 1, 3, 36)]);
        radio.set_put_back(0, false);
        fake.state().records = vec![rec([1; 6], MASTER, 20, 20, 3, 36)];
        let t0 = Instant::now();
        for k in 0..60 {
            radio.service(t0 + Duration::from_millis(500 * k));
        }
        assert!(rebinds(&fake).is_empty());
        assert!(fake.frames().iter().all(|f| f.2[1] == protocol::RF_CLOCK));
        let w = radio.warning(0, t0 + Duration::from_secs(30)).unwrap();
        assert!(w.contains("channel 20") && w.contains("Turn on \"Put it back\""), "{w}");
        // Turned on: sent back at the next read.
        radio.set_put_back(0, true);
        radio.service(t0 + Duration::from_secs(31));
        assert_eq!(rebinds(&fake).len(), 2 * REBIND_REPEATS);
    }

    /// The clock broadcast as it is now leaves a group that takes its bytes on the
    /// controller's channel, at slot 20: one rebind there brings it back.
    #[test]
    fn a_device_that_takes_the_clocks_bytes_is_sent_back_on_its_own_channel() {
        let (mut radio, fake) = connected(vec![rec([1; 6], MASTER, 8, 1, 3, 36)]);
        let t0 = Instant::now();
        radio.service(t0);
        let clock = protocol::clock_frame(&MASTER, 8);
        fake.state().records = vec![rec([1; 6], MASTER, clock[15], clock[14], 3, 36)];
        fake.clear();
        for k in 1..=3 {
            radio.service(t0 + Duration::from_millis(500 * k));
        }
        let sent = rebinds(&fake);
        assert_eq!(sent.len(), REBIND_REPEATS, "one channel, the controller's");
        assert!(sent.iter().all(|(on, f)| *on == 8 && (f[14], f[15]) == (1, 8)));
        fake.state().records = vec![rec([1; 6], MASTER, 8, 1, 3, 36)];
        radio.service(t0 + Duration::from_secs(2));
        assert_eq!(radio.warning(0, t0 + Duration::from_secs(2)), None);
    }

    #[test]
    fn warnings_say_when_a_device_is_quiet_or_bound_elsewhere() {
        let (mut radio, fake) = connected(vec![rec([1; 6], MASTER, 8, 1, 3, 36)]);
        let t0 = Instant::now();
        radio.service(t0);
        assert_eq!(radio.warning(0, t0), None);
        fake.state().records = vec![rec([1; 6], OTHER, 8, 1, 3, 36)];
        radio.service(t0 + Duration::from_millis(500));
        let w = radio.warning(0, t0 + Duration::from_millis(500)).unwrap();
        assert!(w.contains("another controller") && w.contains("L-Connect"), "{w}");
        fake.state().records = vec![];
        let later = t0 + Duration::from_secs(10);
        radio.service(later);
        let w = radio.warning(0, later).unwrap();
        assert!(w.starts_with("Not heard for more than 3 s"), "{w}");
        assert_eq!(radio.warning(0, later + Duration::from_secs(5)).as_deref(), Some(w.as_str()), "steady words");
    }

    #[test]
    fn a_device_that_follows_the_motherboard_warns_until_sync_is_off() {
        let synced = |on: bool| {
            let mut r = rec([1; 6], MASTER, 8, 1, 3, 36);
            r[28] = if on { r[28] | 0x40 } else { r[28] & !0x40 };
            r
        };
        let (mut radio, fake) = connected(vec![synced(false)]);
        let t0 = Instant::now();
        radio.service(t0);
        assert_eq!(radio.warning(0, t0), None);
        fake.state().records = vec![synced(true)];
        radio.service(t0 + Duration::from_millis(500));
        assert_eq!(radio.warning(0, t0 + Duration::from_millis(500)).as_deref(), Some(MB_LIGHT), "turned on later");
        fake.state().records = vec![synced(false)];
        radio.service(t0 + Duration::from_secs(1));
        assert_eq!(radio.warning(0, t0 + Duration::from_secs(1)), None, "gone once it is off");
    }

    /// What the driver of the FLEX fans' own USB cable goes by.
    #[test]
    fn it_tells_which_devices_it_drives() {
        let reach: &'static Reach = Box::leak(Box::new(Reach::new(|| Some(true))));
        let (a, b) = ([1; 6], [2; 6]);
        let record = |master, channel, kind| rec(a, master, channel, 1, 2, kind);
        let fake = Fake::new(MASTER, vec![record(MASTER, 8, 53), rec(b, MASTER, 8, 2, 2, 53)]);
        let mut radio = Radio::new(fake.clone(), "test");
        radio.reach = reach;
        radio.connect().unwrap();
        let recs: Vec<Record> = radio.table().iter().map(|h| h.rec.clone()).collect();
        let t0 = Instant::now();
        let at = |s: u64| t0 + Duration::from_secs(s);
        for r in &recs {
            radio.add_cluster(r, "UNI FAN TL FLEX", SL_INF);
        }
        let driven = |s| reach.why_silent(&a, &MASTER, at(s)).is_some();
        // Until one of its devices starts, the controller may still be another program's.
        assert!(driven(0));
        // Hearing one that isn't started doesn't count.
        radio.start(1);
        radio.service(at(5));
        assert!(!driven(5));
        // Started: driven as long as it is heard where the radio can send to it.
        radio.start(0);
        for (then, now, heard) in [
            (20, Some(record(MASTER, 8, 53)), true),
            (40, None, false),
            (60, Some(record(MASTER, 8, 54)), true),
            (80, Some(record(MASTER, 20, 53)), false),
            (100, Some(record(OTHER, 8, 53)), false),
            (120, Some(record(MASTER, 8, 59)), false),
            (140, Some(record(MASTER, 8, 53)), true),
        ] {
            fake.state().records = now.into_iter().chain([rec(b, MASTER, 8, 2, 2, 53)]).collect();
            radio.service(at(then));
            assert_eq!((driven(then), driven(then + 9)), (heard, heard), "at {then} s");
            assert!(!driven(then + 10), "at {then} s");
        }
        radio.stop(0);
        assert!(!driven(140));
        // Let go of after it was used, the controller may be another program's.
        radio.let_go();
        assert!(driven(140));
        radio.give_up("unplugged");
        radio.let_go();
        assert!(!driven(140));
        reach.elsewhere(true);
        Radio { reach, ..Radio::new(fake, "never started") }.let_go();
        assert!(!driven(140));
    }

    #[test]
    fn the_rate_line_says_what_reached_the_cluster() {
        let (mut radio, fake) = connected(vec![rec([1; 6], MASTER, 8, 1, 3, 36)]);
        let t0 = Instant::now();
        radio.clusters[0].tally.since = t0;
        radio.clusters[0].tally.live = 30;
        radio.clusters[0].tally.speeds = 10;
        radio.clusters[0].tally.reads = 20;
        let playback = radio.playback(0, t0);
        let line = radio.clusters[0].tally.line(t0 + Duration::from_secs(10), &playback).unwrap();
        assert!(line.starts_with("3.0 live uploads a second over 10 s"), "{line}");
        assert!(line.contains("10 speed frames, 0 of them a new speed"), "{line}");
        assert!(line.contains("not reachable at 0 of 20 device-list reads, no fans reported at 0,"), "{line}");
        // A speed that changes is told from one sent again, and a read without fans counts.
        radio.set_speed(0, FanSet::Duty(50.0), t0).unwrap();
        radio.set_speed(0, FanSet::Duty(50.0), t0).unwrap();
        radio.set_speed(0, FanSet::Duty(60.0), t0).unwrap();
        fake.state().records = vec![rec([1; 6], MASTER, 8, 1, 0, 36)];
        radio.service(t0 + Duration::from_millis(600));
        fake.state().records = vec![rec([1; 6], MASTER, 8, 1, 3, 36)];
        radio.service(t0 + Duration::from_millis(1100));
        let line = radio.clusters[0].tally.line(t0 + Duration::from_secs(20), &playback).unwrap();
        assert!(line.contains("3 speed frames, 1 of them a new speed, 1 because it reported another"), "{line}");
        assert!(line.contains("no fans reported at 1,"), "{line}");
    }

    #[test]
    fn a_device_gone_quiet_is_dropped_and_the_order_closes_up() {
        let (mut radio, fake) = connected(vec![
            rec([1; 6], MASTER, 8, 1, 1, 36),
            rec([2; 6], MASTER, 8, 2, 1, 36),
        ]);
        assert_eq!(radio.bind_index(&[2; 6]), Some(2));
        fake.state().records = vec![rec([2; 6], MASTER, 8, 2, 1, 36)];
        let t0 = Instant::now();
        for k in 0..29 {
            radio.service(t0 + Duration::from_millis(500 * k));
        }
        assert_eq!(radio.bind_index(&[2; 6]), Some(2), "kept for 30 reads");
        assert_eq!(
            radio.reading(0, t0 + Duration::from_secs(14)).0,
            None,
            "stale: no speed shown"
        );
        radio.service(t0 + Duration::from_millis(500 * 29));
        assert_eq!(radio.bind_index(&[2; 6]), Some(1));
        assert_eq!(radio.bind_index(&[1; 6]), None);
        // Back: appended at the end, numbered last.
        fake.state().records = vec![
            rec([2; 6], MASTER, 8, 2, 1, 36),
            rec([1; 6], MASTER, 8, 1, 1, 36),
        ];
        radio.service(t0 + Duration::from_secs(16));
        assert_eq!(
            (radio.bind_index(&[2; 6]), radio.bind_index(&[1; 6])),
            (Some(1), Some(2))
        );
    }

    #[test]
    fn frames_are_uploaded_paced_and_confirmed() {
        let (mut radio, fake) = connected(vec![rec([1; 6], MASTER, 8, 4, 2, 36)]);
        let raw: Vec<u8> = (0..88u32)
            .flat_map(|i| [i as u8, 2 * i as u8, 255 - i as u8])
            .collect();
        let t0 = Instant::now();
        radio.set_frame(0, raw.clone());
        radio.service(t0);
        let frames = fake.frames();
        let rgb: Vec<_> = frames.iter().filter(|f| f.2[1] == RF_SET_RGB).collect();
        let up = Upload::new(&raw).unwrap();
        assert_eq!(rgb.len(), HEADER_REPEATS + up.chunks() - 1);
        for (k, (channel, rx, f)) in rgb.iter().enumerate() {
            assert_eq!((*channel, *rx), (8, 4));
            assert_eq!(
                *f,
                up.frame(&[1; 6], &MASTER, k.saturating_sub(HEADER_REPEATS - 1))
            );
        }
        // Pacing: 1 ms after every frame, 20 ms between the descriptor's repeats.
        let pauses = fake.state().pauses.clone();
        assert_eq!(
            pauses.iter().filter(|p| **p == FRAME_PAUSE).count(),
            frames.len()
        );
        assert_eq!(
            pauses.iter().filter(|p| **p == HEADER_PAUSE).count(),
            HEADER_REPEATS - 1
        );
        // Never a save, never a motherboard-sync command.
        assert!(
            frames
                .iter()
                .all(|f| ![protocol::RF_SAVE_CONFIG, protocol::RF_MB_LIGHT_SYNC].contains(&f.2[1]))
        );
        // Not reported as running: sent again at its next turns, twice, the list
        // read first each time in case the fans report it by now; then every
        // second (a still frame).
        let (mut again, mut read) = (Vec::new(), false);
        for ms in (10..=3500).step_by(10) {
            fake.clear();
            radio.service(t0 + Duration::from_millis(ms));
            let mut sent = false;
            for (d, p) in &fake.state().writes {
                if *d == Dongle::Rx {
                    read = true;
                } else if p[0] == protocol::USB_SEND_RF && p[1] == 0 && p[5] == RF_SET_RGB && !sent {
                    assert!(read, "the list read since the last send, before the one at {ms} ms");
                    (sent, read) = (true, false);
                    again.push(ms);
                }
            }
        }
        let apart: Vec<u64> = again.windows(2).map(|w| w[1] - w[0]).collect();
        assert!(
            again.len() == 4 && again[0] <= 400 && apart[0] <= 250 && apart[1..].iter().all(|d| (1000..=1250).contains(d)),
            "{again:?}"
        );
        // From now on the fans run what they hear whole, and report it. The
        // frame is reported once it goes out again; then, the lighting standing
        // still, it goes out again all the same: about 0.3 s later, a second
        // after that, then every 5 s, each time under a new identity of its own
        // (reported in turn), never the one the fans report.
        let fake = fake.with_fans();
        fake.clear();
        let mut sent: Vec<(u64, [u8; 4])> = Vec::new();
        for ms in (3510..=16_000).step_by(10) {
            let running = fake.running([1; 6]);
            fake.clear();
            radio.service(t0 + Duration::from_millis(ms));
            for s in sends(&fake) {
                assert_ne!(Some(s.1), running, "at {ms} ms: an identity the fans report");
                sent.push((ms, s.1));
            }
        }
        let at: Vec<u64> = sent.iter().map(|s| s.0).collect();
        let apart: Vec<u64> = at.windows(2).map(|w| w[1] - w[0]).collect();
        assert!(sent.len() == 5 && sent[0].1 == up.effect, "{sent:?}");
        assert!((300..=600).contains(&apart[0]) && (1000..=1250).contains(&apart[1]), "{at:?}");
        assert!(apart[2..].iter().all(|d| (5000..=5250).contains(d)), "{at:?}");
        let salted = |e: &[u8; 4]| (1..=255).any(|s| up.salted(s).effect == *e);
        assert!(sent[1..].iter().all(|s| salted(&s.1)), "the same lighting: {sent:?}");
        assert!(sent.windows(2).all(|w| w[0].1 != w[1].1), "{sent:?}");
        assert_eq!(fake.running([1; 6]), Some(sent[4].1));
        // It runs something else (a reset): again at once.
        fake.clear();
        fake.state().records[0][20..24].copy_from_slice(&[0x80, 0, 0, 1]);
        for ms in (16_100..=16_800).step_by(100) {
            radio.service(t0 + Duration::from_millis(ms));
        }
        assert!(fake.frames().iter().any(|f| f.2[1] == RF_SET_RGB));
        fake.clear();
        // A frame it already runs is not sent as new.
        radio.service(t0 + Duration::from_millis(17_000));
        radio.set_frame(0, raw.clone());
        radio.service(t0 + Duration::from_millis(17_400));
        assert!(fake.frames().iter().all(|f| f.2[1] != RF_SET_RGB));
    }

    /// A wave over one SL-INF Wireless fan's 44 LEDs, `period` seconds round.
    fn wave(t: f64, period: f64) -> Vec<u8> {
        (0..44)
            .flat_map(|led| {
                let x = (f64::from(led) / 44.0 + t / period).rem_euclid(1.0);
                let ramp = |phase: f64| (255.0 * (0.5 + 0.5 * (std::f64::consts::TAU * (x + phase)).sin())) as u8;
                [ramp(0.0), ramp(1.0 / 3.0), ramp(2.0 / 3.0)]
            })
            .collect()
    }

    /// The frame counts of the lighting uploads' descriptors sent so far.
    fn upload_frame_counts(fake: &Fake) -> Vec<u16> {
        fake.frames()
            .iter()
            .filter(|f| f.2[1] == RF_SET_RGB && f.2[18] == 0)
            .map(|f| u16::from_be_bytes([f.2[25], f.2[26]]))
            .collect()
    }

    #[test]
    fn repeating_lighting_plays_as_a_loop_until_it_changes() {
        let (mut radio, fake) = connected(vec![rec([1; 6], MASTER, 8, 4, 1, 36)]);
        let t0 = Instant::now();
        let at = |t: f64| t0 + Duration::from_secs_f64(t);
        // Eight seconds of a wave that comes round every 2 s, 20 frames a second.
        let mut t = 0.0;
        while t < 8.0 {
            radio.set_frame_at(0, wave(t, 2.0), at(t));
            radio.service(at(t));
            t += 0.05;
        }
        assert!(radio.looping(0), "the wave repeats");
        let counts = upload_frame_counts(&fake);
        let looped = *counts.iter().max().unwrap();
        assert!((20..=40).contains(&looped), "one period as a loop: {counts:?}");
        // The fans report running the loop (its identity, from its descriptor).
        let effect: [u8; 4] = fake
            .frames()
            .iter()
            .rev()
            .find(|f| f.2[1] == RF_SET_RGB && f.2[18] == 0 && u16::from_be_bytes([f.2[25], f.2[26]]) > 1)
            .map(|f| f.2[14..18].try_into().unwrap())
            .unwrap();
        fake.state().records[0][20..24].copy_from_slice(&effect);
        // While it loops, the live frames stay home.
        fake.clear();
        while t < 10.0 {
            radio.set_frame_at(0, wave(t, 2.0), at(t));
            radio.service(at(t));
            t += 0.05;
        }
        assert!(upload_frame_counts(&fake).is_empty(), "the fans play the loop on their own");
        assert!(radio.looping(0));
        // Something else (a game's red flash): live uploads again, at once.
        fake.clear();
        for _ in 0..6 {
            radio.set_frame_at(0, [255, 0, 0].repeat(44), at(t));
            radio.service(at(t));
            t += 0.05;
        }
        assert!(!radio.looping(0));
        assert!(upload_frame_counts(&fake).contains(&1), "a live frame went out");
        // Never a save, never a motherboard-sync command.
        assert!(fake.frames().iter().all(|f| ![protocol::RF_SAVE_CONFIG, protocol::RF_MB_LIGHT_SYNC].contains(&f.2[1])));
    }

    /// After a wave the lighting stands still: the loop ends and the still frame
    /// goes up, for a loop found in the frames and for the engine's cycle, even
    /// when the frame it stops on is one the loop shows at that moment.
    #[test]
    fn a_loop_ends_when_the_lighting_stands_still_and_the_still_frame_goes_up() {
        for (engine, same) in [(false, true), (false, false), (true, true)] {
            let (mut radio, fake) = connected(vec![rec([1; 6], MASTER, 8, 4, 1, 36)]);
            let t0 = Instant::now();
            let at = |t: f64| t0 + Duration::from_secs_f64(t);
            if engine {
                radio.set_frame_at(0, wave(0.0, 2.0), t0);
                radio.offer_cycle(0, Ok(exact_wave(t0)), t0);
            }
            let mut t = 0.0;
            while t < 8.0 {
                radio.set_frame_at(0, wave(t, 2.0), at(t));
                radio.service(at(t));
                t += 0.05;
            }
            assert!(radio.looping(0), "the wave plays as a loop");
            let effect: [u8; 4] = fake
                .frames()
                .iter()
                .rev()
                .find(|f| f.2[1] == RF_SET_RGB && f.2[18] == 0 && u16::from_be_bytes([f.2[25], f.2[26]]) > 1)
                .map(|f| f.2[14..18].try_into().unwrap())
                .unwrap();
            fake.state().records[0][20..24].copy_from_slice(&effect);
            // One last frame, then none (an unchanged frame isn't sent again).
            let still = if same { wave(t, 2.0) } else { [0, 0, 255].repeat(44) };
            radio.set_frame_at(0, still.clone(), at(t));
            if engine {
                // The render loop's next look at the cycle says why there is none.
                radio.offer_cycle(0, Err("the lighting stands still".into()), at(t));
            }
            fake.clear();
            let stopped = t;
            while t < stopped + 1.5 {
                radio.service(at(t));
                t += 0.05;
            }
            let case = format!("engine's cycle: {engine}, stops on the loop's frame: {same}");
            assert!(!radio.looping(0), "{case}: the loop ended");
            let want = Upload::new(&still).unwrap().effect;
            let up = fake.frames().iter().any(|f| f.2[1] == RF_SET_RGB && f.2[18] == 0 && f.2[14..18] == want);
            assert!(up, "{case}: the still frame went up");
        }
    }

    #[test]
    fn loops_fit_the_fans_memory_or_are_not_made() {
        // Two seconds of one fan at 50 ms: 40 frames of 132 bytes compress well
        // under the 12 KB a cluster holds.
        let frames: Vec<live_loop::Frame> = (0..40).map(|k| wave(f64::from(k) * 0.05, 2.0).as_slice().into()).collect();
        let cycle = Cycle { frames, start: Instant::now(), period: Duration::from_secs(2), tolerance: 3.0, seamless: false };
        let up = fit_cycle(&cycle, (0x0012_3456, Instant::now())).unwrap();
        assert_eq!(up.frame_count, 40);
        assert!(up.compressed.len() <= protocol::MAX_COMPRESSED);
        // A 12 s period at 50 ms: still fitted, with fewer frames if it must be.
        let noisy: Vec<live_loop::Frame> = (0..240u32)
            .map(|k| (0..132u32).map(|i| (k.wrapping_mul(2_654_435_761) ^ i.wrapping_mul(40_503)).to_be_bytes()[1]).collect::<Vec<u8>>().into())
            .collect();
        let long = Cycle { frames: noisy, start: Instant::now(), period: Duration::from_secs(12), tolerance: 3.0, seamless: false };
        match fit_cycle(&long, (1 << 20, Instant::now())) {
            Ok(up) => assert!(up.frame_count >= 60 && up.compressed.len() <= protocol::MAX_COMPRESSED),
            Err(e) => assert!(e.contains("compresses") || e.contains("apart"), "{e}"),
        }
    }

    /// The engine's cycle of a 2 s wave over one fan, 20 frames a second, from `start`.
    fn exact_wave(start: Instant) -> Cycle {
        let frames = (0..40).map(|k| wave(f64::from(k) * 0.05, 2.0).as_slice().into()).collect();
        Cycle::exact(frames, start, Duration::from_secs(2))
    }

    #[test]
    fn the_engines_cycle_goes_up_as_a_loop_at_once_and_only_once() {
        let (mut radio, fake) = connected(vec![rec([1; 6], MASTER, 8, 4, 1, 36)]);
        let t0 = Instant::now();
        let at = |t: f64| t0 + Duration::from_secs_f64(t);
        radio.set_frame_at(0, wave(0.0, 2.0), t0);
        radio.offer_cycle(0, Ok(exact_wave(t0)), t0);
        radio.service(t0);
        // No waiting for the live frames to repeat: the loop is the first upload.
        assert!(radio.looping(0));
        let counts = upload_frame_counts(&fake);
        assert!(!counts.is_empty() && counts.iter().all(|&n| n == 40), "{counts:?}");
        assert_eq!(radio.playback(0, t0), Playback::Loop { frames: 40, period_s: 2.0, fps: 20.0, seamless: false });
        let effect: [u8; 4] = fake.frames().iter().find(|f| f.2[1] == RF_SET_RGB).map(|f| f.2[14..18].try_into().unwrap()).unwrap();
        fake.state().records[0][20..24].copy_from_slice(&effect);
        // The live frames follow it: nothing more goes up, and the same cycle
        // offered again (a second lap later) changes nothing.
        fake.clear();
        let mut t = 0.05;
        while t < 4.0 {
            radio.set_frame_at(0, wave(t, 2.0), at(t));
            radio.service(at(t));
            if (t - 2.0).abs() < 0.01 {
                radio.offer_cycle(0, Ok(exact_wave(at(2.0))), at(t));
            }
            if (t - 3.0).abs() < 0.01 {
                // Worked out again, a step of rounding off: the same loop.
                let frames = exact_wave(t0).frames.iter().map(|f| f.iter().map(|b| b.saturating_add(1)).collect::<Vec<u8>>().into()).collect();
                radio.offer_cycle(0, Ok(Cycle::exact(frames, at(4.0), Duration::from_secs(2))), at(t));
            }
            t += 0.05;
        }
        assert!(upload_frame_counts(&fake).is_empty(), "{:?}", upload_frame_counts(&fake));
        assert!(radio.looping(0));
        // The lighting turns to sound: live, saying why.
        radio.offer_cycle(0, Err("the effect reacts to sound".into()), at(t));
        assert!(!radio.looping(0));
        assert_eq!(
            radio.playback(0, at(t)),
            // Nothing went out live lately: it looped.
            Playback::Live { fps: 0.0, max_fps: 5.0, reason: Some("the effect reacts to sound".into()) }
        );
    }

    /// The engine's loop of `layers` (an effect each, blended so) over a cluster of
    /// `fans` fans, in wire order (its frames and its first ones unfaded), and what
    /// the engine said of it.
    fn engine_loop(
        layers: &[(serde_json::Value, candela_core::color::BlendMode)],
        fans: usize,
    ) -> (Vec<Frame>, live_loop::Starts, candela_core::engine::DeviceCycle) {
        use candela_core::scene::{LayerSpec, SceneSpec};
        use candela_core::{Calibration, DeviceKind, Engine, EngineDevice, OutputMode, Placement, ZoneInfo, ZoneLayout};
        let mut e = Engine::new();
        e.set_devices(vec![EngineDevice {
            id: "w".into(),
            kind: DeviceKind::Fan,
            zones: (0..fans).map(|f| ZoneInfo::new(format!("Fan {f}"), 44, ZoneLayout::Ring)).collect(),
            placement: Placement::default(),
            parts: Vec::new(),
            output: OutputMode::Live { max_fps: 20.0 },
            calibration: Calibration::default(),
            reactions: true,
        }]);
        let layers = layers
            .iter()
            .enumerate()
            .map(|(i, (effect, blend))| {
                let mut layer = LayerSpec::new(format!("l{i}"), serde_json::from_value(effect.clone()).unwrap());
                layer.blend = *blend;
                layer
            })
            .collect();
        e.set_scene(SceneSpec { layers, ..Default::default() }).unwrap();
        let c = e.device_cycle(0, 20.0, 60.0, &candela_core::signals::SignalBus::default()).unwrap();
        assert!(!c.exact);
        let wire = |frames: &[Vec<candela_core::Rgb>]| frames.iter().map(|f| protocol::frame_bytes(f, 44, false).as_slice().into()).collect();
        (wire(&c.frames), live_loop::Starts { unfaded: wire(&c.unfaded), shortest: wire(&c.shortest) }, c)
    }

    /// The engine's seamless loop of its fire effect over a cluster of `fans`
    /// fans (wire order), fitted to the fans' memory.
    fn fire_loop(fans: usize) -> Cycle {
        let (frames, starts, c) = engine_loop(&[(serde_json::json!({ "type": "fire" }), candela_core::color::BlendMode::Normal)], fans);
        Cycle::seamless(frames, starts, Duration::from_secs_f64(c.period), None).expect("fits")
    }

    #[test]
    fn lighting_that_never_repeats_loops_as_smoothly_as_it_did_and_as_long_as_fits() {
        use candela_core::color::BlendMode::{Add, Normal};
        use serde_json::json;
        let twinkle = || (json!({ "type": "twinkle" }), Add);
        // What b2ae157f played, a loop of 3 s for all: frames a second for 1, 3 and 4 fans.
        let cases = [
            ("fire", vec![(json!({ "type": "fire" }), Normal)], [20.0, 17.7, 13.3]),
            ("rain", vec![(json!({ "type": "rain" }), Normal)], [20.0, 20.0, 20.0]),
            ("twinkle", vec![(json!({ "type": "twinkle" }), Normal)], [20.0, 16.3, 12.0]),
            ("watercolour", vec![(json!({ "type": "watercolour" }), Normal)], [20.0, 17.0, 12.7]),
            ("wave 0.15 + twinkle", vec![(json!({ "type": "rainbow_wave", "speed": 0.15 }), Normal), twinkle()], [20.0, 14.0, 10.7]),
            ("wave 1.0 + twinkle", vec![(json!({ "type": "rainbow_wave", "speed": 1.0 }), Normal), twinkle()], [20.0, 13.3, 10.3]),
        ];
        println!("{:<20} {:>4}  {:>15}  {:>21}  {:>14}", "lighting", "fans", "engine", "played", "b2ae157f");
        for (name, layers, before) in &cases {
            for (fans, before) in [1usize, 3, 4].into_iter().zip(before) {
                let (frames, starts, c) = engine_loop(layers, fans);
                let lap = c.lap.map(Duration::from_secs_f64);
                let cycle = Cycle::seamless(frames.clone(), starts.clone(), Duration::from_secs_f64(c.period), lap).expect("fits");
                let (n, secs) = (cycle.frames.len(), cycle.period.as_secs_f64());
                let pace = frames.len() as f64 / c.period;
                let fps = n as f64 / secs;
                println!(
                    "{name:<20} {fans:>4}  {:>5.2} s {:>4.1}/s  {secs:>5.2} s {n:>3} {fps:>5.1}/s  3.00 s {before:>4.1}/s",
                    c.period, pace
                );
                assert!(live_loop::seamless_upload(&cycle.frames, cycle.period).is_ok());
                // A part that fits at the engine's pace, `seconds` long.
                let fits = |seconds: f64| {
                    let count = (seconds * pace).round() as usize;
                    let these = live_loop::refaded(&frames, &starts.unfaded, count);
                    live_loop::seamless_upload(&these, Duration::from_secs_f64(count as f64 / pace)).is_ok()
                };
                match *name {
                    // Quick lighting: never less smooth than it was, never shorter.
                    "fire" | "rain" | "twinkle" => {
                        assert!(fps >= before - 0.05 && secs >= 3.0 - 0.01, "{name}, {fans} fans: {fps}/s over {secs} s");
                    }
                    // Slow lighting: few frames a second, 10 s at least when they fit.
                    "watercolour" => {
                        assert!(pace <= 10.0, "{pace}/s");
                        assert!(secs >= 10.0 - 0.01 || !fits(10.0), "{fans} fans: {secs} s");
                    }
                    // Whole laps of the wave, unless one doesn't fit even thinned out.
                    _ => {
                        let lap = c.lap.expect("the wave's lap");
                        let laps = secs / lap;
                        // One lap, a frame every 200 ms.
                        let one = live_loop::refaded(&frames, &starts.unfaded, (lap * pace).round() as usize);
                        let one = live_loop::blended(&one, (lap / 0.2).ceil() as usize);
                        if live_loop::seamless_upload(&one, Duration::from_secs_f64(lap)).is_ok() {
                            assert!(laps >= 0.99 && (laps - laps.round()).abs() < 0.03, "{name}, {fans} fans: {laps} laps");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn fire_goes_up_as_a_seamless_loop_that_fits_and_plays_until_the_engine_says_otherwise() {
        for fans in [1usize, 3, 4] {
            let cycle = fire_loop(fans);
            let n = cycle.frames.len();
            // At least 3 s, its frames at most 200 ms apart (see the test above).
            assert!(cycle.period >= Duration::from_secs(3) && cycle.period / n as u32 <= MAX_LOOP_INTERVAL, "{fans} fans: {n} frames");
            let up = live_loop::seamless_upload(&cycle.frames, cycle.period).unwrap();
            assert!(up.compressed.len() <= protocol::MAX_COMPRESSED);
            assert_eq!(usize::from(up.frame_count), n);

            let (mut radio, fake) = connected(vec![rec([1; 6], MASTER, 8, 4, fans as u8, 36)]);
            let t0 = Instant::now();
            let at = |t: f64| t0 + Duration::from_secs_f64(t);
            let live = |t: f64| -> Vec<u8> { (0..fans * 132).map(|i| ((i as f64 * 7.3 + t * 977.0) % 256.0) as u8).collect() };
            radio.set_frame_at(0, live(0.0), t0);
            fake.clear();
            radio.offer_cycle(0, Ok(cycle.clone()), t0);
            radio.service(t0);
            assert!(radio.looping(0));
            let counts = upload_frame_counts(&fake);
            assert!(!counts.is_empty() && counts.iter().all(|&c| usize::from(c) == n), "{counts:?}");
            // How long it takes to go up: the pauses the protocol asks for, and
            // about a millisecond per USB packet.
            let (writes, paused) = {
                let s = fake.state();
                (s.writes.len(), s.pauses.iter().sum::<Duration>())
            };
            let took = paused + Duration::from_millis(writes as u64);
            println!("{fans} fans: {n} frames, {} bytes, {writes} packets, about {} ms to upload", up.compressed.len(), took.as_millis());
            assert!(took < Duration::from_millis(1000), "{took:?}");
            let fps = n as f32 / cycle.period.as_secs_f32();
            assert_eq!(radio.playback(0, t0), Playback::Loop { frames: n, period_s: cycle.period.as_secs_f32(), fps, seamless: true });
            // The fans report running it.
            fake.state().records[0][20..24].copy_from_slice(&up.effect);
            // The live fire goes on differently: the loop stays, nothing more goes up.
            fake.clear();
            let mut t = 0.05;
            while t < 3.0 {
                radio.set_frame_at(0, live(t), at(t));
                radio.service(at(t));
                t += 0.05;
            }
            assert!(radio.looping(0) && upload_frame_counts(&fake).is_empty());
            // The same loop offered again changes nothing; a sound effect ends it.
            radio.offer_cycle(0, Ok(cycle.clone()), at(t));
            radio.service(at(t));
            assert!(upload_frame_counts(&fake).is_empty());
            radio.offer_cycle(0, Err("the effect reacts to sound".into()), at(t));
            assert!(!radio.looping(0));
            t += 0.5;
            radio.set_frame_at(0, live(t), at(t));
            radio.service(at(t));
            let counts = upload_frame_counts(&fake);
            assert!(!counts.is_empty() && counts.iter().all(|&c| c == 1), "live again: {counts:?}");
        }
    }

    #[test]
    fn after_a_flash_the_engines_cycle_comes_back_by_itself() {
        let (mut radio, fake) = connected(vec![rec([1; 6], MASTER, 8, 4, 1, 36)]);
        let t0 = Instant::now();
        let at = |t: f64| t0 + Duration::from_secs_f64(t);
        radio.set_frame_at(0, wave(0.0, 2.0), t0);
        radio.offer_cycle(0, Ok(exact_wave(t0)), t0);
        radio.service(t0);
        let mut t = 0.05;
        // A game's red flash for half a second: live frames.
        while t < 1.0 {
            radio.set_frame_at(0, [255, 0, 0].repeat(44), at(t));
            radio.service(at(t));
            t += 0.05;
        }
        assert!(!radio.looping(0));
        assert!(matches!(radio.playback(0, at(t)), Playback::Live { reason: None, .. }));
        fake.clear();
        // The wave again, where the engine's clock has it: the loop again, unasked.
        while t < 3.0 {
            radio.set_frame_at(0, wave(t, 2.0), at(t));
            radio.service(at(t));
            t += 0.05;
        }
        assert!(radio.looping(0));
        assert!(upload_frame_counts(&fake).contains(&40), "{:?}", upload_frame_counts(&fake));
    }

    #[test]
    fn three_streaming_clusters_take_even_turns_showing_the_lighting_at_their_slot() {
        let macs = [[1u8; 6], [2; 6], [3; 6]];
        let (mut radio, fake) = connected(macs.iter().enumerate().map(|(i, m)| rec(*m, MASTER, 8, i as u8 + 1, 1, 36)).collect());
        // Lighting that never repeats (so it can't loop): new colours every frame.
        let value = |ms: u64| -> Vec<u8> {
            (0..132u64)
                .map(|i| {
                    let mut x = (ms / 50 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ i.wrapping_mul(0xBF58_476D_1CE4_E5B9);
                    x ^= x >> 31;
                    x = x.wrapping_mul(0x94D0_49BB_1331_11EB);
                    (x ^ (x >> 29)) as u8
                })
                .collect()
        };
        let t0 = Instant::now();
        let mut history: VecDeque<(Instant, Frame)> = VecDeque::new();
        let mut uploads: Vec<(Mac, u64, [u8; 4])> = Vec::new();
        for ms in (0..4000u64).step_by(5) {
            let now = t0 + Duration::from_millis(ms);
            if ms % 50 == 0 {
                for i in 0..3 {
                    radio.set_frame_at(i, value(ms), now);
                }
                history.push_back((now, value(ms).as_slice().into()));
            }
            fake.clear();
            radio.service(now);
            for f in fake.frames() {
                let mac: Mac = f.2[2..8].try_into().unwrap();
                if f.2[1] == RF_SET_RGB && f.2[18] == 0 && uploads.last().is_none_or(|u| u.1 != ms || u.0 != mac) {
                    uploads.push((mac, ms, f.2[14..18].try_into().unwrap()));
                }
            }
        }
        assert!(uploads.len() >= 24, "{:?}", uploads.iter().map(|u| (u.0[0], u.1)).collect::<Vec<_>>());
        for mac in macs {
            let mine: Vec<&(Mac, u64, [u8; 4])> = uploads.iter().filter(|u| u.0 == mac).collect();
            assert!(mine.len() >= 8, "{}", mine.len());
            // 450 ms apart, every time: 2.2 a second each.
            assert!(mine.windows(2).all(|w| w[1].1 - w[0].1 == 450), "{:?}", mine.iter().map(|u| u.1).collect::<Vec<_>>());
            // Each shows the lighting as it was 60 ms before its slot: a blend of
            // the frames on either side of that moment.
            for u in &mine {
                let moment = t0 + Duration::from_millis(u.1) - LIVE_LAG;
                let expected = live_loop::frame_at(&history, moment).unwrap();
                assert_eq!(u.2, Upload::new(&expected).unwrap().effect, "at {} ms", u.1);
            }
        }
        // What went out, measured: about the limit, 2.2 a second.
        match radio.playback(0, t0 + Duration::from_secs(4)) {
            Playback::Live { fps, max_fps, reason: None } => {
                assert_eq!(max_fps, pacing::cluster_rate(3));
                assert!((fps - max_fps).abs() < 0.4, "{fps}");
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn uploads_keep_lian_li_linuxs_live_limits() {
        let (mut radio, fake) = connected(vec![
            rec([1; 6], MASTER, 8, 1, 1, 36),
            rec([2; 6], MASTER, 8, 2, 1, 36),
        ]);
        let t0 = Instant::now();
        let mut uploads: Vec<(Mac, Instant)> = Vec::new();
        let mut t = t0;
        let mut k = 0u8;
        while t < t0 + Duration::from_secs(3) {
            // Both clusters always have a new frame.
            radio.set_frame(0, vec![k; 132]);
            radio.set_frame(1, vec![k.wrapping_add(1); 132]);
            k = k.wrapping_add(2);
            fake.clear();
            radio.service(t);
            for f in fake.frames() {
                if f.2[1] == RF_SET_RGB
                    && f.2[18] == 0
                    && uploads.last().is_none_or(|u| u.1 != t || u.0 != f.2[2..8])
                {
                    uploads.push((f.2[2..8].try_into().unwrap(), t));
                }
            }
            t += Duration::from_millis(10);
        }
        assert!(uploads.len() >= 15, "{}", uploads.len());
        for w in uploads.windows(2) {
            assert!(
                w[1].1 - w[0].1 >= UPLOAD_SPACING,
                "150 ms between any two uploads"
            );
        }
        for mac in [[1u8; 6], [2; 6]] {
            let mine: Vec<Instant> = uploads.iter().filter(|u| u.0 == mac).map(|u| u.1).collect();
            assert!(
                mine.windows(2).all(|w| w[1] - w[0] >= FRAME_GAP),
                "200 ms per cluster"
            );
            assert!(mine.len() >= 7, "both get their turn: {}", mine.len());
        }
    }

    #[test]
    fn frames_to_another_device_wait_out_the_air_gap() {
        let (mut radio, fake) = connected(vec![rec([1; 6], MASTER, 8, 1, 1, 36)]);
        let t0 = Instant::now();
        radio.set_frame(0, vec![9; 132]);
        radio.set_speed(0, FanSet::Duty(70.0), t0).unwrap();
        fake.clear();
        radio.service(t0);
        // Query, list, clock, (speed skipped: just sent), upload: the clock follows
        // the speed frame (another target and kind), the upload the clock.
        let pauses = fake.state().pauses.clone();
        assert!(
            pauses
                .iter()
                .any(|p| *p > FRAME_PAUSE && *p <= GAP_BETWEEN_FRAMES),
            "{pauses:?}"
        );
        fake.clear();
        // After lighting data, 10 ms before the next frame.
        radio.set_speed(0, FanSet::Duty(80.0), t0).unwrap();
        let pauses = fake.state().pauses.clone();
        assert!(
            pauses[0] > GAP_BETWEEN_FRAMES && pauses[0] <= GAP_AFTER_RGB,
            "{pauses:?}"
        );
    }

    #[test]
    fn an_unplugged_dongle_gives_the_controller_up() {
        let (mut radio, fake) = connected(vec![rec([1; 6], MASTER, 8, 1, 1, 36)]);
        fake.state().fail = Some(|| DeviceError::Disconnected);
        radio.service(Instant::now());
        assert!(matches!(radio.failure(), Some(DeviceError::Disconnected)));
        // Other failures need ten in a row.
        let (mut radio, fake) = connected(vec![rec([1; 6], MASTER, 8, 1, 1, 36)]);
        fake.state().fail = Some(|| DeviceError::Io("pipe".into()));
        let t0 = Instant::now();
        radio.service(t0);
        assert!(radio.failure().is_none());
        for k in 1..6 {
            radio.service(t0 + Duration::from_secs(k));
        }
        assert!(matches!(radio.failure(), Some(DeviceError::Io(_))));
        // Given up: no more I/O.
        fake.state().fail = None;
        fake.clear();
        radio.service(t0 + Duration::from_secs(10));
        assert!(fake.state().writes.is_empty());
    }

    #[test]
    fn a_receiver_that_stops_answering_gives_the_controller_up() {
        let (mut radio, fake) = connected(vec![rec([1; 6], MASTER, 8, 1, 1, 36)]);
        let t0 = Instant::now();
        // A few missed lists are fine; the transmitter works all the while.
        fake.state().mute_lists = 5;
        for k in 0..10 {
            radio.service(t0 + LIST_EVERY * k);
        }
        assert!(radio.failure().is_none());
        fake.state().mute_lists = 1000;
        for k in 10..30 {
            radio.service(t0 + LIST_EVERY * k);
        }
        assert!(matches!(radio.failure(), Some(DeviceError::Io(_))));
    }

    /// A write that times out is a failure: ten in a row give the controller
    /// up, as other write errors do (a read that times out is only a reply
    /// that didn't come).
    #[test]
    fn write_timeouts_count_as_failures() {
        let (mut radio, fake) = connected(vec![rec([1; 6], MASTER, 8, 1, 1, 36)]);
        fake.state().fail = Some(|| DeviceError::Timeout);
        let t0 = Instant::now();
        radio.service(t0);
        assert!(radio.failure().is_none());
        for k in 1..6 {
            radio.service(t0 + Duration::from_secs(k));
        }
        assert!(
            matches!(radio.failure(), Some(DeviceError::Io(ref e)) if e.contains("timed out")),
            "{:?}",
            radio.failure()
        );
        // A speed's caller sees the failed write too.
        let (mut radio, fake) = connected(vec![rec([1; 6], MASTER, 8, 1, 1, 36)]);
        fake.state().fail = Some(|| DeviceError::Timeout);
        assert!(matches!(radio.transmit(&Outgoing::MasterQuery { channel: 8 }), Err(DeviceError::Io(_))));
        // Reads that time out stay quiet: no failure while the dongles take writes.
        fake.state().fail = None;
        for k in 0..30 {
            radio.service(t0 + Duration::from_secs(k));
        }
        assert!(radio.failure().is_none());
    }

    #[test]
    fn the_majority_channel_prefers_l_connects_default() {
        let r = |c: u8| protocol::parse_record(&rec([c; 6], MASTER, c, 1, 1, 36)).unwrap();
        assert_eq!(majority_channel([r(10), r(10), r(12)].iter()), Some(10));
        assert_eq!(majority_channel([r(12), r(8)].iter()), Some(8));
        assert_eq!(majority_channel([r(14), r(12)].iter()), Some(12));
        assert_eq!(majority_channel(std::iter::empty()), None);
        let bad = protocol::parse_record(&rec([1; 6], MASTER, 0x52, 0x48, 1, 36)).unwrap();
        assert_eq!(majority_channel([bad].iter()), None);
    }

    /// How frames reach the radio.
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Pace {
        /// Every 50 ms, each showing the lighting of its moment.
        Even,
        /// Unevenly, as a busy Windows PC may hand them over: 31 to 63 ms apart
        /// (two to four 15.6 ms timer ticks), each up to 31 ms old.
        Uneven,
    }

    /// The device worker's side for cluster 0: hands the radio the lighting at a
    /// pace, only frames that differ from the last one (as the driver does),
    /// while the radio looks in every 10 ms.
    struct Feed {
        t0: Instant,
        pace: Pace,
        /// Seconds since `t0`: now, and the next hand-over.
        t: f64,
        next: f64,
        last: Option<Vec<u8>>,
        seed: u64,
    }

    impl Feed {
        fn new(t0: Instant, pace: Pace) -> Self {
            Self { t0, pace, t: 0.0, next: 0.0, last: None, seed: 0x9E37_79B9_7F4A_7C15 }
        }

        fn at(&self, t: f64) -> Instant {
            self.t0 + Duration::from_secs_f64(t)
        }

        fn random(&mut self) -> u64 {
            self.seed ^= self.seed << 13;
            self.seed ^= self.seed >> 7;
            self.seed ^= self.seed << 17;
            self.seed
        }

        /// Runs until `until` seconds since `t0`, with the lighting `light` (by
        /// seconds since `t0`); `each` after every look, with the time.
        fn run(&mut self, radio: &mut Radio<Fake>, until: f64, light: impl Fn(f64) -> Vec<u8>, mut each: impl FnMut(&mut Radio<Fake>, f64)) {
            while self.t < until {
                while self.next <= self.t {
                    let (gap, age) = match self.pace {
                        Pace::Even => (0.05, 0.0),
                        Pace::Uneven => (0.015_625 * (2 + self.random() % 3) as f64, (self.random() % 32) as f64 / 1000.0),
                    };
                    let frame = light(self.next - age);
                    if self.last.as_ref() != Some(&frame) {
                        radio.set_frame_at(0, frame.clone(), self.at(self.next));
                        self.last = Some(frame);
                    }
                    self.next += gap;
                }
                radio.service(self.at(self.t));
                each(radio, self.t);
                self.t += 0.01;
            }
        }
    }

    /// Breathing over one fan, `period` seconds round, resting at dark for
    /// `dark` seconds of each.
    fn breathing(t: f64, period: f64, dark: f64) -> Vec<u8> {
        let phase = t.rem_euclid(period);
        let level = if phase < period - dark { (std::f64::consts::PI * phase / (period - dark)).sin().powi(2) } else { 0.0 };
        [255.0, 120.0, 40.0].iter().map(|c: &f64| (c * level).round() as u8).collect::<Vec<u8>>().repeat(44)
    }

    /// The lighting uploads sent so far, one per send (each send's descriptor
    /// goes out [`HEADER_REPEATS`] times): the cluster, the effect, its frames.
    fn sends(fake: &Fake) -> Vec<(Mac, [u8; 4], u16)> {
        let descriptors: Vec<_> = fake.frames().into_iter().filter(|f| f.2[1] == RF_SET_RGB && f.2[18] == 0).collect();
        descriptors
            .chunks(HEADER_REPEATS)
            .map(|d| (d[0].2[2..8].try_into().unwrap(), d[0].2[14..18].try_into().unwrap(), u16::from_be_bytes([d[0].2[25], d[0].2[26]])))
            .collect()
    }

    /// Lighting the engine has no cycle of (a game's, an app's) that rests still
    /// for a while every lap: breathing that stays dark, a blink's dark half. An
    /// unchanged frame isn't handed over again, so the frames pause there. The
    /// loop is found all the same, and plays on through those pauses.
    #[test]
    fn lighting_that_rests_every_lap_is_found_and_keeps_its_loop() {
        let mut wrong = Vec::new();
        for (dark, pace) in [(0.6, Pace::Even), (0.38, Pace::Uneven), (0.38, Pace::Even), (1.2, Pace::Even)] {
            let case = format!("dark for {dark} s of 3, {pace:?}");
            let (mut radio, fake) = connected(vec![rec([1; 6], MASTER, 8, 4, 1, 36)]);
            let fake = fake.with_fans();
            let mut feed = Feed::new(Instant::now(), pace);
            let (mut was, mut locks, mut unlocks) = (false, Vec::new(), Vec::new());
            feed.run(&mut radio, 30.0, |t| breathing(t, 3.0, dark), |radio, t| {
                let looping = radio.looping(0);
                if looping != was {
                    if looping { locks.push(t) } else { unlocks.push(t) }
                }
                was = looping;
            });
            let sends = sends(&fake);
            let looped: Vec<_> = sends.iter().filter(|s| s.2 > 1).collect();
            let first_loop = sends.iter().position(|s| s.2 > 1);
            // Found once two laps are recorded (uneven frames may take a lap more
            // to match), and kept.
            if !locks.first().is_some_and(|&t| t < 9.5) || locks.len() != 1 || !unlocks.is_empty() {
                wrong.push(format!("{case}: looping from {locks:?}, live again from {unlocks:?}"));
            } else if !looped.iter().all(|s| s.1 == looped[0].1) || first_loop.is_some_and(|i| sends[i..].iter().any(|s| s.2 == 1)) {
                wrong.push(format!("{case}: one loop and no live frames after it: {sends:?}"));
            } else if fake.running([1; 6]) != Some(looped[0].1) {
                wrong.push(format!("{case}: the fans don't run it"));
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// Frames that come unevenly and a little late, as on a busy Windows PC: the
    /// engine's cycle holds (it goes up once), comes back by itself after a
    /// flash, and a loop is found in such frames and kept.
    #[test]
    fn loops_hold_against_frames_that_come_unevenly() {
        let (mut radio, fake) = connected(vec![rec([1; 6], MASTER, 8, 4, 1, 36)]);
        let fake = fake.with_fans();
        let t0 = Instant::now();
        let mut feed = Feed::new(t0, Pace::Uneven);
        radio.set_frame_at(0, wave(0.0, 2.0), t0);
        radio.offer_cycle(0, Ok(exact_wave(t0)), t0);
        let mut live = Vec::new();
        feed.run(&mut radio, 15.0, |t| wave(t, 2.0), |radio, t| {
            if !radio.looping(0) {
                live.push(t);
            }
        });
        let sent = sends(&fake);
        assert!(live.is_empty(), "the engine's cycle held: live at {live:?}");
        assert!(sent.iter().all(|s| s.2 == 40 && s.1 == sent[0].1), "one loop, once: {sent:?}");
        // A red flash for half a second, then the wave again: the loop again
        // within a second, and kept.
        fake.clear();
        let flash = |t: f64| if (15.0..15.5).contains(&t) { [255, 0, 0].repeat(44) } else { wave(t, 2.0) };
        let mut back = None;
        feed.run(&mut radio, 30.0, flash, |radio, t| {
            if radio.looping(0) && back.is_none() && t > 15.5 {
                back = Some(t);
            }
            if !radio.looping(0) && back.is_some() {
                live.push(t);
            }
        });
        assert!(back.is_some_and(|t| t < 16.5), "the loop came back at {back:?}");
        assert!(live.is_empty(), "and stayed: live again at {live:?}");
        let looped: Vec<_> = sends(&fake).into_iter().filter(|s| s.2 > 1).collect();
        assert!(looped.iter().all(|s| s.1 == looped[0].1), "once: {looped:?}");

        // No engine cycle: a wave is found in the frames and kept, fast or slow.
        let mut wrong = Vec::new();
        for period in [1.0, 2.0, 4.0] {
            let (mut radio, fake) = connected(vec![rec([1; 6], MASTER, 8, 4, 1, 36)]);
            let fake = fake.with_fans();
            let mut feed = Feed::new(Instant::now(), Pace::Uneven);
            let (mut was, mut changes) = (false, Vec::new());
            feed.run(&mut radio, 40.0, |t| wave(t, period), |radio, t| {
                if radio.looping(0) != was {
                    changes.push(t);
                    was = !was;
                }
            });
            let looped: Vec<_> = sends(&fake).into_iter().filter(|s| s.2 > 1).map(|s| s.1).collect();
            let loops = looped.iter().fold(Vec::new(), |mut v, e| {
                if !v.contains(e) {
                    v.push(*e);
                }
                v
            });
            if !changes.first().is_some_and(|&t| t < 3.0 * period + 2.0) || changes.len() != 1 || loops.len() != 1 {
                wrong.push(format!("a {period} s wave: looping or not from {changes:?}, {} loops", loops.len()));
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// The first data chunk of every upload's first send is lost on the air.
    fn lose_the_first_send(fake: &Fake) {
        let mut lost: Vec<[u8; 4]> = Vec::new();
        fake.lose(move |f| {
            let effect: [u8; 4] = f[14..18].try_into().unwrap();
            let first = f[1] == RF_SET_RGB && f[18] == 1 && !lost.contains(&effect);
            if first {
                lost.push(effect);
            }
            first
        });
    }

    /// An upload partly lost on the air goes out again within a fraction of a
    /// second, as L-Connect does it, not 1.5 s later; once the cluster reports
    /// running it, never again.
    #[test]
    fn an_upload_lost_on_the_air_goes_out_again_at_once() {
        for engine in [true, false] {
            let (mut radio, fake) = connected(vec![rec([1; 6], MASTER, 8, 4, 1, 36)]);
            let fake = fake.with_fans();
            lose_the_first_send(&fake);
            let t0 = Instant::now();
            let mut feed = Feed::new(t0, Pace::Even);
            let still = [0, 80, 255].repeat(44);
            if engine {
                radio.set_frame_at(0, wave(0.0, 2.0), t0);
                radio.offer_cycle(0, Ok(exact_wave(t0)), t0);
            }
            let mut runs: Vec<(f64, Option<[u8; 4]>)> = Vec::new();
            feed.run(&mut radio, 4.0, |t| if engine { wave(t, 2.0) } else { still.clone() }, |_, t| runs.push((t, fake.running([1; 6]))));
            let sent = sends(&fake);
            let effect = sent[0].1;
            let case = if engine { "the engine's loop" } else { "a still frame" };
            let at = runs.iter().find(|r| r.1 == Some(effect)).map(|r| r.0);
            assert!(at.is_some_and(|t| t < 0.6), "{case}: the fans run it from {at:?} s; sent {sent:?}");
            // A still frame is refreshed under identities of its own (see
            // `still_lighting_lost_on_the_air_is_put_right_within_a_second`).
            let refresh = |e: [u8; 4]| !engine && (1..=255).any(|s| Upload::new(&still).unwrap().salted(s).effect == e);
            assert!(sent.iter().all(|s| s.1 == effect || refresh(s.1)), "{case}: nothing else: {sent:?}");
            let first = sent.iter().filter(|s| s.1 == effect).count();
            assert!((2..=3).contains(&first), "{case}: sent again until reported, no more: {sent:?}");
        }
    }

    /// The fans report a still frame as soon as its descriptor comes through,
    /// but its data chunk is lost on the air: they report running it while they
    /// don't show it (the colours stay wrong). The frame goes out again all the
    /// same, under an identity of its own, and the fans show it whole within a
    /// second of the change, and keep showing it.
    #[test]
    fn still_lighting_lost_on_the_air_is_put_right_within_a_second() {
        for change in [1.0, 0.0] {
            let case = format!("blue from {change} s");
            let (mut radio, fake) = connected(vec![rec([1; 6], MASTER, 8, 4, 1, 36)]);
            let fake = fake.with_fans();
            fake.early();
            let red = [255, 0, 0].repeat(44);
            let blue = [0, 80, 255].repeat(44);
            let want = Upload::new(&blue).unwrap();
            let lost = want.effect;
            let mut gone = false;
            fake.lose(move |f| {
                let first = !gone && f[1] == RF_SET_RGB && f[18] == 1 && f[14..18] == lost;
                gone |= first;
                first
            });
            let mut feed = Feed::new(Instant::now(), Pace::Even);
            let (mut reported_wrong, mut right_at, mut lapses) = (false, None, Vec::new());
            feed.run(&mut radio, change + 8.0, |t| if t < change { red.clone() } else { blue.clone() }, |_, t| {
                let right = fake.showing([1; 6]).as_ref() == Some(&want.compressed);
                reported_wrong |= !right && fake.running([1; 6]) == Some(lost);
                if right {
                    right_at.get_or_insert(t);
                } else if right_at.is_some() {
                    lapses.push(t);
                }
            });
            assert!(reported_wrong, "{case}: the fans reported the frame while its data was lost");
            assert!(right_at.is_some_and(|t| t - change <= 1.0), "{case}: the fans show it whole from {right_at:?} s");
            assert!(lapses.is_empty(), "{case}: and keep showing it: not at {lapses:?}");
            let refreshes = sends(&fake).iter().filter(|s| s.1 != lost && (1..=255).any(|k| want.salted(k).effect == s.1)).count();
            assert!((3..=4).contains(&refreshes), "{case}: refreshed twice, then every 5 s: {:?}", sends(&fake));
        }
    }

    /// Every lighting frame is lost on the air for five seconds (interference):
    /// a still frame the fans don't report goes out again every second once its
    /// quick repeats are spent (not 1.5 s, then 10 s apart), so they show it
    /// within about a second of the air clearing.
    #[test]
    fn a_still_frame_not_reported_goes_out_again_every_second() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, Ordering};
        let (mut radio, fake) = connected(vec![rec([1; 6], MASTER, 8, 4, 1, 36)]);
        let fake = fake.with_fans();
        let jammed = Arc::new(AtomicBool::new(false));
        let jam = jammed.clone();
        fake.lose(move |f| f[1] == RF_SET_RGB && jam.load(Ordering::Relaxed));
        let red = [255, 0, 0].repeat(44);
        let blue = [0, 80, 255].repeat(44);
        let want = Upload::new(&blue).unwrap();
        let (change, clear) = (1.0, 6.0);
        let mut feed = Feed::new(Instant::now(), Pace::Even);
        let (mut sent, mut right_at) = (Vec::new(), None);
        feed.run(&mut radio, 9.0, |t| if t < change { red.clone() } else { blue.clone() }, |_, t| {
            sent.extend(sends(&fake).into_iter().filter(|s| s.1 == want.effect).map(|_| t));
            fake.clear();
            if fake.showing([1; 6]).as_ref() == Some(&want.compressed) {
                right_at.get_or_insert(t);
            }
            // The next look is at t + 0.01.
            jammed.store((change - 0.015..clear - 0.015).contains(&t), Ordering::Relaxed);
        });
        let apart: Vec<f64> = sent.windows(2).map(|w| w[1] - w[0]).collect();
        assert!(sent.len() >= 7 && apart[..2].iter().all(|d| *d <= 0.25), "{sent:?}");
        assert!(apart[2..].iter().all(|d| (0.95..=1.25).contains(d)), "a second apart: {sent:?}");
        assert!(right_at.is_some_and(|t| (clear..=clear + 1.25).contains(&t)), "shown from {right_at:?} s; sent at {sent:?}");
    }

    /// One cluster's lighting stands still while another's streams: the still
    /// one is refreshed in turns the stream leaves or, having waited a second,
    /// takes one of them, never closer than the live limits allow; while its
    /// own lighting flows, it gets live frames and no refreshes.
    #[test]
    fn refreshes_yield_to_live_frames_and_keep_the_live_limits() {
        let macs = [[1u8; 6], [2; 6]];
        let (mut radio, fake) = connected(macs.iter().enumerate().map(|(i, m)| rec(*m, MASTER, 8, i as u8 + 1, 1, 36)).collect());
        let fake = fake.with_fans();
        // Lighting that never repeats (splitmix64), so it isn't played as a loop.
        let noise = |ms: u64, salt: u64| -> Vec<u8> {
            (0..132u64)
                .map(|i| {
                    let mut x = ((ms / 50) << 32 ^ i << 8 ^ salt).wrapping_add(0x9E37_79B9_7F4A_7C15);
                    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
                    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
                    (x ^ (x >> 31)) as u8
                })
                .collect()
        };
        // Cluster 0: red, still; its own lighting flowing from 6 s to 9 s; blue,
        // still. Cluster 1: flowing all along.
        let light = |ms: u64| match ms {
            0..6000 => [255, 0, 0].repeat(44),
            6000..9000 => noise(ms, 7),
            _ => [0, 80, 255].repeat(44),
        };
        let t0 = Instant::now();
        let mut last: Option<Vec<u8>> = None;
        // Every upload: the cluster, its identity, its data, when.
        let mut uploads: Vec<(Mac, [u8; 4], Vec<u8>, u64)> = Vec::new();
        for ms in (0..15_000u64).step_by(10) {
            let now = t0 + Duration::from_millis(ms);
            if ms % 50 == 0 {
                let frame = light(ms);
                if last.as_ref() != Some(&frame) {
                    radio.set_frame_at(0, frame.clone(), now);
                    last = Some(frame);
                }
                radio.set_frame_at(1, noise(ms, 1), now);
            }
            fake.clear();
            radio.service(now);
            // One upload a look at most.
            let rgb: Vec<_> = fake.frames().into_iter().filter(|f| f.2[1] == RF_SET_RGB).collect();
            if let Some(d) = rgb.first() {
                let data: Vec<u8> = rgb.iter().filter(|f| f.2[18] > 0).flat_map(|f| f.2[20..].to_vec()).collect();
                uploads.push((d.2[2..8].try_into().unwrap(), d.2[14..18].try_into().unwrap(), data, ms));
            }
        }
        for w in uploads.windows(2) {
            assert!(w[1].3 - w[0].3 >= 150, "150 ms between any two uploads: {:?}", (w[0].3, w[1].3));
        }
        for mac in macs {
            let mine: Vec<u64> = uploads.iter().filter(|u| u.0 == mac).map(|u| u.3).collect();
            assert!(mine.windows(2).all(|w| w[1] - w[0] >= 200), "200 ms per cluster");
        }
        // A refresh: lighting sent before, under another identity.
        let refreshes: Vec<u64> = (0..uploads.len())
            .filter(|&i| uploads[i].0 == macs[0] && uploads[..i].iter().any(|u| u.0 == macs[0] && u.2 == uploads[i].2 && u.1 != uploads[i].1))
            .map(|i| uploads[i].3)
            .collect();
        let within = |from: u64, to: u64| refreshes.iter().filter(|&&ms| (from..to).contains(&ms)).count();
        assert!(within(0, 6000) >= 2 && within(9000, 15_000) >= 2, "refreshed while still: {refreshes:?}");
        assert!(refreshes.first().is_some_and(|&ms| ms <= 1600), "the first within about a second: {refreshes:?}");
        assert_eq!(within(6000, 9500), 0, "none while its lighting flows: {refreshes:?}");
        // The stream keeps nearly all its turns (5 a second).
        let live = uploads.iter().filter(|u| u.0 == macs[1] && (1000..6000).contains(&u.3)).count();
        assert!(live >= 22, "{live} live frames in 5 s; refreshes at {refreshes:?} ms");
        let blue = Upload::new(&[0, 80, 255].repeat(44)).unwrap();
        assert_eq!(fake.showing(macs[0]), Some(blue.compressed));
    }

    /// A cluster whose loop went missing on the air gets it again while two
    /// others stream live frames, taking every turn they have.
    #[test]
    fn a_loop_goes_out_again_while_other_clusters_stream() {
        let macs = [[1u8; 6], [2; 6], [3; 6]];
        let (mut radio, fake) = connected(macs.iter().enumerate().map(|(i, m)| rec(*m, MASTER, 8, i as u8 + 1, 1, 36)).collect());
        let fake = fake.with_fans();
        lose_the_first_send(&fake);
        let noise = |ms: u64, salt: u64| -> Vec<u8> {
            (0..132u64).map(|i| ((ms / 50 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (i + salt).wrapping_mul(0xBF58_476D_1CE4_E5B9)).to_be_bytes()[3]).collect()
        };
        let t0 = Instant::now();
        radio.set_frame_at(0, wave(0.0, 2.0), t0);
        radio.offer_cycle(0, Ok(exact_wave(t0)), t0);
        let mut runs_at = None;
        for ms in (0..4000u64).step_by(10) {
            let now = t0 + Duration::from_millis(ms);
            if ms % 50 == 0 {
                radio.set_frame_at(0, wave(ms as f64 / 1000.0, 2.0), now);
                radio.set_frame_at(1, noise(ms, 1), now);
                radio.set_frame_at(2, noise(ms, 2), now);
            }
            radio.service(now);
            let looped = sends(&fake).iter().find(|s| s.0 == macs[0] && s.2 == 40).map(|s| s.1);
            if runs_at.is_none() && looped.is_some() && fake.running(macs[0]) == looped {
                runs_at = Some(ms);
            }
        }
        assert!(runs_at.is_some_and(|ms| ms < 1000), "cluster 0 runs its loop from {runs_at:?} ms");
    }

    /// An RF frame's four packets go out back to back, as L-Connect sends them (a
    /// capture of it has them about 0.1 ms apart, and no pause between the frames
    /// of one upload); the pacing comes between frames.
    #[test]
    fn an_rf_frames_packets_go_out_back_to_back() {
        let (mut radio, fake) = connected(vec![rec([1; 6], MASTER, 8, 4, 1, 36)]);
        let t0 = Instant::now();
        radio.set_frame_at(0, wave(0.0, 2.0), t0);
        radio.offer_cycle(0, Ok(exact_wave(t0)), t0);
        radio.set_speed(0, FanSet::Duty(50.0), t0).unwrap();
        radio.service(t0);
        let s = fake.state();
        let rf: Vec<usize> = s
            .writes
            .iter()
            .enumerate()
            .filter(|(_, (d, p))| *d == Dongle::Tx && p[0] == protocol::USB_SEND_RF)
            .map(|(i, _)| i)
            .collect();
        assert!(rf.len() >= 4 * 10, "{}", rf.len());
        for frame in rf.chunks(4) {
            assert_eq!(frame[3] - frame[0], 3, "one frame's packets in a row");
            // `pause_at` counts the packets written before each pause: one inside
            // this frame would count those before its second, third or fourth.
            assert!(frame[1..].iter().all(|k| !s.pause_at.contains(k)), "a pause inside the frame at packets {frame:?}");
            assert!(s.pause_at.contains(&(frame[3] + 1)), "a pause after the frame at packets {frame:?}");
        }
    }

    /// The driver's only write to the dongles is in [`Radio::transmit`], after
    /// the allow-list: nothing it stops reaches them.
    #[test]
    fn the_one_write_comes_after_the_allow_list() {
        let src = include_str!("radio.rs");
        let code = &src[..src.find("#[cfg(test)]\npub mod fake").expect("the fake's start")];
        assert_eq!(code.matches("self.io.write(").count(), 1, "one write");
        let transmit = &code[code.find("fn transmit(").expect("transmit")..];
        let body = &transmit[..transmit.find("\n    }\n").expect("its end")];
        let gate = body.find("protocol::gate(out)").expect("the allow-list");
        let write = body.find("self.io.write(").expect("the write");
        assert!(gate < write && body[gate..write].contains(")?;"), "{body}");
        // The devices reach the dongles through the radio only.
        let devices = include_str!("mod.rs");
        assert!(!devices.contains(".write("), "mod.rs writes");
    }

    /// A busy scenario (three kinds of device, lighting, loops, speeds, a pump,
    /// stale duties, releases): every packet written is one the allow-list makes.
    #[test]
    fn every_packet_sent_is_one_the_allow_list_makes() {
        let mut cooler = rec([3; 6], MASTER, 8, 2, 2, 41);
        cooler[18] = 10;
        cooler[27] = 31;
        let fake = Fake::new(
            MASTER,
            vec![rec([1; 6], MASTER, 8, 1, 1, 36), cooler, rec([4; 6], MASTER, 8, 3, 13, 41)],
        )
        .with_fans();
        let mut radio = Radio::new(fake.clone(), "test");
        radio.connect().unwrap();
        let recs: Vec<Record> = radio.table().iter().map(|h| h.rec.clone()).collect();
        let sl_inf = radio.add_cluster(&recs[0], "SL-INF Wireless", SL_INF);
        let cooler = radio.add_cluster(
            &recs[1],
            "HydroShift II LCD-C Wireless",
            Control { fans: Some(10), pump: Some(WaterBlock::Circle) },
        );
        let cl = radio.add_cluster(&recs[2], "UNI FAN CL Wireless", Control { fans: Some(10), pump: None });
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        for i in [sl_inf, cooler, cl] {
            radio.start(i);
        }
        radio.offer_cycle(sl_inf, Ok(exact_wave(t0)), t0);
        for k in 0..40u64 {
            let t = at(k * 250);
            radio.set_frame_at(sl_inf, wave(k as f64 * 0.25, 2.0), t);
            radio.set_frame_at(cooler, vec![(k * 6) as u8; 72 * 3], t);
            radio.set_frame_at(cl, vec![(255 - k * 6) as u8; 72 * 3], t);
            radio.set_speed(sl_inf, FanSet::Duty(k as f32 * 3.0), t).unwrap();
            radio.set_speed(cooler, FanSet::Duty(50.0), t).unwrap();
            radio.set_pump(cooler, FanSet::Duty(40.0 + k as f32 * 2.0), t).unwrap();
            radio.set_speed(cl, FanSet::Duty(60.0), t).unwrap();
            radio.service(t);
        }
        // Fan control gone: full speed after 10 s; then handed back and released.
        for k in 40..100u64 {
            radio.service(at(k * 250));
        }
        radio.set_speed(sl_inf, FanSet::Hardware, at(25_000)).unwrap();
        radio.set_pump(cooler, FanSet::Release, at(25_000)).unwrap();
        for k in 100..110u64 {
            radio.service(at(k * 250));
        }
        let s = fake.state();
        let mut rf_packets = 0;
        for (to, p) in &s.writes {
            let made = match (*to, p[0]) {
                (Dongle::Tx, protocol::USB_GET_MAC) => protocol::gate(&Outgoing::MasterQuery { channel: p[1] }),
                (Dongle::Rx, protocol::USB_SEND_RF) => protocol::gate(&Outgoing::List { pages: p[1] }),
                (Dongle::Tx, protocol::USB_SEND_RF) => {
                    rf_packets += 1;
                    continue;
                }
                other => panic!("a packet the allow-list doesn't make: {other:?}"),
            };
            assert_eq!(made, Ok((*to, vec![*p])));
        }
        drop(s);
        let frames = fake.frames();
        assert_eq!(frames.len() * 4, rf_packets, "every RF packet part of a whole frame");
        for (channel, rx, f) in &frames {
            let made = protocol::gate(&Outgoing::Rf { frame: f, channel: *channel, rx: *rx });
            assert_eq!(made.map(|m| m.1), Ok(protocol::rf_packets(f, *channel, *rx).to_vec()));
        }
        let mut commands: Vec<u8> = frames.iter().map(|f| f.2[1]).collect();
        commands.sort_unstable();
        commands.dedup();
        assert_eq!(commands, [protocol::RF_PWM, protocol::RF_CLOCK, RF_SET_RGB, protocol::RF_AIO_PARAMS]);
    }

    #[test]
    fn a_water_blocks_pump_goes_out_in_its_parameter_frame() {
        let mut cooler = rec([3; 6], MASTER, 8, 2, 2, 41);
        cooler[18] = 11;
        cooler[27] = 30;
        cooler[34..36].copy_from_slice(&2400u16.to_be_bytes());
        let fake = Fake::new(MASTER, vec![rec([1; 6], MASTER, 8, 1, 1, 36), cooler]);
        let mut radio = Radio::new(fake.clone(), "test");
        radio.connect().unwrap();
        let r = radio.table()[1].rec.clone();
        let i = radio.add_cluster(
            &r,
            "HydroShift II LCD-S Wireless",
            Control { fans: Some(10), pump: Some(WaterBlock::Square) },
        );
        fake.clear();
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        let pumps = |fake: &Fake| -> Vec<u16> {
            fake.frames()
                .iter()
                .filter(|f| f.2[1] == protocol::RF_AIO_PARAMS)
                .map(|f| u16::from_be_bytes([f.2[18 + 28], f.2[18 + 29]]))
                .collect()
        };
        // Its lighting isn't started: the pump alone keeps the radio busy.
        radio.set_pump(i, FanSet::Duty(75.0), t0).unwrap();
        let frames = fake.frames();
        assert_eq!(frames.len(), 1, "at once");
        assert_eq!((frames[0].0, frames[0].1), (8, 2));
        // The second device bound here: index 2.
        assert_eq!(frames[0].2, protocol::pump_frame(&[3; 6], &MASTER, 2, 8, 2, 800).unwrap());
        for k in 1..=4 {
            radio.service(at(500 * k));
        }
        assert_eq!(pumps(&fake), [800, 800, 800], "every second");
        assert!(fake.frames().iter().any(|f| f.2[1] == protocol::RF_CLOCK));
        assert_eq!(radio.pump_reading(i, at(2000)), (Some(2400), Some(75.0)));
        assert_eq!(radio.coolant(i, at(2000)), Some(30));
        // Never below 1600 rpm (timer 1590), however low the duty.
        fake.clear();
        radio.set_pump(i, FanSet::Duty(0.0), at(2100)).unwrap();
        assert_eq!(pumps(&fake), [1590]);
        assert_eq!(radio.pump_reading(i, at(2100)).1, Some(50.0));
        // Its fans: the duty in their slots, the pump's slot at 128.
        fake.clear();
        radio.set_speed(i, FanSet::Duty(50.0), at(2200)).unwrap();
        assert_eq!(pwms(&fake), [127]);
        assert_eq!(fake.frames()[0].2[17..21], [127, 127, 0, protocol::PUMP_SLOT_PWM]);
        // Not set for 10 s: full speed, 3200 rpm (timer 0), until set again.
        fake.clear();
        for s in 3..=13 {
            radio.service(at(s * 1000));
        }
        assert_eq!(pumps(&fake).last(), Some(&0));
        assert_eq!(radio.pump_reading(i, at(13_000)).1, Some(STALE_DUTY));
        // Released: nothing more, and idle.
        radio.set_pump(i, FanSet::Release, at(13_100)).unwrap();
        radio.set_speed(i, FanSet::Release, at(13_100)).unwrap();
        fake.clear();
        for s in 14..=20 {
            radio.service(at(s * 1000));
        }
        assert!(fake.state().writes.is_empty(), "idle once nothing is held or lit");
        // A device without a pump has no pump control.
        let r = radio.table()[0].rec.clone();
        let sl_inf = radio.add_cluster(&r, "SL-INF Wireless", SL_INF);
        assert!(matches!(radio.set_pump(sl_inf, FanSet::Duty(80.0), at(21_000)), Err(DeviceError::Unsupported(_))));
        radio.set_pump(sl_inf, FanSet::Release, at(21_000)).unwrap();
    }

    #[test]
    fn cl_fans_pwm_goes_through_their_filter() {
        let fake = Fake::new(MASTER, vec![rec([1; 6], MASTER, 8, 1, 3, 41)]);
        let mut radio = Radio::new(fake.clone(), "test");
        radio.connect().unwrap();
        let r = radio.table()[0].rec.clone();
        let i = radio.add_cluster(&r, "UNI FAN CL Wireless", Control { fans: Some(10), pump: None });
        fake.clear();
        let t0 = Instant::now();
        // 60 % is 153, 60.4 % 154, 60.8 % 155: sent as 152, 152 and 156 (after another
        // speed: alone the step is too small to go out); the floor, 10 %, as 25.
        for (k, duty) in [60.0, 60.4, 80.0, 60.4, 80.0, 60.8, 0.0].into_iter().enumerate() {
            radio.set_speed(i, FanSet::Duty(duty), t0 + Duration::from_millis(100 * k as u64)).unwrap();
        }
        assert_eq!(pwms(&fake), [152, 204, 152, 204, 156, 25], "154 is sent as 152 too: no new frame");
        assert!(fake.frames().iter().all(|f| f.2[18..21] == [f.2[17], f.2[17], 0]));
    }
}
