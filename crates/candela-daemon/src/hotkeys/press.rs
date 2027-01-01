//! What a pressed key does, away from the thread that waits for the next one. Most
//! actions go one after the other, in the order the keys were pressed. "GPU to stock",
//! for when something goes wrong, waits for none of them, and neither do the microphone
//! switch and "Cancel a shutdown", which must happen at once; hold to talk goes on as
//! long as its key is down. Each has a thread of its own, and so have the media keys: a
//! player may never answer, and a press while one still waits for it is dropped. After
//! some seconds the next press asks again. So have the monitors' keys while any wait: a
//! monitor may take seconds to answer.
//!
//! Of a button of the mouse one press of a hotkey at most waits here, whatever it does,
//! and one hold to talk runs: the thread that looks at the buttons never waits for an
//! action, so presses must not pile up behind one that hangs.
//!
//! "Press a key" holds its keys for as long as its own is down ([`send`]), so it has a
//! thread of its own too, and one at a time. A turn of a dial can't be held: its notches
//! press the keys one after the other, among the other actions.

use super::{DISPLAY, Last, Wanted, send};
use crate::quick::words::{self, Lang};
use crate::quick::{self, Action, Display, Done, Refused};
use crate::state::{AppState, lock};
use crate::supervise::Guard;
use candela_core::heard::HeardKey;
use candela_osd::Hotkey;
use std::collections::{BTreeSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::time::{Duration, SystemTime};

/// How often hold to talk looks whether its key is still down.
const LOOK: Duration = Duration::from_millis(15);
/// How long a media key waits for the player before it says that it didn't answer.
pub(super) const PLAYER_WAIT: Duration = Duration::from_secs(2);
/// How long after that its late answer still counts; then the next press goes.
pub(super) const PLAYER_LATE: Duration = Duration::from_secs(15);
/// How many threads may wait for players that never answer. With so many, a press only
/// says that the player didn't answer.
pub(super) const PLAYERS_ASKED: usize = 3;

/// The actions with a thread of their own, one at a time: a press while one runs is
/// dropped.
#[derive(Clone, Copy)]
enum Alone {
    Stock,
    Media,
    Microphone,
    Cancel,
}

/// The presses that wait, and whether more may come.
#[derive(Default)]
pub(crate) struct Presses {
    waiting: Mutex<(VecDeque<Wanted>, bool)>,
    more: Condvar,
    /// Those for the monitors, and whether their thread is there.
    monitors: Mutex<(VecDeque<Wanted>, bool)>,
    /// Which of [`Alone`] runs: the graphics cards on their way back to stock, a media
    /// key waiting for the player, the microphone switch, a countdown being cancelled.
    alone: [AtomicBool; 4],
    /// The hotkeys on a button of the mouse whose hold to talk runs, and those that hold
    /// other keys down.
    holding: Mutex<BTreeSet<String>>,
    /// How many threads wait for a player ([`PLAYERS_ASKED`]).
    players: AtomicUsize,
    /// The hold to talk hotkeys that work as a switch and have the microphone on: their
    /// key read up as it was pressed (Windows hides it while a window with more rights is
    /// in front).
    switched: Mutex<BTreeSet<String>>,
    /// That a hold to talk works as a switch was said on the screen.
    told_switch: AtomicBool,
}

/// Counts a thread that waits for a player, until it is dropped.
struct Asking(Arc<Presses>);

impl Asking {
    /// `None` while as many wait already as may.
    fn begin(presses: &Arc<Presses>) -> Option<Asking> {
        presses
            .players
            .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |n| (n < PLAYERS_ASKED).then_some(n + 1))
            .is_ok()
            .then(|| Asking(Arc::clone(presses)))
    }
}

impl Drop for Asking {
    fn drop(&mut self) {
        self.0.players.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Marks one of [`Alone`] as running until it is dropped, whatever comes in between.
struct OnItsWay(Arc<Presses>, Alone);

impl OnItsWay {
    /// `None` while it runs already.
    fn begin(presses: &Arc<Presses>, what: Alone) -> Option<OnItsWay> {
        (!presses.alone[what as usize].swap(true, Ordering::SeqCst)).then(|| OnItsWay(Arc::clone(presses), what))
    }
}

impl Drop for OnItsWay {
    fn drop(&mut self) {
        self.0.alone[self.1 as usize].store(false, Ordering::SeqCst);
    }
}

/// Takes a press. Of a key that repeats one waiting press is enough: more would go on
/// after it was let go. Every notch of a dial counts. Of a button of the mouse one waiting
/// press is enough too, whatever it does.
fn queue(waiting: &mut VecDeque<Wanted>, press: Wanted) {
    let held = press.action.repeats() && !press.key.heard().is_some_and(HeardKey::is_turn);
    let once = held || press.key.is_mouse();
    if !once || !waiting.iter().any(|w| w.id == press.id) {
        waiting.push_back(press);
    }
}

impl Presses {
    pub(super) fn push(&self, press: Wanted) {
        queue(&mut lock(&self.waiting).0, press);
        self.more.notify_one();
    }

    /// Takes a press for the monitors; whether it needs a thread.
    fn push_monitors(&self, press: Wanted) -> bool {
        let mut monitors = lock(&self.monitors);
        queue(&mut monitors.0, press);
        !std::mem::replace(&mut monitors.1, true)
    }

    /// The next one for the monitors; `None` once none waits, which ends their thread.
    fn next_monitors(&self) -> Option<Wanted> {
        let mut monitors = lock(&self.monitors);
        let next = monitors.0.pop_front();
        monitors.1 = next.is_some();
        next
    }

    /// The next one, once there is one; `None` once no more come.
    fn next(&self) -> Option<Wanted> {
        let mut waiting = lock(&self.waiting);
        loop {
            if let Some(press) = waiting.0.pop_front() {
                return Some(press);
            }
            if waiting.1 {
                return None;
            }
            waiting = self.more.wait(waiting).unwrap_or_else(std::sync::PoisonError::into_inner);
        }
    }

    /// No more come: the thread ends once it has done what waits.
    pub(crate) fn close(&self) {
        lock(&self.waiting).1 = true;
        self.more.notify_all();
    }

    /// The hotkeys whose presses wait, in order (tests).
    #[cfg(test)]
    pub(crate) fn waiting_ids(&self) -> Vec<String> {
        lock(&self.waiting).0.iter().map(|w| w.id.clone()).collect()
    }
}

/// Starts the thread that does what the keys ask for.
pub(crate) fn start(state: &Arc<AppState>) -> std::io::Result<Arc<Presses>> {
    let presses = Arc::new(Presses::default());
    let (state, mine) = (Arc::clone(state), Arc::clone(&presses));
    std::thread::Builder::new().name("hotkey-actions".into()).spawn(move || {
        let mut guard = Guard::new("the hotkeys' actions");
        while let Some(press) = mine.next() {
            let _ = guard.run(|| {
                let done = match press.action {
                    Action::KeyPress { .. } => send::run(&state, &press, &|| false),
                    _ => quick::run(&state, &press.action),
                };
                finish(&state, &press, done);
            });
        }
    })?;
    Ok(presses)
}

/// Says whether a key is held down.
type IsDown = fn(&AppState, &Hotkey) -> bool;

/// A key was pressed; `is_down` says whether it still is.
pub(crate) fn pressed(state: &Arc<AppState>, presses: &Arc<Presses>, press: Wanted, is_down: IsDown) {
    match press.action {
        Action::GpuStock => alone("hotkey-gpu-stock", Alone::Stock, state, presses, press),
        Action::MicrophoneToggle => alone("hotkey-microphone", Alone::Microphone, state, presses, press),
        Action::CancelShutdown => alone("hotkey-cancel", Alone::Cancel, state, presses, press),
        Action::MediaPlayPause | Action::MediaNext | Action::MediaPrevious => {
            media(state, presses, press, quick::run, (PLAYER_WAIT, PLAYER_LATE));
        }
        // One hold to talk at a time on a button of the mouse.
        Action::MicrophoneTalk if press.key.is_mouse() => {
            once_at_a_time("hotkey-talk", state, presses, press, move |state, press| talk(state, press, is_down));
        }
        Action::KeyPress { .. } if !press.key.heard().is_some_and(HeardKey::is_turn) => {
            once_at_a_time("hotkey-key", state, presses, press, move |state, press| {
                finish(state, press, send::run(state, press, &|| is_down(state, &press.key)));
            });
        }
        // A key's state is asked once, before the microphone opens: read up as it is
        // pressed, Windows hides it (a window with more rights is in front), and this
        // press works as a switch.
        Action::MicrophoneTalk if press.key.heard().is_none() && !is_down(state, &press.key) => {
            let presses = Arc::clone(presses);
            on_own_thread("hotkey-talk", state, press, move |state, press| switch(state, &presses, press));
        }
        Action::MicrophoneTalk if lock(&presses.switched).contains(&press.id) => {
            let presses = Arc::clone(presses);
            on_own_thread("hotkey-talk", state, press, move |state, press| switch(state, &presses, press));
        }
        Action::MicrophoneTalk => {
            on_own_thread("hotkey-talk", state, press, move |state, press| talk(state, press, is_down));
        }
        _ if press.action.is_monitors() => {
            if presses.push_monitors(press) {
                turn_monitors(state, presses);
            }
        }
        _ => presses.push(press),
    }
}

/// Does what `press` asks for on a thread of its own, unless one of `what` runs already.
fn alone(name: &str, what: Alone, state: &Arc<AppState>, presses: &Arc<Presses>, press: Wanted) {
    if let Some(on_its_way) = OnItsWay::begin(presses, what) {
        on_own_thread(name, state, press, move |state, press| {
            let done = quick::run(state, &press.action);
            drop(on_its_way);
            finish(state, press, done);
        });
    }
}

/// Tells the player on a thread of its own, unless a press still waits for it: then this
/// one is dropped. After `wait` without an answer it says that the player didn't answer;
/// the next press can come once it has, or after `late` more.
pub(super) fn media(
    state: &Arc<AppState>,
    presses: &Arc<Presses>,
    press: Wanted,
    run: impl FnOnce(&Arc<AppState>, &Action) -> Result<Done, Refused> + Send + 'static,
    (wait, late): (Duration, Duration),
) {
    let Some(on_its_way) = OnItsWay::begin(presses, Alone::Media) else {
        return;
    };
    let Some(asking) = Asking::begin(presses) else {
        drop(on_its_way);
        return finish(state, &press, Err(Refused::Unavailable(quick::NO_ANSWER.into())));
    };
    on_own_thread("hotkey-media", state, press, move |state, press| {
        let (answer, answered) = mpsc::channel();
        let action = press.action.clone();
        let asked = on_own_thread("hotkey-player", state, press.clone(), move |state, _| {
            let done = run(state, &action);
            drop(asking);
            let _ = answer.send(done);
        });
        if !asked {
            return;
        }
        match answered.recv_timeout(wait) {
            Ok(done) => finish(state, press, done),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                finish(state, press, Err(Refused::Unavailable(quick::NO_ANSWER.into())));
                // Late, but what it did.
                if let Ok(done) = answered.recv_timeout(late) {
                    remember(state, press, done);
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {}
        }
        drop(on_its_way);
    });
}

/// Runs `f` on a thread of its own, unless it runs for this hotkey already.
fn once_at_a_time(name: &str, state: &Arc<AppState>, presses: &Arc<Presses>, press: Wanted, f: impl FnOnce(&Arc<AppState>, &Wanted) + Send + 'static) {
    if !lock(&presses.holding).insert(press.id.clone()) {
        return;
    }
    let (mine, id) = (Arc::clone(presses), press.id.clone());
    let started = on_own_thread(name, state, press, move |state, press| {
        f(state, press);
        lock(&mine.holding).remove(&press.id);
    });
    if !started {
        lock(&presses.holding).remove(&id);
    }
}

/// Runs `f` on a thread of its own; whether that started.
pub(super) fn on_own_thread(name: &str, state: &Arc<AppState>, press: Wanted, f: impl FnOnce(&Arc<AppState>, &Wanted) + Send + 'static) -> bool {
    let state = Arc::clone(state);
    let started = std::thread::Builder::new().name(name.into()).spawn(move || f(&state, &press));
    if let Err(e) = &started {
        tracing::warn!("cannot start a hotkey's thread: {e}");
    }
    started.is_ok()
}

/// Starts the thread that does what the monitors' keys ask for.
fn turn_monitors(state: &Arc<AppState>, presses: &Arc<Presses>) {
    let (st, mine) = (Arc::clone(state), Arc::clone(presses));
    let started = std::thread::Builder::new().name("hotkey-monitors".into()).spawn(move || {
        let mut guard = Guard::new("the monitors' keys");
        while let Some(press) = mine.next_monitors() {
            let _ = guard.run(|| finish(&st, &press, quick::run(&st, &press.action)));
        }
    });
    if let Err(e) = started {
        tracing::warn!("cannot start the monitors' keys' thread: {e}");
        *lock(&presses.monitors) = Default::default();
    }
}

/// Holds the microphone open while the key is down. An administrator's window in front
/// can keep Candela from seeing the key; then it counts as let go, and the microphone is
/// muted rather than left open.
fn talk(state: &Arc<AppState>, press: &Wanted, is_down: IsDown) {
    let opened = quick::microphone(state).and_then(|m| {
        let first = !m.holding();
        m.open().map(|()| (m, first))
    });
    let (microphone, first) = match opened {
        Ok(opened) => opened,
        Err(why) => return finish(state, press, Err(why)),
    };
    while is_down(state, &press.key) && !state.shutdown.load(Ordering::Relaxed) {
        std::thread::sleep(LOOK);
    }
    match microphone.close() {
        // Only the first time: from then on it is muted while the key is up.
        Ok(()) if first => {
            note(state, words::hold_to_talk);
            remember(state, press, Ok(Done::Microphone(false)));
        }
        Ok(()) => remember(state, press, Ok(Done::Microphone(false))),
        Err(why) => finish(state, press, Err(why)),
    }
}

/// Hold to talk as a switch, for a press whose key Windows hides: on at this press,
/// muted again at the next. Said on the screen the first time.
fn switch(state: &Arc<AppState>, presses: &Presses, press: &Wanted) {
    let microphone = match quick::microphone(state) {
        Ok(m) => m,
        Err(why) => return finish(state, press, Err(why)),
    };
    let mut switched = lock(&presses.switched);
    // On since its last press, and not let go meanwhile (the hotkey off, the session's end).
    if switched.remove(&press.id) && microphone.holding() && !microphone.muted_by_hold() {
        drop(switched);
        let done = microphone.close().map(|()| Done::Microphone(false));
        return finish(state, press, done);
    }
    if let Err(why) = microphone.open() {
        return finish(state, press, Err(why));
    }
    switched.insert(press.id.clone());
    drop(switched);
    tracing::info!("hotkey {}: hold to talk's key reads up as it is pressed (hidden by Windows); this press is a switch", press.key);
    if presses.told_switch.swap(true, Ordering::SeqCst) {
        finish(state, press, Ok(Done::Microphone(true)));
    } else {
        note(state, words::talk_switch);
        remember(state, press, Ok(Done::Microphone(true)));
    }
}

/// Notes what a press did, and says it on the screen.
fn finish(state: &Arc<AppState>, press: &Wanted, done: Result<Done, Refused>) {
    match &done {
        // The display itself shows what became of it, and a key does something elsewhere:
        // a note for every press of a stick's button would be in the way.
        Ok(Done::Display(Display::Shown | Display::Hidden) | Done::Key) => {}
        Ok(done) => note(state, |lang| words::done(lang, done)),
        Err(why) => note(state, |lang| words::refused(lang, why)),
    }
    remember(state, press, done);
}

fn remember(state: &AppState, press: &Wanted, done: Result<Done, Refused>) {
    match &done {
        Ok(_) => tracing::debug!("hotkey {}: {} done", press.key, press.action.id()),
        Err(why) => tracing::info!("hotkey {}: {} not done: {why}", press.key, press.action.id()),
    }
    if press.id != DISPLAY {
        let last = Last { action: press.action.clone(), at: SystemTime::now(), done };
        lock(&state.hotkeys.lasts).insert(press.id.clone(), last);
    }
}

/// Shows a note, unless the user switched them off.
fn note(state: &Arc<AppState>, text: impl FnOnce(Lang) -> String) {
    let lang = {
        let cfg = lock(&state.config);
        cfg.hotkey_note.then(|| Lang::of_screen(&cfg))
    };
    if let Some(lang) = lang {
        crate::osd::note(state, &text(lang));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(id: &str, action: Action) -> Wanted {
        Wanted { id: id.into(), key: Hotkey::parse("F13").unwrap().unwrap(), action }
    }

    #[test]
    fn presses_go_in_order_and_a_held_key_waits_once() {
        let presses = Presses::default();
        for (id, action) in [
            ("k1", Action::BrightnessUp),
            ("k2", Action::ProfileNext),
            ("k1", Action::BrightnessUp),
            ("k2", Action::ProfileNext),
            ("k3", Action::BrightnessUp),
        ] {
            presses.push(press(id, action));
        }
        presses.close();
        let ids: Vec<String> = std::iter::from_fn(|| presses.next()).map(|w| w.id).collect();
        assert_eq!(ids, ["k1", "k2", "k2", "k3"]);
    }

    #[test]
    fn of_a_mouse_button_one_press_of_a_hotkey_waits() {
        let presses = Presses::default();
        let button = |id: &str, action: Action| Wanted { id: id.into(), key: Hotkey::parse("MouseBack").unwrap().unwrap(), action };
        for (id, action) in [
            ("k1", Action::ProfileNext),
            ("k2", Action::LightingToggle),
            ("k1", Action::ProfileNext),
            ("k3", Action::ProfileNext),
            ("k2", Action::LightingToggle),
        ] {
            presses.push(if id == "k3" { press(id, action) } else { button(id, action) });
        }
        presses.push(press("k3", Action::ProfileNext));
        assert_eq!(presses.waiting_ids(), ["k1", "k2", "k3", "k3"], "a key's presses all wait, as before");
        presses.close();
        assert_eq!(presses.next().map(|w| w.id).as_deref(), Some("k1"));
        // Taken: the next one waits again.
        presses.push(button("k1", Action::ProfileNext));
        assert_eq!(presses.waiting_ids(), ["k2", "k3", "k3", "k1"]);
    }

    #[test]
    fn the_monitors_keys_have_one_thread_while_any_wait() {
        let presses = Presses::default();
        let up = || press("up", Action::MonitorBrightnessUp);
        assert!(presses.push_monitors(up()), "it needs a thread");
        assert!(!presses.push_monitors(up()) && !presses.push_monitors(press("half", Action::MonitorBrightness { value: 0.5 })));
        let ids: Vec<String> = std::iter::from_fn(|| presses.next_monitors()).map(|w| w.id).collect();
        assert_eq!(ids, ["up", "half"]);
        assert!(presses.push_monitors(up()), "the thread has ended");
        assert!(lock(&presses.waiting).0.is_empty(), "the other keys wait for none of it");
    }
}
