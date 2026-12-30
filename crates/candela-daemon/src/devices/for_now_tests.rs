//! What profiles set on a mouse for now: the notes and the way back, with a made-up
//! mouse that forgets, sleeps, refuses and saves everything at once, and made-up times.

use super::for_now::*;
use super::*;
use candela_core::virtual_mouse::MouseSettings;
use serde_json::json;

/// What a test sees of the mouse, and does to it.
#[derive(Default)]
struct Fake {
    settings: MouseSettings,
    /// Asleep, off or out of range.
    away: bool,
    /// Reading shows its memory, not what it works with.
    reads_memory: bool,
    /// Writes of this option fail.
    fails: Option<&'static str>,
    back: u32,
    reads: u32,
    /// Everything it was told: the option, the value, and whether it was a save.
    sent: Vec<(String, Value, bool)>,
}

impl Fake {
    fn now(&self, key: &str) -> Value {
        let mut s = self.settings.clone();
        s.read();
        s.options().into_iter().find(|o| o.key == key).unwrap().value
    }

    /// It lost power, and what was set for now with it.
    fn slept(&mut self) {
        self.settings.power_off();
        self.back += 1;
    }

    /// What it was told since the last look.
    fn sets(&mut self) -> Vec<String> {
        std::mem::take(&mut self.sent).into_iter().map(|(k, v, save)| format!("{k}={v}{}", if save { " saved" } else { "" })).collect()
    }
}

/// Each locks it for itself: two in one statement mustn't wait for each other.
fn sets(m: &Mutex<Fake>) -> Vec<String> {
    m.lock().unwrap().sets()
}

fn now(m: &Mutex<Fake>, key: &str) -> Value {
    m.lock().unwrap().now(key)
}

fn reads(m: &Mutex<Fake>) -> u32 {
    m.lock().unwrap().reads
}

struct Mouse {
    info: DeviceInfo,
    fake: Arc<Mutex<Fake>>,
}

fn mouse(id: &str) -> (Mouse, Arc<Mutex<Fake>>) {
    let fake = Arc::new(Mutex::new(Fake::default()));
    (Mouse::with(id, &fake), fake)
}

impl Mouse {
    fn with(id: &str, fake: &Arc<Mutex<Fake>>) -> Self {
        let info = DeviceInfo { id: id.into(), ..VirtualDevice::mouse("m", "Mouse").info().clone() };
        Self { info, fake: Arc::clone(fake) }
    }

    fn set(&mut self, key: &str, value: &Value, save: bool) -> DeviceResult<()> {
        let mut f = self.fake.lock().unwrap();
        if f.away || f.fails == Some(key) {
            return Err(DeviceError::Protocol("no answer".into()));
        }
        f.settings.set(key, value, save)?;
        f.sent.push((key.into(), value.clone(), save));
        Ok(())
    }
}

impl Device for Mouse {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }
    fn zones(&self) -> &[ZoneInfo] {
        &[]
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities::live(60.0)
    }
    fn start(&mut self) -> DeviceResult<()> {
        Ok(())
    }
    fn write_frame(&mut self, _: &[Rgb]) -> DeviceResult<()> {
        Ok(())
    }
    fn stop(&mut self) -> DeviceResult<()> {
        Ok(())
    }
    fn options(&self) -> Vec<DeviceOption> {
        let f = self.fake.lock().unwrap();
        let mut list = f.settings.options();
        if f.reads_memory {
            list.iter_mut().for_each(|o| o.value = f.settings.saved(&o.key).cloned().unwrap());
        }
        list
    }
    fn set_option(&mut self, key: &str, value: &Value) -> DeviceResult<()> {
        self.set(key, value, true)
    }
    fn set_option_for_now(&mut self, key: &str, value: &Value) -> DeviceResult<()> {
        self.set(key, value, false)
    }
    fn refresh(&mut self) -> DeviceResult<()> {
        let mut f = self.fake.lock().unwrap();
        f.reads += 1;
        if f.away {
            return Err(DeviceError::Protocol("asleep".into()));
        }
        f.settings.read();
        Ok(())
    }
    fn times_back(&self) -> u32 {
        self.fake.lock().unwrap().back
    }
    /// `one:cable` and `one:radio` are the same mouse.
    fn itself(&self) -> String {
        self.info.id.split(':').next().unwrap().into()
    }
}

fn wish(id: &str, values: Value) -> Wishes {
    let values: Values = serde_json::from_value(values).unwrap();
    Wishes::from([(id.to_string(), values)])
}

/// A device's thread, as far as this goes, on a clock of the test's own.
struct Thread {
    device: Mouse,
    keeper: Keeper,
}

struct Bench {
    store: ForNow,
    now: Instant,
}

impl Bench {
    fn new() -> Self {
        Self { store: ForNow::default(), now: Instant::now() }
    }

    fn thread(&self, device: Mouse) -> Thread {
        self.store.know(&device.info.id, &device.itself());
        let mut keeper = Keeper::default();
        keeper.tell(self.now);
        Thread { device, keeper }
    }

    /// `seconds` pass, with a round every second.
    fn pass(&mut self, t: &mut Thread, seconds: u64) {
        for _ in 0..seconds {
            self.now += Duration::from_secs(1);
            t.keeper.round(&self.store, &mut t.device, self.now);
        }
    }

    /// A profile that wants this runs.
    fn runs(&mut self, t: &mut Thread, wish: Wishes) {
        if self.store.want(wish, self.now) {
            t.keeper.tell(self.now);
        }
    }

    fn state(&self, id: &str) -> &'static str {
        self.store.progress(id, &[id]).state
    }
}

#[test]
fn a_profiles_values_are_set_once_it_stayed_and_the_own_ones_come_back() {
    let (device, m) = mouse("one");
    let mut b = Bench::new();
    let mut t = b.thread(device);
    b.runs(&mut t, wish("one", json!({ "dpi_1": 1000, "polling_rate": "4000 Hz" })));
    assert_eq!(b.state("one"), "waiting");
    b.pass(&mut t, 1);
    assert_eq!(reads(&m), 0, "nothing before the profile stayed");
    b.pass(&mut t, 2);
    assert_eq!(sets(&m), ["dpi_1=1000", "polling_rate=\"4000 Hz\""]);
    assert_eq!(b.state("one"), "applied");
    assert_eq!(b.store.own("one"), Values::from([("dpi_1".into(), json!(400)), ("polling_rate".into(), json!("1000 Hz"))]));

    // Another one: what the first one set isn't taken for the mouse's own.
    b.runs(&mut t, wish("one", json!({ "dpi_1": 2000 })));
    b.pass(&mut t, 3);
    assert_eq!(sets(&m), ["dpi_1=2000", "polling_rate=\"1000 Hz\""]);
    assert_eq!(b.store.own("one"), Values::from([("dpi_1".into(), json!(400))]));

    // One that sets nothing on it.
    b.runs(&mut t, Wishes::new());
    b.pass(&mut t, 3);
    assert_eq!(sets(&m), ["dpi_1=400"]);
    assert!(!b.store.holds("one"));
    // From then on it is left alone.
    let before = reads(&m);
    b.pass(&mut t, 300);
    assert_eq!(reads(&m), before);
}

#[test]
fn switching_there_and_back_quickly_sends_nothing() {
    let (device, m) = mouse("one");
    let mut b = Bench::new();
    let mut t = b.thread(device);
    b.runs(&mut t, Wishes::new());
    b.pass(&mut t, 5);
    b.runs(&mut t, wish("one", json!({ "dpi_1": 1000 })));
    b.pass(&mut t, 1);
    b.runs(&mut t, Wishes::new());
    b.pass(&mut t, 10);
    assert_eq!((reads(&m), sets(&m).len()), (0, 0));
}

#[test]
fn a_value_the_mouse_has_anyway_is_not_sent_and_may_be_changed() {
    let (device, m) = mouse("one");
    let mut b = Bench::new();
    let mut t = b.thread(device);
    b.runs(&mut t, wish("one", json!({ "dpi_1": 400.0 })));
    b.pass(&mut t, 3);
    assert_eq!(b.state("one"), "applied");
    // The maker's program sets another one: it stays, also when the profile ends.
    m.lock().unwrap().settings.set("dpi_1", &json!(555), true).unwrap();
    b.pass(&mut t, 70);
    assert_eq!(b.state("one"), "changed");
    b.runs(&mut t, Wishes::new());
    b.pass(&mut t, 3);
    assert_eq!(sets(&m), [""; 0]);
    assert_eq!(now(&m, "dpi_1"), json!(555));
}

#[test]
fn what_somebody_changed_meanwhile_stays_until_the_profile_starts_again() {
    let (device, m) = mouse("one");
    let mut b = Bench::new();
    let mut t = b.thread(device);
    let game = wish("one", json!({ "dpi_1": 1000, "dpi_2": 1100 }));
    b.runs(&mut t, game.clone());
    b.pass(&mut t, 3);
    m.lock().unwrap().settings.set("dpi_1", &json!(777), false).unwrap();
    sets(&m);
    b.pass(&mut t, 200);
    assert_eq!(sets(&m), [""; 0]);
    let p = b.store.progress("one", &["one"]);
    assert_eq!((p.state, p.changed), ("changed", vec!["dpi_1".to_string()]));
    // The profile ends: only the other one goes back.
    b.runs(&mut t, Wishes::new());
    b.pass(&mut t, 3);
    assert_eq!(sets(&m), ["dpi_2=800"]);
    // The next time the user's value is the mouse's own, and the profile's counts.
    b.runs(&mut t, game);
    b.pass(&mut t, 3);
    assert_eq!(sets(&m), ["dpi_1=1000", "dpi_2=1100"]);
    assert_eq!(b.store.own("one")["dpi_1"], json!(777));
}

#[test]
fn a_mouse_that_slept_gets_the_values_again_and_one_away_is_asked_now_and_then() {
    let (device, m) = mouse("one");
    let mut b = Bench::new();
    let mut t = b.thread(device);
    m.lock().unwrap().away = true;
    b.runs(&mut t, wish("one", json!({ "dpi_1": 1000 })));
    b.pass(&mut t, 62);
    assert_eq!(b.state("one"), "not_answering");
    assert_eq!(reads(&m), 5, "every 15 s");
    m.lock().unwrap().away = false;
    b.pass(&mut t, 15);
    assert_eq!((b.state("one"), sets(&m)), ("applied", vec!["dpi_1=1000".to_string()]));

    // It slept and is back: at once.
    m.lock().unwrap().slept();
    b.pass(&mut t, 1);
    assert_eq!(sets(&m), ["dpi_1=1000"]);
    assert_eq!(b.store.own("one")["dpi_1"], json!(400));

    // A sleep nobody noticed: with the next look.
    m.lock().unwrap().settings.power_off();
    b.pass(&mut t, 61);
    assert_eq!(sets(&m), ["dpi_1=1000"]);

    // The profile ends while it is off: it goes back once it answers.
    m.lock().unwrap().away = true;
    b.runs(&mut t, Wishes::new());
    b.pass(&mut t, 40);
    assert!(b.store.holds("one"));
    m.lock().unwrap().away = false;
    b.pass(&mut t, 15);
    assert_eq!(sets(&m), ["dpi_1=400"]);
    // Or it forgot by itself: nothing to send.
    b.runs(&mut t, wish("one", json!({ "dpi_1": 1000 })));
    b.pass(&mut t, 3);
    sets(&m);
    m.lock().unwrap().slept();
    b.runs(&mut t, Wishes::new());
    b.pass(&mut t, 3);
    assert_eq!((sets(&m), b.store.holds("one")), (vec![], false));
}

#[test]
fn a_setting_changed_for_good_never_saves_what_the_profile_set() {
    let (device, m) = mouse("one");
    let mut b = Bench::new();
    let mut t = b.thread(device);
    b.runs(&mut t, wish("one", json!({ "dpi_1": 1000, "dpi_2": 1100, "polling_rate": "8000 Hz" })));
    b.pass(&mut t, 3);
    sets(&m);
    let saved = |key: &str| m.lock().unwrap().settings.saved(key).cloned().unwrap();
    // Something the profile doesn't set.
    b.store.change(&mut t.device, "lift_off", &json!("High")).unwrap();
    let own = ["dpi_1=400", "dpi_2=800", "polling_rate=\"1000 Hz\"", "motion_sync=true"];
    let sent = sets(&m);
    assert_eq!(sent[..4], own, "the own values are back before the save");
    assert_eq!(sent[4..], ["lift_off=\"High\" saved", "dpi_1=1000", "dpi_2=1100", "polling_rate=\"8000 Hz\""]);
    assert_eq!((saved("dpi_1"), saved("polling_rate"), saved("motion_sync")), (json!(400), json!("1000 Hz"), json!(true)));
    // Something it does set: the user's value is in force, now and after the profile.
    b.store.change(&mut t.device, "dpi_1", &json!(650)).unwrap();
    assert_eq!((saved("dpi_1"), saved("dpi_2")), (json!(650), json!(800)));
    assert_eq!((now(&m, "dpi_1"), now(&m, "dpi_2")), (json!(650), json!(1100)));
    assert_eq!(b.state("one"), "changed");
    // And another: the first one's still is.
    b.store.change(&mut t.device, "dpi_2", &json!(850)).unwrap();
    assert_eq!((now(&m, "dpi_1"), saved("dpi_1"), saved("dpi_2")), (json!(650), json!(650), json!(850)));
    b.pass(&mut t, 130);
    assert_eq!(now(&m, "dpi_1"), json!(650));
    b.runs(&mut t, Wishes::new());
    b.pass(&mut t, 3);
    assert_eq!((now(&m, "dpi_1"), now(&m, "polling_rate")), (json!(650), json!("1000 Hz")));

    // The own values can't be put back: nothing is changed, nothing saved.
    b.runs(&mut t, wish("one", json!({ "dpi_1": 1000 })));
    b.pass(&mut t, 3);
    sets(&m);
    m.lock().unwrap().fails = Some("dpi_1");
    let e = b.store.change(&mut t.device, "lift_off", &json!("Low")).unwrap_err();
    assert!(e.to_string().contains("nothing was saved"), "{e}");
    assert_eq!((sets(&m), saved("lift_off")), (vec![], json!("High")));
}

#[test]
fn what_changes_along_with_a_value_comes_back_with_it() {
    let (device, m) = mouse("one");
    let mut b = Bench::new();
    let mut t = b.thread(device);
    // 8000 Hz turns motion sync off.
    b.runs(&mut t, wish("one", json!({ "polling_rate": "8000 Hz" })));
    b.pass(&mut t, 3);
    assert_eq!(now(&m, "motion_sync"), json!(false));
    b.pass(&mut t, 130);
    assert_eq!(sets(&m), ["polling_rate=\"8000 Hz\""], "it isn't fought over");
    // It slept: the same again.
    m.lock().unwrap().slept();
    b.pass(&mut t, 1);
    assert_eq!(sets(&m), ["polling_rate=\"8000 Hz\""]);
    // Another rate, with which it can be on.
    b.runs(&mut t, wish("one", json!({ "polling_rate": "2000 Hz" })));
    b.pass(&mut t, 3);
    assert_eq!(sets(&m), ["polling_rate=\"2000 Hz\"", "motion_sync=true"]);
    // Asked for both: said, and not tried again and again.
    b.runs(&mut t, wish("one", json!({ "polling_rate": "8000 Hz", "motion_sync": true })));
    b.pass(&mut t, 130);
    let p = b.store.progress("one", &["one"]);
    assert!(p.state == "failed" && p.error.unwrap().contains("8000 Hz"));
    b.runs(&mut t, Wishes::new());
    b.pass(&mut t, 3);
    assert_eq!((now(&m, "polling_rate"), now(&m, "motion_sync")), (json!("1000 Hz"), json!(true)));
    assert!(!b.store.holds("one"));
}

#[test]
fn a_mouse_that_only_reads_its_memory_still_gets_its_own_values_back() {
    let (device, m) = mouse("one");
    m.lock().unwrap().reads_memory = true;
    let mut b = Bench::new();
    let mut t = b.thread(device);
    b.runs(&mut t, wish("one", json!({ "dpi_1": 1000 })));
    b.pass(&mut t, 200);
    assert_eq!(sets(&m), ["dpi_1=1000"], "set once, not every minute");
    m.lock().unwrap().slept();
    b.pass(&mut t, 1);
    assert_eq!(sets(&m), ["dpi_1=1000"], "and again after it slept");
    b.runs(&mut t, Wishes::new());
    b.pass(&mut t, 3);
    assert_eq!((sets(&m), b.store.holds("one")), (vec!["dpi_1=400".to_string()], false));
}

#[test]
fn a_value_that_doesnt_get_through_is_given_up_and_still_taken_back() {
    let (device, m) = mouse("one");
    m.lock().unwrap().fails = Some("dpi_2");
    let mut b = Bench::new();
    let mut t = b.thread(device);
    b.runs(&mut t, wish("one", json!({ "dpi_1": 1000, "dpi_2": 1100 })));
    b.pass(&mut t, 60);
    assert_eq!(b.state("one"), "failed");
    assert_eq!(sets(&m), ["dpi_1=1000"]);
    let before = reads(&m);
    b.pass(&mut t, 120);
    assert!(reads(&m) - before <= 2, "only the look every minute");
    b.runs(&mut t, Wishes::new());
    b.pass(&mut t, 3);
    assert_eq!((sets(&m), b.store.holds("one")), (vec!["dpi_1=400".to_string()], false));
}

#[test]
fn after_a_crash_the_own_values_come_back_at_the_next_start() {
    let dir = std::env::temp_dir().join(format!("candela-for-now-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(JOURNAL_FILE);
    let (device, m) = mouse("one:radio");
    let game = wish("one:radio", json!({ "dpi_1": 1000, "dpi_2": 1100 }));
    let mut b = Bench { store: ForNow::new(Some(path.clone())), now: Instant::now() };
    let mut t = b.thread(device);
    b.runs(&mut t, game.clone());
    b.pass(&mut t, 3);
    sets(&m);
    drop((b, t));

    // The next run: nothing happens before it is known which profile runs.
    let mut b = Bench { store: ForNow::new(Some(path.clone())), now: Instant::now() };
    let mut t = b.thread(Mouse::with("one:radio", &m));
    b.pass(&mut t, 30);
    assert_eq!(sets(&m), [""; 0]);
    // The same game still runs: nothing to send, and the own values are still known.
    b.runs(&mut t, game.clone());
    b.pass(&mut t, 3);
    assert_eq!((sets(&m), b.state("one:radio")), (vec![], "applied"));
    assert_eq!(b.store.own("one:radio")["dpi_2"], json!(800));
    drop((b, t));

    // The next run without it, through the cable this time.
    let mut b = Bench { store: ForNow::new(Some(path.clone())), now: Instant::now() };
    let mut t = b.thread(Mouse::with("one:cable", &m));
    b.runs(&mut t, Wishes::new());
    b.pass(&mut t, 3);
    assert_eq!(sets(&m), ["dpi_1=400", "dpi_2=800"]);
    let left: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(left["devices"], json!({}));
    drop((b, t));

    // Changed while Candela didn't run, days later: the mouse's own by now.
    std::fs::write(&path, json!({ "version": 1, "devices": { "one": { "dpi_1": { "before": 400, "asked": 1000, "set": 1000 } } } }).to_string()).unwrap();
    m.lock().unwrap().settings.set("dpi_1", &json!(900), true).unwrap();
    let mut b = Bench { store: ForNow::new(Some(path.clone())), now: Instant::now() };
    let mut t = b.thread(Mouse::with("one:radio", &m));
    b.runs(&mut t, game);
    b.pass(&mut t, 3);
    assert_eq!((b.state("one:radio"), b.store.own("one:radio")["dpi_1"].clone()), ("applied", json!(900)));
    drop((b, t));

    // A journal that can't be read is set aside.
    std::fs::write(&path, "{").unwrap();
    assert!(!ForNow::new(Some(path.clone())).holds("one"));
    assert!(path.with_extension("json.bad").exists() && !path.exists());
    let _ = std::fs::remove_dir_all(&dir);
}

/// The journal is written after the store is let go: while a write waits for a slow
/// disk, every other thread is answered, and the newest notes are what stays.
#[test]
fn a_slow_journal_write_holds_nobody_up() {
    let dir = std::env::temp_dir().join(format!("candela-for-now-slow-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(JOURNAL_FILE);
    let store = Arc::new(ForNow::new(Some(path.clone())));
    let disk = store.slow_disk();
    let writers: Vec<_> = [("one:radio", "one"), ("two:radio", "two")]
        .map(|(id, name)| {
            let s = Arc::clone(&store);
            std::thread::spawn(move || s.know(id, name))
        })
        .into();
    let (tx, rx) = std::sync::mpsc::channel();
    let s = Arc::clone(&store);
    std::thread::spawn(move || {
        while s.itself("one:radio").is_none() || s.itself("two:radio").is_none() {
            std::thread::sleep(Duration::from_millis(5));
        }
        let _ = tx.send(());
    });
    let answered = rx.recv_timeout(Duration::from_secs(30));
    drop(disk);
    writers.into_iter().for_each(|w| w.join().unwrap());
    assert!(answered.is_ok(), "the store waited for the disk");
    let left: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(left["names"], json!({ "one:radio": "one", "two:radio": "two" }));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_mouse_is_the_same_on_its_cable_and_through_its_receiver() {
    let (radio, m) = mouse("one:radio");
    let mut b = Bench::new();
    let mut t = b.thread(radio);
    b.runs(&mut t, wish("one:radio", json!({ "dpi_1": 1000 })));
    b.pass(&mut t, 3);
    // It is put on its cable: the receiver has nobody any more, and it starts afresh.
    m.lock().unwrap().slept();
    sets(&m);
    let mut cable = b.thread(Mouse::with("one:cable", &m));
    b.pass(&mut cable, 1);
    assert_eq!(sets(&m), ["dpi_1=1000"]);
    assert_eq!(b.store.own("one:cable"), b.store.own("one:radio"));
    // The connection that is left goes on asking, which says nothing about the mouse.
    let (gone, away) = mouse("one:radio");
    away.lock().unwrap().away = true;
    let mut gone = b.thread(gone);
    b.pass(&mut gone, 1);
    assert_eq!(b.store.progress("one:radio", &["one:radio", "one:cable"]).state, "applied");
    // Another mouse isn't it.
    let (other, o) = mouse("two");
    let mut other = b.thread(other);
    b.pass(&mut other, 70);
    assert_eq!(o.lock().unwrap().reads, 0);
}

#[test]
fn a_device_let_go_of_has_its_own_values_and_gets_the_profiles_when_it_is_taken_back() {
    let (device, m) = mouse("one");
    let mut b = Bench::new();
    let mut t = b.thread(device);
    b.runs(&mut t, wish("one", json!({ "dpi_1": 1000 })));
    b.pass(&mut t, 3);
    sets(&m);
    b.store.let_go(&mut t.device);
    assert_eq!((sets(&m), b.store.holds("one")), (vec!["dpi_1=400".to_string()], false));
    b.store.let_go(&mut t.device);
    assert_eq!(sets(&m), [""; 0]);
    t.keeper.tell(b.now);
    b.pass(&mut t, 1);
    assert_eq!(sets(&m), ["dpi_1=1000"]);
}

#[test]
fn a_device_replaced_by_one_without_the_setting_says_so() {
    let (device, m) = mouse("one");
    let mut b = Bench::new();
    let mut t = b.thread(device);
    b.runs(&mut t, wish("one", json!({ "dpi_9": 1000, "polling_rate": "9 Hz", "lift_off": "High", "dpi_1": 500 })));
    b.pass(&mut t, 70);
    let p = b.store.progress("one", &["one"]);
    let why = p.error.unwrap();
    assert!(p.state == "failed" && why.contains("dpi_9") && why.contains("lift_off"), "{why}");
    assert_eq!(sets(&m), ["dpi_1=500"], "the rest is set, once");
}

/// The demo's mouse on a real worker thread.
#[test]
fn a_worker_sets_them_and_takes_them_back_whenever_it_lets_go() {
    let dev = VirtualDevice::mouse("mouse", "Mouse");
    let settings = dev.mouse_settings().unwrap();
    let id = dev.info().id.clone();
    let is = |dpi: u32, when: &str| {
        let until = Instant::now() + Duration::from_secs(30);
        loop {
            let mut s = settings.lock().unwrap().clone();
            s.read();
            if s.options()[1].value == json!(dpi) {
                return;
            }
            assert!(Instant::now() < until, "{when}: {}", s.options()[1].value);
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    let (mailbox, status, for_now) = (Arc::new(Mailbox::default()), Arc::default(), Arc::new(ForNow::default()));
    let shared = worker::Shared {
        mailbox: Arc::clone(&mailbox),
        status: Arc::clone(&status),
        timing: Timing::NORMAL,
        wake: Arc::default(),
        for_now: Arc::clone(&for_now),
        still: Arc::default(),
    };
    let thread = std::thread::spawn(move || worker::run(Box::new(dev), shared, false, false));
    // (Wanted long enough ago to count.)
    let wants = |wish: Wishes| {
        assert!(for_now.want(wish, Instant::now().checked_sub(SETTLE).unwrap()));
        mailbox.post_command(Command::ForNow);
    };
    wants(wish(&id, json!({ "dpi_2": 1600 })));
    is(1600, "the profile runs");
    mailbox.post_command(Command::Pause);
    is(800, "paused");
    mailbox.post_command(Command::Resume);
    is(1600, "resumed");
    // The user changes something for good, through the worker.
    let (reply, rx) = mpsc::channel();
    mailbox.post_command(Command::SetOption { key: "lift_off".into(), value: json!("High"), reply });
    rx.recv_timeout(Duration::from_secs(30)).unwrap().unwrap();
    let saved = |key: &str| settings.lock().unwrap().saved(key).cloned().unwrap();
    assert_eq!(saved("lift_off"), json!("High"));
    assert_eq!(saved("dpi_2"), json!(800));
    is(1600, "after the change");
    // The PC sleeps, and the mouse forgets.
    let (reply, rx) = mpsc::channel();
    mailbox.post_command(Command::Suspend { reply });
    rx.recv_timeout(Duration::from_secs(30)).unwrap();
    settings.lock().unwrap().power_off();
    mailbox.post_command(Command::Wake);
    is(1600, "woken");
    // The service ends.
    let (reply, rx) = mpsc::channel();
    mailbox.post_command(Command::HandBackFans { reply });
    rx.recv_timeout(Duration::from_secs(30)).unwrap();
    is(800, "the service ends");
    mailbox.stop();
    thread.join().unwrap();
    assert!(!for_now.holds(&id));
}
