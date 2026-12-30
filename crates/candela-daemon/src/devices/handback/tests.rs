//! Devices handed back: let go of as turned-off ones are, closed, and left alone by
//! scans (user's and automatic), the presence check and waking up until they are
//! taken back; then opened as if just found, also after a worker slow to let go;
//! hardware plugged in elsewhere meanwhile, and memory sticks that each go alone.

use super::super::testing::{FAST, FakeOpenRgb, Flaky, SharedLog};
use super::super::*;
use super::{Seen, claim};
use crate::handback::Handed;
use candela_core::DeviceKind;

fn wait_until(what: &str, mut ok: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !ok() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn handed(ids: &[&str]) -> Handed {
    Handed {
        ids: ids.iter().map(|s| s.to_string()).collect(),
        ..Default::default()
    }
}

fn snap(m: &DeviceManager, id: &str) -> DeviceSnapshot {
    m.snapshot()
        .into_iter()
        .find(|d| d.info.id == id)
        .unwrap_or_else(|| panic!("{id} isn't listed"))
}

fn running(m: &DeviceManager, id: &str) -> bool {
    m.lock().iter().any(|d| d.info.id == id && d.running())
}

fn started(m: &DeviceManager, id: &str) -> bool {
    running(m, id) && snap(m, id).status.state == WorkerState::Running
}

/// Manages the device's pump at 60 %, to be left at 100 % on exit, as a fan tick
/// does.
fn manage_pump(m: &DeviceManager, id: &str) {
    let request = FanRequest {
        device: id.into(),
        sets: vec![("pump".into(), FanSet::Duty(60.0))],
        exit: vec![("pump".into(), Some(FanSet::Duty(100.0)))],
        owed: false,
    };
    let reply = m
        .fan_tick(vec![request], Duration::from_secs(1))
        .remove(0)
        .1;
    assert!(reply.is_ok_and(|r| !r.paused));
}

fn last_three(log: &SharedLog) -> Vec<String> {
    let l = log.lock().unwrap();
    l.order[l.order.len().saturating_sub(3)..].to_vec()
}

fn demo() -> (Config, Overrides) {
    let cfg = Config {
        demo: true,
        ..Default::default()
    };
    let ov = Overrides {
        no_hid: true,
        ..Default::default()
    };
    (cfg, ov)
}

#[test]
fn handing_back_lets_go_as_turning_off_does_and_closes_the_device() {
    let m = DeviceManager::with_timing(FAST);
    // Demo mode keeps the devices added here (as demo ones) through scans.
    let (mut cfg, ov) = demo();
    let (off, off_log) = Flaky::new("test:off");
    let (back, back_log) = Flaky::new("test:back");
    m.adopt(Box::new(off), &DeviceSettings::default());
    m.adopt(Box::new(back), &DeviceSettings::default());
    wait_until("both run", || {
        started(&m, "test:off") && started(&m, "test:back")
    });
    manage_pump(&m, "test:off");
    manage_pump(&m, "test:back");
    // One turned off (its "Use" switch, then a scan), the other handed back.
    cfg.devices.insert(
        "test:off".into(),
        DeviceSettings {
            enabled: false,
            ..Default::default()
        },
    );
    m.scan(&cfg, &ov, &[], &ScanKind::User);
    assert!(
        m.set_handed(handed(&["test:back"])).is_empty(),
        "nothing still letting go"
    );
    // The same: the fans' exit settings, then the driver's stop().
    let let_go = ["fan pump Duty(100.0)", "fan pump Release", "stop"];
    assert_eq!(last_three(&off_log), let_go);
    assert_eq!(last_three(&back_log), let_go, "handed back as turned off");
    for (id, log) in [("test:off", &off_log), ("test:back", &back_log)] {
        assert!(!running(&m, id));
        assert_eq!(
            Arc::strong_count(log),
            1,
            "{id}: its worker ended and closed it"
        );
        let s = snap(&m, id);
        assert_eq!(
            (s.status.state, s.status.health),
            (WorkerState::Stopped, Health::Off)
        );
    }
    assert!(snap(&m, "test:back").handed_back);
    assert!(
        !snap(&m, "test:off").handed_back,
        "turned off, not handed back"
    );
    m.stop_all();
}

#[test]
fn a_device_handed_back_stays_closed_through_scans_until_it_is_taken_back() {
    let m = DeviceManager::with_timing(FAST);
    let (cfg, ov) = demo();
    m.rescan(&cfg, &ov, &[]);
    let hub = "virtual:hub";
    wait_until("the hub runs", || started(&m, hub));
    let n = m.len();
    m.set_handed(handed(&[hub]));
    assert!(!running(&m, hub));
    // A user's scan, and the presence check's after a device was plugged in.
    m.scan(&cfg, &ov, &[], &ScanKind::User);
    let plugged = BTreeSet::from(["/dev/hidraw7".to_string()]);
    m.scan(&cfg, &ov, &[], &ScanKind::Auto { new: plugged });
    assert!(
        !m.reconnect_due(Instant::now(), &HashSet::new(), true),
        "nothing to look for"
    );
    // Waking from sleep (with or without notice) starts only what runs.
    m.wake_all();
    m.restart_all();
    std::thread::sleep(Duration::from_millis(30));
    assert!(!running(&m, hub), "still closed");
    assert_eq!(m.len(), n, "still listed");
    let s = snap(&m, hub);
    assert!(s.handed_back);
    assert_eq!(
        (s.status.state, s.status.health),
        (WorkerState::Stopped, Health::Off)
    );
    // The other devices run on.
    assert!(
        m.snapshot()
            .iter()
            .filter(|d| d.info.id != hub)
            .all(|d| running(&m, &d.info.id))
    );
    // Taken back: the next scan opens and starts it as if it had just been found.
    m.set_handed(Handed::default());
    m.rescan(&cfg, &ov, &[]);
    wait_until("the hub runs again", || started(&m, hub));
    assert!(!snap(&m, hub).handed_back);
    assert_eq!(m.len(), n);
    m.stop_all();
}

#[test]
fn a_device_handed_back_while_unplugged_is_not_opened_when_it_comes_back() {
    let m = DeviceManager::with_timing(FAST);
    let origin = |path: &str| Origin::Hid {
        path: path.into(),
        ids: (0x0cf2, 0xa102),
        experimental: true,
        rule: None,
    };
    let (dev, _log) = Flaky::new("test:hub");
    m.adopt_as(
        Box::new(dev),
        &DeviceSettings::default(),
        origin("/dev/hidraw7"),
    );
    wait_until("running", || started(&m, "test:hub"));
    // Unplugged: its worker ends, to be opened again when it is back.
    m.mark_vanished(&HashSet::new());
    m.mark_vanished(&HashSet::new());
    wait_until("let go", || {
        snap(&m, "test:hub").status.health == Health::Reconnecting
    });
    let ids = HashSet::from([(0x0cf2, 0xa102)]);
    assert!(m.reconnect_due(Instant::now(), &ids, false));
    m.set_handed(handed(&["test:hub"]));
    assert!(
        !m.reconnect_due(Instant::now(), &ids, false),
        "not looked for"
    );
    assert_eq!(snap(&m, "test:hub").status.health, Health::Off);
    // Plugged in again, a scan (automatic, then the user's) finds it anyway: it is
    // closed at once, never started, and stays listed as handed back.
    let find = |user: bool| {
        let (dev, log) = Flaky::new("test:hub");
        let found = Found {
            device: Box::new(dev),
            source: DeviceSource::Hid,
            origin: origin("/dev/hidraw9"),
        };
        m.settle(
            vec![found],
            &Config::default(),
            user,
            &HashMap::new(),
            None,
            &mut Vec::new(),
        );
        log
    };
    for user in [false, true] {
        let log = find(user);
        assert_eq!(Arc::strong_count(&log), 1, "closed again");
        assert_eq!(log.lock().unwrap().starts, 0);
    }
    assert_eq!(m.len(), 1);
    assert!(snap(&m, "test:hub").handed_back);
    // Taken back: found again, it starts.
    m.set_handed(Handed::default());
    let log = find(false);
    wait_until("started", || log.lock().unwrap().starts == 1);
    m.stop_all();
}

#[test]
fn an_openrgb_device_handed_back_is_not_opened_when_the_server_lists_it_again() {
    const GPU: [&str; 4] = [
        "openrgb:127.0.0.1:6742:serial-G1",
        "GPU",
        "I2C: /dev/i2c-3, address 0x67",
        "G1",
    ];
    let server = FakeOpenRgb::new(&[GPU]);
    let m = server.manager();
    let cfg = Config {
        openrgb: vec![crate::config::OpenRgbServer {
            host: "127.0.0.1".into(),
            port: 6742,
            enabled: true,
        }],
        ..Default::default()
    };
    let ov = Overrides {
        no_hid: true,
        ..Default::default()
    };
    let starts = || {
        server
            .made(GPU[0])
            .iter()
            .map(|l| l.lock().unwrap().starts)
            .collect::<Vec<_>>()
    };
    m.scan(&cfg, &ov, &[], &ScanKind::User);
    wait_until("the GPU runs", || starts() == [1]);
    m.set_handed(handed(&[GPU[0]]));
    assert_eq!(server.made(GPU[0])[0].lock().unwrap().stops, 1, "let go");
    // A user's scan asks the server again, which lists it: that copy is never
    // started.
    m.scan(&cfg, &ov, &[], &ScanKind::User);
    m.scan(
        &cfg,
        &ov,
        &[],
        &ScanKind::Auto {
            new: BTreeSet::new(),
        },
    );
    assert_eq!(starts(), [1, 0]);
    assert!(!running(&m, GPU[0]));
    assert_eq!(m.len(), 1);
    // Taken back: the next user's scan opens it.
    m.set_handed(Handed::default());
    m.scan(&cfg, &ov, &[], &ScanKind::User);
    wait_until("the GPU runs again", || starts() == [1, 0, 1]);
    m.stop_all();
}

const GPU: [&str; 4] = [
    "openrgb:127.0.0.1:6742:serial-G1",
    "GPU",
    "I2C: /dev/i2c-3, address 0x67",
    "G1",
];

fn openrgb_server() -> Config {
    Config {
        openrgb: vec![crate::config::OpenRgbServer {
            host: "127.0.0.1".into(),
            port: 6742,
            enabled: true,
        }],
        ..Default::default()
    }
}

#[test]
fn taken_back_while_its_worker_still_lets_go_it_stays_listed_and_opens_after() {
    let server = FakeOpenRgb::new(&[GPU]);
    let m = server.manager();
    let cfg = openrgb_server();
    let ov = Overrides {
        no_hid: true,
        ..Default::default()
    };
    let starts = || {
        server
            .made(GPU[0])
            .iter()
            .map(|l| l.lock().unwrap().starts)
            .collect::<Vec<_>>()
    };
    m.scan(&cfg, &ov, &[], &ScanKind::User);
    wait_until("the GPU runs", || starts() == [1]);
    server.made(GPU[0])[0].lock().unwrap().slow_stop = Some(Duration::from_millis(600));
    // Handed back: its worker is slow to let go, and says so until it has.
    assert_eq!(m.set_handed(handed(&[GPU[0]])), [r#""GPU""#], "in quotes, as OpenRGB names it");
    let s = snap(&m, GPU[0]);
    assert_eq!(
        (s.status.state, s.status.health),
        (WorkerState::Stopping, Health::Off)
    );
    // Taken back at once, then a user's scan: the server isn't asked while the
    // old worker has the device, and the device stays listed.
    m.set_handed(Handed::default());
    m.scan(&cfg, &ov, &[], &ScanKind::User);
    assert_eq!(starts(), [1], "never opened twice");
    let s = snap(&m, GPU[0]);
    assert_eq!(
        (s.status.state, s.status.health),
        (WorkerState::Stopping, Health::Reconnecting)
    );
    assert!(!s.handed_back);
    assert!(
        !m.reconnect_due(Instant::now(), &HashSet::new(), false),
        "not while its old worker has it"
    );
    // Once that worker has ended (whatever it said last): looked for at once, by
    // an automatic scan too, and opened.
    wait_until("let go", || m.letting_go().is_empty());
    let s = snap(&m, GPU[0]);
    assert_eq!(
        (s.status.state, s.status.health),
        (WorkerState::Stopped, Health::Reconnecting)
    );
    assert_eq!(
        s.status.retry_in_s,
        Some(0.0),
        "now, not when it is plugged in"
    );
    assert!(m.reconnect_due(Instant::now(), &HashSet::new(), false));
    m.scan(
        &cfg,
        &ov,
        &[],
        &ScanKind::Auto {
            new: BTreeSet::new(),
        },
    );
    wait_until("the GPU runs again", || starts() == [1, 1]);
    assert!(started(&m, GPU[0]));
    m.stop_all();
}

#[test]
fn still_letting_go_goes_by_id_not_by_name() {
    let m = DeviceManager::with_timing(FAST);
    let (mut cfg, ov) = demo();
    // Two devices of one name: one turned off and slow to let go, one handed back.
    let (off, off_log) = Flaky::new("test:off");
    let (back, _back_log) = Flaky::new("test:back");
    m.adopt(Box::new(off), &DeviceSettings::default());
    m.adopt(Box::new(back), &DeviceSettings::default());
    wait_until("both run", || {
        started(&m, "test:off") && started(&m, "test:back")
    });
    off_log.lock().unwrap().slow_stop = Some(Duration::from_millis(600));
    cfg.devices.insert(
        "test:off".into(),
        DeviceSettings {
            enabled: false,
            ..Default::default()
        },
    );
    m.scan(&cfg, &ov, &[], &ScanKind::User);
    assert!(m.letting_go().contains("test:off"));
    assert!(
        m.set_handed(handed(&["test:back"])).is_empty(),
        "the one handed back has let go"
    );
    let s = snap(&m, "test:back");
    assert_eq!(
        (s.status.state, s.status.health),
        (WorkerState::Stopped, Health::Off)
    );
    wait_until("let go", || m.letting_go().is_empty());
    m.stop_all();
}

fn iface(path: &str, usb: &str, serial: Option<&str>) -> scan::Iface {
    scan::Iface {
        path: path.into(),
        vid: 0x0cf2,
        pid: 0xa102,
        key: usb.into(),
        usb: Some(usb.into()),
        serial: serial.map(str::to_string),
        candidate: true,
    }
}

fn model(places: &[&str], usb: &str, serial: Option<&str>) -> crate::handback::Model {
    crate::handback::Model {
        n: 1,
        vid: 0x0cf2,
        pid: 0xa102,
        serial: serial.map(str::to_string),
        places: places.iter().map(|p| p.to_string()).collect(),
        key: Some(usb.into()),
        bulk: false,
    }
}

const PORT: &str = "0cf2:a102:usb-0000:00:14.0-";

#[test]
fn hardware_handed_back_and_plugged_in_elsewhere_is_found_there() {
    let port = |n: u8| format!("{PORT}{n}");
    let mut models = vec![model(&["/dev/hidraw1"], &port(4), None)];
    // A twin that runs (Candela has it), and one nothing holds.
    let twin = iface("/dev/hidraw3", &port(5), None);
    let free = iface("/dev/hidraw4", &port(6), None);
    let owned = HashSet::from(["/dev/hidraw3".to_string()]);
    // Still where it was: nothing moves, and no twin is taken for it.
    let here = iface("/dev/hidraw1", &port(4), None);
    assert!(claim(&mut models, &[here, twin.clone(), free.clone()], &owned).is_empty());
    // Unplugged, and plugged into port 7 (both its interfaces): found there, and
    // not a twin that runs.
    let moved = [
        iface("/dev/hidraw8", &port(7), None),
        iface("/dev/hidraw9", &port(7), None),
    ];
    let all = [twin, moved[0].clone(), moved[1].clone()];
    assert_eq!(
        claim(&mut models, &all, &owned),
        ["/dev/hidraw8", "/dev/hidraw9"]
    );
    assert_eq!(models[0].key, Some(port(7)));
    assert_eq!(
        models[0].places,
        BTreeSet::from(["/dev/hidraw8".to_string(), "/dev/hidraw9".to_string()])
    );
    // Found once: there it is now.
    assert!(claim(&mut models, &all, &owned).is_empty());
}

#[test]
fn hardware_with_a_serial_number_is_found_wherever_it_turns_up() {
    let mut models = vec![model(&["/dev/hidraw1"], &format!("{PORT}4"), Some("S1"))];
    // Another of its model, with a serial number of its own, plugged into its
    // old port: not it.
    let other = iface("/dev/hidraw1", &format!("{PORT}4"), Some("S2"));
    assert!(claim(&mut models, std::slice::from_ref(&other), &HashSet::new()).is_empty());
    // It, on another port.
    let it = iface("/dev/hidraw6", &format!("{PORT}6"), Some("S1"));
    assert_eq!(
        claim(&mut models, &[other, it], &HashSet::new()),
        ["/dev/hidraw6"]
    );
    assert_eq!(models[0].key, Some(format!("{PORT}6")));
}

#[test]
fn memory_sticks_on_an_smbus_each_sit_alone() {
    // Each stick has an address of its own and every transaction holds the bus:
    // nothing ties one stick to the others.
    let m = DeviceManager::with_timing(FAST);
    for id in [
        "dram_lighting:piix4-0:58",
        "dram_lighting:piix4-0:59",
        "corsair_dram:piix4-0",
    ] {
        let stick = Flaky::new(id).0.with_kind(DeviceKind::Memory, "dram_lighting");
        m.adopt_as(Box::new(stick), &DeviceSettings::default(), Origin::Smbus);
    }
    assert!(m.seats().iter().all(|s| s.group.is_none()), "{:?}", m.seats());
    m.stop_all();
}

#[test]
fn only_a_usb_device_known_exactly_puts_interfaces_together() {
    let m = DeviceManager::with_timing(FAST);
    let origin = |path: &str| Origin::Hid {
        path: path.into(),
        ids: (0x0cf2, 0xa102),
        experimental: true,
        rule: None,
    };
    for (id, path) in [("test:a", "/dev/hidraw1"), ("test:b", "/dev/hidraw2")] {
        let (dev, _log) = Flaky::new(id);
        m.adopt_as(Box::new(dev), &DeviceSettings::default(), origin(path));
    }
    // Twins whose USB devices weren't known (Windows' device tree unread): no key
    // of their own, so nothing groups them.
    let seen = |usb: Option<&str>| Seen {
        vid: 0x0cf2,
        pid: 0xa102,
        serial: None,
        usb: usb.map(str::to_string),
    };
    m.remember("/dev/hidraw1", seen(None));
    m.remember("/dev/hidraw2", seen(None));
    assert!(m.seats().iter().all(|s| s.key.is_none()));
    m.remember("/dev/hidraw1", seen(Some(&format!("{PORT}4"))));
    m.remember("/dev/hidraw2", seen(Some(&format!("{PORT}5"))));
    let keys: BTreeSet<Option<String>> = m.seats().into_iter().map(|s| s.key).collect();
    assert_eq!(keys.len(), 2);
    assert_eq!(
        m.paths_of(&BTreeSet::from([format!("{PORT}4")])),
        BTreeSet::from(["/dev/hidraw1".to_string()])
    );
    m.stop_all();
}
