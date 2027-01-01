//! The register's file: the games and their names, for the next start. Read
//! leniently, as anything could have written it: what doesn't fit is left out.

use super::{Game, MOST_GAMES, MOST_NAMES, Name, words};
use serde::{Deserialize, Serialize};
use serde_json::Value;

const FORMAT: u32 = 1;

#[derive(Serialize)]
struct File<'a> {
    format: u32,
    games: &'a [Game],
}

pub(super) fn write(games: &[Game]) -> String {
    serde_json::to_string(&File { format: FORMAT, games }).unwrap_or_default()
}

#[derive(Deserialize)]
struct Read {
    #[serde(default)]
    games: Vec<Value>,
}

pub(super) fn read(text: &str) -> Vec<Game> {
    let Ok(file) = serde_json::from_str::<Read>(text.trim_start_matches('\u{feff}')) else {
        return Vec::new();
    };
    let mut out: Vec<Game> = Vec::new();
    for v in file.games.into_iter().take(MOST_GAMES) {
        let Some(game) = game(v) else { continue };
        if !out.iter().any(|g| g.id() == game.id()) {
            out.push(game);
        }
    }
    out
}

/// One game, its names checked as if a game had sent them.
fn game(v: Value) -> Option<Game> {
    let names = v.get("names").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut game: Game = serde_json::from_value(strip(v, "names")).ok()?;
    game.calls_itself = words::checked(&game.calls_itself, words::LONGEST_GAME)?;
    game.title = words::checked(&game.title, words::LONGEST_GAME).unwrap_or_default();
    super::id_of(game.maker, &game.calls_itself)?;
    for n in names {
        if game.names.len() >= MOST_NAMES {
            break;
        }
        let Ok(mut name) = serde_json::from_value::<Name>(n) else { continue };
        let Some(checked) = words::checked(&name.name, words::LONGEST_NAME) else { continue };
        name.name = checked;
        name.range = name.range.filter(|[a, b]| a.is_finite() && b.is_finite() && a < b);
        let part = words::name_part(&name.name);
        if part.is_some() && !game.names.iter().any(|x| words::name_part(&x.name) == part) {
            game.names.push(name);
        }
    }
    Some(game)
}

fn strip(mut v: Value, key: &str) -> Value {
    if let Some(o) = v.as_object_mut() {
        o.remove(key);
    }
    v
}

/// A time in seconds since 1970 as `2026-12-30T21:10:00Z`.
pub(super) fn rfc3339(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rest = secs % 86_400;
    // Days to a civil date (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z", rest / 3600, rest % 3600 / 60, rest % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_written_as_the_api_has_them() {
        assert_eq!(rfc3339(0), "1970-01-01T00:00:00Z");
        assert_eq!(rfc3339(1_798_664_400), "2026-12-30T21:00:00Z");
        assert_eq!(rfc3339(951_782_400), "2000-02-29T00:00:00Z");
    }

    #[test]
    fn a_file_written_by_anything_is_read_as_far_as_it_fits() {
        let text = r#"{"format": 1, "games": [
            {"maker": "corsair", "calls_itself": "FarCry6", "seen": 5, "names": [
                {"name": "FC6_Spotted", "kind": "event", "heard": 3},
                {"name": "fc6_spotted", "kind": "state"},
                {"name": "\u0007", "kind": "event"},
                {"name": "FC6_Day", "kind": "nonsense"},
                {"name": "FC6_Hp", "kind": "value", "range": [100, 0]}]},
            {"maker": "corsair", "calls_itself": "farcry6"},
            {"maker": "razer", "calls_itself": "X"},
            {"maker": "asus", "calls_itself": "!!"},
            "nothing"]}"#;
        let games = read(text);
        assert_eq!(games.len(), 1);
        let names: Vec<_> = games[0].names.iter().map(|n| (n.name.as_str(), n.heard, n.range)).collect();
        assert_eq!(names, [("FC6_Spotted", 3, None), ("FC6_Hp", 0, None)]);
        assert!(read("not json").is_empty());
        assert_eq!(read(&write(&games)).len(), 1);
    }
}
