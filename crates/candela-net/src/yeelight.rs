//! Yeelight lamps: colour bulbs, strips and bedside lamps, the coloured background
//! light of ceiling lights, and white lamps (brightness only), over the maker's LAN
//! protocol. **Experimental**: written from `docs/protocols/yeelight.md` only
//! (section numbers below are its own) and tried on stand-ins only.
//!
//! - **What it is** (section 2) is told by the methods a lamp lists in its answer to
//!   the search. A lamp added by its address that no search reaches is told by the
//!   properties it has instead, and is known by its address.
//! - **Saving** (section 7.6): with "Save light state automatically" on in the
//!   Yeelight app a lamp stores each colour by itself some seconds after it changed.
//!   Unless the lamp says that switch is off, or the user confirms it ([`CONFIRM`]),
//!   it only takes lighting that stands still ([`candela_core::OutputMode::Still`]):
//!   the service waits until it has settled and counts the changes. The driver sends
//!   none the lamp shows already, not after a lost connection either. A lamp free by
//!   the user's word alone isn't switched off for black in an effect: it stays at its
//!   faintest light, as switching would be stored at once if the user were wrong.
//! - **Effects of its own** (sections 6.1 and 7.7) are for such a lamp: a colour flow,
//!   one message, and the lamp plays it alone. The next colour ends it; the lamp is
//!   asked whether it did.
//! - **Which lamp it is** the control connection doesn't tell. At each start the
//!   search asks: another lamp at the address is refused, and while none answers, the
//!   user's word doesn't count, as it was for one lamp. It never counts for a lamp
//!   added by its address, which can't be told from another.
//! - **Candela's effects** go over the connection the lamp opens to this PC (section
//!   7.4), ten changes a second at most, only changes, and none is queued. It is
//!   opened once colours change faster than the control connection may carry (under
//!   60 messages a minute); where it doesn't come about, the lamp stays at that pace
//!   and [`Device::warning`] says why.
//! - **Someone else** (section 12): a change the lamp reports that Candela didn't
//!   make stops Candela until the user takes the lamp back. While a flow runs, the
//!   colours it reports may be the flow's own: then it is asked, at most every
//!   [`ASK_EVERY`], whether the same flow still runs.
//! - **Given back** at the end: colour or white with its brightness, then off if it
//!   was off. A flow that ran isn't started again.
//! - **Never** (section 11): [`command`] makes only the messages of section 6. No
//!   default, name, timer, toggle or app setting, and no flow that ends by itself.
//!
//! Gaps in the description (section 14, questions 4 to 7 and 10 to 13): no property
//! tells which lamp answers at an address, a lamp without a list of methods gets the
//! plainest ones only, the main light is never switched for the background light, a
//! flow found at the start in other words than Candela's counts as another one, and one
//! the lamp refuses isn't sent again until it took something else.
//!
//! A lamp that vanished is noticed by TCP's own keepalive on the control
//! connection, so nothing is asked while a picture stands still.

use crate::light::{Layout, NetKind, NetLight, id_part};
use crate::refind::Refind;
use crate::wled::resolve;
use crate::{Found, Search};
use candela_core::device::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceOption, DeviceResult,
    OPTION_GROUP_OUTPUT, Resend, ZoneInfo, ZoneLayout,
};
use candela_core::{OwnEffect, OwnKind, OwnPlay, Rgb, SleepShow};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, VecDeque};
use std::io::{ErrorKind, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

const NOTE_KEEP_OFF: &str = "Keep \"Save light state automatically\" off in the Yeelight app: while it is on, the lamp stores each change.";
const NOTE_FAINTEST: &str = "Black shows as its faintest light, not off: switching would be stored at once if that switch were on.";

/// The lamps' control port.
pub const PORT: u16 = 55443;
/// Where lamps hear the search.
const SEARCH_AT: (Ipv4Addr, u16) = (Ipv4Addr::new(239, 255, 255, 250), 1982);
const SEARCH: &str = "M-SEARCH * HTTP/1.1\r\nHOST: 239.255.255.250:1982\r\nMAN: \"ssdp:discover\"\r\nST: wifi_bulb\r\n\r\n";
/// The longest line taken from a lamp.
const LINE_MAX: usize = 64 * 1024;
/// How long a report may lag behind the change of Candela's that caused it.
const LAG: Duration = Duration::from_secs(5);
/// The least time between two questions whether Candela's flow still runs.
const ASK_EVERY: Duration = Duration::from_secs(10);
/// The most steps of a flow, and the ms one may take (section 6.1).
const STEPS_MAX: usize = 9;
const STEP_MS: (u32, u32) = (50, 540_000);
/// Refused commands in a row before the lamp is given up.
const REFUSED_MAX: u32 = 3;
/// Lost music connections in one session before the slow way is kept.
const LOST_MAX: u32 = 3;
/// Lighting that hasn't changed for this long stands still.
const STANDS: Duration = Duration::from_secs(2);
/// How long lighting has to keep changing before the user is told why it doesn't show.
const RESTLESS: Duration = Duration::from_secs(10);
/// How the id of a lamp starts that is known by its address only.
const BY_ADDRESS: &str = "yeelight:at-";
/// The option that says the app's automatic saving is off.
const CONFIRM: &str = "autosave_off";

/// The properties read when a lamp is opened (section 10).
const MAIN_PROPS: &[&str] = &[
    "color_mode",
    "rgb",
    "ct",
    "hue",
    "sat",
    "bright",
    "power",
    "name",
    "save_state",
];
/// The same of a coloured background light.
const BACK_PROPS: &[&str] = &[
    "bg_lmode",
    "bg_rgb",
    "bg_ct",
    "bg_hue",
    "bg_sat",
    "bg_bright",
    "bg_power",
    "name",
    "save_state",
];
/// How many of those tell what the light shows; the first ones.
const LIGHT_PROPS: usize = 6;
/// Whether a flow runs, and which. Asked apart: a lamp that refuses this still works.
const MAIN_FLOW: &[&str] = &["flowing", "flow_params"];
const BACK_FLOW: &[&str] = &["bg_flowing", "bg_flow_params"];
/// What tells the kind of a lamp whose methods aren't known.
const KIND_PROPS: &[&str] = &["rgb", "bg_rgb", "bright", "music_on"];

/// The methods Candela uses; a lamp's own list is kept down to these.
const METHODS: &[&str] = &[
    "get_prop",
    "set_scene",
    "set_rgb",
    "set_bright",
    "set_power",
    "set_music",
    "start_cf",
    "stop_cf",
    "bg_set_scene",
    "bg_set_rgb",
    "bg_set_bright",
    "bg_set_power",
    "bg_start_cf",
    "bg_stop_cf",
];

/// Whether section 6 has this message, in the form Candela uses it.
fn allowed(method: &str, params: &[Value]) -> bool {
    let within =
        |v: &Value, min: u64, max: u64| v.as_u64().is_some_and(|n| (min..=max).contains(&n));
    let at_once = |effect: &Value, ms: &Value| effect == "sudden" && *ms == 0;
    if !METHODS.contains(&method) {
        return false;
    }
    match (method.strip_prefix("bg_").unwrap_or(method), params) {
        ("get_prop", names) => {
            !names.is_empty()
                && names.iter().all(|n| {
                    n.as_str().is_some_and(|n| {
                        [MAIN_PROPS, BACK_PROPS, MAIN_FLOW, BACK_FLOW, KIND_PROPS]
                            .iter()
                            .any(|l| l.contains(&n))
                    })
                })
        }
        ("set_scene", [kind, colour, bright]) if kind == "color" => {
            within(colour, 1, 0xFF_FFFF) && within(bright, 1, 100)
        }
        ("set_scene", [kind, kelvin, bright]) if kind == "ct" => {
            within(kelvin, 1700, 6500) && within(bright, 1, 100)
        }
        ("set_scene", [kind, hue, sat, bright]) if kind == "hsv" => {
            within(hue, 0, 359) && within(sat, 0, 100) && within(bright, 1, 100)
        }
        // A flow never ends by itself, and the state from before it follows its stop.
        ("set_scene", [kind, count, end, steps]) if kind == "cf" => {
            *count == 0 && *end == 0 && are_steps(steps)
        }
        ("start_cf", [count, end, steps]) => *count == 0 && *end == 0 && are_steps(steps),
        ("stop_cf", []) => true,
        ("set_rgb", [colour, effect, ms]) => within(colour, 1, 0xFF_FFFF) && at_once(effect, ms),
        ("set_bright", [bright, effect, ms]) => within(bright, 1, 100) && at_once(effect, ms),
        ("set_power", [on, effect, ms]) => (on == "on" || on == "off") && at_once(effect, ms),
        ("set_music", [off]) => *off == 0,
        ("set_music", [on, address, port]) => {
            *on == 1
                && address
                    .as_str()
                    .is_some_and(|a| a.parse::<Ipv4Addr>().is_ok())
                && within(port, 1, 65535)
        }
        _ => false,
    }
}

/// Whether this is the text of a flow's steps: for each its time, the kind "colour",
/// the colour and the brightness.
fn are_steps(text: &Value) -> bool {
    let text = text.as_str().unwrap_or_default();
    let numbers: Option<Vec<u32>> = text
        .split(',')
        .map(|n| n.parse().ok().filter(|_| !n.starts_with('+')))
        .collect();
    numbers.is_some_and(|all| {
        all.len() <= 4 * STEPS_MAX
            && all.chunks(4).all(|step| match step {
                [ms, kind, colour, bright] => {
                    (STEP_MS.0..=STEP_MS.1).contains(ms)
                        && *kind == 1
                        && (1..=0xFF_FFFF).contains(colour)
                        && (1..=100).contains(bright)
                }
                _ => false,
            })
    })
}

/// The one place a message is made. `None`: not one Candela sends.
fn command(id: u64, method: &str, params: &[Value]) -> Option<String> {
    allowed(method, params).then(|| {
        let params = Value::from(params.to_vec());
        format!("{{\"id\":{id},\"method\":\"{method}\",\"params\":{params}}}\r\n")
    })
}

/// A method with its parameters.
type Message = (String, Vec<Value>);

/// A colour as the lamp takes it: hue and saturation in one number, brightness 1 to
/// 100 on its own (section 7.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Look {
    colour: u32,
    bright: u8,
}

/// `None` for black, which can only be shown by switching the lamp off.
fn look(c: Rgb, part: Part) -> Option<Look> {
    let max = u32::from(c.r.max(c.g).max(c.b));
    if max == 0 {
        return None;
    }
    let up = |v: u8| (u32::from(v) * 255 + max / 2) / max;
    Some(Look {
        colour: match part {
            Part::White => 0xFF_FFFF,
            _ => up(c.r) << 16 | up(c.g) << 8 | up(c.b),
        },
        bright: ((max * 100 + 127) / 255).clamp(1, 100) as u8,
    })
}

/// The lamp may round a colour on its way through hue and saturation.
fn near(a: u32, b: u32) -> bool {
    [16, 8, 0]
        .iter()
        .all(|s| (a >> s & 0xFF).abs_diff(b >> s & 0xFF) <= 12)
}

/// What Candela has the lamp show.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Show {
    Off,
    Still(Look),
    /// A colour flow, by the text of its steps.
    Flow(String),
}

impl Show {
    fn of(c: Rgb, part: Part) -> Self {
        look(c, part).map_or(Show::Off, Show::Still)
    }

    /// Whether a lamp that says it shows this shows `other`.
    fn is_near(&self, other: &Show) -> bool {
        match (self, other) {
            (Show::Still(a), Show::Still(b)) => {
                near(a.colour, b.colour) && a.bright.abs_diff(b.bright) <= 1
            }
            _ => self == other,
        }
    }
}

/// A step of a flow: its share of the round, the colour the lamp fades to over that
/// time, and that colour's percent of the lighting's brightness.
type Shade = (u16, u32, u8);

/// Once through the hues.
const HUES: [Shade; 6] = [
    (1, 0xFF_0000, 100),
    (1, 0xFF_FF00, 100),
    (1, 0x00_FF00, 100),
    (1, 0x00_FFFF, 100),
    (1, 0x00_00FF, 100),
    (1, 0xFF_00FF, 100),
];
/// A flicker between red and orange, the example of section 6.1.
const FLAMES: [Shade; 6] = [
    (180, 0xFF_6A00, 90),
    (120, 0xFF_4500, 55),
    (240, 0xFF_8000, 100),
    (150, 0xFF_3300, 40),
    (210, 0xFF_6A00, 75),
    (90, 0xFF_4500, 45),
];

/// The flow that goes through `shades` once in `round` seconds.
fn flow(shades: &[Shade], round: f32, brightness: f32) -> Show {
    let whole: f64 = shades.iter().map(|s| f64::from(s.0)).sum();
    let at = |share: f64| (f64::from(round) * 1000.0 * share / whole).round() as u32;
    let mut passed = 0.0;
    let steps: Vec<String> = shades
        .iter()
        .map(|&(share, colour, percent)| {
            // From one full ms to the next, so the round takes just as long as it should.
            let from = at(passed);
            passed += f64::from(share);
            let ms = (at(passed) - from).clamp(STEP_MS.0, STEP_MS.1);
            let bright = (f32::from(percent) * brightness).round().clamp(1.0, 100.0) as u8;
            format!("{ms},1,{colour},{bright}")
        })
        .collect();
    Show::Flow(steps.join(","))
}

/// Which light of the lamp Candela drives (section 9).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    /// The lamp itself, in colour.
    Colour,
    /// The coloured background light; the white main light is left alone.
    Background,
    /// A white lamp: brightness only.
    White,
}

/// How a lamp is spoken to, by the methods it lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Speech {
    part: Part,
    /// Colour and brightness in one message.
    scene: bool,
    music: bool,
    /// It plays colour flows by itself.
    flow: bool,
}

impl Speech {
    fn of(methods: &[String]) -> Option<Self> {
        let has = |m: &str| methods.iter().any(|x| x == m);
        let part = if has("set_rgb") {
            Part::Colour
        } else if has("bg_set_rgb") {
            Part::Background
        } else if has("set_bright") {
            Part::White
        } else {
            return None;
        };
        let (scene, starts) = match part {
            Part::Colour => (has("set_scene"), has("start_cf")),
            Part::Background => (has("bg_set_scene"), has("bg_start_cf")),
            Part::White => (false, false),
        };
        Some(Self {
            part,
            scene,
            music: has("set_music"),
            flow: scene || starts,
        })
    }

    fn method(self, name: &str) -> String {
        match self.part {
            Part::Background => format!("bg_{name}"),
            _ => name.into(),
        }
    }

    fn power(self, on: bool) -> Message {
        let to = if on { "on" } else { "off" };
        (
            self.method("set_power"),
            vec![to.into(), "sudden".into(), 0.into()],
        )
    }

    fn bright(self, bright: u8) -> Message {
        (
            self.method("set_bright"),
            vec![bright.into(), "sudden".into(), 0.into()],
        )
    }

    /// The messages that show `show`; `on`: the lamp is on already.
    fn show(self, show: &Show, on: bool) -> Vec<Message> {
        let mut out = match show {
            Show::Off => return vec![self.power(false)],
            // The scene method also switches the lamp on.
            Show::Still(l) if self.scene => {
                return vec![(
                    self.method("set_scene"),
                    vec!["color".into(), l.colour.into(), l.bright.into()],
                )];
            }
            Show::Flow(steps) if self.scene => {
                return vec![(
                    self.method("set_scene"),
                    vec!["cf".into(), 0.into(), 0.into(), steps.as_str().into()],
                )];
            }
            Show::Still(l) if self.part == Part::White => vec![self.bright(l.bright)],
            Show::Still(l) => vec![
                (
                    self.method("set_rgb"),
                    vec![l.colour.into(), "sudden".into(), 0.into()],
                ),
                self.bright(l.bright),
            ],
            Show::Flow(steps) => vec![(
                self.method("start_cf"),
                vec![0.into(), 0.into(), steps.as_str().into()],
            )],
        };
        if !on {
            out.insert(0, self.power(true));
        }
        out
    }

    /// The messages that give back what the lamp showed (section 7.5).
    fn give_back(self, was: &State, on: bool) -> Vec<Message> {
        let mut out = Vec::new();
        if let Some(bright) = was.bright {
            let scene = |params: Vec<Value>| (self.method("set_scene"), params);
            match was.mode {
                Mode::Colour(colour) if self.part != Part::White => {
                    out = self.show(&Show::Still(Look { colour, bright }), on);
                }
                Mode::White(kelvin) if self.scene => {
                    out.push(scene(vec!["ct".into(), kelvin.into(), bright.into()]));
                }
                Mode::Hue(hue, sat) if self.scene => out.push(scene(vec![
                    "hsv".into(),
                    hue.into(),
                    sat.into(),
                    bright.into(),
                ])),
                // Section 6 has no message for a white or a hue without the scene
                // method: the brightness is what can be given back.
                _ => {
                    if !on {
                        out.push(self.power(true));
                    }
                    out.push(self.bright(bright));
                }
            }
        }
        if !was.on {
            out.push(self.power(false));
        }
        out
    }
}

/// What a lamp shows, by its `color_mode`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Colour(u32),
    White(u16),
    Hue(u16, u8),
    Unknown,
}

/// What a lamp says about itself.
#[derive(Clone, Debug, PartialEq, Eq)]
struct State {
    on: bool,
    mode: Mode,
    bright: Option<u8>,
    name: String,
    /// The app's automatic saving is off for sure.
    unsaved: bool,
}

impl State {
    /// Reads the answer to [`MAIN_PROPS`] or [`BACK_PROPS`]; `None` when the light
    /// isn't there: a property a lamp doesn't have is an empty text.
    fn parse(part: Part, got: &[String]) -> Option<Self> {
        let text = |i: usize| got.get(i).map_or("", String::as_str);
        let num = |i: usize| text(i).parse::<u32>().ok();
        let on = match text(6) {
            "on" => true,
            "off" => false,
            _ => return None,
        };
        if part != Part::White && num(1).is_none() {
            return None;
        }
        Some(Self {
            on,
            mode: match (num(0), num(1), num(2), num(3), num(4)) {
                (Some(1), Some(c @ 1..=0xFF_FFFF), ..) => Mode::Colour(c),
                (Some(2), _, Some(k @ 1700..=6500), ..) => Mode::White(k as u16),
                (Some(3), _, _, Some(h @ 0..=359), Some(s @ 0..=100)) => {
                    Mode::Hue(h as u16, s as u8)
                }
                _ => Mode::Unknown,
            },
            bright: num(5).filter(|b| (1..=100).contains(b)).map(|b| b as u8),
            name: text(7).trim().to_string(),
            unsaved: text(8) == "0",
        })
    }

    /// What Candela would call it, if it is something Candela could have set.
    fn shows(&self, part: Part) -> Option<Show> {
        let colour = match self.mode {
            _ if !self.on => return Some(Show::Off),
            _ if part == Part::White => 0xFF_FFFF,
            Mode::Colour(colour) => colour,
            _ => return None,
        };
        let bright = self.bright?;
        Some(Show::Still(Look { colour, bright }))
    }
}

/// What a lamp says of a flow.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Flowing {
    /// One runs: in the lamp's words, without blanks.
    Yes(String),
    No,
    /// It doesn't tell.
    Unknown,
}

impl Flowing {
    /// Reads the answer to [`MAIN_FLOW`] or [`BACK_FLOW`].
    fn parse(got: &[String]) -> Self {
        match got.first().map(String::as_str) {
            Some("1") => Flowing::Yes(got.get(1).map_or_else(String::new, |f| f.replace(' ', ""))),
            Some("0") => Flowing::No,
            _ => Flowing::Unknown,
        }
    }

    /// What Candela would call it: its words may start with the count and the end
    /// setting (the description doesn't say).
    fn shows(&self) -> Option<Show> {
        match self {
            Flowing::Yes(words) => {
                let steps = words.strip_prefix("0,0,").unwrap_or(words);
                Some(Show::Flow(steps.into()))
            }
            _ => None,
        }
    }
}

/// How long things take.
#[derive(Clone, Copy, Debug)]
struct Pace {
    /// For a connection or an answer.
    answer: Duration,
    /// Between messages on the control connection: 50 a minute, which leaves room
    /// for the few that start and end a session.
    gap: Duration,
    /// Between changes on the music connection.
    music_gap: Duration,
    /// For the lamp to open the music connection.
    music_wait: Duration,
    /// How long black stands before the lamp is switched off.
    dark: Duration,
    /// How long the lamp may take nothing on the music connection.
    stuck: Duration,
}

impl Pace {
    const DEFAULT: Pace = Pace {
        answer: Duration::from_secs(2),
        gap: Duration::from_millis(1200),
        music_gap: Duration::from_millis(100),
        music_wait: Duration::from_secs(5),
        dark: Duration::from_secs(2),
        stuck: Duration::from_secs(5),
    };
}

/// What the device wants of the lamp's threads, and what those learnt.
#[derive(Default)]
struct Queue {
    part: Option<Part>,
    want: Option<Show>,
    changed: Option<Instant>,
    /// Since when the lighting hasn't stood still.
    restless: Option<Instant>,
    /// What the lamp showed at the start, until something is wanted.
    found: Option<Show>,
    shown: Option<Show>,
    /// Effects may run: nothing the lamp gets is stored.
    free: bool,
    /// Only by the user's word ([`CONFIRM`]), not the lamp's: black is its faintest
    /// light, not off ([`Queue::instead`]).
    by_word: bool,
    /// The frame for the sleep: at once, on the connection that answers.
    urgent: bool,
    stop: bool,
    /// The number of the command under way, and its answer.
    asked: u64,
    answer: Option<Result<Vec<String>, String>>,
    /// Why the lamp counts as gone.
    dead: Option<String>,
    /// What Candela sent lately, for telling its changes from others'.
    sent: VecDeque<(Instant, Show)>,
    /// A flow may be running, Candela's or one from before.
    flow: bool,
    /// The lamp's words for the flow Candela started, once it was asked.
    words: Option<String>,
    /// When to ask it whether a flow runs, whether that question is under way, and when
    /// it was asked last.
    ask: Option<Instant>,
    asking: bool,
    flow_asked: Option<Instant>,
    /// A flow it doesn't take, and why.
    refused: Option<(Show, String)>,
    /// Somebody else changed the lamp.
    taken: bool,
    /// Why there is no music connection.
    slow: Option<String>,
}

impl Queue {
    /// The device wants something else shown.
    fn wanted(&mut self, show: Show) {
        let now = Instant::now();
        if self.changed.is_none_or(|c| now - c >= STANDS) {
            self.restless = Some(now);
        }
        self.changed = Some(now);
        // The lamp shows it already, and may store what it is told again.
        if self.found.take().is_some_and(|f| f.is_near(&show)) {
            self.note_sent(show.clone());
            self.shown = Some(show.clone());
        }
        self.want = Some(show);
    }

    /// What the lamp gets for `show`. Black on a lamp that is free only by the user's
    /// word (third check, question 15) is the last colour at its faintest: should the
    /// app's switch be on after all, switching off and on is stored at once, as often
    /// as an effect goes dark. Not for the sleep, which is the user's own choice, and
    /// off if no colour is known.
    fn instead(&self, show: Show) -> Show {
        if show != Show::Off || !self.by_word || self.urgent {
            return show;
        }
        [&self.want, &self.shown, &self.found]
            .into_iter()
            .find_map(|s| match s {
                Some(Show::Still(l)) => Some(Show::Still(Look { bright: 1, ..*l })),
                _ => None,
            })
            .unwrap_or(Show::Off)
    }

    /// What still has to go out.
    fn waiting(&self) -> Option<&Show> {
        let refused = self.refused.as_ref().map(|(show, _)| show);
        self.want
            .as_ref()
            .filter(|w| !self.taken && self.shown.as_ref() != Some(*w) && refused != Some(*w))
    }

    /// Candela's flow runs.
    fn runs(&self) -> bool {
        matches!(self.shown, Some(Show::Flow(_)))
    }

    /// The lamp shows what is wanted, or won't.
    fn settled(&self) -> bool {
        let sure = self.runs() || self.ask.is_none() && !self.asking;
        self.dead.is_some() || self.waiting().is_none() && sure
    }

    fn note_sent(&mut self, show: Show) {
        let now = Instant::now();
        while self.sent.len() > 1 && now.duration_since(self.sent[1].0) > LAG {
            self.sent.pop_front();
        }
        self.sent.push_back((now, show));
    }

    /// Takes the lamp's answer whether a flow runs; true when one runs that has to be
    /// stopped (section 6.1).
    fn heard_flow(&mut self, says: Flowing) -> bool {
        self.asking = false;
        match says {
            Flowing::Yes(words) if self.runs() => {
                self.taken |= *self.words.get_or_insert_with(|| words.clone()) != words;
            }
            // Somebody else ended it.
            Flowing::No if self.runs() => self.taken = true,
            Flowing::Yes(_) => {
                // The colour didn't end it, so it goes out once more after the stop.
                (self.shown, self.flow) = (None, false);
                return true;
            }
            Flowing::No | Flowing::Unknown => self.flow &= self.runs(),
        }
        false
    }

    /// Takes a report (section 12): a change Candela didn't make means that somebody
    /// took the lamp.
    fn reported(&mut self, props: &Map<String, Value>) {
        if self.foreign(props) {
            self.taken = true;
            return;
        }
        let light = match self.part {
            Some(Part::Background) => [&BACK_PROPS[..LIGHT_PROPS], BACK_FLOW],
            _ => [&MAIN_PROPS[..LIGHT_PROPS], MAIN_FLOW],
        }
        .concat();
        // A colour on the flow's way, or somebody else's: the lamp knows.
        if self.runs() && self.ask.is_none() && props.keys().any(|k| light.contains(&k.as_str())) {
            let now = Instant::now();
            self.ask = Some(self.flow_asked.map_or(now, |t| now.max(t + ASK_EVERY)));
        }
    }

    /// Whether a report tells for sure of a change Candela didn't make.
    fn foreign(&self, props: &Map<String, Value>) -> bool {
        let (Some(part), Some((last, _))) = (self.part, self.sent.back()) else {
            return false;
        };
        let name = |main: &'static str, back: &'static str| {
            if part == Part::Background { back } else { main }
        };
        let get = |key: &str| {
            let v = props.get(key)?;
            Some(v.as_str().map_or_else(|| v.to_string(), str::to_string))
        };
        let (mut on, mut off, mut flow) = (false, false, false);
        let mut recent: Vec<Look> = Vec::new();
        for (i, (_, show)) in self.sent.iter().enumerate() {
            // The newest always counts, and whatever still showed within the lag.
            if self
                .sent
                .get(i + 1)
                .is_none_or(|next| next.0.elapsed() <= LAG)
            {
                match show {
                    Show::Off => off = true,
                    Show::Still(look) => recent.push(*look),
                    Show::Flow(_) => flow = true,
                }
                on |= *show != Show::Off;
            }
        }
        match get(name("flowing", "bg_flowing")).as_deref() {
            Some("1") if !flow => return true,
            Some("0") if self.runs() && last.elapsed() > LAG => return true,
            _ => {}
        }
        match get(name("power", "bg_power")).as_deref() {
            Some("on") if !on => return true,
            Some("off") if !off => return true,
            _ => {}
        }
        if off || flow {
            // Switched lately: the lamp may tell of its values from before. A flow's
            // colours are its own.
            return false;
        }
        let bright = get(name("bright", "bg_bright")).and_then(|v| v.parse::<u8>().ok());
        if bright.is_some_and(|b| recent.iter().all(|l| l.bright.abs_diff(b) > 1)) {
            return true;
        }
        if part == Part::White {
            return false;
        }
        let mode = get(name("color_mode", "bg_lmode"));
        if last.elapsed() > LAG
            && (props.contains_key(name("ct", "bg_ct"))
                || mode.is_some_and(|m| m == "2" || m == "3"))
        {
            return true;
        }
        get(name("rgb", "bg_rgb"))
            .and_then(|v| v.parse::<u32>().ok())
            .is_some_and(|c| recent.iter().all(|l| !near(l.colour, c)))
    }

    /// Takes a line the lamp sent.
    fn heard(&mut self, line: &[u8]) {
        let Ok(Value::Object(m)) = serde_json::from_slice::<Value>(line) else {
            return;
        };
        if let Some(id) = m.get("id") {
            // A late answer doesn't count for the next command.
            if id.as_u64() != Some(self.asked) || self.answer.is_some() {
                return;
            }
            self.answer = match (m.get("result"), m.get("error")) {
                (Some(Value::Array(r)), _) => Some(Ok(r
                    .iter()
                    .map(|v| v.as_str().map_or_else(|| v.to_string(), str::to_string))
                    .collect())),
                (_, Some(e)) => Some(Err(e["message"]
                    .as_str()
                    .unwrap_or("no reason")
                    .to_string())),
                _ => None,
            };
        } else if m.get("method").is_some_and(|v| v == "props")
            && let Some(Value::Object(props)) = m.get("params")
        {
            self.reported(props);
        }
    }
}

struct Shared {
    queue: Mutex<Queue>,
    wake: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Why a command didn't work.
#[derive(Clone, Debug, PartialEq)]
enum Failed {
    /// The lamp said no.
    Refused(String),
    /// No answer, or the connection is lost.
    Gone(String),
}

impl std::fmt::Display for Failed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Failed::Refused(why) => write!(f, "it refuses a command ({why})"),
            Failed::Gone(why) => f.write_str(why),
        }
    }
}

/// The control connection: commands one at a time, each with its answer. A thread
/// reads what the lamp says; it ends with the connection.
struct Control {
    stream: TcpStream,
    shared: Arc<Shared>,
    id: u64,
    answer: Duration,
}

impl Control {
    fn open(to: SocketAddr, answer: Duration) -> Result<Self, String> {
        let stream = TcpStream::connect_timeout(&to, answer).map_err(|e| {
            format!(
                "it takes no connection: turn on LAN Control for it in the Yeelight app; if it is on, close other apps that use the lamp ({e})"
            )
        })?;
        let text = |e: std::io::Error| e.to_string();
        stream.set_nodelay(true).map_err(text)?;
        stream.set_write_timeout(Some(answer)).map_err(text)?;
        let _ = socket2::SockRef::from(&stream).set_tcp_keepalive(
            &socket2::TcpKeepalive::new()
                .with_time(Duration::from_secs(10))
                .with_interval(Duration::from_secs(5)),
        );
        let shared = Arc::new(Shared {
            queue: Mutex::new(Queue::default()),
            wake: Condvar::new(),
        });
        let (from, to) = (stream.try_clone().map_err(text)?, Arc::clone(&shared));
        std::thread::Builder::new()
            .name("net-yeelight-in".into())
            .spawn(move || listen(from, &to))
            .map_err(text)?;
        Ok(Self {
            stream,
            shared,
            id: 0,
            answer,
        })
    }

    fn ask(&mut self, method: &str, params: &[Value]) -> Result<Vec<String>, Failed> {
        self.id += 1;
        let text = command(self.id, method, params)
            .ok_or_else(|| Failed::Refused(format!("{method} isn't one Candela sends")))?;
        {
            let mut q = self.shared.lock();
            q.asked = self.id;
            q.answer = None;
        }
        self.stream
            .write_all(text.as_bytes())
            .map_err(|e| Failed::Gone(format!("the connection broke ({e})")))?;
        let q = self.shared.lock();
        let (mut q, _) = self
            .shared
            .wake
            .wait_timeout_while(q, self.answer, |q| q.answer.is_none() && q.dead.is_none())
            .unwrap_or_else(|e| e.into_inner());
        match q.answer.take() {
            Some(answer) => answer.map_err(Failed::Refused),
            None => Err(Failed::Gone(
                q.dead.clone().unwrap_or_else(|| "it doesn't answer".into()),
            )),
        }
    }

    fn ask_all(&mut self, messages: &[Message]) -> Result<(), Failed> {
        messages
            .iter()
            .try_for_each(|(m, p)| self.ask(m, p).map(|_| ()))
    }

    fn props(&mut self, names: &[&str]) -> Result<Vec<String>, Failed> {
        let names: Vec<Value> = names.iter().map(|n| Value::from(*n)).collect();
        self.ask("get_prop", &names)
    }

    fn state(&mut self, part: Part) -> Result<State, String> {
        let names = if part == Part::Background {
            BACK_PROPS
        } else {
            MAIN_PROPS
        };
        let got = self.props(names).map_err(|e| e.to_string())?;
        State::parse(part, &got)
            .ok_or_else(|| "it isn't the kind of lamp Candela read there: read it again".into())
    }

    /// Whether a flow runs; an error when the lamp is gone.
    fn flowing(&mut self, part: Part) -> Result<Flowing, String> {
        let names = if part == Part::Background {
            BACK_FLOW
        } else {
            MAIN_FLOW
        };
        match self.props(names) {
            Ok(got) => Ok(Flowing::parse(&got)),
            Err(Failed::Refused(_)) => Ok(Flowing::Unknown),
            Err(Failed::Gone(why)) => Err(why),
        }
    }

    /// Stops a flow; an error when the lamp is gone. One that runs no more may be
    /// refused.
    fn stop_flow(&mut self, speech: Speech) -> Result<(), String> {
        match self.ask(&speech.method("stop_cf"), &[]) {
            Err(Failed::Gone(why)) => Err(why),
            _ => Ok(()),
        }
    }
}

impl Drop for Control {
    fn drop(&mut self) {
        let _ = self.stream.shutdown(Shutdown::Both);
    }
}

fn listen(mut from: TcpStream, shared: &Shared) {
    let mut line: Vec<u8> = Vec::new();
    let mut buf = [0u8; 4096];
    loop {
        let n = match from.read(&mut buf) {
            Ok(n) if n > 0 => n,
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            _ => break,
        };
        for b in &buf[..n] {
            if *b == b'\n' {
                shared.lock().heard(&line);
                shared.wake.notify_all();
                line.clear();
            } else if line.len() < LINE_MAX {
                line.push(*b);
            }
        }
    }
    shared
        .lock()
        .dead
        .get_or_insert_with(|| "it closed the connection".into());
    shared.wake.notify_all();
}

/// The connection the lamp opened: commands without answers, never queued.
struct Music {
    stream: TcpStream,
    id: u64,
    /// The rest of a change the lamp took only a part of.
    rest: Vec<u8>,
    /// Since when it takes nothing.
    full: Option<Instant>,
}

impl Music {
    /// Asks the lamp to connect to this PC and waits for it (section 7.4).
    fn open(control: &mut Control, wait: Duration) -> Result<Self, String> {
        let text = |e: std::io::Error| e.to_string();
        let (IpAddr::V4(here), IpAddr::V4(lamp)) = (
            control.stream.local_addr().map_err(text)?.ip(),
            control.stream.peer_addr().map_err(text)?.ip(),
        ) else {
            return Err("its fast connection needs an IPv4 address".into());
        };
        let listener = TcpListener::bind((here, 0)).map_err(text)?;
        listener.set_nonblocking(true).map_err(text)?;
        let port = listener.local_addr().map_err(text)?.port();
        control
            .ask(
                "set_music",
                &[1.into(), here.to_string().into(), port.into()],
            )
            .map_err(|e| e.to_string())?;
        let until = Instant::now() + wait;
        while Instant::now() < until {
            match listener.accept() {
                // Only the lamp's own connection.
                Ok((stream, from)) if from.ip() == IpAddr::V4(lamp) => {
                    return Self::on(stream).map_err(text);
                }
                Ok(_) => {}
                Err(_) => {
                    let q = control.shared.lock();
                    if q.stop || q.dead.is_some() {
                        break;
                    }
                    let _ = control
                        .shared
                        .wake
                        .wait_timeout(q, Duration::from_millis(20));
                }
            }
        }
        // It may still try: say that it needn't.
        let _ = control.ask("set_music", &[0.into()]);
        Err("its connection to this PC didn't arrive, allow Candela in the firewall".into())
    }

    fn on(stream: TcpStream) -> std::io::Result<Self> {
        stream.set_nonblocking(true)?;
        stream.set_nodelay(true)?;
        // A lamp that falls behind shows it soon.
        let _ = socket2::SockRef::from(&stream).set_send_buffer_size(4096);
        Ok(Self {
            stream,
            id: 0,
            rest: Vec::new(),
            full: None,
        })
    }

    /// Sends the messages of one change; false when the lamp has no room for them
    /// now, an error when the connection is lost.
    fn send(&mut self, messages: &[Message], stuck: Duration) -> Result<bool, String> {
        let mut text = Vec::new();
        for (method, params) in messages {
            self.id += 1;
            let m = command(self.id, method, params)
                .ok_or_else(|| format!("{method} isn't one Candela sends"))?;
            text.extend_from_slice(m.as_bytes());
        }
        // Nothing comes back here but the end of the connection.
        match self.stream.read(&mut [0; 256]) {
            Ok(0) => return Err("it closed its fast connection".into()),
            Err(e) if !matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => {
                return Err(e.to_string());
            }
            _ => {}
        }
        if self.push()? {
            let whole = text.len();
            self.rest = text;
            self.push()?;
            if self.rest.len() < whole {
                self.full = None;
                return Ok(true);
            }
            self.rest.clear();
        }
        if self.full.get_or_insert_with(Instant::now).elapsed() > stuck {
            return Err("it takes no more on its fast connection".into());
        }
        Ok(false)
    }

    /// Writes what is left; true when nothing is.
    fn push(&mut self) -> Result<bool, String> {
        while !self.rest.is_empty() {
            match self.stream.write(&self.rest) {
                Ok(0) => return Err("it closed its fast connection".into()),
                Ok(n) => {
                    self.rest.drain(..n);
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => return Ok(false),
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) => return Err(e.to_string()),
            }
        }
        Ok(true)
    }
}

/// The lamp's connections, and what Candela did with it.
struct Session {
    control: Control,
    music: Option<Music>,
    /// The lamp is on, as far as Candela knows.
    on: bool,
    /// Candela changed something.
    touched: bool,
}

impl Session {
    /// Asks whether a flow runs, and stops one that a colour should have ended: true
    /// when there was one. An error when the lamp is gone.
    fn ask_flow(&mut self, speech: Speech) -> Result<bool, String> {
        let shared = Arc::clone(&self.control.shared);
        {
            let mut q = shared.lock();
            (q.ask, q.asking, q.flow_asked) = (None, true, Some(Instant::now()));
        }
        let says = self.control.flowing(speech.part)?;
        let stop = shared.lock().heard_flow(says);
        if stop {
            // It then shows what it did before the flow, off perhaps.
            self.on = false;
            self.control.stop_flow(speech)?;
        }
        Ok(stop)
    }
}

/// What the lamp's thread does next.
#[derive(Debug, PartialEq)]
enum Step {
    Wait(Option<Instant>),
    Show(Show),
    OpenMusic,
    /// Asks whether a flow runs.
    Ask,
}

/// When the lamp may be written.
struct Due {
    control: Instant,
    music: Instant,
    /// The music connection is open.
    open: bool,
}

fn next_step(q: &Queue, due: &Due, pace: &Pace, now: Instant) -> Step {
    let at = |when: Instant, step: Step| {
        if now >= when {
            step
        } else {
            Step::Wait(Some(when))
        }
    };
    let want = q.waiting();
    if let Some(want) = want.filter(|_| q.urgent) {
        return Step::Show(want.clone());
    }
    // Whether the last flow ended comes before the next colour, whether it still runs
    // only matters while it stays.
    let ask = q.ask.filter(|_| !q.taken && (want.is_none() || !q.runs()));
    if let Some(when) = ask {
        let when = if q.urgent { now } else { when.max(due.control) };
        return at(when, Step::Ask);
    }
    let Some(want) = want else {
        return Step::Wait(None);
    };
    if !q.free || matches!(want, Show::Flow(_)) {
        return at(due.control, Step::Show(want.clone()));
    }
    let next = if due.open { due.music } else { due.control };
    match want {
        // Black that lasts is the lamp switched off; until then its faintest light.
        Show::Off => {
            let off = (q.changed.unwrap_or(now) + pace.dark).max(due.control);
            match q.shown {
                Some(Show::Still(l)) if l.bright > 1 && due.open && now < off => {
                    at(next, Step::Show(Show::Still(Look { bright: 1, ..l })))
                }
                _ => at(off, Step::Show(Show::Off)),
            }
        }
        // Faster than the control connection may carry.
        _ if !due.open
            && now < next
            && q.slow.is_none()
            && !q.flow
            && q.shown != Some(Show::Off) =>
        {
            Step::OpenMusic
        }
        want => at(next, Step::Show(want.clone())),
    }
}

/// Shows the newest frame until the device lets go or the lamp is gone.
fn run(mut s: Session, speech: Speech, pace: Pace) -> Session {
    let shared = Arc::clone(&s.control.shared);
    let start = Instant::now();
    let mut due = Due {
        control: start,
        music: start,
        open: false,
    };
    let (mut refused, mut lost) = (0, 0);
    loop {
        due.open = s.music.is_some();
        let (step, quiet) = {
            let mut q = shared.lock();
            loop {
                if q.stop || q.dead.is_some() {
                    return s;
                }
                // Effects end for whoever took the lamp, once they mustn't run any
                // more, and before a frame that has to arrive.
                let quiet = q.taken || q.urgent || !q.free;
                let now = Instant::now();
                let until = match next_step(&q, &due, &pace, now) {
                    Step::Wait(_) if quiet && due.open => break (Step::Wait(None), true),
                    Step::Wait(until) => until,
                    step => {
                        let alone = matches!(step, Step::Show(Show::Off | Show::Flow(_)));
                        break (step, quiet || alone);
                    }
                };
                q = match until {
                    None => shared.wake.wait(q).unwrap_or_else(|e| e.into_inner()),
                    Some(until) => shared
                        .wake
                        .wait_timeout(q, until.saturating_duration_since(now))
                        .map_or_else(|e| e.into_inner().0, |(q, _)| q),
                };
            }
        };
        if quiet && s.music.take().is_some() {
            due.control = Instant::now() + pace.gap;
            // Some lamps refuse this though it worked.
            if let Err(Failed::Gone(why)) = s.control.ask("set_music", &[0.into()]) {
                shared.lock().dead.get_or_insert(why);
                return s;
            }
        }
        let show = match step {
            Step::Wait(_) => continue,
            Step::OpenMusic => {
                due.control += pace.gap;
                match Music::open(&mut s.control, pace.music_wait) {
                    Ok(m) => s.music = Some(m),
                    Err(why) => shared.lock().slow = Some(why),
                }
                continue;
            }
            Step::Ask => {
                let now = Instant::now();
                match s.ask_flow(speech) {
                    // One message, or two.
                    Ok(stopped) => due.control = now + pace.gap * (1 + u32::from(stopped)),
                    Err(why) => {
                        shared.lock().dead.get_or_insert(why);
                    }
                }
                shared.wake.notify_all();
                continue;
            }
            Step::Show(show) => show,
        };
        let now = Instant::now();
        let messages = speech.show(&show, s.on);
        {
            let mut q = shared.lock();
            if q.flow && q.sent.is_empty() {
                // Somebody's flow showed until now.
                q.note_sent(Show::Flow(String::new()));
            }
            q.note_sent(show.clone());
        }
        s.touched = true;
        if let Some(m) = &mut s.music {
            due.music = now + pace.music_gap;
            match m.send(&messages, pace.stuck) {
                Ok(true) => shared.lock().shown = Some(show),
                Ok(false) => {}
                Err(why) => {
                    lost += 1;
                    s.music = None;
                    let mut q = shared.lock();
                    q.shown = None;
                    if lost >= LOST_MAX {
                        q.slow = Some(why);
                    }
                }
            }
            continue;
        }
        due.control = now + pace.gap * messages.len() as u32;
        let result = s.control.ask_all(&messages);
        let mut q = shared.lock();
        match result {
            Ok(()) => {
                (refused, q.refused) = (0, None);
                s.on = show != Show::Off;
                q.ask = match show {
                    Show::Off => None,
                    // It should have ended the flow.
                    Show::Still(_) => q.flow.then_some(now),
                    Show::Flow(_) => {
                        (q.flow, q.words) = (true, None);
                        Some(now + LAG)
                    }
                };
                q.shown = Some(show);
            }
            Err(e) => {
                refused += 1;
                match e {
                    Failed::Refused(_) if refused < REFUSED_MAX => {}
                    // A lamp that doesn't take this flow still takes colours.
                    Failed::Refused(why) if matches!(show, Show::Flow(_)) => {
                        (refused, q.refused) = (0, Some((show, why)));
                    }
                    e => {
                        q.dead.get_or_insert(e.to_string());
                    }
                }
            }
        }
        drop(q);
        shared.wake.notify_all();
    }
}

/// The thread of a running lamp.
struct Link {
    shared: Arc<Shared>,
    thread: Option<std::thread::JoinHandle<Session>>,
}

impl Link {
    /// Ends the thread and hands over what it leaves.
    fn finish(mut self) -> Option<Session> {
        self.end();
        self.thread.take()?.join().ok()
    }

    fn end(&self) {
        self.shared.lock().stop = true;
        self.shared.wake.notify_all();
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        self.end();
    }
}

/// What a lamp said in the search.
#[derive(Clone, Debug, PartialEq)]
struct Said {
    at: SocketAddr,
    id: String,
    model: String,
    firmware: Option<String>,
    name: String,
    methods: Vec<String>,
}

/// Reads an answer to the search that came from `from`.
fn parse_said(text: &[u8], from: IpAddr) -> Option<Said> {
    let text = std::str::from_utf8(text).ok()?;
    let mut lines = text.split("\r\n");
    if !lines.next()?.starts_with("HTTP/1.1 200") {
        return None;
    }
    let headers: BTreeMap<String, &str> = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim()))
        .collect();
    let get = |k: &str| headers.get(k).copied().unwrap_or_default();
    let at: SocketAddr = get("location").strip_prefix("yeelight://")?.parse().ok()?;
    let id = get("id").trim_start_matches("0x");
    // An answer tells of its sender, not of somebody else.
    if at.ip() != from
        || at.port() == 0
        || id.is_empty()
        || !id.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return None;
    }
    Some(Said {
        at,
        id: format!("yeelight:{}", id_part(id)),
        model: get("model").chars().take(64).collect(),
        firmware: Some(get("fw_ver").to_string()).filter(|f| !f.is_empty()),
        name: get("name").to_string(),
        methods: get("support")
            .split_whitespace()
            .filter(|m| METHODS.contains(m))
            .map(str::to_string)
            .collect(),
    })
}

/// What a model is called (section 2).
fn model_name(model: &str) -> &'static str {
    let starts = |all: &[&str]| all.iter().any(|p| model.starts_with(p));
    if starts(&["color"]) {
        "Yeelight colour bulb"
    } else if starts(&["strip"]) {
        "Yeelight light strip"
    } else if starts(&["bslamp"]) {
        "Yeelight bedside lamp"
    } else if starts(&["ceil"]) {
        "Yeelight ceiling light"
    } else if starts(&["ct", "mono"]) {
        "Yeelight white bulb"
    } else {
        "Yeelight lamp"
    }
}

/// Searches for `wait`, or until the lamp that is `wanted` has answered.
fn ask_around(
    target: SocketAddr,
    from: &[Ipv4Addr],
    wait: Duration,
    wanted: impl Fn(&Said) -> bool,
) -> Result<Vec<Said>, String> {
    let socket = crate::senders::Senders::bind(from).map_err(|e| e.to_string())?;
    socket.set_multicast_ttl_v4(1);
    socket.set_read_timeout(Duration::from_millis(50));
    let mut out: Vec<Said> = Vec::new();
    let mut buf = [0u8; 4096];
    let started = Instant::now();
    let mut asked = 0;
    while started.elapsed() < wait {
        // Twice: datagrams get lost.
        if asked < 2 && started.elapsed() >= wait / 3 * asked {
            asked += 1;
            socket.send_to(SEARCH.as_bytes(), target);
        }
        let Ok((n, from)) = socket.recv_from(&mut buf) else {
            continue;
        };
        let Some(said) = parse_said(&buf[..n], from.ip()) else {
            continue;
        };
        if wanted(&said) {
            out.push(said);
            break;
        }
        if out.len() < crate::MAX_FOUND && !out.iter().any(|s| s.id == said.id) {
            out.push(said);
        }
    }
    Ok(out)
}

/// What the lamp at `to` says in the search, if it answers.
fn who_is_at(to: SocketAddr, target: SocketAddr, wait: Duration) -> Option<Said> {
    ask_around(target, &[], wait, |s| s.at == to)
        .unwrap_or_default()
        .into_iter()
        .find(|s| s.at == to)
}

/// Searches the network for Yeelight lamps for `wait`.
pub(crate) fn discover(wait: Duration, from: &[Ipv4Addr]) -> Search {
    search(SEARCH_AT.into(), wait, from)
}

fn search(target: SocketAddr, wait: Duration, from: &[Ipv4Addr]) -> Search {
    let mut out = Search::default();
    let said = match ask_around(target, from, wait, |_| false) {
        Ok(said) => said,
        Err(e) => {
            out.notes
                .push(format!("Candela can't search for Yeelight lamps: {e}"));
            return out;
        }
    };
    for s in said {
        let name = if s.name.is_empty() {
            model_name(&s.model).to_string()
        } else {
            s.name
        };
        if Speech::of(&s.methods).is_none() {
            out.notes.push(format!(
                "{name:?} takes no colour or brightness over the network."
            ));
            continue;
        }
        out.found.push(Found {
            kind: NetKind::Yeelight,
            host: s.at.ip().to_string(),
            port: (s.at.port() != PORT).then_some(s.at.port()),
            name,
            model: s.model,
            id: Some(s.id),
        });
    }
    out
}

/// Asks the lamp at `host` what it is.
pub fn read(host: &str, port: u16) -> Result<NetLight, String> {
    read_with(host, port, None, SEARCH_AT.into(), Pace::DEFAULT)
}

/// Reads a saved lamp again: one no search reaches keeps what it said before.
pub(crate) fn reread(saved: &NetLight) -> Result<NetLight, String> {
    read_with(
        &saved.host,
        saved.port(),
        Some(saved),
        SEARCH_AT.into(),
        Pace::DEFAULT,
    )
}

fn read_with(
    host: &str,
    port: u16,
    saved: Option<&NetLight>,
    target: SocketAddr,
    pace: Pace,
) -> Result<NetLight, String> {
    let at = |e: String| format!("the Yeelight lamp at {host:?}: {e}");
    let to = resolve(host, port)?;
    let mut control = Control::open(to, pace.answer).map_err(at)?;
    let said = who_is_at(to, target, pace.answer);
    // A lamp added by its address stays known by it.
    let by_address = saved.filter(|l| l.id.starts_with(BY_ADDRESS));
    let saved = saved.filter(|_| said.is_none());
    let methods = match (&said, saved) {
        (Some(s), _) => s.methods.clone(),
        (None, Some(l)) if !l.layout.methods.is_empty() => l.layout.methods.clone(),
        _ => guess_methods(&mut control).map_err(|e| at(e.to_string()))?,
    };
    let speech = Speech::of(&methods)
        .ok_or_else(|| at("it takes no colour or brightness over the network".into()))?;
    let state = control.state(speech.part).map_err(at)?;
    let model = said
        .as_ref()
        .map(|s| s.model.clone())
        .or_else(|| saved.map(|l| l.model.clone()))
        .unwrap_or_default();
    let id = match (&said, by_address.or(saved)) {
        (_, Some(l)) => l.id.clone(),
        (Some(s), None) => s.id.clone(),
        (None, None) => format!("{BY_ADDRESS}{}", id_part(host)),
    };
    let name = [
        said.as_ref().map(|s| s.name.clone()),
        Some(state.name),
        saved.map(|l| l.name.clone()),
    ]
    .into_iter()
    .flatten()
    .find(|n| !n.is_empty())
    .unwrap_or_else(|| model_name(&model).to_string());
    Ok(NetLight {
        id,
        kind: NetKind::Yeelight,
        host: host.trim().to_string(),
        port: (port != PORT).then_some(port),
        name,
        model,
        firmware: said
            .and_then(|s| s.firmware)
            .or_else(|| saved.and_then(|l| l.firmware.clone())),
        token: None,
        layout: Layout {
            leds: 1,
            methods,
            ..Default::default()
        },
        hue: None,
    })
}

/// The methods of a lamp no search reaches, by the properties it has: one it
/// doesn't have is an empty text. Only the plainest are taken for granted.
fn guess_methods(control: &mut Control) -> Result<Vec<String>, Failed> {
    let got = control.props(KIND_PROPS)?;
    let has = |i: usize| got.get(i).is_some_and(|v| !v.is_empty());
    let mut out: Vec<&str> = if has(0) {
        vec!["set_rgb", "set_bright", "set_power"]
    } else if has(1) {
        vec!["bg_set_rgb", "bg_set_bright", "bg_set_power"]
    } else if has(2) {
        vec!["set_bright", "set_power"]
    } else {
        Vec::new()
    };
    if has(3) {
        out.push("set_music");
    }
    Ok(out.into_iter().map(str::to_string).collect())
}

/// A Yeelight lamp.
pub struct Yeelight {
    light: NetLight,
    info: DeviceInfo,
    zones: Vec<ZoneInfo>,
    speech: Speech,
    pace: Pace,
    /// Where the search goes.
    search_at: SocketAddr,
    /// It is the lamp the user added, as far as Candela knows: false once it didn't
    /// answer the search, and for one known by its address only.
    known: bool,
    /// The user says the app's automatic saving is off.
    confirmed: bool,
    /// The lamp says so.
    unsaved: bool,
    before: Option<State>,
    link: Option<Link>,
    refind: Refind,
}

impl Yeelight {
    /// Opens the lamp as the settings have it: nothing is sent until it starts.
    pub fn open(light: &NetLight) -> Result<Self, String> {
        let speech = Speech::of(&light.layout.methods)
            .ok_or("what this lamp can do isn't known: add it again")?;
        Ok(Self {
            info: DeviceInfo {
                id: light.id.clone(),
                name: if light.name.is_empty() {
                    model_name(&light.model).into()
                } else {
                    light.name.clone()
                },
                vendor: "Yeelight".into(),
                kind: if light.model.starts_with("strip") {
                    DeviceKind::LedStrip
                } else {
                    DeviceKind::Other
                },
                driver: "yeelight".into(),
                location: match light.port {
                    Some(p) => format!("{}:{p}", light.host),
                    None => light.host.clone(),
                },
                serial: light
                    .id
                    .strip_prefix("yeelight:")
                    .filter(|i| !i.starts_with("at-"))
                    .map(str::to_string),
                firmware: light.firmware.clone(),
                product: None,
            },
            zones: vec![ZoneInfo::new(
                match speech.part {
                    Part::Background => "Background light",
                    _ => "Light",
                },
                1,
                ZoneLayout::Single,
            )],
            speech,
            pace: Pace::DEFAULT,
            search_at: SEARCH_AT.into(),
            known: !light.id.starts_with(BY_ADDRESS),
            confirmed: false,
            unsaved: false,
            before: None,
            link: None,
            refind: Refind::new(),
            light: light.clone(),
        })
    }

    /// Nothing the lamp gets is stored in it (section 7.6): the lamp says so, or the
    /// user does of this very lamp.
    fn free(&self) -> bool {
        self.unsaved || (self.confirmed && self.known)
    }

    /// Free by the user's word alone: the lamp didn't say that it stores nothing.
    fn by_word(&self) -> bool {
        self.free() && !self.unsaved
    }

    fn by_address(&self) -> bool {
        self.light.id.starts_with(BY_ADDRESS)
    }

    /// Asks which lamp answers at `to`; another one than the saved is refused.
    fn check_who(&mut self, to: SocketAddr) -> DeviceResult<()> {
        if self.by_address() {
            return Ok(());
        }
        let said = who_is_at(to, self.search_at, self.pace.answer);
        self.known = said.is_some();
        match said {
            Some(s) if s.id != self.light.id => {
                let name = if s.name.is_empty() {
                    s.id.trim_start_matches("yeelight:")
                } else {
                    &s.name
                };
                Err(DeviceError::Protocol(format!(
                    "another Yeelight lamp ({name:?}) answers at {:?} now; add this lamp again with its new address",
                    self.light.host
                )))
            }
            Some(_) => Ok(()),
            None => {
                tracing::info!(
                    "{:?}: it doesn't answer the search, so it isn't sure which lamp it is",
                    self.info.name
                );
                Ok(())
            }
        }
    }

    /// An error once the lamp is gone.
    fn alive(&self) -> DeviceResult<()> {
        let Some(link) = &self.link else {
            return Ok(());
        };
        match &link.shared.lock().dead {
            Some(why) => {
                tracing::info!("{:?}: {why}", self.info.name);
                Err(DeviceError::Disconnected)
            }
            None => Ok(()),
        }
    }

    /// Leaves it to the lamp's thread to show this.
    fn show(&self, show: Show) -> DeviceResult<()> {
        self.alive()?;
        if let Some(link) = &self.link {
            let mut q = link.shared.lock();
            let show = q.instead(show);
            if q.want.as_ref() != Some(&show) {
                q.wanted(show);
                drop(q);
                link.shared.wake.notify_all();
            }
        }
        Ok(())
    }

    /// Waits until the lamp shows what is wanted, but not for long.
    fn wait(&self) {
        if let Some(link) = &self.link {
            link.shared.wake.notify_all();
            let q = link.shared.lock();
            let _ = link
                .shared
                .wake
                .wait_timeout_while(q, self.pace.answer * 2, |q| !q.settled());
        }
    }
}

impl Device for Yeelight {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }

    fn capabilities(&self) -> Capabilities {
        let free = self.free();
        let mut caps = if free {
            Capabilities::live(10.0)
        } else {
            // Asked now and then whether the lamp is still there: no frame may come for
            // hours.
            Capabilities::still(STANDS).with_keepalive(Duration::from_secs(10))
        };
        caps = caps.with_note("Experimental: not yet tried on a real lamp.");
        match self.speech.part {
            Part::Colour => {}
            Part::Background => {
                caps =
                    caps.with_note("Candela drives the background light only, not the main light.");
            }
            Part::White => {
                caps = caps.with_note("The lamp has no colours: Candela sets its brightness.");
            }
        }
        if !free {
            let shows = if self.speech.flow {
                "Still colours or an effect of its own"
            } else {
                "Still colours only"
            };
            // How to get all effects.
            let more = if self.by_address() {
                "add it again from the search"
            } else if self.confirmed {
                "hand it back and take it back: it didn't answer the search"
            } else {
                "turn off \"Save light state automatically\" in the Yeelight app, then turn on \"Automatic saving is off\" here"
            };
            caps = caps.with_note(format!(
                "{shows}: it may store every change. For all effects, {more}."
            ));
        } else {
            // "0" from the lamp isn't proof either (third check, question 16).
            caps = caps.with_note(NOTE_KEEP_OFF);
            if self.by_word() {
                caps = caps.with_note(NOTE_FAINTEST);
            }
        }
        caps
    }

    fn own_effects(&self) -> Vec<OwnEffect> {
        if !self.speech.flow {
            return Vec::new();
        }
        vec![
            OwnEffect::new("Breathing", OwnKind::Breathing, 2),
            OwnEffect::new("Colour cycle", OwnKind::Cycle, 0),
            OwnEffect::new("Fire", OwnKind::Fire, 0),
        ]
    }

    fn options(&self) -> Vec<DeviceOption> {
        // Nobody can say it of whichever lamp answers at an address.
        if self.by_address() {
            return Vec::new();
        }
        vec![
            DeviceOption::boolean(
                CONFIRM,
                "Automatic saving is off",
                "Turn this on only after you turned off \"Save light state automatically\" for this lamp in the Yeelight app. While that is on, the lamp stores each colour, and effects would wear out its memory. Candela never changes the app's switch.",
                self.confirmed,
                false,
            )
            .in_group(OPTION_GROUP_OUTPUT),
        ]
    }

    fn set_option(&mut self, key: &str, value: &Value) -> DeviceResult<()> {
        let option = self
            .options()
            .into_iter()
            .find(|o| o.key == key)
            .ok_or_else(|| DeviceError::Unsupported(format!("no option {key}")))?;
        self.confirmed = option.check(value)? == json!(true);
        if let Some(link) = &self.link {
            let mut q = link.shared.lock();
            (q.free, q.by_word) = (self.free(), self.by_word());
            drop(q);
            link.shared.wake.notify_all();
        }
        Ok(())
    }

    fn start(&mut self) -> DeviceResult<()> {
        self.link = None;
        self.refind.starting(&mut self.light);
        let name = self.info.name.clone();
        let failed = |e: String| DeviceError::Io(format!("{name:?}: {e}"));
        let to = resolve(&self.light.host, self.light.port()).map_err(DeviceError::Io)?;
        let part = self.speech.part;
        let open = || {
            let mut control = Control::open(to, self.pace.answer)?;
            let state = control.state(part)?;
            let flowing = match self.speech.flow {
                true => control.flowing(part)?,
                false => Flowing::Unknown,
            };
            Ok((control, state, flowing))
        };
        // Once more on a new connection (section 8).
        let (control, state, flowing) = open().or_else(|_: String| open()).map_err(failed)?;
        self.check_who(to)?;
        self.unsaved = state.unsaved;
        let shared = Arc::clone(&control.shared);
        {
            let mut q = shared.lock();
            q.part = Some(part);
            (q.free, q.by_word) = (self.free(), self.by_word());
            q.slow = (!self.speech.music).then(|| "it has no fast connection".into());
            q.found = flowing
                .shows()
                .filter(|_| state.on)
                .or_else(|| state.shows(part));
            if let Flowing::Yes(words) = flowing {
                (q.flow, q.words) = (true, Some(words));
            }
            if !state.on {
                q.note_sent(Show::Off);
            }
        }
        let session = Session {
            control,
            music: None,
            on: state.on,
            // The lamp was lost before it got back what it showed.
            touched: self.before.is_some(),
        };
        self.before.get_or_insert(state);
        let (speech, pace) = (self.speech, self.pace);
        let thread = std::thread::Builder::new()
            .name(format!("net-{}", self.light.id))
            .spawn(move || run(session, speech, pace))
            .map_err(|e| DeviceError::Io(e.to_string()))?;
        self.link = Some(Link {
            shared,
            thread: Some(thread),
        });
        self.refind.started();
        Ok(())
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        let first = colors.first().copied().unwrap_or(Rgb::BLACK);
        self.show(Show::of(first, self.speech.part))
    }

    fn play_own(&mut self, play: &OwnPlay) -> DeviceResult<()> {
        let part = self.speech.part;
        let colours = play.colours.iter().filter_map(|c| look(*c, part));
        let mut colours = colours.map(|l| (1, l.colour, l.bright));
        let effect = self.own_effects().into_iter().find(|e| e.id == play.id);
        let shades = match effect.map(|e| e.kind) {
            Some(OwnKind::Breathing) => match (colours.next(), colours.next()) {
                (Some(one), Some(other)) => vec![one, other],
                // As dark as the lamp can.
                (Some(one), None) => vec![one, (1, one.1, 0)],
                _ => Vec::new(),
            },
            Some(OwnKind::Cycle) => HUES.to_vec(),
            Some(OwnKind::Fire) => FLAMES.to_vec(),
            _ => {
                return Err(DeviceError::Unsupported(format!("no effect {}", play.id)));
            }
        };
        self.show(if shades.is_empty() {
            Show::Off
        } else {
            flow(&shades, play.round, play.brightness)
        })?;
        // It may be for the sleep, and the service may end right after.
        self.wait();
        self.alive()
    }

    fn keepalive(&mut self) -> DeviceResult<()> {
        self.alive()
    }

    fn resend(&self) -> Resend {
        // The lamp keeps its colour and answers, and each message may be stored.
        Resend::NEVER
    }

    fn lost_because(&self) -> Option<String> {
        self.link.as_ref()?.shared.lock().dead.clone()
    }

    fn warning(&self) -> Option<String> {
        let q = self.link.as_ref()?.shared.lock();
        if q.taken {
            return Some(crate::TAKEN.into());
        }
        if let Some((_, why)) = q
            .refused
            .as_ref()
            .filter(|(show, _)| q.want.as_ref() == Some(show))
        {
            return Some(format!(
                "The lamp refuses this effect of its own ({why}). Choose \"Main colour\" for it."
            ));
        }
        let within = |since: Option<Instant>, d| since.is_some_and(|t: Instant| t.elapsed() < d);
        let moving = q.free && within(q.changed, STANDS) && !within(q.restless, RESTLESS);
        q.slow
            .as_ref()
            .filter(|_| moving)
            .map(|why| format!("The lamp changes only about once a second: {why}."))
    }

    fn show_sleep(&mut self, show: &SleepShow<'_>) -> DeviceResult<()> {
        // The lamp keeps what it shows. The service may end right after, so it goes
        // out now, on the connection that answers.
        if let Some(link) = &self.link {
            link.shared.lock().urgent = true;
        }
        candela_core::sleep::show_as_frames(self, show)?;
        self.wait();
        Ok(())
    }

    fn stop(&mut self) -> DeviceResult<()> {
        let Some(mut s) = self.link.take().and_then(Link::finish) else {
            return Ok(());
        };
        let (dead, taken, flow) = {
            let q = s.control.shared.lock();
            (q.dead.is_some(), q.taken, q.flow)
        };
        if dead {
            // Given back once it answers again and Candela lets go then.
            if !s.touched || taken {
                self.before = None;
            }
            return Ok(());
        }
        if s.music.take().is_some() {
            // Some lamps refuse this though it worked.
            let _ = s.control.ask("set_music", &[0.into()]);
        }
        // Whoever took the lamp keeps what they set.
        let Some(before) = self.before.take().filter(|_| s.touched && !taken) else {
            return Ok(());
        };
        let speech = self.speech;
        let mut given = s.control.ask_all(&speech.give_back(&before, s.on));
        // A flow that this didn't end is stopped, and the lamp told once more.
        if given.is_ok()
            && flow
            && matches!(s.control.flowing(speech.part), Ok(Flowing::Yes(_)))
            && s.control.stop_flow(speech).is_ok()
        {
            given = s.control.ask_all(&speech.give_back(&before, false));
        }
        if let Err(e) = given {
            tracing::debug!("{:?}: giving back what it showed: {e}", self.info.name);
            self.before = Some(before);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::net::UdpSocket;

    const RED: Rgb = Rgb::new(255, 0, 0);
    const FAST: Pace = Pace {
        answer: Duration::from_millis(500),
        gap: Duration::from_millis(40),
        music_gap: Duration::from_millis(5),
        music_wait: Duration::from_millis(400),
        dark: Duration::from_millis(80),
        stuck: Duration::from_millis(500),
    };

    fn cmd(id: u64, method: &str, params: Value) -> Option<String> {
        command(id, method, params.as_array().unwrap())
    }

    fn methods(all: &[&str]) -> Vec<String> {
        all.iter().map(|m| m.to_string()).collect()
    }

    fn colour_lamp() -> Vec<String> {
        methods(&[
            "get_prop",
            "set_rgb",
            "set_bright",
            "set_power",
            "set_scene",
            "set_music",
        ])
    }

    #[test]
    fn messages_are_the_golden_packets_byte_for_byte() {
        assert_eq!(SEARCH.len(), 88);
        assert_eq!(&SEARCH.as_bytes()[..5], [0x4D, 0x2D, 0x53, 0x45, 0x41]);
        assert_eq!(
            &SEARCH.as_bytes()[82..],
            [0x6C, 0x62, 0x0D, 0x0A, 0x0D, 0x0A]
        );
        let speech = Speech::of(&colour_lamp()).unwrap();
        let shown = |id, c: Rgb| {
            let (m, p) = speech.show(&Show::of(c, Part::Colour), true).swap_remove(0);
            command(id, &m, &p).unwrap()
        };
        assert_eq!(
            shown(1, RED),
            "{\"id\":1,\"method\":\"set_scene\",\"params\":[\"color\",16711680,100]}\r\n"
        );
        assert_eq!(
            shown(2, Rgb::new(0, 64, 128)),
            "{\"id\":2,\"method\":\"set_scene\",\"params\":[\"color\",33023,50]}\r\n"
        );
        assert_eq!(
            cmd(3, "set_music", json!([1, "192.0.2.10", 50000])).unwrap(),
            "{\"id\":3,\"method\":\"set_music\",\"params\":[1,\"192.0.2.10\",50000]}\r\n"
        );
        assert_eq!(
            cmd(4, "set_music", json!([0])).unwrap(),
            "{\"id\":4,\"method\":\"set_music\",\"params\":[0]}\r\n"
        );
        assert_eq!(
            shown(5, Rgb::BLACK),
            "{\"id\":5,\"method\":\"set_power\",\"params\":[\"off\",\"sudden\",0]}\r\n"
        );
        assert_eq!(
            cmd(6, "get_prop", json!(["power", "bright", "save_state"])).unwrap(),
            "{\"id\":6,\"method\":\"get_prop\",\"params\":[\"power\",\"bright\",\"save_state\"]}\r\n"
        );
        let told = |id, listed: &[&str], show: &Show| {
            let all = Speech::of(&methods(listed)).unwrap().show(show, true);
            assert_eq!(all.len(), 1);
            command(id, &all[0].0, &all[0].1).unwrap()
        };
        let breathing = flow(&[(1, 16711680, 100), (1, 16711680, 0)], 4.0, 1.0);
        assert_eq!(
            told(8, &["set_rgb", "set_scene"], &breathing),
            "{\"id\":8,\"method\":\"set_scene\",\"params\":[\"cf\",0,0,\"2000,1,16711680,100,2000,1,16711680,1\"]}\r\n"
        );
        assert_eq!(
            told(9, &["set_rgb", "set_scene"], &flow(&HUES, 12.0, 1.0)),
            "{\"id\":9,\"method\":\"set_scene\",\"params\":[\"cf\",0,0,\"2000,1,16711680,100,2000,1,16776960,100,2000,1,65280,100,2000,1,65535,100,2000,1,255,100,2000,1,16711935,100\"]}\r\n"
        );
        assert_eq!(
            cmd(10, "stop_cf", json!([])).unwrap(),
            "{\"id\":10,\"method\":\"stop_cf\",\"params\":[]}\r\n"
        );
        assert_eq!(
            told(11, &["set_rgb", "start_cf"], &breathing),
            "{\"id\":11,\"method\":\"start_cf\",\"params\":[0,0,\"2000,1,16711680,100,2000,1,16711680,1\"]}\r\n"
        );
    }

    #[test]
    fn a_round_takes_as_long_as_it_should() {
        let steps = |show: Show| {
            let Show::Flow(text) = show else { panic!() };
            assert!(are_steps(&text.as_str().into()), "{text}");
            let all: Vec<u32> = text.split(',').map(|n| n.parse().unwrap()).collect();
            all.chunks(4).map(|s| (s[0], s[3])).collect::<Vec<_>>()
        };
        let breath: [Shade; 2] = [(1, 255, 100), (1, 65280, 60)];
        for ms in [100, 101, 990, 1000, 2500, 7777, 60_001, 1_080_000] {
            let round = ms as f32 / 1000.0;
            for shades in [&breath[..], &HUES, &FLAMES] {
                let all = steps(flow(shades, round, 0.5));
                assert_eq!(all.len(), shades.len());
                let sum: u32 = all.iter().map(|s| s.0).sum();
                // A lamp fades for 50 ms at the least.
                if shades.len() == 2 || ms >= 990 {
                    assert_eq!(sum, ms);
                } else {
                    assert_eq!(sum, 300);
                }
            }
        }
        // The longest and the shortest that may be asked for, and hardly any light.
        for shades in [&breath[..], &HUES, &FLAMES] {
            assert!(
                steps(flow(shades, 3600.0, 1.0))
                    .iter()
                    .all(|s| s.0 <= 540_000)
            );
            assert!(
                steps(flow(shades, 0.05, 0.001))
                    .iter()
                    .all(|s| *s == (50, 1))
            );
        }
        assert_eq!(steps(flow(&breath, 2.0, 0.5)), [(1000, 50), (1000, 30)]);
        // The example of section 6.1.
        assert_eq!(
            flow(&FLAMES, 0.99, 1.0),
            Show::Flow("180,1,16738816,90,120,1,16729344,55,240,1,16744448,100,150,1,16724736,40,210,1,16738816,75,90,1,16729344,45".into())
        );
    }

    #[test]
    fn answers_refusals_and_reports_are_told_apart() {
        let mut q = Queue {
            asked: 6,
            ..Default::default()
        };
        // A late answer and a report don't count.
        q.heard(b"{\"id\":5,\"result\":[\"ok\"]}\r");
        q.heard(b"{\"method\":\"props\",\"params\":{\"power\":\"off\"}}\r");
        assert_eq!(q.answer, None);
        q.heard(b"{\"id\":6,\"result\":[\"on\",\"100\",\"1\"]}\r");
        assert_eq!(q.answer, Some(Ok(methods(&["on", "100", "1"]))));
        q = Queue {
            asked: 7,
            ..Default::default()
        };
        q.heard(b"{\"id\":7,\"error\":{\"code\":-1,\"message\":\"unsupported method\"}}\r");
        assert_eq!(q.answer, Some(Err("unsupported method".into())));
        for junk in [&b"\xff\xfe"[..], b"[]", b"{", b"{\"id\":7}"] {
            q.heard(junk);
        }
    }

    #[test]
    fn nothing_but_section_6_can_be_made() {
        // Every forbidden name of section 11, with parameters a lamp would take.
        for name in [
            "set_default",
            "bg_set_default",
            "set_name",
            "cron_add",
            "cron_del",
            "cron_get",
            "set_ps",
            "set_adjust",
            "bg_set_adjust",
            "adjust_bright",
            "adjust_ct",
            "adjust_color",
            "toggle",
            "bg_toggle",
            "dev_toggle",
            "bg_get_prop",
            "bg_set_music",
            "",
        ] {
            for params in [
                json!([]),
                json!([0]),
                json!([1]),
                json!([0, 5]),
                json!(["off", "sudden", 0]),
                json!(["power"]),
                json!([1, "192.0.2.10", 50000]),
            ] {
                assert_eq!(cmd(1, name, params), None, "{name}");
            }
        }
        for (name, params) in [
            // The scene that switches off later.
            ("set_scene", json!(["auto_delay_off", 50, 5])),
            ("set_scene", json!(["color", 65280, 70, 1])),
            ("set_scene", json!(["color", 0, 70])),
            ("set_scene", json!(["color", 65280, 0])),
            ("set_scene", json!(["ct", 1000, 50])),
            ("set_rgb", json!([255, "smooth", 5])),
            ("set_rgb", json!([255])),
            ("set_bright", json!([101, "sudden", 0])),
            ("set_power", json!(["toggle", "sudden", 0])),
            ("set_power", json!(["on", "sudden", 0, 5])),
            ("set_music", json!([1, "a name", 50000])),
            ("set_music", json!([1, "192.0.2.10", 0])),
            ("get_prop", json!([])),
            ("get_prop", json!(["secret"])),
        ] {
            assert_eq!(cmd(1, name, params.clone()), None, "{name} {params}");
        }
        // Flows go on until the lamp gets something else, with colours only.
        let step = "500,1,255,100";
        let steps = |n: usize| vec![step; n].join(",");
        let made = |count: Value, end: Value, steps: &str| {
            let scene = json!(["cf", count, end, steps]);
            let all = [
                cmd(1, "set_scene", scene.clone()),
                cmd(1, "bg_set_scene", scene),
                cmd(1, "start_cf", json!([count, end, steps])),
                cmd(1, "bg_start_cf", json!([count, end, steps])),
            ];
            assert!(all.iter().all(|m| m.is_some() == all[0].is_some()));
            all[0].is_some()
        };
        assert!(made(0.into(), 0.into(), step) && made(0.into(), 0.into(), &steps(9)));
        for (count, end) in [(1, 0), (0, 1), (0, 2), (4, 1), (-1, 0)] {
            assert!(!made(count.into(), end.into(), step), "{count} {end}");
        }
        assert!(!made("0".into(), 0.into(), step) && !made(0.into(), Value::Null, step));
        for bad in [
            "",
            &steps(10),
            "49,1,255,100",
            "540001,1,255,100",
            "500,2,4000,100",
            "500,7,0,0",
            "500,1,0,100",
            "500,1,16777216,100",
            "500,1,255,0",
            "500,1,255,101",
            "500,1,255,-1",
            "500,1,255",
            "500,1,255,100,",
            "500,1,255,100,500",
            "500, 1, 255, 100",
            "+500,1,255,100",
        ] {
            assert!(!made(0.into(), 0.into(), bad), "{bad}");
        }
        for (name, params) in [
            ("stop_cf", json!([0])),
            ("start_cf", json!([])),
            ("start_cf", json!([0, 0])),
            ("start_cf", json!([0, 0, [500, 1, 255, 100]])),
            ("start_cf", json!([0, 0, step, 0])),
            ("set_scene", json!(["cf", 0, 0])),
            ("set_scene", json!(["cf", 0, 0, step, 0])),
        ] {
            assert_eq!(cmd(1, name, params.clone()), None, "{name} {params}");
        }
        // Whatever the driver makes for any colour, lamp and state is allowed.
        for speech in [
            Speech::of(&colour_lamp()).unwrap(),
            Speech::of(&methods(&["set_rgb", "set_bright", "set_power"])).unwrap(),
            Speech::of(&methods(&["bg_set_rgb", "bg_set_scene", "set_bright"])).unwrap(),
            Speech::of(&methods(&["set_bright", "set_power", "set_scene"])).unwrap(),
        ] {
            for v in 0..=255u8 {
                for c in [
                    Rgb::new(v, 0, 1),
                    Rgb::new(v, v, v),
                    Rgb::new(1, 255 - v, v),
                ] {
                    for on in [false, true] {
                        for (m, p) in speech.show(&Show::of(c, speech.part), on) {
                            assert!(allowed(&m, &p), "{m} {p:?}");
                        }
                        let colour = look(c, speech.part).map_or(1, |l| l.colour);
                        let shades = [(1, colour, v % 101), (3, 0xFF_FFFF, 0)];
                        let flow = flow(&shades, f32::from(v) * 14.0 + 0.05, 0.3);
                        for (m, p) in speech.show(&flow, on) {
                            assert!(allowed(&m, &p), "{m} {p:?}");
                        }
                    }
                }
            }
            for mode in [
                Mode::Colour(1),
                Mode::White(1700),
                Mode::Hue(359, 100),
                Mode::Unknown,
            ] {
                for (was_on, on) in [(true, true), (true, false), (false, true), (false, false)] {
                    let was = State {
                        on: was_on,
                        mode,
                        bright: Some(1),
                        name: String::new(),
                        unsaved: false,
                    };
                    let all = speech.give_back(&was, on);
                    assert!(all.iter().all(|(m, p)| allowed(m, p)), "{all:?}");
                    // Off goes last.
                    assert_eq!(all.last().unwrap().1[0] == "off", !was_on);
                }
            }
        }
    }

    #[test]
    fn a_lamp_is_told_by_its_methods() {
        let part = |m: &[&str]| Speech::of(&methods(m)).map(|s| (s.part, s.scene));
        assert_eq!(
            part(&["set_scene", "set_rgb", "set_bright"]),
            Some((Part::Colour, true))
        );
        assert_eq!(part(&["set_rgb"]), Some((Part::Colour, false)));
        assert_eq!(
            part(&["set_scene", "set_bright", "bg_set_rgb", "bg_set_scene"]),
            Some((Part::Background, true))
        );
        // A white lamp's scene method takes no colour.
        assert_eq!(
            part(&["set_scene", "set_bright"]),
            Some((Part::White, false))
        );
        assert_eq!(part(&["get_prop", "set_power"]), None);
        let flow = |m: &[&str]| Speech::of(&methods(m)).unwrap().flow;
        assert!(flow(&["set_rgb", "set_scene"]) && flow(&["set_rgb", "start_cf"]));
        assert!(flow(&["bg_set_rgb", "bg_set_scene"]) && flow(&["bg_set_rgb", "bg_start_cf"]));
        // Not the white main light's, nor a white lamp's.
        assert!(!flow(&["bg_set_rgb", "set_scene", "start_cf"]));
        assert!(!flow(&["set_bright", "set_scene", "start_cf"]) && !flow(&["set_rgb"]));
        let answer = |location: &str, id: &str| {
            format!(
                "HTTP/1.1 200 OK\r\nCache-Control: max-age=3600\r\nLocation: {location}\r\nid: {id}\r\nmodel: color\r\nfw_ver: 18\r\nSUPPORT: get_prop set_default set_power toggle set_rgb set_scene set_name\r\npower: on\r\nname: \r\n\r\n"
            )
        };
        let from: IpAddr = [192, 0, 2, 20].into();
        let ok = answer("yeelight://192.0.2.20:55443", "0x000000000015243f");
        let said = parse_said(ok.as_bytes(), from).unwrap();
        assert_eq!(said.id, "yeelight:000000000015243f");
        assert_eq!(said.firmware.as_deref(), Some("18"));
        assert_eq!(
            said.methods,
            ["get_prop", "set_power", "set_rgb", "set_scene"]
        );
        for bad in [
            answer("yeelight://192.0.2.99:55443", "0x15"),
            answer("http://192.0.2.20:55443", "0x15"),
            answer("yeelight://192.0.2.20:55443", "a/b"),
            answer("yeelight://192.0.2.20:55443", ""),
            ok.replace("HTTP/1.1 200 OK", "NOTIFY * HTTP/1.1"),
        ] {
            assert_eq!(parse_said(bad.as_bytes(), from), None, "{bad}");
        }
    }

    #[test]
    fn only_others_changes_are_foreign() {
        let foreign = |q: &Queue, props: Value| q.foreign(props.as_object().unwrap());
        let mut q = Queue {
            part: Some(Part::Colour),
            ..Default::default()
        };
        assert!(!foreign(&q, json!({"power": "off"})), "nothing sent yet");
        q.note_sent(Show::of(RED, Part::Colour));
        q.note_sent(Show::of(Rgb::new(0, 0, 128), Part::Colour));
        for own in [
            json!({"power": "on", "bright": "100", "rgb": "16711680"}),
            json!({"bright": 50, "rgb": 255}),
            json!({"rgb": "16515844"}),
            json!({"music_on": "1"}),
            json!({"bg_power": "off", "color_mode": "1"}),
        ] {
            assert!(!foreign(&q, own.clone()), "{own}");
        }
        for other in [
            json!({"power": "off"}),
            json!({"bright": "20"}),
            json!({"rgb": "65280"}),
            json!({"flowing": "1"}),
        ] {
            assert!(foreign(&q, other.clone()), "{other}");
        }
        // Long after the last change, a white is somebody else's.
        assert!(!foreign(&q, json!({"ct": "4000"})));
        q.sent = VecDeque::from([(Instant::now() - LAG * 2, Show::of(RED, Part::Colour))]);
        assert!(foreign(&q, json!({"ct": "4000"})));
        assert!(!foreign(&q, json!({"rgb": "16711680"})));
        q.note_sent(Show::Off);
        assert!(!foreign(&q, json!({"power": "off"})));
        // The background light is looked at alone.
        q.part = Some(Part::Background);
        assert!(!foreign(&q, json!({"flowing": "1", "ct": "3000"})));
        assert!(foreign(&q, json!({"bg_flowing": "1"})));
    }

    /// What becomes of a lamp's next change on its way.
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    enum Way {
        #[default]
        Fine,
        Lost,
        AnswerLost,
    }

    /// How a lamp behaves.
    #[derive(Default)]
    struct Ways {
        next: Way,
        /// A colour doesn't end a flow.
        holds_flows: bool,
        /// It takes no flow of more steps.
        most_steps: Option<usize>,
        /// What it showed before the flow.
        before: BTreeMap<String, String>,
    }

    /// A stand-in lamp: answers on a port of its own, notes every message, keeps what
    /// it is told and reports what changed.
    #[derive(Clone)]
    struct Lamp {
        at: SocketAddr,
        heard: Arc<Mutex<Vec<(char, Value)>>>,
        control: Arc<Mutex<Option<TcpStream>>>,
        props: Arc<Mutex<BTreeMap<String, String>>>,
        ways: Arc<Mutex<Ways>>,
        /// Whether it opens the music connection it is asked for.
        plays: bool,
    }

    impl Lamp {
        fn new(plays: bool, props: &[(&str, &str)]) -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let lamp = Self {
                at: listener.local_addr().unwrap(),
                heard: Default::default(),
                control: Default::default(),
                props: Arc::new(Mutex::new(
                    props
                        .iter()
                        .map(|(k, v)| (k.to_string(), v.to_string()))
                        .collect(),
                )),
                ways: Default::default(),
                plays,
            };
            let l = lamp.clone();
            std::thread::spawn(move || {
                for stream in listener.incoming().flatten() {
                    let l = l.clone();
                    std::thread::spawn(move || l.serve(stream));
                }
            });
            lamp
        }

        fn colour(plays: bool, save: &str) -> Self {
            Self::new(
                plays,
                &[
                    ("color_mode", "2"),
                    ("rgb", "255"),
                    ("ct", "4000"),
                    ("hue", "0"),
                    ("sat", "0"),
                    ("bright", "80"),
                    ("power", "on"),
                    ("music_on", "0"),
                    ("flowing", "0"),
                    ("save_state", save),
                ],
            )
        }

        /// Does what it is told, and reports what that changed.
        fn obey(&self, m: &Value) -> Result<(), &'static str> {
            let method = m["method"].as_str().unwrap();
            let (light, name) = match method.strip_prefix("bg_") {
                Some(name) => ("bg_", name),
                None => ("", method),
            };
            let text = |v: &Value| v.as_str().map_or_else(|| v.to_string(), str::to_string);
            let p: Vec<String> = m["params"].as_array().unwrap().iter().map(text).collect();
            let p: Vec<&str> = p.iter().map(String::as_str).collect();
            let mut ways = self.ways.lock().unwrap();
            let mut props = self.props.lock().unwrap();
            let flows = props
                .get(&format!("{light}flowing"))
                .is_some_and(|f| f == "1");
            let ended = if flows && ways.holds_flows { "1" } else { "0" };
            let flow = |steps: &str| format!("0,0,{steps}");
            let steps = match (name, &p[..]) {
                ("set_scene", ["cf", _, _, steps]) | ("start_cf", [_, _, steps]) => Some(*steps),
                _ => None,
            };
            if let Some(steps) = steps {
                if ways
                    .most_steps
                    .is_some_and(|most| steps.split(',').count() > 4 * most)
                {
                    return Err("invalid params");
                }
                if !flows {
                    ways.before = props.clone();
                }
            }
            let new: Vec<(&str, String)> = match (name, &p[..]) {
                ("set_scene", ["color", colour, bright]) => vec![
                    ("power", "on".into()),
                    ("mode", "1".into()),
                    ("rgb", colour.to_string()),
                    ("bright", bright.to_string()),
                    ("flowing", ended.into()),
                ],
                ("set_scene", ["ct", kelvin, bright]) => vec![
                    ("power", "on".into()),
                    ("mode", "2".into()),
                    ("ct", kelvin.to_string()),
                    ("bright", bright.to_string()),
                    ("flowing", ended.into()),
                ],
                ("set_scene", ["cf", _, _, steps]) => vec![
                    ("power", "on".into()),
                    ("flowing", "1".into()),
                    ("flow_params", flow(steps)),
                ],
                ("start_cf", [_, _, steps]) => {
                    assert_eq!(props[&format!("{light}power")], "on");
                    vec![("flowing", "1".into()), ("flow_params", flow(steps))]
                }
                ("stop_cf", []) => {
                    *props = ways.before.clone();
                    vec![("flowing", "0".into())]
                }
                ("set_rgb", [colour, ..]) => vec![
                    ("mode", "1".into()),
                    ("rgb", colour.to_string()),
                    ("flowing", ended.into()),
                ],
                ("set_bright", [bright, ..]) => vec![("bright", bright.to_string())],
                ("set_power", [on, ..]) => vec![("power", on.to_string())],
                _ => vec![],
            };
            let mut changed = Map::new();
            for (key, value) in new {
                let key = match key {
                    "mode" if light.is_empty() => "color_mode".to_string(),
                    "mode" => "bg_lmode".to_string(),
                    key => format!("{light}{key}"),
                };
                if props.get(&key) != Some(&value) {
                    changed.insert(key.clone(), value.clone().into());
                    props.insert(key, value);
                }
            }
            drop((ways, props));
            if !changed.is_empty() {
                self.report(changed.into());
            }
            Ok(())
        }

        fn set(&self, key: &str, value: &str) {
            self.props.lock().unwrap().insert(key.into(), value.into());
        }

        fn ways(&self) -> MutexGuard<'_, Ways> {
            self.ways.lock().unwrap()
        }

        fn serve(&self, stream: TcpStream) {
            *self.control.lock().unwrap() = Some(stream.try_clone().unwrap());
            let mut out = stream.try_clone().unwrap();
            // The answer doesn't wait until the report has arrived.
            out.set_nodelay(true).unwrap();
            for line in BufReader::new(stream).lines() {
                let Ok(line) = line else { return };
                let m: Value = serde_json::from_str(&line).unwrap();
                let reads = m["method"] == "get_prop";
                let way = match reads {
                    true => Way::Fine,
                    false => std::mem::take(&mut self.ways().next),
                };
                if way == Way::Lost {
                    continue;
                }
                self.heard.lock().unwrap().push(('c', m.clone()));
                let answer = if reads {
                    let props = self.props.lock().unwrap();
                    let names = m["params"].as_array().unwrap();
                    let all = names
                        .iter()
                        .map(|n| props.get(n.as_str().unwrap()).cloned().unwrap_or_default());
                    json!({"id": m["id"], "result": all.collect::<Vec<_>>()})
                } else {
                    match self.obey(&m) {
                        Ok(()) => json!({"id": m["id"], "result": ["ok"]}),
                        Err(why) => {
                            json!({"id": m["id"], "error": {"code": -1, "message": why}})
                        }
                    }
                };
                if way == Way::Fine {
                    // One line at a time.
                    let _control = self.control.lock().unwrap();
                    let _ = out.write_all(format!("{answer}\r\n").as_bytes());
                }
                if m["method"] == "set_music" && m["params"][0] == 1 && self.plays {
                    let to = (
                        m["params"][1].as_str().unwrap().to_string(),
                        m["params"][2].as_u64().unwrap() as u16,
                    );
                    let lamp = self.clone();
                    std::thread::spawn(move || {
                        let music = TcpStream::connect((to.0.as_str(), to.1)).unwrap();
                        for line in BufReader::new(music).lines().map_while(Result::ok) {
                            let m: Value = serde_json::from_str(&line).unwrap();
                            lamp.heard.lock().unwrap().push(('m', m.clone()));
                            lamp.obey(&m).unwrap();
                        }
                    });
                }
            }
        }

        fn report(&self, params: Value) {
            let line = json!({"method": "props", "params": params});
            if let Some(control) = self.control.lock().unwrap().as_mut() {
                let _ = control.write_all(format!("{line}\r\n").as_bytes());
            }
        }

        /// It loses its connection.
        fn hang_up(&self) {
            let control = self.control.lock().unwrap().take().unwrap();
            control.shutdown(Shutdown::Both).unwrap();
        }

        /// What it heard since the last look, without the reads.
        fn take(&self) -> Vec<(char, String, Value)> {
            std::mem::take(&mut *self.heard.lock().unwrap())
                .into_iter()
                .filter(|(_, m)| m["method"] != "get_prop")
                .map(|(on, m)| {
                    (
                        on,
                        m["method"].as_str().unwrap().to_string(),
                        m["params"].clone(),
                    )
                })
                .collect()
        }

        /// How often it was asked for its flow since the last look at what it heard.
        fn asked(&self) -> usize {
            let heard = self.heard.lock().unwrap();
            let names = |m: &Value| m["params"][0].as_str().unwrap_or_default().to_string();
            heard
                .iter()
                .filter(|(_, m)| names(m).ends_with("flowing"))
                .count()
        }

        /// Its device; the lamp answers the search.
        fn device(&self, methods: Vec<String>) -> Yeelight {
            let light = NetLight {
                id: "yeelight:15243f".into(),
                kind: NetKind::Yeelight,
                host: "127.0.0.1".into(),
                port: Some(self.at.port()),
                name: "Desk".into(),
                model: "color".into(),
                firmware: None,
                token: None,
                layout: Layout {
                    leds: 1,
                    methods,
                    ..Default::default()
                },
                hue: None,
            };
            let mut dev = Yeelight::open(&light).unwrap();
            dev.pace = FAST;
            dev.search_at = answering(vec![(self.at.port(), "0x15243f".into())]);
            dev
        }
    }

    /// Where the search finds these lamps on 127.0.0.1, by their ports and ids.
    fn answering(lamps: Vec<(u16, String)>) -> SocketAddr {
        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
        let at = socket.local_addr().unwrap();
        std::thread::spawn(move || {
            let mut buf = [0; 200];
            loop {
                // A search that ended doesn't take its answer any more: Windows says so
                // in the next read, and more searches may follow.
                let Ok((n, from)) = socket.recv_from(&mut buf) else {
                    continue;
                };
                if &buf[..n] != SEARCH.as_bytes() {
                    continue;
                }
                for (port, id) in &lamps {
                    let text = format!(
                        "HTTP/1.1 200 OK\r\nLocation: yeelight://127.0.0.1:{port}\r\nid: {id}\r\nmodel: stripe\r\nfw_ver: 45\r\nsupport: get_prop set_rgb set_scene set_bright set_music set_power\r\nname: Shelf\r\n\r\n"
                    );
                    let _ = socket.send_to(text.as_bytes(), from);
                }
            }
        });
        at
    }

    /// A search nobody answers; the socket keeps its port open.
    fn deaf() -> (UdpSocket, SocketAddr) {
        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
        let at = socket.local_addr().unwrap();
        (socket, at)
    }

    fn until(mut what: impl FnMut() -> bool) {
        let end = Instant::now() + Duration::from_secs(30);
        while !what() {
            assert!(Instant::now() < end, "it took too long");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn shown(dev: &Yeelight) -> bool {
        let q = dev.link.as_ref().unwrap().shared.lock();
        q.want == q.shown
    }

    /// Half a second of an effect.
    fn effect(dev: &mut Yeelight) {
        for i in 0..100u8 {
            dev.write_frame(&[Rgb::new(255, i, 100 - i)]).unwrap();
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// A minute passes: what was sent is long ago, and a question to the lamp is due.
    fn later(dev: &Yeelight) {
        let link = dev.link.as_ref().unwrap();
        let mut q = link.shared.lock();
        let minute = Duration::from_secs(60);
        for (at, _) in &mut q.sent {
            *at = at.checked_sub(minute).unwrap();
        }
        q.flow_asked = q.flow_asked.map(|at| at.checked_sub(minute).unwrap());
        q.ask = q.ask.map(|_| Instant::now());
        drop(q);
        link.shared.wake.notify_all();
    }

    /// Starts it and has it play this until the lamp has told in its words what it plays.
    fn play_on(dev: &mut Yeelight, effect: &OwnPlay) {
        dev.start().unwrap();
        dev.play_own(effect).unwrap();
        later(dev);
        until(|| dev.link.as_ref().unwrap().shared.lock().words.is_some());
        assert_eq!(dev.warning(), None);
    }

    /// Waits until nothing is left to send or to ask, a flow's first question aside.
    fn settle(dev: &Yeelight) {
        until(|| dev.link.as_ref().unwrap().shared.lock().settled());
    }

    fn still(dev: &Yeelight) -> bool {
        dev.capabilities().output.still().is_some()
    }

    fn play(id: &str, colours: &[Rgb], round: f32, brightness: f32) -> OwnPlay {
        OwnPlay {
            id: id.into(),
            colours: colours.to_vec(),
            round,
            reverse: false,
            brightness,
        }
    }

    type Heard = (char, String, Value);

    fn colour(number: u32, bright: u8) -> Heard {
        let params = json!(["color", number, bright]);
        ('c', "set_scene".into(), params)
    }

    fn flows(steps: &str) -> Heard {
        ('c', "set_scene".into(), json!(["cf", 0, 0, steps]))
    }

    /// What the stand-in showed at first.
    fn its_white() -> Heard {
        ('c', "set_scene".into(), json!(["ct", 4000, 80]))
    }

    const RED_BREATH: &str = "2000,1,16711680,100,2000,1,16711680,1";
    const HUES_12S: &str = "2000,1,16711680,100,2000,1,16776960,100,2000,1,65280,100,2000,1,65535,100,2000,1,255,100,2000,1,16711935,100";

    #[test]
    fn a_lamp_that_may_store_gets_each_show_once() {
        // The switch is on, and a lamp that doesn't say.
        for save in ["1", ""] {
            let lamp = Lamp::colour(true, save);
            let mut dev = lamp.device(colour_lamp());
            assert!(still(&dev), "until it is certain");
            dev.start().unwrap();
            let caps = dev.capabilities();
            assert!(still(&dev));
            assert_eq!(caps.notes.len(), 2);
            assert!(caps.notes[1].contains("Automatic saving is off"));
            dev.write_frame(&[RED]).unwrap();
            settle(&dev);
            // Nothing more goes out, however often the frame comes.
            for _ in 0..30 {
                dev.write_frame(&[RED]).unwrap();
                std::thread::sleep(Duration::from_millis(5));
            }
            assert_eq!(lamp.take(), [colour(16711680, 100)]);
            // The last of a few in a row stays, and the fast connection isn't needed.
            for n in 0..20u8 {
                dev.write_frame(&[Rgb::new(0, 255, n * 12)]).unwrap();
            }
            settle(&dev);
            let heard = lamp.take();
            assert!(heard.len() <= 3, "{heard:?}");
            assert_eq!(heard.last(), Some(&colour(0x00_FFE4, 100)));
            // Its white comes back.
            dev.stop().unwrap();
            assert_eq!(lamp.take(), [its_white()]);
        }
    }

    #[test]
    fn its_own_effects_follow_each_other_and_a_colour_ends_them() {
        let lamp = Lamp::colour(true, "1");
        let mut dev = lamp.device(colour_lamp());
        let own = dev.own_effects();
        let named: Vec<_> = own
            .iter()
            .map(|e| (e.id.as_str(), e.kind, e.colours, e.dims))
            .collect();
        assert_eq!(
            named,
            [
                ("breathing", OwnKind::Breathing, 2, true),
                ("colour-cycle", OwnKind::Cycle, 0, true),
                ("fire", OwnKind::Fire, 0, true),
            ]
        );
        dev.start().unwrap();
        let effects = [
            (play("breathing", &[RED], 4.0, 1.0), RED_BREATH),
            (play("colour-cycle", &[], 12.0, 1.0), HUES_12S),
            (
                play("fire", &[], 0.99, 0.2),
                "180,1,16738816,18,120,1,16729344,11,240,1,16744448,20,150,1,16724736,8,210,1,16738816,15,90,1,16729344,9",
            ),
        ];
        let red = || [colour(16711680, 100)];
        for (n, (effect, steps)) in effects.iter().enumerate() {
            let (other, other_steps) = &effects[(n + 1) % 3];
            dev.write_frame(&[RED]).unwrap();
            settle(&dev);
            assert_eq!(lamp.take(), red());
            // From a colour, from another effect, and the same again. Each is out when
            // it returns.
            for (effect, steps) in [(effect, steps), (other, other_steps), (effect, steps)] {
                dev.play_own(effect).unwrap();
                assert_eq!(lamp.take(), [flows(steps)]);
                dev.play_own(effect).unwrap();
                assert_eq!(lamp.take(), [], "the lamp plays it already");
            }
            // Back to a colour: the lamp is asked whether the flow ended.
            dev.write_frame(&[RED]).unwrap();
            settle(&dev);
            assert_eq!(lamp.asked(), 1);
            assert_eq!(lamp.take(), red());
            dev.write_frame(&[RED]).unwrap();
            dev.write_frame(&[Rgb::new(0, 0, 255)]).unwrap();
            settle(&dev);
            assert_eq!(lamp.asked(), 0);
            assert_eq!(lamp.take(), [colour(255, 100)]);
        }
        assert_eq!(dev.warning(), None, "its reports are its own");
        // One colour, or one and black, is a breath in that colour. Two follow each
        // other, each at its own brightness.
        let green = Rgb::new(0, 255, 0);
        dev.play_own(&effects[0].0).unwrap();
        for colours in [[RED, Rgb::BLACK], [Rgb::BLACK, RED]] {
            dev.play_own(&play("breathing", &colours, 4.0, 1.0))
                .unwrap();
        }
        dev.play_own(&play("breathing", &[green, Rgb::new(0, 0, 128)], 4.0, 0.5))
            .unwrap();
        // Nothing to breathe in is black.
        dev.play_own(&play("breathing", &[Rgb::BLACK], 4.0, 1.0))
            .unwrap();
        let heard = lamp.take();
        let two = flows("2000,1,65280,50,2000,1,255,25");
        assert_eq!(heard[..2], [flows(RED_BREATH), two]);
        assert_eq!((heard.len(), &heard[2].2[0]), (3, &json!("off")));
        assert!(dev.play_own(&play("sparkle", &[], 4.0, 1.0)).is_err());
        // The effect that runs at the end goes, too.
        dev.play_own(&effects[2].0).unwrap();
        lamp.take();
        dev.stop().unwrap();
        assert_eq!(lamp.take(), [its_white()]);
    }

    #[test]
    fn a_flow_that_goes_on_under_a_colour_is_stopped_once() {
        let lamp = Lamp::colour(true, "1");
        lamp.ways().holds_flows = true;
        let mut dev = lamp.device(colour_lamp());
        dev.start().unwrap();
        dev.play_own(&play("breathing", &[RED], 4.0, 1.0)).unwrap();
        lamp.take();
        dev.write_frame(&[RED]).unwrap();
        settle(&dev);
        std::thread::sleep(FAST.gap * 4);
        let stop = || ('c', "stop_cf".to_string(), json!([]));
        let red = || colour(16711680, 100);
        assert_eq!(lamp.take(), [red(), stop(), red()]);
        // The same when the lamp gets its white back.
        dev.play_own(&play("colour-cycle", &[], 12.0, 1.0)).unwrap();
        lamp.take();
        dev.stop().unwrap();
        assert_eq!(lamp.take(), [its_white(), stop(), its_white()]);
        // Somebody's flow from before the start.
        lamp.props.lock().unwrap().extend([
            ("flowing".to_string(), "1".to_string()),
            ("flow_params".into(), "0,1,500,1,255,100".into()),
        ]);
        dev.start().unwrap();
        dev.write_frame(&[RED]).unwrap();
        lamp.report(json!({"rgb": "255", "bright": "3"}));
        settle(&dev);
        assert_eq!(lamp.take(), [red(), stop(), red()]);
        assert!(dev.warning().is_none(), "that flow's colours");
        dev.stop().unwrap();
    }

    #[test]
    fn a_background_light_and_a_lamp_without_scenes_play_flows_too() {
        let lamp = Lamp::new(
            true,
            &[
                ("bg_lmode", "1"),
                ("bg_rgb", "255"),
                ("bg_bright", "10"),
                ("bg_power", "off"),
                ("power", "on"),
                ("bright", "70"),
                ("bg_flowing", "0"),
            ],
        );
        for (listed, first) in [
            (&["bg_set_rgb", "bg_set_scene", "bg_set_power"][..], None),
            // It has to be on for it.
            (
                &["bg_set_rgb", "bg_set_bright", "bg_start_cf"],
                Some(json!(["on", "sudden", 0])),
            ),
        ] {
            let mut dev = lamp.device(methods(listed));
            dev.start().unwrap();
            dev.play_own(&play("breathing", &[RED], 4.0, 1.0)).unwrap();
            let (method, params) = match first {
                None => ("bg_set_scene", json!(["cf", 0, 0, RED_BREATH])),
                Some(_) => ("bg_start_cf", json!([0, 0, RED_BREATH])),
            };
            let on = first.map(|on| ('c', "bg_set_power".to_string(), on));
            let flow = ('c', method.to_string(), params);
            let all: Vec<Heard> = on.into_iter().chain([flow]).collect();
            assert_eq!(lamp.take(), all);
            assert!(dev.warning().is_none());
            dev.stop().unwrap();
            // Its blue, then off again; the main light stays as it was.
            let heard = lamp.take();
            assert!(heard.iter().all(|h| h.1.starts_with("bg_")), "{heard:?}");
            assert_eq!(heard.last().unwrap().2[0], "off");
            let props = lamp.props.lock().unwrap();
            assert_eq!(
                (&props["bg_rgb"][..], &props["bg_flowing"][..]),
                ("255", "0")
            );
        }
    }

    #[test]
    fn a_flows_own_reports_dont_count_but_others_changes_do() {
        let lamp = Lamp::colour(true, "1");
        let mut dev = lamp.device(colour_lamp());
        let taken = |dev: &Yeelight| dev.warning().as_deref() == Some(crate::TAKEN);
        play_on(&mut dev, &play("colour-cycle", &[], 12.0, 1.0));
        lamp.heard.lock().unwrap().clear();
        // The colours on its way: the lamp is asked now and then, not for each.
        for n in 0..50u32 {
            lamp.report(json!({"rgb": (n * 4000 + 1).to_string(), "bright": "77"}));
            lamp.report(json!({"color_mode": "1", "hue": "20"}));
        }
        std::thread::sleep(FAST.gap * 4);
        assert_eq!(lamp.asked(), 0, "it was asked just now");
        later(&dev);
        until(|| lamp.asked() == 1);
        // What isn't about the light doesn't matter.
        later(&dev);
        lamp.report(json!({"name": "Shelf", "bg_rgb": "255"}));
        std::thread::sleep(FAST.gap * 3);
        assert_eq!(lamp.asked(), 1);
        lamp.report(json!({"rgb": "4711"}));
        until(|| lamp.asked() == 2);
        std::thread::sleep(FAST.gap);
        assert!(!taken(&dev));
        assert_eq!(lamp.take(), [], "nothing but questions");
        later(&dev);
        // Somebody else starts another flow.
        lamp.set("flow_params", "0,0,500,1,255,100");
        lamp.report(json!({"flow_params": "0,0,500,1,255,100"}));
        until(|| taken(&dev));
        dev.write_frame(&[RED]).unwrap();
        dev.stop().unwrap();
        assert_eq!(lamp.take(), [], "theirs stays");
        // Somebody ends it, one way or the other.
        for (props, report) in [
            (json!({"flowing": "0"}), json!({"flowing": "0"})),
            (json!({"power": "off"}), json!({"power": "off"})),
            // It only tells of the colour.
            (json!({"flowing": "0", "rgb": "255"}), json!({"rgb": "255"})),
        ] {
            let lamp = Lamp::colour(true, "1");
            let mut dev = lamp.device(colour_lamp());
            play_on(&mut dev, &play("fire", &[], 2.5, 1.0));
            later(&dev);
            lamp.take();
            for (key, value) in props.as_object().unwrap() {
                lamp.set(key, value.as_str().unwrap());
            }
            lamp.report(report);
            until(|| taken(&dev));
            dev.play_own(&play("colour-cycle", &[], 9.0, 1.0)).unwrap();
            assert_eq!(lamp.take(), []);
            // The user takes it back.
            dev.stop().unwrap();
            dev.start().unwrap();
            assert!(!taken(&dev));
            dev.write_frame(&[RED]).unwrap();
            settle(&dev);
            assert_eq!(lamp.take(), [colour(16711680, 100)]);
            dev.stop().unwrap();
        }
    }

    #[test]
    fn what_a_lamp_shows_already_isnt_sent_to_it_again() {
        let lamp = Lamp::colour(true, "1");
        let mut dev = lamp.device(colour_lamp());
        let breath = play("breathing", &[RED], 4.0, 1.0);
        let cycle = play("colour-cycle", &[], 12.0, 1.0);
        let lost = |dev: &mut Yeelight| {
            until(|| dev.keepalive().is_err());
            assert!(matches!(
                dev.write_frame(&[RED]),
                Err(DeviceError::Disconnected)
            ));
            dev.stop().unwrap();
            dev.start().unwrap();
        };
        dev.start().unwrap();
        assert!(dev.keepalive().is_ok());
        // The lamp took the colour, but its answer didn't arrive.
        lamp.ways().next = Way::AnswerLost;
        dev.write_frame(&[RED]).unwrap();
        lost(&mut dev);
        dev.write_frame(&[RED]).unwrap();
        settle(&dev);
        assert_eq!(lamp.take(), [colour(16711680, 100)]);
        // The same with an effect.
        lamp.ways().next = Way::AnswerLost;
        assert!(matches!(
            dev.play_own(&breath),
            Err(DeviceError::Disconnected)
        ));
        lost(&mut dev);
        dev.play_own(&breath).unwrap();
        assert_eq!(lamp.take(), [flows(RED_BREATH)]);
        // One that never arrived goes out again.
        lamp.ways().next = Way::Lost;
        assert!(dev.play_own(&cycle).is_err());
        lost(&mut dev);
        dev.play_own(&cycle).unwrap();
        assert_eq!(lamp.take(), [flows(HUES_12S)]);
        // The connection is lost while it plays.
        lamp.hang_up();
        lost(&mut dev);
        dev.play_own(&cycle).unwrap();
        assert_eq!(lamp.take(), [], "it plays it still");
        // Somebody's change is noticed then, too.
        lamp.report(json!({"power": "off"}));
        until(|| dev.warning().is_some());
        dev.stop().unwrap();
        // What it showed before all this isn't given back to whoever took it.
        assert_eq!(lamp.take(), []);
    }

    #[test]
    fn a_lost_lamp_still_gets_its_own_back() {
        let lamp = Lamp::colour(true, "1");
        let mut dev = lamp.device(colour_lamp());
        dev.start().unwrap();
        dev.play_own(&play("fire", &[], 2.5, 1.0)).unwrap();
        for _ in 0..2 {
            lamp.hang_up();
            until(|| dev.keepalive().is_err());
            dev.stop().unwrap();
            dev.start().unwrap();
        }
        dev.play_own(&play("fire", &[], 2.5, 1.0)).unwrap();
        assert_eq!(lamp.take().len(), 1);
        dev.stop().unwrap();
        assert_eq!(lamp.take(), [its_white()]);
        // Lost before anything was sent, there is nothing to give back.
        dev.start().unwrap();
        lamp.hang_up();
        until(|| dev.keepalive().is_err());
        dev.stop().unwrap();
        dev.start().unwrap();
        dev.stop().unwrap();
        assert_eq!(lamp.take(), []);
    }

    #[test]
    fn a_lamp_that_is_off_stays_off_until_there_is_light_for_it() {
        let lamp = Lamp::colour(true, "1");
        lamp.set("power", "off");
        let mut dev = lamp.device(colour_lamp());
        dev.start().unwrap();
        dev.write_frame(&[Rgb::BLACK]).unwrap();
        settle(&dev);
        std::thread::sleep(FAST.gap * 3);
        assert_eq!(lamp.take(), [], "it is dark already");
        dev.play_own(&play("breathing", &[RED], 4.0, 1.0)).unwrap();
        assert_eq!(lamp.take(), [flows(RED_BREATH)], "one message is enough");
        dev.write_frame(&[Rgb::BLACK]).unwrap();
        settle(&dev);
        let off = || ('c', "set_power".to_string(), json!(["off", "sudden", 0]));
        assert_eq!(lamp.take(), [off()]);
        dev.write_frame(&[RED]).unwrap();
        settle(&dev);
        assert_eq!(lamp.take(), [colour(16711680, 100)]);
        dev.stop().unwrap();
        assert_eq!(lamp.take(), [its_white(), off()]);
    }

    #[test]
    fn a_lamp_that_refuses_a_flow_still_takes_colours() {
        let lamp = Lamp::colour(true, "1");
        lamp.ways().most_steps = Some(4);
        let mut dev = lamp.device(colour_lamp());
        dev.start().unwrap();
        dev.play_own(&play("fire", &[], 2.5, 1.0)).unwrap();
        assert_eq!(lamp.take().len(), REFUSED_MAX as usize);
        assert!(dev.warning().unwrap().contains("(invalid params)"));
        std::thread::sleep(FAST.gap * 4);
        assert_eq!(lamp.take(), [], "it isn't asked again and again");
        // One with fewer steps, and a colour.
        dev.play_own(&play("breathing", &[RED], 4.0, 1.0)).unwrap();
        assert_eq!(lamp.take(), [flows(RED_BREATH)]);
        assert_eq!(dev.warning(), None);
        dev.write_frame(&[RED]).unwrap();
        settle(&dev);
        assert_eq!(lamp.take(), [colour(16711680, 100)]);
        dev.stop().unwrap();
    }

    #[test]
    fn still_and_live_follow_the_lamp_and_the_option() {
        let lamp = Lamp::colour(true, "1");
        let mut dev = lamp.device(colour_lamp());
        let live = |dev: &Yeelight| {
            let caps = dev.capabilities();
            assert_eq!(caps.output.max_fps().is_some(), !still(dev));
            assert_eq!(caps.keepalive_ms.is_some(), still(dev));
            // Its effects are named either way: the service asks for them only once.
            assert_eq!(dev.own_effects().len(), 3);
            !still(dev)
        };
        // By what the lamp says at each start.
        for (save, moves) in [
            ("1", false),
            ("0", true),
            ("", false),
            ("0", true),
            ("1", false),
        ] {
            lamp.set("save_state", save);
            dev.start().unwrap();
            assert_eq!(live(&dev), moves, "{save:?}");
            dev.stop().unwrap();
        }
        // By the option, while it runs, with an effect of its own playing.
        dev.start().unwrap();
        dev.play_own(&play("colour-cycle", &[], 12.0, 1.0)).unwrap();
        lamp.take();
        dev.set_option(CONFIRM, &json!(true)).unwrap();
        assert!(live(&dev));
        effect(&mut dev);
        until(|| lamp.heard.lock().unwrap().iter().any(|h| h.0 == 'm'));
        // A colour ends the flow before the fast connection comes about.
        let heard = lamp.take();
        assert_eq!(heard[0].2[0], "color");
        assert_eq!((heard[1].1.as_str(), heard[1].0), ("set_music", 'c'));
        // Back: the fast connection ends, and one show at a time goes out.
        dev.set_option(CONFIRM, &json!(false)).unwrap();
        assert!(!live(&dev));
        let ended = |h: &Heard| (h.1.as_str(), &h.2) == ("set_music", &json!([0]));
        until(|| {
            lamp.heard
                .lock()
                .unwrap()
                .iter()
                .any(|h| h.1["params"] == json!([0]))
        });
        settle(&dev);
        lamp.take();
        dev.play_own(&play("colour-cycle", &[], 12.0, 1.0)).unwrap();
        assert_eq!(lamp.take(), [flows(HUES_12S)]);
        // An effect that comes late to a lamp that is live by now ends that connection.
        dev.set_option(CONFIRM, &json!(true)).unwrap();
        effect(&mut dev);
        until(|| lamp.heard.lock().unwrap().iter().any(|h| h.0 == 'm'));
        lamp.take();
        dev.play_own(&play("breathing", &[RED], 4.0, 1.0)).unwrap();
        let heard = lamp.take();
        let end = heard.iter().position(ended).unwrap();
        assert_eq!(heard[end + 1..], [flows(RED_BREATH)]);
        dev.stop().unwrap();
    }

    #[test]
    fn effects_run_over_the_lamps_own_connection() {
        let lamp = Lamp::colour(true, "0");
        let mut dev = lamp.device(colour_lamp());
        dev.start().unwrap();
        effect(&mut dev);
        dev.write_frame(&[RED]).unwrap();
        until(|| shown(&dev));
        until(|| lamp.heard.lock().unwrap().last().unwrap().1["params"][1] == 16711680);
        let heard = lamp.take();
        assert_eq!((heard[0].0, heard[0].1.as_str()), ('c', "set_scene"));
        assert_eq!((heard[1].0, heard[1].1.as_str()), ('c', "set_music"));
        assert_eq!(heard[1].2[1], "127.0.0.1");
        let rest = &heard[2..];
        assert!(rest.len() > 10, "{heard:?}");
        assert!(rest.iter().all(|h| h.0 == 'm' && h.1 == "set_scene"));
        // Its own reports, whenever they come, don't stop it.
        lamp.report(json!({"rgb": "16711680", "bright": "100"}));
        // Black: faint at once, then off, which ends that connection.
        dev.write_frame(&[Rgb::BLACK]).unwrap();
        until(|| shown(&dev));
        let heard = lamp.take();
        assert_eq!(
            heard,
            [
                ('m', "set_scene".into(), json!(["color", 16711680, 1])),
                ('c', "set_music".into(), json!([0])),
                ('c', "set_power".into(), json!(["off", "sudden", 0])),
            ]
        );
        dev.stop().unwrap();
        assert_eq!(lamp.take()[0].2, json!(["ct", 4000, 80]));
    }

    /// A lamp that is free by the user's word alone, not its own (third check, question
    /// 15): black in an effect is its faintest light, never "off", so a wrong word costs
    /// no switching that is stored at once. One that says so itself is switched off (as
    /// in the test above).
    #[test]
    fn a_lamp_free_by_the_users_word_alone_is_never_switched_off_by_an_effect() {
        let lamp = Lamp::colour(true, "1");
        let mut dev = lamp.device(colour_lamp());
        dev.set_option(CONFIRM, &json!(true)).unwrap();
        dev.start().unwrap();
        let notes = dev.capabilities().notes;
        assert!(notes.iter().any(|n| n == NOTE_KEEP_OFF) && notes.iter().any(|n| n == NOTE_FAINTEST));
        effect(&mut dev);
        until(|| lamp.heard.lock().unwrap().iter().any(|h| h.0 == 'm'));
        for _ in 0..3 {
            dev.write_frame(&[RED]).unwrap();
            until(|| shown(&dev));
            for _ in 0..10 {
                dev.write_frame(&[Rgb::BLACK]).unwrap();
                std::thread::sleep(Duration::from_millis(20));
            }
            until(|| shown(&dev));
            // Well past the time after which black would switch it off.
            std::thread::sleep(FAST.dark * 3);
            assert!(shown(&dev));
        }
        let heard = lamp.take();
        assert!(heard.iter().all(|h| h.1 != "set_power"), "{heard:?}");
        let faint = ('m', "set_scene".to_string(), json!(["color", 16711680, 1]));
        assert_eq!(heard.iter().filter(|h| **h == faint).count(), 3, "{heard:?}");
        // The sleep is the user's own choice: off.
        dev.show_sleep(&SleepShow::Off).unwrap();
        assert_eq!(lamp.take().last().unwrap().2, json!(["off", "sudden", 0]));
        dev.stop().unwrap();
        // The lamp's own word: the hint stays, black is off.
        lamp.set("save_state", "0");
        dev.set_option(CONFIRM, &json!(false)).unwrap();
        dev.start().unwrap();
        let notes = dev.capabilities().notes;
        assert!(notes.iter().any(|n| n == NOTE_KEEP_OFF) && !notes.iter().any(|n| n == NOTE_FAINTEST));
        dev.stop().unwrap();
    }

    #[test]
    fn without_that_connection_it_goes_on_slowly_and_says_so() {
        let lamp = Lamp::colour(false, "1");
        let mut dev = lamp.device(colour_lamp());
        // The user confirms the switch is off.
        dev.set_option(CONFIRM, &json!(true)).unwrap();
        dev.start().unwrap();
        effect(&mut dev);
        effect(&mut dev);
        until(|| dev.link.as_ref().unwrap().shared.lock().slow.is_some());
        // Told once it has gone on for a while.
        assert_eq!(dev.warning(), None);
        let long_ago = Instant::now().checked_sub(RESTLESS).unwrap();
        dev.link.as_ref().unwrap().shared.lock().restless = Some(long_ago);
        dev.write_frame(&[RED]).unwrap();
        assert!(dev.warning().unwrap().contains("firewall"));
        until(|| shown(&dev));
        let heard = lamp.take();
        assert!(heard.iter().all(|h| h.0 == 'c'));
        let asked = heard.iter().filter(|h| h.1 == "set_music").count();
        assert_eq!(asked, 2, "asked once and called off once: {heard:?}");
        assert!(dev.set_option("other", &json!(true)).is_err());
        assert!(dev.set_option(CONFIRM, &json!("yes")).is_err());
    }

    #[test]
    fn somebody_elses_change_stops_candela() {
        let lamp = Lamp::colour(true, "0");
        let mut dev = lamp.device(colour_lamp());
        dev.start().unwrap();
        dev.write_frame(&[RED]).unwrap();
        until(|| shown(&dev));
        lamp.report(json!({"power": "off"}));
        until(|| dev.warning().is_some());
        lamp.take();
        effect(&mut dev);
        dev.stop().unwrap();
        assert_eq!(lamp.take(), [], "theirs stays");
    }

    #[test]
    fn a_lamp_that_goes_away_is_gone_and_gets_its_own_back_later() {
        let lamp = Lamp::colour(true, "0");
        let mut dev = lamp.device(colour_lamp());
        dev.start().unwrap();
        dev.write_frame(&[RED]).unwrap();
        until(|| shown(&dev));
        lamp.hang_up();
        until(|| dev.lost_because().is_some());
        assert!(matches!(
            dev.write_frame(&[RED]),
            Err(DeviceError::Disconnected)
        ));
        dev.stop().unwrap();
        // It comes back in blue after a power cut; what it showed before Candela is
        // remembered.
        lamp.set("rgb", "255");
        lamp.take();
        dev.start().unwrap();
        dev.write_frame(&[RED]).unwrap();
        until(|| shown(&dev));
        dev.stop().unwrap();
        let heard = lamp.take();
        assert_eq!(heard[0].2, json!(["color", 16711680, 100]));
        assert_eq!(heard[1].2, json!(["ct", 4000, 80]));
    }

    #[test]
    fn the_sleep_goes_out_at_once_and_white_lamps_get_brightness() {
        let lamp = Lamp::new(true, &[("bright", "30"), ("power", "off")]);
        let mut dev = lamp.device(methods(&["set_bright", "set_power", "set_scene"]));
        assert!(dev.own_effects().is_empty());
        // The next message would be due in some minutes.
        dev.pace.gap = Duration::from_secs(60);
        dev.start().unwrap();
        dev.write_frame(&[Rgb::WHITE]).unwrap();
        until(|| shown(&dev));
        let last = [Rgb::new(200, 100, 0)];
        dev.show_sleep(&SleepShow::Dim {
            level: 0.5,
            last: &last,
        })
        .unwrap();
        let on = |h: &[(char, String, Value)]| h.iter().map(|h| h.2[0].clone()).collect::<Vec<_>>();
        assert_eq!(on(&lamp.take()), [json!("on"), json!(100), json!(39)]);
        dev.stop().unwrap();
        assert_eq!(on(&lamp.take()), [json!(30), json!("off")]);
        // A colour for the sleep after a flow: whether that ended is sure, too.
        let lamp = Lamp::colour(true, "1");
        lamp.ways().holds_flows = true;
        let mut dev = lamp.device(colour_lamp());
        dev.start().unwrap();
        dev.play_own(&play("fire", &[], 2.5, 1.0)).unwrap();
        lamp.take();
        dev.show_sleep(&SleepShow::Dim {
            level: 1.0,
            last: &[RED],
        })
        .unwrap();
        let red = || colour(16711680, 100);
        let stop = ('c', "stop_cf".to_string(), json!([]));
        assert_eq!(lamp.take(), [red(), stop, red()]);
        dev.stop().unwrap();
    }

    #[test]
    fn another_lamp_at_the_address_is_refused_and_the_right_one_found() {
        let (other, moved) = (Lamp::colour(true, "1"), Lamp::colour(true, "1"));
        let mut dev = other.device(colour_lamp());
        dev.search_at = answering(vec![
            (moved.at.port(), "0x15243f".into()),
            (other.at.port(), "0x999".into()),
        ]);
        dev.set_option(CONFIRM, &json!(true)).unwrap();
        let port = moved.at.port();
        dev.refind = Refind::with(move |kind| {
            vec![Found {
                kind,
                host: "127.0.0.1".into(),
                port: Some(port),
                name: "Desk".into(),
                model: String::new(),
                id: Some("yeelight:15243f".into()),
            }]
        });
        for _ in 0..5 {
            let why = dev.start().unwrap_err().to_string();
            assert!(why.contains("another Yeelight lamp (\"Shelf\")"), "{why}");
            dev.write_frame(&[RED]).unwrap();
            dev.stop().unwrap();
        }
        dev.start().unwrap();
        // It is the lamp the user meant: effects run.
        effect(&mut dev);
        until(|| moved.heard.lock().unwrap().iter().any(|h| h.0 == 'm'));
        dev.stop().unwrap();
        assert_eq!(other.take(), [], "the other lamp gets nothing");
    }

    #[test]
    fn the_users_word_counts_only_for_a_lamp_that_says_who_it_is() {
        let (_quiet, nobody) = deaf();
        let lamp = Lamp::colour(true, "1");
        let free = |dev: &Yeelight| dev.link.as_ref().unwrap().shared.lock().free;
        let still_only = |dev: &mut Yeelight, why: &str| {
            dev.start().unwrap();
            assert!(still(dev) && !free(dev));
            let notes = dev.capabilities().notes;
            assert!(notes.len() == 2 && notes[1].contains(why), "{notes:?}");
            dev.write_frame(&[RED]).unwrap();
            settle(dev);
            assert_eq!(lamp.take().len(), 1);
            dev.stop().unwrap();
            lamp.take();
        };
        let mut dev = lamp.device(colour_lamp());
        let hears = std::mem::replace(&mut dev.search_at, nobody);
        dev.set_option(CONFIRM, &json!(true)).unwrap();
        still_only(&mut dev, "didn't answer the search");
        // It answers at the next start.
        dev.search_at = hears;
        dev.start().unwrap();
        assert!(free(&dev));
        dev.stop().unwrap();
        // A lamp known by its address only: there is nothing to confirm.
        let mut light = dev.light.clone();
        light.id = "yeelight:at-127_0_0_1".into();
        let mut dev = Yeelight::open(&light).unwrap();
        (dev.pace, dev.search_at) = (FAST, hears);
        assert!(dev.set_option(CONFIRM, &json!(true)).is_err());
        still_only(&mut dev, "add it again from the search");
        // What the lamp says itself always counts.
        lamp.set("save_state", "0");
        dev.start().unwrap();
        assert!(free(&dev));
        dev.stop().unwrap();
    }

    #[test]
    fn a_search_keeps_only_so_many_answers() {
        let many = crate::MAX_FOUND as u16 + 20;
        let target = answering((1..=many).map(|n| (n, format!("0x{n:x}"))).collect());
        let found = search(target, Duration::from_millis(300), &[]).found;
        assert_eq!(found.len(), crate::MAX_FOUND);
        // The lamp that is asked for is heard among any number of others.
        let last = SocketAddr::from(([127, 0, 0, 1], many));
        let said = who_is_at(last, target, Duration::from_secs(2)).unwrap();
        assert_eq!(said.id, format!("yeelight:{many:x}"));
    }

    #[test]
    fn a_lamp_is_read_with_and_without_the_search() {
        let lamp = Lamp::colour(true, "1");
        let (_quiet, nobody) = deaf();
        // Nobody answers the search: told by its properties, known by its address.
        let port = lamp.at.port();
        let light = read_with("127.0.0.1", port, None, nobody, FAST).unwrap();
        assert_eq!(light.id, "yeelight:at-127_0_0_1");
        assert_eq!(
            light.layout.methods,
            ["set_rgb", "set_bright", "set_power", "set_music"]
        );
        assert_eq!(light.name, "Yeelight lamp");
        assert!(light.check().is_ok());
        assert!(Yeelight::open(&light).is_ok());
        let target = answering(vec![(port, "0x15243f".into())]);
        let found = search(target, Duration::from_millis(200), &[]);
        assert_eq!(found.found.len(), 1);
        assert_eq!(found.found[0].id.as_deref(), Some("yeelight:15243f"));
        assert_eq!(found.found[0].port, Some(port));
        let said = read_with("127.0.0.1", port, None, target, FAST).unwrap();
        assert_eq!(
            (said.id.as_str(), said.name.as_str()),
            ("yeelight:15243f", "Shelf")
        );
        assert!(Speech::of(&said.layout.methods).unwrap().scene);
        // Read again, the lamp added by its address stays the same device.
        let again = read_with("127.0.0.1", port, Some(&light), target, FAST).unwrap();
        assert_eq!(again.id, light.id);
        assert_eq!(again.layout.methods, said.layout.methods);
        // And one the search misses now keeps what it said.
        let kept = read_with("127.0.0.1", port, Some(&said), nobody, FAST).unwrap();
        assert_eq!(kept, said);
        assert_eq!(lamp.take(), [], "reading changes nothing");
    }
}
