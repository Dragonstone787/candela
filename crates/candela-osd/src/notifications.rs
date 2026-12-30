//! Windows' notifications (Discord, mail, ...) as they come in, for the on-screen
//! display: over a game Windows holds them back.
//!
//! - [`Listener`] looks through Windows' notification centre with
//!   `UserNotificationListener`, which any program may ask unless the user turned
//!   that off in Windows' settings ([`Problem::Denied`]). A look takes about 15 ms,
//!   and over 100 ms with 60 notifications there. Windows only tells packaged apps
//!   when something changes, but it notes in the registry when a program last sent
//!   one: the listener looks when that changes, and now and then to make sure
//!   ([`Pace`]).
//! - What Windows holds back (Do Not Disturb, a full-screen program in front) is
//!   in the notification centre all the same; [`Note::held_back`] says so, for an
//!   OSD that shows only what Windows doesn't.
//! - Turned off in Windows' settings, for all programs or for one, they are dropped:
//!   nobody gets them ([`Problem::Off`] when it is for all).
//! - Candela's own notifications are left out: the OSD shows its alerts itself.
//!
//! What they say is private: nothing here logs or keeps it, and a [`Note`]'s
//! `Debug` leaves it out.
//!
//! Plain code, tested everywhere: which notifications are new ([`News`]) and when
//! to look. The rest is Windows code; elsewhere a look says that it isn't supported.

use std::collections::HashSet;
use std::time::{Duration, Instant};

/// At the first look, what came in this long ago still counts as new.
const FIRST: Duration = Duration::from_secs(5);
/// Later, only what is older than this doesn't (what another device synced, or what
/// came in while the PC slept).
const LATER: Duration = Duration::from_secs(120);
/// How often to look although Windows noted nothing.
const MAKE_SURE: Duration = Duration::from_secs(10);

/// A notification that has just come in.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Note {
    /// The program's name, as Windows shows it; empty when it has none.
    pub app: String,
    /// Its first line.
    pub title: String,
    /// Its other lines.
    pub text: String,
    /// Windows didn't put it on the screen.
    pub held_back: bool,
}

/// Without what it says, so that no message gets into a log.
impl std::fmt::Debug for Note {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Note").field("held_back", &self.held_back).finish_non_exhaustive()
    }
}

/// Why there are no notifications to see.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    /// Not on this system.
    NotSupported,
    /// The user (or the PC's administrator) lets no program read notifications.
    Denied,
    /// They are turned off in Windows, which then drops them.
    Off,
    /// Windows gave an error instead.
    Failed(String),
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotSupported => f.write_str("Windows’ notifications are not supported on this system"),
            Self::Denied => f.write_str(
                "Windows doesn’t let programs read notifications: turn notification access on in Windows’ \
                 Settings → Privacy & security → Notifications",
            ),
            Self::Off => f.write_str(
                "Notifications are turned off in Windows, so there are none to show: turn them on in Windows’ \
                 Settings → System → Notifications",
            ),
            Self::Failed(e) => write!(f, "Windows didn’t give its notifications ({e})"),
        }
    }
}

/// Which notifications are new since the last look.
#[derive(Debug, Default)]
pub struct News {
    /// Those there at the last look: their number and when they were made (one that
    /// is replaced may keep its number).
    there: Option<HashSet<(u32, i64)>>,
}

impl News {
    /// The ones in `now` that are new, in their order: number, time made (in
    /// Windows' 100 ns ticks) and age.
    pub fn look(&mut self, now: &[(u32, i64, Duration)]) -> Vec<usize> {
        let before = self.there.replace(now.iter().map(|&(id, made, _)| (id, made)).collect());
        let oldest = if before.is_some() { LATER } else { FIRST };
        let known = before.unwrap_or_default();
        now.iter()
            .enumerate()
            .filter(|(_, (id, made, age))| *age < oldest && !known.contains(&(*id, *made)))
            .map(|(i, _)| i)
            .collect()
    }
}

/// When to look, with something that tells of what came in.
#[derive(Debug, Default)]
pub struct Pace {
    looked: Option<Instant>,
    /// It told of one that wasn't there yet.
    again: bool,
    /// It didn't tell of one: it isn't relied on any more.
    missed: bool,
}

impl Pace {
    /// Whether to look at `now`, `told` that something came in or not.
    pub fn due(&self, now: Instant, told: bool) -> bool {
        let long_ago = |t: Instant| now.duration_since(t) >= MAKE_SURE;
        told || self.again || self.missed || self.looked.is_none_or(long_ago)
    }

    /// After a look at `now`: whether it `found` something new, `told` of it or not.
    pub fn looked(&mut self, now: Instant, told: bool, found: bool) {
        // What the first look finds came in before it could be told.
        self.missed |= found && !told && !self.again && self.looked.is_some();
        self.again = told && !found;
        self.looked = Some(now);
    }
}

/// How long ago `made` was at `now`, both in Windows' ticks (100 ns since 1601);
/// nothing for a time to come (the clock was set back).
pub fn age(now: i64, made: i64) -> Duration {
    Duration::from_micros(u64::try_from(now.saturating_sub(made)).unwrap_or(0) / 10)
}

#[cfg(windows)]
pub use win::{Listener, check};

/// Windows' notifications: not on this system.
#[cfg(not(windows))]
pub fn check() -> Option<Problem> {
    Some(Problem::NotSupported)
}

/// Windows' notifications: not on this system.
#[cfg(not(windows))]
#[derive(Debug, Default)]
pub struct Listener;

#[cfg(not(windows))]
impl Listener {
    pub fn new() -> Self {
        Self
    }

    /// What has come in since the last look.
    pub fn poll(&mut self) -> Result<Vec<Note>, Problem> {
        Err(Problem::NotSupported)
    }
}

#[cfg(windows)]
mod win {
    use super::{News, Note, Pace, Problem, age};
    use std::sync::Once;
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
    use windows::UI::Notifications::Management::{
        UserNotificationListener, UserNotificationListenerAccessStatus as Access,
    };
    use windows::UI::Notifications::{
        KnownNotificationBindings, NotificationBinding, NotificationKinds, NotificationSetting,
        ToastNotificationManager, ToastNotificationMode, UserNotification,
    };
    use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
    use windows::Win32::System::Com::CoIncrementMTAUsage;
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_NOTIFY, REG_NOTIFY_CHANGE_LAST_SET, RegNotifyChangeKeyValue,
        RegOpenKeyExW,
    };
    use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
    use windows::Win32::UI::Shell::{QUNS_ACCEPTS_NOTIFICATIONS, SHQueryUserNotificationState};
    use windows::core::{Owned, Result, h, w};

    /// The notifications left out: Candela's own (the app's id, `notify.rs` there),
    /// and Windows' question whether important ones from it may come through.
    const NOT_THESE: [&str; 2] = ["Candela.App", "Windows.ActionCenter.UrgentNotification"];
    /// From 1601 (Windows' ticks) to 1970, in seconds.
    const EPOCH_S: u64 = 11_644_473_600;

    /// Looks through Windows' notification centre; for one thread.
    #[derive(Default)]
    pub struct Listener {
        listener: Option<UserNotificationListener>,
        news: News,
        pace: Pace,
        /// `None` if Windows doesn't tell: then every [`Listener::poll`] looks.
        watch: Option<Watch>,
    }

    impl Listener {
        pub fn new() -> Self {
            keep_mta();
            Self { watch: Watch::new().ok(), ..Self::default() }
        }

        /// What has come in since the last look.
        pub fn poll(&mut self) -> std::result::Result<Vec<Note>, Problem> {
            let told = |watch: &Option<Watch>| watch.as_ref().is_none_or(Watch::changed);
            let before = told(&self.watch);
            if !self.pace.due(Instant::now(), before) {
                return Ok(Vec::new());
            }
            let new = self.look()?;
            // One that came in during the look is told of now.
            let told = before || !new.is_empty() && told(&self.watch);
            self.pace.looked(Instant::now(), told, !new.is_empty());
            Ok(new)
        }

        fn look(&mut self) -> std::result::Result<Vec<Note>, Problem> {
            let failed = |e: windows::core::Error| Problem::Failed(e.message());
            let listener = match &self.listener {
                Some(l) => l.clone(),
                None => UserNotificationListener::Current().map_err(failed)?,
            };
            let access = match listener.GetAccessStatus().map_err(failed)? {
                Access::Unspecified => listener.RequestAccessAsync().and_then(|a| a.join()).map_err(failed)?,
                known => known,
            };
            if access == Access::Denied {
                return Err(Problem::Denied);
            }
            if off() {
                return Err(Problem::Off);
            }
            let got = listener.GetNotificationsAsync(NotificationKinds::Toast).and_then(|a| a.join());
            let there: Vec<UserNotification> = got.map_err(failed)?.into_iter().collect();
            self.listener = Some(listener);
            let now = now_ticks();
            // One that goes while it is looked at has no number any more.
            let known: Vec<(UserNotification, (u32, i64, Duration))> = there
                .into_iter()
                .filter_map(|n| {
                    let made = n.CreationTime().ok()?.universal_time;
                    let id = n.Id().ok()?;
                    Some((n, (id, made, age(now, made))))
                })
                .collect();
            let keys: Vec<(u32, i64, Duration)> = known.iter().map(|(_, k)| *k).collect();
            let mut new = self.news.look(&keys);
            if new.is_empty() {
                return Ok(Vec::new());
            }
            new.sort_by_key(|&i| keys[i].1);
            let held_back = held_back();
            Ok(new.into_iter().filter_map(|i| read(&known[i].0, held_back)).collect())
        }
    }

    /// Tells when a program's notification came in: Windows then writes the time
    /// into the program's key here (its settings sort the programs by it). That is
    /// seen (Windows 11 26H2), not documented; [`Pace`] notices when it isn't so.
    struct Watch {
        key: Owned<HKEY>,
        change: Owned<HANDLE>,
    }

    impl Watch {
        fn new() -> Result<Self> {
            let path = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Notifications\\Settings");
            let mut key = HKEY::default();
            // SAFETY: plain calls; `key` is written by the call and both handles, just
            // made, are closed by their owner here.
            let watch = unsafe {
                let change = Owned::new(CreateEventW(None, false, false, None)?);
                RegOpenKeyExW(HKEY_CURRENT_USER, path, None, KEY_NOTIFY, &mut key).ok()?;
                Self { key: Owned::new(key), change }
            };
            watch.ask()?;
            Ok(watch)
        }

        /// Has Windows tell of the next change (only that one, to this thread).
        fn ask(&self) -> Result<()> {
            // SAFETY: both handles are open as long as `self`.
            unsafe {
                RegNotifyChangeKeyValue(*self.key, true, REG_NOTIFY_CHANGE_LAST_SET, Some(*self.change), true)
            }
            .ok()
        }

        /// Whether something changed since this was last asked.
        fn changed(&self) -> bool {
            // SAFETY: the event is open as long as `self`; it isn't waited for.
            let changed = unsafe { WaitForSingleObject(*self.change, 0) } == WAIT_OBJECT_0;
            if changed {
                // If this fails, a look that makes sure finds what isn't told of.
                let _ = self.ask();
            }
            changed
        }
    }

    /// Its program and texts; `None` for one that is left out or says nothing.
    fn read(n: &UserNotification, held_back: bool) -> Option<Note> {
        // A program that isn't registered with Windows has no `AppInfo`.
        let app = n.AppInfo().ok();
        let id = app.as_ref().and_then(|a| a.AppUserModelId().ok()).map(|s| s.to_string_lossy());
        if id.is_some_and(|id| NOT_THESE.contains(&id.as_str())) {
            return None;
        }
        let name = app.and_then(|a| a.DisplayInfo().ok()?.DisplayName().ok());
        let mut texts = texts(n).unwrap_or_default().into_iter().filter(|t| !t.trim().is_empty());
        let title = texts.next()?;
        Some(Note {
            app: name.map(|s| s.to_string_lossy()).unwrap_or_default(),
            title,
            text: texts.collect::<Vec<_>>().join("\n"),
            held_back,
        })
    }

    fn texts(n: &UserNotification) -> Result<Vec<String>> {
        let visual = n.Notification()?.Visual()?;
        let generic = KnownNotificationBindings::ToastGeneric().and_then(|name| visual.GetBinding(&name));
        // One made from an older template may only have that.
        let binding: NotificationBinding = generic.or_else(|_| visual.Bindings()?.GetAt(0))?;
        binding.GetTextElements()?.into_iter().map(|t| Ok(t.Text()?.to_string_lossy())).collect()
    }

    /// Why none can come now, as far as Windows' settings say: without a look at any.
    pub fn check() -> Option<Problem> {
        keep_mta();
        let access = UserNotificationListener::Current().and_then(|l| l.GetAccessStatus());
        if access.is_ok_and(|a| a == Access::Denied) {
            return Some(Problem::Denied);
        }
        off().then_some(Problem::Off)
    }

    /// Whether Windows drops the notifications of all programs. It says so when asked
    /// for any one program, before that program's own setting.
    fn off() -> bool {
        let setting = ToastNotificationManager::CreateToastNotifierWithId(h!("Candela.App")).and_then(|n| n.Setting());
        matches!(setting, Ok(NotificationSetting::DisabledForUser | NotificationSetting::DisabledByGroupPolicy))
    }

    /// Whether Windows holds notifications back now: it only puts them into the
    /// notification centre.
    fn held_back() -> bool {
        // Windows 11 22H2 and later say it themselves, over a full-screen program
        // too: there it depends on a setting of Do Not Disturb.
        if let Ok(mode) = ToastNotificationManager::GetDefault().and_then(|m| m.NotificationMode()) {
            return mode != ToastNotificationMode::Unrestricted;
        }
        // Before, only the full-screen program can be seen (that setting is on
        // unless the user changed it).
        // SAFETY: a plain call without arguments.
        unsafe { SHQueryUserNotificationState() }.is_ok_and(|s| s != QUNS_ACCEPTS_NOTIFICATIONS)
    }

    fn now_ticks() -> i64 {
        let since = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
        i64::try_from((since + Duration::from_secs(EPOCH_S)).as_nanos() / 100).unwrap_or(i64::MAX)
    }

    /// Keeps COM's multithreaded apartment, which this thread is then in, for the
    /// rest of the process: the `windows` crate caches the factories of Windows'
    /// classes, and one cached in an apartment that ended is freed memory (seen with
    /// the media session, `candela-audio`'s `keep_mta`).
    fn keep_mta() {
        static ONCE: Once = Once::new();
        ONCE.call_once(|| {
            // SAFETY: a plain call; its cookie is deliberately never given back.
            if let Err(e) = unsafe { CoIncrementMTAUsage() } {
                tracing::warn!("couldn't keep COM's multithreaded apartment alive: {e}");
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(id: u32, made: i64, age_s: u64) -> (u32, i64, Duration) {
        (id, made, Duration::from_secs(age_s))
    }

    #[test]
    fn only_what_came_in_since_the_last_look_is_new() {
        let mut news = News::default();
        // The first look: only what has just come in.
        assert_eq!(news.look(&[at(1, 10, 3600), at(2, 20, 6), at(3, 30, 2)]), [2]);
        assert!(news.look(&[at(1, 10, 3601), at(2, 20, 7), at(3, 30, 3)]).is_empty());
        // Later all that wasn't there, in the order given, unless it is old.
        assert_eq!(news.look(&[at(5, 50, 0), at(3, 30, 4), at(4, 40, 40), at(6, 5, 900)]), [0, 2]);
        // One replaced under its old number is new; one that went and came back too.
        assert_eq!(news.look(&[at(5, 60, 0), at(4, 40, 41)]), [0]);
        assert_eq!(news.look(&[at(5, 60, 1), at(3, 30, 9)]), [1]);
        assert!(news.look(&[]).is_empty());
    }

    #[test]
    fn it_looks_when_told_and_now_and_then_to_make_sure() {
        let start = Instant::now();
        let at = |s: u64| start + Duration::from_secs(s);
        let mut pace = Pace::default();
        // The first look finds what came in before.
        assert!(pace.due(at(0), false));
        pace.looked(at(0), false, true);
        assert!(!pace.due(at(1), false));
        assert!(pace.due(at(1), true));
        pace.looked(at(1), true, true);
        assert!(!pace.due(at(9), false));
        assert!(pace.due(at(11), false));
        // Nothing there that wasn't told of: still relied on.
        pace.looked(at(11), false, false);
        assert!(!pace.due(at(12), false));
        // Told of one that isn't there yet: once more the next time.
        pace.looked(at(13), true, false);
        assert!(pace.due(at(14), false));
        pace.looked(at(14), false, true);
        assert!(!pace.due(at(15), false));
        pace.looked(at(16), true, false);
        pace.looked(at(17), false, false);
        assert!(!pace.due(at(18), false));
        // It missed one: from now on a look each time.
        pace.looked(at(27), false, true);
        assert!(pace.due(at(27), false));
    }

    #[test]
    fn ages_come_from_windows_ticks() {
        assert_eq!(age(133_000_000_050_000_000, 133_000_000_000_000_000), Duration::from_secs(5));
        assert_eq!(age(10, 20), Duration::ZERO, "made by a clock that was ahead");
        assert_eq!(age(0, i64::MIN), Duration::from_micros(i64::MAX as u64 / 10));
    }

    #[test]
    fn a_message_never_gets_into_a_log() {
        let note = Note { app: "Chat".into(), title: "Alex".into(), text: "a secret".into(), held_back: true };
        assert_eq!(format!("{note:?}"), "Note { held_back: true, .. }");
    }

    #[test]
    fn problems_say_what_to_do() {
        assert!(Problem::Denied.to_string().contains("Privacy & security → Notifications"));
        assert!(Problem::Off.to_string().contains("System → Notifications"));
        if !crate::SUPPORTED {
            assert_eq!(Listener::new().poll(), Err(Problem::NotSupported));
            assert_eq!(check(), Some(Problem::NotSupported));
        }
    }
}
