//! What stands in a problem report where something private was: `[address 1]`,
//! `[name 2]`. The same value always gets the same number, so a reader still sees
//! that two lines are about the same light. Square brackets, as Markdown swallows
//! `<…>`.
//!
//! The sections of a report are made from lists of what may be shown (`settings.rs`,
//! `log.rs`); [`Masks::second_pass`] then goes over the finished text for what got
//! through all the same: every value hidden or known before (a token, the account's
//! name), and whatever looks like an address, a serial number or a folder.

use regex::{Captures, Regex};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::LazyLock;

/// What a hidden value is: the word in its brackets.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    /// A token, a password, a pairing code: only that there is one.
    Secret,
    /// The Windows (or Linux) account.
    User,
    /// This computer's name.
    Computer,
    /// A name the user goes by in a game or at a server.
    Account,
    /// A name the user gave.
    Name,
    /// A server, a light, a computer on the network.
    Address,
    /// A serial number, or a number that is as good as one.
    Serial,
    Path,
    Program,
    Email,
}

impl Kind {
    fn word(self) -> &'static str {
        match self {
            Kind::Secret => "secret",
            Kind::User => "user",
            Kind::Computer => "computer",
            Kind::Account => "account",
            Kind::Name => "name",
            Kind::Address => "address",
            Kind::Serial => "serial",
            Kind::Path => "path",
            Kind::Program => "program",
            Kind::Email => "e-mail",
        }
    }

    /// The shortest value looked for everywhere in the second pass: a shorter one
    /// would hide half the report ("2" as a fan's name).
    fn shortest(self) -> usize {
        match self {
            Kind::Secret | Kind::Address | Kind::Serial => 4,
            Kind::User | Kind::Computer | Kind::Account | Kind::Program => 3,
            // ("Mia", "Jo": only as a word of its own, see `inside_words`.)
            Kind::Name => 2,
            Kind::Path | Kind::Email => 6,
        }
    }

    /// Whether `value` (in lower case) is looked for everywhere.
    fn looked_for(self, value: &str) -> bool {
        // A name of digits only is a number in most of a report.
        let number = self == Kind::Name && value.chars().count() < 5 && !value.chars().any(char::is_alphabetic);
        value.chars().count() >= self.shortest()
            && !number
            && !(matches!(self, Kind::Name | Kind::Account) && PLAIN.contains(&value))
            && !(matches!(self, Kind::User | Kind::Computer) && value == OURS)
    }

    /// Looked for as a part of longer words too.
    fn inside_words(self) -> bool {
        matches!(self, Kind::Secret | Kind::Serial | Kind::Path | Kind::Email)
    }
}

/// Names that say nothing about anybody and that a report is full of: as a device's or
/// a profile's name they aren't looked for, as an account's only as a whole word.
const PLAIN: &[&str] = &[
    "code", "user", "test", "root", "home", "game", "gamer", "pc",
    "default", "candela", "windows", "linux", "chassis", "front", "radiator", "motherboard", "graphics card", "keyboard",
    "mouse", "headset", "microphone", "monitor", "speakers", "system", "intake", "exhaust", "bottom", "coolant",
    "corsair", "lian li", "fan 1", "fan 2", "fan 3", "service", "profile", "address", "serial", "secret", "program",
    "mqtt", "admin", "homeassistant", "home assistant", "error", "sensor", "sensors", "devices", "running", "lighting",
    // Short ones, the report's own words among them.
    "aio", "all", "alt", "amd", "arg", "argb", "asus", "case", "cpu", "ctrl", "dev", "dram", "evga", "exp", "fan", "fans", "fps", "gpu",
    "hub", "hue", "id", "in", "info", "intel", "is", "lamp", "lcd", "led", "leds", "left", "light", "mb", "min", "mode", "ms", "msi",
    "net", "new", "no", "none", "not", "nvidia", "of", "off", "ok", "on", "openrgb", "out", "port", "pump", "ram", "rear", "rgb",
    "right", "rog", "rpm", "screen", "set", "shift", "side", "ssd", "state", "strip", "the", "to", "top", "usb", "vrm", "warn",
    "wled", "work", "yes",
];

/// The word every line of a report has: an account or a computer called so stays, as
/// hiding it would hide Candela's own name everywhere and say who it is by that. (In a
/// path the account is hidden all the same.)
const OURS: &str = "candela";

/// The values hidden so far, each with its number.
#[derive(Default)]
pub struct Masks {
    /// By kind and the value in lower case.
    known: BTreeMap<(Kind, String), usize>,
    counts: BTreeMap<Kind, usize>,
    /// Candela's own folders and what the report calls them, the longest first.
    folders: Vec<(String, &'static str)>,
}

impl Masks {
    /// What stands for `value`; from now on it is hidden everywhere.
    pub fn hide(&mut self, kind: Kind, value: &str) -> String {
        let value = value.trim().to_lowercase();
        let n = *self.known.entry((kind, value)).or_insert_with(|| {
            let n = self.counts.entry(kind).or_default();
            *n += 1;
            *n
        });
        // There is only one of these, or how many there are says enough.
        match kind {
            Kind::Secret | Kind::User | Kind::Computer => format!("[{}]", kind.word()),
            _ => format!("[{} {n}]", kind.word()),
        }
    }

    /// Hides `value` wherever it comes up, without showing anything for it now.
    pub fn know(&mut self, kind: Kind, value: &str) {
        if !value.trim().is_empty() {
            self.hide(kind, value);
        }
    }

    /// This computer and its account, by name.
    pub fn know_this_pc(&mut self) {
        for var in ["USERNAME", "USER", "LOGNAME"] {
            if let Ok(v) = std::env::var(var) {
                self.know_user(&v);
            }
        }
        if let Some(name) = dirs::home_dir().as_deref().and_then(Path::file_name) {
            self.know_user(&name.to_string_lossy());
        }
        let host = sysinfo::System::host_name().into_iter().chain(std::env::var("COMPUTERNAME"));
        for name in host {
            self.know(Kind::Computer, &name);
            // `pc.home.example` goes by its first part too.
            if let Some((first, _)) = name.split_once('.') {
                self.know(Kind::Computer, first);
            }
        }
        // A company's network or the PC's own name.
        if let Ok(v) = std::env::var("USERDOMAIN") {
            self.know(Kind::Computer, &v);
        }
    }

    /// An account's name, and each part of one such as `Anna Kurz` or `anna.kurz`.
    fn know_user(&mut self, name: &str) {
        self.know(Kind::User, name);
        for part in name.split([' ', '.']).filter(|p| p.chars().count() >= 4) {
            self.know(Kind::User, part);
        }
    }

    /// `path` is Candela's: what is in it shows, under the name `called`.
    pub fn know_folder(&mut self, path: &Path, called: &'static str) {
        let path = plain_slashes(&path.to_string_lossy()).trim_end_matches('/').to_string();
        if path.len() > 3 {
            self.folders.push((path, called));
            self.folders.sort_by_key(|(p, _)| std::cmp::Reverse(p.len()));
        }
    }

    /// A path as the report shows it: Candela's own and the system's, or a number.
    pub fn path(&mut self, path: &str) -> String {
        let plain = plain_slashes(path);
        let inside = self.folders.iter().find_map(|(folder, called)| Some((*called, strip_folder(&plain, folder)?.to_string())));
        if let Some((called, rest)) = inside {
            // The files in the folders of the settings (`devices/annas-lamp.json`) are
            // called what the user called them or what is in them.
            return match rest.get(1..).and_then(|r| r.split_once('/')) {
                Some((folder, file)) if called != "program folder" && !file.is_empty() => {
                    format!("[{called}]/{folder}/{}", self.hide(Kind::Name, file))
                }
                _ => format!("[{called}]{rest}"),
            };
        }
        if is_system_path(&plain) { path.to_string() } else { self.hide(Kind::Path, &plain) }
    }

    /// Goes over a finished text (see the module notes).
    pub fn second_pass(&mut self, text: &str) -> String {
        let text = without_percents(text);
        // Addresses with a user name or a query in them, control characters.
        let text = text.split('\n').map(crate::gamelog::sanitize).collect::<Vec<_>>().join("\n");
        let text = self.paths(&text);
        let text = self.known_values(&text);
        self.patterns(&text)
    }

    /// Hides the values known by now.
    fn known_values(&self, text: &str) -> String {
        let mut values: Vec<(&str, Kind, usize)> = self
            .known
            .iter()
            .filter(|((kind, v), _)| kind.looked_for(v))
            .map(|((kind, v), n)| (v.as_str(), *kind, *n))
            .collect();
        if values.is_empty() {
            return text.to_string();
        }
        // The longest first, as one can be a part of another.
        values.sort_by_key(|(v, kind, _)| (std::cmp::Reverse(v.len()), *kind));
        let any = values.iter().map(|(v, ..)| regex::escape(v)).collect::<Vec<_>>().join("|");
        // Too many to look for at once can't happen with a settings file; if it does,
        // nothing is better than half.
        let Ok(any) = regex::RegexBuilder::new(&any).case_insensitive(true).size_limit(50 << 20).build() else {
            return "[left out: too much to hide]".to_string();
        };
        outside_brackets(text, |part| {
            let mut out = String::with_capacity(part.len());
            let mut done = 0;
            for m in any.find_iter(part) {
                let found = m.as_str().to_lowercase();
                let Some((_, kind, n)) = values.iter().find(|(v, ..)| *v == found) else { continue };
                // An account called "code" isn't meant in `pairing_code`, one called "anna"
                // is in `anna_backup`.
                let plain = PLAIN.contains(&found.as_str());
                let word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || (plain && c == '_'));
                if !kind.inside_words() && (word(part[..m.start()].chars().next_back()) || word(part[m.end()..].chars().next())) {
                    continue;
                }
                out.push_str(&part[done..m.start()]);
                out.push_str(&match kind {
                    Kind::Secret | Kind::User | Kind::Computer => format!("[{}]", kind.word()),
                    _ => format!("[{} {n}]", kind.word()),
                });
                done = m.end();
            }
            out.push_str(&part[done..]);
            out
        })
    }

    /// Hides what looks private, whatever it is.
    pub fn patterns(&mut self, text: &str) -> String {
        let mut text = text.to_string();
        for p in PATTERNS.iter() {
            text = outside_brackets(&text, |part| {
                p.find
                    .replace_all(part, |c: &Captures| {
                        let all = c.get(0).map_or("", |m| m.as_str());
                        let Some(found) = c.name("x") else { return all.to_string() };
                        let from = c.get(0).map_or(0, |m| m.start());
                        if !(p.private)(found.as_str(), &part[..found.start()]) {
                            return all.to_string();
                        }
                        let (before, after) = (&all[..found.start() - from], &all[found.end() - from..]);
                        format!("{before}{}{after}", self.hide(p.kind, found.as_str()))
                    })
                    .into_owned()
            });
        }
        text
    }

    /// Hides the paths in a text that aren't Candela's or the system's. Where a path
    /// with spaces ends can't always be told; then more is hidden, not less.
    fn paths(&mut self, text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        for (i, line) in text.split('\n').enumerate() {
            if i > 0 {
                out.push('\n');
            }
            let starts: Vec<usize> = PATH_START.captures_iter(line).filter_map(|c| c.get(1).map(|m| m.start())).collect();
            let mut done = 0;
            for (i, &start) in starts.iter().enumerate() {
                if start < done {
                    continue;
                }
                let end = start + path_len(&line[start..starts.get(i + 1).copied().unwrap_or(line.len())]);
                out.push_str(&line[done..start]);
                out.push_str(&self.path(&line[start..end]));
                done = end;
            }
            out.push_str(&line[done..]);
        }
        out
    }
}

/// `text` with `f` over everything that isn't one of the report's own `[…]`.
fn outside_brackets(text: &str, mut f: impl FnMut(&str) -> String) -> String {
    let mut out = String::with_capacity(text.len());
    let mut done = 0;
    for m in OWN.find_iter(text) {
        out.push_str(&f(&text[done..m.start()]));
        out.push_str(m.as_str());
        done = m.end();
    }
    out.push_str(&f(&text[done..]));
    out
}

/// `Annas%20Abend` as `Annas Abend`: a name in an address is written so. What isn't
/// text that way stays (and `%0A`, which would end the line).
fn without_percents(text: &str) -> String {
    static RUN: LazyLock<Regex> = LazyLock::new(|| re(r"(?:%[\da-fA-F]{2})+"));
    RUN.replace_all(text, |c: &Captures| {
        let bytes: Vec<u8> = c[0].split('%').skip(1).filter_map(|x| u8::from_str_radix(x, 16).ok()).collect();
        String::from_utf8(bytes).ok().filter(|t| !t.contains(char::is_control)).unwrap_or_else(|| c[0].to_string())
    })
    .into_owned()
}

/// `C:\\Users\\x` (as a quoted text has it) and `C:\Users\x` as `C:/Users/x`.
fn plain_slashes(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for c in path.strip_prefix(r"\\?\").unwrap_or(path).chars() {
        let c = if c == '\\' { '/' } else { c };
        if c != '/' || !out.ends_with('/') {
            out.push(c);
        }
    }
    out
}

/// What follows `folder` in `path`, if that is inside it. Without case, as Windows has it.
fn strip_folder<'a>(path: &'a str, folder: &str) -> Option<&'a str> {
    let head = path.get(..folder.len())?;
    let rest = &path[folder.len()..];
    (head.to_lowercase() == folder.to_lowercase() && (rest.is_empty() || rest.starts_with('/'))).then_some(rest)
}

/// Paths every PC has, with nothing of the user's in them.
fn is_system_path(plain: &str) -> bool {
    let low = plain.to_lowercase();
    let low = match low.as_bytes() {
        [b'a'..=b'z', b':', ..] => &low[2..],
        _ => &low,
    };
    ["/windows", "/dev", "/sys", "/proc", "/usr", "/etc", "/lib", "/run/udev"]
        .iter()
        .any(|root| strip_folder(low, root).is_some())
}

/// How much of `text`, which begins with a path, is the path.
fn path_len(text: &str) -> usize {
    // A drive's own colon doesn't end it.
    let from = if text.as_bytes().get(1) == Some(&b':') { 2 } else { 0 };
    let end = text[from..]
        .find([':', '"', '\'', '`', '<', '>', '|', '*', '?', ';', ','])
        .map_or(text.len(), |i| from + i);
    let path = &text[..end];
    let last = path.rfind(['/', '\\']).map_or(0, |i| i + 1);
    // The file's name ends after its extension, when a space or the end follows.
    let name = &path[last..];
    // "… in C:\\x\\history (3 files)": the brackets of a sentence, not of a name.
    let name = name.split(" (").next().unwrap_or(name);
    let len = EXTENSION.find(name).map_or(name.len(), |m| m.as_str().trim_end_matches([' ', ')']).len());
    last + path[last..last + len].trim_end_matches([' ', ')']).len()
}

/// The report's own marks.
static OWN: LazyLock<Regex> = LazyLock::new(|| {
    re(r"\[(?:secret|user|computer|set|text|[a-z]+ folder|(?:account|name|address|serial|path|program|e-mail) \d+)\]")
});
/// Where a path begins: a drive, a share, or one of a Unix system's folders with
/// people's files in them (a page's address such as `/api/…` is none).
static PATH_START: LazyLock<Regex> = LazyLock::new(|| {
    re(r"(?:^|[^A-Za-z0-9\\/])([A-Za-z]:[\\/]|\\\\[A-Za-z0-9]|/(?:home|Users|root|mnt|media|opt|srv|var|tmp|Applications|Volumes|run/media|run/user)/)")
});
static EXTENSION: LazyLock<Regex> = LazyLock::new(|| re(r"^[^\s].*?\.[A-Za-z0-9]{1,5}(?:[\s)]|$)"));

fn re(pattern: &str) -> Regex {
    Regex::new(pattern).expect("a pattern of the report")
}

struct Pattern {
    kind: Kind,
    /// What is private is the group `x`.
    find: Regex,
    /// Whether what was found is: it, and the text before it.
    private: fn(&str, &str) -> bool,
}

static PATTERNS: LazyLock<Vec<Pattern>> = LazyLock::new(|| {
    let always: fn(&str, &str) -> bool = |_, _| true;
    let p = |kind, find: &str, private| Pattern { kind, find: re(find), private };
    vec![
        p(Kind::Email, r"(?P<x>[\w.+-]+@[\w-]+(?:\.[\w-]+)+)", always),
        // A folder of somebody's in a part of a path.
        p(Kind::User, r#"(?i)[\\/](?:Users|home)[\\/]+(?P<x>[^\\/:*?"<>|\s]+)"#, |x, _| {
            !matches!(x.to_lowercase().as_str(), "public" | "default")
        }),
        // MAC addresses, IPv6, IPv4.
        p(Kind::Address, r"(?i)\b(?P<x>[\da-f]{2}(?:[:-][\da-f]{2}){5,7})\b", always),
        // (An address ends where a word does: `[user]::devices` has none.)
        p(Kind::Address, r"(?i)(?P<x>(?:[\da-f]{0,4}:){2,8}[\da-f]{0,4})\b{end-half}(?:%\w+)?", is_ipv6),
        p(Kind::Address, r"(?P<x>\b\d{1,3}(?:\.\d{1,3}){3}\b)", is_ipv4),
        p(Kind::Address, r"(?i)\b(?P<x>[a-z\d](?:[\w-]*\.)+(?:local|lan|home|internal|localdomain|fritz\.box|ts\.net))\b", always),
        // A device's id ends in its serial number, unless it says where it is plugged in.
        p(Kind::Serial, r"(?i)\b[a-z]\w*:[\da-f]{4}:[\da-f]{4}:(?P<x>[\w.-]+)", |x, _| {
            let x = x.to_lowercase();
            !(["usb-", "_", "com", "tty"].iter().any(|p| x.starts_with(p)) || x == "virtual")
        }),
        // A device of OpenRGB's by its server: what the server calls it, then where that is.
        p(Kind::Name, r"(?i)\bopenrgb:[\w.-]+:\d+:(?P<x>[^\s,;\])]*[\w])", always),
        p(Kind::Address, r"(?i)\bopenrgb:(?P<x>[\w.-]+):\d+\b", |x, _| !matches!(x, "localhost" | "127.0.0.1")),
        // A light on the network by its own number, or by where it is when it has none.
        p(Kind::Serial, r"(?i)\b(?:wled|govee|nanoleaf|hue|elgato|yeelight|lifx|twinkly|wiz):(?P<x>[\w.-]*\w)", |x, _| x.len() >= 3),
        p(Kind::Serial, r"(?i)\b(?:wled|govee|nanoleaf|hue|elgato|yeelight|lifx|twinkly|wiz)-(?P<x>[\da-z][\w.-]{3,})", |x, _| {
            x.bytes().any(|b| b.is_ascii_digit())
        }),
        // A calculated sensor's id is its name.
        p(Kind::Name, r"(?i)\bcalc[./](?P<x>[\w-]+)", always),
        p(Kind::Serial, r"(?i)vid[_:]?[\da-f]{4}[&_]pid[_:]?[\da-f]{4}[^\\#\s]*[\\#](?P<x>[^\\#\s]+)", always),
        p(Kind::Serial, r"(?i)\bserial(?: number| no\.?)?(?: is|:|,|=)? ?(?P<x>[\w-]*\d[\w-]*)", |x, _| x.len() >= 4),
        // Windows' numbers for an account, a sound device, an installation.
        p(Kind::Serial, r"(?P<x>\bS-1-5-21(?:-\d+)+)", always),
        p(Kind::Serial, r"(?i)\b(?P<x>[\da-f]{8}(?:-[\da-f]{4}){3}-[\da-f]{12})\b", always),
        // A Steam account's number.
        p(Kind::Serial, r"\b(?P<x>7656119\d{10})\b", always),
        // A program that isn't one of those Candela knows.
        p(Kind::Program, r"(?i)(?P<x>[\w][\w.+'-]*)\.exe\b", |x, _| !super::known_program(x)),
        // A GitHub token: older versions could keep one for updates, so old logs and
        // files may hold it, though the settings no longer do.
        p(Kind::Secret, r"\b(?P<x>(?:gh[pousr]_|github_pat_)[A-Za-z0-9_]{20,})", always),
        // Long runs of letters and digits: keys, tokens, serial numbers.
        p(Kind::Serial, r"\b(?P<x>[A-Za-z0-9]{12,})\b", is_a_key),
    ]
});

/// An address on a network: not this PC's own, and not a version number.
fn is_ipv4(x: &str, before: &str) -> bool {
    let parts: Vec<u32> = x.split('.').filter_map(|n| n.parse().ok()).collect();
    let before = before.trim_end().to_lowercase();
    if parts.iter().any(|n| *n > 255) || matches!(parts[0], 0 | 127) {
        return false;
    }
    // Home networks' own ranges are nobody's version number.
    let at_home = matches!((parts[0], parts[1]), (10, _) | (192, 168) | (169, 254) | (172, 16..=31) | (100, 64..=127));
    at_home
        || !["version", "firmware", "build", "driver", "release", " v", "(v"].iter().any(|w| before.ends_with(w))
            && before != "v"
}

fn is_ipv6(x: &str, before: &str) -> bool {
    // A part of a longer run (a USB id, a time) is none.
    if before.ends_with(|c: char| c.is_alphanumeric() || c == '_' || c == ':') {
        return false;
    }
    x.parse::<std::net::Ipv6Addr>().is_ok_and(|ip| !ip.is_loopback() && !ip.is_unspecified())
}

/// Whether a long run looks made up by a machine: letters and digits, changing often
/// (`Kp7X2mQ9…`, `1A2B3C4D5E6F`), unlike `thermaltake2077`.
fn is_a_key(x: &str, _: &str) -> bool {
    let digits = x.bytes().filter(u8::is_ascii_digit).count();
    let changes = x.as_bytes().windows(2).filter(|w| w[0].is_ascii_digit() != w[1].is_ascii_digit()).count();
    let upper = x.bytes().filter(u8::is_ascii_uppercase).count();
    let cases = x.as_bytes().windows(2).filter(|w| w[0].is_ascii_lowercase() && w[1].is_ascii_uppercase()).count();
    let lower = x.bytes().any(|b| b.is_ascii_lowercase());
    (digits >= 2 && digits < x.len() && (changes >= 3 || x.len() >= 20 || (!lower && digits >= 4)))
        || (x.len() >= 20 && upper > 0 && cases >= 5)
        || (x.len() >= 32 && x.bytes().all(|b| b.is_ascii_hexdigit()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pass(text: &str) -> String {
        Masks::default().second_pass(text)
    }

    #[test]
    fn what_looks_private_is_hidden() {
        for (text, want) in [
            ("write to anna.kurz+pc@example.co.uk please", "write to [e-mail 1] please"),
            ("peer 192.168.1.23:7733 left", "peer [address 1]:7733 left"),
            ("peer 192.168.1.23 and 192.168.1.24, again 192.168.1.23", "peer [address 1] and [address 2], again [address 1]"),
            ("from fe80::1c2a:3bff:fe4d:5e6f%eth0", "from [address 1]%eth0"),
            ("at [2001:db8::17]:80", "at [[address 1]]:80"),
            ("master AA:BB:CC:0d:11:22 heard", "master [address 1] heard"),
            ("mac 00-1A-2B-3C-4D-5E", "mac [address 1]"),
            ("http://wled-kitchen.local/json", "http://[address 1]/json"),
            ("on annas-pc.tail1234.ts.net", "on [address 1]"),
            ("corsair_lighting_node:1b1c:0c10:0A1B2C3D: failed", "corsair_lighting_node:1b1c:0c10:[serial 1]: failed"),
            ("wled:a4cf12b7e3d0 is gone", "wled:[serial 1] is gone"),
            (r"\\?\hid#vid_0951&pid_1717#7&2ab#{guid}", r"\\?\hid#vid_0951&pid_1717#[serial 1]#{guid}"),
            ("opened; serial number 12345678; read", "opened; serial number [serial 1]; read"),
            ("serial A00X-19, at port 3", "serial [serial 1], at port 3"),
            ("account S-1-5-21-1004336348-1177238915-682003330-1001", "account [serial 1]"),
            ("{0.0.1.00000000}.{3F2504E0-4F89-41D3-9A0C-0305E82C3301}", "{0.0.1.00000000}.{[serial 1]}"),
            ("steam 76561198012345678", "steam [serial 1]"),
            ("SecretGame.exe (process 12) runs", "[program 1].exe (process 12) runs"),
            ("wireview/1A2B3C4D5E6F is there", "wireview/[serial 1] is there"),
            ("GET /api/v1/Kp7X2mQ9rT4vW8yZ failed", "GET /api/v1/[serial 1] failed"),
            ("GET https://me:pw@api.example.com/x?key=abc", "GET https://api.example.com/x?…"),
            // (Made-up tokens, in pieces so that no scanner takes them for real ones.)
            (concat!("token gh", "p_Aa1Bb2Cc3Dd4Ee5Ff6Gg7Hh8Ii9Jj0Kk1Ll2 refused"), "token [secret] refused"),
            (concat!("github", "_pat_11ABCDEFG0abcdefghij_klmnopqrstuvwxyz0123456789 set"), "[secret] set"),
        ] {
            assert_eq!(pass(text), want);
        }
    }

    #[test]
    fn what_says_nothing_about_anybody_stays() {
        for text in [
            "control website: http://127.0.0.1:7733/",
            "listening on 0.0.0.0:7733 and [::1]:7733",
            "driver version 32.0.15.6094, firmware 1.2.3.4",
            "2026-12-24T10:11:12.123456Z  INFO candela::gpu: GPU gpu:pci-1-0-0: the change is kept",
            "asus_aura_usb:0b05:19af:usb-0000:00:14.0-4.2:1.1 write timed out after 1000 ms",
            "superio/0290 nct6799d on 0000:01:00.0, 1b1c:0c10",
            "iCUE.exe runs beside candela.exe",
            "candela_drivers::lianli_uni_hub_slinf frame 1234567890123",
            "sensor:lpc/nct6798d/temperature/0 at 71.5 °C",
            "/api/devices/x and /dev/hidraw3 and /sys/class/hwmon/hwmon3/pwm1",
            "[user]::devices::worker and [user]::alerts::offered",
            r"C:\Windows\System32\drivers\x.sys can't be read",
        ] {
            assert_eq!(pass(text), text);
        }
    }

    #[test]
    fn known_values_are_hidden_wherever_they_are() {
        let mut m = Masks::default();
        m.know(Kind::User, "Anna");
        m.know(Kind::Computer, "TOWER");
        m.know(Kind::Secret, "hunter2!");
        m.know(Kind::Name, "Anna's lamp");
        m.know(Kind::Name, "CPU");
        assert_eq!(
            m.second_pass("anna on Tower: xhunter2!x, Anna's lamp and Annabelle, CPU 45 °C, towers"),
            "[user] on [computer]: x[secret]x, [name 1] and Annabelle, CPU 45 °C, towers"
        );
        let mut m = Masks::default();
        m.know_user("Anna Kurz");
        assert_eq!(m.second_pass("Anna Kurz, anna%20kurz, ANNA-PC, Kurzweil"), "[user], [user], [user]-PC, Kurzweil");
        let mut m = Masks::default();
        m.know(Kind::Name, "Anna's lamp");
        // A value hidden in one section is hidden in the next, by the same number.
        assert_eq!(m.hide(Kind::Name, "Anna's lamp"), "[name 1]");
        assert_eq!(m.second_pass("[user] [name 1]"), "[user] [name 1]");
        // An account whose name is a word of the report's own.
        let mut m = Masks::default();
        m.know(Kind::User, "code");
        assert_eq!(m.second_pass("pairing_code: x, by code, exit codes"), "pairing_code: x, by [user], exit codes");
        // One called like Candela: only where it is the account.
        let mut m = Masks::default();
        m.know(Kind::User, "candela");
        m.know(Kind::Computer, "Candela-PC");
        assert_eq!(
            m.second_pass(r"candela::devices: Candela runs on candela-pc, C:\Users\candela\x.txt, \Users\candela\y"),
            r"candela::devices: Candela runs on [computer], [path 1], \Users\[user]\y"
        );
    }

    /// A name of two or three letters, and one in an address (`Lenas%20Abend`).
    #[test]
    fn short_names_and_names_in_addresses_are_hidden() {
        let mut m = Masks::default();
        for name in ["Mia", "Jo", "Lenas Abend", "Küche & Bad", "LED", "12"] {
            m.know(Kind::Name, name);
        }
        assert_eq!(
            m.second_pass("Mia: MIA doesn't answer, Miami and Job, jo; LED 12"),
            "[name 1]: [name 1] doesn't answer, Miami and Job, [name 2]; LED 12"
        );
        assert_eq!(
            m.second_pass("refused /api/profiles/Lenas%20Abend/activate, k%C3%BCche%20%26%20bad, 100 % and 5%x"),
            "refused /api/profiles/[name 3]/activate, [name 4], 100 % and 5%x"
        );
    }

    #[test]
    fn what_an_id_says_of_somebody_is_hidden() {
        for (text, want) in [
            ("openrgb:lenas-pc:6742:lenas-tastatur is gone", "openrgb:[address 1]:6742:[name 1] is gone"),
            ("openrgb:127.0.0.1:6742:lenas-tastatur is gone", "openrgb:127.0.0.1:6742:[name 1] is gone"),
            ("wled:lenas-regal: timeout", "wled:[serial 1]: timeout"),
            ("yeelight:15243f, net-hue-001788fffe", "yeelight:[serial 1], net-hue-[serial 2]"),
            ("sensor:calc/lenas_delta follows calc.lenas_delta", "sensor:calc/[name 1] follows calc.[name 1]"),
        ] {
            assert_eq!(pass(text), want);
        }
    }

    #[test]
    fn paths_show_only_in_known_folders() {
        let mut m = Masks::default();
        m.know_folder(Path::new(r"C:\Users\Anna\AppData\Roaming\candela"), "settings folder");
        for (text, want) in [
            (r"reading C:\Users\Anna\AppData\Roaming\candela\config.json: denied", "reading [settings folder]/config.json: denied"),
            (r#"quoted "C:\\Users\\Anna\\AppData\\Roaming\\candela\\x.json""#, r#"quoted "[settings folder]/x.json""#),
            (r"C:\Users\Anna\AppData\Roaming\candela\devices\annas-lamp.json: denied", "[settings folder]/devices/[name 1]: denied"),
            (r"C:\Users\Anna\AppData\Roaming\candela2\x.json", "[path 1]"),
            (r"adapter D:\My Games\Some Game\run it.exe saved", "adapter [path 2] saved"),
            ("history: /home/anna/my data (3 files, 0 kB)", "history: [path 3] (3 files, 0 kB)"),
            (r"from C:\Users\Anna Kurz\a and D:\b c, then", ""),
            (r"\\nas\share\film.mkv", "[path 6]"),
            ("/home/anna/notes.txt: gone, /home/anna/notes.txt", "[path 7]: gone, [path 7]"),
            ("(/mnt/disk/x.log)", "([path 8])"),
        ] {
            let got = m.second_pass(text);
            assert!(!got.to_lowercase().contains("anna") && !got.contains("Game"), "{got}");
            if !text.contains(" and D:") {
                assert_eq!(got, want);
            }
        }
    }
}
