//! The media session playing now: whatever the media keys control (a music app, a
//! browser tab playing a video). On Windows the watcher reads its title, artist,
//! cover and whether it plays from the system media transport controls
//! (`GlobalSystemMediaTransportControlsSessionManager`), and Windows tells it about
//! every change: it sleeps until then, nothing is polled. Elsewhere there is no
//! backend yet and no thread starts.
//!
//! Quick control does what the media keys do ([`media_command`]).

#[cfg(windows)]
mod gsmtc;

use serde::Serialize;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// While nothing changes, what plays is handed out again this often, so values
/// read from it never count as stale.
pub const KEEP_FRESH: Duration = Duration::from_secs(5);

/// Why [`Shared::wait`] returned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Wake {
    Stop,
    Changed,
    Timeout,
}

/// What plays now. All empty (and not playing) when no app has a media session.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct NowPlaying {
    pub title: String,
    pub artist: String,
    pub playing: bool,
    /// The app, as Windows names it (`Spotify.exe`, `MSEdge`); empty when unknown.
    pub app: String,
    /// The cover (album art), when the app gives one. A picture, so not in the
    /// API's JSON.
    #[serde(skip)]
    pub art: Option<Arc<CoverArt>>,
}

/// The cover of what plays.
#[derive(Clone, PartialEq, Eq)]
pub enum CoverArt {
    /// A picture file (PNG or JPEG) as the app hands it out, at most [`MAX_ART`]
    /// bytes.
    Encoded(Vec<u8>),
    /// RGBA pixels, row by row (the demo's made-up covers).
    Rgba { width: u32, height: u32, rgba: Vec<u8> },
}

/// The longest title, artist or app name kept, in characters. They come from
/// whatever app has a media session, go to every page and screen that shows
/// them, and nothing shows more than a line or two.
#[cfg_attr(not(windows), allow(dead_code))]
pub const MAX_TEXT: usize = 256;

/// `text` as it is kept: at most [`MAX_TEXT`] characters, without control
/// characters.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn text(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).take(MAX_TEXT).collect()
}

/// The largest cover read from an app.
pub const MAX_ART: usize = 4 << 20;

impl std::fmt::Debug for CoverArt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Encoded(b) => write!(f, "CoverArt({} bytes)", b.len()),
            Self::Rgba { width, height, .. } => write!(f, "CoverArt({width}x{height})"),
        }
    }
}

/// What a media key does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaCommand {
    PlayPause,
    Next,
    Previous,
}

/// What [`media_command`] says while no app has a media session, and when the one that
/// has it can't do what was asked (a web page without a next song).
pub const NOTHING_PLAYS: &str = "No program is playing anything";
pub const NOT_TAKEN: &str = "The program that plays can't do that now";

/// Asks the app whose media session is current (the one the media keys control)
/// to do `command`. Blocking: the app answers whether it did.
pub fn media_command(command: MediaCommand) -> Result<(), String> {
    #[cfg(windows)]
    {
        gsmtc::command(command)
    }
    #[cfg(not(windows))]
    {
        let _ = command;
        Err(format!("the media playing can't be controlled on {} yet", std::env::consts::OS))
    }
}

/// Where the media session comes from.
#[derive(Clone, Debug, Default)]
pub enum MediaSource {
    /// The system's media session (Windows).
    #[default]
    Native,
    /// Made-up songs that change now and then, for demo mode and tests: one plays
    /// for `play`, then it pauses for `pause`, then the next one.
    Demo { play: Duration, pause: Duration },
}

impl MediaSource {
    /// The demo schedule: 20 s per song, 5 s paused between.
    pub fn demo() -> Self {
        Self::Demo {
            play: Duration::from_secs(20),
            pause: Duration::from_secs(5),
        }
    }
}

/// `media.state` in `GET /api/audio`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaState {
    /// Nothing uses the media session, so nothing watches it.
    Idle,
    /// Watching (`now` is `null` while no app has a session).
    Ok,
    /// No media-session backend on this platform.
    Unsupported,
    /// Watching failed; retrying.
    Error,
}

/// The `media` object of `GET /api/audio`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct MediaStatus {
    /// A watcher thread runs.
    pub active: bool,
    pub state: MediaState,
    pub now: Option<NowPlaying>,
    pub error: Option<String>,
}

impl MediaStatus {
    /// The status while nothing watches.
    pub fn idle() -> Self {
        Self {
            active: false,
            state: MediaState::Idle,
            now: None,
            error: None,
        }
    }
}

/// Gets what plays whenever it changes (all empty while nothing has a session),
/// again every [`KEEP_FRESH`] while nothing does, and `None` when the watcher
/// stops.
pub type MediaSink = Box<dyn FnMut(Option<&NowPlaying>) + Send>;

struct Flags {
    stop: bool,
    /// Something changed since the watcher last looked.
    dirty: bool,
}

/// State shared by a [`MediaWatcher`] handle, its thread and (Windows) the
/// system's change notifications.
pub(crate) struct Shared {
    flags: Mutex<Flags>,
    wake: Condvar,
    status: Mutex<MediaStatus>,
}

impl Shared {
    /// Something changed: wake the watcher.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) fn notify(&self) {
        lock(&self.flags).dirty = true;
        self.wake.notify_all();
    }

    fn stop(&self) {
        lock(&self.flags).stop = true;
        self.wake.notify_all();
    }

    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) fn stopped(&self) -> bool {
        lock(&self.flags).stop
    }

    /// Waits until something changed, the watcher should stop, or `timeout`
    /// passed, and says which. Clears the change.
    pub(crate) fn wait(&self, timeout: Duration) -> Wake {
        let deadline = Instant::now() + timeout;
        let mut f = lock(&self.flags);
        while !f.stop && !f.dirty {
            let now = Instant::now();
            if now >= deadline {
                return Wake::Timeout;
            }
            f = self
                .wake
                .wait_timeout(f, deadline - now)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        if f.stop {
            return Wake::Stop;
        }
        f.dirty = false;
        Wake::Changed
    }

    /// Records what plays now.
    pub(crate) fn set_now(&self, now: Option<NowPlaying>) {
        let mut s = lock(&self.status);
        s.state = MediaState::Ok;
        s.error = None;
        s.now = now;
    }

    /// Records a failure.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) fn failed(&self, message: String) {
        let mut s = lock(&self.status);
        if s.error.as_deref() != Some(message.as_str()) {
            tracing::warn!("media session: {message}");
        }
        s.state = MediaState::Error;
        s.error = Some(message);
        s.now = None;
    }
}

/// Watches the media session on its own thread while it lives. Dropping it stops
/// the thread without waiting.
pub struct MediaWatcher {
    shared: Option<Arc<Shared>>,
    status: MediaStatus,
    thread: Option<JoinHandle<()>>,
}

impl MediaWatcher {
    /// Starts watching into `sink`. Where there is no backend, no thread starts and
    /// the status says so.
    pub fn start(source: MediaSource, sink: MediaSink) -> Self {
        if matches!(source, MediaSource::Native) && !cfg!(windows) {
            return Self {
                shared: None,
                status: MediaStatus {
                    state: MediaState::Unsupported,
                    error: Some(format!(
                        "reading the media playing is not supported on {} yet",
                        std::env::consts::OS
                    )),
                    ..MediaStatus::idle()
                },
                thread: None,
            };
        }
        let shared = Arc::new(Shared {
            flags: Mutex::new(Flags {
                stop: false,
                dirty: false,
            }),
            wake: Condvar::new(),
            status: Mutex::new(MediaStatus {
                active: true,
                state: MediaState::Ok,
                ..MediaStatus::idle()
            }),
        });
        let worker = Arc::clone(&shared);
        let thread = std::thread::Builder::new()
            .name("media-session".into())
            .spawn(move || run(source, &worker, sink));
        match thread {
            Ok(thread) => Self {
                shared: Some(shared),
                status: MediaStatus::idle(),
                thread: Some(thread),
            },
            Err(e) => Self {
                shared: None,
                status: MediaStatus {
                    state: MediaState::Error,
                    error: Some(format!("starting the media thread: {e}")),
                    ..MediaStatus::idle()
                },
                thread: None,
            },
        }
    }

    pub fn status(&self) -> MediaStatus {
        match &self.shared {
            Some(s) => lock(&s.status).clone(),
            None => self.status.clone(),
        }
    }

    /// Stops and waits for the thread.
    pub fn stop(mut self) {
        if let Some(s) = &self.shared {
            s.stop();
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for MediaWatcher {
    fn drop(&mut self) {
        if let Some(s) = &self.shared {
            s.stop();
        }
    }
}

fn run(source: MediaSource, shared: &Arc<Shared>, mut sink: MediaSink) {
    match source {
        #[cfg(windows)]
        MediaSource::Native => gsmtc::run(shared, &mut sink),
        #[cfg(not(windows))]
        MediaSource::Native => {}
        MediaSource::Demo { play, pause } => demo(play, pause, shared, &mut sink),
    }
    sink(None);
    lock(&shared.status).active = false;
}

/// The made-up songs of [`MediaSource::Demo`].
const DEMO_SONGS: [(&str, &str); 3] = [
    ("Candlelight", "The Demo Devices"),
    ("Sixty Frames", "Linear Light"),
    ("Event Horizon", "War Thunder Ensemble"),
];

/// What the demo plays `t` into its schedule, and how long until that changes.
fn demo_at(t: Duration, play: Duration, pause: Duration) -> (NowPlaying, Duration) {
    let cycle = (play + pause).max(Duration::from_millis(1));
    let n = (t.as_nanos() / cycle.as_nanos()) as usize;
    let into = t - cycle * n as u32;
    let (title, artist) = DEMO_SONGS[n % DEMO_SONGS.len()];
    let playing = into < play;
    let next = if playing { play - into } else { cycle - into };
    let now = NowPlaying {
        title: title.into(),
        artist: artist.into(),
        playing,
        app: "Candela demo".into(),
        art: Some(demo_cover(n % DEMO_SONGS.len())),
    };
    (now, next)
}

/// A made-up cover for demo song `n`: a diagonal blend of two colours with a ring,
/// different for each song. Made once.
fn demo_cover(n: usize) -> Arc<CoverArt> {
    const SIDE: u32 = 240;
    const COLOURS: [([f32; 3], [f32; 3]); 3] = [
        ([255.0, 138.0, 76.0], [120.0, 28.0, 92.0]),
        ([46.0, 196.0, 182.0], [22.0, 54.0, 110.0]),
        ([250.0, 220.0, 90.0], [70.0, 40.0, 30.0]),
    ];
    static COVERS: OnceLock<Vec<Arc<CoverArt>>> = OnceLock::new();
    let covers = COVERS.get_or_init(|| {
        COLOURS
            .iter()
            .map(|(a, b)| {
                let mut rgba = Vec::with_capacity((SIDE * SIDE * 4) as usize);
                let mid = SIDE as f32 / 2.0;
                for y in 0..SIDE {
                    for x in 0..SIDE {
                        let t = (x + y) as f32 / (2 * SIDE) as f32;
                        let d = ((x as f32 - mid).powi(2) + (y as f32 - mid).powi(2)).sqrt() / mid;
                        // A soft light ring around the middle.
                        let ring = (1.0 - ((d - 0.55).abs() / 0.06)).clamp(0.0, 1.0) * 0.5;
                        for c in 0..3 {
                            let v = a[c] + (b[c] - a[c]) * t;
                            rgba.push((v + (255.0 - v) * ring) as u8);
                        }
                        rgba.push(255);
                    }
                }
                Arc::new(CoverArt::Rgba {
                    width: SIDE,
                    height: SIDE,
                    rgba,
                })
            })
            .collect()
    });
    Arc::clone(&covers[n % covers.len()])
}

fn demo(play: Duration, pause: Duration, shared: &Shared, sink: &mut MediaSink) {
    let start = Instant::now();
    let mut last: Option<(NowPlaying, Instant)> = None;
    loop {
        let (now, next) = demo_at(start.elapsed(), play, pause);
        let fresh = last
            .as_ref()
            .is_some_and(|(l, at)| *l == now && at.elapsed() < KEEP_FRESH);
        if !fresh {
            shared.set_now(Some(now.clone()));
            sink(Some(&now));
            last = Some((now, Instant::now()));
        }
        if shared.wait(next.min(KEEP_FRESH)) == Wake::Stop {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn status_serialises_like_the_api() {
        assert_eq!(
            serde_json::to_value(MediaStatus::idle()).unwrap(),
            serde_json::json!({ "active": false, "state": "idle", "now": null, "error": null })
        );
        // What an app says is kept short, whatever it sends.
        let long = "é".repeat(100_000);
        assert_eq!(text(&long).chars().count(), MAX_TEXT);
        assert_eq!(text("Song\u{0}\n Title"), "Song Title");
        assert_eq!(text("Sixty Frames"), "Sixty Frames");
        let now = NowPlaying {
            title: "T".into(),
            artist: "A".into(),
            playing: true,
            app: "Spotify.exe".into(),
            art: Some(Arc::new(CoverArt::Encoded(vec![1, 2, 3]))),
        };
        assert_eq!(
            serde_json::to_value(now).unwrap(),
            serde_json::json!({ "title": "T", "artist": "A", "playing": true, "app": "Spotify.exe" })
        );
    }

    #[test]
    fn waits_say_why_they_ended() {
        let shared = Shared {
            flags: Mutex::new(Flags {
                stop: false,
                dirty: false,
            }),
            wake: Condvar::new(),
            status: Mutex::new(MediaStatus::idle()),
        };
        assert_eq!(shared.wait(Duration::from_millis(10)), Wake::Timeout);
        shared.notify();
        assert_eq!(shared.wait(Duration::from_secs(10)), Wake::Changed);
        assert_eq!(
            shared.wait(Duration::from_millis(10)),
            Wake::Timeout,
            "the change was taken"
        );
        shared.notify();
        shared.stop();
        assert_eq!(
            shared.wait(Duration::from_secs(10)),
            Wake::Stop,
            "stopping wins"
        );
    }

    #[test]
    fn the_demo_schedule() {
        let (play, pause) = (Duration::from_secs(20), Duration::from_secs(5));
        let (a, next) = demo_at(Duration::from_secs(3), play, pause);
        assert!(a.playing && a.title == "Candlelight" && next == Duration::from_secs(17));
        let (b, next) = demo_at(Duration::from_secs(22), play, pause);
        assert!(!b.playing && b.title == "Candlelight" && next == Duration::from_secs(3));
        let (c, _) = demo_at(Duration::from_secs(26), play, pause);
        assert!(c.playing && c.title == "Sixty Frames");
        // Each song has a cover of its own, made once.
        let (a, b, c) = (a.art.unwrap(), b.art.unwrap(), c.art.unwrap());
        assert!(Arc::ptr_eq(&a, &b) && a != c);
        assert!(matches!(&*a, CoverArt::Rgba { width: 240, height: 240, rgba } if rgba.len() == 240 * 240 * 4));
    }

    #[test]
    fn the_demo_watcher_reports_changes_until_stopped() {
        let (tx, rx) = mpsc::channel();
        let w = MediaWatcher::start(
            MediaSource::Demo {
                play: Duration::from_millis(600),
                pause: Duration::from_millis(400),
            },
            Box::new(move |now: Option<&NowPlaying>| {
                let _ = tx.send(now.cloned());
            }),
        );
        let got: Vec<NowPlaying> = (0..3)
            .map(|_| rx.recv_timeout(Duration::from_secs(30)).unwrap().unwrap())
            .collect();
        assert!(got[0].playing && got[0].title == "Candlelight", "{got:?}");
        assert!(!got[1].playing && got[1].title == "Candlelight", "{got:?}");
        assert!(got[2].playing && got[2].title == "Sixty Frames", "{got:?}");
        let status = w.status();
        assert!(status.active && status.state == MediaState::Ok && status.now.is_some());
        w.stop();
        assert_eq!(rx.try_iter().last(), Some(None), "the values go away");
    }

    #[cfg(not(windows))]
    #[test]
    fn native_media_is_unsupported_here_and_runs_no_thread() {
        let w = MediaWatcher::start(MediaSource::Native, Box::new(|_| panic!("nothing to say")));
        let s = w.status();
        assert!(
            !s.active && s.state == MediaState::Unsupported && s.error.is_some(),
            "{s:?}"
        );
        assert!(w.thread.is_none());
        w.stop();
    }
}
