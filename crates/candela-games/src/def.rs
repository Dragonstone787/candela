//! Adapter definitions: parsing and checking the JSON of one adapter file.
//!
//! Every problem is reported as one message that names the field (`events[2].on`)
//! and says what is expected, so it can be shown as is on the adapters page.

use crate::json::{self, check_pointer};
use regex::{Regex, RegexBuilder};
use serde_json::{Map, Value};
use std::borrow::Cow;
use std::collections::{BTreeMap, HashSet};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

/// Ids that name fixed HTTP routes under `/api/adapters/`, so an adapter with one of
/// them could never be fetched or edited through the API.
pub(crate) const ROUTE_IDS: &[&str] = &["templates", "reload"];

/// Ids and names of the built-in integrations; user adapters cannot use these ids.
pub(crate) const BUILTIN: &[(&str, &str)] = &[("wt", "War Thunder")];

/// The first parts of signal names that other sources publish (`cpu.temp`,
/// `aio.coolant_temp`, `audio.level`), with what publishes them. An adapter's
/// signals and events start with its id, so an adapter with one of these ids
/// would mix its values with theirs.
pub(crate) const RESERVED: &[(&str, &str)] = &[
    ("cpu", "the processor's sensor values (cpu.temp, cpu.load)"),
    ("gpu", "the graphics card's sensor values (gpu.temp, gpu.load)"),
    ("mem", "the memory's sensor values (mem.load)"),
    ("disk", "the drives' sensor values (disk.temp)"),
    ("net", "the network's sensor values (net.down)"),
    ("battery", "the wireless devices' batteries (battery.lowest)"),
    ("wireview", "the WireView Pro II's readings (wireview.power)"),
    ("aio", "AIO coolers' readings (aio.coolant_temp)"),
    ("sensor", "every hardware monitor reading (sensor:<id>)"),
    ("audio", "the sound signals (audio.level, audio.beat)"),
    ("media", "the media player's signals (media.playing)"),
    ("agents", "the coding agents' signals (agents.waiting)"),
    ("candela", "Candela's own values"),
];

/// The address UDP adapters listen on when `bind` names only a port: this PC.
const DEFAULT_UDP_HOST: std::net::Ipv4Addr = std::net::Ipv4Addr::LOCALHOST;
/// The largest UDP datagram (IPv4).
pub(crate) const MAX_DATAGRAM: usize = 65_507;

/// Default for `stale_ms`.
const DEFAULT_STALE_MS: u64 = 5000;
/// Default for `interval_ms` (`http_poll`).
const DEFAULT_INTERVAL_MS: u64 = 250;
/// Default for `timeout_ms` (`http_poll`).
const DEFAULT_TIMEOUT_MS: u64 = 1000;
/// Largest compiled size of one user regular expression.
const REGEX_SIZE_LIMIT: usize = 1 << 20;
/// Most regular expressions one adapter may have: the `pattern`s of `match` rules
/// and the `matches` of conditions together.
pub(crate) const MAX_REGEXES: usize = 64;
/// Longest regular expression, in characters.
pub(crate) const MAX_PATTERN: usize = 1000;
/// What one adapter's regular expressions may take in memory together, compiled
/// and in the caches their searches build: each gets an equal share, at most
/// [`REGEX_SIZE_LIMIT`]. Without it a definition of 31 KB (512 rules matching
/// `\w{20}`, about 1.1 MB compiled each) made the service allocate 578 MB.
pub(crate) const REGEX_BUDGET: usize = 8 << 20;

/// What each of one adapter's regular expressions may take (see [`REGEX_BUDGET`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RegexShare {
    /// How many the adapter has.
    count: usize,
    /// The compiled size and the search cache each may take, in bytes.
    limit: usize,
}

impl RegexShare {
    /// The share of each of `count` regular expressions.
    pub(crate) fn of(count: usize) -> Self {
        Self {
            count,
            limit: (REGEX_BUDGET / count.max(1)).min(REGEX_SIZE_LIMIT),
        }
    }
}

/// How many regular expressions `signals`, `events` and `patterns` hold, counted
/// before they are checked (a value that is no regular expression's place isn't
/// counted).
fn count_regexes(signals: Option<&Value>, events: Option<&Value>, patterns: Option<&Value>) -> usize {
    fn items(v: Option<&Value>) -> &[Value] {
        v.and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default()
    }
    let text = |v: Option<&Value>| usize::from(v.is_some_and(Value::is_string));
    let when = |item: &Value| text(item.get("when").and_then(|w| w.get("matches")));
    let in_signals: usize = items(signals).iter().map(when).sum();
    let in_events: usize = items(events).iter().map(|e| text(e.get("pattern")) + when(e)).sum();
    let in_patterns: usize = items(patterns).iter().map(|p| text(p.get("pattern"))).sum();
    in_signals + in_events + in_patterns
}

/// The share each regular expression of `signals`, `events` and `patterns` gets, or
/// why there are too many of them.
fn regex_share(signals: Option<&Value>, events: Option<&Value>, patterns: Option<&Value>) -> Result<RegexShare, String> {
    let count = count_regexes(signals, events, patterns);
    if count > MAX_REGEXES {
        return Err(format!(
            "at most {MAX_REGEXES} regular expressions (`pattern` and `matches`) per adapter; this one has {count}"
        ));
    }
    Ok(RegexShare::of(count))
}

const TOP_KEYS: &[&str] = &[
    "id",
    "name",
    "description",
    "type",
    "enabled",
    "process",
    "steam_app",
    "in_match",
    "detail",
    "stale_ms",
    "signals",
    "events",
    "url",
    "urls",
    "interval_ms",
    "timeout_ms",
    "token",
    "bind",
    "command",
    "cwd",
    "env",
    "path",
    "layout",
    "length",
    "magic",
    "packets",
    "map",
    "maps",
    "patterns",
    "keep",
    "connect",
    "decode",
    "select",
    "divide",
];
const LAYOUT_KEYS: &[&str] = &["name", "offset", "type", "bit", "scale", "description", "unit", "range"];
const MAGIC_KEYS: &[&str] = &["offset", "hex"];
/// The `type` values, for messages.
const TYPES: &str = "\"http_poll\", \"http_push\", \"udp_json\", \"udp_binary\", \"shared_memory\", \"tcp_json\", \"pipboy\", \"file\" or \"script\"";
pub(crate) const PATTERN_KEYS: &[&str] = &["name", "pattern"];
const SIGNAL_KEYS: &[&str] = &[
    "name",
    "path",
    "scale",
    "offset",
    "description",
    "unit",
    "range",
    "when",
];
const EVENT_KEYS: &[&str] = &[
    "name",
    "path",
    "on",
    "threshold",
    "pattern",
    "cooldown_ms",
    "scale",
    "description",
    "when",
    "key",
    "value",
    "meaning",
];
const WHEN_KEYS: &[&str] = &["path", "equals", "equals_path", "matches", "not"];

/// The adapter types.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    HttpPoll,
    HttpPush,
    UdpJson,
    UdpBinary,
    SharedMemory,
    TcpJson,
    Pipboy,
    File,
    Script,
}

impl Kind {
    /// The `type` value.
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Kind::HttpPoll => "http_poll",
            Kind::HttpPush => "http_push",
            Kind::UdpJson => "udp_json",
            Kind::UdpBinary => "udp_binary",
            Kind::SharedMemory => "shared_memory",
            Kind::TcpJson => "tcp_json",
            Kind::Pipboy => "pipboy",
            Kind::File => "file",
            Kind::Script => "script",
        }
    }

    pub(crate) fn parse(s: &str) -> Option<Kind> {
        Some(match s {
            "http_poll" => Kind::HttpPoll,
            "http_push" => Kind::HttpPush,
            "udp_json" => Kind::UdpJson,
            "udp_binary" => Kind::UdpBinary,
            "shared_memory" => Kind::SharedMemory,
            "tcp_json" => Kind::TcpJson,
            "pipboy" => Kind::Pipboy,
            "file" => Kind::File,
            "script" => Kind::Script,
            _ => return None,
        })
    }

    /// Whether the program behind the adapter sends values and events itself
    /// (the line protocol), so rules may only describe them.
    fn speaks_line_protocol(self) -> bool {
        matches!(self, Kind::UdpJson | Kind::Script)
    }
}

/// A checked adapter definition.
#[derive(Debug)]
pub(crate) struct AdapterDef {
    pub id: String,
    pub name: String,
    pub kind: Kind,
    pub enabled: bool,
    /// Only active while this process runs.
    pub process: Option<String>,
    /// Push, UDP and script adapters count as not running after this long without data.
    pub stale: Duration,
    pub rules: Rules,
    pub transport: Transport,
}

/// How documents become signals, events and status.
#[derive(Debug, Default)]
pub(crate) struct Rules {
    pub signals: Vec<SignalRule>,
    pub events: Vec<EventRule>,
    /// Pointer to the "in a match" flag.
    pub in_match: Option<String>,
    /// Pointer to the status text.
    pub detail: Option<String>,
    /// Each document is a record of its own (a line of a log file), not the
    /// latest state: see [`crate::rules`].
    pub records: bool,
    /// `decode`, `select` and `divide`, applied to each document first.
    pub prepare: crate::prepare::Prepare,
}

/// Where an adapter's data comes from.
#[derive(Debug)]
pub(crate) enum Transport {
    HttpPoll {
        urls: Urls,
        interval: Duration,
        timeout: Duration,
    },
    HttpPush {
        token: Option<String>,
    },
    UdpJson {
        bind: SocketAddr,
    },
    UdpBinary {
        bind: SocketAddr,
        /// The kinds of datagram read (one for `layout`); others are ignored.
        packets: Vec<crate::binary::Packet>,
    },
    TcpJson {
        /// The game's address: it sends its data on a connection Candela makes.
        connect: SocketAddr,
    },
    /// Memory the game shares with other programs under a name.
    SharedMemory {
        /// Each piece of memory by its name, and what is read from it. All of them
        /// together make one document.
        maps: Vec<(String, crate::binary::Packet)>,
        interval: Duration,
    },
    /// Fallout 4, as its companion app on a phone would ask it.
    Pipboy {
        connect: SocketAddr,
    },
    File {
        /// The files to follow as written (`%VAR%`, `~` and a `*` in the file
        /// name are resolved when one is opened); the newest there is counts.
        paths: Vec<String>,
        /// How lines that aren't JSON are read.
        lines: LineRules,
        /// The game on Steam, for `%GAME%` in a path.
        steam_app: Option<u32>,
    },
    Script(ScriptSpec),
}

/// `patterns` and `keep` of a file adapter: how a line of text becomes values.
#[derive(Clone, Debug, Default)]
pub(crate) struct LineRules {
    /// Tried in this order, each with its name; the first that fits a line reads it.
    pub patterns: Vec<(String, Regex)>,
    /// Values (names of groups) that later lines have too, until one says otherwise.
    pub keep: Vec<String>,
}

/// One value in a binary datagram.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Field {
    /// Without the adapter's prefix; also the field's name in the document the
    /// rules see (`/rpm`).
    pub name: String,
    pub offset: usize,
    pub ty: FieldType,
    /// Only this bit of the number (0: the lowest), as 0 or 1.
    pub bit: Option<u32>,
    pub scale: f64,
}

impl Field {
    /// The value in `data`, its offset counted from `base`, times its scale. `None`
    /// when the datagram is too short for it, or it isn't a finite number.
    pub(crate) fn read(&self, data: &[u8], base: usize) -> Option<f64> {
        let at = base.checked_add(self.offset)?;
        let v = match self.bit {
            Some(bit) => f64::from(self.ty.read_bit(data, at, bit)?),
            None => self.ty.read(data, at)?,
        };
        Some(v * self.scale).filter(|v| v.is_finite())
    }
}

/// Bytes a datagram must hold at `offset`, or it is ignored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Magic {
    pub offset: usize,
    pub bytes: Vec<u8>,
}

impl Magic {
    pub(crate) fn matches(&self, data: &[u8]) -> bool {
        data.get(self.offset..self.offset + self.bytes.len()) == Some(&self.bytes[..])
    }
}

/// How a binary value is stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FieldType {
    kind: NumKind,
    bytes: usize,
    little: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NumKind {
    Unsigned,
    Signed,
    Float,
}

/// Every `type` of a layout field.
const FIELD_TYPES: &[(&str, FieldType)] = {
    const fn t(kind: NumKind, bytes: usize, little: bool) -> FieldType {
        FieldType { kind, bytes, little }
    }
    use NumKind::{Float, Signed, Unsigned};
    &[
        ("u8", t(Unsigned, 1, true)),
        ("i8", t(Signed, 1, true)),
        ("u16le", t(Unsigned, 2, true)),
        ("i16le", t(Signed, 2, true)),
        ("u32le", t(Unsigned, 4, true)),
        ("i32le", t(Signed, 4, true)),
        ("u64le", t(Unsigned, 8, true)),
        ("i64le", t(Signed, 8, true)),
        ("f32le", t(Float, 4, true)),
        ("f64le", t(Float, 8, true)),
        ("u16be", t(Unsigned, 2, false)),
        ("i16be", t(Signed, 2, false)),
        ("u32be", t(Unsigned, 4, false)),
        ("i32be", t(Signed, 4, false)),
        ("u64be", t(Unsigned, 8, false)),
        ("i64be", t(Signed, 8, false)),
        ("f32be", t(Float, 4, false)),
        ("f64be", t(Float, 8, false)),
    ]
};

/// The layout type called `name` (`u8`, `f32le`, ...).
pub(crate) fn field_type(name: &str) -> Option<FieldType> {
    FIELD_TYPES.iter().find(|(n, _)| n.eq_ignore_ascii_case(name.trim())).map(|(_, t)| *t)
}

impl FieldType {
    /// Its size in bytes.
    pub(crate) fn size(self) -> usize {
        self.bytes
    }

    /// Whether it holds floating-point numbers.
    pub(crate) fn is_float(self) -> bool {
        self.kind == NumKind::Float
    }

    /// The stored bytes at `offset` of `data` as one number, if the datagram is long
    /// enough.
    fn read_bits(self, data: &[u8], offset: usize) -> Option<u64> {
        let raw = data.get(offset..offset.checked_add(self.bytes)?)?;
        let mut buf = [0u8; 8];
        if self.little {
            buf[..self.bytes].copy_from_slice(raw);
        } else {
            for (i, b) in raw.iter().rev().enumerate() {
                buf[i] = *b;
            }
        }
        Some(u64::from_le_bytes(buf))
    }

    /// Bit `bit` (0: the lowest) of the number at `offset`: 0 or 1.
    fn read_bit(self, data: &[u8], offset: usize, bit: u32) -> Option<u8> {
        Some(u8::from(self.read_bits(data, offset)?.checked_shr(bit)? & 1 == 1))
    }

    /// The value at `offset` of `data`, if the datagram is long enough and it is a
    /// finite number.
    pub(crate) fn read(self, data: &[u8], offset: usize) -> Option<f64> {
        let bits = self.read_bits(data, offset)?;
        let v = match (self.kind, self.bytes) {
            (NumKind::Float, 4) => f64::from(f32::from_bits(bits as u32)),
            (NumKind::Float, _) => f64::from_bits(bits),
            (NumKind::Unsigned, _) => bits as f64,
            (NumKind::Signed, n) => {
                // Sign-extend from n bytes.
                let shift = 64 - 8 * n as u32;
                (((bits << shift) as i64) >> shift) as f64
            }
        };
        v.is_finite().then_some(v)
    }
}

/// The address(es) an `http_poll` adapter reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Urls {
    /// `url`: the document is the response.
    One(String),
    /// `urls`: the document is `{name: response, ...}`.
    Named(Vec<(String, String)>),
}

/// The program a `script` adapter runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ScriptSpec {
    /// Program and arguments.
    pub command: Vec<String>,
    /// Working directory; relative paths are relative to the adapters folder.
    pub cwd: Option<PathBuf>,
    /// Extra environment variables.
    pub env: BTreeMap<String, String>,
}

/// Maps a value in each document to a signal.
#[derive(Debug)]
pub(crate) struct SignalRule {
    /// Full name, with the adapter's prefix.
    pub name: String,
    /// `None` only describes a signal the program sends itself.
    pub path: Option<String>,
    pub scale: f64,
    pub offset: f64,
    pub description: String,
    pub unit: String,
    pub range: [f32; 2],
    pub when: Option<Condition>,
}

/// Fires an event when a value in the documents changes in some way.
#[derive(Debug)]
pub(crate) struct EventRule {
    /// Full name, with the adapter's prefix.
    pub name: String,
    /// `None` (with `on`) only describes an event the program sends itself.
    pub path: Option<String>,
    pub on: Option<Trigger>,
    pub cooldown: Duration,
    pub scale: f64,
    pub description: String,
    pub when: Option<Condition>,
    /// The rule starts over (sets a new baseline) when the value here changes.
    pub key: Option<String>,
    /// Where a `match` event's value is.
    pub value: Option<String>,
    /// What it means for the lights, as the adapter says (one of
    /// [`candela_core::game::MEANINGS`]).
    pub meaning: Option<String>,
}

/// What an event rule reacts to.
#[derive(Debug)]
pub(crate) enum Trigger {
    Increase,
    Decrease,
    Above(f64),
    Below(f64),
    Change,
    Match(Regex),
}

/// A rule only looks at documents for which this holds.
#[derive(Debug)]
pub(crate) struct Condition {
    pub path: String,
    pub test: Test,
    /// Inverts the test.
    pub negate: bool,
}

/// The test a [`Condition`] applies to the value at its path.
#[derive(Debug)]
pub(crate) enum Test {
    /// True, a non-zero number or a non-empty string, array or object.
    Truthy,
    /// Equal to this JSON value (numbers by value).
    Equals(Value),
    /// Equal to the value at this other pointer.
    EqualsPath(String),
    /// A string (or number) matching this regular expression.
    Matches(Regex),
}

impl Condition {
    /// Whether the condition holds for `doc`.
    pub(crate) fn holds(&self, doc: &Value) -> bool {
        let v = doc.pointer(&self.path);
        let result = match &self.test {
            Test::Truthy => json::truthy(v),
            Test::Equals(x) => v.is_some_and(|v| json::same(v, x)),
            Test::EqualsPath(p) => match (v, doc.pointer(p)) {
                (Some(a), Some(b)) => json::same(a, b),
                _ => false,
            },
            Test::Matches(re) => v.and_then(match_text).is_some_and(|s| re.is_match(&s)),
        };
        result != self.negate
    }
}

/// The text a regular expression is matched against: strings in full, numbers
/// and booleans as text.
pub(crate) fn match_text(v: &Value) -> Option<Cow<'_, str>> {
    match v {
        Value::String(s) => Some(Cow::Borrowed(s.as_str())),
        Value::Number(_) | Value::Bool(_) => json::text(v).map(Cow::Owned),
        _ => None,
    }
}

/// Checks an adapter id: 1 to 64 lowercase letters, digits and `_`.
pub(crate) fn check_id(id: &str) -> Result<(), String> {
    let ok = (1..=64).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
    if ok {
        Ok(())
    } else {
        Err(format!(
            "`{id}` is not a valid id: use 1 to 64 lowercase letters, digits and `_`"
        ))
    }
}

/// The full name of an adapter signal or event: `<id>.<name>`, unless `name`
/// already has that prefix.
pub(crate) fn full_name(id: &str, name: &str) -> String {
    match name.strip_prefix(id) {
        Some(rest) if rest.starts_with('.') => name.to_string(),
        _ => format!("{id}.{name}"),
    }
}

/// Checks a signal or event name: 1 to 64 letters, digits, `_`, `-` and `.`,
/// not starting or ending with `.` and without `..`.
pub(crate) fn check_name(name: &str) -> Result<(), String> {
    let ok = (1..=64).contains(&name.chars().count())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
        && !name.starts_with('.')
        && !name.ends_with('.')
        && !name.contains("..");
    if ok {
        Ok(())
    } else {
        Err(format!(
            "`{name}` is not a valid name: use 1 to 64 letters, digits, `_`, `-` and `.` (not at the start or end)"
        ))
    }
}

/// Parses and checks one adapter definition. `default_id` (the file name) is used
/// when the definition has no `id`.
pub(crate) fn parse(def: &Value, default_id: Option<&str>) -> Result<AdapterDef, String> {
    let obj = def
        .as_object()
        .ok_or("an adapter definition must be a JSON object")?;
    check_keys(obj, TOP_KEYS, "")?;
    let kind = match obj.get("type") {
        None | Some(Value::Null) => {
            return Err(format!("`type` is missing: use {TYPES}"));
        }
        Some(Value::String(t)) => Kind::parse(t).ok_or_else(|| format!("`type`: unknown type `{t}`; use {TYPES}"))?,
        Some(_) => {
            return Err(format!("`type` must be a string: {TYPES}"));
        }
    };
    let id = match opt_str(obj, "id", "")? {
        Some(id) => {
            check_id(id).map_err(|e| format!("`id`: {e}"))?;
            id.to_string()
        }
        None => match default_id {
            Some(d) => {
                check_id(d).map_err(|e| {
                    format!("there is no `id`, and the file name cannot be used instead: {e}")
                })?;
                d.to_string()
            }
            None => {
                return Err(
                    "`id` is missing: use 1 to 64 lowercase letters, digits and `_`, such as \"cs2\""
                        .into(),
                );
            }
        },
    };
    if id == "lol" {
        return Err(
            "League of Legends isn't supported by Candela any more; this adapter can be removed"
                .into(),
        );
    }
    if let Some((_, name)) = BUILTIN.iter().find(|(b, _)| *b == id) {
        return Err(format!(
            "`id`: `{id}` is used by the built-in {name} integration; choose another id"
        ));
    }
    if ROUTE_IDS.contains(&id.as_str()) {
        return Err(format!(
            "`id`: `{id}` is reserved (it names an API route); choose another id"
        ));
    }
    if let Some((_, what)) = RESERVED.iter().find(|(r, _)| *r == id) {
        return Err(format!(
            "`id`: `{id}` is reserved: {what} use names that start with `{id}.`, and an \
             adapter's signals and events start with its id; change `id` in the file to another \
             name, such as `my_{id}`, and choose the signals (`my_{id}.…`) again in the lights and \
             alerts that use them"
        ));
    }
    let name = match opt_str(obj, "name", "")? {
        Some(n) if n.trim().chars().count() > 100 => {
            return Err("`name` is too long: use at most 100 characters".into());
        }
        Some(n) if !n.trim().is_empty() => n.trim().to_string(),
        _ => id.clone(),
    };
    opt_str(obj, "description", "")?;
    let enabled = opt_bool(obj, "enabled", "")?.unwrap_or(true);
    let process = match opt_str(obj, "process", "")? {
        None => None,
        Some(p) if p.trim().is_empty() => None,
        Some(p) if p.contains(['/', '\\']) => {
            return Err(format!(
                "`process`: `{p}` looks like a path; use just the program's file name, such as \"cs2.exe\""
            ));
        }
        Some(p) if p.chars().count() > 260 => {
            return Err("`process` is too long".into());
        }
        Some(p) => Some(p.trim().to_string()),
    };
    // For the games page (the game's icon from its Steam install), and `%GAME%`.
    let steam_app = opt_int(obj, "steam_app", "", 1, u64::from(u32::MAX), "a Steam app id")?.map(|n| n as u32);
    let stale_ms =
        opt_int(obj, "stale_ms", "", 100, 86_400_000, "milliseconds")?.unwrap_or(DEFAULT_STALE_MS);

    // Counted (and capped) before any is compiled.
    let share = regex_share(obj.get("signals"), obj.get("events"), obj.get("patterns"))?;
    if kind != Kind::File
        && let Some(key) = ["patterns", "keep"].into_iter().find(|k| obj.get(*k).is_some_and(|v| !v.is_null()))
    {
        return Err(format!("`{key}` is only for adapters of type \"file\""));
    }
    let transport = match kind {
        Kind::HttpPoll => parse_http_poll(obj)?,
        Kind::HttpPush => {
            let token = match opt_str(obj, "token", "")? {
                None => None,
                Some("") => {
                    return Err(
                        "`token` is empty: give a token, or leave the field out and Candela makes one"
                            .into(),
                    );
                }
                Some(t) if t.chars().count() > 256 => {
                    return Err("`token` is too long: use at most 256 characters".into());
                }
                Some(t) if t.chars().any(|c| c.is_whitespace() || c.is_control()) => {
                    return Err("`token` must not contain spaces or control characters".into());
                }
                Some(t) => Some(t.to_string()),
            };
            Transport::HttpPush { token }
        }
        Kind::UdpJson => Transport::UdpJson {
            bind: parse_bind(obj)?,
        },
        Kind::UdpBinary => parse_udp_binary(obj)?,
        Kind::SharedMemory => parse_shared_memory(obj)?,
        Kind::TcpJson => Transport::TcpJson {
            connect: parse_connect(obj)?,
        },
        Kind::Pipboy => Transport::Pipboy {
            connect: match obj.get("connect") {
                None | Some(Value::Null) => SocketAddr::from((DEFAULT_UDP_HOST, crate::pipboy::PORT)),
                Some(_) => parse_connect(obj)?,
            },
        },
        Kind::File => Transport::File {
            paths: parse_file_paths(obj)?,
            lines: parse_line_rules(obj, share)?,
            steam_app,
        },
        Kind::Script => Transport::Script(parse_script(obj)?),
    };
    let url_names: Option<Vec<String>> = match &transport {
        Transport::HttpPoll {
            urls: Urls::Named(list),
            ..
        } => Some(list.iter().map(|(n, _)| n.clone()).collect()),
        _ => None,
    };
    let prepare = crate::prepare::parse(obj)?;
    // Pointers may also start with the names `select` and `divide` add.
    let url_names = url_names.map(|mut names| {
        names.extend(prepare.names());
        names
    });
    let pointers = PointerCheck {
        url_names: url_names.as_deref(),
    };

    let in_match = opt_pointer(obj, "in_match", "", &pointers)?;
    let detail = opt_pointer(obj, "detail", "", &pointers)?;
    let mut signals = parse_signals(obj.get("signals"), &id, kind, &pointers, share)?;
    match &transport {
        Transport::UdpBinary { packets, .. } => {
            signals = crate::binary::signals(obj, "packets", &packets.iter().collect::<Vec<_>>(), &id, signals)?;
        }
        Transport::SharedMemory { maps, .. } => {
            signals = crate::binary::signals(obj, "maps", &maps.iter().map(|(_, p)| p).collect::<Vec<_>>(), &id, signals)?;
        }
        _ => {}
    }
    // Datagrams of several kinds, and the messages of a stream, are records.
    let records = match &transport {
        Transport::File { .. } | Transport::TcpJson { .. } => true,
        Transport::UdpBinary { packets, .. } => packets.iter().any(|p| p.name.is_some()),
        _ => false,
    };
    let events = parse_events(obj.get("events"), &id, kind, &pointers, share)?;
    Ok(AdapterDef {
        id,
        name,
        kind,
        enabled,
        process,
        stale: Duration::from_millis(stale_ms),
        rules: Rules {
            signals,
            events,
            in_match,
            detail,
            records,
            prepare,
        },
        transport,
    })
}

/// `bind` of UDP adapters: `"127.0.0.1:4123"`, or just a port (`4123` or
/// `"4123"`), which listens on this PC only. Other computers can only send when
/// the address says so (`"0.0.0.0:4123"`).
fn parse_bind(obj: &Map<String, Value>) -> Result<SocketAddr, String> {
    let example = "such as \"127.0.0.1:4123\", or just the port (4123) to listen on this PC only";
    let port_only = |port: Option<u64>| -> Result<SocketAddr, String> {
        match port {
            Some(p @ 1..=65535) => Ok(SocketAddr::from((DEFAULT_UDP_HOST, p as u16))),
            _ => Err("`bind`: choose a port from 1 to 65535".into()),
        }
    };
    let addr = match obj.get("bind") {
        None | Some(Value::Null) => return Err(format!("`bind` is missing: the port to listen on, {example}")),
        Some(Value::Number(n)) => port_only(n.as_u64())?,
        Some(Value::String(text)) => {
            let t = text.trim();
            if !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit()) {
                port_only(t.parse().ok())?
            } else {
                t.parse().map_err(|_| {
                    format!("`bind`: `{text}` is not an address and port {example} (use a numeric IP address)")
                })?
            }
        }
        Some(_) => return Err(format!("`bind` must be a port or an address and port, {example}")),
    };
    if addr.port() == 0 {
        return Err("`bind`: choose a port from 1 to 65535".into());
    }
    Ok(addr)
}

/// `path` of a file adapter: the file to follow, or a list of files of which the
/// newest is followed.
fn parse_file_paths(obj: &Map<String, Value>) -> Result<Vec<String>, String> {
    let example = "such as \"%USERPROFILE%\\\\Saved Games\\\\Frontier Developments\\\\Elite Dangerous\\\\Journal.*.log\"";
    match obj.get("path") {
        None | Some(Value::Null) => Err(format!("`path` is missing: the file to follow, {example}")),
        Some(Value::String(p)) => Ok(vec![check_file_path(p, "path", example)?]),
        Some(Value::Array(list)) if !list.is_empty() && list.len() <= 8 => list
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let field = format!("path[{i}]");
                check_file_path(p.as_str().ok_or_else(|| format!("`{field}` must be a string, {example}"))?, &field, example)
            })
            .collect(),
        Some(Value::Array(_)) => Err("`path` must list 1 to 8 files".into()),
        Some(_) => Err(format!("`path` must be a string, {example}, or a list of them")),
    }
}

/// One file to follow, with `%VAR%` (environment variables), `~` (the home folder)
/// and `*` or `?` in the file name allowed.
fn check_file_path(path: &str, field: &str, example: &str) -> Result<String, String> {
    let p = path.trim();
    if p.is_empty() {
        return Err(format!("`{field}` is empty: give the file to follow, {example}"));
    }
    if p.contains('\0') || p.chars().count() > 1024 {
        return Err(format!("`{field}` must be at most 1024 characters, without NUL characters"));
    }
    let (dir, file) = match p.rfind(['/', '\\']) {
        Some(i) => (&p[..i], &p[i + 1..]),
        None => ("", p),
    };
    if file.is_empty() {
        return Err(format!("`{field}`: `{p}` names a folder; add the file name, {example}"));
    }
    if dir.contains(['*', '?']) {
        return Err(format!("`{field}`: `*` and `?` may only appear in the file name, not in the folders ({p})"));
    }
    Ok(p.to_string())
}

/// `patterns` and `keep`.
fn parse_line_rules(obj: &Map<String, Value>, share: RegexShare) -> Result<LineRules, String> {
    let example = "[{\"name\": \"hit\", \"pattern\": \"took (?<damage>[0-9]+) damage\"}]";
    let mut rules = LineRules::default();
    match obj.get("patterns") {
        None | Some(Value::Null) => {}
        Some(Value::Array(items)) if !items.is_empty() && items.len() <= MAX_REGEXES => {
            for (i, item) in items.iter().enumerate() {
                let ctx = format!("patterns[{i}].");
                let o = item.as_object().ok_or_else(|| format!("`patterns[{i}]` must be an object with `name` and `pattern`"))?;
                check_keys(o, PATTERN_KEYS, &ctx)?;
                let name = opt_str(o, "name", &ctx)?.ok_or_else(|| format!("`{ctx}name` is missing: what such a line is called"))?;
                check_name(name).map_err(|e| format!("`{ctx}name`: {e}"))?;
                let pattern = opt_str(o, "pattern", &ctx)?.ok_or_else(|| format!("`{ctx}pattern` is missing: a regular expression, such as {example}"))?;
                let re = compile_regex(pattern, &format!("{ctx}pattern"), share)?;
                if let Some(taken) = re.capture_names().flatten().find(|n| RESERVED_GROUPS.contains(n)) {
                    return Err(format!("`{ctx}pattern`: `{taken}` is what Candela calls something itself; give the group another name"));
                }
                rules.patterns.push((name.to_string(), re));
            }
        }
        Some(_) => return Err(format!("`patterns` must list 1 to {MAX_REGEXES} kinds of lines, such as {example}")),
    }
    match obj.get("keep") {
        None | Some(Value::Null) => {}
        Some(Value::Array(items)) if items.len() <= 16 => {
            for (i, item) in items.iter().enumerate() {
                let name = item.as_str().ok_or_else(|| format!("`keep[{i}]` must be the name of a group in `patterns`"))?;
                if !rules.patterns.iter().any(|(_, re)| re.capture_names().flatten().any(|n| n == name)) {
                    return Err(format!("`keep[{i}]`: no pattern has a group called `{name}`"));
                }
                rules.keep.push(name.to_string());
            }
        }
        Some(_) => return Err("`keep` must list at most 16 names of groups in `patterns`".into()),
    }
    Ok(rules)
}

/// What a line's document has besides its groups.
const RESERVED_GROUPS: &[&str] = &["line", "pattern"];

/// `map` with `layout`, or `maps`: which shared memory is read, and how.
fn parse_shared_memory(obj: &Map<String, Value>) -> Result<Transport, String> {
    let interval = opt_int(obj, "interval_ms", "", 20, 3_600_000, "milliseconds")?.unwrap_or(DEFAULT_MEMORY_INTERVAL_MS);
    let maps = match obj.get("maps") {
        None | Some(Value::Null) => {
            let name = opt_str(obj, "map", "")?.ok_or("`map` is missing: the name of the game's shared memory, such as \"$R3E\" (or `maps` for several)")?;
            if obj.get("length").is_some_and(|v| !v.is_null()) {
                return Err("`length` is for datagrams; shared memory is read as far as `layout` goes".into());
            }
            vec![(check_map_name(name, "map")?, parse_packet(obj)?)]
        }
        Some(list) => {
            if let Some(key) = ["map", "layout", "length", "magic"].into_iter().find(|k| obj.get(*k).is_some_and(|v| !v.is_null())) {
                return Err(format!("use either `map` (with `layout` and `magic`) or `maps`, not both: move `{key}` into each of the `maps`"));
            }
            crate::binary::parse_maps(list, parse_packet)?
        }
    };
    Ok(Transport::SharedMemory { maps, interval: Duration::from_millis(interval) })
}

/// Default for `interval_ms` (`shared_memory`).
const DEFAULT_MEMORY_INTERVAL_MS: u64 = 50;

/// The name of a piece of shared memory, as the game makes it: at most 200
/// characters, no `\` but after `Local` or `Global`.
pub(crate) fn check_map_name(name: &str, field: &str) -> Result<String, String> {
    let n = name.trim();
    let own = ["Local\\", "Global\\"].iter().find_map(|p| n.strip_prefix(p)).unwrap_or(n);
    if own.is_empty() || n.chars().count() > 200 || own.contains(['\\', '/', '\0']) {
        return Err(format!("`{field}`: `{name}` is not the name of shared memory, such as \"$R3E\" or \"Local\\acpmf_physics\""));
    }
    Ok(n.to_string())
}

fn parse_udp_binary(obj: &Map<String, Value>) -> Result<Transport, String> {
    let bind = parse_bind(obj)?;
    let packets = match obj.get("packets") {
        None | Some(Value::Null) => vec![parse_packet(obj)?],
        Some(list) => {
            if let Some(key) = ["layout", "length", "magic"].into_iter().find(|k| obj.get(*k).is_some_and(|v| !v.is_null())) {
                return Err(format!(
                    "use either `layout` (with `length` and `magic`) or `packets`, not both: move `{key}` into each of the `packets`"
                ));
            }
            crate::binary::parse_packets(list, parse_packet)?
        }
    };
    Ok(Transport::UdpBinary { bind, packets })
}

/// `connect` of `tcp_json` adapters: the game's address, such as
/// `"127.0.0.1:49123"`, or just its port (`49123`) for one on this PC.
fn parse_connect(obj: &Map<String, Value>) -> Result<SocketAddr, String> {
    let example = "such as \"127.0.0.1:49123\", or just the port (49123) for a game on this PC";
    let port_only = |port: Option<u64>| -> Result<SocketAddr, String> {
        match port {
            Some(p @ 1..=65535) => Ok(SocketAddr::from((DEFAULT_UDP_HOST, p as u16))),
            _ => Err("`connect`: choose a port from 1 to 65535".into()),
        }
    };
    let addr = match obj.get("connect") {
        None | Some(Value::Null) => return Err(format!("`connect` is missing: the address the game sends its data from, {example}")),
        Some(Value::Number(n)) => port_only(n.as_u64())?,
        Some(Value::String(text)) => {
            let t = text.trim();
            if !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit()) {
                port_only(t.parse().ok())?
            } else {
                t.parse()
                    .map_err(|_| format!("`connect`: `{text}` is not an address and port {example} (use a numeric IP address)"))?
            }
        }
        Some(_) => return Err(format!("`connect` must be a port or an address and port, {example}")),
    };
    if addr.port() == 0 || addr.ip().is_unspecified() {
        return Err(format!("`connect`: `{addr}` is no address to connect to; use one {example}"));
    }
    Ok(addr)
}

/// One kind of binary datagram: `layout`, `length` and `magic` of `obj`.
fn parse_packet(obj: &Map<String, Value>) -> Result<crate::binary::Packet, String> {
    let items = match obj.get("layout") {
        None | Some(Value::Null) => {
            return Err(
                "`layout` is missing: the values in each datagram, such as [{\"name\": \"rpm\", \"offset\": 16, \"type\": \"f32le\"}]"
                    .into(),
            );
        }
        Some(Value::Array(items)) if !items.is_empty() && items.len() <= 512 => items,
        Some(Value::Array(_)) => return Err("`layout` must list 1 to 512 values".into()),
        Some(_) => return Err("`layout` must be an array of values, such as [{\"name\": \"rpm\", \"offset\": 16, \"type\": \"f32le\"}]".into()),
    };
    let mut layout: Vec<Field> = Vec::with_capacity(items.len());
    for (i, item) in items.iter().enumerate() {
        let ctx = format!("layout[{i}].");
        let o = item
            .as_object()
            .ok_or_else(|| format!("`layout[{i}]` must be an object with `name`, `offset` and `type`"))?;
        check_keys(o, LAYOUT_KEYS, &ctx)?;
        let name = opt_str(o, "name", &ctx)?.ok_or_else(|| format!("`{ctx}name` is missing"))?;
        check_name(name).map_err(|e| format!("`{ctx}name`: {e}"))?;
        if layout.iter().any(|f| f.name == name) {
            return Err(format!("`{ctx}name`: `{name}` is already used by another value"));
        }
        let ty_name = opt_str(o, "type", &ctx)?.ok_or_else(|| format!("`{ctx}type` is missing: use {}", type_list()))?;
        let ty = FIELD_TYPES
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(ty_name.trim()))
            .map(|(_, t)| *t)
            .ok_or_else(|| {
                // The closest type; among equally close ones the first in the
                // table, so little-endian (the usual order) wins.
                let lower = ty_name.to_ascii_lowercase();
                let hint = FIELD_TYPES
                    .iter()
                    .enumerate()
                    .map(|(i, (n, _))| (edit_distance(&lower, n), i, *n))
                    .filter(|(d, _, n)| *d <= 2 || n.starts_with(&lower))
                    .min()
                    .map(|(_, _, n)| format!(" (did you mean `{n}`?)"))
                    .unwrap_or_default();
                format!("`{ctx}type`: unknown type `{ty_name}`{hint}; use {}", type_list())
            })?;
        let offset = opt_int(o, "offset", &ctx, 0, (MAX_DATAGRAM - ty.size()) as u64, "bytes")?
            .ok_or_else(|| format!("`{ctx}offset` is missing: where the value starts in the datagram, in bytes"))?;
        let top_bit = ty.size() as u64 * 8 - 1;
        let bit = opt_int(o, "bit", &ctx, 0, top_bit, "bits")
            .map_err(|_| format!("`{ctx}bit` must be a whole number from 0 (the lowest bit) to {top_bit} for this type"))?
            .map(|bit| bit as u32);
        if bit.is_some() && ty.is_float() {
            return Err(format!("`{ctx}bit`: only whole numbers have bits to pick from; use a type such as u8 or u32le"));
        }
        let scale = opt_f64(o, "scale", &ctx)?.unwrap_or(1.0);
        layout.push(Field {
            name: name.to_string(),
            offset: offset as usize,
            ty,
            bit,
            scale,
        });
    }
    let lengths = match obj.get("length") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(list)) if !list.is_empty() && list.len() <= 16 => {
            list.iter().map(|v| datagram_length(Some(v))).collect::<Result<_, _>>()?
        }
        Some(Value::Array(_)) => return Err("`length` must list 1 to 16 lengths".into()),
        v => vec![datagram_length(v)?],
    };
    let magic = match obj.get("magic") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::String(hex)) => vec![Magic {
            offset: 0,
            bytes: parse_hex(hex, "magic")?,
        }],
        Some(Value::Object(m)) => vec![parse_magic(m, "magic.")?],
        // Several places, all of which must hold their bytes.
        Some(Value::Array(list)) if !list.is_empty() && list.len() <= 8 => list
            .iter()
            .enumerate()
            .map(|(i, m)| match m {
                Value::Object(m) => parse_magic(m, &format!("magic[{i}].")),
                _ => Err(format!("`magic[{i}]` must be {{\"offset\": 6, \"hex\": \"06\"}}")),
            })
            .collect::<Result<_, _>>()?,
        Some(_) => {
            return Err(
                "`magic` must be hexadecimal bytes (\"e807\"), {\"offset\": 0, \"hex\": \"e807\"}, or a list of 1 to 8 of those objects".into(),
            );
        }
    };
    Ok(crate::binary::Packet {
        name: None,
        layout,
        lengths,
        magic,
        array: None,
    })
}

/// One `magic` object: `{"offset": 6, "hex": "06"}`.
fn parse_magic(m: &Map<String, Value>, ctx: &str) -> Result<Magic, String> {
    check_keys(m, MAGIC_KEYS, ctx)?;
    let hex = opt_str(m, "hex", ctx)?
        .ok_or_else(|| format!("`{ctx}hex` is missing: the bytes as hexadecimal, such as \"e807\""))?;
    let bytes = parse_hex(hex, &format!("{ctx}hex"))?;
    let offset = opt_int(m, "offset", ctx, 0, (MAX_DATAGRAM - bytes.len()) as u64, "bytes")?.unwrap_or(0);
    Ok(Magic {
        offset: offset as usize,
        bytes,
    })
}

fn type_list() -> String {
    FIELD_TYPES.iter().map(|(n, _)| *n).collect::<Vec<_>>().join(", ")
}

/// One accepted datagram length.
fn datagram_length(v: Option<&Value>) -> Result<usize, String> {
    v.and_then(Value::as_u64)
        .filter(|n| (1..=MAX_DATAGRAM as u64).contains(n))
        .map(|n| n as usize)
        .ok_or_else(|| format!("`length` must be a whole number of bytes from 1 to {MAX_DATAGRAM}, or a list of them"))
}

/// Hexadecimal bytes (`"CE FA ED FE"`, `"cefaedfe"`).
fn parse_hex(hex: &str, field: &str) -> Result<Vec<u8>, String> {
    let digits: Vec<u8> = hex.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    let bad = || format!("`{field}` must be 1 to 64 bytes as hexadecimal digits, such as \"e807\"");
    if digits.is_empty() || !digits.len().is_multiple_of(2) || digits.len() > 128 {
        return Err(bad());
    }
    digits
        .chunks(2)
        .map(|pair| {
            std::str::from_utf8(pair)
                .ok()
                .and_then(|p| u8::from_str_radix(p, 16).ok())
                .ok_or_else(bad)
        })
        .collect()
}

/// The signals of a binary layout: one per value, named and described by its
/// layout entry, read from the decoded document (`/<name>`). `signals` entries
/// may add more from the same document, under other names.
pub(crate) fn layout_signals(
    obj: &Map<String, Value>,
    layout: &[Field],
    id: &str,
    mut signals: Vec<SignalRule>,
) -> Result<Vec<SignalRule>, String> {
    let items = obj.get("layout").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    let mut out = Vec::with_capacity(layout.len() + signals.len());
    for (i, (field, item)) in layout.iter().zip(items).enumerate() {
        let ctx = format!("layout[{i}].");
        let o = item.as_object().ok_or_else(|| format!("`layout[{i}]` must be an object"))?;
        let full = full_name(id, &field.name);
        if let Some(j) = signals.iter().position(|s| s.name == full) {
            return Err(format!(
                "`signals[{j}].name`: `{}` is already a value of the layout; give the signal another name",
                field.name
            ));
        }
        out.push(SignalRule {
            name: full,
            path: Some(format!("/{}", field.name)),
            scale: 1.0,
            offset: 0.0,
            description: opt_str(o, "description", &ctx)?.unwrap_or_default().to_string(),
            unit: opt_str(o, "unit", &ctx)?.unwrap_or_default().to_string(),
            range: parse_range(o.get("range"), &ctx)?,
            when: None,
        });
    }
    out.append(&mut signals);
    Ok(out)
}

/// Parses `signals` and `events` lists for a built-in integration, with the same
/// rules as adapter files. Paths may be left out (the integration then sets the
/// values or fires the events itself).
pub(crate) fn parse_builtin_rules(id: &str, signals: &Value, events: &Value) -> Result<Rules, String> {
    let pointers = PointerCheck { url_names: None };
    let share = regex_share(Some(signals), Some(events), None)?;
    Ok(Rules {
        signals: parse_signals(Some(signals), id, Kind::Script, &pointers, share)?,
        events: parse_events(Some(events), id, Kind::Script, &pointers, share)?,
        in_match: None,
        detail: None,
        records: false,
        prepare: Default::default(),
    })
}

fn parse_http_poll(obj: &Map<String, Value>) -> Result<Transport, String> {
    let urls = match (obj.get("url"), obj.get("urls")) {
        (Some(u), Some(us)) if !u.is_null() && !us.is_null() => {
            return Err("use either `url` or `urls`, not both".into());
        }
        (Some(Value::String(u)), _) => Urls::One(check_url(u, "url")?),
        (Some(u), _) if !u.is_null() => {
            return Err(
                "`url` must be a string such as \"http://127.0.0.1:8111/state\"".into(),
            );
        }
        (_, Some(Value::Object(map))) => {
            if map.is_empty() || map.len() > 16 {
                return Err("`urls` must name 1 to 16 addresses".into());
            }
            let mut list = Vec::new();
            for (name, url) in map {
                let ok = (1..=32).contains(&name.len())
                    && name
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'));
                if !ok {
                    return Err(format!(
                        "`urls`: `{name}` is not a valid name: use 1 to 32 letters, digits, `_`, `-` and `.`"
                    ));
                }
                let field = format!("urls.{name}");
                let url = url
                    .as_str()
                    .ok_or_else(|| format!("`{field}` must be a string such as \"http://127.0.0.1:8111/state\""))?;
                list.push((name.clone(), check_url(url, &field)?));
            }
            Urls::Named(list)
        }
        (_, Some(us)) if !us.is_null() => {
            return Err(
                "`urls` must be an object of names and addresses, such as {\"state\": \"http://127.0.0.1:8111/state\"}"
                    .into(),
            );
        }
        _ => {
            return Err(
                "`url` is missing: the address to poll, such as \"http://127.0.0.1:8111/state\" (or `urls` for several)"
                    .into(),
            );
        }
    };
    let interval = opt_int(obj, "interval_ms", "", 20, 3_600_000, "milliseconds")?
        .unwrap_or(DEFAULT_INTERVAL_MS);
    let timeout =
        opt_int(obj, "timeout_ms", "", 50, 5000, "milliseconds")?.unwrap_or(DEFAULT_TIMEOUT_MS);
    Ok(Transport::HttpPoll {
        urls,
        interval: Duration::from_millis(interval),
        timeout: Duration::from_millis(timeout),
    })
}

fn check_url(url: &str, field: &str) -> Result<String, String> {
    let u = url.trim();
    let bad = || {
        format!(
            "`{field}`: `{url}` is not an http:// address such as \"http://127.0.0.1:8111/state\" (https is not supported)"
        )
    };
    let rest = u
        .get(..7)
        .filter(|scheme| scheme.eq_ignore_ascii_case("http://"))
        .map(|_| &u[7..])
        .ok_or_else(bad)?;
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if host.is_empty() || host.starts_with(':') || u.chars().any(char::is_whitespace) {
        return Err(bad());
    }
    Ok(u.to_string())
}

fn parse_script(obj: &Map<String, Value>) -> Result<ScriptSpec, String> {
    let example = "such as [\"python3\", \"my_script.py\"]";
    let command = match obj.get("command") {
        None | Some(Value::Null) => {
            return Err(format!(
                "`command` is missing: the program and its arguments, {example}"
            ));
        }
        Some(Value::Array(items)) => {
            if items.is_empty() || items.len() > 256 {
                return Err(format!(
                    "`command` must list the program and its arguments, {example}"
                ));
            }
            let mut out = Vec::with_capacity(items.len());
            for (i, item) in items.iter().enumerate() {
                let s = item
                    .as_str()
                    .ok_or_else(|| format!("`command[{i}]` must be a string"))?;
                if s.contains('\0') {
                    return Err(format!("`command[{i}]` must not contain NUL characters"));
                }
                out.push(s.to_string());
            }
            if out[0].trim().is_empty() {
                return Err("`command[0]` must name the program to run".into());
            }
            out
        }
        Some(_) => {
            return Err(format!(
                "`command` must be an array of strings, {example}"
            ));
        }
    };
    let cwd = match opt_str(obj, "cwd", "")? {
        None => None,
        Some(c) if c.trim().is_empty() => None,
        Some(c) if c.contains('\0') => return Err("`cwd` must not contain NUL characters".into()),
        Some(c) => Some(PathBuf::from(c)),
    };
    let mut env = BTreeMap::new();
    match obj.get("env") {
        None | Some(Value::Null) => {}
        Some(Value::Object(map)) => {
            for (k, v) in map {
                if k.is_empty() || k.contains(['=', '\0']) {
                    return Err(format!(
                        "`env`: `{k}` is not a valid variable name (it must not be empty or contain `=`)"
                    ));
                }
                let v = match v {
                    Value::String(s) => s.clone(),
                    Value::Number(_) | Value::Bool(_) => v.to_string(),
                    _ => return Err(format!("`env.{k}` must be a string")),
                };
                if v.contains('\0') {
                    return Err(format!("`env.{k}` must not contain NUL characters"));
                }
                env.insert(k.clone(), v);
            }
        }
        Some(_) => {
            return Err(
                "`env` must be an object of variable names and values, such as {\"GAME_DIR\": \"C:/Games\"}"
                    .into(),
            );
        }
    }
    Ok(ScriptSpec { command, cwd, env })
}

/// Checks that pointers start with one of the `urls` names (for `http_poll`
/// adapters with several addresses).
struct PointerCheck<'a> {
    url_names: Option<&'a [String]>,
}

impl PointerCheck<'_> {
    fn check(&self, p: &str, field: &str) -> Result<(), String> {
        check_pointer(p).map_err(|e| format!("`{field}`: {e}"))?;
        if let Some(names) = self.url_names
            && !p.is_empty()
        {
            let first = json::first_token(p).unwrap_or_default();
            if !names.contains(&first) {
                let list = names
                    .iter()
                    .map(|n| format!("/{n}"))
                    .collect::<Vec<_>>()
                    .join(", ");
                return Err(format!(
                    "`{field}`: `{p}` must start with one of the `urls` names: {list}"
                ));
            }
        }
        Ok(())
    }
}

fn opt_pointer(
    obj: &Map<String, Value>,
    key: &str,
    ctx: &str,
    pointers: &PointerCheck<'_>,
) -> Result<Option<String>, String> {
    match opt_str(obj, key, ctx)? {
        None => Ok(None),
        Some(p) => {
            pointers.check(p, &format!("{ctx}{key}"))?;
            Ok(Some(p.to_string()))
        }
    }
}

fn parse_signals(
    list: Option<&Value>,
    id: &str,
    kind: Kind,
    pointers: &PointerCheck<'_>,
    share: RegexShare,
) -> Result<Vec<SignalRule>, String> {
    let items = match list {
        None | Some(Value::Null) => return Ok(Vec::new()),
        Some(Value::Array(items)) => items,
        Some(_) => return Err("`signals` must be an array of signal definitions".into()),
    };
    if items.len() > 512 {
        return Err("`signals`: at most 512 signals".into());
    }
    let mut out: Vec<SignalRule> = Vec::with_capacity(items.len());
    let mut seen: HashSet<String> = HashSet::new();
    for (i, item) in items.iter().enumerate() {
        let ctx = format!("signals[{i}].");
        let obj = item
            .as_object()
            .ok_or_else(|| format!("`signals[{i}]` must be an object with `name` and `path`"))?;
        check_keys(obj, SIGNAL_KEYS, &ctx)?;
        let name = opt_str(obj, "name", &ctx)?
            .ok_or_else(|| format!("`{ctx}name` is missing"))?;
        check_name(name).map_err(|e| format!("`{ctx}name`: {e}"))?;
        let full = full_name(id, name);
        if !seen.insert(full.clone()) {
            return Err(format!(
                "`{ctx}name`: `{name}` is already used by another signal"
            ));
        }
        let path = opt_pointer(obj, "path", &ctx, pointers)?;
        if path.is_none() && !kind.speaks_line_protocol() {
            return Err(format!(
                "`{ctx}path` is missing: a JSON Pointer to the value, such as \"/player/state/health\""
            ));
        }
        let scale = opt_f64(obj, "scale", &ctx)?.unwrap_or(1.0);
        let offset = opt_f64(obj, "offset", &ctx)?.unwrap_or(0.0);
        let description = opt_str(obj, "description", &ctx)?.unwrap_or_default().to_string();
        let unit = opt_str(obj, "unit", &ctx)?.unwrap_or_default().to_string();
        let range = parse_range(obj.get("range"), &ctx)?;
        let when = parse_when(obj.get("when"), &ctx, pointers, share)?;
        out.push(SignalRule {
            name: full,
            path,
            scale,
            offset,
            description,
            unit,
            range,
            when,
        });
    }
    Ok(out)
}

/// `range` of a signal: two different numbers, `[0, 1]` when missing.
fn parse_range(v: Option<&Value>, ctx: &str) -> Result<[f32; 2], String> {
    let bad = || format!("`{ctx}range` must be two different numbers, such as [0, 1]");
    match v {
        None | Some(Value::Null) => Ok([0.0, 1.0]),
        Some(Value::Array(r)) if r.len() == 2 => {
            let a = r[0].as_f64().filter(|f| f.is_finite());
            let b = r[1].as_f64().filter(|f| f.is_finite());
            match (a, b) {
                (Some(a), Some(b)) if a != b && (a as f32).is_finite() && (b as f32).is_finite() => {
                    Ok([a as f32, b as f32])
                }
                _ => Err(bad()),
            }
        }
        Some(_) => Err(bad()),
    }
}

fn parse_events(
    list: Option<&Value>,
    id: &str,
    kind: Kind,
    pointers: &PointerCheck<'_>,
    share: RegexShare,
) -> Result<Vec<EventRule>, String> {
    let items = match list {
        None | Some(Value::Null) => return Ok(Vec::new()),
        Some(Value::Array(items)) => items,
        Some(_) => return Err("`events` must be an array of event rules".into()),
    };
    if items.len() > 512 {
        return Err("`events`: at most 512 rules".into());
    }
    let mut out = Vec::with_capacity(items.len());
    for (i, item) in items.iter().enumerate() {
        let ctx = format!("events[{i}].");
        let obj = item.as_object().ok_or_else(|| {
            format!("`events[{i}]` must be an object with `name`, `path` and `on`")
        })?;
        check_keys(obj, EVENT_KEYS, &ctx)?;
        let name = opt_str(obj, "name", &ctx)?
            .ok_or_else(|| format!("`{ctx}name` is missing"))?;
        check_name(name).map_err(|e| format!("`{ctx}name`: {e}"))?;
        let path = opt_pointer(obj, "path", &ctx, pointers)?;
        let on_text = opt_str(obj, "on", &ctx)?;
        let triggers = "\"increase\", \"decrease\", \"above\", \"below\", \"change\" or \"match\"";
        match (&path, on_text) {
            (Some(_), None) => {
                return Err(format!("`{ctx}on` is missing: use {triggers}"));
            }
            (None, Some(_)) => {
                return Err(format!(
                    "`{ctx}path` is missing: a JSON Pointer to the value the rule watches"
                ));
            }
            (None, None) if !kind.speaks_line_protocol() => {
                return Err(format!(
                    "`{ctx}path` and `{ctx}on` are missing: say which value to watch and how, such as \"path\": \"/player/match_stats/kills\", \"on\": \"increase\""
                ));
            }
            _ => {}
        }
        let on = match on_text {
            None => None,
            Some(t) => Some(match t {
                "increase" => Trigger::Increase,
                "decrease" => Trigger::Decrease,
                "change" => Trigger::Change,
                "above" | "below" => {
                    let threshold = opt_f64(obj, "threshold", &ctx)?.ok_or_else(|| {
                        format!("`{ctx}threshold` is missing: \"{t}\" rules need the number to cross")
                    })?;
                    if t == "above" {
                        Trigger::Above(threshold)
                    } else {
                        Trigger::Below(threshold)
                    }
                }
                "match" => {
                    let pattern = opt_str(obj, "pattern", &ctx)?.ok_or_else(|| {
                        format!("`{ctx}pattern` is missing: \"match\" rules need a regular expression, such as \"^planted$\"")
                    })?;
                    Trigger::Match(compile_regex(pattern, &format!("{ctx}pattern"), share)?)
                }
                other => {
                    return Err(format!(
                        "`{ctx}on`: unknown trigger `{other}`; use {triggers}"
                    ));
                }
            }),
        };
        let cooldown = opt_int(obj, "cooldown_ms", &ctx, 0, 86_400_000, "milliseconds")?.unwrap_or(0);
        let scale = opt_f64(obj, "scale", &ctx)?.unwrap_or(1.0);
        let description = opt_str(obj, "description", &ctx)?.unwrap_or_default().to_string();
        let when = parse_when(obj.get("when"), &ctx, pointers, share)?;
        let key = opt_pointer(obj, "key", &ctx, pointers)?;
        let value = opt_pointer(obj, "value", &ctx, pointers)?;
        if value.is_some() && !matches!(on, Some(Trigger::Match(_))) {
            return Err(format!("`{ctx}value` is for \"match\" rules; the others have the number they watch as their value"));
        }
        let meaning = match opt_str(obj, "meaning", &ctx)? {
            None => None,
            Some(m) if candela_core::game::MEANINGS.contains(&m) => Some(m.to_string()),
            Some(m) => {
                return Err(format!(
                    "`{ctx}meaning`: unknown meaning `{m}`; use one of {}",
                    candela_core::game::MEANINGS.join(", ")
                ));
            }
        };
        out.push(EventRule {
            name: full_name(id, name),
            path,
            on,
            cooldown: Duration::from_millis(cooldown),
            scale,
            description,
            when,
            key,
            value,
            meaning,
        });
    }
    Ok(out)
}

fn parse_when(
    v: Option<&Value>,
    ctx: &str,
    pointers: &PointerCheck<'_>,
    share: RegexShare,
) -> Result<Option<Condition>, String> {
    let obj = match v {
        None | Some(Value::Null) => return Ok(None),
        Some(Value::Object(o)) => o,
        Some(_) => {
            return Err(format!(
                "`{ctx}when` must be an object such as {{\"path\": \"/player/activity\", \"equals\": \"playing\"}}"
            ));
        }
    };
    let wctx = format!("{ctx}when.");
    check_keys(obj, WHEN_KEYS, &wctx)?;
    let path = opt_pointer(obj, "path", &wctx, pointers)?
        .ok_or_else(|| format!("`{wctx}path` is missing: the JSON Pointer to test"))?;
    let given: Vec<&str> = ["equals", "equals_path", "matches"]
        .into_iter()
        .filter(|k| obj.get(*k).is_some())
        .collect();
    if given.len() > 1 {
        return Err(format!(
            "`{ctx}when`: use only one of `equals`, `equals_path` and `matches`"
        ));
    }
    let test = match given.first().copied() {
        None => Test::Truthy,
        Some("equals") => Test::Equals(obj.get("equals").cloned().unwrap_or(Value::Null)),
        Some("equals_path") => Test::EqualsPath(
            opt_pointer(obj, "equals_path", &wctx, pointers)?
                .ok_or_else(|| format!("`{wctx}equals_path` must be a JSON Pointer"))?,
        ),
        Some(_) => {
            let pattern = opt_str(obj, "matches", &wctx)?
                .ok_or_else(|| format!("`{wctx}matches` must be a regular expression"))?;
            Test::Matches(compile_regex(pattern, &format!("{wctx}matches"), share)?)
        }
    };
    let negate = opt_bool(obj, "not", &wctx)?.unwrap_or(false);
    Ok(Some(Condition { path, test, negate }))
}

/// Compiles a user regular expression of at most [`MAX_PATTERN`] characters, which
/// may take `share` of the memory its adapter's regular expressions have, compiled
/// and for its search cache (beyond the cache the search goes on more slowly).
pub(crate) fn compile_regex(pattern: &str, field: &str, share: RegexShare) -> Result<Regex, String> {
    if pattern.chars().count() > MAX_PATTERN {
        return Err(format!(
            "`{field}` is longer than {MAX_PATTERN} characters: use a shorter regular expression"
        ));
    }
    RegexBuilder::new(pattern)
        .size_limit(share.limit)
        .dfa_size_limit(share.limit)
        .build()
        .map_err(|e| match e {
            regex::Error::CompiledTooBig(_) => format!(
                "`{field}`: `{pattern}` is too large: each of this adapter's {} regular expressions may \
                 take {} KiB; make it simpler (a class such as \\w repeated many times is large), or use \
                 fewer",
                share.count.max(1),
                share.limit >> 10
            ),
            e => {
                let msg = e.to_string();
                let short = msg.lines().last().unwrap_or("invalid pattern").trim();
                format!("`{field}`: `{pattern}` is not a valid regular expression: {short}")
            }
        })
}

/// Rejects fields that are not in `known` (keys starting with `_` or `$` are
/// allowed, for comments), suggesting the closest known field.
pub(crate) fn check_keys(obj: &Map<String, Value>, known: &[&str], ctx: &str) -> Result<(), String> {
    for key in obj.keys() {
        if key.starts_with('_') || key.starts_with('$') || known.contains(&key.as_str()) {
            continue;
        }
        let hint = known
            .iter()
            .map(|k| (edit_distance(key, k), *k))
            .filter(|(d, k)| *d <= 2 || k.starts_with(key.as_str()) || key.starts_with(k))
            .min()
            .map(|(_, k)| format!(" (did you mean `{ctx}{k}`?)"))
            .unwrap_or_default();
        return Err(format!(
            "unknown field `{ctx}{key}`{hint}; fields here are: {}",
            known.join(", ")
        ));
    }
    Ok(())
}

/// Levenshtein distance, for "did you mean" hints on short field names.
fn edit_distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut cur = vec![i + 1; b.len() + 1];
        for (j, cb) in b.iter().enumerate() {
            let cost = usize::from(ca != cb);
            cur[j + 1] = (prev[j] + cost).min(prev[j + 1] + 1).min(cur[j] + 1);
        }
        prev = cur;
    }
    prev[b.len()]
}

pub(crate) fn opt_str<'a>(obj: &'a Map<String, Value>, key: &str, ctx: &str) -> Result<Option<&'a str>, String> {
    match obj.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s)),
        Some(_) => Err(format!("`{ctx}{key}` must be a string")),
    }
}

pub(crate) fn opt_bool(obj: &Map<String, Value>, key: &str, ctx: &str) -> Result<Option<bool>, String> {
    match obj.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(*b)),
        Some(_) => Err(format!("`{ctx}{key}` must be true or false")),
    }
}

fn opt_f64(obj: &Map<String, Value>, key: &str, ctx: &str) -> Result<Option<f64>, String> {
    match obj.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(n)) => n
            .as_f64()
            .filter(|f| f.is_finite())
            .map(Some)
            .ok_or_else(|| format!("`{ctx}{key}` must be a finite number")),
        Some(_) => Err(format!("`{ctx}{key}` must be a number")),
    }
}

pub(crate) fn opt_int(
    obj: &Map<String, Value>,
    key: &str,
    ctx: &str,
    min: u64,
    max: u64,
    unit: &str,
) -> Result<Option<u64>, String> {
    let bad = || format!("`{ctx}{key}` must be a whole number of {unit} from {min} to {max}");
    match obj.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(n)) => {
            let v = n
                .as_u64()
                .or_else(|| n.as_f64().filter(|f| f.fract() == 0.0 && *f >= 0.0).map(|f| f as u64))
                .ok_or_else(bad)?;
            if (min..=max).contains(&v) {
                Ok(Some(v))
            } else {
                Err(bad())
            }
        }
        Some(_) => Err(bad()),
    }
}

#[cfg(test)]
mod docs_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn err(def: Value) -> String {
        match parse(&def, None) {
            Ok(_) => panic!("expected an error for {def}"),
            Err(e) => e,
        }
    }

    fn push(extra: Value) -> Value {
        let mut def = json!({ "id": "cs2", "type": "http_push" });
        if let (Some(d), Some(e)) = (def.as_object_mut(), extra.as_object()) {
            for (k, v) in e {
                d.insert(k.clone(), v.clone());
            }
        }
        def
    }

    #[test]
    fn the_api_example_parses() {
        let def = json!({
          "id": "cs2", "name": "Counter-Strike 2", "type": "http_push", "enabled": true,
          "process": "cs2.exe", "token": "candela", "in_match": "/round/phase", "detail": "/map/name",
          "signals": [
            { "name": "health", "path": "/player/state/health", "scale": 0.01, "offset": 0,
              "description": "Health", "unit": "", "range": [0, 1] }
          ],
          "events": [
            { "name": "kill", "path": "/player/match_stats/kills", "on": "increase", "description": "You got a kill" },
            { "name": "hurt", "path": "/player/state/health", "on": "decrease", "cooldown_ms": 250 },
            { "name": "low_health", "path": "/player/state/health", "on": "below", "threshold": 30, "cooldown_ms": 5000 },
            { "name": "bomb_planted", "path": "/round/bomb", "on": "match", "pattern": "^planted$" }
          ]
        });
        let d = parse(&def, None).unwrap();
        assert_eq!(d.id, "cs2");
        assert_eq!(d.name, "Counter-Strike 2");
        assert_eq!(d.kind, Kind::HttpPush);
        assert_eq!(d.process.as_deref(), Some("cs2.exe"));
        assert_eq!(d.stale, Duration::from_millis(5000));
        assert_eq!(d.rules.signals[0].name, "cs2.health");
        assert_eq!(d.rules.signals[0].scale, 0.01);
        assert_eq!(d.rules.events.len(), 4);
        assert_eq!(d.rules.events[1].cooldown, Duration::from_millis(250));
        assert!(matches!(d.rules.events[2].on, Some(Trigger::Below(t)) if t == 30.0));
        assert!(matches!(&d.transport, Transport::HttpPush { token: Some(t) } if t == "candela"));
    }

    #[test]
    fn ids_default_to_the_file_name() {
        let def = json!({ "type": "http_push" });
        assert_eq!(parse(&def, Some("my_game")).unwrap().id, "my_game");
        let e = parse(&def, Some("My Game")).unwrap_err();
        assert!(e.contains("file name"), "{e}");
        assert!(err(def).contains("`id` is missing"));
        // An explicit id wins over the file name.
        let def = json!({ "id": "other", "type": "http_push" });
        assert_eq!(parse(&def, Some("file")).unwrap().id, "other");
    }

    #[test]
    fn ids_are_checked() {
        for bad in ["", "CS2", "cs-2", "a b", "é", &"x".repeat(65)] {
            let e = err(push(json!({ "id": bad })));
            assert!(e.starts_with("`id`:"), "{bad}: {e}");
        }
        assert!(err(push(json!({ "id": 5 }))).contains("`id` must be a string"));
        let e = err(push(json!({ "id": "wt" })));
        assert!(e.contains("built-in War Thunder"), "{e}");
        // League's adapter of an earlier beta, with its https address.
        let lol = json!({ "id": "lol", "type": "http_poll", "url": "https://127.0.0.1:2999/liveclientdata/allgamedata" });
        assert_eq!(err(lol), "League of Legends isn't supported by Candela any more; this adapter can be removed");
        for reserved in ["templates", "reload"] {
            let e = err(push(json!({ "id": reserved })));
            assert!(e.contains("reserved"), "{reserved}: {e}");
        }
        assert!(parse(&push(json!({ "id": &"x".repeat(64) })), None).is_ok());
    }

    #[test]
    fn types_are_checked() {
        assert!(err(json!({ "id": "a" })).contains("`type` is missing"));
        assert!(err(json!({ "id": "a", "type": "http" })).contains("unknown type `http`"));
        assert!(err(json!({ "id": "a", "type": 3 })).contains("`type` must be a string"));
        assert!(err(json!([1, 2])).contains("JSON object"));
    }

    #[test]
    fn unknown_fields_are_reported_with_a_hint() {
        let e = err(json!({ "id": "a", "type": "http_poll", "url": "http://x/", "interval": 100 }));
        assert!(e.contains("unknown field `interval`"), "{e}");
        assert!(e.contains("did you mean `interval_ms`"), "{e}");
        let e = err(push(json!({ "events": [{ "name": "a", "path": "/a", "on": "below", "treshold": 3 }] })));
        assert!(e.contains("`events[0].treshold`"), "{e}");
        assert!(e.contains("did you mean `events[0].threshold`"), "{e}");
        // Comment fields are allowed.
        assert!(parse(&push(json!({ "_comment": "hi", "$schema": "x" })), None).is_ok());
    }

    #[test]
    fn common_fields_are_checked() {
        assert!(err(push(json!({ "enabled": "yes" }))).contains("`enabled` must be true or false"));
        assert!(err(push(json!({ "process": "C:\\Games\\cs2.exe" }))).contains("looks like a path"));
        assert!(err(push(json!({ "stale_ms": 5 }))).contains("`stale_ms` must be a whole number"));
        assert!(err(push(json!({ "stale_ms": 1.5e3 + 0.5 }))).contains("`stale_ms`"));
        assert!(err(push(json!({ "in_match": "round/phase" }))).contains("`in_match`"));
        assert!(err(push(json!({ "name": "x".repeat(101) }))).contains("`name` is too long"));
        assert!(err(push(json!({ "steam_app": 0 }))).contains("`steam_app`"));
        assert!(err(push(json!({ "steam_app": "730" }))).contains("`steam_app`"));
        assert!(parse(&push(json!({ "steam_app": 730 })), None).is_ok());
        let d = parse(&push(json!({ "stale_ms": 15000, "name": "  ", "process": " " })), None).unwrap();
        assert_eq!(d.stale, Duration::from_secs(15));
        assert_eq!(d.name, "cs2", "an empty name falls back to the id");
        assert_eq!(d.process, None);
        assert!(!parse(&push(json!({ "enabled": false })), None).unwrap().enabled);
    }

    #[test]
    fn http_poll_fields() {
        let base = |extra: Value| {
            let mut d = json!({ "id": "g", "type": "http_poll" });
            for (k, v) in extra.as_object().unwrap() {
                d[k] = v.clone();
            }
            d
        };
        assert!(err(base(json!({}))).contains("`url` is missing"));
        assert!(err(base(json!({ "url": "https://x/" }))).contains("https is not supported"));
        assert!(err(base(json!({ "url": "ftp://x/" }))).contains("`url`"));
        assert!(err(base(json!({ "url": "http:///x" }))).contains("`url`"));
        assert!(err(base(json!({ "url": 5 }))).contains("`url` must be a string"));
        assert!(err(base(json!({ "url": "http://a/", "urls": { "b": "http://b/" } }))).contains("not both"));
        assert!(err(base(json!({ "urls": {} }))).contains("1 to 16"));
        assert!(err(base(json!({ "urls": { "a/b": "http://x/" } }))).contains("not a valid name"));
        assert!(err(base(json!({ "urls": { "a": 3 } }))).contains("`urls.a` must be a string"));
        assert!(err(base(json!({ "url": "http://x/", "interval_ms": 5 }))).contains("`interval_ms`"));
        assert!(err(base(json!({ "url": "http://x/", "timeout_ms": 60000 }))).contains("`timeout_ms`"));
        let d = parse(&base(json!({ "url": "HTTP://127.0.0.1:8111/state" })), None).unwrap();
        match d.transport {
            Transport::HttpPoll { urls, interval, timeout } => {
                assert_eq!(urls, Urls::One("HTTP://127.0.0.1:8111/state".into()));
                assert_eq!(interval, Duration::from_millis(250));
                assert_eq!(timeout, Duration::from_millis(1000));
            }
            _ => panic!("wrong transport"),
        }
    }

    #[test]
    fn named_urls_constrain_pointers() {
        let def = json!({
            "id": "g", "type": "http_poll",
            "urls": { "state": "http://127.0.0.1:8111/state", "ind": "http://127.0.0.1:8111/indicators" },
            "in_match": "/state/valid",
            "signals": [ { "name": "speed", "path": "/state/IAS, km~1h" } ],
            "events": [ { "name": "x", "path": "/ind/gear", "on": "change" } ]
        });
        assert!(parse(&def, None).is_ok());
        let mut bad = def.clone();
        bad["signals"][0]["path"] = json!("/stat/speed");
        let e = err(bad);
        assert!(e.contains("`signals[0].path`"), "{e}");
        assert!(e.contains("/state, /ind") || e.contains("/ind, /state"), "{e}");
        let mut bad = def.clone();
        bad["detail"] = json!("/other");
        assert!(err(bad).contains("`detail`"));
        let mut whole = def;
        whole["signals"][0]["path"] = json!("");
        assert!(parse(&whole, None).is_ok(), "the whole document is always allowed");
    }

    #[test]
    fn push_tokens() {
        assert!(err(push(json!({ "token": "" }))).contains("`token` is empty"));
        assert!(err(push(json!({ "token": "a b" }))).contains("spaces"));
        assert!(err(push(json!({ "token": 5 }))).contains("`token` must be a string"));
        let d = parse(&push(json!({})), None).unwrap();
        assert!(matches!(d.transport, Transport::HttpPush { token: None }));
    }

    #[test]
    fn udp_bind_addresses() {
        let def = |bind: Value| json!({ "id": "u", "type": "udp_json", "bind": bind });
        assert!(err(json!({ "id": "u", "type": "udp_json" })).contains("`bind` is missing"));
        assert!(err(def(json!("localhost:4123"))).contains("numeric IP"));
        assert!(err(def(json!("127.0.0.1"))).contains("`bind`"));
        assert!(err(def(json!("127.0.0.1:0"))).contains("port"));
        let d = parse(&def(json!("127.0.0.1:4123")), None).unwrap();
        assert!(matches!(d.transport, Transport::UdpJson { bind } if bind.port() == 4123));
        assert!(parse(&def(json!("[::1]:4123")), None).is_ok());
    }

    #[test]
    fn script_fields() {
        let def = |extra: Value| {
            let mut d = json!({ "id": "s", "type": "script" });
            for (k, v) in extra.as_object().unwrap() {
                d[k] = v.clone();
            }
            d
        };
        assert!(err(def(json!({}))).contains("`command` is missing"));
        assert!(err(def(json!({ "command": "python3 x.py" }))).contains("array of strings"));
        assert!(err(def(json!({ "command": [] }))).contains("`command` must list"));
        assert!(err(def(json!({ "command": ["python3", 3] }))).contains("`command[1]`"));
        assert!(err(def(json!({ "command": [" "] }))).contains("`command[0]`"));
        assert!(err(def(json!({ "command": ["x"], "env": { "A=B": "1" } }))).contains("`env`"));
        assert!(err(def(json!({ "command": ["x"], "env": { "A": [1] } }))).contains("`env.A`"));
        assert!(err(def(json!({ "command": ["x"], "env": [] }))).contains("`env` must be an object"));
        let d = parse(
            &def(json!({ "command": ["python3", "-u", "x.py"], "cwd": "scripts", "env": { "A": "1", "N": 2 } })),
            None,
        )
        .unwrap();
        match d.transport {
            Transport::Script(spec) => {
                assert_eq!(spec.command, vec!["python3", "-u", "x.py"]);
                assert_eq!(spec.cwd, Some(PathBuf::from("scripts")));
                assert_eq!(spec.env.get("N").map(String::as_str), Some("2"));
            }
            _ => panic!("wrong transport"),
        }
    }

    #[test]
    fn signal_rules_are_checked() {
        let sig = |s: Value| push(json!({ "signals": [s] }));
        assert!(err(push(json!({ "signals": {} }))).contains("`signals` must be an array"));
        assert!(err(sig(json!("x"))).contains("`signals[0]` must be an object"));
        assert!(err(sig(json!({ "path": "/a" }))).contains("`signals[0].name` is missing"));
        assert!(err(sig(json!({ "name": "a b", "path": "/a" }))).contains("`signals[0].name`"));
        assert!(err(sig(json!({ "name": ".a", "path": "/a" }))).contains("not a valid name"));
        assert!(err(sig(json!({ "name": "a" }))).contains("`signals[0].path` is missing"));
        assert!(err(sig(json!({ "name": "a", "path": "a" }))).contains("must start with `/`"));
        assert!(err(sig(json!({ "name": "a", "path": "/a", "scale": "2" }))).contains("`signals[0].scale` must be a number"));
        assert!(err(sig(json!({ "name": "a", "path": "/a", "range": [1] }))).contains("`signals[0].range`"));
        assert!(err(sig(json!({ "name": "a", "path": "/a", "range": [1, 1] }))).contains("two different numbers"));
        assert!(err(sig(json!({ "name": "a", "path": "/a", "unit": 3 }))).contains("`signals[0].unit` must be a string"));
        let dup = push(json!({ "signals": [ { "name": "a", "path": "/a" }, { "name": "cs2.a", "path": "/b" } ] }));
        assert!(err(dup).contains("already used"), "cs2.a and a are the same signal");
        let d = parse(&sig(json!({ "name": "a", "path": "/a", "range": [10, -10] })), None).unwrap();
        assert_eq!(d.rules.signals[0].range, [10.0, -10.0]);
        assert_eq!(d.rules.signals[0].scale, 1.0);
        assert_eq!(d.rules.signals[0].offset, 0.0);
    }

    #[test]
    fn event_rules_are_checked() {
        let ev = |e: Value| push(json!({ "events": [e] }));
        assert!(err(ev(json!({ "name": "k", "path": "/k" }))).contains("`events[0].on` is missing"));
        assert!(err(ev(json!({ "name": "k", "on": "increase" }))).contains("`events[0].path` is missing"));
        assert!(err(ev(json!({ "name": "k" }))).contains("are missing"));
        assert!(err(ev(json!({ "name": "k", "path": "/k", "on": "rise" }))).contains("unknown trigger `rise`"));
        assert!(err(ev(json!({ "name": "k", "path": "/k", "on": "above" }))).contains("`events[0].threshold` is missing"));
        assert!(err(ev(json!({ "name": "k", "path": "/k", "on": "below", "threshold": "3" }))).contains("must be a number"));
        assert!(err(ev(json!({ "name": "k", "path": "/k", "on": "match" }))).contains("`events[0].pattern` is missing"));
        let e = err(ev(json!({ "name": "k", "path": "/k", "on": "match", "pattern": "(" })));
        assert!(e.contains("`events[0].pattern`") && e.contains("not a valid regular expression"), "{e}");
        assert!(err(ev(json!({ "name": "k", "path": "/k", "on": "change", "cooldown_ms": -1 }))).contains("`events[0].cooldown_ms`"));
        assert!(err(ev(json!({ "name": "k", "path": "/k", "on": "change", "key": "x" }))).contains("`events[0].key`"));
        // Several rules may fire the same event.
        let two = push(json!({ "events": [
            { "name": "hurt", "path": "/a", "on": "decrease" },
            { "name": "hurt", "path": "/b", "on": "decrease" } ] }));
        assert_eq!(parse(&two, None).unwrap().rules.events.len(), 2);
    }

    #[test]
    fn conditions_are_checked_and_evaluated() {
        let ev = |when: Value| push(json!({ "events": [{ "name": "k", "path": "/k", "on": "increase", "when": when }] }));
        assert!(err(ev(json!("x"))).contains("`events[0].when` must be an object"));
        assert!(err(ev(json!({}))).contains("`events[0].when.path` is missing"));
        assert!(err(ev(json!({ "path": "/a", "equals": 1, "matches": "x" }))).contains("only one of"));
        assert!(err(ev(json!({ "path": "/a", "matches": "[" }))).contains("`events[0].when.matches`"));
        assert!(err(ev(json!({ "path": "/a", "equal": 1 }))).contains("did you mean `events[0].when.equals`"));
        assert!(err(ev(json!({ "path": "/a", "not": 1 }))).contains("`events[0].when.not`"));

        let cond = |when: Value| {
            let d = parse(&ev(when), None).unwrap();
            d.rules.events.into_iter().next().unwrap().when.unwrap()
        };
        let doc = json!({ "a": "playing", "n": 3, "me": "765", "obs": "765", "other": "1", "off": false });
        assert!(cond(json!({ "path": "/a" })).holds(&doc));
        assert!(!cond(json!({ "path": "/off" })).holds(&doc));
        assert!(!cond(json!({ "path": "/missing" })).holds(&doc));
        assert!(cond(json!({ "path": "/missing", "not": true })).holds(&doc));
        assert!(cond(json!({ "path": "/a", "equals": "playing" })).holds(&doc));
        assert!(cond(json!({ "path": "/n", "equals": 3.0 })).holds(&doc));
        assert!(!cond(json!({ "path": "/a", "equals": "menu" })).holds(&doc));
        assert!(cond(json!({ "path": "/a", "equals": "menu", "not": true })).holds(&doc));
        assert!(cond(json!({ "path": "/me", "equals_path": "/obs" })).holds(&doc));
        assert!(!cond(json!({ "path": "/me", "equals_path": "/other" })).holds(&doc));
        assert!(!cond(json!({ "path": "/me", "equals_path": "/missing" })).holds(&doc));
        assert!(cond(json!({ "path": "/a", "matches": "^play" })).holds(&doc));
        assert!(cond(json!({ "path": "/n", "matches": "^3$" })).holds(&doc));
    }

    #[test]
    fn line_protocol_adapters_may_describe_values_without_paths() {
        let def = json!({ "id": "s", "type": "script", "command": ["x"],
            "signals": [ { "name": "rpm", "description": "Engine speed", "unit": "rpm", "range": [0, 8000] } ],
            "events": [ { "name": "kill", "description": "A kill" } ] });
        let d = parse(&def, None).unwrap();
        assert_eq!(d.rules.signals[0].path, None);
        assert!(d.rules.events[0].on.is_none());
        // Push adapters only get documents, so rules need paths there.
        let push_def = push(json!({ "signals": [ { "name": "rpm" } ] }));
        assert!(err(push_def).contains("`signals[0].path` is missing"));
    }

    #[test]
    fn names_get_the_adapter_prefix_once() {
        assert_eq!(full_name("cs2", "kill"), "cs2.kill");
        assert_eq!(full_name("cs2", "cs2.kill"), "cs2.kill");
        assert_eq!(full_name("cs2", "cs2x.kill"), "cs2.cs2x.kill");
        assert_eq!(full_name("cs2", "cs2"), "cs2.cs2");
        assert!(check_name("player.health").is_ok());
        assert!(check_name("a-b_c.d").is_ok());
        for bad in ["", "a..b", "a.", ".a", "a b", "é", &"x".repeat(65)] {
            assert!(check_name(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn reserved_namespaces_and_routes_are_refused() {
        for (id, _) in RESERVED {
            let e = err(push(json!({ "id": id })));
            assert!(e.starts_with("`id`:") && e.contains("reserved"), "{id}: {e}");
            // It says what to do about it, with a name that works.
            assert!(e.contains(&format!("such as `my_{id}`")) && parse(&push(json!({ "id": format!("my_{id}") })), None).is_ok(), "{id}: {e}");
        }
        assert!(err(push(json!({ "id": "gpu" }))).contains("graphics card"));
    }

    #[test]
    fn udp_binds_default_to_this_pc() {
        let bind = |b: Value| match parse(&json!({ "id": "u", "type": "udp_json", "bind": b }), None).map(|d| d.transport) {
            Ok(Transport::UdpJson { bind }) => Ok(bind.to_string()),
            Ok(_) => panic!("wrong transport"),
            Err(e) => Err(e),
        };
        assert_eq!(bind(json!(4123)), Ok("127.0.0.1:4123".into()));
        assert_eq!(bind(json!(" 4123 ")), Ok("127.0.0.1:4123".into()));
        assert_eq!(bind(json!("0.0.0.0:4123")), Ok("0.0.0.0:4123".into()), "an explicit address is kept");
        assert!(bind(json!(0)).unwrap_err().contains("port"));
        assert!(bind(json!(70000)).unwrap_err().contains("port"));
        assert!(bind(json!(true)).unwrap_err().contains("`bind` must be"));
    }

    #[test]
    fn file_paths() {
        let file = |path: Value| parse(&json!({ "id": "f", "type": "file", "path": path }), None);
        assert!(err(json!({ "id": "f", "type": "file" })).contains("`path` is missing"));
        assert!(file(json!(" ")).unwrap_err().contains("`path` is empty"));
        assert!(file(json!("C:\\Logs\\")).unwrap_err().contains("names a folder"));
        assert!(file(json!("/logs/*/game.log")).unwrap_err().contains("only appear in the file name"));
        let d = file(json!("%USERPROFILE%\\Saved Games\\Journal.*.log")).unwrap();
        assert!(d.rules.records);
        assert!(matches!(d.transport, Transport::File { ref paths, .. } if paths[0].ends_with("Journal.*.log")));
        assert!(file(json!("100% done.log")).is_ok(), "a lone % is just a character");
        // Rules need paths: lines are documents, not the line protocol.
        assert!(err(json!({ "id": "f", "type": "file", "path": "x.log", "signals": [ { "name": "a" } ] })).contains("path` is missing"));
    }

    #[test]
    fn binary_layouts() {
        let base = |extra: Value| {
            let mut d = json!({ "id": "f", "type": "udp_binary", "bind": 5300,
                                "layout": [ { "name": "rpm", "offset": 16, "type": "f32le", "unit": "rpm", "range": [0, 9000] } ] });
            for (k, v) in extra.as_object().unwrap() {
                d[k] = v.clone();
            }
            d
        };
        let d = parse(&base(json!({})), None).unwrap();
        assert_eq!(d.rules.signals[0].name, "f.rpm");
        assert_eq!(d.rules.signals[0].path.as_deref(), Some("/rpm"));
        assert_eq!(d.rules.signals[0].range, [0.0, 9000.0]);
        assert!(err(json!({ "id": "f", "type": "udp_binary", "bind": 5300 })).contains("`layout` is missing"));
        assert!(err(base(json!({ "layout": [] }))).contains("1 to 512"));
        let e = err(base(json!({ "layout": [ { "name": "rpm", "offset": 16, "type": "f32" } ] })));
        assert!(e.contains("unknown type `f32`") && e.contains("did you mean `f32le`"), "{e}");
        let e = err(base(json!({ "layout": [ { "name": "rpm", "ofset": 16, "type": "u8" } ] })));
        assert!(e.contains("did you mean `layout[0].offset`"), "{e}");
        assert!(err(base(json!({ "layout": [ { "name": "rpm", "type": "u8" } ] }))).contains("`layout[0].offset` is missing"));
        assert!(err(base(json!({ "layout": [ { "name": "a", "offset": 65505, "type": "f32le" } ] }))).contains("`layout[0].offset`"));
        let dup = json!({ "layout": [ { "name": "a", "offset": 0, "type": "u8" }, { "name": "a", "offset": 1, "type": "u8" } ] });
        assert!(err(base(dup)).contains("already used"));
        let clash = json!({ "signals": [ { "name": "rpm", "path": "/rpm", "scale": 2 } ] });
        assert!(err(base(clash)).contains("already a value of the layout"));
        // Derived signals from the decoded document, under other names.
        let derived = json!({ "signals": [ { "name": "rpm_k", "path": "/rpm", "scale": 0.001 } ] });
        assert_eq!(parse(&base(derived), None).unwrap().rules.signals.len(), 2);

        let t = |extra: Value| match parse(&base(extra), None).unwrap().transport {
            Transport::UdpBinary { mut packets, .. } => {
                let p = packets.remove(0);
                (p.lengths, p.magic.into_iter().next())
            }
            _ => panic!("wrong transport"),
        };
        assert_eq!(t(json!({ "length": 324 })).0, vec![324]);
        assert_eq!(t(json!({ "length": [311, 331] })).0, vec![311, 331]);
        assert!(err(base(json!({ "length": 0 }))).contains("`length`"));
        assert!(err(base(json!({ "length": [] }))).contains("`length`"));
        let m = t(json!({ "magic": "CE FA" })).1.unwrap();
        assert_eq!((m.offset, m.bytes.clone()), (0, vec![0xCE, 0xFA]));
        let m = t(json!({ "magic": { "offset": 6, "hex": "06" } })).1.unwrap();
        assert!(m.matches(&[0, 0, 0, 0, 0, 0, 6]) && !m.matches(&[0, 0, 0, 0, 0, 0, 7]) && !m.matches(&[0; 3]));
        assert!(err(base(json!({ "magic": "xyz" }))).contains("hexadecimal"));
        assert!(err(base(json!({ "magic": { "hexx": "06" } }))).contains("did you mean `magic.hex`"));
        // Several places at once.
        let both = parse(&base(json!({ "magic": [{ "hex": "e907" }, { "offset": 6, "hex": "06" }] })), None).unwrap();
        let Transport::UdpBinary { packets, .. } = both.transport else { panic!() };
        assert_eq!(packets[0].magic.len(), 2);
        assert!(err(base(json!({ "magic": [] }))).contains("a list of 1 to 8"));
        assert!(err(base(json!({ "magic": ["e907"] }))).contains("`magic[0]` must be"));
    }

    #[test]
    fn one_bit_of_a_number_is_a_value() {
        let layout = |fields: Value| parse(&json!({ "id": "f", "type": "udp_binary", "bind": 5300, "layout": fields }), None);
        let d = layout(json!([
            { "name": "left", "offset": 0, "type": "u32le", "bit": 5 },
            { "name": "right", "offset": 0, "type": "u32le", "bit": 6 },
            { "name": "abs", "offset": 0, "type": "u32le", "bit": 10 },
            { "name": "abs_be", "offset": 4, "type": "u32be", "bit": 10, "scale": 100 },
            { "name": "sign", "offset": 8, "type": "i64le", "bit": 63 },
            { "name": "lowest", "offset": 8, "type": "u64le", "bit": 0 },
            { "name": "cut_off", "offset": 14, "type": "u32le", "bit": 0 }
        ]))
        .unwrap();
        let Transport::UdpBinary { packets, .. } = d.transport else { panic!() };
        let mut data = Vec::new();
        data.extend(((1u32 << 5) | (1 << 10)).to_le_bytes());
        data.extend((1u32 << 10).to_be_bytes());
        // Both ends of 64 bits, which a floating-point number couldn't hold.
        data.extend(((1u64 << 63) | 1).to_le_bytes());
        assert_eq!(
            Value::Object(packets[0].decode(&data).unwrap()),
            json!({ "left": 1.0, "right": 0.0, "abs": 1.0, "abs_be": 100.0, "sign": 1.0, "lowest": 1.0 })
        );
        let err = |ty: &str, bit: Value| layout(json!([{ "name": "x", "offset": 0, "type": ty, "bit": bit }])).unwrap_err();
        assert!(err("u8", json!(8)).contains("`layout[0].bit` must be a whole number from 0 (the lowest bit) to 7"));
        assert!(err("u8", json!(-1)).contains("`layout[0].bit`"));
        assert!(err("f32le", json!(3)).contains("only whole numbers have bits"));
    }

    #[test]
    fn binary_values_are_read_as_stored() {
        let ty = |name: &str| FIELD_TYPES.iter().find(|(n, _)| *n == name).unwrap().1;
        let data = [0xFE, 0xFF, 0x00, 0x01, 0x00, 0x00, 0x80, 0x3F];
        assert_eq!(ty("u8").read(&data, 0), Some(254.0));
        assert_eq!(ty("i8").read(&data, 0), Some(-2.0));
        assert_eq!(ty("u16le").read(&data, 0), Some(65534.0));
        assert_eq!(ty("i16le").read(&data, 0), Some(-2.0));
        assert_eq!(ty("u16be").read(&data, 2), Some(1.0));
        assert_eq!(ty("i16be").read(&data, 0), Some(-257.0));
        assert_eq!(ty("f32le").read(&data, 4), Some(1.0));
        assert_eq!(ty("f32be").read(&[0x3F, 0x80, 0, 0], 0), Some(1.0));
        assert_eq!(ty("i32le").read(&(-5i32).to_le_bytes(), 0), Some(-5.0));
        assert_eq!(ty("u32be").read(&7u32.to_be_bytes(), 0), Some(7.0));
        assert_eq!(ty("i64le").read(&(-9i64).to_le_bytes(), 0), Some(-9.0));
        assert_eq!(ty("f64be").read(&2.5f64.to_be_bytes(), 0), Some(2.5));
        assert_eq!(ty("f32le").read(&data, 6), None, "past the end");
        assert_eq!(ty("f32le").read(&f32::NAN.to_le_bytes(), 0), None, "not a number");
        assert_eq!(ty("u8").read(&data, usize::MAX), None);
    }

    #[test]
    fn edit_distances() {
        assert_eq!(edit_distance("interval", "interval_ms"), 3);
        assert_eq!(edit_distance("treshold", "threshold"), 1);
        assert_eq!(edit_distance("", "abc"), 3);
        assert_eq!(edit_distance("same", "same"), 0);
    }

    /// `n` events matching `pattern`, each with a condition matching `when` too.
    fn matching(n: usize, pattern: &str, when: Option<&str>) -> Value {
        let events: Vec<Value> = (0..n)
            .map(|i| {
                let mut e = json!({ "name": format!("e{i}"), "path": "/a", "on": "match", "pattern": pattern });
                if let Some(w) = when {
                    e["when"] = json!({ "path": "/b", "matches": w });
                }
                e
            })
            .collect();
        push(json!({ "events": events }))
    }

    #[test]
    fn regular_expressions_are_counted_where_they_go() {
        let def = json!({
            "signals": [ { "when": { "matches": "a" } }, { "when": { "matches": 5 } }, { "when": "x" }, 7 ],
            "events": [ { "pattern": "a", "when": { "matches": "b" } }, { "pattern": ["a"] }, { "matches": "c" } ]
        });
        assert_eq!(count_regexes(def.get("signals"), def.get("events"), None), 3);
        assert_eq!(count_regexes(Some(&json!("not a list")), None, Some(&json!([{ "pattern": 1 }]))), 0);
        // The budget is shared, and a few get the most one may have.
        assert_eq!(RegexShare::of(0).limit, REGEX_SIZE_LIMIT);
        assert_eq!(RegexShare::of(8).limit, REGEX_SIZE_LIMIT);
        assert_eq!(RegexShare::of(MAX_REGEXES).limit, REGEX_BUDGET / MAX_REGEXES);
    }

    #[test]
    fn an_adapter_has_at_most_64_regular_expressions_of_at_most_1000_characters() {
        assert!(parse(&matching(64, "^live$", None), None).is_ok());
        assert!(parse(&matching(32, "^live$", Some("^ok$")), None).is_ok());
        let e = err(matching(33, "^live$", Some("^ok$")));
        assert!(e.contains("at most 64 regular expressions") && e.contains("has 66"), "{e}");
        let e = err(matching(1, &"a".repeat(1001), None));
        assert!(e.contains("`events[0].pattern` is longer than 1000 characters"), "{e}");
        assert!(parse(&matching(1, &"é".repeat(1000), None), None).is_ok(), "characters, not bytes");
    }

    #[test]
    fn a_regular_expression_too_large_for_its_share_says_so() {
        // Alone it may take 1 MiB; as one of 64, an eighth of that.
        assert!(parse(&matching(1, r"\w{12}", None), None).is_ok());
        let e = err(matching(64, r"\w{12}", None));
        assert!(e.contains("`events[0].pattern`") && e.contains("is too large"), "{e}");
        assert!(e.contains("each of this adapter's 64 regular expressions may take 128 KiB"), "{e}");
        // Built-in rules have the same limits.
        let events = matching(65, "^x$", None)["events"].clone();
        let e = parse_builtin_rules("wt", &json!([]), &events).map(|_| ()).unwrap_err();
        assert!(e.contains("at most 64"), "{e}");
    }
}
