//! Tests only: the words of every line Candela logs, read from the sources. A problem
//! report shows a line without what it has in quotes, so a line writes in quotes
//! (`{:?}`) whatever somebody named. Here every value of every line is in quotes, a
//! number, or in a list of what says nothing of anybody; one that is neither fails
//! the test until somebody decides, as with a new setting (`settings.rs`).

use super::log::{HARDWARE, is_in, shows};
use regex::Regex;
use std::path::Path;
use std::sync::LazyLock;

/// Values that say nothing of anybody in every part. (A path goes through the masks:
/// only Candela's own and the system's show.)
const ANYWHERE: &[&str] = &[
    "e", "err", "error", "why", "reason", "id", "gpu", "pid", "port", "version", "rate", "channels", "n", "i", "count", "key", "tries", "wait",
];

/// The other values that say nothing of anybody, by the part that logs them: names a
/// driver or Candela itself has for something, and Candela's own words. (`…`: whatever
/// follows.)
const BY_PART: &[(&str, &[&str])] = &[
    ("candela", &["v", r#"env!("CARGO_PKG_VERSION")"#, "desktop::ui_url(&addr.to_string())", "note"]),
    ("candela::alerts", &["Lang::En.of_text(&text)", "text(Lang::En)"]),
    ("candela::capture", &["name", r#"names.join(", ")"#]),
    ("candela::chroma", &["msg", "session"]),
    ("candela::chroma::library", &["library", "file", "programs", "path", "op.reg_exe()", "names(f.library).0"]),
    // Why the makers' stand-ins don't answer: Candela's own words, a port, a system error; `own` is an address of this PC.
    ("candela::chroma::local", &["why.text", "own"]),
    ("candela::config::lenient", &["back - again"]),
    ("candela::desktop", &["whose"]),
    ("candela::devices", &["channel", "said", "s.name", r#"ids.join(", ")"#, "worker::plain(pause)"]),
    // (`shown` comes from `said()`; the others are a driver's names and values of settings.)
    ("candela::devices::for_now", &["shown", "o.label", "value", "now", "is"]),
    ("candela::devices::ram_retry", &["m.label()", "m.want", "r.missing.label()", r#"at.join(", ")"#]),
    ("candela::devices::unopened", &["name", "path"]),
    ("candela::devices::worker", &["channel", "name", "self.quiet", "panics", "tries - 1", "cycles", "note", "fan_errors", "errors", "w"]),
    ("candela::displays", &["what", "d.name"]),
    ("candela::fans", &["panics", "r.device", "channel", "device", "ch", "part.name()"]),
    ("candela::fans::cooling", &["device", "channel", "name(preset)"]),
    ("candela::fans::gpu", &["card.name", "index + 1", "f.gpu", "f.fan + 1", "m"]),
    ("candela::fans::import", &["f.program.name()"]),
    ("candela::fans::measure", &[r#"edge.map_or(String::new(), |e| format!(", stops bel…"#]),
    (
        "candela::gpu",
        &[
            "f.tries + 1", "made.words()", "r", r#"leave.iter().cloned().collect::<Vec<_>>().join(", ")"#, "what", "line", r#"ids.join(", ")"#,
            "text",
        ],
    ),
    ("candela::gpu::emergency", &[r#"ids.join(", ")"#]),
    ("candela::gpu::import", &["Program::Afterburner.name()", "body.set", "Program::Tweak.name()", "index"]),
    ("candela::gpu::profile", &[r#"problems.join("; ")"#, "if problems.is_empty() { String::new() } else { format!…"]),
    (
        "candela::gpu::stock_back",
        &[
            "event.detail().unwrap_or_else(|| event.cause().to_string())", r#"cards.keys().cloned().collect::<Vec<_>>().join(", ")"#, "name",
            "note.heading", "r",
        ],
    ),
    ("candela::gpu::volt_watch", &["over.text"]),
    ("candela::gpu::watch", &["event_words(&event)"]),
    // (`when` is a test step's own name, `words` temperatures.)
    ("candela::gpu_sensors", &["when", "words"]),
    // A card's name, numbers, and the texts of the run's own ends.
    ("candela::gpu_bench::run", &["r.card_name", r#"r.why.as_deref().unwrap_or("")"#]),
    ("candela::gpu_bench::results", &["open.result.why.as_deref().unwrap_or_default()"]),
    ("candela::gpu_test", &[r#"run.reason.as_deref().unwrap_or("ended unfinished")"#]),
    ("candela::gpu_test::control", &["self.run.card_name", r#"self.run.reason.as_deref().unwrap_or("")"#]),
    ("candela::gpu_test::crashes", &["f.raw", "f.event.summary()", "rec.summary"]),
    ("candela::gpu_tune", &["running", "note", "active.card_id", r#"done.as_ref().err().map_or("", |e| e.as_str())"#, "card", "p.text"]),
    ("candela::gpu_tune::failed", &["entry.text", "entry.card_id", "entry.why"]),
    (
        "candela::gpu_tune::session",
        &[
            "guard.stock.card", "u.why", "kind.name()", "back", "over.text", "se.rec.card_name", "what", "text", "name", "panic_text(p.as_ref())",
            "card",
        ],
    ),
    // (`what` is "ended" or "couldn't be started"; `minutes` a number.)
    ("candela::guard", &["self.pid", "std::io::Error::last_os_error()", "status", "what", "minutes"]),
    // (`name` comes from `said()`; channels are a driver's names.)
    ("candela::guard::rescue", &["note", "name", "e.channel", "channel"]),
    ("candela::handoff", &["app"]),
    ("candela::hardware_claim", &["refusal(refused)"]),
    ("candela::history", &["made", "store.files()", "store.bytes() / 1024", "last - t", "text"]),
    ("candela::hotkeys", &["want.key"]),
    ("candela::hotkeys::heard", &["whose"]),
    ("candela::hotkeys::press", &["press.key"]),
    ("candela::hotplug", &[r#"new.iter().cloned().collect::<Vec<_>>().join(", ")"#]),
    ("candela::instance", &["already_running(local_data)", "addr"]),
    ("candela::keyboard", &["trouble.why"]),
    ("candela::keyboard::pc", &["trouble.why"]),
    ("candela::keyboards::stored", &["done.board.name", "asked", "done.written"]),
    (
        "candela::lcd",
        &[
            "r.cycles", "running", "said", r#"if settings.enabled { "opened" } else if is_panel(&driv…"#,
            r#"settings.mode.map_or("none", LcdModeName::as_str)"#, "effective(settings, &view.info, &view.caps).mode.as_str()",
        ],
    ),
    ("candela_maker::device", &["self.crashes"]),
    ("candela::lcd::demo", &["self.info.name", "slot"]),
    ("candela::lcd::firmware_download", &["f.text"]),
    ("candela::lcd::firmware_patch", &["message_of(&ran)"]),
    ("candela::lcd::panel", &["what", "next"]),
    (
        "candela::lcd::worker",
        &[
            "name", r#"s.error.as_deref().unwrap_or("unknown")"#, "text", "self.eff.mode.as_str()",
            r#"self.settings.mode.map_or("nothing", LcdModeName::as_str)"#, r#"match &self.applied { Some(Target::Live) => "live pictu…"#,
            "self.beat.1", "BEAT.as_secs() / 60", r#"error.map(|e| format!("; {e}")).unwrap_or_default()"#, "self.errors",
        ],
    ),
    // (Each its id in quotes and the cause, one of a few words.)
    ("candela::micfx_watch", &[r#"told.join(", ")"#]),
    ("candela::mixes", &["mix.engine", "route"]),
    ("candela::modules", &["p.name"]),
    ("candela::monitor", &["sources .iter() .map(|s| s.name().to_string()) .collect…", "src.name()"]),
    ("candela::mqtt::bridge", &["cfg.port"]),
    ("candela::nvml_ids", &["changed"]),
    ("candela::osd", &["name"]),
    ("candela::osd::notifications", &["p"]),
    ("candela::profiles", &[r#"if list.is_empty() { "no device paused".to_string() } e…"#]),
    ("candela::programs", &["walked", "ms"]),
    ("candela::quick", &["line"]),
    ("candela::session_events", &["what"]),
    ("candela::setup::apply", &[r#"out.applied.join(", ")"#]),
    ("candela::setup::backups", &["entry.name", "e.name"]),
    ("candela::shared_files", &["shared.kind.as_str()"]),
    ("candela::sleep_lighting", &["name"]),
    (
        "candela::state",
        &[
            r#"chosen.join(", ")"#, "g.name", r#"snaps[i].zones.get(zone).map_or("pump head", |z| z.name.as_str())"#, "socket_list[s].name",
            "slots[chosen].name",
        ],
    ),
    ("candela::supervise", &["self.what", "self.panics", "place", "message", "backtrace"]),
    ("candela::system::install", &["what", "m", "plan.what", "e.text()"]),
    ("candela::system::official", &["self.pin.version", "got", "hex(&self.pin.sha256)", "what", "pin.url", "e.text()"]),
    ("candela::system::official_win", &[r#"failed("not deleted")"#]),
    ("candela::tray", &[r#"last_error.map(|e| format!(": {e}")).unwrap_or_default()"#]),
    ("candela::update", &["release.version", "r.version", "from", "total"]),
    ("candela::update::journal", &["more"]),
    ("candela::update::trial", &["from", "j.to", "j.from", "starts", "to"]),
    ("candela::usb_power", &["describe(&win::WinRegistry, &key)", "place", "device_key(hub)"]),
    ("candela::usb_reset", &["text", "name", "by", "way.text()", "lately"]),
    ("candela::vendor_startup", &["app", "c", "f", "text"]),
    (
        "candela::vendor_startup::keep_stopped",
        &[
            "app", "text", "c.app", r#"c.processes.join(", ")"#, r#"out.failed.join("; ")"#, r#"out.stopped.join(", ")"#, "f",
        ],
    ),
    ("candela::web", &["shape.unwrap_or_default().describe()", "c"]),
    ("candela::web::listener", &["peer.ip()", "super::and_more(skipped)"]),
    ("candela::web::local_auth", &["super::and_more(skipped)"]),
    ("candela::web::pairing", &["from", "super::and_more(skipped)"]),
    ("candela::web::tailscale", &["o.at", "at"]),
    ("candela_audio::capture", &["note", "message"]),
    ("candela_audio::mixes::pipewire", &["object.kind"]),
    (
        "candela_audio::mixes::windows",
        &[
            "name", "s.name", "which", r#"self.build.map_or("unknown".to_string(), |b| b.to_string())"#, "sound_said(&e)", "stream.rate",
            "stream.channels", "after", "what", "out.rate",
        ],
    ),
    ("candela_audio::wavelink::service", &[r#"version.as_deref().unwrap_or("3")"#, "r", "rearmed"]),
    ("candela_capture::etw::trace", &["describe(status)"]),
    ("candela_capture::linux", &["p"]),
    ("candela_net::wiz", &["code"]),
    ("candela_openrgb", &["opts.port", "protocol"]),
    ("candela_openrgb::connection", &["request", "p.header.dev_id", "ack_status::name(status)", "other"]),
    (
        "candela_openrgb::device",
        &[
            "n.request", "ack_status::name(n.status)", "self.dev_id", "dev_id", "msg", "desc.active_mode", "mode.name", "original.mode.name",
        ],
    ),
    ("candela_osd::etw", &["provider.name", "describe(e)", "describe(status)", r#"enabled.join(", ")"#]),
    ("candela_osd::frames", &["StartError::AccessDenied"]),
    ("candela_osd::overlay::win", &["w", "h"]),
    ("candela_osd::rtss", &["what"]),
    ("candela_screen::backend", &["line"]),
    (
        "candela_screen::capture",
        &[
            "lost.describe()", "backend::name(&self.source, from)", "backend::name(&self.source, to)", "front.unwrap_or_default()", "message",
        ],
    ),
];

/// Crates and parts whose errors end up in their own or other parts' lines (`{e}`): the
/// sentences they make write names and addresses in quotes too.
const SENTENCES: &[&str] = &["candela_audio", "candela_net", "candela_openrgb", "candela::mqtt", "candela::netlights"];
/// What a name or an address is called there.
static NAMED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?:^|[._])(?:name|host|hosts|addr|address|ip|base|url|user|username|serial|exe|program|process|device|output|input|mic|microphone|title|topic|label)(?:\(\))?$").unwrap()
});
/// What one of those names says nothing of anybody: the maker of a light, its product.
const MAKERS: &[&str] = &["kind.name()", "a.kind.name()", "self.kind.name()", "info.product_name()"];
/// Sentences that never come into the log or a report, by the part that has them.
const ELSEWHERE: &[(&str, &str)] = &[
    // A shared sensor's name in Home Assistant, never logged.
    ("candela::mqtt::ha", "{part} {}"),
    // What `candela --restore-mixes` prints; the uninstaller reads the last.
    ("candela_audio::mixes::windows", "Put back {exe}'s volume."),
    ("candela_audio::mixes::windows", "{exe}'s volume was changed since"),
    ("candela_audio::mixes::windows", "Couldn't put back {exe}'s volume"),
    ("candela_audio::mixes::windows", "NOT RUNNING {exe}"),
    // Why a channel is silent, for the Audio page, which has these sentences word for
    // word in every language: the state of a channel, never logged.
    ("candela_audio::mixes::guard", ""),
    ("candela_audio::mixes::demo", "{} isn't running"),
    ("candela_audio::mixes::windows", " isn't running"),
    ("candela_audio::mixes::windows", " isn't connected"),
    ("candela_audio::mixes::windows", "{}'s capture stopped"),
    ("candela_audio::mixes::windows", "Candela can't keep a note of {}'s Windows level"),
    ("candela_audio::mixes::windows", "Windows plays {}'s sound but doesn't"),
    // What Candela is called in PipeWire, and at an OpenRGB server.
    ("candela_audio::mixes::pipewire", "Candela {}"),
    ("candela_openrgb::device", "{}: {name}"),
    // The names of a bridge's devices and zones themselves.
    ("candela_net::hue", "{name} {}"),
    ("candela_net::hue", "Philips Hue ({name})"),
];

/// A macro's call: where it is, and its arguments.
struct Call {
    line: usize,
    args: Vec<String>,
}

/// A value of a line: the expression, and how it is written (`?` in `{x:?}`).
struct Value {
    what: String,
    how: String,
}

/// Where the string or character that begins at `i` ends; `None` when none does.
fn literal_end(s: &str, i: usize) -> Option<usize> {
    static RAW: LazyLock<Regex> = LazyLock::new(|| Regex::new(r##"^b?r(#*)""##).unwrap());
    static PLAIN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"^b?"(?:[^"\\]|\\[\s\S])*""#).unwrap());
    static CHAR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^b?'(?:[^'\\]|\\u\{[^}]*\}|\\x..|\\.)'").unwrap());
    let (rest, before) = (&s[i..], s[..i].chars().next_back());
    // (The `b` of a word is none of a string's, and `'a` is a lifetime.)
    if rest.starts_with(['b', 'r']) && before.is_some_and(|c| c.is_alphanumeric() || c == '_') {
        return None;
    }
    if let Some(c) = RAW.captures(rest) {
        let end = format!("\"{}", &c[1]);
        return rest[c[0].len()..].find(&end).map(|n| i + c[0].len() + n + end.len());
    }
    PLAIN.find(rest).or_else(|| CHAR.find(rest)).map(|m| i + m.end())
}

/// The arguments of the call whose bracket is at `open`.
fn args(s: &str, open: usize) -> Vec<String> {
    let (mut depth, mut i, mut from, mut out) = (0, open, open + 1, Vec::new());
    while i < s.len() {
        let c = s[i..].chars().next().unwrap();
        if s[i..].starts_with("//") {
            i += s[i..].find('\n').unwrap_or(s.len() - i);
            continue;
        }
        if matches!(c, '"' | '\'' | 'b' | 'r')
            && let Some(end) = literal_end(s, i)
        {
            i = end;
            continue;
        }
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            _ => {}
        }
        if (c == ',' && depth == 1) || depth == 0 {
            out.push(s[from..i].trim().to_string());
            from = i + 1;
        }
        if depth == 0 {
            break;
        }
        i += c.len_utf8();
    }
    out.retain(|a| !a.is_empty());
    out
}

/// The calls of `macros` in a source file, without its tests.
fn calls(source: &str, macros: &str) -> Vec<Call> {
    static TESTS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\n#\[cfg\(test\)\]\n(?:#\[[^\n]*\n)*(?:pub(?:\([^)]*\))? )?mod \w+ \{").unwrap());
    let source = TESTS.find(source).map_or(source, |m| &source[..m.start()]);
    let find = Regex::new(&format!(r"\b(?:{macros})!\s*\(")).unwrap();
    find.find_iter(source)
        .filter(|m| !source[..m.start()].rsplit('\n').next().unwrap().trim_start().starts_with("//"))
        .map(|m| Call { line: source[..m.start()].matches('\n').count() + 1, args: args(source, m.end() - 1) })
        .collect()
}

fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The text of a call and the values in it; for a log line those before the text too
/// (`screen = self.index`), which `tracing` writes in quotes unless they have a `%`.
fn values(call: &Call) -> Option<(String, Vec<Value>)> {
    static HOLE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\{\{|\}\}|\{([^{}:]*)(?::([^{}]*))?\}").unwrap());
    static NAMED_ARG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(\w+)\s*=\s*([^=][\s\S]*)$").unwrap());
    let at = call.args.iter().position(|a| a.starts_with('"') || a.starts_with("r\"") || a.starts_with("r#"))?;
    let (mut in_turn, mut by_name) = (Vec::new(), Vec::new());
    for a in &call.args[at + 1..] {
        match NAMED_ARG.captures(a) {
            Some(c) => by_name.push((c[1].to_string(), one_line(&c[2]))),
            None => in_turn.push(one_line(a)),
        }
    }
    let mut in_turn = in_turn.into_iter();
    let mut out: Vec<Value> = call.args[..at]
        .iter()
        .filter_map(|a| a.split_once('%').map(|(_, x)| Value { what: one_line(x), how: String::new() }))
        .collect();
    for c in HOLE.captures_iter(&call.args[at]) {
        let Some(name) = c.get(1).map(|m| m.as_str().trim()) else { continue };
        let what = if name.is_empty() {
            in_turn.next().unwrap_or_default()
        } else {
            by_name.iter().find(|(n, _)| n == name).map_or(name.to_string(), |(_, v)| v.clone())
        };
        out.push(Value { what, how: c.get(2).map_or(String::new(), |m| m.as_str().to_string()) });
    }
    Some((call.args[at].clone(), out))
}

impl Value {
    fn in_quotes(&self) -> bool {
        self.how.ends_with('?')
    }

    /// Whether the way it is written says that it is harmless, in every part.
    fn harmless(&self) -> bool {
        static NUMBER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[xX]$|\.\d+$").unwrap());
        static ASKED: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"\.(?:(?:len|count|as_secs|as_secs_f32|as_millis|id|message|said|display)\(\)|error|id)$").unwrap());
        static CONST: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(?:\w+::)*[A-Z][A-Z_0-9]+$").unwrap());
        static CHOICE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"^if [^{}]* \{ "[^"{}]*" \} else \{ "[^"{}]*" \}$"#).unwrap());
        let what = self.what.as_str();
        self.in_quotes()
            || NUMBER.is_match(&self.how)
            || ANYWHERE.contains(&what)
            || ASKED.is_match(what)
            || CONST.is_match(what)
            || CHOICE.is_match(what)
            // `said` writes a name in quotes when somebody gave it.
            || what.starts_with("said(")
    }
}

/// Every source file with the part it logs as (`candela::devices::worker`), but for tests
/// (this file is one).
pub(super) fn sources() -> Vec<(String, String)> {
    fn walk(dir: &Path, name: &str, out: &mut Vec<(String, String)>) {
        for path in std::fs::read_dir(dir).unwrap().flatten().map(|e| e.path()) {
            let stem = path.file_stem().unwrap().to_string_lossy().into_owned();
            if matches!(stem.as_str(), "tests" | "testing" | "fake_server" | "lines") || stem.ends_with("_tests") {
                continue;
            }
            if path.is_dir() {
                walk(&path, &format!("{name}::{stem}"), out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                let part = if matches!(stem.as_str(), "mod" | "lib" | "main") { name.to_string() } else { format!("{name}::{stem}") };
                out.push((part, std::fs::read_to_string(&path).unwrap()));
            }
        }
    }
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut out = Vec::new();
    for dir in std::fs::read_dir(crates).unwrap().flatten() {
        let name = dir.file_name().to_string_lossy().replace('-', "_");
        let src = dir.path().join("src");
        if src.is_dir() {
            walk(&src, if name == "candela_daemon" { "candela" } else { &name }, &mut out);
        }
    }
    out.sort();
    out
}

fn fits(what: &str, known: &str) -> bool {
    known.strip_suffix('…').map_or(what == known, |start| what.starts_with(start))
}

#[test]
fn every_value_in_a_line_is_in_quotes_or_harmless() {
    let mut open = Vec::new();
    let mut used = vec![0; BY_PART.iter().map(|(_, list)| list.len()).sum()];
    let mut lines = 0;
    for (part, source) in sources().iter().filter(|(p, _)| shows(p) && !is_in(p, HARDWARE)) {
        for call in calls(source, "info|warn|error|debug|trace") {
            let Some((text, values)) = values(&call) else { continue };
            lines += 1;
            for v in values.iter().filter(|v| !v.harmless()) {
                let mut at = 0;
                let known = BY_PART.iter().any(|(p, list)| {
                    let found = (p == part).then(|| list.iter().position(|k| fits(&v.what, k))).flatten();
                    found.iter().for_each(|i| used[at + i] += 1);
                    at += list.len();
                    found.is_some()
                });
                if !known {
                    open.push(format!("{part}, line {}: {{{}}} in {text}", call.line, v.what));
                }
            }
        }
    }
    assert!(lines > 600, "only {lines} log lines were read");
    assert!(
        open.is_empty(),
        "a problem report shows these values, which go into a public issue. Write what somebody named (a profile, a light, a sound \
         device, a program, a window, a file, a computer) in quotes, `{{x:?}}`, or a device with `said()`; put what says nothing of \
         anybody in BY_PART (report/lines.rs):\n{}",
        open.join("\n")
    );
    let unused: Vec<_> = BY_PART.iter().flat_map(|(p, list)| list.iter().map(move |k| (p, k))).zip(&used).filter(|(_, n)| **n == 0).map(|(x, _)| x).collect();
    assert!(unused.is_empty(), "no line has these any more: {unused:?}");
}

#[test]
fn the_errors_of_lights_and_servers_have_names_in_quotes() {
    let (mut open, mut seen) = (Vec::new(), 0);
    for (part, source) in sources().iter().filter(|(p, _)| is_in(p, SENTENCES)) {
        for call in calls(source, "format|bail|anyhow|ensure") {
            let Some((text, values)) = values(&call) else { continue };
            // A sentence has words; an address or an id is put together without.
            if !text.contains(' ') || ELSEWHERE.iter().any(|(p, t)| p == part && text.contains(t)) {
                continue;
            }
            seen += 1;
            for v in values.iter().filter(|v| !v.in_quotes() && NAMED.is_match(&v.what) && !MAKERS.contains(&v.what.as_str())) {
                open.push(format!("{part}, line {}: {{{}}} in {text}", call.line, v.what));
            }
        }
    }
    assert!(seen > 150, "only {seen} sentences were read");
    assert!(open.is_empty(), "write these in quotes, `{{x:?}}`: they are in the log and in a problem report:\n{}", open.join("\n"));
}

#[test]
fn the_reader_finds_what_a_line_says() {
    let source = r##"
fn x() {
    // tracing::info!("not {this}");
    tracing::warn!("{name}: {} of {:?}, {why:.1} {{no}}", list(a, "b, c"), thing('"', "x"), why = 1.0);
    tracing::info!(
        screen = self.index,
        by = %who,
        r#"a "raw" {text}"#
    );
}

#[cfg(test)]
mod tests {
    fn y() { tracing::info!("{left_out}"); }
}
"##;
    let calls = calls(source, "info|warn");
    let all: Vec<_> = calls.iter().flat_map(|c| values(c).unwrap().1).map(|v| (v.what, v.how)).collect();
    let want = [("name", ""), (r#"list(a, "b, c")"#, ""), (r#"thing('"', "x")"#, "?"), ("1.0", ".1"), ("who", ""), ("text", "")];
    assert_eq!(all, want.map(|(a, b)| (a.to_string(), b.to_string())));
    assert_eq!(calls.iter().map(|c| c.line).collect::<Vec<_>>(), [4, 5]);
}
