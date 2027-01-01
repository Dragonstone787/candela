//! The overlay: a thread of its own with one window per layer shown, which asks
//! its source four times a second what to show (once a second while nothing
//! shows).
//!
//! Each window is a top-most, layered, click-through, never-activated tool window
//! (`WS_EX_TOPMOST | WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE |
//! WS_EX_TOOLWINDOW`): it takes no clicks or keys, never takes the focus from
//! the game, and is in neither the taskbar nor Alt+Tab. Its thread is per-monitor
//! DPI aware, so the OSD is sharp and sized by each monitor's own scaling. Each
//! tick it is drawn ([`crate::render`]) into a 32-bit premultiplied DIB and handed
//! to `UpdateLayeredWindow` with the opacity as the constant alpha.
//!
//! The source decides everything (which layers, what, where, whether at all);
//! the thread owns the windows. A hidden message window of the thread's own holds the
//! timer. Hidden with [`Overlay::toggle`] (its owner has the show/hide key), it goes
//! on asking. The thread and its windows exist only while an [`Overlay`]
//! runs; the source ends
//! it by answering [`Tick::stop`], the owner by [`Overlay::stop`] or dropping it.

use crate::scene::Scene;
use crate::place::{Anchor, MonitorChoice};
use serde::Serialize;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

#[cfg(windows)]
mod win;

/// How often the OSD is drawn: four times a second.
pub const TICK: Duration = Duration::from_millis(250);
/// How often a hidden OSD asks whether to show again ([`Overlay::toggle`] acts at
/// once either way).
pub const HIDDEN_TICK: Duration = Duration::from_secs(1);

/// The pauses after a tick that panicked (a bug in drawing or in the source): 1 s,
/// doubling up to 30 s while they go on, from the start again after a good one.
#[derive(Debug)]
#[cfg_attr(not(windows), allow(dead_code))]
struct Pauses {
    next: Duration,
    panics: u32,
    /// No tick before then.
    until: Option<std::time::Instant>,
}

#[cfg_attr(not(windows), allow(dead_code))]
impl Pauses {
    const FIRST: Duration = Duration::from_secs(1);
    const LONGEST: Duration = Duration::from_secs(30);

    fn new() -> Self {
        Self { next: Self::FIRST, panics: 0, until: None }
    }

    /// Whether a tick waits at `now`.
    fn waits(&self, now: std::time::Instant) -> bool {
        self.until.is_some_and(|t| now < t)
    }

    /// A tick went well; whether it was the first after panics.
    fn ok(&mut self) -> bool {
        let again = self.panics > 0;
        *self = Self::new();
        again
    }

    /// A tick panicked at `now`: the pause before the next one.
    fn failed(&mut self, now: std::time::Instant) -> Duration {
        let wait = self.next;
        self.panics += 1;
        self.next = (self.next * 2).min(Self::LONGEST);
        self.until = Some(now + wait);
        wait
    }
}

/// What the overlay thread tells its source each tick.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Context {
    /// The OSD was hidden with [`Overlay::toggle`].
    pub hidden: bool,
}

/// Where a layer sits and how it looks.
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    pub anchor: Anchor,
    /// From the anchor (inwards from a corner or an edge), in pixels at 100 %
    /// display scaling.
    pub offset: [i32; 2],
    /// Size on top of the display scaling (1 = normal).
    pub scale: f32,
    /// 0..=1, the whole window.
    pub opacity: f32,
    pub monitor: MonitorChoice,
}

/// One window's picture: a layer, or a group of them.
#[derive(Clone, Debug, PartialEq)]
pub struct View {
    /// The layer's or the group's key: the same window shows the same one from
    /// tick to tick.
    pub key: String,
    pub scene: Scene,
    pub look: Look,
}

/// The source's answer for one tick.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tick {
    /// The layers to show, bottom first; a layer left out has its window hidden
    /// (none: nothing shows, the thread stays).
    pub views: Vec<View>,
    /// How often to ask again while something shows ([`TICK`] to
    /// [`HIDDEN_TICK`]; `None`: [`TICK`]).
    pub period: Option<Duration>,
    /// Close the window and end the thread.
    pub stop: bool,
}

impl Tick {
    pub fn stop() -> Self {
        Self {
            stop: true,
            ..Self::default()
        }
    }
}

/// What the overlay is doing, for the website.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Status {
    /// The thread and its window exist.
    pub running: bool,
    /// A layer's window is on screen.
    pub shown: bool,
    /// The ids of the layers on screen.
    pub layers: Vec<String>,
    /// Hidden with [`Overlay::toggle`].
    pub hidden: bool,
    /// Why the window couldn't be created.
    pub error: Option<String>,
}

/// A monitor the OSD can be put on.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct MonitorInfo {
    /// Its lasting id ([`candela_displays::Name::id`]), for
    /// [`MonitorChoice::Device`].
    pub id: String,
    /// Its number now (`\\.\DISPLAY1`), which older settings have as its id.
    pub device: String,
    /// `AW3423DW`, or `Display 1` for one without a name.
    pub name: String,
    /// Its place on the desktop and size, in pixels.
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub primary: bool,
    /// Windows' display scaling (1.5 = 150 %).
    pub scale: f32,
}

/// The monitors, primary first. Empty where there is no OSD.
pub fn monitors() -> Vec<MonitorInfo> {
    #[cfg(windows)]
    {
        win::monitors()
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

/// Asked every tick, on the overlay's thread.
pub type Source = Box<dyn FnMut(&Context) -> Tick + Send>;

/// Shared by the overlay's thread and its handle.
#[derive(Default)]
#[cfg_attr(not(windows), allow(dead_code))]
struct Shared {
    stop: AtomicBool,
    hidden: AtomicBool,
    shown: AtomicBool,
    layers: Mutex<Vec<String>>,
    /// The thread's message window once it exists (an `HWND` as a number), to wake the thread.
    hwnd: AtomicIsize,
    error: Mutex<Option<String>>,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The running overlay. Dropping it closes the window and ends the thread.
pub struct Overlay {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl Overlay {
    /// Starts the thread, which creates the window and asks `source` right away,
    /// then every [`TICK`].
    pub fn start(source: impl FnMut(&Context) -> Tick + Send + 'static) -> Result<Overlay, String> {
        #[cfg(windows)]
        {
            let shared = Arc::new(Shared::default());
            let for_thread = Arc::clone(&shared);
            let source: Source = Box::new(source);
            let thread = std::thread::Builder::new()
                .name("osd".into())
                .spawn(move || win::run(for_thread, source))
                .map_err(|e| format!("cannot start the OSD's thread: {e}"))?;
            Ok(Overlay {
                shared,
                thread: Some(thread),
            })
        }
        #[cfg(not(windows))]
        {
            drop(source);
            Err(crate::NOT_SUPPORTED.to_string())
        }
    }

    /// Asks the source again now (its settings changed).
    pub fn wake(&self) {
        #[cfg(windows)]
        win::wake(&self.shared);
    }

    /// Hides what shows, or shows it again. Returns whether it shows now.
    pub fn toggle(&self) -> bool {
        let shows = self.shared.hidden.fetch_xor(true, Ordering::SeqCst);
        self.wake();
        shows
    }

    /// Shows what was hidden with [`Overlay::toggle`]: with another key, or none, a
    /// hidden OSD would stay out of reach.
    pub fn unhide(&self) {
        if self.shared.hidden.swap(false, Ordering::SeqCst) {
            self.wake();
        }
    }

    /// Whether the thread and its window still run.
    pub fn is_running(&self) -> bool {
        self.thread.as_ref().is_some_and(|t| !t.is_finished())
    }

    pub fn status(&self) -> Status {
        Status {
            running: self.is_running(),
            shown: self.shared.shown.load(Ordering::Relaxed),
            layers: lock(&self.shared.layers).clone(),
            hidden: self.shared.hidden.load(Ordering::Relaxed),
            error: lock(&self.shared.error).clone(),
        }
    }

    /// Closes the window and waits for the thread (at most a tick).
    pub fn stop(mut self) {
        self.shut();
    }

    fn shut(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        self.wake();
        if let Some(t) = self.thread.take() {
            // Dropped by its own source (the last owner let go during a tick):
            // the thread ends by itself after this tick.
            if t.thread().id() != std::thread::current().id() {
                let _ = t.join();
            }
        }
    }
}

impl Drop for Overlay {
    fn drop(&mut self) {
        self.shut();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ticks_and_status_defaults() {
        let t = Tick::stop();
        assert!(t.stop && t.views.is_empty());
        let s = Status::default();
        assert!(!s.running && !s.shown);
        let v = serde_json::to_value(&s).unwrap();
        for key in [
            "running",
            "shown",
            "layers",
            "hidden",
            "error",
        ] {
            assert!(v.get(key).is_some(), "{key}");
        }
    }

    #[test]
    fn after_a_panic_the_ticks_pause_longer_each_time_and_start_afresh() {
        let now = std::time::Instant::now();
        let mut p = Pauses::new();
        assert!(!p.waits(now) && !p.ok());
        let waits: Vec<u64> = (0..7).map(|_| p.failed(now).as_secs()).collect();
        assert_eq!(waits, [1, 2, 4, 8, 16, 30, 30]);
        assert!(p.waits(now + Duration::from_secs(29)) && !p.waits(now + Duration::from_secs(30)));
        assert!(p.ok(), "it runs again");
        assert_eq!(p.failed(now), Duration::from_secs(1));
    }

    #[cfg(not(windows))]
    #[test]
    fn elsewhere_there_is_no_overlay() {
        let e = Overlay::start(|_| Tick::default()).err().unwrap();
        assert_eq!(e, crate::NOT_SUPPORTED);
        assert!(monitors().is_empty());
    }
}
