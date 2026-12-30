//! What becomes of the main window's web view: its browser engine is built when
//! the window is looked at, rests while the window is minimised or closed, and is
//! closed after ten minutes of that, which frees its memory. An engine that failed
//! is built again, now or when the window is next looked at (`crash.rs`). Only the
//! decisions are here, as plain state; `win/app.rs` does what they say.

use std::time::{Duration, Instant};

/// A window nobody sees gives its browser engine up after this long; opening it
/// again takes a moment longer then.
const FREE_AFTER: Duration = Duration::from_secs(10 * 60);
/// How long the page may take to say what it holds before it counts as holding
/// nothing.
const ANSWER_WITHIN: Duration = Duration::from_secs(10);

/// Asks the website what closing it would lose (`js/app-window.js`; a website
/// without it holds nothing).
pub const HOLDS_SCRIPT: &str = "typeof candelaHolds === 'function' ? candelaHolds() : ''";

/// How the window is to the person at the PC.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seen {
    Open,
    /// In the taskbar: they expect it as they left it.
    Minimised,
    /// Closed to the tray icon.
    Closed,
}

impl Seen {
    /// From what Windows says; a window hidden while it was minimised is closed.
    pub fn of(visible: bool, minimised: bool) -> Self {
        match (visible, minimised) {
            (false, _) => Self::Closed,
            (true, true) => Self::Minimised,
            (true, false) => Self::Open,
        }
    }
}

/// What the page would lose with its web view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Holds {
    Nothing,
    /// An open dialog (an import, a question).
    Dialog,
    /// Changes that aren't saved.
    Unsaved,
}

impl Holds {
    /// The page's answer to [`HOLDS_SCRIPT`], as the JSON the web view gives.
    pub fn read(json: &str) -> Self {
        match json.trim().trim_matches('"') {
            "unsaved" => Self::Unsaved,
            "dialog" => Self::Dialog,
            _ => Self::Nothing,
        }
    }
}

/// What to do about the web view now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use]
pub enum Do {
    Nothing,
    /// Build it (see [`View::start_build`]).
    Build,
    /// It is looked at again: awake, with the memory it likes.
    Wake,
    /// Nobody sees it: asleep, with little memory.
    Rest,
    /// Ask the page what it holds (see [`View::answered`]).
    Ask,
    /// Close the web view; the window stays in the taskbar.
    FreeView,
    /// Close the web view and its window.
    FreeWindow,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Engine {
    None,
    /// [`Do::Build`] was said and hasn't been done yet.
    Wanted,
    There,
    /// It failed, and is built again then.
    Failed(Instant),
}

/// The main window's web view, from the window's first showing to its end.
#[derive(Debug)]
pub struct View {
    seen: Seen,
    engine: Engine,
    /// Since when nobody has seen the window, or since its page last said that it
    /// holds something.
    unseen_since: Option<Instant>,
    /// When the page was asked what it holds.
    asked: Option<Instant>,
}

impl View {
    /// For a new window, which hasn't been shown yet.
    pub fn new() -> Self {
        Self {
            seen: Seen::Closed,
            engine: Engine::None,
            unseen_since: None,
            asked: None,
        }
    }

    /// The window is `seen` this way now. May be said again and again: only a
    /// change does something.
    pub fn look(&mut self, seen: Seen, now: Instant) -> Do {
        let was = std::mem::replace(&mut self.seen, seen);
        if seen == Seen::Open {
            self.unseen_since = None;
            self.asked = None;
            return match self.engine {
                Engine::None => {
                    self.engine = Engine::Wanted;
                    Do::Build
                }
                Engine::There if was != Seen::Open => Do::Wake,
                _ => Do::Nothing,
            };
        }
        // Closing a minimised window doesn't start its ten minutes again.
        self.unseen_since.get_or_insert(now);
        if let Engine::Failed(_) = self.engine {
            // Built again when someone looks.
            self.engine = Engine::None;
        }
        match self.engine {
            Engine::There if was == Seen::Open => Do::Rest,
            // Closed while minimised, after its web view went: nothing left to keep.
            Engine::None if seen == Seen::Closed && was != Seen::Closed => Do::FreeWindow,
            _ => Do::Nothing,
        }
    }

    /// The web view is about to be built: `false` when nobody asked for it, or the
    /// window isn't open any more (it is built when it is).
    pub fn start_build(&mut self) -> bool {
        if self.engine != Engine::Wanted {
            return false;
        }
        if self.seen != Seen::Open {
            self.engine = Engine::None;
            return false;
        }
        true
    }

    /// The web view is there.
    pub fn built(&mut self) {
        self.engine = Engine::There;
    }

    pub fn is_open(&self) -> bool {
        self.seen == Seen::Open
    }

    /// The open window's web view failed, or could not be built: it is built again
    /// `at` that time.
    pub fn build_again(&mut self, at: Instant) {
        self.engine = Engine::Failed(at);
    }

    /// When [`View::due`] has something to say.
    pub fn due_at(&self) -> Option<Instant> {
        if let Engine::Failed(at) = self.engine {
            return Some(at);
        }
        let since = self.unseen_since?;
        if let Some(asked) = self.asked {
            return Some(asked + ANSWER_WITHIN);
        }
        // A minimised window without its web view just waits in the taskbar.
        (self.engine != Engine::None || self.seen == Seen::Closed).then_some(since + FREE_AFTER)
    }

    /// What the time asks for. `website`: the web view shows the website, which can
    /// say what it holds, not the app's "starting" page.
    pub fn due(&mut self, website: bool, now: Instant) -> Do {
        if self.due_at().is_none_or(|at| now < at) {
            return Do::Nothing;
        }
        if let Engine::Failed(_) = self.engine {
            self.engine = Engine::Wanted;
            return Do::Build;
        }
        if website && self.asked.is_none() && self.engine == Engine::There {
            self.asked = Some(now);
            return Do::Ask;
        }
        self.free()
    }

    /// The page said what it holds. Unsaved changes keep it; an open dialog does
    /// too in a minimised window. It is asked again ten minutes later.
    pub fn answered(&mut self, holds: Holds, now: Instant) -> Do {
        if self.asked.take().is_none() {
            // Too late, or the window is open again.
            return Do::Nothing;
        }
        if holds == Holds::Unsaved || (holds == Holds::Dialog && self.seen == Seen::Minimised) {
            self.unseen_since = Some(now);
            return Do::Nothing;
        }
        self.free()
    }

    /// Nobody needs the web view of a window that isn't open: its time is up, or it
    /// failed.
    pub fn free(&mut self) -> Do {
        self.engine = Engine::None;
        self.asked = None;
        match self.seen {
            Seen::Closed => Do::FreeWindow,
            _ => Do::FreeView,
        }
    }
}

/// What a web view shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shows {
    /// Just the window's colour: it is new.
    Nothing,
    /// The app's own page: "Starting Candela…", or why the service didn't start.
    Starting,
    Website,
}

/// What a web view without the website should show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Load {
    /// The website, straight away. A page that isn't signed in after all says so
    /// (`sign-in`), and the app signs it in.
    Website,
    /// The website, once there is a ticket to sign it in with.
    SignIn,
    /// "Starting Candela…"
    Starting,
    /// Why the service didn't start.
    Failed,
}

/// `ready`: the service answers. `signed_in`: the web view's cookie for it held last
/// time. `failed`: the service could not be started.
pub fn load(ready: bool, signed_in: bool, failed: bool) -> Load {
    match (ready, signed_in, failed) {
        (true, true, _) => Load::Website,
        (true, false, _) => Load::SignIn,
        (false, _, true) => Load::Failed,
        (false, _, false) => Load::Starting,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: Duration = Duration::from_secs(1);
    const MINUTE: Duration = Duration::from_secs(60);

    /// A window that is open with its web view.
    fn open(now: Instant) -> View {
        let mut v = View::new();
        assert_eq!(v.look(Seen::Open, now), Do::Build);
        assert!(v.start_build());
        v.built();
        v
    }

    #[test]
    fn a_hidden_window_is_closed_whether_minimised_or_not() {
        assert_eq!(Seen::of(true, false), Seen::Open);
        assert_eq!(Seen::of(true, true), Seen::Minimised);
        assert_eq!(Seen::of(false, false), Seen::Closed);
        assert_eq!(Seen::of(false, true), Seen::Closed);
    }

    #[test]
    fn an_open_window_keeps_its_web_view() {
        let t = Instant::now();
        let mut v = open(t);
        assert_eq!(v.due_at(), None);
        assert_eq!(v.due(true, t + 600 * MINUTE), Do::Nothing);
        // Moving and sizing it says "open" again each time.
        assert_eq!(v.look(Seen::Open, t), Do::Nothing);
    }

    #[test]
    fn minimised_it_rests_then_frees_the_view_and_builds_it_again() {
        let t = Instant::now();
        let mut v = open(t);
        assert_eq!(v.look(Seen::Minimised, t), Do::Rest);
        assert_eq!(v.look(Seen::Minimised, t + MINUTE), Do::Nothing);
        assert_eq!(v.due_at(), Some(t + 10 * MINUTE));
        assert_eq!(v.due(true, t + 9 * MINUTE), Do::Nothing);
        assert_eq!(v.due(true, t + 10 * MINUTE), Do::Ask);
        assert_eq!(v.answered(Holds::Nothing, t + 10 * MINUTE), Do::FreeView);
        // The window waits in the taskbar, without a timer.
        assert_eq!(v.due_at(), None);
        assert_eq!(v.look(Seen::Minimised, t + 11 * MINUTE), Do::Nothing);
        assert_eq!(v.look(Seen::Open, t + 60 * MINUTE), Do::Build);
        assert!(v.start_build());
        v.built();
        assert_eq!(v.due_at(), None);
    }

    #[test]
    fn restored_in_time_it_just_wakes() {
        let t = Instant::now();
        let mut v = open(t);
        assert_eq!(v.look(Seen::Minimised, t), Do::Rest);
        assert_eq!(v.look(Seen::Open, t + 9 * MINUTE), Do::Wake);
        assert_eq!(v.due_at(), None);
        // The ten minutes start afresh.
        assert_eq!(v.look(Seen::Closed, t + 9 * MINUTE), Do::Rest);
        assert_eq!(v.due_at(), Some(t + 19 * MINUTE));
    }

    #[test]
    fn closed_it_frees_the_window_too() {
        let t = Instant::now();
        let mut v = open(t);
        assert_eq!(v.look(Seen::Closed, t), Do::Rest);
        assert_eq!(v.due(true, t + 10 * MINUTE), Do::Ask);
        assert_eq!(v.answered(Holds::Nothing, t + 10 * MINUTE), Do::FreeWindow);
    }

    #[test]
    fn closing_a_minimised_window_goes_on_with_its_time() {
        let t = Instant::now();
        let mut v = open(t);
        assert_eq!(v.look(Seen::Minimised, t), Do::Rest);
        assert_eq!(v.look(Seen::Closed, t + 6 * MINUTE), Do::Nothing);
        assert_eq!(v.due_at(), Some(t + 10 * MINUTE));
        // Its web view gone already: the window goes at once.
        let mut v = open(t);
        assert_eq!(v.look(Seen::Minimised, t), Do::Rest);
        assert_eq!(v.due(false, t + 10 * MINUTE), Do::FreeView);
        assert_eq!(v.look(Seen::Closed, t + 11 * MINUTE), Do::FreeWindow);
    }

    #[test]
    fn unsaved_changes_keep_the_page_and_a_dialog_only_while_minimised() {
        let t = Instant::now();
        let at = t + 10 * MINUTE;
        for (seen, holds, kept) in [
            (Seen::Minimised, Holds::Unsaved, true),
            (Seen::Closed, Holds::Unsaved, true),
            (Seen::Minimised, Holds::Dialog, true),
            (Seen::Closed, Holds::Dialog, false),
        ] {
            let mut v = open(t);
            assert_eq!(v.look(seen, t), Do::Rest);
            assert_eq!(v.due(true, at), Do::Ask);
            let step = v.answered(holds, at);
            assert_eq!(step == Do::Nothing, kept, "{seen:?} {holds:?}");
            if kept {
                // Asked again after another ten minutes, and saved by then.
                assert_eq!(v.due(true, at + 9 * MINUTE), Do::Nothing);
                assert_eq!(v.due(true, at + 10 * MINUTE), Do::Ask);
                assert_ne!(v.answered(Holds::Nothing, at + 10 * MINUTE), Do::Nothing);
            }
        }
    }

    #[test]
    fn a_page_that_doesnt_answer_holds_nothing() {
        let t = Instant::now();
        let mut v = open(t);
        assert_eq!(v.look(Seen::Minimised, t), Do::Rest);
        let asked = t + 10 * MINUTE;
        assert_eq!(v.due(true, asked), Do::Ask);
        assert_eq!(v.due_at(), Some(asked + ANSWER_WITHIN));
        assert_eq!(v.due(true, asked), Do::Nothing, "asked once");
        assert_eq!(v.due(true, asked + ANSWER_WITHIN), Do::FreeView);
        // Its late answer changes nothing.
        assert_eq!(v.answered(Holds::Unsaved, asked + MINUTE), Do::Nothing);
    }

    #[test]
    fn opened_while_the_page_is_asked_it_stays() {
        let t = Instant::now();
        let mut v = open(t);
        assert_eq!(v.look(Seen::Minimised, t), Do::Rest);
        assert_eq!(v.due(true, t + 10 * MINUTE), Do::Ask);
        assert_eq!(v.look(Seen::Open, t + 10 * MINUTE), Do::Wake);
        assert_eq!(v.answered(Holds::Nothing, t + 10 * MINUTE), Do::Nothing);
        assert_eq!(v.due_at(), None);
    }

    #[test]
    fn the_starting_page_isnt_asked() {
        let t = Instant::now();
        let mut v = open(t);
        assert_eq!(v.look(Seen::Closed, t), Do::Rest);
        assert_eq!(v.due(false, t + 10 * MINUTE), Do::FreeWindow);
    }

    #[test]
    fn it_isnt_built_for_a_window_nobody_looks_at() {
        let t = Instant::now();
        let mut v = View::new();
        assert!(!v.start_build(), "not asked for");
        assert_eq!(v.look(Seen::Open, t), Do::Build);
        assert_eq!(v.look(Seen::Open, t), Do::Nothing, "asked for once");
        // Minimised again before the build began: built when it is opened.
        assert_eq!(v.look(Seen::Minimised, t), Do::Nothing);
        assert!(!v.start_build());
        assert_eq!(v.due_at(), None);
        assert_eq!(v.look(Seen::Open, t), Do::Build);
        // Minimised while it was being built (Windows' news comes after it).
        assert!(v.start_build());
        v.built();
        assert_eq!(v.look(Seen::Minimised, t), Do::Rest);
    }

    #[test]
    fn a_failed_view_is_built_again_after_a_moment() {
        let t = Instant::now();
        let mut v = open(t);
        v.build_again(t + SECOND);
        assert_eq!(v.due_at(), Some(t + SECOND));
        assert_eq!(v.look(Seen::Open, t), Do::Nothing, "not before");
        assert_eq!(v.due(true, t), Do::Nothing);
        assert_eq!(v.due(true, t + SECOND), Do::Build);
        assert_eq!(v.due(true, t + SECOND), Do::Nothing, "asked for once");
        assert!(v.start_build());
        // It can't be built: once more, later.
        v.build_again(t + 2 * SECOND);
        assert_eq!(v.due(true, t + 2 * SECOND), Do::Build);
        assert!(v.start_build());
        v.built();
        assert_eq!(v.due_at(), None);
    }

    #[test]
    fn a_failed_view_nobody_looks_at_waits_for_them() {
        let t = Instant::now();
        // It failed while the window was minimised.
        let mut v = open(t);
        assert_eq!(v.look(Seen::Minimised, t), Do::Rest);
        assert!(!v.is_open());
        assert_eq!(v.free(), Do::FreeView);
        assert_eq!(v.due_at(), None);
        assert_eq!(v.look(Seen::Open, t + MINUTE), Do::Build);
        // While it was closed.
        let mut v = open(t);
        assert_eq!(v.look(Seen::Closed, t), Do::Rest);
        assert_eq!(v.free(), Do::FreeWindow);
        // Minimised, or closed, before it was built again.
        let mut v = open(t);
        v.build_again(t + SECOND);
        assert_eq!(v.look(Seen::Minimised, t), Do::Nothing);
        assert_eq!(v.due_at(), None);
        assert_eq!(v.look(Seen::Open, t + MINUTE), Do::Build);
        v.build_again(t + 2 * MINUTE);
        assert_eq!(v.look(Seen::Closed, t + MINUTE), Do::FreeWindow);
    }

    #[test]
    fn the_pages_answer_is_read() {
        assert_eq!(Holds::read("\"unsaved\""), Holds::Unsaved);
        assert_eq!(Holds::read("\"dialog\""), Holds::Dialog);
        for none in ["\"\"", "null", "", "\"later\""] {
            assert_eq!(Holds::read(none), Holds::Nothing);
        }
    }

    #[test]
    fn what_to_load() {
        assert_eq!(load(true, true, false), Load::Website);
        assert_eq!(load(true, false, false), Load::SignIn);
        assert_eq!(load(true, false, true), Load::SignIn, "it answers after all");
        // The cookie is no help while nothing answers.
        for signed_in in [false, true] {
            assert_eq!(load(false, signed_in, true), Load::Failed);
            assert_eq!(load(false, signed_in, false), Load::Starting);
        }
    }
}
