//! One device's worker thread. It owns the driver, does all of its I/O, and keeps
//! the device going:
//!
//! - **Errors** are logged, at most one warning per [`LOG_EVERY`] (the rest go to
//!   the debug log and are counted). [`MAX_ERRORS`] in a row, or a disconnect, end
//!   the session: the fans get their exit settings, the device is let go of.
//!   Fan requests that fail to reach the device count too ([`MAX_FAN_ERRORS`] in a
//!   row), so a wedged fan hub is restarted even while its lighting still works.
//! - **Restarts**: after a failed session the worker waits (1 s, doubling up to
//!   30 s; see [`Timing`]) and starts the same device again, unless it
//!   was unplugged and can be found again (`reopen`): then the worker ends, and the
//!   device manager opens the device afresh when it is back (see `devices.rs`).
//!   Such a device also gets a fresh handle that way after [`MAX_RESTARTS`]
//!   failed restarts in a row.
//! - **Not answering**: a driver that finds its device no longer takes commands
//!   while it is still plugged in ([`DeviceError::NotAnswering`]: a Corsair Lighting
//!   Node whose writes time out) has closed it already. Nothing more is sent to it:
//!   the session ends at once, without the errors in a row or a `stop`, and the
//!   device is opened again only after a pause that grows from 30 s to 10 minutes
//!   (`Timing::not_answering`), each time with whatever little its driver sends
//!   when it opens it, or as soon as it was unplugged and is back (see
//!   `DeviceManager::mark_vanished`). It is logged once, and its error tells the
//!   user what to do. A part the firmware lights ([`Reopen::Asked`]) is given up at
//!   once instead: its driver waits for the user to ask for it again.
//! - **Reopen loops**: a device whose fresh handles keep failing before they ran
//!   `healthy_after` (it opens, then fails or vanishes again) waits longer for each
//!   next one (none after the first, then `restart_max`, doubling), and after
//!   [`MAX_CYCLES`] such handles in a row it is given up (`failed`) instead of
//!   taking its fans and handing them back forever. The count goes from handle to
//!   handle (`WorkerStatus::cycles`); a user's scan starts it afresh. A device whose
//!   managed fans couldn't be handed back (`WorkerStatus::fans_owed`) is never given
//!   up, only tried after the longest pause: they still run at Candela's last speeds.
//! - **Writes that time out** on Windows close the handle (the transport cancels
//!   the write that way: `hid_util::HidHandle`), so a single one ends the session.
//!   It is made up for by opening the device afresh at once if the handle ran well
//!   for a sixth of `healthy_after`, and a device whose handles only ever end that
//!   way is never given up, only tried after the longest pause: its fans aren't
//!   left at their last speed for good. A driver may have nobody to tell of such a
//!   write (one that asked for the fans' speeds), or that the device is gone, and an
//!   unchanged fan speed is never sent again: so the transport tells the worker itself
//!   ([`handle_dead`]), which ends the session of a device with fans at once.
//! - **A lost bus** (SMBus and I²C devices: a graphics card's port whose handle the
//!   graphics driver invalidated, a bus closed after a transaction missed its
//!   deadline): starting the same driver again would only meet the same dead
//!   handle, so the worker ends and the device manager opens that bus afresh, as a
//!   scan would, but that bus alone ([`Reopen::Bus`]): after 30 s, then 2, 5 and 10
//!   minutes ([`not_answering_pause`]) while it stays lost or fails again soon,
//!   giving up after [`MAX_BUS_TRIES`] tries. Why it was lost (the driver's
//!   [`Device::lost_because`]) is logged once and shown.
//! - **Game hold**: while a game holds a device's lighting still (`devices/hold.rs`)
//!   nothing is sent to it, restarts included: a restart (and with it the driver's
//!   `start`) waits until the hold ends. The worker notes whether the device took a
//!   frame since it started (`Mailbox::shown`): a hold doesn't begin before.
//! - **Panics** in the driver are caught: the fans are handed back and the device
//!   let go of as well as that still works, and the worker restarts it the same
//!   way. After [`MAX_PANICS`] in a row it gives the device up (`failed`).
//! - **Fan dead-man**: fan control talks to every managed channel about once a
//!   second. When it has been silent for 10 s (its thread hung or keeps
//!   failing), the managed channels run at full speed until it speaks again; fan
//!   control can also ask for that at once ([`Command::FullSpeed`]).
//! - **Suspend**: the fans are handed back and the device left as it is, with no I/O
//!   at all, until it is woken (stopped and started again: it may have lost power).
//! - **Hand-back before shutdown** ([`Command::HandBackFans`]): the fans get their
//!   exit settings and nothing takes them again before the worker stops.
//! - **Settings for now** (`devices/for_now.rs`): what the running profile sets on a
//!   mouse is set while the worker drives it, looked at once a minute, also while a
//!   game holds its lighting still, and taken back before the device is let go of.
//! - **Exit settings that fail** are sent again at once ([`LET_GO_TRIES`]). Whether
//!   they got through in the end is in `WorkerStatus::fans_left`: if not, fan control
//!   sends them again itself, once the device runs again and even while it is paused
//!   ([`super::FanRequest::owed`]). A device that is closed for good (turned off, handed
//!   back, the service ends) gets them for as long as the manager waits for its worker
//!   ([`Ctl::last_tries`]).
//! - **Devices given back only as a whole** ([`back_by_stop`]: Corsair's hubs, whose
//!   opening takes them already) are handed back by their `stop` alone. Until one went
//!   through, the device counts as taken (`WorkerStatus::taken`) and its fans as not
//!   handed back, so their records for the emergency service stay. One opened while
//!   paused is stopped at once, and taken again when it resumes; a stop that fails
//!   while it is paused is said once (log and status) and tried again after pauses that
//!   grow from `Timing::restart_min` to `restart_max`. A device of any other driver
//!   that never started isn't stopped.
//! - **The look for the sleep** ([`Command::Sleep`], after one of those two): the
//!   user's choice for the time the PC sleeps or is off, if there is still time;
//!   then no I/O, and a device that shows it isn't stopped when the worker ends.
//! - **A frame at once**: whenever the device takes frames again (started, started
//!   again, resumed, woken), the render loop is woken (`Shared::wake`), so even
//!   while it rests (nothing moves) the device gets its colours at once rather than
//!   with the next keep-alive frame up to a second later. Frames that came while it
//!   was stopped are dropped, as they may be stale.
//! - **Still frames go out again**: a frame that repeats the one before isn't sent,
//!   except now and then while the lighting stands still ([`Resends`], at the
//!   device's [`Resend`] pace), so a write the device took but didn't show is put
//!   right within about a second, not left until the lighting changes.
//! - **Lighting that stands still only** ([`candela_core::OutputMode::Still`]): the
//!   render loop sends such a device settled frames alone, or an effect of its own to
//!   play ([`super::Show`]), and the worker counts how many are written, as the device
//!   may keep each one in its flash: never sooner after the last than its driver says
//!   ([`StillPace`]), and no more than the service's record of its stored writes allows
//!   ([`super::still_record`]: 60 at once, then one every ten minutes, or every hour for
//!   a device that stores every change for certain, kept over restarts). While none is
//!   allowed its status says when the next goes out ([`still_note`]). One it leaves
//!   out comes again a second later. None is ever written again
//!   unchanged, whatever its driver's [`Resend`] says; one that asks for keepalives gets
//!   only those ([`Device::keepalive`]: is the device still there?).
//! - **Devices slower than the render loop** (a fan hub at 10 updates a second, an
//!   AIO's fans at 30, RAM on the SMBus) are shown the lighting for the moment each
//!   write goes out, drawn between the two newest frames ([`Sampler`]), so their
//!   motion is even instead of jumping on by a whole number of render frames each
//!   time; a driver that sends a frame in parts takes fresher lighting for each
//!   part ([`Device::write_frame_fresh`]), so a hub's last port isn't three
//!   ports' time behind its first. When the render loop rests they still end on
//!   its last frame in full. Devices that keep up get every frame as it comes, as
//!   before.

use super::{
    Command, Counting, DeviceShape, FanReply, Health, Live, Mailbox, PageAsk, PageDone, Posted, RateMeter, Taken, WorkerState,
    WorkerStatus, frame_interval, lock_status, release_fans, set_state,
};
use super::for_now::{ForNow, Keeper};
use crate::render::Wake;
use crate::supervise::{Backoff, panic_message};
use super::still_record::{STILL_BURST, StillRecord};
use candela_core::{Capabilities, Device, DeviceError, DeviceResult, FanSet, OwnPlay, Rgb, SleepShow, StillWear};
use candela_core::Resend;
use candela_drivers::hid_util::Dead;
use std::cell::Cell;
use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

/// Errors in a row before the session ends (the device may be wedged; a restart
/// sends it everything afresh).
pub const MAX_ERRORS: u32 = 20;
/// Fan requests in a row (about one a second) that failed to reach the device
/// before the session ends like for lighting errors: the fans get their exit
/// settings and the device is started afresh.
pub const MAX_FAN_ERRORS: u32 = 5;
/// Panics in a row before the worker gives the device up.
pub const MAX_PANICS: u32 = 3;
/// Failed restarts in a row before a device that can be found again gets a fresh
/// handle instead: its worker ends, and the manager opens it afresh.
pub const MAX_RESTARTS: u32 = 3;
/// Handles in a row that end before running `healthy_after` (failing or vanishing)
/// before a device that can be found again is given up.
pub const MAX_CYCLES: u32 = 4;
/// Tries in a row at opening a lost bus afresh (each one that doesn't find the
/// device, or whose device fails again before `healthy_after`) before the device
/// is given up, the loss itself counted as the first.
pub const MAX_BUS_TRIES: u32 = 5;

/// Tries at leaving the fans at their exit settings when the device is let go of,
/// `Timing::error_pause` apart, the last one begun within [`LET_GO_WITHIN`]: one write
/// that fails mustn't leave a pump at a low speed for a whole game, and one that hangs
/// mustn't hold up the PC's sleep or shutdown.
const LET_GO_TRIES: u32 = 3;
/// See [`LET_GO_TRIES`].
const LET_GO_WITHIN: Duration = Duration::from_millis(500);

/// What a call found out about its handle ([`handle_dead`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Died {
    /// Closed for a write that timed out.
    TimedOut,
    /// Its device is gone.
    Gone,
}

thread_local! {
    /// See [`handle_dead`].
    static DIED: Cell<Option<Died>> = const { Cell::new(None) };
}

/// A call on this thread, a device's worker, found that nothing reaches the device
/// through its handle any more (`hid_util::on_dead_handle`).
pub(crate) fn handle_dead(dead: Dead<'_>) {
    match dead {
        Dead::TimedOut(_) => DIED.set(Some(Died::TimedOut)),
        // (So does every call after the write that timed out.)
        Dead::Gone => DIED.set(DIED.get().or(Some(Died::Gone))),
    }
}

/// What becomes of a device whose session ended with an error.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reopen {
    /// The worker starts the same device again.
    No,
    /// A disconnected device (or one that keeps failing) ends the worker, to be
    /// opened afresh by the manager when it is back (USB, OpenRGB).
    Handle,
    /// The same, for a device on a bus of its own whose bus may be lost (SMBus,
    /// I²C): opened afresh after growing pauses, by a look at that bus alone.
    Bus,
    /// A part of the computer its firmware lights (an HP OMEN laptop's keyboard): the
    /// worker starts it again as for `No`, but one that stopped answering
    /// ([`DeviceError::NotAnswering`]) is given up at once, without a try later: its
    /// driver sends it nothing more until the user asks for it again (its error says
    /// how).
    Asked,
}

impl From<bool> for Reopen {
    fn from(reopen: bool) -> Self {
        if reopen { Reopen::Handle } else { Reopen::No }
    }
}
/// Why a device takes no setting while the PC goes to sleep ([`Ctl::frozen`]).
pub(super) const ASLEEP: &str = "the PC is going to sleep";
/// Why a paused device isn't asked for, or sent, what it keeps itself.
const PAUSED: &str = "Candela doesn't drive this device now (paused)";
/// How often a restart that waits for a game's hold looks whether it ended.
const HELD_LOOK: Duration = Duration::from_millis(250);
/// At most one warning per device this often about its errors.
pub const LOG_EVERY: Duration = Duration::from_secs(30);
/// A frame may go out this much less than an interval after the one before (an
/// eighth of the interval at most). The render loop's frames come at about the
/// device's pace: one that comes a hair early goes at once instead of after a nap
/// of a few microseconds (a second wake-up for every frame), and after one that
/// came late, the next ones catch up by this much each (see [`pace`]).
const PACE_SLACK: Duration = Duration::from_millis(2);

/// How long a frame that comes at `now` waits for its device's pace, if at all.
/// `last` is when the frame before started to go out, `due` when the next one is
/// due by the device's rate (see [`next_due`]). A frame goes an interval less
/// [`PACE_SLACK`] after the one before at the soonest, and at most an interval
/// ahead of the device's schedule: a late frame doesn't make every one after it
/// wait, a nap that ends late doesn't push the schedule back, and on average no
/// more frames go out than the device's rate.
pub(super) fn pace(
    last: Option<Instant>,
    due: Option<Instant>,
    now: Instant,
    interval: Duration,
) -> Option<Duration> {
    let spaced = last.map(|l| l + interval - PACE_SLACK.min(interval / 8));
    let scheduled = due.and_then(|d| d.checked_sub(interval));
    let earliest = spaced.max(scheduled)?;
    (now < earliest).then(|| earliest - now)
}

/// When the frame after one that started to go out at `started` is due: an
/// interval after this one was due, or after it went if that was later.
pub(super) fn next_due(due: Option<Instant>, started: Instant, interval: Duration) -> Instant {
    due.map_or(started, |d| d.max(started)) + interval
}

/// How many of a slow device's last writes decide how far behind the newest
/// frame its writes show the lighting (see [`Sampler`]).
const LAG_WINDOW: usize = 16;
/// Frames further apart than this aren't drawn between: the render loop rested
/// in between (it sends a keep-alive frame once a second while nothing moves).
const MAX_BLEND_GAP: Duration = Duration::from_millis(250);
/// Frames the render loop made for a device in a one-second window before it is
/// judged slow or fast again; fewer (the render loop rests) keep the judgement.
const JUDGE_AFTER: u32 = 10;

/// Shows a device slower than the render loop the lighting for the moment each
/// write goes out.
///
/// Such a device can't take every frame: it takes the newest whenever it is free,
/// so what it shows jumps on by a whole number of render frames each time, two
/// one time and three the next for an AIO's fans at 30 updates a second, six or
/// seven for a fan hub's 10, while the writes themselves come evenly. The motion
/// stutters by up to a render frame (17 ms at 60 frames a second) per write. The
/// sampler instead keeps the newest frame and the one before, each with the
/// moment it was drawn for, and shows the lighting for a fixed time before each
/// write, drawn between the two: each write moves on exactly as far as the time
/// since the last, so the motion is even. The fixed time is how far behind the
/// newest frame the last [`LAG_WINDOW`] writes came (the longest): about a render
/// frame for a device that writes whenever it is free, next to nothing for one
/// whose writes come in step with the frames (an AIO's fans at every second
/// frame), which then shows the newest frame as before.
///
/// A write that showed an earlier moment than the newest frame's, or parts of
/// several frames, is followed by the newest frame in full once its moment comes,
/// unless a newer frame comes first ([`Sampler::due`]): after a change (motion
/// that stops, a still colour picked, the lights going off) the render loop
/// rests and may send nothing newer for a second.
///
/// A device counts as slow while it misses a sixth or more of the frames made for
/// it (over a second), fast again below a tenth. The render loop draws a quarter
/// more frames than the fastest device takes (`render::frame_rate`), so each
/// device misses a fifth of them or more. Fast devices, and those that
/// check their frames against the loop they play
/// ([`candela_core::Device::frames_as_they_come`]), get the frames as they come, as
/// before.
#[derive(Default)]
pub(super) struct Sampler {
    before: Option<Posted>,
    latest: Option<Posted>,
    /// How long after the newest frame's moment the last writes started.
    lags: VecDeque<Duration>,
    /// The device doesn't show the newest frame in full (see [`Sampler::shown`]).
    owed: bool,
    slow: bool,
    /// In this one-second window: frames made for the device, and of those the
    /// ones replaced by a newer frame before it could write them.
    posts: u32,
    dropped: u32,
    /// For a device that dithers: how many of its writes the sampler dithered, its
    /// own frame count for dithering, and whether the last one showed the newest
    /// frame in full.
    dithered: u64,
    full: bool,
}

impl Sampler {
    /// Whether the device is slower than the render loop (see the type docs).
    pub(super) fn slow(&self) -> bool {
        self.slow
    }

    /// Counts a frame taken from the mailbox and those it replaced.
    pub(super) fn count(&mut self, taken: &Taken) {
        self.posts += 1 + taken.dropped;
        self.dropped += taken.dropped;
    }

    /// A frame taken was replaced by a newer one before it was written.
    pub(super) fn replaced(&mut self) {
        self.dropped += 1;
    }

    /// Keeps a frame taken from the mailbox (counted already) as the newest.
    pub(super) fn push(&mut self, taken: Taken) {
        self.before = taken.skipped.or(self.latest.take());
        self.latest = Some(taken.frame);
    }

    /// Ends a one-second window: slow or fast from now on (see the type docs).
    pub(super) fn judge(&mut self) {
        if self.posts >= JUDGE_AFTER {
            if self.dropped * 6 >= self.posts {
                self.slow = true;
            } else if self.dropped * 10 < self.posts {
                self.slow = false;
                (self.before, self.latest) = (None, None);
                self.lags.clear();
                self.owed = false;
            }
        }
        (self.posts, self.dropped) = (0, 0);
    }

    /// The lighting to show for a write that starts at `now`: drawn between the
    /// newest frame and the one before, for a fixed time before `now` (see the
    /// type docs). `None` before the first frame.
    pub(super) fn sample(&mut self, now: Instant) -> Option<Vec<Rgb>> {
        let latest = self.latest.as_ref()?;
        let lag = now.saturating_duration_since(latest.at);
        let before = self.before.as_ref().filter(|b| {
            b.colors.len() == latest.colors.len()
                && b.at < latest.at
                && latest.at - b.at <= MAX_BLEND_GAP
        });
        // A device that dithers mixes the values before rounding and dithers once.
        let fine = latest.fine.as_ref();
        let before = before.filter(|b| fine.is_none() || b.fine.as_ref().is_some_and(|f| Some(f.len()) == fine.map(Vec::len)));
        let Some(before) = before else {
            self.full = true;
            return Some(match fine {
                Some(fine) => dither(&mut self.dithered, fine, fine, 1.0),
                None => latest.colors.clone(),
            });
        };
        let gap = latest.at - before.at;
        // A write later than a frame after the newest (the render loop is late or
        // resting) says nothing about this device's pace.
        if lag <= gap {
            if self.lags.len() == LAG_WINDOW {
                self.lags.pop_front();
            }
            self.lags.push_back(lag);
        }
        let behind = self.behind();
        // The moment shown, `now - behind`, as a share of the way from `before`
        // to `latest`.
        let k = ((lag + gap).as_secs_f64() - behind.as_secs_f64()) / gap.as_secs_f64();
        self.full = k >= 1.0;
        if let (Some(a), Some(b)) = (before.fine.as_ref(), fine) {
            return Some(dither(&mut self.dithered, a, b, k));
        }
        Some(blend(&before.colors, &latest.colors, k))
    }


    /// How far behind the newest frame's moment the lighting shown is (see the
    /// type docs).
    fn behind(&self) -> Duration {
        self.lags.iter().copied().max().unwrap_or_default()
    }

    /// After a write, or a frame left out because it repeated the one before:
    /// the device shows `shown`, or (`mixed`) parts of several frames. Unless that
    /// is the newest frame in full, the device is owed it (see [`Sampler::due`]).
    pub(super) fn shown(&mut self, shown: &[Rgb], mixed: bool) {
        self.owed = mixed
            || self.latest.as_ref().is_some_and(|l| match l.fine {
                // Dithered here: in full when it was the newest frame's values.
                Some(_) => !self.full,
                None => l.colors != shown,
            });
    }

    /// After a failed write: nothing is owed, the next frame tries again (as for
    /// any device).
    pub(super) fn failed(&mut self) {
        self.owed = false;
    }

    /// When a device that doesn't show the newest frame in full is due to get
    /// it: when the moment the frame was drawn for comes for the device, as far
    /// behind as its writes show the lighting. `None` when nothing is owed.
    pub(super) fn due(&self) -> Option<Instant> {
        let latest = self.latest.as_ref().filter(|_| self.owed)?;
        Some(latest.at + self.behind())
    }

    /// The newest frame in full, for a write when it is [due](Sampler::due) and
    /// nothing newer came. The write's outcome says what is owed after it.
    pub(super) fn finish(&mut self) -> Option<Vec<Rgb>> {
        self.owed = false;
        self.full = true;
        let latest = self.latest.as_ref()?;
        match &latest.fine {
            Some(fine) => Some(dither(&mut self.dithered, fine, fine, 1.0)),
            None => Some(latest.colors.clone()),
        }
    }
}

/// `a` moved `k` of the way to `b` (values before rounding, see `Posted::fine`),
/// dithered as frame `frame` of the device's own count, which moves on.
fn dither(frame: &mut u64, a: &[[u16; 3]], b: &[[u16; 3]], k: f64) -> Vec<Rgb> {
    let n = *frame;
    *frame += 1;
    let w = (k.clamp(0.0, 1.0) * 256.0).round() as u32;
    let mix = |x: u16, y: u16| ((u32::from(x) * (256 - w) + u32::from(y) * w + 128) >> 8) as u16;
    a.iter()
        .zip(b)
        .enumerate()
        .map(|(led, (x, y))| candela_core::output::dither([mix(x[0], y[0]), mix(x[1], y[1]), mix(x[2], y[2])], n, led))
        .collect()
}

/// `a` moved `k` of the way to `b` (0 to 1).
fn blend(a: &[Rgb], b: &[Rgb], k: f64) -> Vec<Rgb> {
    if k >= 1.0 {
        return b.to_vec();
    }
    if k <= 0.0 {
        return a.to_vec();
    }
    let w = (k * 256.0).round() as u32;
    let mix = |x: u8, y: u8| ((u32::from(x) * (256 - w) + u32::from(y) * w + 128) >> 8) as u8;
    a.iter()
        .zip(b)
        .map(|(x, y)| Rgb::new(mix(x.r, y.r), mix(x.g, y.g), mix(x.b, y.b)))
        .collect()
}

/// When a frame that repeats the one before goes out again all the same, so a
/// write the device took but didn't show is put right while the lighting stands
/// still (see [`Resend`]). It goes by the frames that come in: while the render
/// loop rests that is one a second, and a held or paused device gets none, so it
/// gets no resends either.
#[derive(Default)]
pub(super) struct Resends {
    /// When the last frame that changed something was written.
    changed: Option<Instant>,
    /// When the frame was last written again since.
    sent: Option<Instant>,
}

impl Resends {
    /// A frame that changed something was written at `at`.
    pub(super) fn changed(&mut self, at: Instant) {
        self.changed = Some(at);
        self.sent = None;
    }

    /// The unchanged frame was written again at `at`.
    pub(super) fn sent(&mut self, at: Instant) {
        self.sent = Some(at);
    }

    /// Whether an unchanged frame that comes at `now` goes out again: `first`
    /// after the last change (`every` if the device has no `first`), then every
    /// `every`.
    pub(super) fn due(&self, rule: Resend, now: Instant) -> bool {
        let Some(changed) = self.changed else {
            return false;
        };
        let (since, wait) = match self.sent {
            None => (changed, rule.first.or(rule.every)),
            Some(sent) => (sent, rule.every),
        };
        wait.is_some_and(|wait| now >= since + wait)
    }
}

/// How a device's frames go out, as it says now: that changes with its zones and options,
/// and with what it finds out about itself once it runs (a lamp that keeps every colour).
struct Rate {
    /// The least time between two frames, start to start.
    gap: Duration,
    /// Only lighting that stands still, settled and counted ([`StillPace`]), and at
    /// least this long after the last.
    still: Option<Duration>,
    /// The longest time without a frame or a keepalive: half the device's timeout, so it
    /// never reverts to its own effect (the shortest is the KP7 keypad's 50 ms).
    keepalive: Option<Duration>,
}

impl Rate {
    fn of(caps: &Capabilities) -> Self {
        let keepalive = caps.keepalive_ms.map(|ms| Duration::from_millis((ms as u64 / 2).max(20)));
        Self { gap: frame_interval(caps), still: caps.output.still(), keepalive }
    }
}

/// The least time between two writes of a device that only takes lighting that stands
/// still, as its driver says; how many go out over time is the record's
/// ([`StillRecord`]).
#[derive(Default)]
pub(super) struct StillPace {
    /// When the last one went out.
    last: Option<Instant>,
}

impl StillPace {
    /// Whether one may go out at `now`, `gap` being the least time after the last.
    pub(super) fn allows(&self, gap: Duration, now: Instant) -> bool {
        self.last.is_none_or(|last| now >= last + gap)
    }

    /// One goes out at `now`.
    pub(super) fn wrote(&mut self, now: Instant) {
        self.last = Some(now);
    }
}

/// What the status says while a device that only takes lighting that stands still may
/// take no more changes for a while: why, and when the next goes out (local time).
pub(super) fn still_note(wear: StillWear, next: SystemTime) -> String {
    let t = time::OffsetDateTime::from(next).to_offset(crate::gamelog::local_offset());
    let stores = if wear.stores { "It stores every change" } else { "It may store every change" };
    format!(
        "Its lighting changed often lately. {stores}, so the next change goes out at {:02}:{:02} at the earliest.",
        t.hour(),
        t.minute()
    )
}

/// The worker's pauses and limits (shorter in tests).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Timing {
    /// The first pause before a restart; it doubles with every failure in a row up
    /// to `restart_max`.
    pub restart_min: Duration,
    pub restart_max: Duration,
    /// A session that ran this long counts as healthy: the next failure waits
    /// `restart_min` again, and earlier panics are forgiven.
    pub healthy_after: Duration,
    /// Fan control sets every managed channel about once a second; this long
    /// without a word, the managed channels run at full speed until it is back.
    pub fan_deadman: Duration,
    /// Full speed is sent again this often meanwhile: some hardware reverts to its
    /// own control without refreshes.
    pub deadman_refresh: Duration,
    /// The pause after a failed write before the next.
    pub error_pause: Duration,
    /// How long stopping a worker waits for it to let go of its device; one that
    /// takes longer (stuck in a driver) is logged and left to finish on its own, its
    /// device still counted as open.
    pub stop_wait: Duration,
    /// The first pause before a device that stopped answering is opened again;
    /// the next ones are 4, 10 and then 20 times as long ([`not_answering_pause`]).
    pub not_answering: Duration,
    /// Counting a port's LEDs ends by itself this long after the last change.
    pub count: Duration,
    /// A device that started takes frames for this long before a game's hold may
    /// begin: long enough for a still frame it missed to go out once more, a
    /// second after the first ([`Resend::SLOW`]), with the render loop resting
    /// (a frame a second).
    pub shown: Duration,
}

impl Timing {
    pub const NORMAL: Timing = Timing {
        restart_min: Duration::from_secs(1),
        restart_max: Duration::from_secs(30),
        healthy_after: Duration::from_secs(60),
        fan_deadman: Duration::from_secs(10),
        deadman_refresh: Duration::from_secs(1),
        error_pause: Duration::from_millis(100),
        stop_wait: Duration::from_secs(5),
        not_answering: Duration::from_secs(30),
        count: Duration::from_secs(120),
        shown: Duration::from_millis(2200),
    };
}

impl Default for Timing {
    fn default() -> Self {
        Self::NORMAL
    }
}

/// What the worker needs of its device's entry in the manager.
#[derive(Clone)]
pub(super) struct Shared {
    pub mailbox: Arc<Mailbox>,
    pub status: Arc<Mutex<WorkerStatus>>,
    pub timing: Timing,
    /// The render loop's, woken when the device takes frames again.
    pub wake: Arc<Wake>,
    /// What the running profile sets on the device for now, and its own values.
    pub for_now: Arc<ForNow>,
    /// How many stored writes the devices that only take still lighting have used.
    pub still: Arc<StillRecord>,
}

/// How a session ended.
#[derive(Debug)]
enum End {
    /// Told to stop: the fans were handed back and the device let go of.
    Stopped,
    /// The device failed; it was let go of as well as that still worked.
    Failed(DeviceError),
    /// The USB device list says it was unplugged: nothing failed, so it is not
    /// counted against it, and it is opened as soon as it is back.
    Unplugged,
}

/// The managed fan channels and the dead-man switch.
#[derive(Default)]
struct FanHold {
    /// Every managed channel with its exit setting, from the latest fan request; none
    /// once they were left at those.
    exit: Vec<(String, Option<FanSet>)>,
    /// They were, since that request (`WorkerStatus::fans_left`).
    left: bool,
    /// That they couldn't be was logged, since that request.
    said: bool,
    /// When the latest fan request came, or the device was started since.
    last: Option<Instant>,
    /// Running the managed channels at full speed for want of fan control.
    full: bool,
    full_sent: Option<Instant>,
}

impl FanHold {
    /// Runs the managed channels at full speed when fan control has been silent
    /// too long (or asked for it), refreshing it every second.
    fn check(&mut self, device: &mut dyn Device, now: Instant, t: &Timing) {
        if self.exit.is_empty() {
            return;
        }
        let silent = self
            .last
            .is_some_and(|l| now.saturating_duration_since(l) >= t.fan_deadman);
        if silent && !self.full {
            tracing::warn!(
                "{}: no word from fan control for {} s; its managed fans and pumps run at full speed until it is back",
                device.info().said(),
                t.fan_deadman.as_secs()
            );
            self.full = true;
        }
        if !self.full
            || self
                .full_sent
                .is_some_and(|s| now.saturating_duration_since(s) < t.deadman_refresh)
        {
            return;
        }
        self.full_sent = Some(now);
        for (channel, _) in &self.exit {
            if let Err(e) = device.set_fan(channel, FanSet::Duty(100.0)) {
                tracing::debug!(
                    "{}: fan channel {channel}: full speed failed: {e}",
                    device.info().said()
                );
            }
        }
        // Drivers that only note a duty send it with the readings.
        let _ = device.fan_readings();
    }

    /// Fan control spoke.
    fn heard(&mut self, device: &dyn Device, now: Instant) {
        self.last = Some(now);
        (self.left, self.said) = (false, false);
        if self.full {
            tracing::info!("{}: fan control is back", device.info().said());
            self.full = false;
            self.full_sent = None;
        }
    }

    /// The device was started (again): fan control has until the dead-man's time from
    /// now to speak, should channels be left over that couldn't be handed back.
    fn started(&mut self, now: Instant) {
        self.last = self.last.map(|_| now);
    }

    /// Hands the managed channels back (exit settings, then a release), again if that
    /// fails (see [`LET_GO_TRIES`]). `Err`: what the last try met; the channels stay in
    /// the list then, for when the worker lets go of the device for good.
    fn release(&mut self, device: &mut dyn Device, t: &Timing) -> DeviceResult<()> {
        self.full = false;
        self.full_sent = None;
        if self.exit.is_empty() {
            return Ok(());
        }
        // (Not what an earlier release said.)
        self.left = false;
        let began = Instant::now();
        let mut tries = 0;
        loop {
            tries += 1;
            let Err(e) = release_fans(device, &self.exit, self.said) else {
                self.left = true;
                self.exit.clear();
                return Ok(());
            };
            self.said = true;
            // (Nothing reaches a device that is gone.)
            let gone = matches!(e, DeviceError::Disconnected | DeviceError::NotAnswering(_));
            if gone || tries == LET_GO_TRIES || began.elapsed() + t.error_pause > LET_GO_WITHIN {
                return Err(e);
            }
            std::thread::sleep(t.error_pause);
        }
    }
}

/// What the worker keeps across restarts.
#[derive(Default)]
struct Ctl {
    /// Paused by an auto-profile rule (`Command::Pause`).
    paused: bool,
    /// The system is about to sleep: no I/O at all until woken.
    frozen: bool,
    /// The fans were handed back for good (the service is stopping).
    fans_done: bool,
    /// It shows the user's look for the sleep (`Command::Sleep`): letting go leaves
    /// it as it is (no `stop`) until it wakes.
    look_kept: bool,
    hold: FanHold,
    log: ErrorLog,
    /// The last write timed out, and nothing worked since: a disconnect now is the
    /// handle closed for it (Windows), not an unplugged device.
    timed_out: bool,
    /// The handle was closed for one: nothing works on it any more in this session, even
    /// if a device that had nothing to do since says that all is well.
    closed: bool,
    /// What the manager last heard of the device beside its zones.
    live: Option<Live>,
    /// The writes of a device that only takes lighting that stands still.
    still: StillPace,
    /// When the running profile's settings are next looked at (`devices/for_now.rs`).
    for_now: Keeper,
    /// The device is given back only by its `stop` ([`back_by_stop`]), and may still be
    /// Candela's: its opening or a start took it, and no stop went through since
    /// (`WorkerStatus::taken`).
    taken: bool,
    /// Paused and still taken after a stop that failed: when it is tried again, and the
    /// pause that led there (it doubles, from `Timing::restart_min` up to `restart_max`).
    stop_again: Option<(Instant, Duration)>,
}

/// Why a paused device is shown with an error: it couldn't be stopped, and Corsair's hubs
/// are handed back only by that ([`Ctl::stop_failed`]).
const NOT_BACK: &str = "it couldn't be handed back";

/// Whether `device` is given back only as a whole, by its `stop`: Corsair's hubs, whose
/// opening takes them already (`candela_drivers::opening_takes`). Setting one of its
/// channels back to the device's own control doesn't hand it back.
fn back_by_stop(device: &dyn Device) -> bool {
    candela_drivers::opening_takes(&device.info().driver)
}

/// A memory stick (`candela_smbus::dram_lighting`) may still owe the end of a
/// bracket it began, also once it isn't active (paused, or waiting to start
/// again): it gets its stop when its worker is told to end, which returns at once
/// when nothing is owed. Every other device as before.
fn stops_at_end(device: &dyn Device) -> bool {
    device.info().driver == candela_smbus::dram_lighting::DRIVER
}

impl Ctl {
    /// Whether a device that only takes lighting that stands still may be written now:
    /// `gap` after the last write, and as its record of stored writes allows.
    fn still_allows(&self, w: &Shared, device: &dyn Device, gap: Duration) -> bool {
        self.still.allows(gap, Instant::now()) && w.still.allows(&device.info().id, device.still_wear(), SystemTime::now())
    }

    /// Counts a write to a device that only takes lighting that stands still, at `now`.
    fn wrote_still(&mut self, w: &Shared, device: &dyn Device, now: Instant) {
        self.still.wrote(now);
        let wear = device.still_wear();
        if !w.still.wrote(&device.info().id, wear, SystemTime::now()) {
            return;
        }
        let name = device.info().said();
        if wear.stores {
            tracing::info!(
                "{name}: its lighting used up {STILL_BURST} stored writes in a short while; it now follows at most once an hour, \
                 as it keeps every change in its memory"
            );
        } else {
            tracing::info!(
                "{name}: its lighting used up {STILL_BURST} stored writes in a short while; it now follows at most every ten \
                 minutes, as it may keep every change in its memory"
            );
        }
    }

    /// Whether the managed fans were handed back (`WorkerStatus::fans_left`): they got
    /// their exit settings ([`FanHold::left`]); on a device given back only by its stop
    /// ([`back_by_stop`]), once that went through, with nothing owed.
    fn left(&self, device: &dyn Device) -> bool {
        if back_by_stop(device) { !self.taken && self.hold.exit.is_empty() } else { self.hold.left }
    }

    /// Says in the status whether the managed fans were handed back ([`Ctl::left`]),
    /// whether they are still owed that, and whether the device is still taken.
    fn tell_fans(&self, device: &dyn Device, w: &Shared) {
        let left = self.left(device);
        let mut s = lock_status(&w.status);
        // (Without a fan request yet, an earlier handle's word stands. Exit settings
        // that went out to a device still taken are owed its stop.)
        s.fans_owed = !left && (s.fans_owed || !self.hold.exit.is_empty() || self.hold.left);
        s.fans_left = left;
        s.taken = self.taken;
    }

    /// Hands the managed fans back ([`FanHold::release`]), and says in the status whether
    /// that got through.
    fn leave_fans(&mut self, device: &mut dyn Device, w: &Shared) -> DeviceResult<()> {
        let left = self.hold.release(device, &w.timing);
        self.tell_fans(device, w);
        left
    }

    /// Starts the device. One given back only by its stop counts as taken from now on,
    /// whether the start works or not.
    fn start(&mut self, device: &mut dyn Device, w: &Shared) -> DeviceResult<()> {
        self.stop_again = None;
        if back_by_stop(device) {
            self.taken = true;
            let mut s = lock_status(&w.status);
            (s.taken, s.fans_left) = (true, false);
        }
        device.start()
    }

    /// Lets go of the device ([`Device::stop`]). One given back only by its stop is
    /// Candela's no more once that went through: its channels that only go back that way
    /// went back with it, and the status says so.
    fn stop(&mut self, device: &mut dyn Device, w: &Shared) -> DeviceResult<()> {
        let stopped = self.stop_counted(device, w);
        if stopped.is_ok() && self.taken {
            self.taken = false;
            let only: Vec<String> =
                device.fan_channels().into_iter().filter(|c| c.only_hands_back).map(|c| c.id).collect();
            self.hold.exit.retain(|(channel, _)| !only.contains(channel));
            self.tell_fans(device, w);
            if self.stop_again.take().is_some() {
                tracing::info!("{}: handed back after all", device.info().said());
                let mut s = lock_status(&w.status);
                if s.error.as_deref().is_some_and(|e| e.starts_with(NOT_BACK)) {
                    s.error = None;
                }
            }
        }
        stopped
    }

    /// [`Device::stop`]; for a device whose stop would write a change it may store
    /// ([`Device::stop_stores`]), counted as one of its stored writes (also when it
    /// fails: the device may have it), and while its record allows none,
    /// [`Device::stop_keeping`] in its place.
    fn stop_counted(&mut self, device: &mut dyn Device, w: &Shared) -> DeviceResult<()> {
        if !device.stop_stores() {
            return device.stop();
        }
        if !w.still.allows(&device.info().id, device.still_wear(), SystemTime::now()) {
            tracing::info!(
                "{}: it may take no more stored writes for now, so it keeps Candela's last colours instead of getting \
                 back the ones it had",
                device.info().said()
            );
            return device.stop_keeping();
        }
        let stopped = device.stop();
        self.wrote_still(w, device, Instant::now());
        stopped
    }

    /// The stop of a paused device that is still taken failed (`e`): said once, in the log
    /// and the status, and tried again after a pause that grows ([`Ctl::stop_again`]).
    fn stop_failed(&mut self, device: &dyn Device, w: &Shared, e: &DeviceError) {
        let pause = match self.stop_again {
            Some((_, pause)) => (pause * 2).min(w.timing.restart_max),
            None => {
                tracing::warn!(
                    "{}: it couldn't be handed back ({e}); Candela tries again while it is paused",
                    device.info().said()
                );
                let error = format!("{NOT_BACK}: {e}");
                let mut s = lock_status(&w.status);
                s.last_error = Some(error.clone());
                s.error = Some(error);
                w.timing.restart_min
            }
        };
        self.stop_again = Some((Instant::now() + pause, pause));
    }

    /// The same for a device that isn't driven any more (paused, or told to end), whose
    /// fans couldn't be handed back then: it is let go of again after it. For a device
    /// given back only by its stop, what that stop met: a device gone, or the stop's own.
    fn leave_late(&mut self, device: &mut dyn Device, w: &Shared) -> DeviceResult<()> {
        let left = self.leave_fans(device, w);
        if self.look_kept {
            return left;
        }
        let stopped = self.stop(device, w);
        if let Err(e) = &stopped {
            tracing::debug!("{}: stop after a late hand-back: {e}", device.info().said());
        }
        match left {
            Err(e @ (DeviceError::Disconnected | DeviceError::NotAnswering(_))) => Err(e),
            _ if back_by_stop(device) => stopped,
            left => left,
        }
    }

    /// Told to end, with fans that couldn't be handed back, or a device still taken: when
    /// nobody opens the device again to make up for it ([`super::Mailbox::close`]), they
    /// get more tries while the manager still waits ([`Timing::stop_wait`]).
    fn last_tries(&mut self, device: &mut dyn Device, w: &Shared) {
        let Some(told) = w.mailbox.closed() else {
            return;
        };
        let (pause, until) = (w.timing.stop_wait / 10, told + w.timing.stop_wait * 7 / 10);
        while (!self.hold.exit.is_empty() || self.taken) && Instant::now() + pause < until {
            std::thread::sleep(pause);
            let left = self.leave_late(device, w);
            if matches!(left, Err(DeviceError::Disconnected | DeviceError::NotAnswering(_))) {
                return;
            }
        }
    }

    /// Reads the device's shape back after a change, for the manager: what the
    /// worker published before is older.
    fn read_back(&mut self, device: &dyn Device, status: &Mutex<WorkerStatus>, rate: &mut Rate) -> DeviceShape {
        let shape = DeviceShape::of(device);
        *rate = Rate::of(&shape.caps);
        self.live = Some(Live {
            caps: shape.caps.clone(),
            options: shape.options.clone(),
            battery: shape.battery,
        });
        lock_status(status).live = None;
        shape
    }

    /// Publishes what changed on the device by itself since the last look.
    fn look(&mut self, device: &dyn Device, status: &Mutex<WorkerStatus>, rate: &mut Rate) {
        let now = Some(Live::of(device));
        if now != self.live {
            *rate = Rate::of(&device.capabilities());
            lock_status(status).live.clone_from(&now);
            self.live = now;
        }
    }

    /// Notes what an error or a success says of a write that timed out.
    fn note(&mut self, e: Option<&DeviceError>) {
        match e {
            Some(DeviceError::Timeout) => self.timed_out = true,
            Some(DeviceError::Disconnected) => {}
            _ => self.timed_out = self.closed,
        }
    }
}

/// Rate-limited error logging for one device.
#[derive(Default)]
struct ErrorLog {
    last_warn: Option<Instant>,
    /// Errors not warned about since the last warning.
    quiet: u32,
}

impl ErrorLog {
    fn error(&mut self, name: &str, e: &DeviceError) {
        let now = Instant::now();
        if self
            .last_warn
            .is_some_and(|t| now.saturating_duration_since(t) < LOG_EVERY)
        {
            self.quiet += 1;
            tracing::debug!("{name}: {e}");
            return;
        }
        if self.quiet > 0 {
            tracing::warn!(
                "{name}: {e} ({} more errors since the last warning)",
                self.quiet
            );
        } else {
            tracing::warn!("{name}: {e}");
        }
        self.quiet = 0;
        self.last_warn = Some(now);
    }
}

/// Runs a device until told to stop, restarting it after failures (see the module
/// docs). `paused`: start released (no `start`, no I/O). `reopen`: a disconnected
/// device ends the worker, to be opened afresh by the manager; otherwise the worker
/// starts the same device again (see [`Reopen`]).
pub(super) fn run(device: Box<dyn Device>, w: Shared, paused: bool, reopen: impl Into<Reopen>) {
    let how = reopen.into();
    let reopen = matches!(how, Reopen::Handle | Reopen::Bus);
    let mut device = device;
    // (Corsair's hubs: their opening took them.)
    let taken = back_by_stop(device.as_ref());
    let mut ctl = Ctl {
        paused,
        // (As the device's last worker left them.)
        hold: FanHold { left: lock_status(&w.status).fans_left, ..Default::default() },
        live: Some(Live::of(device.as_ref())),
        taken,
        ..Default::default()
    };
    if taken {
        let mut s = lock_status(&w.status);
        (s.taken, s.fans_left) = (true, false);
    }
    let mut backoff = Backoff::new(w.timing.restart_min, w.timing.restart_max);
    let mut panics = 0u32;
    let mut failures = 0u32;
    // Earlier handles of this device that ended before running well.
    let mut cycles = lock_status(&w.status).cycles;
    loop {
        let started = Instant::now();
        ctl.closed = false;
        let outcome = catch_unwind(AssertUnwindSafe(|| session(device.as_mut(), &w, &mut ctl)));
        w.mailbox.set_shown(None);
        if let Ok(End::Failed(e)) = &outcome {
            ctl.note(Some(e));
        }
        // (The handle may have been closed in the very round that ended the session.)
        ctl.timed_out |= DIED.take() == Some(Died::TimedOut);
        let closed = ctl.timed_out && matches!(outcome, Ok(End::Failed(DeviceError::Disconnected)));
        let well = if closed { w.timing.healthy_after / 6 } else { w.timing.healthy_after };
        if started.elapsed() >= well {
            backoff.reset();
            panics = 0;
            failures = 0;
            cycles = 0;
        }
        let name = device.info().said();
        let why = match outcome {
            Ok(End::Stopped) => {
                finish(&w.status, WorkerState::Stopped, Health::Off, None);
                return;
            }
            Ok(End::Unplugged) if reopen => {
                tracing::warn!("{name}: unplugged; it is opened again as soon as it is back");
                // Not a failing handle: the count of those in a row starts again.
                let_handle_go(&w, &name, 1, false, DeviceError::Disconnected.to_string());
                return;
            }
            Ok(End::Unplugged) => {
                // Without reopening, as a lost connection.
                super::explain(&device.info().vendor, &DeviceError::Disconnected.to_string())
            }
            Ok(End::Failed(e)) if how == Reopen::Bus && matches!(e, DeviceError::Disconnected) => {
                let why = lost(device.as_ref(), &e);
                let_bus_go(&w, &name, cycles + 1, why);
                return;
            }
            Ok(End::Failed(_)) if reopen && closed => {
                tracing::warn!("{name}: a command timed out and then its connection ended; it is opened afresh");
                // Never given up (see the module docs).
                let_handle_go(&w, &name, (cycles + 1).min(MAX_CYCLES), true, DeviceError::Timeout.to_string());
                return;
            }
            Ok(End::Failed(e)) if reopen && matches!(e, DeviceError::Disconnected) => {
                tracing::warn!("{name}: disconnected; it is opened again when it is back");
                let owed = lock_status(&w.status).fans_owed;
                let_handle_go(&w, &name, cycles + 1, owed, e.to_string());
                return;
            }
            Ok(End::Failed(DeviceError::NotAnswering(note))) if how == Reopen::Asked => {
                // Its driver ended its use until the user asks for it again: no try
                // comes by itself, so none is promised.
                tracing::warn!("{name}: {note}");
                finish(&w.status, WorkerState::Error, Health::NotAnswering, Some(note));
                return;
            }
            Ok(End::Failed(DeviceError::NotAnswering(note))) => {
                // Its driver closed it: opening it again at once would only queue more
                // commands it doesn't take. It is tried again after a long pause.
                let wait = not_answering(&w, &name, note + crate::usb_power::hint(device.info()));
                if reopen {
                    return;
                }
                if !wait_to_restart(&w, &name, wait, &mut ctl) {
                    stopped_waiting(device.as_mut(), &w, &mut ctl);
                    return;
                }
                lock_status(&w.status).reconnects += 1;
                continue;
            }
            Ok(End::Failed(e)) => {
                failures += 1;
                let why = super::explain(&device.info().vendor, &e.to_string());
                if how == Reopen::Bus && failures > MAX_RESTARTS {
                    // The same driver on the same bus doesn't help: the bus afresh.
                    let why = match device.lost_because() {
                        Some(lost) => format!("{why} ({lost})"),
                        None => format!("still failing after {MAX_RESTARTS} restarts: {why}"),
                    };
                    let_bus_go(&w, &name, cycles + 1, why);
                    return;
                }
                if reopen && failures > MAX_RESTARTS {
                    // Starting it again on the same handle doesn't help: a fresh one.
                    tracing::warn!(
                        "{name}: still failing after {MAX_RESTARTS} restarts; opening it afresh"
                    );
                    let owed = lock_status(&w.status).fans_owed;
                    let_handle_go(&w, &name, cycles + 1, owed, why);
                    return;
                }
                why
            }
            Err(payload) => {
                panics += 1;
                let msg = panic_message(payload.as_ref());
                lock_status(&w.status).panics += 1;
                // The driver may be half-way through anything: hand the fans back and
                // let go of the device as well as that still works.
                let _ = catch_unwind(AssertUnwindSafe(|| ctl.leave_fans(device.as_mut(), &w)));
                let _ = catch_unwind(AssertUnwindSafe(|| ctl.stop(device.as_mut(), &w)));
                if panics >= MAX_PANICS {
                    tracing::error!(
                        "{name}: its driver crashed {panics} times in a row; giving it up (look for devices again to retry)"
                    );
                    let error = format!("its driver crashed {panics} times in a row: {msg}");
                    finish(&w.status, WorkerState::Error, Health::Failed, Some(error));
                    return;
                }
                format!("its driver crashed: {msg}")
            }
        };
        let wait = backoff.next();
        tracing::info!(
            "{name}: starting it again in {:.1} s ({why})",
            wait.as_secs_f32()
        );
        {
            let mut s = lock_status(&w.status);
            s.state = WorkerState::Error;
            s.fps = 0.0;
            s.health = Health::Reconnecting;
            s.error = Some(why.clone());
            s.last_error = Some(why);
            s.retry_at = Some(Instant::now() + wait);
            // It isn't running: fan control says so, not that its driver steps aside.
            s.fans_left_to = None;
        }
        if !wait_to_restart(&w, &name, wait, &mut ctl) {
            stopped_waiting(device.as_mut(), &w, &mut ctl);
            return;
        }
        lock_status(&w.status).reconnects += 1;
    }
}

/// Told to stop while the device waited to be started again: fans that didn't get
/// their exit settings when it failed get another chance, and a device still taken
/// another stop, as does a memory stick ([`stops_at_end`]).
fn stopped_waiting(device: &mut dyn Device, w: &Shared, ctl: &mut Ctl) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let _ = if ctl.taken { ctl.leave_late(device, w) } else { ctl.leave_fans(device, w) };
        if !ctl.taken && !ctl.look_kept && stops_at_end(device) && let Err(e) = ctl.stop(device, w) {
            tracing::warn!("{}: stop failed: {e}", device.info().said());
        }
        ctl.last_tries(device, w);
    }));
    finish(&w.status, WorkerState::Stopped, Health::Off, None);
}

/// Why a device's connection was lost: what its driver knows
/// ([`Device::lost_because`]), else the error itself.
fn lost(device: &dyn Device, e: &DeviceError) -> String {
    match device.lost_because() {
        Some(why) => format!("lost its connection: {why}"),
        None => e.to_string(),
    }
}

/// How long a device whose bus was lost waits before the `tries`-th look at its
/// bus: 30 s, then 2, 5 and 10 minutes (by default; see [`not_answering_pause`]).
pub(super) fn bus_pause(t: &Timing, tries: u32) -> Duration {
    not_answering_pause(t.not_answering, tries)
}

/// The last word of a worker whose device's bus is to be opened afresh (see
/// [`Reopen::Bus`]): `tries` in a row, this one included. Shown as reconnecting,
/// with why and when; after [`MAX_BUS_TRIES`] given up until the user looks for
/// devices again. Logged as a warning the first time, then at info level.
fn let_bus_go(w: &Shared, name: &str, tries: u32, why: String) {
    if tries >= MAX_BUS_TRIES {
        give_up_bus(&w.status, name, tries, &why);
        return;
    }
    let pause = bus_pause(&w.timing, tries);
    let error = format!("{why}; Candela opens its bus afresh in {}", plain(pause));
    if tries <= 1 {
        tracing::warn!("{name}: {error}");
    } else {
        tracing::info!("{name}: {error} (try {tries} of {MAX_BUS_TRIES})");
    }
    finish(&w.status, WorkerState::Error, Health::Reconnecting, Some(error));
    let mut s = lock_status(&w.status);
    s.cycles = tries;
    s.retry_at = Some(Instant::now() + pause);
}

/// Gives a device whose bus stays lost up (see [`let_bus_go`]).
pub(super) fn give_up_bus(status: &Mutex<WorkerStatus>, name: &str, tries: u32, why: &str) {
    tracing::error!(
        "{name}: its bus was opened afresh {} times and it is still lost ({why}); giving it up \
         (look for devices again to retry)",
        tries - 1
    );
    let error = format!(
        "Candela opened its bus afresh {} times, and it is still lost: {why}. Look for devices again to retry.",
        tries - 1
    );
    finish(status, WorkerState::Error, Health::Failed, Some(error));
    lock_status(status).cycles = tries;
}

/// A pause as people say it: "30 s", "2 min".
pub(super) fn plain(d: Duration) -> String {
    let s = d.as_secs();
    if s >= 60 && s.is_multiple_of(60) {
        format!("{} min", s / 60)
    } else if s > 0 {
        format!("{s} s")
    } else {
        format!("{} ms", d.as_millis())
    }
}

/// The last word of a worker whose device is to be opened afresh (it vanished, or
/// kept failing on this handle). `cycles`: handles in a row that ended so, this one
/// included, since one last ran `healthy_after`. The first is opened again as soon
/// as the device is there; the next ones wait `restart_max`, doubling (30 s, then
/// 60 s by default); after [`MAX_CYCLES`] the device is given up until the user
/// looks for devices again, unless its handles end at writes that time out or its
/// fans couldn't be handed back (`keep`).
fn let_handle_go(w: &Shared, name: &str, cycles: u32, keep: bool, error: String) {
    if cycles >= MAX_CYCLES && !keep {
        tracing::error!(
            "{name}: it failed again each time it was opened ({cycles} times in a row); giving it up \
             (look for devices again to retry)"
        );
        let error = format!("it failed again each time it was opened ({cycles} times in a row): {error}");
        finish(&w.status, WorkerState::Error, Health::Failed, Some(error));
        return;
    }
    finish(&w.status, WorkerState::Error, Health::Reconnecting, Some(error));
    let mut s = lock_status(&w.status);
    s.cycles = cycles;
    if cycles > 1 {
        let pause = w.timing.restart_max * (1 << (cycles - 2).min(2));
        tracing::info!("{name}: opened afresh {cycles} times in a row; the next try waits {} s", pause.as_secs());
        s.retry_at = Some(Instant::now() + pause);
    }
}

/// How long a device that stopped answering waits before it is opened again, the
/// `stuck`-th time in a row: `first` (30 s), then 4, 10 and 20 times as long (2, 5
/// and 10 minutes), which stays.
pub(super) fn not_answering_pause(first: Duration, stuck: u32) -> Duration {
    first * [1, 4, 10, 20][(stuck.max(1) as usize - 1).min(3)]
}

/// A device that stopped answering (see the module docs): shown so, with what its
/// driver says the user can do, and opened again after [`not_answering_pause`].
/// Logged once; the tries after it only in the debug log. Returns the pause.
fn not_answering(w: &Shared, name: &str, note: String) -> Duration {
    let mut s = lock_status(&w.status);
    s.stuck += 1;
    let wait = not_answering_pause(w.timing.not_answering, s.stuck);
    if s.stuck == 1 {
        tracing::warn!(
            "{name}: {note} (Candela closed it and sends it nothing; it opens it again in {} s, then every few minutes)",
            wait.as_secs()
        );
    } else {
        tracing::debug!("{name}: still not answering; the next try in {} s", wait.as_secs());
    }
    s.state = WorkerState::Error;
    s.fps = 0.0;
    s.health = Health::NotAnswering;
    s.error = Some(note.clone());
    s.last_error = Some(note);
    s.retry_at = Some(Instant::now() + wait);
    s.fans_left_to = None;
    wait
}

/// The worker's last word: its state, health and error.
fn finish(status: &Mutex<WorkerStatus>, state: WorkerState, health: Health, error: Option<String>) {
    let mut s = lock_status(status);
    s.state = state;
    s.fps = 0.0;
    s.health = health;
    s.retry_at = None;
    s.warning = None;
    s.warning_weight = Default::default();
    s.fans_left_to = None;
    if error.is_some() {
        s.last_error.clone_from(&error);
    }
    s.error = error;
}

/// Waits `wait` before a restart, answering what comes meanwhile without touching
/// the device, and then, while a game holds its lighting still, until the hold
/// ends (a restart sends the device its start). False when told to stop.
fn wait_to_restart(w: &Shared, name: &str, wait: Duration, ctl: &mut Ctl) -> bool {
    let mut until = Instant::now() + wait;
    let mut said = false;
    loop {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            if !w.mailbox.held() {
                return true;
            }
            if !std::mem::replace(&mut said, true) {
                tracing::info!("{name}: a game holds its lighting still; it is started again when the game ends");
            }
            until = Instant::now() + HELD_LOOK;
            continue;
        }
        let mail = w.mailbox.wait(left);
        if mail.stop {
            return false;
        }
        for cmd in mail.commands {
            const RESTARTING: &str = "the device is restarting";
            match cmd {
                // Not answered: an answer has the device's channels in it, and one
                // without any would be a device without fans from then on.
                Command::Fans { reply, .. } => drop(reply),
                Command::Resize { reply, .. }
                | Command::SetOption { reply, .. }
                | Command::SetSetup { reply, .. }
                | Command::Refresh { reply } => {
                    let _ = reply.send(Err(RESTARTING.to_string()));
                }
                Command::Detect { reply } => {
                    let _ = reply.send(Err(RESTARTING.to_string()));
                }
                Command::Count { reply, .. } => {
                    let _ = reply.send(Err(RESTARTING.to_string()));
                }
                Command::Keys { reply, .. } => {
                    let _ = reply.send(Err(RESTARTING.to_string()));
                }
                Command::Page { reply, .. } => {
                    let _ = reply.send(Err(RESTARTING.to_string()));
                }
                Command::Pause => ctl.paused = true,
                Command::Resume => ctl.paused = false,
                Command::Suspend { reply } => {
                    ctl.frozen = true;
                    let _ = reply.send(());
                }
                Command::Wake => ctl.frozen = false,
                Command::HandBackFans { reply } => {
                    ctl.fans_done = true;
                    let _ = reply.send(());
                }
                Command::FullSpeed | Command::Temperatures { .. } | Command::ForNow => {}
                Command::Sleep { reply, .. } => {
                    ctl.frozen = true;
                    let _ = reply.send(());
                }
                Command::StoreSleepEffect { reply, .. } => {
                    let _ = reply.send(Err(RESTARTING.to_string()));
                }
            }
        }
    }
}

/// One session: starts the device (unless paused or asleep), then sends frames,
/// keepalives and fan commands until told to stop or the device fails.
fn session(device: &mut dyn Device, w: &Shared, ctl: &mut Ctl) -> End {
    let name = device.info().said();
    let mut rate = Rate::of(&device.capabilities());
    let status = &w.status;

    // Whether we have control of the device (started and not paused).
    let mut active = false;
    // A look for the sleep from before is gone once the device starts again.
    ctl.look_kept = false;
    if ctl.paused {
        // (A device its opening took is handed back at once, in the loop below.)
        set_state(status, WorkerState::Paused, None);
        lock_status(status).health = Health::Connected;
    } else if !ctl.frozen {
        if let Err(e) = ctl.start(device, w) {
            undo_start(device, ctl, w);
            if matches!(e, DeviceError::NotAnswering(_)) {
                // Said once, by `run`.
                return End::Failed(e);
            }
            let msg = format!("start failed: {e}");
            ctl.log.error(&name, &e);
            let mut s = lock_status(status);
            s.error = Some(msg.clone());
            s.last_error = Some(msg);
            drop(s);
            return End::Failed(e);
        }
        active = true;
        ctl.look(device, status, &mut rate);
        ctl.hold.started(Instant::now());
        started(w, &name);
    }
    ctl.for_now.tell(Instant::now());

    let mut last_write = Instant::now();
    // When the last frame began to go out and when the next one is due: frames are
    // paced start to start, so a device that takes most of the interval to send
    // still reaches its rate.
    let (mut last_start, mut next_frame): (Option<Instant>, Option<Instant>) = (None, None);
    let mut last_frame: Vec<Rgb> = Vec::new();
    // The effect of its own it plays in place of a frame (`last_frame` is empty then).
    let mut last_play: Option<OwnPlay> = None;
    // The last write sent parts of newer frames than `last_frame` (see
    // `Device::write_frame_fresh`), or failed: the next frame goes out even if it repeats it.
    let mut mixed = false;
    // A device slower than the render loop is shown the lighting for the moment
    // each write goes out; one that checks its frames against the loop it plays
    // gets them as they come (`Device::frames_as_they_come`).
    let mut sampler = Sampler::default();
    let as_they_come = device.frames_as_they_come();
    let mut resends = Resends::default();
    let mut errors = 0u32;
    // Fan requests in a row that failed to reach the device.
    let mut fan_errors = 0u32;
    let (mut window_start, mut window_frames) = (Instant::now(), 0u32);
    let mut meter = RateMeter::default();

    // A port's LEDs are being counted (`Device::count_leds`), until then.
    let mut counting: Option<Instant> = None;
    lock_status(status).counting = None;

    // Lets go of the device: fans first, then the lighting (unless it shows the
    // user's look for the sleep, which stays). One still taken is stopped even if it
    // never started (its opening took it), and so is a memory stick ([`stops_at_end`]).
    let let_go = |device: &mut dyn Device, ctl: &mut Ctl, active: bool| {
        let owed = !ctl.hold.exit.is_empty();
        let _ = ctl.leave_fans(device, w);
        let stops = active || owed || ctl.taken || stops_at_end(device);
        if stops && !ctl.look_kept && let Err(e) = ctl.stop(device, w) {
            tracing::warn!("{}: stop failed: {e}", device.info().said());
        }
    };
    // Hands the fans back before a sleep or the service's end; a paused device's, if they
    // are still owed that or it is still taken.
    let hand_back = |device: &mut dyn Device, ctl: &mut Ctl, active: bool| {
        if active && !ctl.frozen {
            let _ = ctl.leave_fans(device, w);
        } else if !ctl.frozen && (!ctl.hold.exit.is_empty() || ctl.taken) {
            let _ = ctl.leave_late(device, w);
        }
    };

    loop {
        // Paused and still taken (opened while paused, or its stop failed): handed back
        // now, or when it is tried again. Nothing else reaches it.
        if ctl.paused
            && !ctl.frozen
            && ctl.taken
            && ctl.stop_again.is_none_or(|(due, _)| Instant::now() >= due)
            && let Err(e) = ctl.leave_late(device, w)
        {
            if matches!(e, DeviceError::Disconnected | DeviceError::NotAnswering(_)) {
                return End::Failed(e);
            }
            if ctl.taken {
                ctl.stop_failed(device, w, &e);
            }
        }
        // The last round found the device's handle dead, and its driver had nobody to
        // tell: no frame, no fan speed that changed. Its fans would stay as they are
        // from here on.
        if let Some(died) = DIED.take() {
            let closed = died == Died::TimedOut;
            ctl.timed_out |= closed;
            ctl.closed |= closed;
            if !device.fan_channels().is_empty() {
                // (A driver that knows what a closed handle means for its device says so.)
                let e = match (active && closed).then(|| device.keepalive()) {
                    Some(Err(e @ DeviceError::NotAnswering(_))) => e,
                    _ => DeviceError::Disconnected,
                };
                let_go(device, ctl, active);
                return End::Failed(e);
            }
        }
        // A slow device that doesn't show the newest frame in full gets it when
        // its moment comes and the device's pace allows, unless a newer frame
        // comes first: after a change the render loop may rest and send nothing
        // newer for a second (see `Sampler::due`).
        let finish_at = sampler.due().filter(|_| active && !ctl.frozen).map(|due| {
            let now = Instant::now();
            due.max(now + pace(last_start, next_frame, now, rate.gap).unwrap_or_default())
        });
        let wait = rate.keepalive.unwrap_or(Duration::MAX).min(Duration::from_millis(200));
        let mail = w.mailbox.wait(
            finish_at.map_or(wait, |at| wait.min(at.saturating_duration_since(Instant::now()))),
        );
        if mail.stop {
            if active && !ctl.frozen {
                w.for_now.let_go(device);
            }
            let_go(device, ctl, active);
            ctl.last_tries(device, w);
            return End::Stopped;
        }
        if mail.vanished {
            // Unplugged, as far as the USB device list says: whatever still reaches
            // it gets its exit settings (nothing, most likely).
            let_go(device, ctl, active);
            return End::Unplugged;
        }
        let frame = mail.frame;
        // Nothing newer came by then (see `finish_at`).
        let finish = frame.is_none() && finish_at.is_some_and(|at| Instant::now() >= at);
        let cycle = mail.cycle;
        for cmd in mail.commands {
            if counting.is_some() && cmd.ends_counting() {
                counting = None;
                end_counting(device, w, &last_frame);
                mixed = true;
            }
            match cmd {
                Command::Fans { exit, owed: true, reply, .. } if !active && !ctl.frozen && !ctl.fans_done => {
                    // Paused, and fans still not at their exit settings: they get those
                    // now, and the device is let go of again.
                    let channels: Vec<String> = exit.iter().map(|(c, _)| c.clone()).collect();
                    ctl.hold.exit = exit;
                    let failed = ctl.leave_late(device, w).err();
                    let errors: Vec<_> = failed
                        .iter()
                        .flat_map(|e| channels.iter().map(|c| (c.clone(), e.to_string())))
                        .collect();
                    let _ = reply.send(FanReply {
                        errors: errors.clone(),
                        failed: errors,
                        paused: true,
                        left: failed.is_none(),
                        ..Default::default()
                    });
                    if let Some(e @ (DeviceError::Disconnected | DeviceError::NotAnswering(_))) = failed {
                        return End::Failed(e);
                    }
                }
                Command::Count { reply, .. } if ctl.frozen => {
                    let _ = reply.send(Err(ASLEEP.to_string()));
                }
                Command::Count { reply, .. } if !active => {
                    let _ = reply.send(Err(PAUSED.to_string()));
                }
                Command::Count { port, reply } => {
                    let r = match port {
                        None => {
                            if counting.take().is_some() {
                                end_counting(device, w, &last_frame);
                                mixed = true;
                            }
                            Ok(())
                        }
                        Some(_) => device.count_leds(port),
                    };
                    if let (Some((port, leds)), Ok(())) = (port, &r) {
                        let until = Instant::now() + w.timing.count;
                        counting = Some(until);
                        lock_status(status).counting = Some(Counting { port, leds, until });
                    }
                    let failed = r.as_ref().err().filter(|e| !matches!(e, DeviceError::Unsupported(_))).cloned();
                    let _ = reply.send(r.map_err(|e| e.to_string()));
                    if let Some(e) = failed {
                        // The driver ended it; the next frame shows whether the device
                        // still answers.
                        if counting.take().is_some() {
                            lock_status(status).counting = None;
                        }
                        mixed = true;
                        ctl.note(Some(&e));
                        if matches!(e, DeviceError::NotAnswering(_) | DeviceError::Disconnected) {
                            let_go(device, ctl, active);
                            return End::Failed(e);
                        }
                    }
                }
                Command::Fans { owed, reply, .. } if owed || !active || ctl.frozen || ctl.fans_done => {
                    // (What is owed to a device that runs again by now: with the next
                    // request.)
                    let _ = reply.send(FanReply {
                        paused: true,
                        left: ctl.left(device),
                        ..Default::default()
                    });
                }
                Command::Fans { sets, exit, reply, .. } => {
                    ctl.hold.heard(device, Instant::now());
                    {
                        let mut s = lock_status(status);
                        (s.fans_left, s.fans_owed) = (false, false);
                    }
                    ctl.hold.exit = exit;
                    let (mut refused, mut unsent) = (Vec::new(), Vec::new());
                    // The first failure to talk to the device (not a channel it
                    // doesn't have, which a restart wouldn't change).
                    let mut failed = None;
                    for (channel, set) in sets {
                        if let Err(e) = device.set_fan(&channel, set) {
                            refused.push((channel.clone(), e.to_string()));
                            if !matches!(e, DeviceError::Unsupported(_)) {
                                unsent.push((channel, e.to_string()));
                                failed.get_or_insert(e);
                            }
                        }
                    }
                    // Asked before the answer goes, so that it is what the driver said with
                    // these sets: whoever gets the answer may see the driver say otherwise
                    // a moment later.
                    let left_to_another = device.fans_left_to().is_some();
                    let _ = reply.send(FanReply {
                        channels: device.fan_channels(),
                        readings: device.fan_readings(),
                        sensors: device.sensor_readings(),
                        errors: refused,
                        failed: unsent,
                        ..Default::default()
                    });
                    // (A driver may have had nothing to send: no news.)
                    if failed.is_some() {
                        ctl.note(failed.as_ref());
                    }
                    let Some(e) = failed else {
                        if fan_errors > 0 {
                            if fan_errors > 1 {
                                tracing::info!(
                                    "{name}: fan control works again after {fan_errors} failures in a row"
                                );
                            }
                            fan_errors = 0;
                            if errors == 0 {
                                lock_status(status).error = None;
                            }
                        }
                        continue;
                    };
                    if matches!(e, DeviceError::NotAnswering(_)) {
                        // Closed by its driver: nothing more reaches it (said once, by `run`).
                        let_go(device, ctl, active);
                        return End::Failed(e);
                    }
                    fan_errors += 1;
                    ctl.log.error(&name, &e);
                    {
                        let mut s = lock_status(status);
                        s.error = Some(format!("fan control: {e}"));
                        s.last_error = Some(format!("fan control: {e}"));
                    }
                    // A device whose fans are left to another program (its driver says so:
                    // only Corsair's older Asetek coolers while iCUE runs) isn't started
                    // afresh for the count, which a restart wouldn't change: the count goes
                    // on, and once it no longer says so, the next failure starts it afresh.
                    if matches!(e, DeviceError::Disconnected) || (fan_errors >= MAX_FAN_ERRORS && !left_to_another) {
                        if fan_errors >= MAX_FAN_ERRORS {
                            tracing::warn!(
                                "{name}: {fan_errors} failed fan requests in a row; starting it afresh"
                            );
                        }
                        let_go(device, ctl, active);
                        return End::Failed(e);
                    }
                }
                // Nothing reaches a device while the PC goes to sleep, and what is read
                // or kept on it isn't touched while it is paused.
                Command::Resize { reply, .. }
                | Command::SetOption { reply, .. }
                | Command::SetSetup { reply, .. }
                | Command::Refresh { reply }
                    if ctl.frozen =>
                {
                    let _ = reply.send(Err(ASLEEP.to_string()));
                }
                Command::Refresh { reply } if ctl.paused => {
                    let _ = reply.send(Err(PAUSED.to_string()));
                }
                Command::SetOption { key, reply, .. }
                    if ctl.paused && device.options().iter().any(|o| o.key == key && o.on_device) =>
                {
                    let _ = reply.send(Err(PAUSED.to_string()));
                }
                Command::Resize { zone, leds, reply } => {
                    let r = device
                        .set_zone_size(zone, leds)
                        .map(|()| ctl.read_back(device, status, &mut rate))
                        .map_err(|e| e.to_string());
                    let _ = reply.send(r);
                    (last_frame, last_play) = Default::default();
                }
                Command::SetOption { key, value, reply } => {
                    // (What the device keeps itself may be saved with all it has now.)
                    let keeps = device.options().iter().any(|o| o.key == key && o.on_device);
                    let set = if keeps { w.for_now.change(device, &key, &value) } else { device.set_option(&key, &value) };
                    let r = set
                        .map(|()| ctl.read_back(device, status, &mut rate))
                        .map_err(|e| e.to_string());
                    let _ = reply.send(r);
                    (last_frame, last_play) = Default::default();
                }
                Command::Refresh { reply } => {
                    let r = device
                        .refresh()
                        .map(|()| ctl.read_back(device, status, &mut rate))
                        .map_err(|e| e.to_string());
                    let _ = reply.send(r);
                }
                Command::Detect { reply } if ctl.frozen => {
                    let _ = reply.send(Err(ASLEEP.to_string()));
                }
                Command::Detect { reply } => match device.detect_attached() {
                    Err(DeviceError::NotAnswering(note)) => {
                        // Closed by its driver: nothing more reaches it (said once, by `run`).
                        let _ = reply.send(Err(note.clone()));
                        let_go(device, ctl, active);
                        return End::Failed(DeviceError::NotAnswering(note));
                    }
                    r => {
                        let _ = reply.send(r.map_err(|e| e.to_string()));
                    }
                },
                Command::Page { reply, .. } if ctl.frozen || ctl.paused => {
                    let why = if ctl.frozen { ASLEEP } else { PAUSED };
                    let _ = reply.send(Err(why.to_string()));
                }
                Command::Page { ask, reply } => {
                    let done = match ask {
                        PageAsk::Draw(area) => device.draw(&area).map(PageDone::Drawn),
                        PageAsk::Press(button) => {
                            device.press(&button).map(|()| PageDone::Shape(Box::new(ctl.read_back(device, status, &mut rate))))
                        }
                        PageAsk::Touch(touch) => {
                            device.touch(&touch).map(|()| PageDone::Shape(Box::new(ctl.read_back(device, status, &mut rate))))
                        }
                    };
                    let _ = reply.send(done.map_err(|e| e.to_string()));
                }
                Command::Keys { reply, .. } if ctl.frozen || ctl.paused => {
                    let why = if ctl.frozen { ASLEEP } else { PAUSED };
                    let _ = reply.send(Err(why.to_string()));
                }
                Command::Keys { job, reply } => {
                    let done = device
                        .keeps_keys()
                        .ok_or_else(|| "the device doesn't let Candela change its keys now".to_string())
                        .and_then(|mut kb| match kb.held_off() {
                            // Another program talks to the keyboard: nothing is asked of it.
                            Some(why) => Err(why),
                            None => job.run(&mut *kb).map_err(|e| e.to_string()),
                        });
                    let _ = reply.send(done);
                }
                Command::SetSetup { value, reply } => {
                    let r = device
                        .set_setup(&value)
                        .map(|()| ctl.read_back(device, status, &mut rate))
                        .map_err(|e| e.to_string());
                    let _ = reply.send(r);
                    (last_frame, last_play) = Default::default();
                }
                Command::Pause => {
                    ctl.paused = true;
                    let mut not_back = None;
                    if active {
                        // No I/O while paused, fans included: leave them at their exit
                        // settings first.
                        let _ = ctl.leave_fans(device, w);
                        w.for_now.let_go(device);
                        match ctl.stop(device, w) {
                            // (Said and tried again: see `Ctl::stop_failed`.)
                            Err(e) if ctl.taken => not_back = Some(e),
                            Err(e) => tracing::warn!("{name}: release failed: {e}"),
                            Ok(()) => {}
                        }
                        active = false;
                        w.mailbox.set_shown(None);
                    }
                    set_state(status, WorkerState::Paused, None);
                    if let Some(e) = not_back {
                        ctl.stop_failed(device, w, &e);
                    }
                }
                Command::Resume => {
                    ctl.paused = false;
                    if !active && !ctl.frozen {
                        if let Err(e) = ctl.start(device, w) {
                            undo_start(device, ctl, w);
                            let msg = format!("start failed: {e}");
                            lock_status(status).error = Some(msg);
                            return End::Failed(e);
                        }
                        active = true;
                        ctl.look(device, status, &mut rate);
                        ctl.hold.started(Instant::now());
                        ctl.for_now.tell(Instant::now());
                        errors = 0;
                        (last_frame, last_play) = Default::default();
                        last_write = Instant::now();
                        started(w, &name);
                    }
                }
                Command::Suspend { reply } => {
                    // The system is about to sleep: fans to their exit settings (the
                    // PC may not come back to Candela), the lighting left as it is.
                    hand_back(device, ctl, active);
                    ctl.frozen = true;
                    let _ = reply.send(());
                }
                Command::ForNow => ctl.for_now.tell(Instant::now()),
                Command::Wake => {
                    ctl.look_kept = false;
                    ctl.for_now.tell(Instant::now());
                    if std::mem::take(&mut ctl.frozen) && active {
                        // It may have lost power and its state: take it afresh. (Not
                        // `Ctl::stop`: what it holds of the fans stays, for the start
                        // that follows at once; nor a give-back of what it showed
                        // before Candela, which that start takes again.)
                        w.mailbox.set_shown(None);
                        let _ = device.stop_keeping();
                        if let Err(e) = ctl.start(device, w) {
                            undo_start(device, ctl, w);
                            lock_status(status).error = Some(format!("start failed: {e}"));
                            return End::Failed(e);
                        }
                        ctl.look(device, status, &mut rate);
                        ctl.hold.started(Instant::now());
                        errors = 0;
                        (last_frame, last_play) = Default::default();
                        last_write = Instant::now();
                        // Started afresh, it needs its loop again.
                        let mut s = lock_status(status);
                        s.starts += 1;
                        s.playing = None;
                        drop(s);
                        w.wake.wake();
                    } else if !active && !ctl.paused {
                        // Asleep since before it ever started.
                        if let Err(e) = ctl.start(device, w) {
                            undo_start(device, ctl, w);
                            lock_status(status).error = Some(format!("start failed: {e}"));
                            return End::Failed(e);
                        }
                        active = true;
                        ctl.look(device, status, &mut rate);
                        ctl.hold.started(Instant::now());
                        (last_frame, last_play) = Default::default();
                        started(w, &name);
                    }
                }
                Command::HandBackFans { reply } => {
                    hand_back(device, ctl, active);
                    ctl.fans_done = true;
                    let _ = reply.send(());
                    if active && !ctl.frozen {
                        w.for_now.let_go(device);
                    }
                }
                Command::Sleep { look, frame_dim, by, reply } => {
                    // After `Suspend` or `HandBackFans`: the look, unless the PC
                    // can't wait for it any more; then nothing until it wakes.
                    if let Some(show) = look.show(&last_frame, frame_dim).filter(|_| active && Instant::now() < by) {
                        let shown = match (show, &last_play) {
                            // Its own effect goes on, darker.
                            (SleepShow::Dim { level, .. }, Some(play)) => {
                                device.play_own(&OwnPlay { brightness: play.brightness * level, ..play.clone() })
                            }
                            _ => device.show_sleep(&show),
                        };
                        match shown {
                            Ok(()) => ctl.look_kept = true,
                            Err(e) => tracing::warn!("{name}: its look for the sleep: {e}"),
                        }
                    }
                    ctl.frozen = true;
                    let _ = reply.send(());
                }
                Command::StoreSleepEffect { effect, reply } => {
                    let r = if active && !ctl.frozen {
                        device.store_sleep_effect(&effect).map_err(|e| e.to_string())
                    } else {
                        Err("the device isn't running (paused, or the PC is going to sleep)".to_string())
                    };
                    let _ = reply.send(r);
                }
                Command::Temperatures { cpu, gpu } => device.tell_temperatures(cpu, gpu),
                Command::FullSpeed => {
                    if active
                        && !ctl.frozen
                        && !ctl.fans_done
                        && !ctl.hold.exit.is_empty()
                        && !ctl.hold.full
                    {
                        tracing::warn!(
                            "{name}: fan control isn't working; its managed fans and pumps run at full speed"
                        );
                        ctl.hold.full = true;
                        ctl.hold.full_sent = None;
                    }
                }
            }
        }
        if counting.is_some_and(|until| Instant::now() >= until) {
            tracing::info!("{name}: counting a port's LEDs ended by itself");
            counting = None;
            end_counting(device, w, &last_frame);
            mixed = true;
        }
        if !active || ctl.frozen {
            continue; // Paused or asleep: drop frames, no keepalive, no I/O.
        }
        if !ctl.fans_done {
            ctl.hold.check(device, Instant::now(), &w.timing);
            ctl.for_now.round(&w.for_now, device, Instant::now());
        }
        // A device that plays loops: the lighting's cycle, or why there is none.
        if let Some(cycle) = cycle {
            if let Err(e) = device.offer_cycle(cycle) {
                tracing::debug!("{name}: the lighting's cycle: {e}");
            }
            let playback = device.playback();
            lock_status(status).set_playback(playback);
        }

        // Too soon after the last one: it comes again (see `render::StillFrames`).
        let frame = frame.filter(|taken| {
            rate.still.is_none_or(|gap| {
                (taken.frame.colors == last_frame && !mixed) || ctl.still_allows(w, &*device, gap)
            })
        });
        let play = mail.play.filter(|play| {
            let new = last_play.as_ref() != Some(play) || mixed;
            new && rate.still.is_some_and(|gap| ctl.still_allows(w, &*device, gap))
        });

        // The frame to write: a new one, or a slow device's newest in full.
        let mut slow = false;
        let next = if let Some(taken) = frame {
            sampler.count(&taken);
            slow = sampler.slow() && !as_they_come && rate.still.is_none();
            let mut f = Vec::new();
            if slow {
                sampler.push(taken);
            } else {
                f = taken.frame.colors;
            }
            if let Some(wait) = pace(last_start, next_frame, Instant::now(), rate.gap) {
                std::thread::sleep(wait);
                if let Some(newer) = w.mailbox.take_frame() {
                    sampler.count(&newer);
                    sampler.replaced();
                    if slow {
                        sampler.push(newer);
                    } else {
                        f = newer.frame.colors;
                    }
                }
            }
            if slow {
                // The lighting for the moment this write starts.
                f = sampler.sample(Instant::now()).unwrap_or_default();
            }
            Some(f)
        } else if finish {
            slow = true;
            sampler.finish()
        } else {
            None
        };

        let result = if let Some(play) = play {
            let started = Instant::now();
            ctl.wrote_still(w, device, started);
            let r = device.play_own(&play);
            mixed = r.is_err();
            if r.is_ok() {
                w.mailbox.set_shown(Some(started));
                window_frames += 1;
                meter.wrote(started.elapsed());
                last_frame.clear();
                lock_status(status).playing = Some(play.id.clone());
                last_play = Some(play);
            }
            Some(r)
        } else if let Some(f) = next {
            if f.len() != device.total_leds() {
                continue; // Stale frame from before a resize.
            }
            meter.offered += 1;
            // (A device that only takes still lighting isn't written again for it: the next
            // round without a frame sends the keepalive itself.)
            let keepalive_due = rate.still.is_none() && rate.keepalive.is_some_and(|k| last_write.elapsed() >= k);
            // Unchanged, but due to go out again in case the device missed it.
            let same = f == last_frame && !mixed;
            let rule = if rate.still.is_some() { Resend::NEVER } else { device.resend() };
            let resend = same && resends.due(rule, Instant::now());
            if same && !keepalive_due && !resend {
                if slow {
                    sampler.shown(&f, false);
                }
                meter.unchanged += 1;
                continue; // Nothing changed: save the bus bandwidth.
            }
            if resend {
                device.forget_shown();
            }
            let started = Instant::now();
            if rate.still.is_some() {
                ctl.wrote_still(w, device, started);
            }
            // The newest frame a driver that sends in parts took during the write.
            let mut handed: Option<Vec<Rgb>> = None;
            let r = if slow {
                let total = f.len();
                let first = &f;
                // Between its parts, the lighting for the moment each goes out.
                let mut fresher = || {
                    if let Some(newer) = w.mailbox.take_frame() {
                        sampler.count(&newer);
                        sampler.push(newer);
                    }
                    let next = sampler.sample(Instant::now()).filter(|n| n.len() == total)?;
                    if next == *handed.as_ref().unwrap_or(first) {
                        return None;
                    }
                    handed = Some(next.clone());
                    Some(next)
                };
                device.write_frame_fresh(first, &mut fresher)
            } else {
                device.write_frame(&f)
            };
            next_frame = Some(next_due(next_frame, started, rate.gap));
            last_start = Some(started);
            if r.is_ok() {
                w.mailbox.set_shown(Some(started));
                if resend {
                    // Not a new frame: counted apart (`WorkerStatus::resends`).
                    resends.sent(started);
                    meter.unchanged += 1;
                    lock_status(status).resends += 1;
                } else {
                    if !same {
                        resends.changed(started);
                    }
                    window_frames += 1;
                    meter.wrote(started.elapsed());
                }
                mixed = handed.is_some();
                last_frame = handed.unwrap_or(f);
                if last_play.take().is_some() {
                    lock_status(status).playing = None;
                }
                if slow {
                    sampler.shown(&last_frame, mixed);
                }
            } else {
                // The device may show part of it: the next frame goes out even if it
                // repeats the last good one.
                mixed = true;
                if slow {
                    sampler.failed();
                }
            }
            Some(r)
        } else if rate.keepalive.is_some_and(|k| last_write.elapsed() >= k) {
            Some(device.keepalive())
        } else {
            None
        };

        if let Some(r) = &result {
            ctl.note(r.as_ref().err());
        }
        match result {
            Some(Ok(())) => {
                last_write = Instant::now();
                if errors > 0 {
                    if errors > 1 {
                        tracing::info!("{name}: working again after {errors} errors in a row");
                    }
                    errors = 0;
                    lock_status(status).error = None;
                }
            }
            Some(Err(e)) if matches!(e, DeviceError::NotAnswering(_)) => {
                // Closed by its driver: no errors in a row, no more writes (said once,
                // by `run`). Its fans get their exit settings if anything still
                // reaches them; its lighting falls back by itself.
                let_go(device, ctl, active);
                return End::Failed(e);
            }
            Some(Err(e)) => {
                errors += 1;
                ctl.log.error(&name, &e);
                {
                    let mut s = lock_status(status);
                    s.error = Some(e.to_string());
                    s.last_error = Some(e.to_string());
                }
                if matches!(e, DeviceError::Disconnected) || errors >= MAX_ERRORS {
                    if errors >= MAX_ERRORS {
                        tracing::warn!("{name}: {errors} errors in a row");
                    }
                    // A disconnected device takes nothing any more; the attempt is quick.
                    let_go(device, ctl, active);
                    return End::Failed(e);
                }
                std::thread::sleep(w.timing.error_pause);
            }
            None => {}
        }

        let elapsed = window_start.elapsed();
        if elapsed >= Duration::from_secs(1) {
            // Read without the status locked: the driver may wait for its radio.
            let playback = device.playback();
            let mut warning = device.warning();
            let weight = warning.as_ref().map_or_else(Default::default, |_| device.warning_weight());
            let fans_left_to = device.fans_left_to();
            // The allowance of stored writes is used up for now.
            if rate.still.is_some() {
                let wear = device.still_wear();
                if let Some(next) = w.still.free_at(&device.info().id, wear, SystemTime::now()) {
                    let note = still_note(wear, next);
                    warning = Some(warning.map_or_else(|| note.clone(), |w| format!("{w} {note}")));
                }
            }
            let mut s = lock_status(status);
            if s.warning != warning {
                if let Some(w) = &warning {
                    tracing::info!("{name}: {w}");
                }
                s.warning = warning;
            }
            s.warning_weight = weight;
            s.fans_left_to = fans_left_to;
            s.frames += window_frames as u64;
            s.fps = window_frames as f32 / elapsed.as_secs_f32();
            meter.close_window(&mut s, window_frames, elapsed);
            if playback.is_some() {
                s.fed_fps = Some(s.fps);
            }
            s.set_playback(playback);
            drop(s);
            // The battery came in, or the driver read a setting back.
            // (Not while a port has another LED count for the counting.)
            if counting.is_none() {
                ctl.look(device, status, &mut rate);
            }
            sampler.judge();
            window_frames = 0;
            window_start = Instant::now();
        }
    }
}

/// Ends the counting of a port's LEDs and shows the lighting again: the last frame at
/// once, and the render loop is woken for a new one.
fn end_counting(device: &mut dyn Device, w: &Shared, last_frame: &[Rgb]) {
    let mut r = device.count_leds(None);
    if r.is_ok() && !last_frame.is_empty() && last_frame.len() == device.total_leds() {
        r = device.write_frame(last_frame);
    }
    if let Err(e) = r {
        tracing::warn!("{}: ending the count of a port's LEDs: {e}", device.info().said());
    }
    lock_status(&w.status).counting = None;
    w.wake.wake();
}

/// Undoes what a `start` that failed may have done already (OpenRGB: switched the
/// controller to its Direct mode), so the device isn't left half taken over.
fn undo_start(device: &mut dyn Device, ctl: &mut Ctl, w: &Shared) {
    if let Err(e) = ctl.stop(device, w) {
        tracing::debug!("{}: stop after a failed start: {e}", device.info().said());
    }
}

/// The device runs (again): it wants a frame now (and its loop, if it plays
/// one), so the render loop is woken.
fn started(w: &Shared, name: &str) {
    let mut s = lock_status(&w.status);
    if s.health == Health::NotAnswering || s.stuck > 0 {
        tracing::info!("{name}: answering again");
    } else if s.health == Health::Reconnecting {
        tracing::info!("{name}: running again");
    }
    s.stuck = 0;
    s.woke_try = false;
    s.state = WorkerState::Running;
    s.error = None;
    s.health = Health::Connected;
    s.retry_at = None;
    s.starts += 1;
    s.playing = None;
    drop(s);
    w.wake.wake();
}
