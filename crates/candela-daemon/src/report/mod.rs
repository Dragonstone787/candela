//! One file for problem reports (Settings → Expert, "Problem report"; `candela
//! report`): versions, modules, devices with their state and last error, the
//! settings, the log's parts and the threads, as a text a person can read before
//! sending it and paste into an issue. Nothing here sends anything.
//!
//! What is private stays out twice over: each section is made from a list of what
//! may show (`settings.rs` for every field of the configuration, `log.rs` for every
//! part that logs, `parts.rs` picks its values one by one), and the finished text
//! then goes through [`mask::Masks::second_pass`]. See "Problem report" in
//! `docs/develop/api/status.md` for what is hidden.

pub mod cli;
mod log;
mod mask;
#[cfg(test)]
mod lines;
mod parts;
#[cfg(test)]
mod plant;
mod settings;
#[cfg(test)]
mod tests;

use crate::config::Config;
use crate::state::{AppState, lock};
use mask::{Kind, Masks};
use serde::{Deserialize, Serialize};
use std::path::Path;

/// Characters at most, so the whole report fits into a GitHub issue (65,536) with
/// some words around it. The log gets what the others leave.
const ROOM: usize = 58_000;
/// What the log gets at least, and the settings and each other section at most.
const LOG_ROOM: usize = 14_000;
const SETTINGS_ROOM: usize = 24_000;
const OTHER_ROOM: usize = 10_000;

/// A problem report.
#[derive(Debug, Serialize, Deserialize)]
pub struct Report {
    /// The file's name.
    pub name: String,
    /// What the file begins with, whatever sections are left out.
    pub head: String,
    pub sections: Vec<Section>,
}

/// A part that can be left out.
#[derive(Debug, Serialize, Deserialize)]
pub struct Section {
    pub id: String,
    /// Its title in the file (English).
    pub title: String,
    /// Its text with the title: the file is the head and these, one after another.
    pub text: String,
}

/// The sections and their titles, in the file's order.
pub const SECTIONS: [(&str, &str); 6] = [
    ("versions", "Versions"),
    ("modules", "Modules"),
    ("devices", "Devices"),
    ("settings", "Settings"),
    ("log", "Log"),
    ("threads", "Threads"),
];

impl Report {
    /// The file's text without the sections `left_out`.
    pub fn text(&self, left_out: &[String]) -> String {
        let mut out = self.head.clone();
        for s in self.sections.iter().filter(|s| !left_out.contains(&s.id)) {
            out.push('\n');
            out.push_str(&s.text);
        }
        out
    }
}

/// The report of the running service; `threads` is what its threads used just now.
pub fn from_service(st: &AppState, threads: &parts::Load) -> Report {
    let config = lock(&st.config).clone();
    let mut masks = known(&config, &st.config_path);
    parts::know_devices(st, &mut masks);
    // A program's file is told from the words before it by its `.exe`, unless there are
    // spaces in it.
    for program in st.game_ctx.processes.running().iter().filter(|p| p.contains(' ')) {
        settings::know_program(program, &mut masks);
    }
    let log = match crate::logging::file() {
        Some(path) => log::read_files(path),
        None => crate::logging::recent(crate::logging::KEEP_LINES).join("\n"),
    };
    assemble(
        vec![
            ("versions", parts::versions(Some(st))),
            ("modules", parts::modules(&config, Some(st))),
            ("devices", parts::devices(st, &mut masks)),
            ("settings", settings::section(&config, &mut masks)),
            ("threads", parts::threads(threads, &parts::public_names(st))),
        ],
        &log,
        &mut masks,
    )
}

/// `text` with what the report hides hidden, the same rules for every page that
/// copies something to be shown in public (Devices › About's "Copy diagnostics"):
/// the account, the computer, the folders, the devices' serial numbers and names, and
/// whatever looks like an address or a serial number.
pub fn mask_text(st: &AppState, text: &str) -> String {
    let config = lock(&st.config).clone();
    let mut masks = known(&config, &st.config_path);
    parts::know_devices(st, &mut masks);
    masks.second_pass(text)
}

/// The report without a service: what the files say.
pub fn from_files(config: &Config, config_path: &Path) -> Report {
    let mut masks = known(config, config_path);
    let log = log::read_files(&crate::desktop::log_path());
    assemble(
        vec![
            ("versions", parts::versions(None)),
            ("modules", parts::modules(config, None)),
            ("settings", settings::section(config, &mut masks)),
        ],
        &log,
        &mut masks,
    )
}

/// What is hidden wherever it comes up: this instance's secrets, the account, the
/// computer, and the user's own in the settings; and Candela's folders, which show.
fn known(config: &Config, config_path: &Path) -> Masks {
    let mut masks = Masks::default();
    masks.know_this_pc();
    let own = [crate::local_token::own_token(), crate::instance::secret().map(str::to_string)];
    for secret in own.into_iter().flatten() {
        masks.know(Kind::Secret, &secret);
    }
    let exe = std::env::current_exe().ok();
    let folders = [
        (config_path.parent(), "settings folder"),
        (crate::desktop::log_path().parent(), "data folder"),
        (exe.as_deref().and_then(Path::parent), "program folder"),
    ]
    .map(|(path, called)| (path.map(Path::to_path_buf), called));
    for (path, called) in folders {
        // Only a folder of Candela's own: a settings file given with `--config` can
        // be anywhere, beside anything.
        if let Some(path) = path.filter(|p| p.file_name().is_some_and(|n| n.eq_ignore_ascii_case("candela"))) {
            masks.know_folder(&path, called);
        }
    }
    settings::know(config, &mut masks);
    masks
}

/// Puts the sections together, in the file's order: each cut to its room, the log to
/// what is left, and all gone over once more now that everything to hide is known.
fn assemble(texts: Vec<(&str, String)>, log: &str, masks: &mut Masks) -> Report {
    let version = env!("CARGO_PKG_VERSION");
    let now = time::OffsetDateTime::now_utc();
    let day = format!("{:04}-{:02}-{:02}", now.year(), u8::from(now.month()), now.day());
    let head = format!(
        "Candela problem report, {day} {:02}:{:02} UTC\n\
         Words in square brackets stand for what was left out; the same number is the same thing.\n",
        now.hour(),
        now.minute()
    );
    let mut done: Vec<(&str, String)> = Vec::new();
    for (id, text) in texts {
        let room = if id == "settings" { SETTINGS_ROOM } else { OTHER_ROOM };
        done.push((id, cut(&masks.second_pass(&text), room)));
    }
    let used: usize = done.iter().map(|(_, t)| t.chars().count()).sum();
    let log = log::section(log, ROOM.saturating_sub(used + 1000).max(LOG_ROOM), masks);
    done.push(("log", log));
    let sections = SECTIONS
        .iter()
        .filter_map(|(id, title)| {
            let (_, text) = done.iter().find(|(d, _)| d == id)?;
            let text = format!("== {title} ==\n{}", masks.second_pass(text));
            Some(Section { id: id.to_string(), title: title.to_string(), text })
        })
        .collect();
    Report { name: format!("candela-report-{version}-{day}.txt"), head, sections }
}

/// `text` in at most `room` characters, whole lines.
fn cut(text: &str, room: usize) -> String {
    if text.chars().count() <= room {
        return text.to_string();
    }
    let mut out = String::new();
    let mut used = 0;
    let mut left = 0;
    for line in text.lines() {
        used += line.chars().count() + 1;
        if used + 40 > room {
            left += 1;
        } else {
            out.push_str(line);
            out.push('\n');
        }
    }
    out.push_str(&format!("({left} more lines)\n"));
    out
}

/// A program's name (without `.exe`, in any case) that says nothing about the user:
/// Candela's own, other lighting programs, Windows' own.
fn known_program(name: &str) -> bool {
    let name = name.to_lowercase();
    const WINDOWS: &[&str] = &[
        "explorer", "dwm", "svchost", "csrss", "winlogon", "services", "audiodg", "lsass", "rundll32", "msiexec", "reg",
        "powershell", "cmd", "conhost", "winget", "pnputil", "schtasks", "logman", "audioses", "wmiprvse",
    ];
    name.starts_with("candela") || WINDOWS.contains(&name.as_str()) || !crate::vendors::conflicts(&[name]).is_empty()
}

pub use parts::load;
#[cfg(test)]
pub use log::LINE_TIME;
