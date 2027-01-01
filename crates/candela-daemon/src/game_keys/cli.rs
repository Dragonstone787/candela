//! `candela keys check GAME FILE`: what Candela reads from a game's key file, from a
//! terminal, to compare with the game (docs/protocols/game-key-files.md). It reads the
//! file named (and a description file, where one is named) and nothing else: no folder
//! is searched, no service asked, nothing written. Like the service's answers, it names
//! a file by its last part only.

use candela_games::keys::{self, Description, GameKeys, Letters, Part};
use std::fmt::Write as _;
use std::path::Path;

const USAGE: &str = "\
Usage: candela keys check GAME FILE [--layout TAG]

Reads FILE as the file GAME keeps its key bindings in, and prints what Candela
makes of it: each action with its keys (a * marks one the player changed), the
names of keys Candela didn't know, and whether every action of the game is
there. Keys are named by their place on the keyboard, as browsers name them
(KeyJ, ControlLeft).

GAME is a game's id (war_thunder, star_citizen, elite, minecraft, factorio) or a
game's description file (JSON). Only the files named are read; nothing is
written, and the service isn't asked.

Options:
  --layout TAG   The keyboard layout of a file that names the letter on a key
                 and no layout of its own: en-US, en-GB, de-DE, fr-FR, es-ES,
                 it-IT (default: the one in use; American outside Windows)
  -h, --help     Show this help

Exit status: 0 read, 1 the file isn't understood, 2 a wrong command or a file
that can't be opened.
";

/// `candela keys …`; returns the exit code.
pub fn command(args: &[String]) -> i32 {
    let mut out = String::new();
    let mut err = String::new();
    let code = run(args, &mut out, &mut err);
    print!("{out}");
    eprint!("{err}");
    code
}

/// The command, its output written to `out` and `err`.
pub(crate) fn run(args: &[String], out: &mut String, err: &mut String) -> i32 {
    let mut rest = args.iter();
    match rest.next().map(String::as_str) {
        Some("check") => {}
        Some("-h" | "--help") => {
            out.push_str(USAGE);
            return 0;
        }
        None => {
            err.push_str(USAGE);
            return 2;
        }
        Some(other) => {
            let _ = write!(err, "error: unknown keys command {other}\n\n{USAGE}");
            return 2;
        }
    }
    let mut plain: Vec<&String> = Vec::new();
    let mut layout: Option<String> = None;
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "-h" | "--help" => {
                out.push_str(USAGE);
                return 0;
            }
            "--layout" => match rest.next() {
                Some(v) => layout = Some(v.clone()),
                None => {
                    err.push_str("error: --layout needs a value\n");
                    return 2;
                }
            },
            other if other.starts_with("--") => {
                let _ = write!(err, "error: unknown option {other}\n\n{USAGE}");
                return 2;
            }
            _ => plain.push(arg),
        }
    }
    let [game, file] = plain[..] else {
        let _ = write!(err, "error: name a game and a file\n\n{USAGE}");
        return 2;
    };
    let in_use = match layout.as_deref() {
        Some(tag) => match Letters::named(tag) {
            Some(l) => l,
            None => {
                let _ = writeln!(err, "error: Candela has no table of the layout {tag}");
                return 2;
            }
        },
        None => super::letters_in_use(),
    };
    let last = |p: &str| Path::new(p).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let owned;
    let desc: &Description = match keys::by_id(game) {
        Some(d) => d,
        None if game.ends_with(".json") || Path::new(game).is_file() => {
            let text = match candela_games::files::read_text(Path::new(game), 1 << 20) {
                Ok(t) => t,
                Err(e) => {
                    let why = if e.kind() == std::io::ErrorKind::InvalidData { "The file is larger than 1 MB.".into() } else { super::read_error(&e) };
                    let _ = writeln!(err, "error: the description {} can't be read: {why}", last(game));
                    return 2;
                }
            };
            match keys::check_description(&text) {
                Ok(d) => {
                    owned = d;
                    &owned
                }
                Err(e) => {
                    let _ = writeln!(err, "error: the description {}: {e}", last(game));
                    return 2;
                }
            }
        }
        None => {
            let ids: Vec<&str> = keys::builtin().iter().map(|d| d.id.as_str()).collect();
            let _ = writeln!(err, "error: no game {game}; Candela knows {}, or name a description file", ids.join(", "));
            return 2;
        }
    };
    let name = last(file);
    let bytes = match candela_games::files::read(Path::new(file), keys::MAX_FILE) {
        Ok(b) => b,
        Err(e) => {
            let _ = writeln!(err, "error: {name} can't be read: {}", super::read_error(&e));
            return 2;
        }
    };
    match keys::read(desc, &bytes, &in_use) {
        Ok(k) => {
            out.push_str(&report(desc, &name, &k));
            0
        }
        Err(e) => {
            let at = e.line.map(|l| format!(" (line {l})")).unwrap_or_default();
            let _ = writeln!(err, "{} can't read {name}: {}{at}", desc.name, e.text);
            1
        }
    }
}

/// What was read, as text.
fn report(desc: &Description, file: &str, k: &GameKeys) -> String {
    let mut s = String::new();
    let _ = writeln!(s, "{} ({}), {file}", desc.name, desc.id);
    let changed = k.actions.iter().filter(|a| a.changed).count();
    let bound = k.actions.iter().filter(|a| !a.bindings.is_empty()).count();
    let _ = writeln!(s, "Actions: {}, {changed} changed by the player, {bound} with a key or button", k.actions.len());
    let complete = if k.complete {
        "yes: every action of the game is there"
    } else {
        "no: actions may be missing (a file of changes without every default, or one cut off)"
    };
    let _ = writeln!(s, "Complete: {complete}");
    let _ = writeln!(s, "Preset: {}", k.preset.as_deref().unwrap_or("-"));
    let _ = writeln!(s, "Layout named in the file: {}", k.layout.as_deref().unwrap_or("-"));
    if k.unknown_names.is_empty() {
        let _ = writeln!(s, "Unknown key names: none");
    } else {
        let _ = writeln!(s, "Unknown key names ({}): {}", k.unknown, k.unknown_names.join(", "));
    }
    let mut group: Option<Option<&str>> = None;
    for a in &k.actions {
        if group != Some(a.group.as_deref()) {
            group = Some(a.group.as_deref());
            let title = a.group.as_deref().and_then(|g| k.groups.iter().find(|x| x.id == g)).map_or("Other", |g| g.name.as_str());
            let _ = writeln!(s, "\n{title}");
        }
        let bindings: Vec<String> = a.bindings.iter().map(|b| b.parts.iter().map(part).collect::<Vec<_>>().join("+")).collect();
        let keys = if bindings.is_empty() { "nothing".to_string() } else { bindings.join(" | ") };
        let _ = writeln!(s, "{} {}  \"{}\": {keys}", if a.changed { "*" } else { " " }, a.id, a.name);
    }
    s
}

fn part(p: &Part) -> String {
    match p {
        Part::Key(k) => (*k).to_string(),
        Part::Mouse(m) => format!("mouse:{m}"),
        other => format!("({})", other.english().unwrap_or_default()),
    }
}
