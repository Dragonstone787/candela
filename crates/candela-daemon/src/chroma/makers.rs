//! The games that light through a maker's program onto the bus: a thread of its own
//! takes what they said from the register (`candela_games::maker_games`) and puts it
//! where the reactions and game effects find it. It also writes the register's file,
//! at most every 30 s and when it stops, so neither the render loop nor a game waiting
//! for its answer ever waits on a disk.

use crate::state::{AppState, lock};
use candela_core::signals::MAX_SIGNALS;
use candela_games::maker_games::{Maker, MakerGames};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// How often the file is written at most.
const SAVE_EVERY: Duration = Duration::from_secs(30);
/// How long a game's values last on the bus; they are set again every [`BEAT`] while
/// the game is there.
const TTL: Duration = Duration::from_secs(3);
const BEAT: Duration = Duration::from_secs(1);
/// The shortest time between two looks: a game that says a hundred things a second
/// doesn't keep the thread going.
const SPACING: Duration = Duration::from_millis(20);
/// The largest file read.
const MAX_FILE: u64 = 8 << 20;

/// The thread, while it runs.
pub struct Drain {
    stop: Arc<AtomicBool>,
    thread: JoinHandle<()>,
}

/// Where the register is kept: next to the log, in the account's data folder. Nowhere
/// in tests.
fn file() -> Option<PathBuf> {
    (!cfg!(test)).then(|| crate::desktop::log_path().with_file_name("maker-games.json"))
}

/// Reads the register's file and starts the thread.
pub fn start(state: &Arc<AppState>) -> Option<Drain> {
    if let Some(text) = file().and_then(|f| candela_games::files::read_text(&f, MAX_FILE).ok()) {
        state.chroma.makers.read_file(&text);
    }
    let stop = Arc::new(AtomicBool::new(false));
    let (st, flag) = (Arc::clone(state), Arc::clone(&stop));
    match std::thread::Builder::new().name("maker-games".into()).spawn(move || run(&st, &flag)) {
        Ok(thread) => Some(Drain { stop, thread }),
        Err(e) => {
            tracing::error!("cannot start the thread for games that light through a maker's program: {e}");
            None
        }
    }
}

impl Drain {
    /// Stops the thread and waits for it: the games leave the bus, the file is written.
    pub fn stop(self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = self.thread.join();
    }
}

fn run(state: &AppState, stop: &AtomicBool) {
    let makers = Arc::clone(&state.chroma.makers);
    let mut saved = Instant::now();
    while !stop.load(Ordering::SeqCst) && !state.shutdown.load(Ordering::Relaxed) {
        makers.wait(BEAT);
        sync(state);
        if saved.elapsed() >= SAVE_EVERY {
            save(&makers);
            saved = Instant::now();
        }
        std::thread::sleep(SPACING);
    }
    for maker in Maker::ALL {
        makers.leave_all(maker);
    }
    sync(state);
    save(&makers);
}

/// Puts what the games said onto the bus. A game whose source is off, or which the
/// settings block, sends nothing and leaves it.
pub fn sync(state: &AppState) {
    let cfg = state.chroma.lighting();
    let out = state.chroma.makers.take(&|maker, app| cfg.enabled(maker.source()) && !cfg.is_blocked(app));
    if !out.gone.is_empty() || !out.values.is_empty() {
        let mut bus = lock(&state.signals);
        for prefix in &out.gone {
            bus.remove_prefix(prefix);
        }
        bus.extend_within(out.values, TTL, MAX_SIGNALS);
    }
    for ev in out.events {
        state.push_event(ev);
    }
}

/// Writes the register's file if something in it changed.
fn save(makers: &MakerGames) {
    let Some(path) = file() else { return };
    if let Some(text) = makers.to_file()
        && let Err(e) = candela_games::files::write(&path, text.as_bytes())
    {
        tracing::warn!("the games of makers' programs aren't kept: {e}");
    }
}
