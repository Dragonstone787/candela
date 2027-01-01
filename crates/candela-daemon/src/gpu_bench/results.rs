//! The benchmark's results and their file: `<config dir>/gpu-bench/results.json`,
//! the newest first, [`MOST`] at most. A result left open (Candela or the PC went
//! down while the benchmark ran) is in `open.json` beside it, and becomes a failed
//! one at the next start ([`Store::recover`]). The demo keeps its own in memory.

use crate::gpu::marker::Boot;
use crate::state::{AppState, lock};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// Results kept.
pub const MOST: usize = 200;
/// Longest name a result can have, in characters.
pub const LONGEST_NAME: usize = 60;
const FILE: &str = "results.json";
const OPEN_FILE: &str = "open.json";
/// Largest file read: 200 results are about 200 KB.
const MAX_FILE: u64 = 4 << 20;
/// The version of the file's form.
const VERSION: u64 = 1;

/// Whose benchmark it was.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    #[default]
    Candela,
    /// An installed program's.
    Program,
}

/// The installed program of a result.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Named {
    pub id: String,
    pub name: String,
    /// Its own version, where its installation says one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}

/// What kind of values were on the card.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum On {
    Stock,
    /// An automatic tuning's result.
    Tuning,
    /// A saved preset's.
    Preset,
    /// Values set by hand.
    Manual,
    /// Another program's, or it couldn't be said.
    #[default]
    Other,
}

/// The values on the card while it ran.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OnCard {
    pub kind: On,
    /// The tuning's goal or the preset's name.
    pub name: Option<String>,
    /// "+90 MHz · 1950 MHz"; empty at stock.
    pub text: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    #[default]
    Done,
    Stopped,
    Failed,
}

/// A part of Candela's benchmark.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PartResult {
    pub id: String,
    pub name: String,
    pub value: f64,
    pub unit: String,
    pub power_w: Option<f64>,
}

/// One result, as kept and as the page gets it. Averages, except the
/// temperatures and the pin's current: the highest.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Outcome {
    /// Its start in digits (`20261225-101112-123`).
    pub id: String,
    /// Its start, ms since 1970.
    pub at: i64,
    pub card: String,
    pub card_name: String,
    pub kind: Kind,
    pub program: Option<Named>,
    /// The number of the work it did.
    pub version: u32,
    pub driver: Option<String>,
    /// The name the user gave it.
    pub name: String,
    pub values: OnCard,
    pub state: State,
    /// Why it failed, or what is missing from it.
    pub why: Option<String>,
    pub score: Option<f64>,
    pub parts: Vec<PartResult>,
    pub fps: Option<f64>,
    /// The frame rate of the slowest hundredth of all frames.
    pub low_1: Option<f64>,
    /// How long was measured.
    pub seconds: f64,
    pub power_w: Option<f64>,
    pub score_per_w: Option<f64>,
    pub clock_mhz: Option<f64>,
    pub volt_mv: Option<f64>,
    pub temp_c: Option<f64>,
    pub hotspot_c: Option<f64>,
    pub vram_c: Option<f64>,
    /// The highest current on a pin of the power plug, where a sensor reads it.
    pub pin_a: Option<f64>,
    /// The card ran at its power limit for at least half of the time.
    pub limited: bool,
    /// What it used over `seconds`.
    pub energy_wh: Option<f64>,
}

/// A benchmark that runs, as `open.json` has it.
#[derive(Serialize, Deserialize)]
struct Open {
    result: Outcome,
    boot: Option<Boot>,
}

/// Where the results are: files, or the demo's memory.
pub enum Store {
    Disk(PathBuf),
    Demo,
}

/// Digits and dashes only, as [`super::super::gpu_test::control::run_id`] makes them.
fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 40 && id.chars().all(|c| c.is_ascii_digit() || c == '-')
}

/// Why the saved results aren't shown, in `GET /api/gpu-bench` (`results_unread`).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Unread {
    /// `set_aside`: the file was damaged, is kept as `results.json.bad`, and a new
    /// one begins. `newer`: a newer version of Candela wrote it; it stays as it is and
    /// nothing is kept until that version is back. `unreadable`: it can't be read or
    /// set aside.
    pub kind: &'static str,
    /// The error, in English.
    pub detail: String,
}

/// Why a results file can't be read.
enum Bad {
    Damaged(String),
    Newer(String),
    Unreadable(String),
}

/// The results in the file at `path`, each read for itself: one that can't be
/// read is left out. `Err`: the file is there and isn't one of results.
fn read(path: &Path) -> Result<Vec<Outcome>, Bad> {
    let bytes = match candela_games::files::read(path, MAX_FILE) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(Bad::Unreadable(format!("{}: {e}", path.display()))),
    };
    let v: Value = serde_json::from_slice(&bytes).map_err(|e| Bad::Damaged(format!("{}: {e}", path.display())))?;
    let Some(version) = v["v"].as_u64() else {
        return Err(Bad::Damaged(format!("{} has no version", path.display())));
    };
    if version > VERSION {
        return Err(Bad::Newer(format!("{} was written by a newer version of Candela", path.display())));
    }
    let list = v["results"].as_array().cloned().unwrap_or_default();
    Ok(list.into_iter().filter_map(|r| serde_json::from_value::<Outcome>(r).ok()).filter(|r| valid_id(&r.id)).collect())
}

/// [`read`], where a damaged file is set aside as `.bad` and a new list begins;
/// why the results aren't shown goes to `s.gpu_bench.unread`.
fn load(s: &AppState, dir: &Path) -> Result<Vec<Outcome>, String> {
    let path = dir.join(FILE);
    let got = read(&path);
    let mut unread = lock(&s.gpu_bench.unread);
    let (kind, detail) = match got {
        Ok(list) => {
            // That a file was set aside is still true; the rest is gone with the file.
            if unread.as_ref().is_some_and(|u| u.kind != "set_aside") {
                *unread = None;
            }
            return Ok(list);
        }
        Err(Bad::Damaged(e)) => match candela_core::files::rename(&path, &path.with_extension("json.bad")) {
            Ok(()) => {
                tracing::warn!("GPU benchmark: the results can't be read ({e}); set aside as {FILE}.bad");
                *unread = Some(Unread { kind: "set_aside", detail: e });
                return Ok(Vec::new());
            }
            Err(r) => ("unreadable", format!("{e}; it couldn't be set aside: {r}")),
        },
        Err(Bad::Newer(e)) => ("newer", e),
        Err(Bad::Unreadable(e)) => ("unreadable", e),
    };
    *unread = Some(Unread { kind, detail: detail.clone() });
    Err(detail)
}

impl Store {
    pub fn of(s: &AppState) -> Store {
        if super::is_demo(s) { Store::Demo } else { Store::Disk(super::dir(s)) }
    }

    /// Changes the list and writes it; what `change` gives.
    fn edit<T>(&self, s: &AppState, change: impl FnOnce(&mut Vec<Outcome>) -> T) -> Result<T, String> {
        // One change at a time, from the read to the write.
        let mut demo = lock(&s.gpu_bench.results);
        let Store::Disk(dir) = self else {
            return Ok(change(demo.get_or_insert_with(super::demo::results)));
        };
        let mut list = load(s, dir)?;
        let out = change(&mut list);
        list.sort_by(|a, b| (b.at, &b.id).cmp(&(a.at, &a.id)));
        list.truncate(MOST);
        crate::gpu_test::write_json(&dir.join(FILE), &json!({ "v": VERSION, "results": list }))?;
        Ok(out)
    }

    /// Every result, the newest first.
    pub fn all(&self, s: &AppState) -> Vec<Outcome> {
        let mut demo = lock(&s.gpu_bench.results);
        let mut list = match self {
            Store::Demo => demo.get_or_insert_with(super::demo::results).clone(),
            Store::Disk(dir) => load(s, dir).unwrap_or_else(|e| {
                tracing::warn!("GPU benchmark: the results can't be read: {e}");
                Vec::new()
            }),
        };
        list.sort_by(|a, b| (b.at, &b.id).cmp(&(a.at, &a.id)));
        list
    }

    pub fn add(&self, s: &AppState, r: Outcome) -> Result<(), String> {
        self.edit(s, |list| list.push(r))
    }

    /// Deletes result `id`; false when there is none.
    pub fn delete(&self, s: &AppState, id: &str) -> Result<bool, String> {
        self.edit(s, |list| {
            let n = list.len();
            list.retain(|r| r.id != id);
            list.len() != n
        })
    }

    /// Gives result `id` a name; `None` when there is none.
    pub fn rename(&self, s: &AppState, id: &str, name: &str) -> Result<Option<Outcome>, String> {
        self.edit(s, |list| {
            let r = list.iter_mut().find(|r| r.id == id)?;
            r.name = name.into();
            Some(r.clone())
        })
    }

    /// Notes that `r` runs from now on.
    pub fn open(&self, r: &Outcome) {
        let Store::Disk(dir) = self else { return };
        if let Err(e) = crate::gpu_test::write_json(&dir.join(OPEN_FILE), &Open { result: r.clone(), boot: Some(Boot::current()) }) {
            tracing::warn!("GPU benchmark: it couldn't be noted that it runs: {e}");
        }
    }

    /// It ended.
    pub fn close(&self) {
        if let Store::Disk(dir) = self {
            let _ = candela_games::files::remove(&dir.join(OPEN_FILE));
        }
    }

    /// After a start: a benchmark that still "runs" went down with Candela or the
    /// PC, and is a failed one.
    pub fn recover(&self, s: &AppState) {
        let Store::Disk(dir) = self else { return };
        let Ok(bytes) = candela_games::files::read(&dir.join(OPEN_FILE), MAX_FILE) else { return };
        if let Ok(mut open) = serde_json::from_slice::<Open>(&bytes) {
            let same = open.boot.as_ref().and_then(|b| b.same(&Boot::current()));
            open.result.state = State::Failed;
            open.result.why = Some(if same == Some(false) { PC_DOWN } else { SERVICE_DOWN }.into());
            tracing::warn!("GPU benchmark: the last one didn't end: {}", open.result.why.as_deref().unwrap_or_default());
            if let Err(e) = self.add(s, open.result) {
                tracing::warn!("GPU benchmark: {e}");
                return;
            }
        }
        self.close();
    }
}

pub const PC_DOWN: &str = "the PC went down during the benchmark (it crashed, froze or lost power)";
pub const SERVICE_DOWN: &str = "Candela ended during the benchmark";
