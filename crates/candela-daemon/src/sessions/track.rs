//! What is recorded now: the begin and end of each record, and the sums its summary is
//! worked out from. Plain code that is told the time, tested with made-up ones.
//!
//! - A game **begins** at the look that sees it first and **ends** at the last look that
//!   saw it. Gone, it is *away*: it counts as over at once (the list shows it so), and
//!   goes on when it is back within [`GRACE`]. Only then is it finished for good.
//! - **Any gap** is judged alike: the game gone, Candela gone (what ran is read back from
//!   its file, as away since the last save), the PC asleep (no second passed here). Up
//!   to [`GRACE`] the record goes on, without the time in between; past it, it ended
//!   when it was last seen, and what runs now is another one.
//! - **Sums**: of each reading how many values, their sum and the highest; the energy as
//!   power by time; the time each profile, driver and tuning of the graphics card ran;
//!   the frames in a tally. All of constant size, however long the game.
//! - A **clock set back** moves the begin along, so that the length stays right.

use super::card::{self, Card, Counted, Driver};
use super::{Energy, Frames, GRACE, Kind, LEAST, LONGEST_BY_HAND, Session, Stat};
use crate::programs::{RunningGame, bare};
use crate::quick;
use crate::state::{AppState, lock};
use candela_osd::{News, Tally};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

/// The readings summed up, by their names in the history, besides the fans.
pub const READINGS: &[&str] = &[
    "cpu.temp",
    "cpu.load",
    CPU_POWER,
    "gpu.temp",
    "gpu.hotspot",
    "gpu.load",
    GPU_POWER,
    "gpu.clock",
    quick::COOLANT,
];
const CPU_POWER: &str = "cpu.power";
const GPU_POWER: &str = "gpu.power";
/// The fastest fan (no pump) of each moment.
pub const FAN: &str = "fan";
/// How old a value may be to count.
const FRESH: Duration = Duration::from_secs(5);
/// The fans, where the coolant's temperature comes from and what the graphics card runs
/// with are looked up this often.
const REFRESH: Duration = Duration::from_secs(10);
/// Two seconds further apart than this: nothing is counted for the time between.
const STEP_MS: i64 = 5_000;
/// Most games recorded at a time, and most programs whose frames are counted for a
/// recording by hand.
const MOST_OPEN: usize = 8;
const MOST_TALLIES: usize = 4;
/// The frame rate is a record's when it was measured this long and for this part of
/// the time: a glance at the on-screen display says nothing of the evening.
const LEAST_FRAMES_S: f64 = 10.0;
const LEAST_FRAMES_PART: f64 = 0.1;

/// What one second read.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sample {
    pub values: Vec<(&'static str, f32)>,
    /// The fastest fan's speed and name.
    pub fan: Option<(f32, String)>,
    pub profile: String,
    pub card: Card,
}

/// Reads the seconds' values.
#[derive(Default)]
pub struct Gauge {
    /// The coolant's signal, as last found, and the fans with their names.
    coolant: Option<String>,
    fans: Vec<((String, String), String)>,
    card: Card,
    driver: Driver,
    made: Option<Instant>,
}

impl Gauge {
    /// `begins`: [`Tracker::begins`].
    pub fn read(&mut self, state: &AppState, begins: u64, now: Instant) -> Sample {
        if self.made.is_none_or(|at| now.saturating_duration_since(at) >= REFRESH) {
            self.coolant = quick::coolant_signal(state);
            self.fans = crate::fans::with_speed(state);
            self.card = card::look(state);
            self.made = Some(now);
        }
        let values: Vec<_> = {
            let bus = lock(&state.signals);
            READINGS
                .iter()
                .filter_map(|&name| {
                    let signal = if name == quick::COOLANT { self.coolant.as_deref()? } else { name };
                    Some((name, bus.get_fresh(signal, FRESH).filter(|v| v.is_finite())?))
                })
                .collect()
        };
        let rpms = state.fans.rpms(self.fans.iter().map(|((d, c), _)| (d.as_str(), c.as_str())));
        let fan = rpms
            .into_iter()
            .zip(&self.fans)
            .filter_map(|(rpm, (_, name))| Some((rpm?, name)))
            .max_by_key(|&(rpm, _)| rpm)
            .map(|(rpm, name)| (rpm as f32, name.clone()));
        // Without a card there is none to tell of.
        let mut card = Card::default();
        if values.iter().any(|(name, _)| name.starts_with("gpu.")) {
            card.clone_from(&self.card);
            if let Some(installed) = self.driver.at(begins, || card::installed_driver(state)) {
                card.driver = Some(installed.to_string());
            }
        }
        Sample { values, fan, profile: state.active_profile(), card }
    }
}

/// One reading summed up.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Sum {
    n: u64,
    sum: f64,
    max: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    of: Option<String>,
}

impl Sum {
    fn add(&mut self, v: f64, of: Option<&str>) {
        if self.n == 0 || v > self.max {
            self.max = v;
            if of != self.of.as_deref() {
                self.of = of.map(str::to_string);
            }
        }
        self.n += 1;
        self.sum += v;
    }

    fn stat(&self) -> Option<Stat> {
        (self.n > 0).then(|| Stat { avg: round(self.sum / self.n as f64, 1), max: round(self.max, 1), of: self.of.clone() })
    }
}

fn round(v: f64, digits: i32) -> f64 {
    let by = 10f64.powi(digits);
    (v * by).round() / by
}

/// A record that runs, or ended moments ago.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Open {
    id: String,
    kind: Kind,
    name: String,
    game: Option<String>,
    program: Option<String>,
    begin: i64,
    /// When it was last known to run.
    seen: i64,
    /// Gone since then.
    away: bool,
    played_ms: i64,
    /// How long each profile ran (ms).
    profiles: BTreeMap<String, i64>,
    card: Counted,
    sums: BTreeMap<String, Sum>,
    /// Watt-seconds, and whether the power was ever known.
    cpu_ws: Option<f64>,
    gpu_ws: Option<f64>,
    /// The frames, by program (compared names).
    tallies: BTreeMap<String, Tally>,
    /// The game's programs that run (compared names); empty where none is known.
    programs: BTreeSet<String>,
}

impl Open {
    fn is(&self, game: &RunningGame) -> bool {
        self.kind == Kind::Game
            && (self.game.as_deref() == Some(game.id.as_str())
                // Known by its program alone before, by its store's entry now, or the other way.
                || self.game.as_ref().is_some_and(|id| game.programs.contains(id))
                || self.programs.contains(&game.id))
    }

    /// Counts the `ms` since the last second, and its values.
    fn add(&mut self, ms: i64, sample: Option<&Sample>) {
        self.played_ms += ms;
        let Some(s) = sample else { return };
        if !s.profile.is_empty() {
            *self.profiles.entry(s.profile.clone()).or_default() += ms.max(1);
        }
        self.card.add(ms, &s.card);
        for &(name, v) in &s.values {
            let v = f64::from(v);
            self.sums.entry(name.to_string()).or_default().add(v, None);
            let energy = match name {
                CPU_POWER => &mut self.cpu_ws,
                GPU_POWER => &mut self.gpu_ws,
                _ => continue,
            };
            *energy.get_or_insert(0.0) += v.max(0.0) * ms as f64 / 1000.0;
        }
        if let Some((rpm, name)) = &s.fan {
            self.sums.entry(FAN.to_string()).or_default().add(f64::from(*rpm), Some(name));
        }
    }

    /// The summary of what was counted so far.
    fn summary(&self) -> Session {
        let wh = |ws: Option<f64>| ws.map(|ws| round(ws / 3600.0, 1));
        let energy = Energy { cpu_wh: wh(self.cpu_ws), gpu_wh: wh(self.gpu_ws) };
        let length = (self.seen - self.begin).max(0);
        Session {
            id: self.id.clone(),
            kind: self.kind,
            name: self.name.clone(),
            game: self.game.clone(),
            program: self.program.clone(),
            begin: self.begin,
            end: self.seen,
            // The seconds until the look that missed it were counted too.
            played_ms: self.played_ms.min(length),
            profile: self.profiles.iter().max_by_key(|(_, ms)| **ms).map(|(p, _)| p.clone()),
            gpu: self.card.most(self.played_ms),
            readings: self.sums.iter().filter_map(|(name, s)| Some((name.clone(), s.stat()?))).collect(),
            energy: (energy != Energy::default()).then_some(energy),
            frames: self.frames(),
        }
    }

    fn frames(&self) -> Option<Frames> {
        let t = self.tallies.values().max_by(|a, b| a.seconds().total_cmp(&b.seconds()))?;
        let least = (self.played_ms as f64 / 1000.0 * LEAST_FRAMES_PART).max(LEAST_FRAMES_S);
        if t.seconds() < least {
            return None;
        }
        let lows = t.lows();
        Some(Frames {
            fps: round(t.fps()?, 1),
            low_1: lows.map(|l| round(l.low_1.into(), 1)),
            low_01: lows.map(|l| round(l.low_01.into(), 1)),
            under_60: round(t.slow_share()?, 4),
            frames: t.frames(),
            seconds: round(t.seconds(), 0),
        })
    }

    /// Whether it is worth keeping.
    fn counts(&self) -> bool {
        self.kind == Kind::Manual || self.played_ms >= ms(LEAST)
    }
}

fn ms(d: Duration) -> i64 {
    i64::try_from(d.as_millis()).unwrap_or(i64::MAX)
}

/// Everything recorded now; see the module docs.
#[derive(Default)]
pub struct Tracker {
    open: Vec<Open>,
    /// The time of the last second.
    last: Option<i64>,
    begins: u64,
}

impl Tracker {
    /// What ran when Candela stopped, from its file: away since it was last seen.
    pub fn from_file(text: &str) -> Result<Self, String> {
        let mut open: Vec<Open> = serde_json::from_str(text).map_err(|e| e.to_string())?;
        open.truncate(MOST_OPEN + 1);
        open.retain(|o| !o.id.is_empty() && o.begin <= o.seen);
        for o in &mut open {
            o.away = true;
        }
        Ok(Self { open, ..Self::default() })
    }

    /// What runs, for its file.
    pub fn to_file(&self) -> String {
        serde_json::to_string(&self.open).unwrap_or_else(|_| "[]".into())
    }

    /// Leaves out records that are kept already (a crash between the two files).
    pub fn without(&mut self, kept: impl Fn(&str) -> bool) {
        self.open.retain(|o| !kept(&o.id));
    }

    /// How many run now.
    pub fn running(&self) -> usize {
        self.open.iter().filter(|o| !o.away).count()
    }

    /// How often a record began, or a game was back, since Candela started.
    pub fn begins(&self) -> u64 {
        self.begins
    }

    /// Something runs, or may go on.
    pub fn any(&self) -> bool {
        !self.open.is_empty()
    }

    /// The summaries so far, each with whether it runs now. A game that is over and was
    /// too short isn't among them.
    pub fn summaries(&self) -> Vec<(Session, bool)> {
        self.open.iter().filter(|o| !o.away || o.counts()).map(|o| (o.summary(), !o.away)).collect()
    }

    /// One second. `games`: those that run, when it was just looked. Returns the
    /// records that are over for good.
    pub fn step(&mut self, now: i64, games: Option<&[RunningGame]>, sample: Option<&Sample>) -> Vec<Session> {
        self.follow_clock(now);
        let since = self.last.replace(now).map_or(0, |last| now - last);
        let mut done = Vec::new();
        // Nothing ran here for long: asleep, or Candela was gone.
        self.finish(|o| now - o.seen > ms(GRACE), &mut done);
        let step = if since <= STEP_MS { since } else { 0 };

        if let Some(games) = games {
            for o in self.open.iter_mut().filter(|o| o.kind == Kind::Game) {
                let away = !games.iter().any(|g| o.is(g));
                self.begins += u64::from(o.away && !away);
                o.away = away;
            }
            for g in games {
                if let Some(o) = self.open.iter_mut().find(|o| o.is(g)) {
                    o.programs.clone_from(&g.programs);
                    o.seen = now;
                    // Its own name, once it is known by more than its program's.
                    if o.game.as_deref() != Some(g.id.as_str()) && g.process.as_ref() != Some(&g.name) {
                        (o.game, o.name, o.program) = (Some(g.id.clone()), g.name.clone(), g.process.clone());
                    }
                } else if self.open.len() < MOST_OPEN {
                    let begun = Open {
                        name: g.name.clone(),
                        game: Some(g.id.clone()),
                        program: g.process.clone(),
                        programs: g.programs.clone(),
                        ..self.begin(Kind::Game, now)
                    };
                    self.open.push(begun);
                }
            }
        }
        for o in &mut self.open {
            if o.kind == Kind::Manual {
                (o.away, o.seen) = (false, now);
            }
            if !o.away {
                // Not the time before it began, nor the time it was away.
                o.add(step.min(now - o.begin), sample);
            }
        }
        self.finish(|o| o.kind == Kind::Manual && o.seen - o.begin >= ms(LONGEST_BY_HAND), &mut done);
        done
    }

    fn begin(&mut self, kind: Kind, now: i64) -> Open {
        self.begins += 1;
        let mut id = now;
        while self.open.iter().any(|o| o.id == id.to_string()) {
            id += 1;
        }
        Open { id: id.to_string(), kind, begin: now, seen: now, ..Open::default() }
    }

    /// Takes the records out that `over` says so of; those worth keeping go to `done`.
    fn finish(&mut self, over: impl Fn(&Open) -> bool, done: &mut Vec<Session>) {
        self.open.retain(|o| {
            let over = over(o);
            if over && o.counts() {
                done.push(o.summary());
            }
            !over
        });
    }

    /// The clock was set back: every time here moves along.
    fn follow_clock(&mut self, now: i64) {
        // What came from a file has no last second here, but a time it was seen.
        let last = self.last.or_else(|| self.open.iter().map(|o| o.seen).max());
        let Some(back) = last.map(|last| last - now).filter(|&back| back > 0) else { return };
        for o in &mut self.open {
            o.begin -= back;
            o.seen -= back;
        }
        self.last = self.last.map(|last| last - back);
    }

    /// Starts a recording by hand, unless one runs.
    pub fn start(&mut self, name: &str, now: i64) -> Option<Session> {
        if self.open.iter().any(|o| o.kind == Kind::Manual) {
            return None;
        }
        // Counted from here on, also where nothing looked before.
        self.last.get_or_insert(now);
        let begun = Open { name: name.to_string(), ..self.begin(Kind::Manual, now) };
        let summary = begun.summary();
        self.open.push(begun);
        Some(summary)
    }

    /// Stops it; its summary.
    pub fn stop(&mut self, now: i64) -> Option<Session> {
        let at = self.open.iter().position(|o| o.kind == Kind::Manual)?;
        let mut o = self.open.remove(at);
        // Since the last second; one from a file ended when it was last seen.
        if !o.away && now > o.seen && now - o.seen <= STEP_MS {
            o.played_ms += now - o.seen;
            o.seen = now;
        }
        Some(o.summary())
    }

    /// Ends everything.
    pub fn end_all(&mut self, now: i64) -> Vec<Session> {
        self.follow_clock(now);
        let mut done = Vec::new();
        self.finish(|_| true, &mut done);
        self.last = None;
        done
    }

    /// Forgets the games that are over but not finished yet, `id` or all of them, and
    /// says how many of them there were to see; `Err` when `id` runs now.
    pub fn forget(&mut self, id: Option<&str>) -> Result<usize, ()> {
        let this = |o: &Open| id.is_none_or(|id| o.id == id);
        if id.is_some() && self.open.iter().any(|o| this(o) && !o.away) {
            return Err(());
        }
        let seen = self.open.iter().filter(|o| o.away && this(o) && o.counts()).count();
        self.open.retain(|o| !(o.away && this(o)));
        Ok(seen)
    }

    /// Counts frames of `process`, the program in front, for the records they belong to.
    pub fn frames(&mut self, process: &str, news: News<'_>, may_be_game: impl Fn(&str) -> bool) {
        let program = bare(process);
        for o in self.open.iter_mut().filter(|o| !o.away) {
            let counts = match o.kind {
                Kind::Game if o.programs.is_empty() => may_be_game(process),
                Kind::Game => o.programs.contains(&program),
                Kind::Manual => may_be_game(process),
            };
            if !counts || (o.tallies.len() >= MOST_TALLIES && !o.tallies.contains_key(&program)) {
                continue;
            }
            // A game's programs are one game: its frames go to one tally.
            let key = if o.kind == Kind::Game { String::new() } else { program.clone() };
            o.tallies.entry(key).or_default().add(news);
        }
    }
}
