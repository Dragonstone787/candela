//! The PC's session and power events, and what Candela does about them:
//!
//! - **The session ends** (sign out, restart, shut down): everything is handed back
//!   at once, fans first, before Windows may end the process ([`session_ending`]).
//!   Devices given a look for the time the PC is off show it after the fans and
//!   keep it (`sleep_lighting.rs`). What the managed fans get depends on how it
//!   ends ([`End`]): when the PC **shuts down or restarts**, a channel whose exit
//!   setting is a speed stays at the speed it runs at (never below its floor; on
//!   an alarm the higher of the two), and one that is handed back is handed back
//!   (`fans::control::power_off_exit`): no jump to 100 % while Windows closes the
//!   other programs. **Signing out** (and the Restart Manager closing Candela)
//!   leaves them at their exit settings, as any other stop does, because the PC
//!   runs on without Candela.
//! - **Asked last**: Candela asks Windows to close it after ordinary programs
//!   ([`shut_down_last`]), so fan control, alerts and the temperature-based
//!   shutdown run until its own turn, and a program that blocks the shutdown
//!   (cancelled by the user) does so before Candela was asked at all.
//! - **A panel's memory is being written**: cutting that off can leave a screen
//!   without firmware, so the query is answered with "no" while it runs, with the
//!   reason Windows shows the user ([`refuses_end`]); it goes when the write is
//!   done. "Shut down anyway" still works: the hand-back then waits for the write as
//!   before, for as long as Windows lets it. An end Windows calls critical isn't
//!   refused.
//! - **A shutdown cancelled after Candela's turn**: the query alone changes nothing
//!   (only a block reason, removed with the answer). After `WM_ENDSESSION` with
//!   TRUE the service hands back and stops as before, but the process doesn't end by
//!   itself: it waits for Windows to end it ([`EndWatch`]). Still alive while
//!   Windows no longer says the session is ending (`SM_SHUTTINGDOWN`), or a
//!   `WM_ENDSESSION` with FALSE comes after all, the end was cancelled: the service
//!   starts again through `candelaw` ([`after_stop`]), takes its devices back, and
//!   the history gets an event.
//! - **Sleep** (and hibernation): the managed fans get their exit settings (the PC
//!   may not come back to Candela), then the devices given a look for the sleep show
//!   it, and the devices are left alone ([`suspending`]); after waking, every device
//!   is started afresh, as it may have lost power ([`resumed`]); after a wake by
//!   Windows alone, the devices that only light keep their look for the sleep
//!   until somebody is there ([`LightsAfterWake`]). Work that must
//!   not be cut short holds the PC awake while it runs ([`StayAwake`]: a screen's
//!   firmware update, a stability test or search on the graphics card), and the
//!   sleeps are counted ([`sleeps`]), so such work can tell that one came.
//! - **The screen turns off, the PC is locked**: the lighting is dimmed or turned
//!   off for a while if the user chose so (the `idle` settings), without touching
//!   the brightness setting, and comes back when the screen turns on or the PC is
//!   unlocked ([`apply_dim`]).
//! - **Waking, and signing in again** (unlocking the session): Elgato Wave Link's
//!   client, while its module is installed, gets a short window to re-arm the
//!   effects Wave Link sometimes leaves dead then (`wavelink.rs`).
//!
//! On Windows the events come to a hidden window on a thread of its own. It is a
//! top-level window that is never shown, not a message-only one: those get none of
//! the broadcasts the session's end and sleep arrive as. Console processes don't
//! get logoff and shutdown events either once they have loaded the window library,
//! and `candelaw.exe` starts the service without a console, so this window is how
//! the service learns of the session's end in every case. Elsewhere nothing reports
//! these events without a helper process; waking from sleep is noticed by the clock
//! (see `hotplug.rs`), and the dimming settings do nothing.
//!
//! What Windows documents (learn.microsoft.com: `WM_QUERYENDSESSION`,
//! `WM_ENDSESSION`, `SetProcessShutdownParameters`, `GetSystemMetrics`, "Application
//! Shutdown Changes in Windows Vista"): the messages go to the programs in turn,
//! from the highest shutdown level to the lowest; a program that answered the query
//! with TRUE gets `WM_ENDSESSION`, with FALSE when the end was cancelled; with TRUE
//! "the session can end any time after all applications have returned" from it, and
//! the user can still cancel while a later program blocks. Nothing tells a program
//! that already got TRUE that the end was cancelled after all; `lParam` says sign
//! out (`ENDSESSION_LOGOFF`) or Restart Manager (`ENDSESSION_CLOSEAPP`), and 0 is a
//! shutdown or a restart, which Windows doesn't tell apart.

use crate::state::{AppState, lock};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// What happens to the lighting while the screen is off or the PC is locked.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IdleAction {
    /// Nothing: the lighting stays as it is.
    #[default]
    Keep,
    /// Dimmed to `level` percent of its brightness.
    Dim,
    /// Dark.
    Off,
}

/// One of the idle settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct IdleRule {
    pub action: IdleAction,
    /// With `dim`: the brightness kept, in percent.
    pub level: u8,
}

impl Default for IdleRule {
    fn default() -> Self {
        Self {
            action: IdleAction::Keep,
            level: 30,
        }
    }
}

impl IdleRule {
    /// The brightness factor while it applies.
    pub fn factor(&self) -> f32 {
        match self.action {
            IdleAction::Keep => 1.0,
            IdleAction::Dim => f32::from(self.level.min(100)) / 100.0,
            IdleAction::Off => 0.0,
        }
    }
}

/// The lighting while the screen is off or the PC is locked (`idle` in the
/// configuration). Off by default: both keep the lighting as it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct IdleLighting {
    /// "When the screen turns off".
    pub screen_off: IdleRule,
    /// "When the PC is locked".
    pub locked: IdleRule,
    /// "LCD screens too": the LCD screens follow the same rules (`LcdManager::set_away`).
    /// On by default: the rules start at keep.
    pub screens: bool,
}

impl Default for IdleLighting {
    fn default() -> Self {
        Self {
            screen_off: IdleRule::default(),
            locked: IdleRule::default(),
            screens: true,
        }
    }
}

impl IdleLighting {
    /// The brightness factor now: the darker of the rules that apply.
    pub fn factor(&self, screen_off: bool, locked: bool) -> f32 {
        let mut f: f32 = 1.0;
        if screen_off {
            f = f.min(self.screen_off.factor());
        }
        if locked {
            f = f.min(self.locked.factor());
        }
        f
    }

    /// How bright the LCD screens are now, in percent of what they show: `None` as
    /// usual, 0 off. The lights' factor, while `screens` is on.
    pub fn screens_level(&self, screen_off: bool, locked: bool) -> Option<u8> {
        let f = self.factor(screen_off, locked);
        (self.screens && f < 1.0).then(|| (f * 100.0).round() as u8)
    }

    /// These settings with `patch` merged in: `screen_off` and `locked` objects,
    /// merged field by field, and `screens` (`null` restores a default).
    pub fn patched(&self, patch: &Map<String, Value>) -> Result<Self, String> {
        let mut value = serde_json::to_value(self).map_err(|e| e.to_string())?;
        for (key, v) in patch {
            if key == "screens" {
                value[key] = match v {
                    Value::Bool(_) => v.clone(),
                    Value::Null => json!(Self::default().screens),
                    _ => return Err("screens must be true or false".into()),
                };
                continue;
            }
            if key != "screen_off" && key != "locked" {
                return Err(format!("unknown field {key:?}"));
            }
            match v {
                Value::Null => {
                    value[key] =
                        serde_json::to_value(IdleRule::default()).map_err(|e| e.to_string())?
                }
                Value::Object(fields) => {
                    for (k, x) in fields {
                        if k != "action" && k != "level" {
                            return Err(format!("unknown field {key}.{k}"));
                        }
                        if x.is_null() {
                            value[key][k] = serde_json::to_value(IdleRule::default())
                                .map_err(|e| e.to_string())?[k]
                                .clone();
                        } else {
                            value[key][k] = x.clone();
                        }
                    }
                }
                _ => return Err(format!("{key} must be an object with action and level")),
            }
        }
        let next: Self = serde_json::from_value(value).map_err(|e| e.to_string())?;
        for (name, rule) in [("screen_off", next.screen_off), ("locked", next.locked)] {
            if rule.level > 100 {
                return Err(format!("{name}.level must be 0 to 100 (percent)"));
            }
        }
        Ok(next)
    }
}

/// The session as the events last reported it.
#[derive(Default)]
pub struct Session {
    screen_off: AtomicBool,
    locked: AtomicBool,
    /// Told the system is going to sleep, and not woken since.
    asleep: AtomicBool,
    /// Sleeps since the start: each announced, or noticed at the wake.
    sleeps: AtomicU64,
    /// Told the session ends: the hand-back shows the devices' looks for the time
    /// the PC is off, whoever runs it.
    ending: AtomicBool,
    /// Told the PC shuts down or restarts: the managed fans stay at their speeds
    /// ([`End::PowerOff`]).
    power_off: AtomicBool,
    /// Whether the end that was announced really comes.
    watch: Mutex<EndWatch>,
    /// The power notices heard, so each sleep and wake is taken once.
    #[cfg_attr(not(windows), allow(dead_code))]
    notices: Mutex<PowerNotices>,
    /// Windows has told the display's state (it does at the start, and at each change).
    display_known: AtomicBool,
    /// The devices that kept their look for the sleep after the PC woke by itself,
    /// until somebody is there ([`person_here`]).
    held: Mutex<Vec<String>>,
}

/// Who woke the PC, as far as Windows tells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Woke {
    /// A person, or nobody can tell: everything wakes, as always.
    Person,
    /// Windows by itself (`PBT_APMRESUMEAUTOMATIC` alone): a timer, an update.
    ByItself,
}

/// What the lights do after a wake: whether the devices that show a look for the
/// sleep keep it, and for how long.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LightsAfterWake {
    /// They wake with the rest.
    Wake,
    /// Until the display turns on, the PC is unlocked or Windows says a person woke it.
    UntilSomebody,
    /// The display's state isn't known: for [`HOLD_WITHOUT_DISPLAY`] at most.
    AWhile,
}

impl LightsAfterWake {
    /// After a wake by `woke`, with the display off (`screen_off`) as far as it is
    /// `display_known`.
    pub fn of(woke: Woke, screen_off: bool, display_known: bool) -> Self {
        match woke {
            Woke::Person => Self::Wake,
            Woke::ByItself if !display_known => Self::AWhile,
            // The display is on: somebody is there.
            Woke::ByItself if !screen_off => Self::Wake,
            Woke::ByItself => Self::UntilSomebody,
        }
    }
}

/// How long the lights keep the look for the sleep after the PC woke by itself
/// when the display's state isn't known.
pub const HOLD_WITHOUT_DISPLAY: Duration = Duration::from_secs(60);

/// A power notice of Windows' (`WM_POWERBROADCAST`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
pub enum Notice {
    /// `PBT_APMSUSPEND`: the PC goes to sleep.
    Suspend,
    /// `PBT_APMRESUMEAUTOMATIC`: it woke, by itself or for a person.
    ResumeAutomatic,
    /// `PBT_APMRESUMESUSPEND`: a person woke it (after the automatic one).
    ResumeByUser,
}

/// What a notice means, once the doubles are taken out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Heard {
    /// The PC goes to sleep: [`suspending`].
    pub sleep: bool,
    /// It woke: [`resumed`].
    pub wake: bool,
    /// A person woke it.
    pub person: bool,
}

/// A second wake this soon after the first, without a sleep between them, is the
/// same one told again.
const SAME_WAKE: Duration = Duration::from_secs(30);

/// The power notices as the hidden window hears them. It asks for them twice: for
/// the windows of the session (ordinary sleep) and with
/// `RegisterSuspendResumeNotification`, without which a PC with Modern Standby tells
/// a desktop program nothing. An ordinary PC then sends each notice twice: each
/// sleep and each wake is taken once.
#[derive(Debug, Default)]
pub struct PowerNotices {
    asleep: bool,
    woke: Option<Instant>,
}

impl PowerNotices {
    #[cfg_attr(not(any(windows, test)), allow(dead_code))]
    pub fn hear(&mut self, notice: Notice, now: Instant) -> Heard {
        match notice {
            Notice::Suspend => {
                let sleep = !self.asleep;
                self.asleep = true;
                Heard { sleep, ..Heard::default() }
            }
            Notice::ResumeAutomatic | Notice::ResumeByUser => {
                // A person's comes after the automatic one; alone (that one was
                // missed) it is the wake. An automatic one without a sleep notice
                // before it is a wake too, unless it repeats the last.
                let wake = self.asleep
                    || (notice == Notice::ResumeAutomatic
                        && self.woke.is_none_or(|t| now.saturating_duration_since(t) >= SAME_WAKE));
                if wake {
                    self.asleep = false;
                    self.woke = Some(now);
                }
                Heard { wake, person: notice == Notice::ResumeByUser, ..Heard::default() }
            }
        }
    }
}

/// A power notice from Windows: the sleep, the wake (each once, see [`PowerNotices`]).
#[cfg_attr(not(windows), allow(dead_code))]
pub fn power_notice(state: &Arc<AppState>, notice: Notice) {
    let heard = lock(&state.session.notices).hear(notice, Instant::now());
    if heard.sleep {
        suspending(state);
    }
    if heard.wake {
        resumed_by(state, if heard.person { Woke::Person } else { Woke::ByItself });
    } else if heard.person {
        // A person's after the automatic wake.
        person_here(state);
    }
}

/// How the session ends, from `WM_ENDSESSION`'s `lParam` (a bit mask).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// The PC shuts down or restarts (`lParam` 0 apart from `ENDSESSION_CRITICAL`;
    /// Windows doesn't say which of the two).
    PowerOff,
    /// The user signs out (`ENDSESSION_LOGOFF`), or the Restart Manager closes
    /// Candela (`ENDSESSION_CLOSEAPP`): the PC runs on without Candela.
    SignOut,
}

/// `WM_ENDSESSION`'s and `WM_QUERYENDSESSION`'s `lParam` bits (WinUser.h).
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
const ENDSESSION_CLOSEAPP: u32 = 0x0000_0001;
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
const ENDSESSION_LOGOFF: u32 = 0x8000_0000;
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
const ENDSESSION_CRITICAL: u32 = 0x4000_0000;

/// Whether `WM_QUERYENDSESSION` (its `lParam`) is answered with "no": a screen's
/// firmware or flash is being written (`flash_busy`), and the end isn't forced.
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn refuses_end(lparam: u32, flash_busy: bool) -> bool {
    flash_busy && lparam & ENDSESSION_CRITICAL == 0
}

impl End {
    #[cfg_attr(not(any(windows, test)), allow(dead_code))]
    pub fn from_lparam(lparam: u32) -> Self {
        if lparam & (ENDSESSION_LOGOFF | ENDSESSION_CLOSEAPP) != 0 {
            End::SignOut
        } else {
            End::PowerOff
        }
    }
}

/// Whether the process still alive after the session's end was announced
/// (`WM_ENDSESSION` with TRUE) should wait on or start the service again. Windows
/// ends the process when the end is real; it says nothing to it when the end is
/// cancelled after its turn, so the process looks: from [`FIRST_LOOK`] on, once a
/// second, whether Windows still says the session is shutting down
/// (`GetSystemMetrics(SM_SHUTTINGDOWN)`). [`CLEAR_LOOKS`] "no" in a row, or
/// [`GIVE_UP`] alive in all, or a `WM_ENDSESSION` with FALSE after all, and the end
/// was cancelled. A second announcement starts the wait afresh.
#[derive(Debug, Default)]
pub struct EndWatch {
    /// When the latest `WM_ENDSESSION` with TRUE came.
    ended_at: Option<Instant>,
    /// Looks in a row that found the session not shutting down.
    clear: u32,
    /// A `WM_ENDSESSION` with FALSE came after one with TRUE.
    called_off: bool,
}

/// What [`EndWatch::look`] concludes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// No end was announced.
    Running,
    /// Wait on: Windows ends the process if the end is real.
    Waiting,
    /// The end was cancelled: start the service again.
    Cancelled(Why),
}

/// Why the end counts as cancelled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// Windows sent `WM_ENDSESSION` with FALSE after the one with TRUE.
    Told,
    /// Windows no longer says the session is shutting down.
    NotShuttingDown,
    /// Still alive after [`GIVE_UP`], whatever Windows says.
    StillAlive,
}

/// The first look after `WM_ENDSESSION` with TRUE: longer than the 5 seconds
/// Windows gives each program that is asked after Candela, so the end of a real
/// shutdown or sign-out has time to end this process first.
pub const FIRST_LOOK: Duration = Duration::from_secs(10);
/// Looks in a row that must find the session not shutting down (one a second).
pub const CLEAR_LOOKS: u32 = 5;
/// Alive this long after the announcement: the end didn't come (the user may sit
/// on Windows' screen of programs blocking it); fans and alerts can't wait longer.
pub const GIVE_UP: Duration = Duration::from_secs(5 * 60);
/// The pause between looks.
pub const LOOK_EVERY: Duration = Duration::from_secs(1);

impl EndWatch {
    /// `WM_ENDSESSION` with TRUE came (again).
    pub fn ended(&mut self, now: Instant) {
        *self = Self {
            ended_at: Some(now),
            ..Self::default()
        };
    }

    /// `WM_ENDSESSION` with FALSE came: after one with TRUE, the end was cancelled.
    pub fn not_ending(&mut self) {
        if self.ended_at.is_some() {
            self.called_off = true;
        }
    }

    /// One look at `now`; `shutting_down`: what Windows says now.
    pub fn look(&mut self, now: Instant, shutting_down: bool) -> Verdict {
        let Some(at) = self.ended_at else {
            return Verdict::Running;
        };
        if self.called_off {
            return Verdict::Cancelled(Why::Told);
        }
        let alive = now.saturating_duration_since(at);
        if alive < FIRST_LOOK {
            return Verdict::Waiting;
        }
        if shutting_down {
            self.clear = 0;
        } else {
            self.clear += 1;
        }
        if self.clear >= CLEAR_LOOKS {
            Verdict::Cancelled(Why::NotShuttingDown)
        } else if alive >= GIVE_UP {
            Verdict::Cancelled(Why::StillAlive)
        } else {
            Verdict::Waiting
        }
    }
}

impl Session {
    /// Whether the user signs out or the PC shuts down.
    pub fn is_ending(&self) -> bool {
        self.ending.load(Ordering::SeqCst)
    }

    /// `{screen_off, locked}` as the events last reported them.
    pub fn view(&self) -> Value {
        json!({
            "screen_off": self.screen_off.load(Ordering::Relaxed),
            "locked": self.locked.load(Ordering::Relaxed),
        })
    }
}

/// How long the session's end waits for the fans to be handed back, then for the
/// screens: Windows ends the process a few seconds after it is told.
#[cfg_attr(not(windows), allow(dead_code))]
const END_FANS: Duration = Duration::from_millis(1500);
#[cfg_attr(not(windows), allow(dead_code))]
const END_SCREENS: Duration = Duration::from_secs(2);
/// How long going to sleep waits for the fans and then the devices' looks for the
/// sleep, together (Windows allows about two seconds).
#[cfg_attr(not(windows), allow(dead_code))]
const SLEEP_FANS: Duration = Duration::from_millis(1500);
/// How long the session's end waits for the devices' looks for the time the PC is
/// off, after the fans.
const END_LOOKS: Duration = Duration::from_secs(1);
/// How long the session's end waits for the microphones hold to talk muted to be on
/// again, before the rest (it takes a few milliseconds).
const END_MICROPHONE: Duration = Duration::from_millis(250);

/// Held while handing back, so a second caller waits for the first to finish (the
/// process may end as soon as one of them returns).
static HANDING_BACK: Mutex<()> = Mutex::new(());

/// Hands everything back, as the service does when it stops: the managed fans get
/// their exit settings first (nothing will update them any more), then, when the
/// session ends, the devices' looks for the time the PC is off, then the LCD
/// screens and the lighting are handed back, each waited for a bounded time. Sets
/// the shutdown flag first, so nothing takes a device again. A search for devices that is
/// under way hands back what it opens (`DeviceManager::stop_all`): its end is waited for
/// up to half of `screens`. Safe to call twice: the second call waits for the first, then
/// finds nothing left.
pub fn hand_back(state: &AppState, fans: Duration, screens: Duration) {
    let _one = lock(&HANDING_BACK);
    state.shutdown.store(true, Ordering::SeqCst);
    // A search of the automatic tuning stops and puts stock back; GPU changes
    // nobody kept are undone; then, a clean end: values on a card are no sign of a
    // crash at the next start.
    crate::gpu_tune::shutdown(state);
    crate::gpu::undo_trials(state);
    // Values profiles' presets set go too: the cards get back what they had before.
    crate::gpu::profile::end(state);
    crate::gpu::ended_cleanly(state);
    crate::fans::gpu::hand_back(state, "Candela stops", true);
    state.devices.hand_back_fans(fans);
    // While the devices are still listed: whose fans are handed back needs no rescue.
    state.fans.records_after_hand_back(&state.devices.fans_left());
    if state.session.ending.load(Ordering::SeqCst) {
        crate::sleep_lighting::session_end(state, END_LOOKS);
    }
    state.lcds.stop_all(screens);
    // (One that took longer may have done it meanwhile.)
    state.fans.records_after_hand_back(&state.devices.stop_all());
    if searched_within(state, screens / 2) {
        // (A screen it opened after the others were handed back.)
        state.lcds.stop_all(screens);
    } else {
        tracing::warn!("a search for devices is still under way; not waiting for it");
    }
    // Last, when nothing else waits for it: the process has to live until then.
    state.makers.wait_for_firmware();
}

/// Waits up to `wait` until no search for devices is under way. Whether it ended.
fn searched_within(state: &AppState, wait: Duration) -> bool {
    let until = Instant::now() + wait;
    loop {
        match state.rescan_lock.try_lock() {
            Err(std::sync::TryLockError::WouldBlock) if Instant::now() < until => std::thread::sleep(Duration::from_millis(10)),
            Err(std::sync::TryLockError::WouldBlock) => return false,
            _ => return true,
        }
    }
}

/// The session ends, without knowing how: as [`End::SignOut`] (the exit settings).
#[cfg_attr(not(test), allow(dead_code))]
pub fn session_ending(state: &AppState) {
    session_ending_as(state, End::SignOut);
}

/// The session ends (`WM_ENDSESSION` with TRUE): hands everything back now, the
/// microphones hold to talk muted first, before returning (the process may end any time
/// after), and has the rest of the service
/// stop; when the PC shuts down or restarts, the managed fans stay at their
/// speeds. The process then waits for Windows to end it ([`after_stop`]).
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
pub fn session_ending_as(state: &AppState, end: End) {
    match end {
        End::PowerOff => tracing::info!(
            "the PC shuts down or restarts: the managed fans stay at their speeds; handing the fans, screens and lighting back"
        ),
        End::SignOut => {
            tracing::info!("the session ends (signing out): handing the fans, screens and lighting back")
        }
    }
    lock(&state.session.watch).ended(Instant::now());
    state.session.ending.store(true, Ordering::SeqCst);
    if end == End::PowerOff {
        // Before anything is handed back: fan control's ticks from now on and the
        // workers' exit settings for the hand-back below.
        state.session.power_off.store(true, Ordering::SeqCst);
        crate::fans::hold_speeds_for_power_off(state);
    }
    state.shutdown.store(true, Ordering::SeqCst);
    state.shutdown_notify.notify_waiters();
    state.stop.notify_one();
    // Windows may end the process a few seconds from now: the memory sticks' time
    // to hand back counts from here, not from after the fans and the screens.
    candela_smbus::dram_lighting::service_stops();
    // Windows keeps a microphone's mute over a restart: the ones hold to talk muted are on
    // again before anything else can make Windows end the process.
    state.microphone.put_back_within(END_MICROPHONE);
    hand_back(state, END_FANS, END_SCREENS);
    // Before Windows may end the process: the emergency service ends too, rather
    // than rescuing (to full speed) while the PC shuts down.
    crate::guard::handed_back(state);
    tracing::info!("everything handed back");
}

/// `WM_ENDSESSION` with FALSE: the end Windows asked about doesn't come. After a
/// TRUE that already handed everything back, [`after_stop`] starts the service
/// again.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn session_goes_on(state: &AppState) {
    let mut watch = lock(&state.session.watch);
    if watch.ended_at.is_some() {
        tracing::info!("Windows says the session doesn't end after all");
    }
    watch.not_ending();
}

/// Whether the PC is shutting down or restarting, as Windows said: fan control
/// leaves the managed fans at their speeds then.
pub fn powering_off(state: &AppState) -> bool {
    state.session.power_off.load(Ordering::SeqCst)
}

/// After the service stopped: when that was for the session's end, waits for
/// Windows to end the process (it returns only if the end was cancelled), then
/// says so and returns true: the caller starts the service again
/// ([`start_again`]). False at once for every other stop.
pub fn after_stop(state: &AppState) -> bool {
    if !state.session.ending.load(Ordering::SeqCst) {
        return false;
    }
    tracing::info!("waiting for Windows to end the session");
    let why = wait_for_verdict(&state.session.watch, Instant::now, shutting_down, std::thread::sleep);
    let why = match why {
        Why::Told => "Windows said so",
        Why::NotShuttingDown => "Windows no longer says the session is ending",
        Why::StillAlive => "Candela is still running long after it was told",
    };
    tracing::warn!(
        "the shutdown or sign-out was cancelled after Candela had handed everything back ({why}): starting Candela again to take the fans, screens and lighting back"
    );
    true
}

/// Looks until [`EndWatch::look`] says the end was cancelled (the process ends
/// meanwhile if it wasn't). `now`, `shutting_down` and `sleep` are the clock,
/// Windows' answer and the pause, so tests run it on made-up ones.
fn wait_for_verdict(
    watch: &Mutex<EndWatch>,
    mut now: impl FnMut() -> Instant,
    mut shutting_down: impl FnMut() -> bool,
    mut sleep: impl FnMut(Duration),
) -> Why {
    loop {
        let verdict = lock(watch).look(now(), shutting_down());
        match verdict {
            Verdict::Cancelled(why) => return why,
            // Not announced (a caller's mistake): nothing to wait for.
            Verdict::Running => return Why::Told,
            Verdict::Waiting => sleep(LOOK_EVERY),
        }
    }
}

/// Whether Windows says this session is shutting down (`SM_SHUTTINGDOWN`).
#[cfg(windows)]
pub(crate) fn shutting_down() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_SHUTTINGDOWN};
    // SAFETY: a plain query without pointers.
    unsafe { GetSystemMetrics(SM_SHUTTINGDOWN) != 0 }
}

/// Elsewhere nothing announces the session's end (see the module's header).
#[cfg(not(windows))]
pub(crate) fn shutting_down() -> bool {
    false
}

/// Added when the service is started again after a cancelled end (not for people).
pub const AFTER_CANCELLED_END_ARG: &str = "--after-cancelled-end";

/// Starts the service again after a cancelled end: `candelaw` (which watches it
/// for crashes when started at sign-in) with this run's arguments, the new run
/// waiting for this process to end ([`crate::update::WAIT_PID_ARG`]) and noting
/// why it started ([`AFTER_CANCELLED_END_ARG`]); `candela` itself without
/// `candelaw` next to it. The caller then ends this process.
pub fn start_again() -> std::io::Result<()> {
    let exe = std::env::current_exe()?;
    let watcher = exe.with_file_name(if cfg!(windows) { "candelaw.exe" } else { "candelaw" });
    let program = if watcher.is_file() { watcher } else { exe };
    let args = crate::update::service_args();
    let mut cmd = std::process::Command::new(&program);
    cmd.args(&args)
        .arg(crate::update::WAIT_PID_ARG)
        .arg(std::process::id().to_string())
        .arg(AFTER_CANCELLED_END_ARG);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        if args.iter().any(|a| a == "--background") {
            // CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP, as candelaw starts it.
            cmd.creation_flags(0x0800_0000 | 0x0000_0200);
        }
    }
    cmd.spawn().map(drop)
}

/// Asks Windows to close this process after ordinary programs at a shutdown or a
/// sign-out (Windows; nothing elsewhere). See [`SHUTDOWN_LEVEL`].
pub fn shut_down_last() {
    #[cfg(windows)]
    {
        use windows::Win32::System::Threading::SetProcessShutdownParameters;
        // SAFETY: a plain call without pointers.
        match unsafe { SetProcessShutdownParameters(SHUTDOWN_LEVEL, 0) } {
            Ok(()) => tracing::debug!("closed after other programs at a shutdown (level {SHUTDOWN_LEVEL:#x})"),
            Err(e) => tracing::warn!("can't ask Windows to close Candela after other programs: {e}"),
        }
    }
}

/// Candela's shutdown level: Windows closes processes from the highest level to the
/// lowest; every process starts at 0x280 (the applications' "in between" range,
/// 0x200-0x2FF); 0x100-0x1FF is the applications' "last" range, below which
/// (0x000-0x0FF) only the system's own. 0x101 puts Candela after every ordinary
/// program; the lowest an application may take, 0x100, is its emergency service's
/// ([`GUARD_SHUTDOWN_LEVEL`]). No `SHUTDOWN_NORETRY`: Windows would
/// end the process instead of waiting while it hands the fans back.
#[cfg_attr(not(windows), allow(dead_code))]
pub const SHUTDOWN_LEVEL: u32 = 0x101;

/// The emergency service's shutdown level: after the service, which ends it itself once
/// everything is handed back. At the ordinary level Windows would end it first, and the
/// service, still at work, would miss it and start another in the middle of a shutdown.
#[cfg_attr(not(windows), allow(dead_code))]
pub const GUARD_SHUTDOWN_LEVEL: u32 = 0x100;
const _: () = assert!(GUARD_SHUTDOWN_LEVEL < SHUTDOWN_LEVEL && GUARD_SHUTDOWN_LEVEL >= 0x100);

/// The system is about to sleep.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn suspending(state: &AppState) {
    tracing::info!("the system goes to sleep: the managed fans get their exit settings, then the looks for the sleep");
    state.session.asleep.store(true, Ordering::SeqCst);
    state.session.sleeps.fetch_add(1, Ordering::SeqCst);
    // Those still asleep wake with the others at the next wake.
    lock(&state.session.held).clear();
    crate::fans::gpu::hand_back(state, "the PC goes to sleep", true);
    crate::sleep_lighting::sleep(state, SLEEP_FANS);
    state
        .history
        .event(crate::history::EventKind::Power, "sleep", "The PC went to sleep", None);
    // What the history holds goes to its files, should the PC never wake.
    state.history.write_now();
    state.sessions.save();
    // Small OLED screens that would show their last picture all the while.
    candela_lcd::drivers::steelseries_base_screen::suspending();
}

/// Whether nobody looks at the screen: it is off, or the PC is locked.
pub fn away(state: &AppState) -> bool {
    state.session.screen_off.load(Ordering::SeqCst) || state.session.locked.load(Ordering::SeqCst)
}

/// Whether the PC is going to sleep now (the notice came, the wake hasn't yet).
pub fn asleep(state: &AppState) -> bool {
    state.session.asleep.load(Ordering::SeqCst)
}

/// The PC's sleeps since the start: announced ones, and those noticed only at
/// the wake.
pub fn sleeps(state: &AppState) -> u64 {
    state.session.sleeps.load(Ordering::SeqCst)
}

/// Keeps the PC from going to sleep by itself while it lives (a sleep the user asks
/// for still comes). Windows: on the thread that made it. Linux: a lock of logind,
/// held by `systemd-inhibit` until its input closes, so it goes with Candela too;
/// without systemd, or if logind refuses, the log says so and nothing else changes.
pub struct StayAwake {
    /// The pipe `systemd-inhibit`'s `cat` reads: closed, the lock ends.
    #[cfg(target_os = "linux")]
    _inhibit: Option<std::process::ChildStdin>,
}

/// The program that holds logind's lock on Linux.
#[cfg(target_os = "linux")]
const INHIBIT: &str = "systemd-inhibit";

impl StayAwake {
    pub fn new() -> Self {
        #[cfg(windows)]
        {
            use windows::Win32::System::Power::{
                ES_CONTINUOUS, ES_SYSTEM_REQUIRED, SetThreadExecutionState,
            };
            // SAFETY: plain flags for this thread; cleared again in `drop`.
            unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED) };
        }
        Self {
            #[cfg(target_os = "linux")]
            _inhibit: inhibit(INHIBIT),
        }
    }
}

/// Starts `program` (`systemd-inhibit`, or a test's) to hold the PC awake until the
/// pipe it gives back is closed. A thread waits for it, so it is never left as a
/// zombie, and logs when it ended on its own (logind refused, or it went).
#[cfg(target_os = "linux")]
fn inhibit(program: &str) -> Option<std::process::ChildStdin> {
    use std::process::{Command, Stdio};
    let child = Command::new(program)
        .args(["--what=sleep:idle", "--mode=block", "--who=Candela", "--why=A firmware update or a graphics card test runs", "cat"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn();
    let mut child = match child {
        Ok(c) => c,
        Err(e) => {
            tracing::warn!("can't keep the PC awake: {program:?} can't be started ({e}); it may go to sleep by itself meanwhile");
            return None;
        }
    };
    let stdin = child.stdin.take();
    let program = program.to_string();
    let waiting = std::thread::Builder::new().name("stay-awake".into()).spawn(move || {
        let out = child.wait_with_output();
        match out {
            Ok(o) if o.status.success() => {}
            Ok(o) => tracing::warn!(
                "the PC is no longer kept awake: {program:?} ended ({:?}): {:?}",
                o.status.code(),
                String::from_utf8_lossy(&o.stderr).trim()
            ),
            Err(e) => tracing::warn!("the PC is no longer kept awake: waiting for {program:?}: {e}"),
        }
    });
    if let Err(e) = waiting {
        tracing::warn!("can't keep the PC awake: {e}");
        return None;
    }
    stdin
}

impl Drop for StayAwake {
    fn drop(&mut self) {
        #[cfg(windows)]
        {
            use windows::Win32::System::Power::{ES_CONTINUOUS, SetThreadExecutionState};
            // SAFETY: plain flags; ends this thread's request.
            unsafe { SetThreadExecutionState(ES_CONTINUOUS) };
        }
    }
}

/// The system woke up (or, without a notice, the clock says it slept): every
/// device and screen is started afresh, as it may have lost power and its state,
/// and fan control takes its channels again. Devices that went away while it slept are
/// opened again by the presence check. (On Windows the power notices come through
/// [`resumed_by`].)
#[cfg_attr(windows, allow(dead_code))]
pub fn resumed(state: &Arc<AppState>) {
    resumed_by(state, Woke::Person);
}

/// As [`resumed`], after a wake by `woke`. When Windows woke by itself and nobody
/// is there ([`LightsAfterWake`]), the devices that only light and show a look for
/// the sleep keep it until somebody is ([`person_here`]); fans, pumps, alerts and
/// connections start at once all the same.
pub fn resumed_by(state: &Arc<AppState>, woke: Woke) {
    let noticed = state.session.asleep.swap(false, Ordering::SeqCst);
    if !noticed {
        state.session.sleeps.fetch_add(1, Ordering::SeqCst);
    }
    tracing::info!("the system woke up: starting the devices afresh");
    // Rounds that came due while it slept (fan control's, the alerts') run now.
    state.shutdown.ring();
    state
        .history
        .event(crate::history::EventKind::Power, "wake", "The PC woke up", None);
    // A shutdown countdown must not run out on the time asleep or on readings
    // from before it.
    crate::alerts::woke(state);
    // A Lian Li AIO may have lost its lighting: the lighting started afresh below
    // sends its commands again, also on a connection its screen kept open.
    candela_lcd::drivers::lianli_aio::woke();
    // Memory sticks pass their identity test again before anything is written to
    // them, and none is moved now (they are started afresh below).
    candela_smbus::dram_lighting::woke();
    let s = &state.session;
    let lights = LightsAfterWake::of(woke, s.screen_off.load(Ordering::SeqCst), s.display_known.load(Ordering::SeqCst));
    if !noticed {
        state.devices.restart_all();
    } else if lights == LightsAfterWake::Wake {
        state.devices.wake_all();
    } else {
        let held = state.devices.wake_all_but_looks(&crate::sleep_lighting::looks(state));
        if !held.is_empty() {
            tracing::info!("woke by itself: {} device(s) keep their look for the sleep until somebody is there", held.len());
            *lock(&s.held) = held;
            if lights == LightsAfterWake::AWhile {
                let (st, sleep) = (Arc::clone(state), sleeps(state));
                std::thread::spawn(move || {
                    std::thread::sleep(HOLD_WITHOUT_DISPLAY);
                    // Unless it slept again meanwhile.
                    if sleeps(&st) == sleep {
                        person_here(&st);
                    }
                });
            }
        }
    }
    state.lcds.woke();
    crate::fans::gpu::resume(state);
    // A GPU's clock limit may be gone while its offset stays: stock clocks go
    // back on cards with tuned values, and the GPU page asks; or, with "Apply
    // again after sleep" on, the saved values go on again once the driver
    // settled (`crate::gpu::after_wake`).
    crate::gpu::stock_back::seen(state, None, crate::gpu::stock_back::Event::Resumed);
    // Wave Link may have left its effects dead (Windows, with its module installed;
    // otherwise its client is off and this does nothing).
    state
        .wavelink
        .trigger(candela_audio::wavelink::Trigger::Wake);
    // Windows may have taken Candela's audio plugin off a microphone: a look a
    // moment later (`micfx_watch`).
    crate::micfx_watch::woke();
}

/// Somebody is there after the PC woke by itself (the display turned on, the PC
/// was unlocked, Windows said a person woke it), or the wait for that is over: the
/// devices that kept their look for the sleep wake.
pub fn person_here(state: &AppState) {
    let held = std::mem::take(&mut *lock(&state.session.held));
    if !held.is_empty() {
        tracing::info!("somebody is there: {} device(s) wake from their look for the sleep", held.len());
        state.devices.wake(&held);
    }
}

/// The screen turned off (`true`) or on.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn set_screen_off(state: &AppState, off: bool) {
    state.session.display_known.store(true, Ordering::SeqCst);
    if state.session.screen_off.swap(off, Ordering::SeqCst) != off {
        tracing::debug!("screen {}", if off { "off" } else { "on" });
        if !off {
            crate::lcd::touched();
        }
        state.displays.screens_off(off);
        apply_dim(state);
    }
    if !off {
        person_here(state);
    }
}

/// The PC was locked (`true`) or unlocked. Unlocking is signing in again: Wave
/// Link's client gets its window to re-arm the effects.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn set_locked(state: &AppState, locked: bool) {
    if state.session.locked.swap(locked, Ordering::SeqCst) != locked {
        tracing::debug!("session {}", if locked { "locked" } else { "unlocked" });
        if !locked {
            crate::lcd::touched();
        }
        apply_dim(state);
        if !locked {
            person_here(state);
            state
                .wavelink
                .trigger(candela_audio::wavelink::Trigger::SignIn);
        }
    }
}

/// Whether a session's flags (`WTSINFOEX_LEVEL1_W::SessionFlags`) say it is locked:
/// `WTS_SESSIONSTATE_LOCK` (0); unlocked is 1, and -1 that Windows can't tell.
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn locked_by(flags: i32) -> bool {
    flags == 0
}

/// Dims the lighting as the idle settings and the session say (see
/// [`IdleLighting::factor`]); also after the settings change.
pub fn apply_dim(state: &AppState) {
    let idle = lock(&state.config).idle;
    let s = &state.session;
    let (screen_off, locked) = (s.screen_off.load(Ordering::SeqCst), s.locked.load(Ordering::SeqCst));
    // Against burn-in, whatever the lighting does.
    candela_lcd::drivers::steelseries_base_screen::set_away(screen_off || locked);
    let factor = idle.factor(screen_off, locked);
    state.devices.set_dim(factor);
    state.lcds.set_away(idle.screens_level(screen_off, locked));
}

/// Starts listening for the session's and the power events (Windows; elsewhere
/// there is nothing to listen to without a helper process).
pub fn spawn(state: Arc<AppState>) {
    #[cfg(windows)]
    win::spawn(state);
    #[cfg(not(windows))]
    drop(state);
}

#[cfg(windows)]
mod win {
    use super::{
        End, Notice, power_notice, refuses_end, session_ending_as, session_goes_on, set_locked, set_screen_off,
    };
    use crate::state::AppState;
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::sync::{Arc, OnceLock};
    use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::Power::{
        POWERBROADCAST_SETTING, RegisterPowerSettingNotification, RegisterSuspendResumeNotification,
    };
    use windows::Win32::System::RemoteDesktop::{
        NOTIFY_FOR_THIS_SESSION, WTSRegisterSessionNotification,
    };
    use windows::Win32::System::Shutdown::{ShutdownBlockReasonCreate, ShutdownBlockReasonDestroy};
    use windows::Win32::System::SystemServices::GUID_CONSOLE_DISPLAY_STATE;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DBT_DEVICEARRIVAL, DBT_DEVICEREMOVECOMPLETE, DBT_DEVTYP_DEVICEINTERFACE,
        DEV_BROADCAST_DEVICEINTERFACE_W, DEVICE_NOTIFY_WINDOW_HANDLE, DefWindowProcW,
        DispatchMessageW, GetMessageW, KillTimer, MSG, PBT_APMRESUMEAUTOMATIC, PBT_APMRESUMESUSPEND, PBT_APMSUSPEND,
        PBT_POWERSETTINGCHANGE, RegisterClassW, RegisterDeviceNotificationW, SetTimer, TranslateMessage,
        WM_DEVICECHANGE, WM_ENDSESSION, WM_POWERBROADCAST, WM_QUERYENDSESSION, WM_TIMER, WM_WTSSESSION_CHANGE,
        WNDCLASSW, WS_EX_TOOLWINDOW, WS_OVERLAPPED, WTS_SESSION_LOCK, WTS_SESSION_UNLOCK,
    };
    use windows::core::{GUID, w};

    /// The device interface classes whose coming and going brings a reading of the
    /// device lists (`hotplug.rs`): HID interfaces (Windows' `GUID_DEVINTERFACE_HID`)
    /// and USB devices (`GUID_DEVINTERFACE_USB_DEVICE`: the raw USB and serial
    /// devices Candela drives are USB devices too). Written out here, so the
    /// `windows` crate needs no more of its parts.
    const WATCHED: [(GUID, &str); 2] = [
        (GUID::from_u128(0x4d1e55b2_f16f_11cf_88cb_001111000030), "HID"),
        (GUID::from_u128(0xa5dcbf10_6530_11d2_901f_00c04fb951ed), "USB"),
    ];

    /// The service, for the window procedure (one window per process).
    static STATE: OnceLock<Arc<AppState>> = OnceLock::new();

    /// The window's timer that looks once a second whether the flash write a
    /// shutdown was refused for is over.
    const FLASH_TIMER: usize = 1;

    pub fn spawn(state: Arc<AppState>) {
        if STATE.set(state).is_err() {
            return;
        }
        let started = std::thread::Builder::new()
            .name("session-events".into())
            .spawn(|| {
                if let Err(e) = run() {
                    tracing::warn!("the session's and power events can't be followed: {e}");
                }
            });
        if let Err(e) = started {
            tracing::warn!("cannot start the session-events thread: {e}");
        }
    }

    /// Creates the hidden window, asks for the notifications and runs its message
    /// loop for the rest of the process.
    fn run() -> windows::core::Result<()> {
        // SAFETY: plain Win32 calls with valid arguments; the class name and window
        // title are static wide strings, and `proc` has the window procedure's
        // signature.
        unsafe {
            let instance = GetModuleHandleW(None)?;
            let class = WNDCLASSW {
                lpfnWndProc: Some(proc),
                hInstance: instance.into(),
                lpszClassName: w!("CandelaSessionEvents"),
                ..Default::default()
            };
            if RegisterClassW(&class) == 0 {
                return Err(windows::core::Error::from_thread());
            }
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                w!("CandelaSessionEvents"),
                w!("Candela"),
                WS_OVERLAPPED,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(instance.into()),
                None,
            )?;
            // The display's state comes as it changes (and once now).
            if let Err(e) = RegisterPowerSettingNotification(
                HANDLE(hwnd.0),
                &GUID_CONSOLE_DISPLAY_STATE,
                DEVICE_NOTIFY_WINDOW_HANDLE,
            ) {
                tracing::warn!("the screen's state can't be followed: {e}");
            }
            // Sleep and waking on PCs with Modern Standby too, which tell only the
            // programs that ask (each notice then comes twice elsewhere: see
            // `PowerNotices`).
            if let Err(e) = RegisterSuspendResumeNotification(HANDLE(hwnd.0), DEVICE_NOTIFY_WINDOW_HANDLE) {
                tracing::warn!("sleep and waking with Modern Standby can't be followed: {e}");
            }
            if let Err(e) = WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION) {
                tracing::warn!("locking and unlocking can't be followed: {e}");
            }
            // A service that starts while the PC is locked (an update at night) hears
            // of no locking: asked once, after the events are asked for, so none is missed.
            if let Some(state) = STATE.get()
                && session_locked()
            {
                guarded(|| set_locked(state, true));
            }
            // Devices plugged in and unplugged: the presence check reads the device
            // lists when they come, not every few seconds (`hotplug.rs`). Only when
            // both classes are followed; else it goes on reading them every time.
            // The registrations last as long as the window (the process).
            let mut followed = 0;
            for (class, what) in WATCHED {
                let filter = DEV_BROADCAST_DEVICEINTERFACE_W {
                    dbcc_size: size_of::<DEV_BROADCAST_DEVICEINTERFACE_W>() as u32,
                    dbcc_devicetype: DBT_DEVTYP_DEVICEINTERFACE.0,
                    dbcc_classguid: class,
                    ..Default::default()
                };
                match RegisterDeviceNotificationW(
                    HANDLE(hwnd.0),
                    (&raw const filter).cast(),
                    DEVICE_NOTIFY_WINDOW_HANDLE,
                ) {
                    Ok(_) => followed += 1,
                    Err(e) => tracing::warn!("{what} devices coming and going can't be followed: {e}"),
                }
            }
            if followed == WATCHED.len() {
                crate::hotplug::notifications_on();
            }
            let mut msg = MSG::default();
            loop {
                let got = GetMessageW(&mut msg, None, 0, 0).0;
                if got == 0 || got == -1 {
                    break;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        Ok(())
    }

    /// Runs `f` without letting a panic unwind into Windows (which would end the
    /// process): it is logged by the panic hook and otherwise ignored.
    fn guarded(f: impl FnOnce()) {
        let _ = catch_unwind(AssertUnwindSafe(f));
    }

    /// Whether this session is locked now, as Windows says (`WTSSessionInfoEx`);
    /// `false` when it can't tell.
    fn session_locked() -> bool {
        use windows::Win32::System::RemoteDesktop::{
            WTSFreeMemory, WTSINFOEXW, WTSQuerySessionInformationW, WTSSessionInfoEx,
        };
        let mut info = windows::core::PWSTR::null();
        let mut size = 0;
        // SAFETY: Windows gives a buffer of `size` bytes, read as what was asked for
        // when it is that long, and freed once.
        unsafe {
            // This server (none), this session (-1).
            if WTSQuerySessionInformationW(None, u32::MAX, WTSSessionInfoEx, &mut info, &mut size).is_err() {
                return false;
            }
            let locked = size as usize >= size_of::<WTSINFOEXW>() && {
                let info = info.0.cast::<WTSINFOEXW>().read_unaligned();
                info.Level == 1 && super::locked_by(info.Data.WTSInfoExLevel1.SessionFlags)
            };
            WTSFreeMemory(info.0.cast());
            locked
        }
    }

    unsafe extern "system" fn proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        let Some(state) = STATE.get() else {
            // SAFETY: the arguments are the ones Windows passed in.
            return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
        };
        match msg {
            WM_QUERYENDSESSION if refuses_end(lparam.0 as u32, state.flash_busy()) => {
                tracing::warn!("Windows asks to end the session while a device's memory is being written: refused until it is done");
                // The timer takes the reason away when the write is over.
                // SAFETY: `hwnd` is this thread's own window; no timer procedure.
                unsafe {
                    let _ = ShutdownBlockReasonDestroy(hwnd);
                    let _ = ShutdownBlockReasonCreate(
                        hwnd,
                        w!("Writing a device's memory. Turning the PC off now can break the device. It takes a few minutes."),
                    );
                    SetTimer(Some(hwnd), FLASH_TIMER, 1000, None);
                }
                LRESULT(0)
            }
            WM_TIMER if wparam.0 == FLASH_TIMER => {
                if !state.flash_busy() {
                    tracing::info!("the device's memory is written: the session may end");
                    // SAFETY: as above.
                    unsafe {
                        let _ = KillTimer(Some(hwnd), FLASH_TIMER);
                        let _ = ShutdownBlockReasonDestroy(hwnd);
                    }
                }
                LRESULT(0)
            }
            WM_QUERYENDSESSION => {
                // Agreed; Windows is asked for a moment, shown while handing back.
                // SAFETY: `hwnd` is this thread's own window.
                let _ = unsafe {
                    ShutdownBlockReasonCreate(
                        hwnd,
                        w!("Handing the fans and lights back to their own control"),
                    )
                };
                LRESULT(1)
            }
            WM_ENDSESSION => {
                if wparam.0 != 0 {
                    let end = End::from_lparam(lparam.0 as u32);
                    guarded(|| session_ending_as(state, end));
                } else {
                    guarded(|| session_goes_on(state));
                }
                // The block reason goes in both cases: on TRUE everything is handed
                // back; on FALSE (cancelled) nothing was, and none must remain, but
                // for a flash write's (its timer takes it away).
                if !state.flash_busy() {
                    // SAFETY: as above.
                    let _ = unsafe { ShutdownBlockReasonDestroy(hwnd) };
                }
                LRESULT(0)
            }
            WM_POWERBROADCAST => {
                match wparam.0 as u32 {
                    PBT_APMSUSPEND => guarded(|| power_notice(state, Notice::Suspend)),
                    PBT_APMRESUMEAUTOMATIC => guarded(|| power_notice(state, Notice::ResumeAutomatic)),
                    PBT_APMRESUMESUSPEND => guarded(|| power_notice(state, Notice::ResumeByUser)),
                    PBT_POWERSETTINGCHANGE if lparam.0 != 0 => {
                        // SAFETY: with PBT_POWERSETTINGCHANGE, lparam points to a
                        // POWERBROADCAST_SETTING followed by its data.
                        let setting = unsafe { &*(lparam.0 as *const POWERBROADCAST_SETTING) };
                        if setting.PowerSetting == GUID_CONSOLE_DISPLAY_STATE
                            && setting.DataLength >= 1
                        {
                            // 0: off, 1: on, 2: dimmed (still on).
                            let off = setting.Data[0] == 0;
                            guarded(|| set_screen_off(state, off));
                        }
                    }
                    _ => {}
                }
                LRESULT(1)
            }
            WM_DEVICECHANGE => {
                // Which device it was doesn't matter: the lists are read again.
                if matches!(wparam.0 as u32, DBT_DEVICEARRIVAL | DBT_DEVICEREMOVECOMPLETE) {
                    crate::hotplug::devices_changed();
                }
                LRESULT(1)
            }
            WM_WTSSESSION_CHANGE => {
                match wparam.0 as u32 {
                    WTS_SESSION_LOCK => guarded(|| set_locked(state, true)),
                    WTS_SESSION_UNLOCK => guarded(|| set_locked(state, false)),
                    _ => {}
                }
                LRESULT(0)
            }
            // SAFETY: the arguments are the ones Windows passed in.
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A search under way when Candela stops is waited for, but not for ever: what it opens
    /// is handed back at its end.
    #[test]
    fn a_session_is_locked_only_when_windows_says_so() {
        assert!(locked_by(0));
        assert!(!locked_by(1), "unlocked");
        assert!(!locked_by(-1), "can't tell");
    }

    #[test]
    fn the_lights_wait_for_somebody_after_a_wake_by_itself() {
        use LightsAfterWake::*;
        assert_eq!(LightsAfterWake::of(Woke::Person, true, true), Wake);
        assert_eq!(LightsAfterWake::of(Woke::Person, true, false), Wake);
        assert_eq!(LightsAfterWake::of(Woke::ByItself, true, true), UntilSomebody);
        assert_eq!(LightsAfterWake::of(Woke::ByItself, false, true), Wake, "the display is on");
        assert_eq!(LightsAfterWake::of(Woke::ByItself, false, false), AWhile);
        assert_eq!(HOLD_WITHOUT_DISPLAY, Duration::from_secs(60));
    }

    #[test]
    fn the_stop_waits_for_a_search_that_is_under_way() {
        let dir = std::env::temp_dir().join(format!("candela-stop-search-{}", std::process::id()));
        let state = AppState::new(crate::config::Config::default(), dir.join("config.json"), Default::default());
        let (tx, rx) = std::sync::mpsc::channel();
        let searching = {
            let state = Arc::clone(&state);
            std::thread::spawn(move || {
                let _search = lock(&state.rescan_lock);
                tx.send(()).unwrap();
                std::thread::sleep(Duration::from_millis(400));
            })
        };
        rx.recv().unwrap();
        assert!(!searched_within(&state, Duration::from_millis(50)), "it isn't waited for that long");
        let t = Instant::now();
        hand_back(&state, Duration::from_millis(100), Duration::from_secs(8));
        assert!(state.rescan_lock.try_lock().is_ok(), "the search has ended");
        assert!(t.elapsed() < Duration::from_secs(4), "{:?}", t.elapsed());
        searching.join().unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Asked for twice, an ordinary PC tells each sleep and wake twice: each is taken
    /// once. A person's wake after the automatic one is no second wake.
    #[test]
    fn each_sleep_and_wake_is_taken_once() {
        let mut n = PowerNotices::default();
        let t = Instant::now();
        let at = |s: u64| t + Duration::from_secs(s);
        let heard = |n: &mut PowerNotices, notice, s| {
            let h = n.hear(notice, at(s));
            (h.sleep, h.wake, h.person)
        };
        assert_eq!(heard(&mut n, Notice::Suspend, 0), (true, false, false));
        assert_eq!(heard(&mut n, Notice::Suspend, 0), (false, false, false), "the double");
        assert_eq!(heard(&mut n, Notice::ResumeAutomatic, 3600), (false, true, false));
        assert_eq!(heard(&mut n, Notice::ResumeAutomatic, 3600), (false, false, false), "the double");
        assert_eq!(heard(&mut n, Notice::ResumeByUser, 3601), (false, false, true));
        assert_eq!(heard(&mut n, Notice::ResumeByUser, 3601), (false, false, true));
        // A person wakes it much later after a timer did: still no second wake.
        assert_eq!(heard(&mut n, Notice::ResumeByUser, 7200), (false, false, true));
        // A wake whose sleep wasn't told is still a wake, once.
        assert_eq!(heard(&mut n, Notice::ResumeAutomatic, 9000), (false, true, false));
        assert_eq!(heard(&mut n, Notice::ResumeAutomatic, 9001), (false, false, false));
        // The automatic one missed: the person's is the wake.
        assert_eq!(heard(&mut n, Notice::Suspend, 9100), (true, false, false));
        assert_eq!(heard(&mut n, Notice::ResumeByUser, 9200), (false, true, true));
    }

    #[test]
    fn the_end_s_kind_comes_from_its_bits() {
        assert_eq!(End::from_lparam(0), End::PowerOff, "shutdown or restart");
        assert_eq!(End::from_lparam(0x4000_0000), End::PowerOff, "critical: still a shutdown");
        assert_eq!(End::from_lparam(0x8000_0000), End::SignOut);
        assert_eq!(End::from_lparam(0xC000_0000), End::SignOut, "a forced sign-out");
        assert_eq!(End::from_lparam(0x1), End::SignOut, "Restart Manager: the PC runs on");
    }

    #[test]
    fn an_end_is_refused_only_while_flash_is_written_and_never_a_critical_one() {
        let lcds = crate::lcd::LcdManager::default();
        assert!(!refuses_end(0, lcds.flash_busy()), "nothing is written");
        lcds.firmware.pretend(crate::lcd::firmware::JobState::Running);
        for lparam in [0, ENDSESSION_LOGOFF, ENDSESSION_CLOSEAPP] {
            assert!(refuses_end(lparam, lcds.flash_busy()), "{lparam:#x}");
        }
        assert!(!refuses_end(ENDSESSION_CRITICAL, lcds.flash_busy()));
        assert!(!refuses_end(ENDSESSION_CRITICAL | ENDSESSION_LOGOFF, lcds.flash_busy()));
        lcds.firmware.pretend(crate::lcd::firmware::JobState::Done);
        assert!(!refuses_end(0, lcds.flash_busy()));
    }

    #[test]
    fn an_end_counts_as_cancelled_only_after_the_wait() {
        let t0 = Instant::now();
        let at = |s: u64| t0 + Duration::from_secs(s);
        let mut w = EndWatch::default();
        assert_eq!(w.look(t0, false), Verdict::Running, "nothing announced");
        w.not_ending();
        assert_eq!(w.look(t0, false), Verdict::Running, "a FALSE alone is no cancel");
        w.ended(t0);
        // Windows says nothing for a while: wait anyway.
        assert_eq!(w.look(at(9), false), Verdict::Waiting);
        for s in 10..14 {
            assert_eq!(w.look(at(s), false), Verdict::Waiting, "{s} s");
        }
        // Shutting down again resets the count.
        assert_eq!(w.look(at(14), true), Verdict::Waiting);
        for s in 15..19 {
            assert_eq!(w.look(at(s), false), Verdict::Waiting, "{s} s");
        }
        assert_eq!(w.look(at(19), false), Verdict::Cancelled(Why::NotShuttingDown));
        // A second announcement starts afresh; a FALSE after it is a cancel at once.
        w.ended(at(20));
        assert_eq!(w.look(at(21), false), Verdict::Waiting);
        w.not_ending();
        assert_eq!(w.look(at(21), true), Verdict::Cancelled(Why::Told));
        // Still alive long after, while Windows keeps saying it shuts down.
        let mut w = EndWatch::default();
        w.ended(t0);
        assert_eq!(w.look(at(299), true), Verdict::Waiting);
        assert_eq!(w.look(at(300), true), Verdict::Cancelled(Why::StillAlive));
    }

    #[test]
    fn the_wait_looks_once_a_second_until_the_verdict() {
        let t0 = Instant::now();
        let watch = Mutex::new(EndWatch::default());
        lock(&watch).ended(t0);
        let clock = std::cell::Cell::new(t0);
        let looks = std::cell::Cell::new(0u32);
        let why = wait_for_verdict(
            &watch,
            || clock.get(),
            || {
                looks.set(looks.get() + 1);
                // Shutting down for the first 20 s, then no more.
                clock.get() < t0 + Duration::from_secs(20)
            },
            |d| clock.set(clock.get() + d),
        );
        assert_eq!(why, Why::NotShuttingDown);
        assert_eq!(clock.get(), t0 + Duration::from_secs(20 + u64::from(CLEAR_LOOKS) - 1));
        assert_eq!(looks.get(), 20 + CLEAR_LOOKS);
    }

    #[test]
    fn the_darker_rule_that_applies_wins() {
        let idle = IdleLighting {
            screen_off: IdleRule {
                action: IdleAction::Off,
                level: 30,
            },
            locked: IdleRule {
                action: IdleAction::Dim,
                level: 40,
            },
            screens: true,
        };
        assert_eq!(idle.factor(false, false), 1.0);
        assert_eq!(idle.factor(false, true), 0.4);
        assert_eq!(idle.factor(true, true), 0.0);
        assert_eq!(
            IdleLighting::default().factor(true, true),
            1.0,
            "off by default"
        );
        // The screens follow, unless they are left out.
        assert_eq!(
            [(false, false), (false, true), (true, false)].map(|(s, l)| idle.screens_level(s, l)),
            [None, Some(40), Some(0)]
        );
        assert_eq!(IdleLighting { screens: false, ..idle }.screens_level(true, true), None);
        assert_eq!(IdleLighting::default().screens_level(true, true), None);
    }

    #[test]
    fn settings_merge_field_by_field_and_are_checked() {
        let obj = |v: Value| v.as_object().unwrap().clone();
        let idle = IdleLighting::default()
            .patched(&obj(
                json!({ "screen_off": { "action": "dim", "level": 20 } }),
            ))
            .unwrap();
        assert_eq!(
            idle.screen_off,
            IdleRule {
                action: IdleAction::Dim,
                level: 20
            }
        );
        assert_eq!(idle.locked, IdleRule::default());
        let idle = idle
            .patched(&obj(
                json!({ "screen_off": { "level": null }, "locked": { "action": "off" } }),
            ))
            .unwrap();
        assert_eq!(
            (idle.screen_off.level, idle.locked.action),
            (30, IdleAction::Off)
        );
        assert_eq!(
            idle.patched(&obj(json!({ "locked": null })))
                .unwrap()
                .locked,
            IdleRule::default()
        );
        for bad in [
            json!({ "screen_off": { "level": 150 } }),
            json!({ "screen_off": { "action": "blink" } }),
            json!({ "screen_off": { "speed": 1 } }),
            json!({ "sleep": {} }),
            json!({ "locked": 3 }),
            json!({ "screens": "yes" }),
        ] {
            assert!(
                IdleLighting::default().patched(&obj(bad.clone())).is_err(),
                "{bad}"
            );
        }
        assert!(!idle.patched(&obj(json!({ "screens": false }))).unwrap().screens);
        // Old configuration files have none: both keep the lighting, and the screens
        // would follow.
        let old: IdleLighting = serde_json::from_str("{}").unwrap();
        assert_eq!(old, IdleLighting::default());
        assert!(old.screens);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn on_linux_a_lock_is_held_until_the_pipe_closes_and_a_missing_program_changes_nothing() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("candela-awake-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // Stands in for systemd-inhibit: notes what it was asked and holds as long as `cat` reads.
        let program = dir.join("systemd-inhibit");
        std::fs::write(&program, format!("#!/bin/sh\necho \"$@\" > '{0}/args'\necho $$ > '{0}/pid'\nexec cat\n", dir.display())).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        let pipe = inhibit(program.to_str().unwrap()).expect("started");
        let until = Instant::now() + Duration::from_secs(10);
        let pid = loop {
            if let Some(p) = std::fs::read_to_string(dir.join("pid")).ok().filter(|p| p.ends_with('\n')) {
                break p.trim().to_string();
            }
            assert!(Instant::now() < until, "it never started");
            std::thread::sleep(Duration::from_millis(10));
        };
        let args = std::fs::read_to_string(dir.join("args")).unwrap();
        assert!(args.starts_with("--what=sleep:idle --mode=block ") && args.trim_end().ends_with(" cat"), "{args}");
        let alive = || std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|s| !s.contains(") Z "));
        std::thread::sleep(Duration::from_millis(50));
        assert!(alive(), "held while the pipe is open");
        drop(pipe);
        while alive() {
            assert!(Instant::now() < until, "still held after the pipe closed");
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(inhibit(dir.join("missing").to_str().unwrap()).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
