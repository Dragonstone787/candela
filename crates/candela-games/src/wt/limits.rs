//! Aircraft limits, for the overspeed and over-G warnings: the indicated
//! airspeed and the Mach number above which an aircraft's wings are damaged or
//! torn off, and the load they break at, by the name War Thunder's telemetry
//! gives the aircraft (`/indicators` `type`, such as `mig-21_bis`).
//!
//! The load is a force: the lift one wing (one half of the wing) carries when
//! it breaks, pulling and pushing (`wing_load`, newtons). The G that takes
//! depends on how heavy the aircraft is: [`Load::g_limits`] works it out from
//! its empty mass with oil (`mass`) and the fuel the telemetry says is left
//! (`fuel` when it doesn't say: a full load), as 2 x load / (mass x g). Bombs,
//! rockets and missiles carried aren't in the telemetry, so a loaded aircraft
//! breaks a little sooner than that.
//!
//! Candela comes with no such numbers: they are the game's. They are read from a
//! file of the user's own, named [`FILE`], next to the configuration file (its
//! form is in docs/develop/api/games.md), again at the start of each battle when
//! it changed. Without one there are no warnings, and War Thunder's events,
//! signals and page don't speak of them.
//!
//! Swing-wing aircraft have limits per wing position; the telemetry doesn't say
//! how the wings are swept, so they get no warning, and neither does an aircraft
//! the table doesn't know. Nothing is guessed.

use serde::Deserialize;
use std::collections::{BTreeMap, HashMap};
use std::path::Path;

/// The name of the table, next to the configuration file.
pub(crate) const FILE: &str = "war-thunder-limits.json";

/// Largest table file read, in bytes (one of every aircraft is about 200 kB).
const MAX_FILE: u64 = 4 << 20;

/// Plausible limits: indicated airspeed (km/h) and Mach number. Anything
/// outside is a mistake, and such an entry is left out.
const IAS_RANGE: (f64, f64) = (100.0, 3000.0);
const MACH_RANGE: (f64, f64) = (0.2, 4.0);
/// Plausible G limits (either way, at the mass with a full fuel load) and masses (kg).
const G_RANGE: (f64, f64) = (1.0, 40.0);
const MASS_RANGE: (f64, f64) = (100.0, 200_000.0);
/// Standard gravity, m/s².
const G0: f64 = 9.806_65;

/// The speeds above which the wings are damaged or torn off.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Limits {
    /// Indicated airspeed, km/h.
    pub(crate) ias: f64,
    /// Mach number.
    pub(crate) mach: f64,
}

impl Limits {
    /// How close a flight at `ias` (km/h) and `mach` is to these limits: the
    /// indicated airspeed as a fraction of its limit, or the Mach number as a
    /// fraction of its, whichever is higher (0 standing still, 1 at a limit,
    /// above 1 past it). Low down the airspeed limit comes first; high up, where
    /// the air is thin, the same airspeed is a much higher Mach number.
    pub(crate) fn margin(&self, ias: f64, mach: f64) -> f64 {
        (ias.max(0.0) / self.ias).max(mach.max(0.0) / self.mach)
    }

    fn plausible(&self) -> bool {
        (IAS_RANGE.0..=IAS_RANGE.1).contains(&self.ias) && (MACH_RANGE.0..=MACH_RANGE.1).contains(&self.mach)
    }
}

/// The load the wings break at, and what the aircraft weighs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Load {
    /// The lift one wing carries when it breaks, newtons: pulling (`positive`)
    /// and pushing (`negative`, as a positive number).
    pub(crate) positive: f64,
    pub(crate) negative: f64,
    /// Empty mass with oil, kg.
    pub(crate) mass: f64,
    /// A full fuel load, kg.
    pub(crate) fuel: f64,
}

impl Load {
    /// The G the wings take pulling and pushing (both positive numbers), with
    /// `fuel` kg of fuel left (`None`: a full load).
    pub(crate) fn g_limits(&self, fuel: Option<f64>) -> (f64, f64) {
        let fuel = fuel.filter(|f| f.is_finite()).map_or(self.fuel, |f| f.max(0.0));
        let weight = (self.mass + fuel) * G0;
        (2.0 * self.positive / weight, 2.0 * self.negative / weight)
    }

    /// How close a load factor of `g` (negative when pushing) is to the wings'
    /// limit that way, with `fuel` kg of fuel left: 0 at no load, 1 at the limit,
    /// above 1 past it.
    pub(crate) fn margin(&self, g: f64, fuel: Option<f64>) -> f64 {
        let (pull, push) = self.g_limits(fuel);
        if g >= 0.0 { g / pull } else { -g / push }
    }

    fn plausible(&self) -> bool {
        let masses = (MASS_RANGE.0..=MASS_RANGE.1).contains(&self.mass) && (0.0..=MASS_RANGE.1).contains(&self.fuel);
        let (pull, push) = self.g_limits(None);
        masses && (G_RANGE.0..=G_RANGE.1).contains(&pull) && (G_RANGE.0..=G_RANGE.1).contains(&push)
    }
}

/// An aircraft's wings.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Wing {
    Fixed(Limits),
    /// Swing wings: the limits per position, forward to swept back.
    Swept(Vec<Limits>),
}

/// One aircraft of the table.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Aircraft {
    /// Its English name, as the game shows it (`MiG-21bis`).
    pub(crate) name: Option<String>,
    pub(crate) wing: Wing,
    /// The load the wings break at (`None`: not known).
    pub(crate) load: Option<Load>,
}

impl Aircraft {
    /// The limits the warning uses: those of a fixed wing.
    pub(crate) fn limits(&self) -> Option<Limits> {
        match &self.wing {
            Wing::Fixed(l) => Some(*l),
            Wing::Swept(_) => None,
        }
    }
}

/// The table: aircraft by their name in the telemetry, in lower case.
#[derive(Clone, Debug, Default)]
pub(crate) struct Table {
    /// The game version its numbers are from (`2.63.0.5`), if it says.
    pub(crate) game_version: String,
    /// The date of its numbers, if it says.
    pub(crate) date: String,
    aircraft: HashMap<String, Aircraft>,
}

/// A table as stored.
#[derive(Deserialize)]
struct Stored {
    #[serde(default)]
    game_version: String,
    #[serde(default)]
    date: String,
    aircraft: BTreeMap<String, StoredAircraft>,
}

#[derive(Deserialize)]
struct StoredAircraft {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    ias: Option<f64>,
    #[serde(default)]
    mach: Option<f64>,
    #[serde(default)]
    sweep: Option<Vec<[f64; 2]>>,
    /// `[negative, positive]`, newtons.
    #[serde(default)]
    wing_load: Option<[f64; 2]>,
    #[serde(default)]
    mass: Option<f64>,
    #[serde(default)]
    fuel: Option<f64>,
}

impl StoredAircraft {
    /// The aircraft, unless its numbers can't be right (or are missing).
    fn read(self) -> Option<Aircraft> {
        let wing = match (self.ias, self.mach, self.sweep) {
            (Some(ias), Some(mach), None) => Wing::Fixed(Limits { ias, mach }),
            (None, None, Some(list)) if !list.is_empty() => {
                Wing::Swept(list.into_iter().map(|[ias, mach]| Limits { ias, mach }).collect())
            }
            _ => return None,
        };
        let load = match (self.wing_load, self.mass, self.fuel) {
            (Some([negative, positive]), Some(mass), Some(fuel)) => {
                let load = Load { positive, negative: -negative, mass, fuel };
                if !load.plausible() {
                    return None;
                }
                Some(load)
            }
            (None, None, None) => None,
            // Half a load is a mistake.
            _ => return None,
        };
        let plausible = match &wing {
            Wing::Fixed(l) => l.plausible(),
            Wing::Swept(list) => list.iter().all(Limits::plausible),
        };
        let name = self.name.map(|n| n.trim().to_string()).filter(|n| !n.is_empty());
        plausible.then_some(Aircraft { name, wing, load })
    }
}

impl Table {
    /// Reads a table; aircraft whose numbers can't be right are counted in the
    /// second value and left out.
    fn parse(text: &str) -> Result<(Table, usize), String> {
        let stored: Stored = serde_json::from_str(text).map_err(|e| e.to_string())?;
        let mut aircraft = HashMap::new();
        let mut bad = 0;
        for (name, entry) in stored.aircraft {
            match entry.read() {
                Some(a) => {
                    aircraft.insert(name.trim().to_ascii_lowercase(), a);
                }
                None => bad += 1,
            }
        }
        let table = Table {
            game_version: stored.game_version.trim().to_string(),
            date: stored.date.trim().to_string(),
            aircraft,
        };
        Ok((table, bad))
    }

    /// The table at `path` (an empty one when there is none, or it can't be used)
    /// and what to say about it (for the game log).
    pub(crate) fn from_file(path: &Path) -> (Table, Option<String>) {
        let none = |why: String| (Table::default(), Some(format!("{}: {why}; no overspeed and over-G warnings", path.display())));
        let text = match read_small(path) {
            Ok(Some(text)) => text,
            Ok(None) => return (Table::default(), None),
            Err(e) => return none(format!("can't be read ({e})")),
        };
        let (table, bad) = match Table::parse(&text) {
            Ok(t) => t,
            Err(e) => return none(format!("not a table of aircraft limits ({e})")),
        };
        let mut note = format!("aircraft limits from {} ({} aircraft", path.display(), table.len());
        if !table.game_version.is_empty() {
            note.push_str(&format!(", War Thunder {}", table.game_version));
        }
        note.push(')');
        if bad > 0 {
            note.push_str(&format!("; {bad} left out, their numbers can't be right"));
        }
        (table, Some(note))
    }

    /// A few aircraft for tests: two with a fixed wing, one of them without the
    /// load its wings break at, and a swing wing.
    #[cfg(test)]
    pub(crate) fn sample() -> Table {
        let (table, bad) = Table::parse(tests::SAMPLE).expect("the sample reads");
        assert_eq!(bad, 0);
        table
    }

    /// The aircraft War Thunder's telemetry calls `vehicle`, if the table knows it.
    pub(crate) fn get(&self, vehicle: &str) -> Option<&Aircraft> {
        self.aircraft.get(&vehicle.trim().to_ascii_lowercase())
    }

    /// How many aircraft it has limits for.
    pub(crate) fn len(&self) -> usize {
        self.aircraft.len()
    }

    /// Whether it knows no aircraft at all: no table.
    pub(crate) fn is_empty(&self) -> bool {
        self.aircraft.is_empty()
    }

    /// How many of them have the load their wings break at.
    pub(crate) fn with_load(&self) -> usize {
        self.aircraft.values().filter(|a| a.load.is_some()).count()
    }
}

/// The file's text; `None` when there is no such file.
pub(super) fn read_small(path: &Path) -> std::io::Result<Option<String>> {
    use std::io::Read;
    let file = match std::fs::File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    if !file.metadata()?.is_file() {
        return Err(std::io::Error::other("not a file"));
    }
    let mut text = String::new();
    file.take(MAX_FILE + 1).read_to_string(&mut text)?;
    if text.len() as u64 > MAX_FILE {
        return Err(std::io::Error::other(format!("larger than {} MB", MAX_FILE >> 20)));
    }
    Ok(Some(text))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A table as a user might write it.
    pub(super) const SAMPLE: &str = r#"{ "game_version": "2.63.0.5", "date": "2026-12-15", "aircraft": {
        "mig-21_bis": { "name": "MiG-21bis", "ias": 1360, "mach": 2.2, "wing_load": [-265000, 470000], "mass": 6000, "fuel": 3500 },
        "P-51D-5": { "name": "P-51D-5", "ias": 850, "mach": 0.85 },
        "f_14b": { "name": "F-14B", "sweep": [[1000, 0.96], [1350, 2], [1500, 2.4]], "wing_load": [-650000, 1300000], "mass": 19000, "fuel": 7300 } } }"#;

    #[test]
    fn aircraft_are_found_by_their_telemetry_name() {
        let t = Table::sample();
        assert_eq!((t.len(), t.with_load(), t.is_empty()), (3, 2, false));
        assert_eq!((t.game_version.as_str(), t.date.as_str()), ("2.63.0.5", "2026-12-15"));
        let bis = t.get("mig-21_bis").unwrap();
        assert_eq!(bis.name.as_deref(), Some("MiG-21bis"));
        assert_eq!(bis.limits(), Some(Limits { ias: 1360.0, mach: 2.2 }));
        assert_eq!(t.get("MiG-21_BIS").unwrap(), bis, "the name in any case");
        assert_eq!(t.get("p-51d-5").unwrap().limits(), Some(Limits { ias: 850.0, mach: 0.85 }), "written in any case too");
        // Swing wings have no single limit; what the table doesn't know has none at all.
        assert!(matches!(t.get("f_14b").unwrap().wing, Wing::Swept(_)));
        assert_eq!(t.get("f_14b").unwrap().limits(), None);
        assert!(t.get("germ_pzkpfw_VI_ausf_e_tiger").is_none());
    }

    #[test]
    fn the_g_the_wings_take_grows_as_fuel_burns() {
        let bis = Table::sample().get("mig-21_bis").unwrap().load.unwrap();
        assert_eq!(bis, Load { positive: 470_000.0, negative: 265_000.0, mass: 6000.0, fuel: 3500.0 });
        // Full: about 10 G pulling, 5.7 pushing; light on fuel the wings take more.
        let (pull, push) = bis.g_limits(None);
        assert!((pull - 10.09).abs() < 0.01 && (push - 5.69).abs() < 0.01, "{pull} {push}");
        let (light, _) = bis.g_limits(Some(500.0));
        assert!((light - 2.0 * 470_000.0 / (6500.0 * G0)).abs() < 1e-9 && light > 14.0, "{light}");
    }

    #[test]
    fn g_margins_are_the_way_the_load_goes() {
        let l = Load { positive: 470_000.0, negative: 265_000.0, mass: 6000.0, fuel: 3500.0 };
        let (pull, push) = l.g_limits(Some(1500.0));
        assert!((l.margin(pull, Some(1500.0)) - 1.0).abs() < 1e-9);
        assert!((l.margin(-push * 0.5, Some(1500.0)) - 0.5).abs() < 1e-9, "pushing counts against the negative limit");
        assert_eq!(l.margin(0.0, None), 0.0);
        assert_eq!(l.g_limits(Some(-20.0)), l.g_limits(Some(0.0)), "a gauge below zero is no fuel");
        assert_eq!(l.g_limits(Some(f64::NAN)), l.g_limits(None), "nonsense: a full load");
    }

    #[test]
    fn margins_are_the_nearer_limit() {
        let mig = Limits { ias: 1360.0, mach: 2.2 };
        // Low down, the airspeed limit comes first: 1,300 km/h IAS at sea level is Mach 1.06.
        let low = mig.margin(1300.0, 1.06);
        assert!((low - 1300.0 / 1360.0).abs() < 1e-9, "{low}");
        // High up the Mach limit does: at 13 km, Mach 2.1 is only about 930 km/h IAS.
        let high = mig.margin(930.0, 2.1);
        assert!((high - 2.1 / 2.2).abs() < 1e-9, "{high}");
        assert!(high > 930.0 / 1360.0);
        assert_eq!(mig.margin(0.0, 0.0), 0.0);
        assert_eq!(mig.margin(-5.0, -0.1), 0.0, "a gauge below zero is no speed");
        assert!(mig.margin(1400.0, 1.2) > 1.0, "past the limit");
    }

    fn temp_file(name: &str, text: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("candela-wt-limits-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(FILE);
        std::fs::write(&path, text).unwrap();
        path
    }

    #[test]
    fn the_table_is_the_users_file_and_nothing_else() {
        let path = temp_file(
            "own",
            r#"{ "game_version": "9.0.0.1", "date": "2030-01-01", "aircraft": {
                 "mig-21_bis": { "name": "MiG-21bis", "ias": 1300, "mach": 2.0 },
                 "new_jet": { "name": "New Jet", "ias": 1500, "mach": 2.5 },
                 "broken": { "ias": 99999, "mach": 2.0 },
                 "half": { "ias": 900 },
                 "heavy": { "ias": 900, "mach": 0.8, "wing_load": [-1, 2], "mass": 5000, "fuel": 1000 },
                 "half_load": { "ias": 900, "mach": 0.8, "wing_load": [-200000, 400000] },
                 "strong": { "ias": 900, "mach": 0.8, "wing_load": [-200000, 400000], "mass": 4000, "fuel": 1000 } } }"#,
        );
        let (t, note) = Table::from_file(&path);
        assert_eq!(t.get("mig-21_bis").unwrap().limits(), Some(Limits { ias: 1300.0, mach: 2.0 }));
        assert_eq!(t.get("new_jet").unwrap().name.as_deref(), Some("New Jet"));
        assert!(t.get("broken").is_none() && t.get("half").is_none(), "implausible or half entries are left out");
        assert!(t.get("heavy").is_none() && t.get("half_load").is_none(), "and so are loads");
        assert_eq!(t.get("strong").unwrap().load.unwrap().negative, 200_000.0);
        assert_eq!(t.get("new_jet").unwrap().load, None, "a load is not needed");
        assert_eq!((t.game_version.as_str(), t.len()), ("9.0.0.1", 3));
        let note = note.unwrap();
        assert!(note.contains("(3 aircraft, War Thunder 9.0.0.1)") && note.contains("4 left out"), "{note}");

        // It need not say which game version it is from.
        let short = temp_file("short", r#"{ "aircraft": { "mig-21_bis": { "ias": 1000, "mach": 1.0 } } }"#);
        let (t, note) = Table::from_file(&short);
        assert_eq!((t.len(), t.game_version.as_str()), (1, ""));
        assert!(note.unwrap().ends_with("(1 aircraft)"));
        // One that isn't a table is said to be none; no file at all says nothing.
        let bad = temp_file("bad", "{ not json");
        let (t, note) = Table::from_file(&bad);
        assert!(t.is_empty());
        assert!(note.unwrap().contains("not a table"));
        let (t, note) = Table::from_file(&short.with_file_name("missing.json"));
        assert!(t.is_empty() && note.is_none());
        for p in [&path, &short, &bad] {
            let _ = std::fs::remove_dir_all(p.parent().unwrap());
        }
    }
}
