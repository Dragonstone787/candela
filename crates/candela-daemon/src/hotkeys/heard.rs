//! Hotkeys with a key that only the device itself tells of ([`candela_core::heard`]): the G
//! keys and the dial of Corsair's keyboards, and the numbered buttons of sticks, gamepads
//! and Stream Decks ([`super::devices`]). Windows can't register them. Candela listens to
//! the device instead, only as long as a hotkey has a key of that device, or a page waits
//! for one or looks at what is pressed. A keyboard tells of its keys while Candela has its
//! lighting.
//!
//! One thread ([`run`]) looks once a second which devices there are, and gives each that
//! is wanted a thread of its own that listens. A press does what its hotkey is for, like
//! any other. The device doesn't repeat a key that is held, so that goes on from here.

use super::Wanted;
use super::devices;
use super::press::{self, Presses};
use crate::state::{AppState, lock};
use candela_core::heard::{DeviceTag, HeardKey, HearsKeys};
use candela_osd::Hotkey;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use tokio::sync::watch;

/// How often it is looked which keyboards there are.
const LOOK: Duration = Duration::from_secs(1);
/// The pause before a keyboard that can't be read is tried again.
const AGAIN: Duration = Duration::from_secs(3);
/// A key held this long goes on pressing, once in every [`REPEAT`].
const HELD: Duration = Duration::from_millis(500);
const REPEAT: Duration = Duration::from_millis(80);
/// How many steps one press of a numbered button on a stick or button box goes at most:
/// many of their switches stay on, and "Volume up" would be at 100 % within seconds.
const AT_MOST: usize = 10;
/// How often a pause looks whether it is over.
const TICK: Duration = Duration::from_millis(15);
/// A page that looks at what is pressed asks again and again: so long after its last
/// question the devices are still listened to.
const LOOKS_ON: Duration = Duration::from_secs(5);

/// Which device something is of. Two of the same kind may have the same tag, when they
/// have no serial numbers: their places in memory tell them apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Who {
    /// A keyboard Candela lights, by the number of its handle.
    Keyboard(u64),
    Device(DeviceTag, usize),
}

impl Who {
    fn tag(self) -> Option<DeviceTag> {
        match self {
            Who::Keyboard(_) => None,
            Who::Device(tag, _) => Some(tag),
        }
    }
}

/// What a device tells of can be listened to.
pub(crate) type Source = (Who, Arc<dyn HearsKeys>);

/// What was pressed, for a page that shows it.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Pressed {
    /// Goes up with every press and release.
    pub count: u64,
    /// The key pressed last, without modifiers.
    pub last: Option<Hotkey>,
    /// What is down.
    pub down: Vec<Hotkey>,
}

/// What the threads know, and what they are asked.
#[derive(Default)]
pub(crate) struct Heard {
    /// The keys that are down, each with the number of its press.
    down: Mutex<BTreeMap<(Who, HeardKey), u64>>,
    pressed: AtomicU64,
    /// The devices that can't be read, though they are there.
    silent: Mutex<BTreeSet<Who>>,
    /// The last key pressed while a page waited for one; each such page has a receiver.
    page: watch::Sender<Option<Hotkey>>,
    /// The same for a page that only looks: there a press still does what it is for.
    shown: watch::Sender<Pressed>,
    /// A page looks until then.
    looked_at: Mutex<Option<Instant>>,
    /// The note that hold to talk's key is gone and the microphone muted was shown.
    pub(super) told_talk: AtomicBool,
    look: Mutex<Look>,
    asked: Condvar,
}

/// What the thread that keeps the listeners is asked.
#[derive(Default)]
struct Look {
    now: bool,
    stop: bool,
}

impl Heard {
    /// Who listens may have to change.
    pub(super) fn look_again(&self) {
        lock(&self.look).now = true;
        self.asked.notify_all();
    }

    /// For a page that waits for a key: until what comes back is dropped, a press goes
    /// there and does nothing else.
    pub(super) fn page_waits(&self) -> watch::Receiver<Option<Hotkey>> {
        let waits = self.page.subscribe();
        self.look_again();
        waits
    }

    /// For a page that shows what is pressed, for at least as long as `time`.
    pub(super) fn page_looks(&self, time: Duration) -> watch::Receiver<Pressed> {
        let news = {
            let mut until = lock(&self.looked_at);
            let was = until.replace(Instant::now() + time + LOOKS_ON);
            was.is_none_or(|was| was < Instant::now())
        };
        if news {
            self.look_again();
        }
        self.shown.subscribe()
    }

    /// The page's question is answered: it has a moment to ask the next one.
    pub(super) fn page_looked(&self) {
        *lock(&self.looked_at) = Some(Instant::now() + LOOKS_ON);
    }

    /// Whether a page wants to hear of every key there is.
    fn page_is_there(&self) -> bool {
        self.page.receiver_count() > 0 || lock(&self.looked_at).is_some_and(|until| until > Instant::now())
    }

    /// Waits until it is asked for something, at most `longest`; whether it goes on.
    fn wait(&self, longest: Option<Duration>) -> bool {
        let mut look = lock(&self.look);
        let start = Instant::now();
        while !look.now && !look.stop {
            look = match longest.map(|l| l.checked_sub(start.elapsed())) {
                Some(None) => break,
                Some(Some(left)) => self.asked.wait_timeout(look, left).unwrap_or_else(PoisonError::into_inner).0,
                None => self.asked.wait(look).unwrap_or_else(PoisonError::into_inner),
            };
        }
        look.now = false;
        !look.stop
    }
}

/// Every device that tells of such keys now.
fn sources(state: &AppState) -> Vec<Source> {
    let keyboards = state.devices.hearing().into_iter().map(|(number, keys)| (Who::Keyboard(number), keys));
    keyboards.chain(devices::plugged_in(state).into_iter().map(|d| d.source())).collect()
}

/// The keys that a device would tell of now: it is there and can be read. A numbered
/// button goes with its device.
pub(super) type Reach = BTreeSet<(Option<DeviceTag>, HeardKey)>;

pub(super) fn within_reach(state: &AppState) -> Reach {
    let silent = lock(&state.hotkeys.heard.silent).clone();
    let there = sources(state).into_iter().filter(|(who, _)| !silent.contains(who));
    there.flat_map(|(who, keys)| keys.keys().iter().map(|key| (who.tag(), *key)).collect::<Vec<_>>()).collect()
}

/// Whose keys someone wants to hear of.
#[derive(Debug, Default, PartialEq, Eq)]
struct Want {
    /// A page waits for any key, or shows what is pressed.
    every: bool,
    keyboards: bool,
    devices: BTreeSet<DeviceTag>,
}

impl Want {
    fn now(state: &AppState) -> Want {
        let mut want = Want { every: state.hotkeys.heard.page_is_there(), ..Want::default() };
        for w in lock(&state.hotkeys.asked).wanted.iter().filter(|w| w.key.heard().is_some()) {
            match w.key.on {
                Some(tag) => _ = want.devices.insert(tag),
                None => want.keyboards = true,
            }
        }
        want
    }

    fn nobody(&self) -> bool {
        *self == Want::default()
    }

    fn of(&self, who: Who) -> bool {
        self.every || who.tag().map_or(self.keyboards, |tag| self.devices.contains(&tag))
    }
}

/// The thread that keeps the listeners.
pub(super) struct Running(JoinHandle<()>);

pub(super) fn start(state: &Arc<AppState>, presses: &Arc<Presses>) -> std::io::Result<Running> {
    let (state, presses) = (Arc::clone(state), Arc::clone(presses));
    let keep = move || run(&state, &presses, &|| sources(&state));
    std::thread::Builder::new().name("devices-keys".into()).spawn(keep).map(Running)
}

impl Running {
    /// Ends the listeners, and waits until they let go of the devices.
    pub(super) fn stop(self, state: &AppState) {
        lock(&state.hotkeys.heard.look).stop = true;
        state.hotkeys.heard.asked.notify_all();
        let _ = self.0.join();
    }
}

type Sources<'a> = &'a dyn Fn() -> Vec<Source>;

/// Gives every device there is a listener, as long as someone wants to hear of its keys.
fn run(state: &Arc<AppState>, presses: &Arc<Presses>, sources: Sources<'_>) {
    let mut listeners: BTreeMap<Who, Listener> = BTreeMap::new();
    loop {
        let want = Want::now(state);
        let mut there = if want.nobody() { Vec::new() } else { sources() };
        tell_talk(state, &there);
        there.retain(|(who, _)| want.of(*who));
        // Told to end all at once, so that they don't take turns to notice.
        for (who, listener) in &listeners {
            if !there.iter().any(|(w, _)| w == who) {
                listener.stop.store(true, Ordering::Relaxed);
            }
        }
        // Dropped, a listener ends.
        listeners.retain(|who, _| there.iter().any(|(w, _)| w == who));
        for (who, keys) in there {
            if listeners.contains_key(&who) {
                continue;
            }
            match Listener::start(state, presses, who, keys) {
                Ok(listener) => {
                    listeners.insert(who, listener);
                }
                Err(e) => tracing::warn!("hotkeys: cannot listen to a device's keys: {e}"),
            }
        }
        if !state.hotkeys.heard.wait((!want.nobody()).then_some(LOOK)) {
            listeners.values().for_each(|l| l.stop.store(true, Ordering::Relaxed));
            return;
        }
    }
}

/// Shows one note when hold to talk keeps the microphone muted and its key's device is
/// gone (`there`: the devices there are now).
fn tell_talk(state: &Arc<AppState>, there: &[Source]) {
    let heard = &state.hotkeys.heard;
    let silent = lock(&heard.silent).clone();
    let reach: Reach = there.iter().filter(|(who, _)| !silent.contains(who)).flat_map(|(who, keys)| keys.keys().iter().map(|key| (who.tag(), *key)).collect::<Vec<_>>()).collect();
    if !super::talk_without_key(state, &reach) {
        heard.told_talk.store(false, Ordering::Relaxed);
    } else if !heard.told_talk.swap(true, Ordering::Relaxed) {
        tracing::info!("hold to talk: the microphone stays muted; its key isn't connected");
        let lang = crate::quick::words::Lang::of_screen(&lock(&state.config));
        crate::osd::note(state, &crate::quick::words::talk_without_key(lang));
    }
}

/// The thread that listens to one device, until this is dropped.
struct Listener {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Listener {
    fn start(state: &Arc<AppState>, presses: &Arc<Presses>, who: Who, keys: Arc<dyn HearsKeys>) -> std::io::Result<Listener> {
        let stop = Arc::new(AtomicBool::new(false));
        let (state, presses, told_to) = (Arc::clone(state), Arc::clone(presses), Arc::clone(&stop));
        let thread = std::thread::Builder::new()
            .name("device-keys".into())
            .spawn(move || listen(&state, &presses, who, &*keys, &told_to))?;
        Ok(Listener { stop, thread: Some(thread) })
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Listens until `stop` is set. A device that can't be read, such as one that is just
/// waking up, is tried again.
fn listen(state: &Arc<AppState>, presses: &Arc<Presses>, who: Who, keys: &dyn HearsKeys, stop: &AtomicBool) {
    let heard = &state.hotkeys.heard;
    while !stop.load(Ordering::Relaxed) {
        let ended = keys.open().and_then(|mut open| {
            lock(&heard.silent).remove(&who);
            open.listen(stop, &mut |key, down| told(state, presses, (who, key), down, modifiers()))
        });
        let Err(e) = ended else { break };
        if lock(&heard.silent).insert(who) {
            // (Without the number made of its serial number.)
            let whose = match who {
                Who::Keyboard(_) => "a keyboard itself".to_string(),
                Who::Device(tag, _) => format!("the device {:04x}:{:04x}", tag.vid, tag.pid),
            };
            tracing::info!("hotkeys: the keys only {whose} tells of can't be read: {e}");
        }
        pause(AGAIN, || stop.load(Ordering::Relaxed));
    }
    lock(&heard.silent).remove(&who);
}

/// Waits for `time`, or until `over`.
fn pause(time: Duration, over: impl Fn() -> bool) {
    let start = Instant::now();
    while start.elapsed() < time && !over() {
        std::thread::sleep(TICK);
    }
}

/// A key went down or came up, with the modifiers that were held.
fn told(state: &Arc<AppState>, presses: &Arc<Presses>, (who, key): (Who, HeardKey), down: bool, with: Hotkey) {
    let heard = &state.hotkeys.heard;
    let press = heard.pressed.fetch_add(1, Ordering::Relaxed);
    let alone = Hotkey::of_heard(key, who.tag());
    {
        let mut now = lock(&heard.down);
        if down {
            now.insert((who, key), press);
        } else {
            now.remove(&(who, key));
        }
        // Counted whether or not a page looks: one that asks for what came after its last
        // answer misses nothing.
        heard.shown.send_modify(|shown| {
            shown.count += 1;
            if down {
                shown.last = Some(alone);
            }
            shown.down = now.keys().map(|(who, key)| Hotkey::of_heard(*key, who.tag())).collect();
        });
    }
    if !down {
        return;
    }
    let pressed = Hotkey { vk: alone.vk, on: alone.on, ..with };
    if heard.page.receiver_count() > 0 {
        heard.page.send_replace(Some(pressed));
        return;
    }
    let hotkey = {
        let asked = lock(&state.hotkeys.asked);
        let paused = asked.paused.is_some_and(|until| until > Instant::now());
        if paused { None } else { meant(&asked.wanted, &pressed).cloned() }
    };
    let Some(hotkey) = hotkey else { return };
    press::pressed(state, presses, hotkey.clone(), is_down);
    if hotkey.action.repeats() && !key.is_turn() {
        let presses = Arc::clone(presses);
        let limited = key.is_numbered() && who.tag().is_some_and(|tag| devices::may_stay_on(state, tag));
        let _ = press::on_own_thread("hotkey-held", state, hotkey, move |state, hotkey| {
            let up = || lock(&state.hotkeys.heard.down).get(&(who, key)) != Some(&press) || state.shutdown.load(Ordering::Relaxed);
            let last = || lock(&state.hotkeys.lasts).get(&hotkey.id).map(|l| (l.at, l.done.clone()));
            pause(HELD, up);
            let (mut steps, mut seen) = (1, last());
            while !up() {
                if limited {
                    let now = last();
                    if !goes_on(steps, seen.as_ref(), now.as_ref()) {
                        break;
                    }
                    seen = now;
                }
                presses.push(hotkey.clone());
                steps += 1;
                pause(REPEAT, up);
            }
        });
    }
}

/// What a step did last, and when.
type Step = (std::time::SystemTime, Result<crate::quick::Done, crate::quick::Refused>);

/// Whether a held button of a stick or button box goes on after `steps` steps: not past
/// [`AT_MOST`], and not once a step changed nothing (`now` is the step after `seen`). One
/// whose step isn't done yet goes on.
fn goes_on(steps: usize, seen: Option<&Step>, now: Option<&Step>) -> bool {
    let unchanged = matches!((seen, now), (Some((then, before)), Some((at, after))) if at != then && before == after);
    steps < AT_MOST && !unchanged
}

/// The hotkey a press is for: the one with the same modifiers, otherwise the one with the
/// key alone. No other program does anything with these keys, so they work whatever else
/// is held, in a game for instance.
fn meant<'a>(wanted: &'a [Wanted], pressed: &Hotkey) -> Option<&'a Wanted> {
    let with = |key: Hotkey| wanted.iter().find(|w| w.key == key);
    with(*pressed).or_else(|| with(pressed.alone()))
}

/// Whether the key is held down, on whichever keyboard, a numbered button on its device.
fn is_down(state: &AppState, key: &Hotkey) -> bool {
    lock(&state.hotkeys.heard.down).keys().any(|(who, down)| Some(*down) == key.heard() && who.tag() == key.on)
}

/// The modifiers that are held now, on whichever keyboard: some of these keyboards don't
/// tell of them.
#[cfg(windows)]
fn modifiers() -> Hotkey {
    super::win::modifiers()
}

#[cfg(not(windows))]
fn modifiers() -> Hotkey {
    Hotkey::NONE
}

#[cfg(test)]
mod tests {
    use super::super::tests::{service, until};
    use super::super::{Asked, settings_changed};
    use super::*;
    use crate::devices::testing::OwnKeys;
    use serde_json::json;
    use std::sync::mpsc;

    const G1: HeardKey = HeardKey::named("G1");
    const G2: HeardKey = HeardKey::named("G2");
    const TURN: HeardKey = HeardKey::named("DialRight");
    const IT: Who = Who::Keyboard(7);

    struct Rig {
        state: Arc<AppState>,
        press: mpsc::Sender<(HeardKey, bool)>,
        keys: Arc<OwnKeys>,
        there: Arc<AtomicBool>,
        presses: Arc<Presses>,
        running: Option<Running>,
    }

    /// The service with one keyboard, and these hotkeys.
    fn rig(name: &str, hotkeys: serde_json::Value) -> Rig {
        let state = service(name, json!({ "brightness": 0.2, "hotkeys": hotkeys }));
        settings_changed(&state);
        let presses = press::start(&state).unwrap();
        let (keys, press) = OwnKeys::new("G1 G2 DialRight");
        let there = Arc::new(AtomicBool::new(true));
        let (on, with, is_there, keyboard) = (Arc::clone(&state), Arc::clone(&presses), Arc::clone(&there), Arc::clone(&keys));
        let thread = std::thread::spawn(move || {
            let one = || (IT, Arc::clone(&keyboard) as Arc<dyn HearsKeys>);
            let keyboards = || if is_there.load(Ordering::Relaxed) { vec![one()] } else { Vec::new() };
            run(&on, &with, &keyboards);
        });
        Rig { state, press, keys, there, presses, running: Some(Running(thread)) }
    }

    impl Rig {
        fn is_open(&self) -> bool {
            self.keys.open.load(Ordering::SeqCst) == 1
        }
        fn brightness(&self) -> i32 {
            (lock(&self.state.config).brightness * 100.0).round() as i32
        }
    }

    impl Drop for Rig {
        fn drop(&mut self) {
            if let Some(running) = self.running.take() {
                running.stop(&self.state);
            }
            self.presses.close();
        }
    }

    fn up(key: &str) -> serde_json::Value {
        json!([{ "id": "k1", "key": key, "do": { "action": "brightness_up" } }])
    }

    #[test]
    fn a_keyboard_is_listened_to_only_while_someone_wants_its_keys() {
        let rig = rig("heard-open", json!([{ "id": "k1", "key": "Ctrl+Alt+Up", "do": { "action": "brightness_up" } }]));
        std::thread::sleep(Duration::from_millis(50));
        assert!(!rig.is_open(), "no hotkey has one of its keys");
        let set = |key: &str| {
            lock(&rig.state.config).hotkeys[0].key = key.into();
            settings_changed(&rig.state);
        };
        set("G1");
        until("it listens", || rig.is_open());
        set("F13");
        until("it lets go", || !rig.is_open());
        // A page that waits for a key hears of it instead of the hotkeys.
        set("G1");
        until("it listens again", || rig.is_open());
        let mut page = rig.state.hotkeys.heard.page_waits();
        rig.press.send((G2, true)).unwrap();
        until("the page is told", || page.has_changed().unwrap());
        assert_eq!(page.borrow_and_update().map(|k| k.to_string()).as_deref(), Some("G2"));
        rig.press.send((G1, true)).unwrap();
        until("the page is told", || page.has_changed().unwrap());
        drop(page);
        assert_eq!(rig.brightness(), 20, "nothing happens while the page waits");
        // Unplugged.
        rig.there.store(false, Ordering::Relaxed);
        rig.state.hotkeys.heard.look_again();
        until("it is let go", || !rig.is_open());
    }

    #[test]
    fn a_press_does_what_its_hotkey_is_for_and_a_held_key_goes_on() {
        let rig = rig("heard-press", up("G1"));
        until("it listens", || rig.is_open());
        rig.press.send((G2, true)).unwrap();
        rig.press.send((G1, true)).unwrap();
        rig.press.send((G1, false)).unwrap();
        until("one step", || rig.brightness() == 30);
        // Let go in time: that was all.
        std::thread::sleep(HELD + REPEAT);
        assert_eq!(rig.brightness(), 30);
        rig.press.send((G1, true)).unwrap();
        until("it goes on while the key is held", || rig.brightness() >= 60);
        assert!(is_down(&rig.state, &Hotkey::of_heard(G1, None)));
        rig.press.send((G1, false)).unwrap();
        until("it is up", || !is_down(&rig.state, &Hotkey::of_heard(G1, None)));
        std::thread::sleep(REPEAT * 2);
        let then = rig.brightness();
        std::thread::sleep(REPEAT * 3);
        assert_eq!(rig.brightness(), then);
    }

    #[test]
    fn every_notch_of_the_dial_counts() {
        let rig = rig("heard-turn", up("DialRight"));
        until("it listens", || rig.is_open());
        for _ in 0..6 {
            rig.press.send((TURN, true)).unwrap();
            rig.press.send((TURN, false)).unwrap();
        }
        until("six steps", || rig.brightness() == 80);
    }

    #[test]
    fn while_the_hotkeys_pause_a_press_does_nothing() {
        let rig = rig("heard-pause", up("G1"));
        until("it listens", || rig.is_open());
        lock(&rig.state.hotkeys.asked).paused = Some(Instant::now() + Duration::from_secs(20));
        rig.press.send((G1, true)).unwrap();
        rig.press.send((G1, false)).unwrap();
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(rig.brightness(), 20);
    }

    #[test]
    fn a_keyboard_that_cannot_be_read_is_known_and_tried_again() {
        let rig = rig("heard-silent", json!([]));
        rig.keys.broken.store(true, Ordering::SeqCst);
        lock(&rig.state.config).hotkeys = serde_json::from_value(up("G1")).unwrap();
        settings_changed(&rig.state);
        let silent = || lock(&rig.state.hotkeys.heard.silent).contains(&IT);
        until("it is known", silent);
        rig.keys.broken.store(false, Ordering::SeqCst);
        until("it listens", || rig.is_open());
        assert!(!silent());
    }

    #[test]
    fn a_press_is_for_the_hotkey_with_its_modifiers_or_the_one_with_the_key_alone() {
        let want = |id: &str, key: &str| Wanted {
            id: id.into(),
            key: Hotkey::parse(key).unwrap().unwrap(),
            action: crate::quick::Action::ProfileNext,
        };
        let asked = Asked { wanted: vec![want("k1", "G1"), want("k2", "Ctrl+G1"), want("k3", "Ctrl+G2"), want("k4", "Ctrl+G")], ..Asked::default() };
        let id = |pressed: &str| meant(&asked.wanted, &Hotkey::read(pressed).unwrap().unwrap()).map(|w| w.id.as_str());
        assert_eq!(id("G1"), Some("k1"));
        assert_eq!(id("Ctrl+G1"), Some("k2"));
        // Shift held in a game.
        assert_eq!(id("Shift+G1"), Some("k1"));
        assert_eq!(id("Ctrl+Shift+G1"), Some("k1"));
        assert_eq!((id("Ctrl+G2"), id("G2")), (Some("k3"), None));
    }

    #[test]
    fn a_held_button_of_a_stick_goes_ten_steps_at_most_and_stops_when_nothing_changes() {
        use crate::quick::Done;
        use std::time::UNIX_EPOCH;
        let at = |s: u64| UNIX_EPOCH + Duration::from_secs(s);
        let step = |s: u64, p: u32| -> Step { (at(s), Ok(Done::Volume(Some(p)))) };
        assert!(goes_on(1, Some(&step(1, 22)), Some(&step(1, 22))), "the first step isn't done yet");
        assert!(goes_on(9, Some(&step(1, 22)), Some(&step(2, 24))));
        assert!(!goes_on(AT_MOST, Some(&step(1, 22)), Some(&step(2, 24))), "ten steps are the most");
        assert!(!goes_on(3, Some(&step(1, 100)), Some(&step(2, 100))), "at the end of the scale");
        assert!(goes_on(1, None, Some(&step(2, 24))));
    }
}
