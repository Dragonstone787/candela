use super::store::Store;
use super::track::{Sample, Tracker};
use super::*;
use serde_json::json;
use std::collections::BTreeSet;

/// 2026-12-24 18:00 UTC.
const T0: i64 = 1_798_135_200_000;
const SECOND: i64 = 1000;
const MINUTE: i64 = 60 * SECOND;

fn game(id: &str) -> RunningGame {
    RunningGame {
        id: id.into(),
        name: id.to_uppercase(),
        process: Some(format!("{id}.exe")),
        programs: BTreeSet::from([id.to_string()]),
    }
}

fn sample(temp: f32, watts: f32) -> Sample {
    Sample {
        values: vec![("gpu.temp", temp), ("gpu.power", watts)],
        fan: Some((1000.0 + temp, format!("Fan {}", temp as i32 / 10))),
        profile: "Default".into(),
        card: Card::default(),
    }
}

/// A made-up evening: a tracker looked at every second, for games every five.
#[derive(Default)]
struct Evening {
    tracker: Tracker,
    now: i64,
    games: Vec<RunningGame>,
    done: Vec<Session>,
}

impl Evening {
    fn new() -> Self {
        Self { now: T0, ..Self::default() }
    }

    fn with(mut self, games: &[&str]) -> Self {
        self.games = games.iter().map(|g| game(g)).collect();
        self
    }

    /// `ms` go by with `games` running.
    fn run(mut self, games: &[&str], ms: i64) -> Self {
        self = self.with(games);
        let until = self.now + ms;
        while self.now < until {
            self.step(sample(60.0, 360.0));
            self.now += SECOND;
        }
        self
    }

    fn step(&mut self, sample: Sample) {
        let look = (self.now / SECOND) % 5 == 0;
        let games = self.games.clone();
        self.done.extend(self.tracker.step(self.now, look.then_some(&games[..]), Some(&sample)));
    }

    /// `ms` go by without Candela: it stops, and starts again from its file.
    fn candela_gone(mut self, ms: i64) -> Self {
        self.tracker = Tracker::from_file(&self.tracker.to_file()).expect("its own file");
        self.now += ms;
        self
    }

    /// The summary of the only record there is, and whether it runs.
    fn only(&self) -> (Session, bool) {
        let all = self.tracker.summaries();
        assert_eq!(all.len(), 1, "{all:?}");
        all[0].clone()
    }
}

fn about(ms: i64, want: i64) -> bool {
    (ms - want).abs() <= 6 * SECOND
}

#[test]
fn a_game_is_recorded_from_its_begin_to_its_end() {
    let e = Evening::new().run(&[], 30 * SECOND).run(&["aces"], 40 * MINUTE);
    let (now, running) = e.only();
    assert!(running && now.begin == T0 + 30 * SECOND, "{now:?}");
    let e = e.run(&[], 10 * SECOND);
    // Over at once to see, finished for good once it can't come back.
    let (over, running) = e.only();
    assert!(!running && e.done.is_empty());
    assert!(about(over.end - over.begin, 40 * MINUTE) && about(over.played_ms, 40 * MINUTE), "{over:?}");
    let e = e.run(&[], 6 * MINUTE);
    assert!(!e.tracker.any());
    assert_eq!(e.done, [over]);
    let s = &e.done[0];
    assert_eq!((s.name.as_str(), s.game.as_deref(), s.program.as_deref()), ("ACES", Some("aces"), Some("aces.exe")));
    assert_eq!((s.kind, s.profile.as_deref()), (Kind::Game, Some("Default")));
    // 360 W for 40 minutes: 240 Wh. The CPU's power wasn't known.
    let energy = s.energy.expect("energy");
    assert!((energy.gpu_wh.expect("gpu") - 240.0).abs() < 1.0 && energy.cpu_wh.is_none(), "{energy:?}");
    assert_eq!(s.readings["gpu.power"], Stat { avg: 360.0, max: 360.0, of: None });
    assert_eq!(s.frames, None, "nothing measured it");
}

#[test]
fn averages_and_highest_values_are_of_the_seconds_it_ran() {
    let mut e = Evening::new().with(&["aces"]);
    for i in 0..300 {
        e.step(sample(if i < 150 { 50.0 } else { 70.0 }, 100.0));
        e.now += SECOND;
    }
    // After the game: hotter still, and not its business.
    e.games.clear();
    for _ in 0..60 {
        e.step(sample(if e.now % (5 * SECOND) == 0 { 90.0 } else { 70.0 }, 100.0));
        e.now += SECOND;
    }
    let (s, _) = e.only();
    let temp = &s.readings["gpu.temp"];
    assert!((temp.avg - 60.0).abs() < 0.3 && temp.max == 70.0, "{temp:?}");
    let fan = &s.readings["fan"];
    assert_eq!((fan.max, fan.of.as_deref()), (1070.0, Some("Fan 7")), "the one that was fastest");
}

/// `minutes` with the card running so.
fn on(mut e: Evening, minutes: i64, card: &serde_json::Value) -> Evening {
    let card: Card = serde_json::from_value(card.clone()).expect("a card");
    let until = e.now + minutes * MINUTE;
    while e.now < until {
        e.step(Sample { card: card.clone(), ..sample(60.0, 360.0) });
        e.now += SECOND;
    }
    e
}

#[test]
fn the_driver_and_tuning_of_most_of_the_time_are_kept() {
    let quiet = json!({ "driver": "581.15", "tuning": { "kind": "preset", "preset": "Quiet", "power_limit_w": 450.0 } });
    let own = json!({ "driver": "581.15", "tuning": { "kind": "own", "core_offset_mhz": 90.0 } });
    let e = on(Evening::new().with(&["aces"]), 10, &own);
    assert_eq!(json!(e.only().0.gpu), own);
    // Candela started again in between: what was counted before still counts.
    let e = on(e.candela_gone(MINUTE).with(&["aces"]), 15, &quiet);
    assert_eq!(json!(e.only().0.gpu), quiet);
    // Not known for the rest of the evening: only the driver is.
    let e = on(e, 60, &json!({}));
    assert_eq!(json!(e.only().0.gpu), json!({ "driver": "581.15" }));
    assert_eq!(on(Evening::new().with(&["aces"]), 10, &json!({})).only().0.gpu, None);
}

#[test]
fn a_driver_put_in_between_two_games_is_looked_up() {
    let e = Evening::new().run(&["aces"], 10 * MINUTE);
    assert_eq!(e.tracker.begins(), 1);
    // Gone and back, though it is one record; and beside another that runs on.
    let e = e.run(&[], MINUTE).run(&["aces"], MINUTE);
    assert_eq!((e.tracker.begins(), e.tracker.running()), (2, 1));
    let mut e = e.run(&["aces", "bold"], MINUTE);
    assert_eq!(e.tracker.begins(), 3);
    assert!(e.tracker.start("Test", e.now).is_some());
    assert_eq!(e.tracker.begins(), 4);
    // The second in which it begins was read with the driver from before.
    let mut e = Evening::new().with(&["aces"]);
    e.step(Sample { card: serde_json::from_value(json!({ "driver": "576.02" })).expect("a card"), ..sample(60.0, 360.0) });
    e.now += SECOND;
    let e = on(e, 3, &json!({}));
    assert_eq!(e.only().0.gpu, None);
}

#[test]
fn records_from_before_the_card_was_noted_are_read() {
    let kept = r#"{"id":"1","name":"Aces","begin":1,"end":2,"played_ms":1,"profile":"Gaming","readings":{}}"#;
    assert_eq!(serde_json::from_str::<Session>(kept).expect("readable").gpu, None);
    let open = format!(r#"[{{"id":"1","kind":"game","name":"Aces","game":"aces","begin":{T0},"seen":{},"played_ms":600000}}]"#, T0 + 10 * MINUTE);
    let open = Tracker::from_file(&open).expect("readable").summaries();
    assert_eq!((open.len(), open[0].0.gpu.clone()), (1, None));
}

#[test]
fn a_game_that_crashes_and_is_started_again_goes_on() {
    let e = Evening::new().run(&["aces"], 20 * MINUTE).run(&[], 4 * MINUTE).run(&["aces"], 20 * MINUTE);
    let (s, running) = e.only();
    assert!(running && e.done.is_empty());
    assert!(about(s.end - s.begin, 44 * MINUTE), "{s:?}");
    assert!(about(s.played_ms, 40 * MINUTE), "the time away doesn't count: {s:?}");
    // Longer than that: another evening.
    let e = e.run(&[], 6 * MINUTE).run(&["aces"], 10 * MINUTE).run(&[], 6 * MINUTE);
    assert_eq!(e.done.len(), 2);
    assert!(about(e.done[1].played_ms, 10 * MINUTE));
    assert_ne!(e.done[0].id, e.done[1].id);
}

#[test]
fn less_than_two_minutes_is_no_record() {
    let e = Evening::new().run(&["aces"], MINUTE).run(&[], 10 * SECOND);
    assert!(e.tracker.summaries().is_empty(), "not even while it could come back");
    let e = e.run(&[], 6 * MINUTE);
    assert!(e.done.is_empty() && !e.tracker.any());
    // Two short tries of the same game, one after the other, are one.
    let e = Evening::new().run(&["aces"], 90 * SECOND).run(&[], MINUTE).run(&["aces"], 90 * SECOND).run(&[], 6 * MINUTE);
    assert_eq!(e.done.len(), 1);
}

#[test]
fn candela_started_again_in_the_middle_goes_on_with_the_record() {
    let e = Evening::new().run(&["aces"], 20 * MINUTE).candela_gone(MINUTE);
    let begin = e.only().0.begin;
    assert!(!e.only().1, "not seen yet");
    let e = e.run(&["aces"], 20 * MINUTE);
    let (s, running) = e.only();
    assert!(running && s.begin == begin && about(s.end - s.begin, 41 * MINUTE), "{s:?}");
    assert!(about(s.played_ms, 40 * MINUTE), "{s:?}");
    let energy = s.energy.and_then(|e| e.gpu_wh).expect("energy");
    assert!((energy - 240.0).abs() < 1.5, "{energy}");
    // The PC was turned off with the game running: it ended when it was last seen.
    let e = e.candela_gone(12 * 60 * MINUTE).run(&["aces"], 5 * MINUTE);
    assert_eq!(e.done.len(), 1);
    assert!(about(e.done[0].end - begin, 41 * MINUTE));
    assert!(about(e.only().0.played_ms, 5 * MINUTE), "today's is another one");
}

#[test]
fn a_pc_that_sleeps_in_a_game_ends_its_record_there() {
    let mut e = Evening::new().run(&["aces"], 20 * MINUTE);
    e.now += 8 * 60 * MINUTE;
    let e = e.run(&["aces"], 20 * MINUTE);
    assert_eq!(e.done.len(), 1);
    assert!(about(e.done[0].end - T0, 20 * MINUTE), "{:?}", e.done[0]);
    assert!(about(e.only().0.played_ms, 20 * MINUTE));
    // A nap of two minutes: one record, without them.
    let mut e = Evening::new().run(&["aces"], 20 * MINUTE);
    e.now += 2 * MINUTE;
    let e = e.run(&["aces"], 20 * MINUTE);
    let (s, _) = e.only();
    assert!(e.done.is_empty() && about(s.played_ms, 40 * MINUTE) && about(s.end - s.begin, 42 * MINUTE), "{s:?}");
}

#[test]
fn a_clock_set_back_keeps_the_length() {
    let mut e = Evening::new().run(&["aces"], 20 * MINUTE);
    e.now -= 60 * MINUTE;
    let e = e.run(&["aces"], 10 * MINUTE);
    let (s, _) = e.only();
    assert!(e.done.is_empty() && about(s.end - s.begin, 30 * MINUTE) && about(s.played_ms, 30 * MINUTE), "{s:?}");
}

#[test]
fn two_games_at_once_have_a_record_each() {
    let e = Evening::new().run(&["aces"], 10 * MINUTE).run(&["aces", "hades"], 10 * MINUTE).run(&["hades"], 10 * MINUTE);
    let all = e.tracker.summaries();
    assert_eq!(e.done.len() + all.len(), 2);
    let aces = e.done.iter().chain(all.iter().map(|(s, _)| s)).find(|s| s.game.as_deref() == Some("aces")).expect("aces");
    assert!(about(aces.played_ms, 20 * MINUTE));
}

#[test]
fn a_program_that_turns_out_to_be_an_installed_game_takes_its_name() {
    let mut e = Evening::new();
    let program = RunningGame { name: "Foo-Win64.exe".into(), process: Some("Foo-Win64.exe".into()), ..game("foo-win64") };
    let known = RunningGame { id: "foo".into(), name: "Foo".into(), process: Some("Foo.exe".into()), ..program.clone() };
    for g in [&program, &known, &program] {
        e.games = vec![g.clone()];
        for _ in 0..90 {
            e.step(sample(50.0, 100.0));
            e.now += SECOND;
        }
    }
    let (s, _) = e.only();
    assert_eq!((s.name.as_str(), s.game.as_deref(), s.program.as_deref()), ("Foo", Some("foo"), Some("Foo.exe")));
}

#[test]
fn recording_by_hand_starts_stops_and_ends_after_a_day() {
    let mut t = Tracker::default();
    let begun = t.start("Cinebench", T0).expect("starts");
    assert_eq!((begun.kind, begun.name.as_str(), begun.game.as_deref()), (Kind::Manual, "Cinebench", None));
    assert!(t.start("Another", T0).is_none(), "one at a time");
    for i in 1..=30 {
        assert!(t.step(T0 + i * SECOND, Some(&[]), Some(&sample(80.0, 400.0))).is_empty());
    }
    let done = t.stop(T0 + 30 * SECOND + 400).expect("stops");
    // Short, and kept: it was asked for.
    assert_eq!((done.end - done.begin, done.played_ms), (30_400, 30_400));
    assert_eq!(done.readings["gpu.temp"].max, 80.0);
    assert!(t.stop(T0).is_none() && !t.any());

    let mut e = Evening::new();
    e.tracker.start("", e.now).expect("starts");
    let mut ended = None;
    for _ in 0..(25 * 3600) {
        e.step(sample(50.0, 100.0));
        ended = ended.or((!e.done.is_empty()).then_some(e.now));
        e.now += SECOND;
    }
    assert_eq!(ended, Some(T0 + 24 * 60 * MINUTE), "forgotten");
    assert_eq!(e.done.len(), 1);
}

#[test]
fn frames_count_for_the_program_they_are_of() {
    let any = |_: &str| true;
    let mut e = Evening::new().run(&["aces"], 5 * MINUTE);
    // Five minutes at 100 fps with a stutter each second; the browser beside it.
    for _ in 0..300 {
        let mut second = [10.0f32; 96];
        second[7] = 50.0;
        e.tracker.frames("ACES.exe", News::Frames(&second), any);
        e.tracker.frames("firefox.exe", News::Frames(&[16.7; 60]), any);
    }
    let f = e.only().0.frames.expect("measured");
    assert_eq!((f.fps, f.low_1, f.low_01), (96.0, Some(20.0), Some(20.0)));
    assert_eq!((f.frames, f.seconds, f.under_60), (28_800, 300.0, 0.0));
    // It goes on over a restart of Candela, in the same tally.
    let mut e = e.candela_gone(20 * SECOND).run(&["aces"], MINUTE);
    e.tracker.frames("aces.exe", News::Frames(&[10.0; 100]), any);
    assert_eq!(e.only().0.frames.expect("measured").frames, 28_900);
    // Gone: what comes late isn't its own.
    let mut e = e.run(&[], 10 * SECOND);
    e.tracker.frames("aces.exe", News::Frames(&[10.0; 100]), any);
    assert_eq!(e.only().0.frames.expect("measured").frames, 28_900);
}

#[test]
fn a_glance_at_the_frame_rate_is_not_the_game_s() {
    let mut e = Evening::new().run(&["aces"], 60 * MINUTE);
    e.tracker.frames("aces.exe", News::Frames(&vec![10.0; 100 * 60]), |_| true);
    assert_eq!(e.only().0.frames, None, "one minute of sixty");
    e.tracker.frames("aces.exe", News::Period { frames: 100 * 600, ms: 600_000 }, |_| true);
    let f = e.only().0.frames.expect("eleven of sixty");
    assert_eq!((f.fps, f.low_1, f.seconds), (100.0, None, 660.0), "RivaTuner says no single frame's time");
}

#[test]
fn by_hand_the_program_with_the_most_frames_counts() {
    let mut e = Evening::new();
    e.tracker.start("Benchmark", e.now).expect("starts");
    let mut e = e.run(&[], MINUTE);
    let game = |p: &str| p != "chrome.exe";
    e.tracker.frames("chrome.exe", News::Frames(&[16.0; 3000]), game);
    e.tracker.frames("heaven.exe", News::Frames(&[5.0; 6000]), game);
    e.tracker.frames("menu.exe", News::Frames(&[2.0; 6000]), game);
    let f = e.only().0.frames.expect("measured");
    assert_eq!((f.fps, f.seconds), (200.0, 30.0));
}

/* ───────────────────────── Files ───────────────────────── */

struct Folder(std::path::PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("candela-sessions-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("a folder");
        Self(dir)
    }

    fn text(&self) -> String {
        std::fs::read_to_string(self.0.join("sessions.jsonl")).unwrap_or_default()
    }

    fn put(&self, name: &str, text: impl AsRef<[u8]>) {
        std::fs::write(self.0.join(name), text).expect("a file");
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn session(begin: i64) -> Session {
    Session { id: begin.to_string(), name: "Hades".into(), game: Some("hades".into()), begin, end: begin + 10 * MINUTE, played_ms: 10 * MINUTE, ..Session::default() }
}

#[test]
fn records_are_kept_as_lines_and_read_back() {
    let dir = Folder::new("lines");
    let done = Evening::new().run(&["aces"], 10 * MINUTE).run(&[], 6 * MINUTE).done;
    let (mut store, _) = Store::open(&dir.0, T0);
    store.add(done.clone(), T0 + 60 * MINUTE);
    store.add(vec![session(T0 + 60 * MINUTE)], T0 + 70 * MINUTE);
    let text = dir.text();
    assert_eq!(text.lines().count(), 2);
    assert!(text.lines().all(|l| l.starts_with(r#"{"v":1,"#) && l.len() < 1000), "{text}");
    let (store, _) = Store::open(&dir.0, T0 + 70 * MINUTE);
    let names: Vec<&str> = store.newest_first().iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["Hades", "ACES"]);
    assert_eq!(store.get(&done[0].id), Some(&done[0]));
}

#[test]
fn broken_lines_are_left_out_and_those_of_a_newer_version_stay() {
    let dir = Folder::new("broken");
    let good = format!(r#"{{"v":1,"id":"1","name":"Hades","begin":{T0},"end":{},"played_ms":1}}"#, T0 + 1);
    let newer = format!(r#"{{"v":2,"id":"9","title":{{"en":"Hades"}},"end":{T0}}}"#);
    let upside_down = format!(r#"{{"v":1,"id":"3","name":"x","begin":{T0},"end":5,"played_ms":1}}"#);
    dir.put("sessions.jsonl", format!("{good}\nnonsense\n{newer}\n{upside_down}\n{{\"v\":1,\"id\":\"2\",\"na"));
    let (mut store, _) = Store::open(&dir.0, T0);
    assert_eq!(store.newest_first().len(), 1);
    assert_eq!(store.error(), None);
    store.add(vec![session(T0)], T0);
    let text = dir.text();
    assert_eq!(text.lines().count(), 3, "{text}");
    assert!(text.lines().any(|l| l == newer), "as it was: {text}");
    // All of them means all of them.
    assert_eq!(store.delete_all(), 2);
    assert_eq!(dir.text(), "");
}

#[test]
fn a_file_that_can_t_be_read_is_not_written_over() {
    let dir = Folder::new("unreadable");
    dir.put("sessions.jsonl", [0xff, 0xfe, 0x00, 0x41]);
    let (mut store, _) = Store::open(&dir.0, T0);
    assert!(store.error().is_some());
    store.add(vec![session(T0)], T0);
    assert_eq!(store.newest_first().len(), 1, "there for this run");
    assert_eq!(std::fs::read(dir.0.join("sessions.jsonl")).expect("the file"), [0xff, 0xfe, 0x00, 0x41]);
    // Until the user deletes them all.
    store.delete_all();
    store.add(vec![session(T0)], T0);
    assert!(store.error().is_none() && dir.text().lines().count() == 1);
}

#[test]
fn a_broken_file_of_what_ran_starts_afresh_and_a_finished_record_isn_t_there_twice() {
    let dir = Folder::new("open");
    dir.put("sessions-open.json", r#"[{"id": "1", "begin": "#);
    let (_, open) = Store::open(&dir.0, T0);
    assert!(!open.any());
    // A crash after the record was kept and before the other file was written.
    let e = Evening::new().run(&["aces"], 10 * MINUTE);
    let (s, _) = e.only();
    let (mut store, _) = Store::open(&dir.0, T0);
    store.write_open(&e.tracker.to_file());
    store.add(vec![s], T0 + 10 * MINUTE);
    let (_, open) = Store::open(&dir.0, T0 + 10 * MINUTE);
    assert!(!open.any());
    // Nothing runs: no file.
    store.write_open(&Tracker::default().to_file());
    assert!(!dir.0.join("sessions-open.json").exists());
}

#[test]
fn the_oldest_records_go() {
    let dir = Folder::new("limits");
    let (mut store, _) = Store::open(&dir.0, T0);
    let day = 24 * 60 * MINUTE;
    let many: Vec<Session> = (0..MOST as i64 + 20).map(|i| session(T0 + i * 20 * MINUTE)).collect();
    store.add(many, T0 + 14 * day);
    assert_eq!(store.newest_first().len(), MOST);
    assert_eq!(store.newest_first().last().map(|s| s.begin), Some(T0 + 20 * 20 * MINUTE));
    let size = dir.text().len();
    assert!(size < 400 * MOST, "{size} bytes");
    // Two years on.
    let (store, _) = Store::open(&dir.0, T0 + (DAYS + 5) * day);
    assert!(!store.newest_first().is_empty() && store.newest_first().iter().all(|s| s.end >= T0 + 5 * day));
}
