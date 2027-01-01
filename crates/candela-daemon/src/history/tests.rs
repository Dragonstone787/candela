use super::*;
use crate::config::Config;

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("candela-hist-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn info(name: &str, unit: &str) -> Info {
    Info {
        name: name.into(),
        label: name.into(),
        unit: unit.into(),
    }
}

/// Every per-second value of `name` in the files.
fn seconds_of(store: &Store, name: &str) -> Vec<(i64, f64)> {
    let mut out = Vec::new();
    let parts = store.parts(Tier::Seconds, i64::MIN, i64::MAX);
    read::seconds(&parts, i64::MIN, i64::MAX, |c| (c.name == name).then_some(0), |t, _, v| {
        out.push((t, v));
    });
    out.sort_by_key(|p| p.0);
    out
}

/// Every minute summary of `name` in the files.
fn minutes_of(store: &Store, name: &str) -> Vec<(i64, Summary)> {
    let mut out = Vec::new();
    let parts = store.parts(Tier::Minutes, i64::MIN, i64::MAX);
    read::minutes(&parts, i64::MIN, i64::MAX, |c| (c.name == name).then_some(0), |t, _, s| {
        out.push((t, s));
    });
    out.sort_by_key(|p| p.0);
    out
}

impl HistoryService {
    /// Logs `f(t, i)` for each reading of `names` (name, label, unit) at each
    /// second of `ts`, as the history thread would.
    pub(crate) fn log_for_test(
        &self,
        ts: impl IntoIterator<Item = i64>,
        names: &[(&str, &str, &str)],
        f: impl Fn(i64, usize) -> f32,
    ) {
        let infos: Vec<Info> = names
            .iter()
            .map(|&(name, label, unit)| Info {
                name: name.into(),
                label: label.into(),
                unit: unit.into(),
            })
            .collect();
        let settings = HistorySettings::default();
        let mono = Instant::now();
        self.with(|inner| {
            for t in ts {
                let values: Vec<(&Info, f32)> = infos.iter().enumerate().map(|(i, info)| (info, f(t, i))).collect();
                inner.add(t, values.iter().copied(), mono);
                inner.write_due(mono, &settings);
            }
        });
    }
}

/// A whole minute `back` minutes ago, in seconds since 1970.
fn minutes_ago(back: i64) -> i64 {
    (now_ms().div_euclid(60_000) - back) * 60
}

fn ask(names: &[&str], from_s: i64, to_s: i64, step_s: i64) -> query::Ask {
    query::Ask {
        names: names.iter().map(ToString::to_string).collect(),
        from_ms: from_s * 1000,
        to_ms: to_s * 1000,
        step_s,
        fixed: false,
    }
}

/// Logs `cpu.temp` = `f(t)` for each second in `ts`, the way the thread does.
fn log(inner: &mut Inner, ts: impl IntoIterator<Item = i64>, f: impl Fn(i64) -> f32) {
    let temp = info("cpu.temp", "°C");
    let settings = HistorySettings::default();
    let start = Instant::now();
    for t in ts {
        let v = f(t);
        inner.add(t, std::iter::once((&temp, v)), start);
        inner.write_due(start, &settings);
    }
}

#[test]
fn seconds_and_minutes_reach_the_files() {
    let dir = temp_dir("both");
    let mut inner = Inner::new(Store::open(&dir).expect("open"));
    // Three minutes from 10:00:00 UTC on a day, then a stop.
    let t0 = 1_765_533_600;
    log(&mut inner, t0..t0 + 180, |t| 40.0 + ((t - t0) % 60) as f32 * 0.5);
    inner.write_all(Instant::now(), true);
    drop(inner);

    let store = Store::open(&dir).expect("reopen");
    let secs = seconds_of(&store, "cpu.temp");
    assert_eq!(secs.len(), 180);
    assert_eq!(secs[0], (t0, 40.0));
    assert_eq!(secs[59], (t0 + 59, 69.5));
    let mins = minutes_of(&store, "cpu.temp");
    assert_eq!(mins.len(), 3);
    let (t, s) = mins[1];
    assert_eq!(t, t0 + 60);
    assert_eq!((s.n, s.min, s.max), (60, 40.0, 69.5));
    assert!((s.avg - 54.75).abs() < 0.01, "{}", s.avg);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_second_seen_twice_or_a_small_step_back_is_skipped() {
    let dir = temp_dir("small-back");
    let mut inner = Inner::new(Store::open(&dir).expect("open"));
    log(&mut inner, [100, 101, 101, 99, 102], |t| t as f32);
    assert_eq!(inner.raw.times, vec![100, 101, 102]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_clock_set_back_keeps_both_stretches() {
    let dir = temp_dir("clock-back");
    let mut inner = Inner::new(Store::open(&dir).expect("open"));
    let t0 = 1_765_533_600;
    log(&mut inner, t0..t0 + 90, |_| 50.0);
    // An hour back, as a wrong clock put right.
    log(&mut inner, t0 - 3600..t0 - 3600 + 90, |_| 30.0);
    inner.write_all(Instant::now(), true);
    let secs = seconds_of(&inner.store, "cpu.temp");
    assert_eq!(secs.len(), 180);
    assert_eq!(secs[0], (t0 - 3600, 30.0));
    assert_eq!(secs[179], (t0 + 89, 50.0));
    assert_eq!(inner.store.tier(Tier::Seconds).segments.len(), 2);
    // The minutes too: each stretch's own.
    let mins = minutes_of(&inner.store, "cpu.temp");
    assert_eq!(mins.len(), 4);
    assert_eq!(mins[0].1.avg, 30.0);
    assert_eq!(mins[3].1.avg, 50.0);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The clock is set back while writing fails: what waits can't go out first, and
/// rows whose times don't rise can't be made into a record. The rows the new
/// times overtake are dropped, and the next write that works goes through.
#[test]
fn the_clock_set_back_while_writes_fail_doesnt_break_the_next_write() {
    let dir = temp_dir("clock-back-failing");
    let mut inner = Inner::new(Store::open(&dir).expect("open"));
    let temp = info("cpu.temp", "°C");
    let settings = HistorySettings::default();
    let start = Instant::now();
    let t0 = 1_765_533_600;
    store::set_fail_writes(Some(std::io::ErrorKind::StorageFull));
    for i in 0..200i64 {
        let mono = start + Duration::from_secs(i as u64);
        inner.add(t0 + i, std::iter::once((&temp, 50.0)), mono);
        inner.write_due(mono, &settings);
    }
    assert!(inner.retry_at.is_some() && !inner.raw.is_empty());
    // A minute and a half back: the last 90 s that wait would come twice.
    for i in 0..30i64 {
        let mono = start + Duration::from_secs(200 + i as u64);
        inner.add(t0 + 110 + i, std::iter::once((&temp, 30.0)), mono);
        inner.write_due(mono, &settings);
    }
    assert!(inner.raw.times.windows(2).all(|w| w[0] < w[1]), "times rise");
    assert!(inner.minutes.times.windows(2).all(|w| w[0] < w[1]));
    store::set_fail_writes(None);
    let later = start + Duration::from_secs(230 + 601);
    inner.write_due(later, &settings);
    inner.write_all(later, true);
    assert_eq!(inner.status(true, 1).error, None);
    let secs = seconds_of(&inner.store, "cpu.temp");
    assert_eq!(secs.len(), 140);
    assert_eq!((secs[109], secs[110], secs[139]), ((t0 + 109, 50.0), (t0 + 110, 30.0), (t0 + 139, 30.0)));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_full_disk_stops_logging_says_why_and_logging_comes_back() {
    let dir = temp_dir("full");
    let mut inner = Inner::new(Store::open(&dir).expect("open"));
    let temp = info("cpu.temp", "°C");
    let settings = HistorySettings::default();
    let start = Instant::now();
    store::set_fail_writes(Some(std::io::ErrorKind::StorageFull));
    // An hour of seconds with every write failing.
    for i in 0..3600i64 {
        let mono = start + Duration::from_secs(i as u64);
        inner.add(1000 + i, std::iter::once((&temp, 40.0)), mono);
        inner.write_due(mono, &settings);
    }
    let status = inner.status(true, 1);
    assert!(!status.logging);
    assert!(status.error.as_deref().is_some_and(|e| e.contains("the disk is full")), "{status:?}");
    // What waits stays within bounds.
    assert!(inner.raw.len() <= MAX_WAITING_ROWS + 1, "{} rows wait", inner.raw.len());
    assert!(inner.minutes.len() <= MAX_WAITING_MINUTES + 1);
    // Room again: the next try (10 minutes after the last failure) writes.
    store::set_fail_writes(None);
    let later = start + Duration::from_secs(3600 + 601);
    inner.add(4600, std::iter::once((&temp, 41.0)), later);
    inner.write_due(later, &settings);
    let status = inner.status(true, 1);
    assert!(status.logging, "{status:?}");
    assert_eq!(status.error, None);
    let secs = seconds_of(&inner.store, "cpu.temp");
    assert!(!secs.is_empty() && secs.len() <= MAX_WAITING_ROWS + 1);
    assert_eq!(secs.last(), Some(&(4600, 41.0)));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn minutes_a_crash_left_unwritten_are_made_from_the_seconds() {
    let dir = temp_dir("catch-up");
    let t0 = 1_765_533_600;
    {
        let mut inner = Inner::new(Store::open(&dir).expect("open"));
        log(&mut inner, t0..t0 + 300, |t| if t < t0 + 120 { 40.0 } else { 60.0 });
        // A crash: the seconds were written each minute, the minutes not yet.
        inner.write_rows(Instant::now());
        assert!(minutes_of(&inner.store, "cpu.temp").is_empty());
    }
    let mut store = Store::open(&dir).expect("reopen");
    assert_eq!(catch_up(&mut store, t0 + 400), 5);
    let mins = minutes_of(&store, "cpu.temp");
    assert_eq!(mins.iter().map(|m| m.0).collect::<Vec<_>>(), (0..5).map(|i| t0 + i * 60).collect::<Vec<_>>());
    assert_eq!(mins[0].1.avg, 40.0);
    assert_eq!(mins[4].1.avg, 60.0);
    assert_eq!(mins[4].1.n, 60);
    drop(store);
    // Made once: the next start finds them written.
    let mut store = Store::open(&dir).expect("reopen");
    assert_eq!(catch_up(&mut store, t0 + 500), 0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_service_opens_writes_and_closes_its_history() {
    let dir = temp_dir("service");
    let svc = HistoryService::default();
    assert!(svc.open(&dir, &HistorySettings::default()));
    let temp = info("cpu.temp", "°C");
    svc.with(|inner| {
        let now = now_ms().div_euclid(1000);
        inner.add(now - 2, std::iter::once((&temp, 45.0)), Instant::now());
        inner.add(now - 1, std::iter::once((&temp, 46.0)), Instant::now());
    });
    svc.close();
    assert!(svc.with(|_| ()).is_none());
    let store = Store::open(&dir).expect("reopen");
    assert_eq!(seconds_of(&store, "cpu.temp").len(), 2);
    assert_eq!(minutes_of(&store, "cpu.temp").len().clamp(1, 2), minutes_of(&store, "cpu.temp").len());
    let status = svc.status();
    assert!(!status.logging);
    assert!(status.bytes > 0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_folder_that_cannot_be_made_is_said_in_the_status() {
    let dir = temp_dir("blocked");
    std::fs::create_dir_all(dir.parent().expect("parent")).expect("parent");
    std::fs::write(&dir, "a file where the folder would be").expect("write");
    let svc = HistoryService::default();
    assert!(!svc.open(&dir, &HistorySettings::default()));
    assert!(svc.status().error.is_some());
    let _ = std::fs::remove_file(&dir);
}

#[test]
fn settings_are_checked_and_old_files_get_the_defaults() {
    let cfg: Config = serde_json::from_str("{}").expect("config");
    assert_eq!(cfg.history, HistorySettings::default());
    assert!(cfg.history.enabled);
    let partial: Config = serde_json::from_str(r#"{"history":{"days":7}}"#).expect("config");
    assert_eq!(partial.history.days, 7);
    assert_eq!(partial.history.raw_hours, 24);

    let ok = HistorySettings {
        readings: vec!["sensor:a".into(), "sensor:a".into(), "gpu.hotspot".into()],
        ..HistorySettings::default()
    }
    .checked()
    .expect("valid");
    assert_eq!(ok.readings, vec!["sensor:a".to_string(), "gpu.hotspot".to_string()]);
    for bad in [
        HistorySettings { raw_hours: 0, ..HistorySettings::default() },
        HistorySettings { days: 366, ..HistorySettings::default() },
        HistorySettings { max_mb: 1, ..HistorySettings::default() },
        HistorySettings { readings: vec!["a b".into()], ..HistorySettings::default() },
        HistorySettings { readings: vec!["a,b".into()], ..HistorySettings::default() },
        HistorySettings { excluded: vec![String::new()], ..HistorySettings::default() },
        HistorySettings { readings: vec!["x".repeat(201)], ..HistorySettings::default() },
        HistorySettings {
            readings: (0..=MAX_READINGS).map(|i| format!("sensor:{i}")).collect(),
            ..HistorySettings::default()
        },
    ] {
        assert!(bad.clone().checked().is_err(), "{bad:?}");
    }
    // A hand-edited file out of range is brought into it.
    let keep = HistorySettings { raw_hours: 100_000, max_mb: 0, ..HistorySettings::default() }.keep();
    assert_eq!(keep.seconds_ms, 168 * 3_600_000);
    assert_eq!(keep.max_bytes, 16 << 20);
}

#[test]
fn names_say_where_values_come_from() {
    assert_eq!(source_of("coolant"), Source::Coolant);
    assert_eq!(source_of("cpu.temp"), Source::Signal("cpu.temp".into()));
    assert_eq!(source_of("sensor:hwmon/k10temp/temp1"), Source::Signal("sensor:hwmon/k10temp/temp1".into()));
    assert_eq!(
        source_of("fan:corsair_commander_pro:ABC/fan1"),
        Source::Fan("corsair_commander_pro:ABC".into(), "fan1".into())
    );
}

#[test]
fn the_defaults_with_fans_less_excluded_plus_added() {
    let settings = HistorySettings {
        readings: vec!["cpu.clock".into(), "cpu.temp".into()],
        excluded: vec!["wireview.power".into()],
        ..HistorySettings::default()
    };
    let names = logged(&settings, &[]);
    assert_eq!(names.first().map(String::as_str), Some("cpu.temp"));
    assert!(!names.contains(&"wireview.power".to_string()));
    assert_eq!(names.last().map(String::as_str), Some("cpu.clock"));
    // A graphics card's hot spot and memory, where they are read, without being asked for.
    assert!(["gpu.hotspot", "gpu.vram_temp"].iter().all(|n| names.contains(&n.to_string())));
    assert_eq!(names.iter().filter(|n| *n == "cpu.temp").count(), 1);
}

#[test]
fn the_folder_is_the_data_folder_for_the_own_service_else_beside_the_settings() {
    let cfg = Path::new("/tmp/x/config.json");
    assert_eq!(folder(false, cfg), PathBuf::from("/tmp/x/history"));
    if let Some(d) = dirs::data_local_dir() {
        assert_eq!(folder(true, cfg), d.join("candela").join("history"));
    }
}

#[test]
fn events_are_written_within_a_second_and_kept_with_the_readings() {
    let dir = temp_dir("events");
    let svc = HistoryService::default();
    assert!(svc.open(&dir, &HistorySettings::default()));
    svc.event(EventKind::Service, "started", "Candela started", None);
    svc.event(EventKind::Alert, "raised", "Pump stopped\u{1b}[31m", Some("a1"));
    // The history thread's next second.
    svc.with(|inner| {
        inner.events.extend(svc.take_events());
        inner.write_due(Instant::now(), &HistorySettings::default());
        assert!(inner.events.is_empty(), "written at once");
    });
    // Logging off: events are dropped, not queued.
    svc.keep_events(false);
    svc.event(EventKind::Game, "started", "War Thunder started", Some("War Thunder"));
    assert!(svc.take_events().is_empty());
    svc.keep_events(true);
    svc.event(EventKind::Service, "stopped", "Candela stopped", None);
    svc.close();

    let store = Store::open(&dir).expect("reopen");
    let mut got: Vec<HistoryEvent> = Vec::new();
    let parts = store.parts(Tier::Events, i64::MIN, i64::MAX);
    read::events(&parts, i64::MIN, i64::MAX, |t, json| {
        let e: HistoryEvent = serde_json::from_str(json).expect("event");
        assert_eq!(e.t, t);
        got.push(e);
    });
    let whats: Vec<(EventKind, &str)> = got.iter().map(|e| (e.kind, e.what.as_str())).collect();
    assert_eq!(
        whats,
        vec![(EventKind::Service, "started"), (EventKind::Alert, "raised"), (EventKind::Service, "stopped")]
    );
    // Text from outside is made safe for files and terminals.
    assert!(!got[1].text.contains('\u{1b}'), "{}", got[1].text);
    assert_eq!(got[1].subject.as_deref(), Some("a1"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_profile_chosen_by_hand_is_an_event_once() {
    let dir = temp_dir("profile");
    let mut cfg = Config::default();
    cfg.ensure_profiles();
    let scene = cfg.profiles.values().next().cloned().expect("a profile");
    cfg.profiles.insert("Red".into(), scene);
    let state = AppState::new(cfg, dir.join("config.json"), crate::config::Overrides::default());
    state.activate_profile("Red").expect("switch");
    state.activate_profile("Red").expect("again");
    let events = state.history.queued();
    assert_eq!(events.len(), 1, "{events:?}");
    assert_eq!(events[0].kind, EventKind::Profile);
    assert_eq!(events[0].text, "Profile Red, chosen by hand");
    assert_eq!(events[0].subject.as_deref(), Some("Red"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_query_reads_the_files_and_what_waits_in_memory() {
    let dir = temp_dir("query");
    let svc = HistoryService::default();
    assert!(svc.open(&dir, &HistorySettings::default()));
    // On a whole two minutes, as two-minute steps are.
    let t0 = minutes_ago(10).div_euclid(120) * 120;
    // 150 seconds: two minutes' rows in the files, 30 waiting.
    svc.log_for_test(t0..t0 + 150, &[("cpu.temp", "CPU", "°C")], |t, _| (t - t0) as f32);
    assert_eq!(svc.with(|inner| inner.raw.len()), Some(30));

    let a = svc.query(&ask(&["cpu.temp", "gpu.temp"], t0, t0 + 149, 1));
    assert_eq!((a.step_s, a.source), (1, "seconds"));
    assert_eq!((a.times.len(), a.times[0]), (150, t0 * 1000));
    let cpu = &a.readings[0];
    assert_eq!((cpu.label.as_str(), cpu.unit.as_str()), ("CPU", "°C"));
    let values: Vec<f64> = cpu.cells.iter().map(|c| c.last).collect();
    assert_eq!(values, (0..150).map(f64::from).collect::<Vec<_>>());
    assert_eq!(a.latest_ms, Some((t0 + 149) * 1000));
    // A reading never logged: empty steps, named by its name.
    assert!(a.readings[1].cells.iter().all(|c| c.n == 0.0));
    assert_eq!(a.readings[1].label, "gpu.temp");

    // Steps are whole: a range starting within one has all of it.
    let a = svc.query(&query::Ask { from_ms: t0 * 1000 + 5500, ..ask(&["cpu.temp"], t0, t0 + 149, 10) });
    assert_eq!((a.times.len(), a.times[0]), (15, t0 * 1000));
    let first = a.readings[0].cells[0];
    assert_eq!((first.min, first.max, first.avg()), (0.0, 9.0, Some(4.5)));

    // Minutes, from the memory: the minute being summed up too.
    let a = svc.query(&ask(&["cpu.temp"], t0, t0 + 149, 60));
    assert_eq!((a.step_s, a.source), (60, "minutes"));
    let avgs: Vec<Option<f64>> = a.readings[0].cells.iter().map(query::Cell::avg).collect();
    assert_eq!(avgs, [Some(29.5), Some(89.5), Some(134.5)]);
    let last = a.readings[0].cells[2];
    assert_eq!((last.n, last.min, last.max), (30.0, 120.0, 149.0));
    // Two-minute steps add the minutes up.
    let a = svc.query(&ask(&["cpu.temp"], t0, t0 + 149, 120));
    assert_eq!(a.readings[0].cells[0].avg(), Some(59.5));

    // Written at shutdown and read back: the same answers.
    svc.close();
    assert!(svc.open(&dir, &HistorySettings::default()));
    let b = svc.query(&ask(&["cpu.temp"], t0, t0 + 149, 60));
    assert_eq!(b.readings[0].cells.iter().map(query::Cell::avg).collect::<Vec<_>>(), avgs);
    let b = svc.query(&ask(&["cpu.temp"], t0, t0 + 149, 1));
    assert_eq!(b.readings[0].cells.iter().map(|c| c.last).collect::<Vec<_>>(), values);
    assert_eq!(b.readings[0].label, "CPU", "the label is kept in the files");
    svc.close();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_range_from_before_the_seconds_kept_comes_in_minutes() {
    let dir = temp_dir("query-minutes");
    let svc = HistoryService::default();
    let settings = HistorySettings { raw_hours: 1, ..HistorySettings::default() };
    assert!(svc.open(&dir, &settings));
    let now = minutes_ago(0);
    let old = now - 7200;
    // Five minutes two hours ago: their seconds are past the hour kept.
    svc.log_for_test(old..old + 300, &[("cpu.temp", "CPU", "°C")], |_, _| 50.0);
    svc.with(|inner| {
        inner.write_all(Instant::now(), true);
        inner.store.close();
        inner.store.trim(now_ms(), settings.keep());
        assert_eq!(inner.store.tier(Tier::Seconds).segments.len(), 0);
    });
    svc.log_for_test(now - 120..now, &[("cpu.temp", "CPU", "°C")], |_, _| 60.0);

    // Five-second steps asked: the seconds don't reach back, so minutes.
    let a = svc.query(&ask(&["cpu.temp"], old, now, 5));
    assert_eq!((a.step_s, a.source), (60, "minutes"));
    assert_eq!(a.times.len(), 121);
    let avgs: Vec<Option<f64>> = a.readings[0].cells.iter().map(query::Cell::avg).collect();
    assert!(avgs[..5].iter().all(|a| *a == Some(50.0)), "{:?}", &avgs[..6]);
    assert_eq!(avgs[5], None);
    assert_eq!(&avgs[118..], [Some(60.0), Some(60.0), None]);
    // A range the seconds cover still comes in seconds.
    let a = svc.query(&ask(&["cpu.temp"], now - 100, now, 5));
    assert_eq!((a.step_s, a.source), (5, "seconds"));
    svc.close();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_step_that_starts_before_the_range_has_all_its_values() {
    let dir = temp_dir("query-whole");
    let svc = HistoryService::default();
    assert!(svc.open(&dir, &HistorySettings::default()));
    let hour = (now_ms().div_euclid(3_600_000) - 3) * 3600;
    // Ten minutes at 10, written, then ten at 20: two records of minutes.
    svc.log_for_test(hour..hour + 600, &[("cpu.temp", "CPU", "°C")], |_, _| 10.0);
    svc.with(|inner| inner.write_all(Instant::now(), false));
    svc.log_for_test(hour + 600..hour + 1200, &[("cpu.temp", "CPU", "°C")], |_, _| 20.0);
    svc.with(|inner| inner.write_all(Instant::now(), true));
    // From a quarter past: the hour's step has the first minutes too.
    let a = svc.query(&ask(&["cpu.temp"], hour + 900, hour + 1199, 3600));
    assert_eq!(a.times, [hour * 1000]);
    let cell = a.readings[0].cells[0];
    assert_eq!((cell.n, cell.min, cell.max, cell.avg()), (1200.0, 10.0, 20.0, Some(15.0)));
    svc.close();
    let _ = std::fs::remove_dir_all(&dir);
}

/// A folder that can't be opened at the start is tried again until it can: then
/// the history logs and the games' records are kept there, without a restart.
#[test]
fn a_folder_that_cant_be_opened_at_the_start_is_tried_again() {
    let dir = temp_dir("again");
    std::fs::create_dir_all(&dir).expect("dir");
    let folder = dir.join("history");
    // A file where the folder should be.
    std::fs::write(&folder, b"x").expect("file");
    let state = AppState::new(Config::default(), dir.join("config.json"), crate::config::Overrides::default());
    assert!(!start(&state, folder.clone(), Duration::from_millis(20)));
    assert!(!state.history.is_open());
    assert!(state.history.status().error.is_some());
    std::fs::remove_file(&folder).expect("remove");
    let until = Instant::now() + Duration::from_secs(10);
    while !state.history.is_open() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(state.history.is_open(), "opened once it can be");
    assert!(state.history.status().error.is_none());
    state.shutdown.store(true, Ordering::SeqCst);
    let _ = std::fs::remove_dir_all(&dir);
}
