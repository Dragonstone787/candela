//! The log's parts in a problem report: every warning and error of the log files
//! (the same one once, with how often), then the newest lines. Each part of Candela
//! is decided in one of the two lists here: its lines show, or only that it wrote
//! one, since its lines name programs, songs or games.
//!
//! What stands in quotes in a line is left out of all of them, and a line writes in
//! quotes (`{:?}`) whatever somebody named: a profile, a light, a sound device, a
//! program, a computer. `lines.rs` reads every line's words from the sources and
//! fails for a value that is neither in quotes nor known to say nothing of anybody.
//! Older versions wrote names without quotes: of their lines, still in the log files
//! after an update, only those of [`HARDWARE`] show.

use super::mask::Masks;
use regex::Regex;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::LazyLock;

/// Parts whose lines show, by the start of the name the log has them by; the longest
/// that fits decides. A test checks that every part that logs is in one of the lists.
const SHOWN: &[&str] = &[
    // The hardware, the network's lights, the sensors.
    "candela_audio",
    "candela_capture",
    "candela_drivers",
    "candela_games",
    "candela_gpu",
    "candela_gputest",
    "candela_lcd",
    "candela_maker",
    "candela_net",
    "candela_openrgb",
    "candela_osd",
    "candela_screen",
    "candela_sensors",
    "candela_smbus",
    // The service (main.rs is `candela` itself, matched whole).
    "candela::adapters",
    "candela::agents",
    "candela::alerts",
    "candela::calculated",
    "candela::capture",
    "candela::chroma",
    "candela::components",
    "candela::config",
    "candela::desktop",
    // An alert's name when its notification couldn't be shown, as `candela::alerts` logs it.
    "candela::desktop_notify",
    "candela::device_rules",
    "candela::devices",
    "candela::displays",
    "candela::fans",
    "candela::gamelog",
    "candela::games",
    "candela::gpu",
    "candela::gpu_sensors",
    "candela::gpu_bench",
    "candela::gpu_test",
    "candela::gpu_tune",
    "candela::graphics_handles",
    // The emergency service: devices and channels by their drivers' names.
    "candela::guard",
    "candela::handback",
    "candela::handoff",
    "candela::hardware_claim",
    "candela::history",
    "candela::hotkeys",
    "candela::hotplug",
    "candela::instance",
    "candela::listening",
    "candela::keyboard",
    "candela::keyboards",
    "candela::lcd",
    "candela::local_token",
    "candela::logging",
    "candela::makers",
    "candela::micfx",
    "candela::micfx_watch",
    "candela::minecraft_file",
    "candela::mixes",
    "candela::modules",
    "candela::monitor",
    "candela::mqtt",
    // A light's id stands in quotes.
    "candela::netlights",
    "candela::nvml_ids",
    "candela::osd",
    // A pack's name stands in quotes.
    "candela::packs",
    "candela::profiles",
    "candela::programs",
    "candela::quick",
    "candela::render",
    "candela::session_events",
    "candela::setup",
    "candela::shared_files",
    "candela::sleep_lighting",
    "candela::state",
    "candela::supervise",
    "candela::system",
    "candela::themes",
    "candela::tray",
    "candela::update",
    "candela::usb_power",
    "candela::usb_reset",
    "candela::vendor_startup",
    "candela::virtual_cable",
    "candela::watched",
    "candela::web",
    "candela::winctl",
];

/// Parts of which only the time, the level and the name show.
const HIDDEN: &[&str] = &[
    // The song playing and its cover.
    "candela_audio::media",
    "candela::audio",
    // The programs that play sound, by their files.
    "candela::audio_apps",
    // The names of the profiles and presets of other programs, and their folders.
    "candela::audio_import",
    "candela::lighting_import",
    // The programs started with a game, and what runs now.
    "candela::companions",
    "candela::game_hold",
    "candela::game_icons",
    // The games on this PC, and where their key files are.
    "candela::game_keys",
    // The games played, by their records' files.
    "candela::sessions",
    // The player's own log of War Thunder.
    "candela_games::wt",
    // What other websites asked for.
    "candela::request_checks",
    // The files of the user's own sounds.
    "candela::sounds",
];

/// Parts that know the hardware only: their lines never named anything else.
pub(super) const HARDWARE: &[&str] = &[
    "candela_drivers",
    "candela_gpu",
    "candela_gputest",
    "candela_lcd",
    "candela_sensors",
    "candela_smbus",
];

/// Whether `target` is one of `parts` or in it.
pub(super) fn is_in(target: &str, parts: &[&str]) -> bool {
    parts.iter().any(|p| target.strip_prefix(p).is_some_and(|rest| rest.is_empty() || rest.starts_with("::")))
}

/// Whether the text of a line of the part `target` shows.
pub fn shows(target: &str) -> bool {
    decided(target).unwrap_or(false)
}

/// `None` for a part in neither list.
fn decided(target: &str) -> Option<bool> {
    if target == "candela" {
        return Some(true);
    }
    let fits = |p: &&&str| target == **p || target.strip_prefix(**p).is_some_and(|rest| rest.starts_with("::"));
    let shown = SHOWN.iter().filter(fits).map(|p| p.len()).max();
    let hidden = HIDDEN.iter().filter(fits).map(|p| p.len()).max();
    (shown.is_some() || hidden.is_some()).then(|| shown > hidden)
}

/// The time of a line as this version writes it. Up to 0.2.0-beta.2 it had six digits
/// after the point (see `logging::Time`).
pub const LINE_TIME: &str = "2026-12-24T10:11:12.123Z";
/// `2026-12-24T10:11:12.123Z  WARN candela::devices::worker: text`.
static LINE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(\d{4}-\d\d-\d\dT[\d:]{8})(\S*)\s+(ERROR|WARN|INFO|DEBUG|TRACE)\s+([\w:]+): ?(.*)$").expect("the log's lines")
});
/// A quoted text; one that doesn't end takes the rest of the line. A sentence of the
/// website's may have the other two kinds of quotes.
static QUOTED: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#""(?:[^"\\]|\\.)*(?:"|\\?$)|“[^”]*(?:”|$)|`[^`]*(?:`|$)"#).expect("a quoted text"));
static DIGITS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\d+").expect("digits"));

/// The longest line kept.
const MAX_LINE: usize = 400;
/// The lines that belong to the one before (a crash's own) kept of each.
const MAX_FOLLOWING: usize = 25;

/// A line of the log as the report may show it.
struct Entry {
    /// `2026-12-24T10:11:12`
    time: String,
    level: String,
    target: String,
    text: String,
    /// Whether its text shows, and with it the lines that follow it.
    shows: bool,
}

impl Entry {
    fn line(&self) -> String {
        let when = self.time.replacen('T', " ", 1);
        format!("{} {:<5} {}: {}", when.get(5..).unwrap_or(&when), self.level, self.target, self.text)
    }
}

/// Reads log lines, each with what of its text may show.
fn entries<'a>(lines: impl Iterator<Item = &'a str>) -> Vec<Entry> {
    let mut out: Vec<Entry> = Vec::new();
    let mut following = 0;
    for line in lines {
        let Some(c) = LINE.captures(line) else {
            following += 1;
            if let Some(last) = out.last_mut().filter(|e| e.shows && following <= MAX_FOLLOWING) {
                last.text.push_str("\n    ");
                last.text.push_str(&cut(&without_quoted(line)));
            }
            continue;
        };
        following = 0;
        let target = c[4].to_string();
        let older = c[1].len() + c[2].len() > LINE_TIME.len() && !is_in(&target, HARDWARE);
        let shows = shows(&target) && !older;
        let text = match (shows, older) {
            (true, _) => cut(&without_quoted(&c[5])),
            (_, true) => "(an older version's line, left out)".to_string(),
            _ => "(text left out)".to_string(),
        };
        out.push(Entry { time: c[1].to_string(), level: c[3].to_string(), target, text, shows });
    }
    out
}

/// `text` with `"…"` for every text in quotes.
pub(super) fn without_quoted(text: &str) -> String {
    QUOTED.replace_all(text, "\"…\"").into_owned()
}

fn cut(text: &str) -> String {
    match text.char_indices().nth(MAX_LINE) {
        Some((i, _)) => format!("{}…", &text[..i]),
        None => text.to_string(),
    }
}

/// The section, in at most `room` characters, already gone over by `masks`.
pub fn section(log: &str, room: usize, masks: &mut Masks) -> String {
    let entries = entries(log.lines().filter(|l| !l.trim().is_empty()));
    if entries.is_empty() {
        return "empty\n".to_string();
    }
    // The warnings and errors: the same text once (whatever its numbers), at its last time.
    let mut same: BTreeMap<(String, String), (usize, usize)> = BTreeMap::new();
    for (i, e) in entries.iter().enumerate().filter(|(_, e)| matches!(e.level.as_str(), "ERROR" | "WARN")) {
        let seen = same.entry((e.target.clone(), DIGITS.replace_all(&e.text, "#").into_owned())).or_default();
        *seen = (i, seen.1 + 1);
    }
    let mut problems: Vec<(usize, usize)> = same.into_values().collect();
    problems.sort_unstable();
    let count = problems.len();
    let problems: Vec<String> = problems
        .iter()
        .map(|(i, n)| {
            let line = entries[*i].line();
            if *n > 1 { format!("{line} (×{n})") } else { line }
        })
        .collect();
    let (problems, left) = newest(&problems, room / 2, masks);
    let mut out = format!("Warnings and errors, {count} different, the newest last:\n");
    if left > 0 {
        out.push_str(&format!("({left} older left out)\n"));
    }
    out.push_str(if problems.is_empty() { "none\n" } else { &problems });
    out.push_str("\nThe newest lines:\n");
    let room = room.saturating_sub(out.chars().count());
    // More than fit is never needed; masking all of 15 MB would take its time.
    let from = entries.len().saturating_sub(2000);
    let all: Vec<String> = entries[from..].iter().map(Entry::line).collect();
    let (lines, _) = newest(&all, room, masks);
    out.push_str(&lines);
    out
}

/// The last of `lines` that fit in `room` characters once masked, and how many don't.
fn newest(lines: &[String], room: usize, masks: &mut Masks) -> (String, usize) {
    let mut kept: Vec<String> = Vec::new();
    let (mut used, mut whole) = (0, 0);
    // In portions: masking builds its patterns anew each time.
    'all: for part in lines.rchunks(100) {
        for line in masks.second_pass(&part.join("\n")).lines().rev() {
            used += line.chars().count() + 1;
            if used > room {
                break 'all;
            }
            // A crash's own lines are indented under it.
            whole += usize::from(!line.starts_with(' '));
            kept.push(line.to_string());
        }
    }
    kept.reverse();
    (joined(&kept), lines.len() - whole)
}

fn joined(lines: &[String]) -> String {
    lines.iter().map(|l| format!("{l}\n")).collect()
}

/// The log files at `path` and the older parts beside it, oldest first.
pub fn read_files(path: &Path) -> String {
    let mut out = String::new();
    for file in crate::logging::files(path) {
        if let Ok(bytes) = std::fs::read(&file) {
            out.push_str(&String::from_utf8_lossy(&bytes));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The parts that log: `candela::devices::worker` for its file, from the sources.
    fn parts() -> Vec<String> {
        let logs = |text: &str| ["info!", "warn!", "error!", "debug!", "trace!"].iter().any(|m| text.contains(&format!("tracing::{m}")) || text.contains(&format!(" {m}(")));
        super::super::lines::sources().into_iter().filter(|(_, text)| logs(text)).map(|(part, _)| part).collect()
    }

    #[test]
    fn every_part_that_logs_is_decided() {
        let parts = parts();
        assert!(parts.len() > 250 && parts.iter().any(|p| p == "candela::devices::worker"), "{}", parts.len());
        let open: Vec<_> = parts.iter().filter(|p| decided(p).is_none()).collect();
        assert!(
            open.is_empty(),
            "the problem report doesn't know whether the log lines of these may show: put each in SHOWN, or in HIDDEN \
             if they name programs, songs, games or people: {open:?}"
        );
        // And nothing is listed that isn't there any more.
        for p in SHOWN.iter().chain(HIDDEN) {
            assert!(parts.iter().any(|x| x == p || x.starts_with(&format!("{p}::"))), "{p} logs nothing");
        }
    }

    const LOG: &str = "\
2026-12-24T10:00:00.001Z  INFO candela: configuration: /home/anna/.config/candela/config.json
2026-12-24T10:00:01.001Z  WARN candela::devices::worker: UNI HUB: write timed out after 12 ms
2026-12-24T10:00:02.001Z  INFO candela_audio::media: now playing Secret Song
2026-12-24T10:00:03.001Z  WARN candela::devices::worker: UNI HUB: write timed out after 15 ms
2026-12-24T10:00:04.001Z  INFO candela::profiles: profile \"Anna's \\\"best\\\" look\" renamed to \"Other\"
2026-12-24T10:00:05.001Z ERROR candela::supervise: thread \"render\" panicked at src/x.rs:1:2: index out of bounds
   0: std::backtrace
   1: candela::render
2026-12-24T10:00:06.001Z  WARN some_library::net: https://example.com/anna failed
";

    #[test]
    fn warnings_are_listed_once_and_hidden_parts_only_by_name() {
        let mut masks = Masks::default();
        masks.know(super::super::mask::Kind::User, "anna");
        let text = section(LOG, 10_000, &mut masks);
        assert!(text.contains("12-24 10:00:03 WARN  candela::devices::worker: UNI HUB: write timed out after 15 ms (×2)"), "{text}");
        assert!(text.contains("candela_audio::media: (text left out)"), "{text}");
        assert!(text.contains("some_library::net: (text left out)"), "{text}");
        assert!(text.contains("profile \"…\" renamed to \"…\""), "{text}");
        assert!(text.contains("panicked at src/x.rs:1:2: index out of bounds\n       0: std::backtrace"), "{text}");
        for private in ["anna", "Anna", "Song", "example", "best"] {
            assert!(!text.contains(private), "{private}: {text}");
        }
    }

    #[test]
    fn the_log_takes_no_more_room_than_it_has() {
        let line = |i: usize| format!("2026-12-24T10:00:00.001Z  WARN candela::fans: channel {} said {i} {}\n", "abcdefghij".repeat(i % 7), "z".repeat(i % 90));
        let log: String = (0..3000).map(line).collect();
        let text = section(&log, 5000, &mut Masks::default());
        assert!((4000..=5000).contains(&text.chars().count()), "{}", text.chars().count());
        assert!(text.trim_end().ends_with(line(2999).trim_end().split("said").last().unwrap().trim()), "the newest line is last");
        assert_eq!(section("", 5000, &mut Masks::default()), "empty\n");
    }
}
