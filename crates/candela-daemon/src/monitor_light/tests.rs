//! The monitors' brightness against monitors that hang, answer nonsense, or go away.

use super::*;
use candela_displays::{Demo, Monitor, NONSENSE};
use std::sync::atomic::{AtomicBool, Ordering};

const ONE: &str = "demo-display-1";
const TWO: &str = "demo-display-2";
/// How long a monitor may take: here, and where the test waits for something else.
const SHORT: Duration = Duration::from_millis(300);
const LONG: Duration = Duration::from_secs(20);
/// The time between two writes.
const PAUSE: Duration = Duration::from_millis(40);

/// The demo's monitors (70 of 100, and 102 of 255), each misbehaving as the test says.
#[derive(Default)]
struct Fake {
    demo: Demo,
    /// Those that don't come back from a call until this is off again.
    hang: Mutex<Vec<&'static str>>,
    let_go: Condvar,
    away: Mutex<Vec<&'static str>>,
    nonsense: AtomicBool,
    reads: Mutex<Vec<String>>,
    writes: Mutex<Vec<(String, u32, Instant)>>,
}

impl Fake {
    fn wait(&self, id: &str) {
        let mut hang = lock(&self.hang);
        while hang.contains(&id) {
            hang = self.let_go.wait(hang).unwrap();
        }
    }

    fn hangs(&self, list: &[&'static str]) {
        *lock(&self.hang) = list.to_vec();
        self.let_go.notify_all();
    }

    fn written(&self, id: &str) -> Vec<u32> {
        lock(&self.writes).iter().filter(|w| w.0 == id).map(|w| w.1).collect()
    }
}

impl Lights for Fake {
    fn monitors(&self) -> Vec<Monitor> {
        let away = lock(&self.away);
        self.demo.monitors().into_iter().filter(|m| !away.contains(&m.id.as_str())).collect()
    }

    fn read(&self, id: &str) -> Result<Light, String> {
        lock(&self.reads).push(id.into());
        self.wait(id);
        if lock(&self.away).contains(&id) {
            return Err(NOT_THERE.into());
        }
        if self.nonsense.load(Ordering::SeqCst) {
            return Err(NONSENSE.into());
        }
        self.demo.read(id)
    }

    fn write(&self, id: &str, value: u32) -> Result<(), String> {
        lock(&self.writes).push((id.into(), value, Instant::now()));
        self.wait(id);
        if lock(&self.away).contains(&id) {
            return Err(NOT_THERE.into());
        }
        self.demo.write(id, value)
    }
}

fn monitors(limit: Duration) -> (Arc<MonitorLight>, Arc<Fake>) {
    let fake = Arc::new(Fake::default());
    (MonitorLight::with(Arc::clone(&fake) as Arc<dyn Lights>, limit, PAUSE), fake)
}

/// Waits until `n` writes to `id` have begun.
fn begun(fake: &Fake, id: &str, n: usize) {
    while fake.written(id).len() < n {
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Waits until `id`'s thread has nothing left to do.
fn done(light: &MonitorLight, id: &str) {
    let until = Instant::now() + Duration::from_secs(30);
    while lock(&light.all).get(id).is_some_and(|one| one.working) {
        assert!(Instant::now() < until, "{id} is still at work");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn levels(light: &Arc<MonitorLight>) -> Vec<Option<u32>> {
    light.shown(false).into_iter().map(|m| m.level).collect()
}

#[test]
fn a_change_is_one_write_on_the_monitors_own_scale() {
    let (light, fake) = monitors(LONG);
    assert_eq!(levels(&light), [None, None]);
    assert!(lock(&fake.reads).is_empty(), "nothing is asked of a monitor for nothing");
    assert_eq!((light.read(ONE), light.read(TWO)), (Ok(70), Ok(40)));
    assert_eq!((light.set(TWO, 60), light.set(ONE, 70), light.set(ONE, 500)), (Ok(60), Ok(70), Ok(100)));
    assert_eq!((fake.written(ONE), fake.written(TWO)), (vec![100], vec![153]), "none for the value it has");
    assert_eq!(light.set_all(20), Ok(vec![20, 20]));
    assert_eq!((fake.written(ONE), fake.written(TWO)), (vec![100, 20], vec![153, 51]));
}

#[test]
fn while_a_slider_moves_the_newest_value_wins_at_its_pace() {
    let (light, fake) = monitors(LONG);
    light.read(ONE).unwrap();
    fake.hangs(&[ONE]);
    let ask = |percent| light.ask(ONE, |one| one.wish = Some(percent)).unwrap();
    ask(10);
    begun(&fake, ONE, 1);
    [20, 30, 40, 50].into_iter().for_each(ask);
    assert_eq!(levels(&light)[0], Some(50), "shown as it will be");
    fake.hangs(&[]);
    done(&light, ONE);
    assert_eq!(fake.written(ONE), [10, 50]);
    let writes = lock(&fake.writes);
    assert!(writes[1].2 - writes[0].2 >= PAUSE, "{writes:?}");
}

#[test]
fn a_monitor_that_hangs_holds_nobody_up_and_comes_back() {
    let (light, fake) = monitors(SHORT);
    light.shown(true);
    fake.hangs(&[ONE]);
    assert_eq!(light.set(ONE, 10), Err(NO_ANSWER.into()));
    // Its call is still out: it is asked nothing more, and the other goes on.
    let since = Instant::now();
    assert_eq!(light.read(ONE), Err(NO_ANSWER.into()));
    assert_eq!(light.set_all(50), Ok(vec![50]));
    assert_eq!(light.step(true), Ok(vec![60]));
    done(&light, TWO);
    let shown = light.shown(true);
    assert!(since.elapsed() < SHORT, "nobody waits for it any more");
    assert_eq!((shown[0].level, shown[0].error.as_deref(), shown[1].level), (None, Some(NO_ANSWER), Some(60)));
    assert_eq!(fake.written(ONE).len(), 1);

    fake.hangs(&[]);
    done(&light, ONE);
    assert_eq!(light.read(ONE), Ok(10), "the write got there in the end");
    assert_eq!(light.set_all(30), Ok(vec![30, 30]));
}

#[test]
fn nonsense_and_a_monitor_unplugged_in_the_middle_are_said() {
    let (light, fake) = monitors(LONG);
    fake.nonsense.store(true, Ordering::SeqCst);
    assert_eq!(light.set(ONE, 10), Err(NONSENSE.into()));
    assert!(lock(&fake.writes).is_empty(), "nothing is set on a scale nobody knows");
    assert_eq!(light.set_all(10), Err(NONE_ANSWERS.into()));
    assert_eq!(light.step(false), Err(NONE_ANSWERS.into()));
    fake.nonsense.store(false, Ordering::SeqCst);
    assert_eq!(light.set(ONE, 10), Ok(10));

    // Its cable comes off while a value is on its way.
    fake.hangs(&[ONE]);
    std::thread::scope(|s| {
        let set = s.spawn(|| light.set(ONE, 90));
        begun(&fake, ONE, 2);
        lock(&fake.away).push(ONE);
        fake.hangs(&[]);
        assert_eq!(set.join().unwrap(), Err(NOT_THERE.into()));
    });
    done(&light, ONE);
    assert_eq!(light.shown(false).into_iter().map(|m| m.id).collect::<Vec<_>>(), [TWO]);
    assert!(!lock(&light.all).contains_key(ONE), "what was known of it is forgotten");
    lock(&fake.away).clear();
    assert_eq!(light.read(ONE), Ok(10));
}

#[test]
fn steps_go_by_ten_from_what_each_monitor_has() {
    assert_eq!([0, 5, 42, 90, 95, 100].map(|l| stepped(l, true)), [10, 10, 50, 100, 100, 100]);
    assert_eq!([100, 95, 42, 10, 7, 0].map(|l| stepped(l, false)), [90, 90, 40, 0, 0, 0]);
    let (light, fake) = monitors(LONG);
    assert_eq!(light.step(true), Ok(vec![80, 50]), "asked first: nothing is known yet");
    assert_eq!(light.step(true), Ok(vec![90, 60]), "from there, set already or not");
    done(&light, ONE);
    done(&light, TWO);
    assert_eq!(levels(&light), [Some(90), Some(60)]);
    assert_eq!(lock(&fake.reads).len(), 2, "each was read once");
}

#[test]
fn a_page_asks_again_only_for_what_is_old() {
    let (light, fake) = monitors(LONG);
    light.shown(true);
    light.shown(true);
    assert_eq!(lock(&fake.reads).len(), 2);
    // The monitor's own buttons, and a while later.
    fake.demo.write(ONE, 15).unwrap();
    lock(&light.all).get_mut(ONE).unwrap().at = Instant::now().checked_sub(FRESH);
    assert_eq!(light.shown(true)[0].level, Some(15));
    assert_eq!(lock(&fake.reads).len(), 3);
    // And again: what it had is asked for, and it has it no more.
    fake.demo.write(ONE, 90).unwrap();
    lock(&light.all).get_mut(ONE).unwrap().at = Instant::now().checked_sub(SAME_FRESH);
    assert_eq!((light.set(ONE, 15), fake.written(ONE)), (Ok(15), vec![15]));
}
