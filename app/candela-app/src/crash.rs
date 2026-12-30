//! When part of a web view's browser engine fails: what to do for each kind of
//! process, as Microsoft documents it
//! (<https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/process-related-events>),
//! and when to stop trying.

use std::time::{Duration, Instant};

/// How long after its engine went a web view is built again. (An engine that fails at
/// once isn't started in a tight loop.)
pub const REBUILD_AFTER: Duration = Duration::from_secs(1);
/// A window comes back this many times within [`WITHIN`], then it gives up.
const TRIES: usize = 3;
const WITHIN: Duration = Duration::from_secs(10 * 60);
/// WebView2 says every 15 seconds or so that a page still doesn't answer. Many
/// recover by themselves; a page is given up at the third time in a row.
const HANGS: u32 = 3;
const HANG_GAP: Duration = Duration::from_secs(40);
/// The browser process takes its pages with it: both within this time are one
/// failure.
const TOGETHER: Duration = Duration::from_secs(2);

/// What failed (`COREWEBVIEW2_PROCESS_FAILED_KIND`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    /// The browser process ended: the web view is closed for good and must be built
    /// again.
    Browser,
    /// The page's process ended: the web view is still there, and loads it again.
    Page,
    /// The page doesn't answer (now).
    Hangs,
    /// A process WebView2 starts again by itself (graphics, sound, a frame).
    Passing,
}

impl Failure {
    pub fn of(kind: i32) -> Self {
        match kind {
            0 => Self::Browser,
            1 => Self::Page,
            2 => Self::Hangs,
            _ => Self::Passing,
        }
    }
}

/// What failed, for the log: "the page's process ended: crashed, exit code
/// 0xc0000005". `reason` and `exit_code` come with newer runtimes; `process` names
/// some of the helpers.
pub fn describe(kind: i32, reason: Option<i32>, exit_code: Option<i32>, process: &str) -> String {
    let mut text = match kind {
        0 => "the browser process ended".to_string(),
        1 => "the page's process ended".to_string(),
        2 => "the page doesn't answer".to_string(),
        3 => "a frame's process ended".to_string(),
        4 if !process.is_empty() => format!("a helper process ended ({process})"),
        4 => "a helper process ended".to_string(),
        6 => "the graphics process ended".to_string(),
        other => format!("a process ended (kind {other})"),
    };
    // (Reason 1 is "unresponsive", which the kind says.)
    let why = match reason {
        Some(2) => "ended by another program",
        Some(3) => "crashed",
        Some(4) => "could not be started",
        Some(5) => "out of memory",
        Some(6) => "its profile was deleted",
        _ => "",
    };
    if !why.is_empty() {
        text += &format!(": {why}");
    }
    if let Some(code) = exit_code.filter(|_| kind != 2) {
        text += &format!(", exit code {code:#x}");
    }
    text
}

/// What to do about a failure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use]
pub enum Recovery {
    Nothing,
    /// Load the page again in the same web view.
    Reload,
    /// Close the web view and build a new one, after [`REBUILD_AFTER`].
    Rebuild,
    /// It keeps failing: close the window and say so.
    GiveUp,
}

/// The window's failures of late.
#[derive(Debug, Default)]
pub struct Crashes {
    recent: Vec<(Instant, Failure)>,
    /// When the page last didn't answer, and how many times in a row.
    hangs: Option<(Instant, u32)>,
}

impl Crashes {
    /// The window's web view failed this way.
    pub fn failed(&mut self, failure: Failure, now: Instant) -> Recovery {
        match failure {
            Failure::Passing => return Recovery::Nothing,
            Failure::Hangs => {
                let times = match self.hangs {
                    Some((last, times)) if now.duration_since(last) <= HANG_GAP => times + 1,
                    _ => 1,
                };
                self.hangs = Some((now, times));
                if times < HANGS {
                    return Recovery::Nothing;
                }
            }
            Failure::Browser | Failure::Page => {}
        }
        self.hangs = None;
        self.recent.retain(|(at, _)| now.duration_since(*at) < WITHIN);
        match self.recent.last_mut() {
            Some((at, last @ Failure::Page))
                if failure == Failure::Browser && now.duration_since(*at) < TOGETHER =>
            {
                *last = failure;
            }
            _ => self.recent.push((now, failure)),
        }
        if self.recent.len() > TRIES {
            // Opened again by hand, it starts afresh.
            *self = Self::default();
            return Recovery::GiveUp;
        }
        match failure {
            Failure::Page => Recovery::Reload,
            _ => Recovery::Rebuild,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: Duration = Duration::from_secs(1);

    #[test]
    fn each_kind_of_process_has_its_way_back() {
        let t = Instant::now();
        let first = |kind| Crashes::default().failed(Failure::of(kind), t);
        assert_eq!(first(0), Recovery::Rebuild, "browser");
        assert_eq!(first(1), Recovery::Reload, "page");
        assert_eq!(first(2), Recovery::Nothing, "it may answer again");
        // A frame, helpers, the sandbox, graphics, plug-ins, unknown, and new ones.
        for kind in 3..12 {
            assert_eq!(first(kind), Recovery::Nothing, "{kind}");
        }
    }

    #[test]
    fn processes_that_come_back_by_themselves_never_count() {
        let t = Instant::now();
        let mut c = Crashes::default();
        for n in 0..50 {
            assert_eq!(c.failed(Failure::Passing, t + n * SECOND), Recovery::Nothing);
        }
        assert_eq!(c.failed(Failure::Browser, t + 60 * SECOND), Recovery::Rebuild);
    }

    #[test]
    fn it_gives_up_at_the_fourth_failure_in_ten_minutes() {
        let t = Instant::now();
        let mut c = Crashes::default();
        assert_eq!(c.failed(Failure::Browser, t), Recovery::Rebuild);
        assert_eq!(c.failed(Failure::Page, t + 60 * SECOND), Recovery::Reload);
        assert_eq!(c.failed(Failure::Browser, t + 120 * SECOND), Recovery::Rebuild);
        assert_eq!(c.failed(Failure::Page, t + 180 * SECOND), Recovery::GiveUp);
        // Opened again by hand it starts afresh.
        assert_eq!(c.failed(Failure::Browser, t + 181 * SECOND), Recovery::Rebuild);
    }

    #[test]
    fn a_failure_now_and_then_never_ends_it() {
        let t = Instant::now();
        let mut c = Crashes::default();
        for n in 0..20 {
            assert_eq!(c.failed(Failure::Browser, t + n * 240 * SECOND), Recovery::Rebuild, "{n}");
        }
    }

    #[test]
    fn an_engine_that_fails_at_once_is_counted_each_time() {
        let t = Instant::now();
        let mut c = Crashes::default();
        let tries: Vec<_> = (0..4).map(|n| c.failed(Failure::Browser, t + n * SECOND)).collect();
        assert_eq!(tries, [Recovery::Rebuild, Recovery::Rebuild, Recovery::Rebuild, Recovery::GiveUp]);
        // A page that fails as soon as it loads, too.
        let tries: Vec<_> = (0..4).map(|n| c.failed(Failure::Page, t + n * SECOND)).collect();
        assert_eq!(tries, [Recovery::Reload, Recovery::Reload, Recovery::Reload, Recovery::GiveUp]);
    }

    #[test]
    fn a_page_that_goes_with_its_browser_is_one_failure() {
        let t = Instant::now();
        let mut c = Crashes::default();
        for n in 0..3 {
            let at = t + n * 10 * SECOND;
            assert_eq!(c.failed(Failure::Page, at), Recovery::Reload);
            assert_eq!(c.failed(Failure::Browser, at + SECOND / 10), Recovery::Rebuild);
        }
        assert_eq!(c.failed(Failure::Browser, t + 30 * SECOND), Recovery::GiveUp);
    }

    #[test]
    fn a_page_that_doesnt_answer_gets_time() {
        let t = Instant::now();
        let mut c = Crashes::default();
        assert_eq!(c.failed(Failure::Hangs, t), Recovery::Nothing);
        assert_eq!(c.failed(Failure::Hangs, t + 15 * SECOND), Recovery::Nothing);
        assert_eq!(c.failed(Failure::Hangs, t + 30 * SECOND), Recovery::Rebuild);
        // It answered in between: counted from the start.
        assert_eq!(c.failed(Failure::Hangs, t + 100 * SECOND), Recovery::Nothing);
        assert_eq!(c.failed(Failure::Hangs, t + 115 * SECOND), Recovery::Nothing);
        assert_eq!(c.failed(Failure::Hangs, t + 200 * SECOND), Recovery::Nothing);
    }

    #[test]
    fn the_log_says_what_failed() {
        assert_eq!(
            describe(1, Some(3), Some(-1073741819), "Renderer"),
            "the page's process ended: crashed, exit code 0xc0000005"
        );
        assert_eq!(describe(0, None, None, ""), "the browser process ended");
        assert_eq!(describe(0, Some(2), Some(1), ""), "the browser process ended: ended by another program, exit code 0x1");
        assert_eq!(describe(2, Some(1), Some(259), ""), "the page doesn't answer");
        assert_eq!(describe(4, Some(0), Some(5), "Audio Service"), "a helper process ended (Audio Service), exit code 0x5");
        assert_eq!(describe(9, None, None, ""), "a process ended (kind 9)");
    }
}
