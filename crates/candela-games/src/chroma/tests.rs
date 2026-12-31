use super::*;
use serde_json::json;

fn datagram(pid: u32, msg: Message<'_>) -> Vec<u8> {
    datagram_of(Library::Razer, pid, msg)
}

fn datagram_of(library: Library, pid: u32, msg: Message<'_>) -> Vec<u8> {
    let mut buf = Vec::new();
    wire::encode(library, pid, &msg, &mut buf);
    buf
}

fn hello(hub: &ChromaHub, pid: u32, title: &str, now: Instant) {
    hub.datagram(&datagram(pid, Message::Hello { title, exe: "game.exe" }), now).unwrap();
}

fn link(hub: &ChromaHub, pid: u32, rgb: [u8; 3], now: Instant) {
    hub.datagram(
        &datagram(pid, Message::Frame { device: Device::ChromaLink, rows: 1, cols: 1, rgb: &rgb }),
        now,
    )
    .unwrap();
}

fn none(_: &str) -> bool {
    false
}

#[test]
fn library_apps_light_until_they_leave() {
    let hub = ChromaHub::new();
    let t = Instant::now();
    assert!(hub.current(None, &none).is_none());
    hello(&hub, 10, "Some Game", t);
    assert!(hub.current(None, &none).is_none(), "nothing lit yet");
    link(&hub, 10, [255, 0, 0], t);
    let f = hub.current(None, &none).unwrap();
    assert_eq!(f.app, "Some Game");
    assert_eq!(f.ambient(), Some(Rgb::new(255, 0, 0)));
    // Unchanged: the same frame, not a copy.
    assert!(Arc::ptr_eq(&f, &hub.current(None, &none).unwrap()));
    // CHROMA_NONE on its only device: it lights nothing.
    hub.datagram(&datagram(10, Message::Frame { device: Device::ChromaLink, rows: 0, cols: 0, rgb: &[] }), t)
        .unwrap();
    assert!(hub.current(None, &none).is_none());
    link(&hub, 10, [0, 255, 0], t);
    hub.datagram(&datagram(10, Message::Bye), t).unwrap();
    assert!(hub.current(None, &none).is_none());
    assert!(hub.status(None, &none, t).is_empty());
}

#[test]
fn frames_before_hello_still_count() {
    let hub = ChromaHub::new();
    let t = Instant::now();
    link(&hub, 77, [1, 2, 3], t);
    assert_eq!(hub.current(None, &none).unwrap().app, "process 77");
    hello(&hub, 77, "", t);
    assert_eq!(hub.current(None, &none).unwrap().app, "game.exe", "no title: the program");
}

#[test]
fn the_app_in_front_wins_else_the_latest() {
    let hub = ChromaHub::new();
    let t = Instant::now();
    hello(&hub, 1, "Front", t);
    hello(&hub, 2, "Back", t);
    link(&hub, 1, [255, 0, 0], t);
    link(&hub, 2, [0, 0, 255], t + Duration::from_millis(10));
    assert_eq!(hub.current(None, &none).unwrap().app, "Back", "latest");
    assert_eq!(hub.current(Some(1), &none).unwrap().app, "Front", "in front");
    assert_eq!(hub.current(Some(999), &none).unwrap().app, "Back");
    let blocked = |name: &str| name == "Back";
    assert_eq!(hub.current(None, &blocked).unwrap().app, "Front", "blocked apps never are");
    let status = hub.status(Some(1), &blocked, t + Duration::from_secs(1));
    let front = status.iter().find(|a| a.name == "Front").unwrap();
    assert!(front.active && !front.blocked);
    assert_eq!(front.kind, AppKind::Library);
    assert_eq!(front.pid, Some(1));
    assert_eq!(front.devices, vec![ChromaDevice::ChromaLink]);
    assert!(front.last_frame_s.unwrap() >= 0.99);
    let back = status.iter().find(|a| a.name == "Back").unwrap();
    assert!(!back.active && back.blocked);
}

#[test]
fn rest_sessions_show_store_and_expire() {
    let hub = ChromaHub::new();
    let t = Instant::now();
    let s = hub.rest_open("Visualizer", t);
    let red = json!({"effect": "CHROMA_STATIC", "param": {"color": 0xFF}});
    let blue = json!({"effect": "CHROMA_STATIC", "param": {"color": 0xFF0000}});
    assert_eq!(hub.rest_effect(s, Device::Keyboard, &red, false, t), Ok(None));
    let f = hub.current(None, &none).unwrap();
    assert_eq!(f.app, "Visualizer");
    assert_eq!(f.grid(ChromaDevice::Keyboard).unwrap().at(0, 0), Rgb::new(255, 0, 0));
    let id = hub.rest_effect(s, Device::Keyboard, &blue, true, t).unwrap().unwrap();
    assert_eq!(f.grid(ChromaDevice::Keyboard).unwrap().at(0, 0), Rgb::new(255, 0, 0), "stored, not shown");
    hub.rest_set(s, std::slice::from_ref(&id), t).unwrap();
    let f = hub.current(None, &none).unwrap();
    assert_eq!(f.grid(ChromaDevice::Keyboard).unwrap().at(0, 0), Rgb::new(0, 0, 255));
    assert_eq!(hub.rest_set(s, &["nope".into()], t), Err(rest::RzError::NotFound));
    hub.rest_delete(s, std::slice::from_ref(&id), t).unwrap();
    assert_eq!(hub.rest_set(s, &[id], t), Err(rest::RzError::NotFound));
    assert_eq!(hub.rest_effect(s, Device::Keyboard, &json!({}), false, t), Err(rest::RzError::InvalidParameter));
    // Heartbeats keep it; silence ends it.
    assert!(hub.rest_touch(s, t + Duration::from_secs(10)));
    assert!(hub.expire(t + Duration::from_secs(20), |_| true).is_empty());
    assert_eq!(hub.rest_sessions(), vec![s]);
    assert_eq!(hub.expire(t + Duration::from_secs(26), |_| true), vec![s]);
    assert!(!hub.rest_touch(s, t));
    assert_eq!(hub.rest_effect(s, Device::Keyboard, &red, false, t), Err(rest::RzError::NotValidState));
    assert!(hub.current(None, &none).is_none());
    let s2 = hub.rest_open("Other", t);
    assert_ne!(s2, s);
    hub.rest_close(s2);
    assert!(hub.rest_sessions().is_empty());
}

#[test]
fn ended_processes_are_forgotten() {
    let hub = ChromaHub::new();
    let t = Instant::now();
    link(&hub, 5, [9, 9, 9], t);
    link(&hub, 6, [9, 9, 9], t);
    hub.expire(t, |pid| pid == 6);
    let names: Vec<String> = hub.status(None, &none, t).into_iter().map(|a| a.name).collect();
    assert_eq!(names, vec!["process 6"]);
}

#[test]
fn the_test_pattern_takes_over_for_a_while() {
    let hub = ChromaHub::new();
    let t = Instant::now();
    link(&hub, 3, [9, 9, 9], t);
    hub.start_test(t);
    let f = hub.current(Some(3), &|_| true).unwrap();
    assert_eq!(f.app, TEST_APP, "even over the app in front, and never blocked");
    assert_eq!(f.grid(ChromaDevice::Keyboard).unwrap().at(2, 3), Rgb::WHITE, "W");
    hub.expire(t + TEST_DURATION, |_| true);
    assert_eq!(hub.current(None, &none).unwrap().app, "process 3");
}

#[test]
fn the_test_pattern_ends_without_anything_else_running() {
    // Chroma off: nothing calls expire, the lighting only asks for the frame.
    let hub = ChromaHub::new();
    let t = Instant::now();
    hub.start_test(t);
    assert_eq!(hub.current_at(t, None, &none).unwrap().app, TEST_APP);
    assert!(hub.current_at(t + TEST_DURATION, None, &none).is_none(), "gone once its time is up");
    assert!(hub.status(None, &none, t + TEST_DURATION).is_empty());
}

#[test]
fn bad_datagrams_are_counted() {
    let hub = ChromaHub::new();
    let t = Instant::now();
    assert_eq!(hub.datagram(b"nonsense!", t), Err(WireError::BadMagic));
    link(&hub, 1, [0, 0, 0], t);
    let stats = hub.datagram_stats();
    assert_eq!((stats.received, stats.invalid), (2, 1));
    assert!(stats.last_error.unwrap().contains("not a Candela"));
}

#[test]
fn app_count_is_capped() {
    let hub = ChromaHub::new();
    let t = Instant::now();
    for pid in 0..(MAX_APPS as u32 + 5) {
        link(&hub, pid, [1, 1, 1], t + Duration::from_millis(pid as u64));
    }
    let status = hub.status(None, &none, t);
    assert_eq!(status.len(), MAX_APPS);
    assert!(status.iter().all(|a| a.pid.unwrap() >= 5), "the longest silent went first");
}

#[test]
fn rest_stores_are_capped() {
    let hub = ChromaHub::new();
    let t = Instant::now();
    let s = hub.rest_open("Spammer", t);
    let red = json!({"effect": "CHROMA_STATIC", "param": {"color": 0xFF}});
    let first = hub.rest_effect(s, Device::Keyboard, &red, true, t).unwrap().unwrap();
    for _ in 0..MAX_STORED {
        hub.rest_effect(s, Device::Keyboard, &red, true, t).unwrap();
    }
    assert_eq!(hub.rest_set(s, &[first], t), Err(rest::RzError::NotFound), "the oldest went");
}

#[test]
fn blocking_matches_names_loosely() {
    let cfg = ChromaConfig {
        enabled: true,
        blocked: vec![" wallpaper64.exe ".into()],
    };
    assert!(cfg.is_blocked("Wallpaper64.EXE"));
    assert!(!cfg.is_blocked("game.exe"));
    let parsed: ChromaConfig = serde_json::from_value(json!({})).unwrap();
    assert_eq!(parsed, ChromaConfig::default());
    assert!(!parsed.enabled);
}

#[test]
fn the_test_pattern_lights_every_kind() {
    let f = test_pattern();
    assert_eq!(f.devices(), ChromaDevice::ALL.to_vec());
    assert_eq!(f.grid(ChromaDevice::Mouse).unwrap().at(7, 3), Rgb::new(255, 0, 0));
}

const RED: [u8; 3] = [255, 0, 0];
const BLUE: [u8; 3] = [0, 0, 255];
const DARK: [u8; 3] = [0, 0, 0];

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

fn all_on(order: &[LightingSdk]) -> GameLighting {
    let on = SourceConfig { enabled: true };
    GameLighting {
        chroma: ChromaConfig { enabled: true, blocked: Vec::new() },
        logitech: on,
        corsair: on,
        lightfx: on,
        steelseries: on,
        asus: on,
        lighting: LightingConfig { order: full_order(order.iter().copied()) },
    }
}

/// One colour on the link grid, from any source.
fn light(hub: &ChromaHub, source: LightingSdk, pid: u32, rgb: [u8; 3], now: Instant) {
    let app = GameApp { source, pid, title: "", exe: "game.exe" };
    let [r, g, b] = rgb;
    hub.show(&app, [(ChromaDevice::ChromaLink, Some(ChromaGrid::fill(Rgb::new(r, g, b))))], now);
}

fn source_at(hub: &ChromaHub, now: Instant, foreground: Option<u32>) -> Option<LightingSdk> {
    hub.current_at(now, foreground, &none).map(|f| f.source)
}

/// An effect on the whole of one device.
fn whole(kind: wire::EffectKind, interval_ms: u32, duration_ms: u32, cell: &[u8; 7], device: Device) -> Vec<u8> {
    let msg = Message::Effect { device, rows: 1, cols: 1, kind, interval_ms, duration_ms, cells: cell };
    datagram_of(Library::Logitech, 1, msg)
}

#[test]
fn a_game_with_two_sdks_is_two_apps_and_the_order_picks_one() {
    use LightingSdk::{Corsair, LightFx, Logitech, Razer};
    let hub = ChromaHub::new();
    let t = Instant::now();
    light(&hub, Razer, 1, RED, t);
    hub.datagram(
        &datagram_of(Library::Logitech, 1, Message::Frame { device: Device::ChromaLink, rows: 1, cols: 1, rgb: &BLUE }),
        t + ms(1),
    )
    .unwrap();
    let status = hub.status(None, &none, t + ms(1));
    assert_eq!(status.len(), 2, "apart, though they share a process");
    assert_eq!(status[0].source, Some(Razer));
    assert_eq!((status[1].source, status[1].pid), (Some(Logitech), Some(1)));
    // Whoever sent last doesn't matter: they never take turns.
    for i in 2..50 {
        light(&hub, if i % 2 == 0 { Logitech } else { Razer }, 1, if i % 2 == 0 { BLUE } else { RED }, t + ms(i));
        assert_eq!(source_at(&hub, t + ms(i), None), Some(Razer));
        assert_eq!(source_at(&hub, t + ms(i), Some(1)), Some(Razer));
    }
    hub.configure(&all_on(&[Logitech, Razer]));
    assert_eq!(source_at(&hub, t + ms(60), None), Some(Logitech));
    // The program comes first: another game in front, or lighting last, wins with a
    // source further down.
    light(&hub, LightFx, 2, RED, t + ms(70));
    assert_eq!(source_at(&hub, t + ms(70), None), Some(LightFx));
    assert_eq!(source_at(&hub, t + ms(70), Some(1)), Some(Logitech));
    // One leaving leaves the other.
    hub.leave(Logitech, 1);
    assert_eq!(source_at(&hub, t + ms(80), Some(1)), Some(Razer));
    // Blocking counts for every source.
    light(&hub, Corsair, 3, RED, t + ms(90));
    let blocked = |name: &str| name == "game.exe";
    assert!(hub.current_at(t + ms(90), Some(3), &blocked).is_none());
}

#[test]
fn a_dark_sdk_gives_way_to_one_that_shows_light() {
    use LightingSdk::{Logitech, Razer};
    let hub = ChromaHub::new();
    let t = Instant::now();
    // Never lit: gives way at once.
    light(&hub, Razer, 1, DARK, t);
    light(&hub, Logitech, 1, BLUE, t);
    assert_eq!(source_at(&hub, t, None), Some(Logitech));
    // Blinking to black (or to nothing) keeps the devices.
    for i in 1..10 {
        light(&hub, Razer, 1, if i % 2 == 0 { DARK } else { RED }, t + ms(i * 500));
        assert_eq!(source_at(&hub, t + ms(i * 500), None), Some(Razer), "{i}");
    }
    let app = GameApp { source: Razer, pid: 1, title: "", exe: "game.exe" };
    hub.show(&app, [(ChromaDevice::ChromaLink, None)], t + ms(5000));
    assert_eq!(source_at(&hub, t + ms(5000), None), None, "it clears its lighting: the scene");
    light(&hub, Razer, 1, DARK, t + ms(5100));
    assert_eq!(source_at(&hub, t + ms(5100), None), Some(Razer));
    // Dark for good: the other one shows, until this one lights up again.
    assert_eq!(source_at(&hub, t + ms(5000) + DARK_AFTER, None), Some(Logitech));
    light(&hub, Razer, 1, RED, t + ms(20_000));
    assert_eq!(source_at(&hub, t + ms(20_000), None), Some(Razer));
    // Both dark: the order again.
    light(&hub, Logitech, 1, DARK, t + ms(20_000));
    light(&hub, Razer, 1, DARK, t + ms(20_000));
    assert_eq!(source_at(&hub, t + ms(60_000), None), Some(Razer));
}

#[test]
fn a_source_switched_off_leaves_the_others() {
    use LightingSdk::{Logitech, Razer};
    let hub = ChromaHub::new();
    let t = Instant::now();
    light(&hub, Razer, 1, RED, t);
    light(&hub, Logitech, 1, BLUE, t);
    let session = hub.rest_open("Visualizer", t);
    let mut cfg = all_on(&[]);
    cfg.chroma.enabled = false;
    hub.configure(&cfg);
    assert!(!hub.rest_touch(session, t), "Razer's sessions go with it");
    assert_eq!(source_at(&hub, t, None), Some(Logitech));
    // What it sends is dropped, without counting as damaged.
    link(&hub, 1, RED, t);
    light(&hub, Razer, 1, RED, t);
    assert_eq!(hub.status(None, &none, t).len(), 1);
    assert_eq!((hub.datagram_stats().received, hub.datagram_stats().invalid), (1, 0));
    // The test pattern stays, whatever is off.
    hub.start_test(t);
    hub.configure(&GameLighting::default());
    let status = hub.status(None, &none, t);
    assert_eq!(status.len(), 1);
    assert_eq!((status[0].kind, status[0].source), (AppKind::Test, None));
}

#[test]
fn flashes_and_pulses_play_over_the_lighting_and_end() {
    use wire::EffectKind::{Flash, Pulse};
    let hub = ChromaHub::new();
    let t = Instant::now();
    let color = |at: u64| {
        let f = hub.current_at(t + ms(at), None, &none)?;
        Some(f.grid(ChromaDevice::Mouse)?.at(7, 3))
    };
    let blue = Rgb::new(0, 0, 255);
    let msg = Message::Frame { device: Device::Mouse, rows: 1, cols: 1, rgb: &BLUE };
    hub.datagram(&datagram_of(Library::Logitech, 1, msg), t).unwrap();
    hub.datagram(&whole(Flash, 100, 1000, &[1, 255, 0, 0, 0, 0, 0], Device::Mouse), t).unwrap();
    assert_eq!(color(0), Some(Rgb::new(255, 0, 0)));
    assert_eq!(color(99), Some(Rgb::new(255, 0, 0)));
    assert_eq!(color(100), Some(Rgb::BLACK));
    assert_eq!(color(200), Some(Rgb::new(255, 0, 0)));
    // Between two changes the same frame comes back, not a copy.
    let a = hub.current_at(t + ms(310), None, &none).unwrap();
    assert!(Arc::ptr_eq(&a, &hub.current_at(t + ms(320), None, &none).unwrap()));
    // The lighting beneath may change meanwhile, and shows when the time is up.
    assert_eq!(color(999), Some(Rgb::BLACK));
    assert_eq!(color(1000), Some(blue));
    let b = hub.current_at(t + ms(1010), None, &none).unwrap();
    assert!(Arc::ptr_eq(&b, &hub.current_at(t + ms(2000), None, &none).unwrap()));

    // Until stopped, on a device the app shows nothing else on.
    let t2 = t + ms(3000);
    hub.datagram(&whole(Pulse, 100, 0, &[1, 0, 0, 0, 200, 100, 0], Device::Headset), t2).unwrap();
    let head = |at: u64| {
        let f = hub.current_at(t2 + ms(at), None, &none)?;
        Some(f.grid(ChromaDevice::Headset)?.at(0, 0))
    };
    assert_eq!(head(0), Some(Rgb::BLACK));
    assert_eq!(head(50), Some(Rgb::new(100, 50, 0)));
    assert_eq!(head(100), Some(Rgb::new(200, 100, 0)));
    assert_eq!(head(150), Some(Rgb::new(100, 50, 0)));
    // Sent again, it goes on instead of starting over.
    hub.datagram(&whole(Pulse, 100, 0, &[1, 0, 0, 0, 200, 100, 0], Device::Headset), t2 + ms(150)).unwrap();
    assert_eq!(head(1_000_050), Some(Rgb::new(100, 50, 0)));
    assert_eq!(hub.status(None, &none, t2)[0].devices, [ChromaDevice::Mouse, ChromaDevice::Headset]);
    hub.datagram(&datagram_of(Library::Logitech, 1, Message::StopAll), t2 + ms(200)).unwrap();
    assert_eq!(head(200), None);
}

#[test]
fn effects_on_single_keys_leave_the_others() {
    use wire::EffectKind::{Fade, Flash};
    let hub = ChromaHub::new();
    let t = Instant::now();
    let keys = |lit: &[(usize, [u8; 6])]| {
        let mut cells = vec![0u8; 132 * wire::EFFECT_CELL];
        for (i, colors) in lit {
            cells[i * 7] = 1;
            cells[i * 7 + 1..i * 7 + 7].copy_from_slice(colors);
        }
        cells
    };
    let effect = |kind, interval_ms, duration_ms, cells: &[u8]| {
        let msg = Message::Effect { device: Device::Keyboard, rows: 6, cols: 22, kind, interval_ms, duration_ms, cells };
        hub.datagram(&datagram_of(Library::Logitech, 1, msg), t).unwrap();
    };
    let at = |time: u64, key: usize| {
        let f = hub.current_at(t + ms(time), None, &none).unwrap();
        f.grid(ChromaDevice::Keyboard).unwrap().at(key / 22, key % 22)
    };
    let msg = Message::Frame { device: Device::Keyboard, rows: 1, cols: 1, rgb: &BLUE };
    hub.datagram(&datagram_of(Library::Logitech, 1, msg), t).unwrap();
    effect(Flash, 100, 0, &keys(&[(47, [255, 0, 0, 0, 0, 0]), (50, [255, 0, 0, 0, 0, 0])]));
    effect(Fade, 200, 200, &keys(&[(50, [0, 0, 0, 0, 200, 0])]));
    let blue = Rgb::new(0, 0, 255);
    assert_eq!((at(100, 47), at(100, 50), at(100, 0)), (Rgb::BLACK, Rgb::new(0, 100, 0), blue));
    assert_eq!((at(200, 47), at(200, 50)), (Rgb::new(255, 0, 0), blue), "the fade took its key over and is over");
    let mut stop = vec![0u8; 132];
    stop[47] = 1;
    let msg = Message::Stop { device: Device::Keyboard, rows: 6, cols: 22, cells: &stop };
    hub.datagram(&datagram_of(Library::Logitech, 1, msg), t).unwrap();
    assert_eq!(at(200, 47), blue);
    // A fade without an end stays on its second colour.
    effect(Fade, 100, 0, &keys(&[(3, [255, 0, 0, 0, 255, 0])]));
    assert_eq!((at(50, 3), at(100, 3), at(9000, 3)), (Rgb::new(128, 128, 0), Rgb::new(0, 255, 0), Rgb::new(0, 255, 0)));
}

#[test]
fn a_flash_is_light_even_in_its_dark_half() {
    use LightingSdk::{Corsair, Logitech};
    let hub = ChromaHub::new();
    let t = Instant::now();
    hub.configure(&all_on(&[Logitech]));
    light(&hub, Corsair, 1, RED, t);
    hub.datagram(&whole(wire::EffectKind::Flash, 20_000, 60_000, &[1, 255, 0, 0, 0, 0, 0], Device::Mouse), t).unwrap();
    assert_eq!(source_at(&hub, t + ms(30_000), None), Some(Logitech));
    assert_eq!(source_at(&hub, t + ms(60_000) + DARK_AFTER, None), Some(Corsair), "over");
}

#[test]
fn mousepads_of_either_size_take_effects() {
    let hub = ChromaHub::new();
    let t = Instant::now();
    let rgb: Vec<u8> = (0..20).flat_map(|i| [i * 10, 0, 0]).collect();
    let msg = Message::Frame { device: Device::Mousepad, rows: 1, cols: 20, rgb: &rgb };
    hub.datagram(&datagram_of(Library::Logitech, 1, msg), t).unwrap();
    let mut cells = vec![0u8; 15 * wire::EFFECT_CELL];
    cells[..7].copy_from_slice(&[1, 0, 255, 0, 0, 0, 0]);
    let kind = wire::EffectKind::Flash;
    let msg = Message::Effect { device: Device::Mousepad, rows: 1, cols: 15, kind, interval_ms: 50, duration_ms: 50, cells: &cells };
    hub.datagram(&datagram_of(Library::Logitech, 1, msg), t).unwrap();
    let f = hub.current_at(t, None, &none).unwrap();
    let g = f.grid(ChromaDevice::Mousepad).unwrap();
    assert_eq!((g.cols(), g.at(0, 0), g.at(0, 14)), (15, Rgb::new(0, 255, 0), Rgb::new(180, 0, 0)));
    assert_eq!(hub.current_at(t + ms(50), None, &none).unwrap().grid(ChromaDevice::Mousepad).unwrap().cols(), 20);
}
