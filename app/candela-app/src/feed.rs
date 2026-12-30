//! A dashboard window's pictures, apart from Windows itself: when its thread asks the
//! service for the next one, what the answer means for the window, and when it doesn't
//! ask because nobody can see it. The same rhythm as the website's page for browsers
//! (`web/js/screen-window.js`). (The window: `win/dashboard.rs`; the whole plan:
//! docs/design/dashboard-windows.md.)

use crate::api::{Link, encode_path_segment};
use crate::http::Answer;
use crate::words::Lang;
use crate::words::screen;
use serde_json::Value;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// Pictures asked for per second, at least and at most: the service goes on drawing a
/// dashboard window that asks at least every 4 seconds, 30 times a second at most.
const MIN_RATE: f64 = 2.0;
const MAX_RATE: f64 = 30.0;
/// Until the screen's settings say (the service's own default).
const DEFAULT_RATE: f64 = 10.0;
/// The screen's frame rate is read again this often.
const SETTINGS_EVERY: Duration = Duration::from_secs(15);
/// How long it waits after an answer that won't be another one soon.
const LATER: Duration = Duration::from_secs(5);
/// How long the service may have no picture before the window says so: it has none for a
/// moment, too, when it just started or draws at a new size.
const OFF_AFTER: Duration = Duration::from_secs(1);
/// How soon it asks again while the service doesn't answer: the first time, then twice
/// as long each time, up to the longest. (The app says when the service is back.)
const FIRST_RETRY: Duration = Duration::from_secs(1);
const LAST_RETRY: Duration = Duration::from_secs(10);

/// What a dashboard window says instead of a picture, or over the last one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Note {
    /// The screen is turned off, or has no dashboard.
    Off,
    /// The service has no such window any more.
    Gone,
    NotSignedIn,
    /// Another HTTP status.
    Answered(u16),
    /// The service doesn't answer: it starts again (an update), or stopped.
    Waiting,
}

impl Note {
    pub fn text(self, lang: Lang) -> String {
        screen::note(self, lang)
    }
}

/// Where the pictures come from.
pub trait Source {
    /// `GET path`; 304 while what is there still has `etag`.
    fn get(&mut self, path: &str, etag: Option<&str>) -> Result<Answer, String>;
}

impl Source for Link {
    fn get(&mut self, path: &str, etag: Option<&str>) -> Result<Answer, String> {
        Link::get(self, path, etag)
    }
}

/// Where they go.
pub trait Canvas {
    /// Its size in pixels: pictures are made to fit it.
    fn size(&self) -> (u32, u32);
    /// Shows a picture (a JPEG) in place of the last one. One it can't read leaves the
    /// last one there.
    fn show(&mut self, jpeg: &[u8]) -> Result<(), String>;
    /// Says `note`, or nothing any more.
    fn say(&mut self, note: Option<Note>);
    /// Takes the picture away.
    fn clear(&mut self);
}

/// When to ask again.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Next {
    /// This long after the last time was due: the screen's frame rate.
    Frame(Duration),
    /// This long from now.
    Pause(Duration),
}

/// One window's pictures: a turn asks for the next one.
pub struct Feed {
    picture: String,
    settings: String,
    rate: f64,
    /// When the settings were read last.
    settings_at: Option<Instant>,
    /// The picture on show, and the window's size it was made for.
    etag: Option<String>,
    size: (u32, u32),
    /// Since when the service has had no picture.
    off_since: Option<Instant>,
    /// How many times in a row the service didn't answer.
    fails: u32,
    /// What went wrong last, for the log.
    trouble: Option<String>,
}

impl Feed {
    pub fn new(screen: &str) -> Self {
        let settings = format!("/api/lcds/{}", encode_path_segment(screen));
        Self {
            picture: format!("{settings}/preview"),
            settings,
            rate: DEFAULT_RATE,
            settings_at: None,
            etag: None,
            size: (0, 0),
            off_since: None,
            fails: 0,
            trouble: None,
        }
    }

    /// Asks for the picture and has `canvas` show what came of it.
    pub fn turn(&mut self, source: &mut dyn Source, canvas: &mut dyn Canvas, now: Instant) -> Next {
        let size = canvas.size();
        if size != self.size {
            // The picture on show was made for another size: the same one again.
            self.etag = None;
            self.size = size;
        }
        let answer = match source.get(&self.picture, self.etag.as_deref()) {
            Ok(answer) => answer,
            Err(e) => {
                // The last picture stays.
                canvas.say(Some(Note::Waiting));
                let wait = LAST_RETRY.min(FIRST_RETRY * 2u32.saturating_pow(self.fails.min(8)));
                self.fails += 1;
                self.off_since = None;
                self.trouble = Some(e);
                return Next::Pause(wait);
            }
        };
        self.fails = 0;
        self.trouble = None;
        if answer.status == 204 {
            self.etag = None;
            if now.duration_since(*self.off_since.get_or_insert(now)) < OFF_AFTER {
                return self.frame();
            }
        } else {
            self.off_since = None;
        }
        let (note, stays) = match answer.status {
            200 => {
                // One that can't be shown is asked for again.
                self.etag = match canvas.show(&answer.body) {
                    Ok(()) => answer.etag,
                    Err(e) => {
                        self.trouble = Some(format!("a picture that can't be read: {e}"));
                        None
                    }
                };
                (None, true)
            }
            304 => (None, true),
            204 => (Some(Note::Off), false),
            404 => (Some(Note::Gone), false),
            401 => (Some(Note::NotSignedIn), false),
            status => (Some(Note::Answered(status)), true),
        };
        if !stays {
            canvas.clear();
            self.etag = None;
        }
        canvas.say(note);
        if note.is_some_and(|n| n != Note::Off) {
            return Next::Pause(LATER);
        }
        if self.settings_at.is_none_or(|at| now.duration_since(at) >= SETTINGS_EVERY) {
            self.settings_at = Some(now);
            // (Otherwise the pictures say what is wrong.)
            if let Ok(answer) = source.get(&self.settings, None)
                && answer.status == 200
            {
                self.rate = rate(&answer.body);
            }
        }
        self.frame()
    }

    fn frame(&self) -> Next {
        Next::Frame(Duration::from_secs_f64(1.0 / self.rate))
    }

    /// What went wrong at the last turn, once.
    pub fn trouble(&mut self) -> Option<String> {
        self.trouble.take()
    }
}

/// The frame rate in a screen's description (`GET /api/lcds/{id}`).
fn rate(screen: &[u8]) -> f64 {
    let v: Value = serde_json::from_slice(screen).unwrap_or(Value::Null);
    ["/settings/fps", "/capabilities/live/default_fps"]
        .iter()
        .find_map(|p| v.pointer(p)?.as_f64())
        .unwrap_or(DEFAULT_RATE)
        .clamp(MIN_RATE, MAX_RATE)
}

/// Keeps the frame rate although each wait is only roughly as long as asked for
/// (Windows' goes by steps of 16 ms: 30 pictures a second would become 21).
pub struct Pace {
    due: Instant,
}

impl Pace {
    pub fn new(now: Instant) -> Self {
        Self { due: now }
    }

    /// How long to wait at `now`. Times that were missed aren't made up for.
    pub fn wait(&mut self, next: Next, now: Instant) -> Duration {
        self.due = match next {
            Next::Frame(every) => (self.due + every).max(now),
            Next::Pause(pause) => now + pause,
        };
        self.due - now
    }
}

/// Between a window and its thread: whether somebody can see the window, and when it
/// ends.
#[derive(Default)]
pub struct Gate {
    state: Mutex<State>,
    changed: Condvar,
}

#[derive(Default)]
struct State {
    ended: bool,
    minimised: bool,
    /// Nobody sees any window ([`Away`]).
    away: bool,
    /// Don't wait any longer: something changed.
    now: bool,
}

impl State {
    fn shut(&self) -> bool {
        self.minimised || self.away
    }
}

impl Gate {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn change(&self, how: impl FnOnce(&mut State)) {
        let mut state = self.state();
        how(&mut state);
        state.now = true;
        self.changed.notify_all();
    }

    /// The window is closed: its thread ends.
    pub fn end(&self) {
        self.change(|s| s.ended = true);
    }

    pub fn minimised(&self, is: bool) {
        self.change(|s| s.minimised = is);
    }

    pub fn away(&self, is: bool) {
        self.change(|s| s.away = is);
    }

    /// The thread asks at once: the window has another size, or the service is back.
    pub fn now(&self) {
        self.change(|_| {});
    }

    /// Waits as long as nobody can see the window; `false` when it was closed.
    pub fn open(&self) -> bool {
        let mut state = self.state();
        while state.shut() && !state.ended {
            state = self.changed.wait(state).unwrap_or_else(PoisonError::into_inner);
        }
        state.now = false;
        !state.ended
    }

    /// Waits for `time`, or until something changes; `true` when it did.
    pub fn rest(&self, time: Duration) -> bool {
        let state = self.state();
        let (state, _) = self
            .changed
            .wait_timeout_while(state, time, |s| !s.now)
            .unwrap_or_else(PoisonError::into_inner);
        state.now
    }
}

/// Why nobody sees any dashboard window, as Windows tells it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Away {
    pub locked: bool,
    /// Another Windows account has the screen.
    pub elsewhere: bool,
    pub displays_off: bool,
}

impl Away {
    pub fn any(self) -> bool {
        self.locked || self.elsewhere || self.displays_off
    }

    /// What `WM_WTSSESSION_CHANGE` says (its `WTS_…` number).
    pub fn session(&mut self, change: u32) {
        match change {
            // Connected, at the PC or remotely; disconnected.
            1 | 3 => self.elsewhere = false,
            2 | 4 => self.elsewhere = true,
            7 => self.locked = true,
            8 => self.locked = false,
            _ => {}
        }
    }

    /// The displays' state: off, on or dimmed (`GUID_SESSION_DISPLAY_STATUS`).
    pub fn displays(&mut self, state: u32) {
        self.displays_off = state == 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use std::sync::Arc;

    /// Answers from a list; an empty list is a service that doesn't answer.
    #[derive(Default)]
    struct Script {
        answers: VecDeque<Answer>,
        fps: Option<f64>,
        /// The pictures asked for, with the `ETag` sent; and how often the settings.
        asked: Vec<Option<String>>,
        settings: usize,
    }

    impl Script {
        fn then(mut self, status: u16, etag: Option<&str>) -> Self {
            self.answers.push_back(Answer { status, etag: etag.map(str::to_string), body: b"jpeg".to_vec() });
            self
        }
    }

    impl Source for Script {
        fn get(&mut self, path: &str, etag: Option<&str>) -> Result<Answer, String> {
            if path == "/api/lcds/window%3A1" {
                self.settings += 1;
                let body = serde_json::json!({ "name": "Side panel", "settings": { "fps": self.fps },
                                               "capabilities": { "live": { "default_fps": 20.0 } } });
                return Ok(Answer { status: 200, etag: None, body: body.to_string().into_bytes() });
            }
            assert_eq!(path, "/api/lcds/window%3A1/preview");
            self.asked.push(etag.map(str::to_string));
            self.answers.pop_front().ok_or_else(|| "nobody there".to_string())
        }
    }

    /// Notes what a window would show.
    struct Window {
        size: (u32, u32),
        picture: bool,
        shown: usize,
        note: Option<Note>,
        broken: bool,
    }

    impl Default for Window {
        fn default() -> Self {
            Self { size: (1920, 480), picture: false, shown: 0, note: None, broken: false }
        }
    }

    impl Canvas for Window {
        fn size(&self) -> (u32, u32) {
            self.size
        }

        fn show(&mut self, jpeg: &[u8]) -> Result<(), String> {
            assert_eq!(jpeg, b"jpeg");
            if self.broken {
                return Err("not a picture".into());
            }
            self.picture = true;
            self.shown += 1;
            Ok(())
        }

        fn say(&mut self, note: Option<Note>) {
            self.note = note;
        }

        fn clear(&mut self) {
            self.picture = false;
        }
    }

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn an_unchanged_picture_comes_once() {
        let (mut feed, mut window, now) = (Feed::new("window:1"), Window::default(), Instant::now());
        let mut service = Script::default().then(200, Some("\"1\"")).then(304, Some("\"1\"")).then(200, Some("\"2\"")).then(304, None);
        for _ in 0..4 {
            assert_eq!(feed.turn(&mut service, &mut window, now), Next::Frame(ms(50)), "the screen's own default rate");
            assert_eq!((window.picture, window.note), (true, None));
        }
        assert_eq!(window.shown, 2);
        let one = Some("\"1\"".to_string());
        assert_eq!(service.asked, [None, one.clone(), one, Some("\"2\"".to_string())]);
        assert_eq!(feed.trouble(), None);
    }

    #[test]
    fn a_window_of_another_size_gets_the_same_picture_again() {
        let (mut feed, mut window, now) = (Feed::new("window:1"), Window::default(), Instant::now());
        let mut service = Script::default().then(200, Some("\"1\"")).then(200, Some("\"1\"")).then(304, None);
        feed.turn(&mut service, &mut window, now);
        window.size = (1280, 320);
        feed.turn(&mut service, &mut window, now);
        feed.turn(&mut service, &mut window, now);
        assert_eq!(service.asked, [None, None, Some("\"1\"".to_string())]);
        assert_eq!(window.shown, 2);
    }

    #[test]
    fn a_picture_that_cant_be_read_is_asked_for_again() {
        let (mut feed, mut window, now) = (Feed::new("window:1"), Window::default(), Instant::now());
        let mut service = Script::default().then(200, Some("\"1\"")).then(200, Some("\"2\"")).then(200, Some("\"2\""));
        feed.turn(&mut service, &mut window, now);
        window.broken = true;
        assert!(matches!(feed.turn(&mut service, &mut window, now), Next::Frame(_)));
        assert!(window.picture, "the last one stays");
        assert!(feed.trouble().unwrap().contains("not a picture"));
        window.broken = false;
        feed.turn(&mut service, &mut window, now);
        assert_eq!(service.asked, [None, Some("\"1\"".to_string()), None]);
        assert_eq!((window.shown, feed.trouble()), (2, None));
    }

    #[test]
    fn the_window_says_why_there_is_no_picture() {
        for (status, note, stays, next) in [
            (404, Note::Gone, false, Next::Pause(LATER)),
            (401, Note::NotSignedIn, false, Next::Pause(LATER)),
            (500, Note::Answered(500), true, Next::Pause(LATER)),
        ] {
            let (mut feed, mut window, now) = (Feed::new("window:1"), Window::default(), Instant::now());
            let mut service = Script::default().then(200, Some("\"1\"")).then(status, None).then(200, Some("\"1\""));
            feed.turn(&mut service, &mut window, now);
            assert_eq!(feed.turn(&mut service, &mut window, now), next, "{status}");
            assert_eq!((window.note, window.picture), (Some(note), stays), "{status}");
            // A picture that was taken away has to come again, unchanged or not.
            feed.turn(&mut service, &mut window, now);
            assert_eq!((window.note, window.picture), (None, true), "{status}");
            assert_eq!(service.asked[2].is_some(), stays, "{status}");
        }
    }

    #[test]
    fn a_screen_turned_off_shows_nothing_after_a_moment() {
        let (mut feed, mut window, start) = (Feed::new("window:1"), Window::default(), Instant::now());
        let mut service = Script::default().then(200, Some("\"1\""));
        for _ in 0..4 {
            service = service.then(204, None);
        }
        // Just started, or drawn at a new size: no picture yet, and the next one comes
        // whatever its number.
        service = service.then(200, Some("\"1\"")).then(204, None);
        let turns = [
            (0, true, None),
            (50, true, None),
            (900, true, None),
            // Turned off: asked at the usual rate, so it is back at once.
            (1050, false, Some(Note::Off)),
            (1100, false, Some(Note::Off)),
            (1150, true, None),
            (1200, true, None),
        ];
        for (at, picture, note) in turns {
            assert_eq!(feed.turn(&mut service, &mut window, start + ms(at)), Next::Frame(ms(50)), "{at}");
            assert_eq!((window.picture, window.note), (picture, note), "{at}");
        }
        assert_eq!(service.asked[1..], [Some("\"1\"".to_string()), None, None, None, None, Some("\"1\"".to_string())]);
    }

    #[test]
    fn it_waits_longer_and_longer_for_a_service_that_doesnt_answer() {
        let (mut feed, mut window, now) = (Feed::new("window:1"), Window::default(), Instant::now());
        let mut service = Script::default().then(200, Some("\"1\""));
        feed.turn(&mut service, &mut window, now);
        let waits: Vec<Next> = (0..6).map(|_| feed.turn(&mut service, &mut window, now)).collect();
        assert_eq!(waits, [1, 2, 4, 8, 10, 10].map(|s| Next::Pause(Duration::from_secs(s))));
        assert_eq!((window.note, window.picture), (Some(Note::Waiting), true), "over the last picture");
        assert_eq!(feed.trouble().as_deref(), Some("nobody there"));
        // Back, with other pictures under the same numbers or not: shown at once.
        service = service.then(200, Some("\"1\""));
        assert_eq!(feed.turn(&mut service, &mut window, now), Next::Frame(ms(50)));
        assert_eq!(window.note, None);
        // The next time it starts with a short wait again.
        assert_eq!(feed.turn(&mut service, &mut window, now), Next::Pause(FIRST_RETRY));
    }

    #[test]
    fn the_frame_rate_is_the_screens() {
        let mut service = Script { fps: Some(30.0), ..Script::default() };
        for _ in 0..4 {
            service = service.then(304, None);
        }
        let (mut feed, mut window, now) = (Feed::new("window:1"), Window::default(), Instant::now());
        assert_eq!(feed.turn(&mut service, &mut window, now), Next::Frame(Duration::from_secs_f64(1.0 / 30.0)));
        service.fps = Some(12.5);
        assert_ne!(feed.turn(&mut service, &mut window, now + ms(14_000)), Next::Frame(ms(80)), "not read each time");
        assert_eq!(feed.turn(&mut service, &mut window, now + ms(15_000)), Next::Frame(ms(80)));
        assert_eq!(service.settings, 2);
        // Never so slow that the service stops drawing, nor faster than it draws.
        let of = |fps: Value| rate(serde_json::json!({ "settings": { "fps": fps } }).to_string().as_bytes());
        assert_eq!([0.2.into(), 5.into(), 240.into(), Value::Null].map(of), [2.0, 5.0, 30.0, 10.0]);
        assert_eq!(rate(b"no JSON"), 10.0);
    }

    #[test]
    fn the_pace_holds_although_waits_are_rough() {
        let start = Instant::now();
        let mut pace = Pace::new(start);
        let every = Duration::from_secs_f64(1.0 / 30.0);
        // Each wait ends at the next of Windows' steps of 15.6 ms.
        let step = 0.015625;
        let mut now = start;
        for _ in 0..300 {
            let until = (now + pace.wait(Next::Frame(every), now)).duration_since(start).as_secs_f64();
            now = start + Duration::from_secs_f64((until / step).ceil() * step);
        }
        let took = now.duration_since(start).as_secs_f64();
        assert!((9.9..10.1).contains(&took), "300 pictures in {took} s");
        // Behind by several (a picture that took long): no burst after it.
        now += Duration::from_secs(1);
        assert_eq!(pace.wait(Next::Frame(every), now), Duration::ZERO);
        assert_eq!(pace.wait(Next::Frame(every), now), every);
        assert_eq!(pace.wait(Next::Pause(LATER), now), LATER);
    }

    #[test]
    fn the_thread_sleeps_while_nobody_can_see_the_window() {
        let gate = Arc::new(Gate::default());
        assert!(gate.open());
        assert!(!gate.rest(ms(1)), "nothing changed");
        gate.minimised(true);
        assert!(gate.rest(Duration::from_secs(60)), "a wait ends early");
        gate.away(true);
        let (tx, rx) = std::sync::mpsc::channel();
        let g = Arc::clone(&gate);
        let thread = std::thread::spawn(move || {
            while g.open() {
                tx.send(()).unwrap();
                g.rest(Duration::from_secs(60));
            }
        });
        assert!(rx.recv_timeout(ms(50)).is_err());
        // Both have to be over.
        gate.minimised(false);
        assert!(rx.recv_timeout(ms(50)).is_err());
        gate.away(false);
        rx.recv_timeout(Duration::from_secs(30)).unwrap();
        gate.now();
        rx.recv_timeout(Duration::from_secs(30)).unwrap();
        // Closed while it can't be seen, too.
        gate.away(true);
        gate.end();
        thread.join().unwrap();
    }

    #[test]
    fn nobody_sees_it_while_locked_or_with_the_displays_off() {
        let mut away = Away::default();
        assert!(!away.any());
        // Locked, then another account's turn, then back at the lock screen.
        for (change, any) in [(7, true), (2, true), (1, true), (8, false), (4, true), (3, false), (5, false)] {
            away.session(change);
            assert_eq!(away.any(), any, "{change}");
        }
        // Dimmed displays still show something.
        for (state, any) in [(0, true), (1, false), (2, false)] {
            away.displays(state);
            assert_eq!(away.any(), any, "{state}");
        }
    }
}
