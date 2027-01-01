//! Elgato's lights: the Key Light, Key Light Air, Key Light Mini and Ring Light
//! (white, from warm to cold) and the Light Strip (colours), through the HTTP API
//! they serve on port 9123: JSON under `/elgato/`. They announce themselves over
//! mDNS as `_elg._tcp`. Candela reads what a light is (`/elgato/accessory-info`)
//! and what it shows (`/elgato/lights`), and changes only what it shows now: on or
//! off, its brightness, and its colour temperature or its hue and saturation.
//! Every light is one zone with one colour. When Candela lets go, the light gets
//! back what it showed before. Nothing else can go out: [`allowed`] checks every
//! request right before it is sent.
//!
//! A change is one HTTP request, which a small light answers in its own time. So
//! the changes go out from a thread of their own (`Link`), one request at a
//! time and at most one every 200 ms; a frame only hands over its colour, and a
//! newer one takes the place of one that hasn't gone out yet. python-elgato sets
//! no rate of its own: it sends a change when asked and waits for the answer,
//! which the thread does too. The light fades into each change by itself.
//!
//! **Experimental**, untested on real lights.
//!
//! Ported from python-elgato (<https://github.com/frenck/python-elgato>, commit
//! bc4627d950, MIT, © 2019-2026 Franck Nijhof): `src/elgato/elgato.py` (the
//! paths, the body of a change, the ranges `light()` checks and its rule that a
//! colour temperature never goes with hue or saturation),
//! `src/elgato/models.py` (what a light's information and state hold),
//! `src/elgato/firmware.py` (the boards' names, `BOARD_TYPES`),
//! `src/elgato/cli/__init__.py` (the search: mDNS `_elg._tcp`, the model in the
//! `md` TXT entry, port 9123), and the answers in `tests/fixtures/` (a Key Light,
//! Key Light Air, Key Light Mini and Light Strip), which are this file's test data.
//! Cross-checked with keylight (<https://github.com/mdlayher/keylight>, commit
//! c7284f8147, MIT, read for facts): a Key Light takes a brightness of 3 to 100
//! and 2900 to 7000 K. python-elgato's licence:
//!
//! ```text
//! MIT License
//!
//! Copyright (c) 2019-2026 Franck Nijhof
//!
//! Permission is hereby granted, free of charge, to any person obtaining a copy
//! of this software and associated documentation files (the "Software"), to deal
//! in the Software without restriction, including without limitation the rights
//! to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
//! copies of the Software, and to permit persons to whom the Software is
//! furnished to do so, subject to the following conditions:
//!
//! The above copyright notice and this permission notice shall be included in all
//! copies or substantial portions of the Software.
//!
//! THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
//! IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
//! FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
//! AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
//! LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
//! OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
//! SOFTWARE.
//! ```

use crate::http::{self, HttpError};
use crate::light::{Layout, NetKind, NetLight, id_part};
use crate::refind::Refind;
use crate::watch::GONE_AFTER;
use candela_core::device::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceResult, ZoneInfo, ZoneLayout,
};
use candela_core::{Color, Resend, Rgb, SleepShow};
use serde_json::{Map, Value, json};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// The port of the lights' API.
pub const PORT: u16 = 9123;
/// The mDNS service the lights announce.
pub const SERVICE: &str = "_elg._tcp.local";
/// What a light is: its product, serial number and firmware.
const INFO: &str = "/elgato/accessory-info";
/// What a light shows, and where a change goes.
const LIGHTS: &str = "/elgato/lights";
/// The colour temperatures the lights take, in mireds (a million over the
/// Kelvin): 143 is about 7000 K, 344 about 2900 K.
pub const MIRED_COLD: u16 = 143;
pub const MIRED_WARM: u16 = 344;
/// A white light's lowest brightness while it is on (keylight's range starts there).
const WHITE_MIN_BRIGHTNESS: u8 = 3;
/// The least time between the starts of two requests to a light: at most five
/// changes a second, each of which the light fades into over about 100 to 150 ms
/// (the fade times in python-elgato's test data).
const GAP: Duration = Duration::from_millis(200);
/// Frames a second from the engine: one per change that can go out.
const FPS: f32 = 5.0;
/// How long a request may take.
const TIMEOUT: Duration = Duration::from_millis(2000);
/// How long giving the light back may take when Candela stops.
const GIVE_BACK_TIMEOUT: Duration = Duration::from_millis(1000);
/// How often a running light that is told nothing new is asked whether it is
/// still there.
const CHECK_EVERY: Duration = Duration::from_secs(5);
/// After a request failed, the next one waits this long.
const RETRY_AFTER: Duration = Duration::from_secs(2);

/// The boards python-elgato names (`BOARD_TYPES`), by `hardwareBoardType`: names
/// for lights that leave their product name out. Boards 54, 57, 70 and 206 are
/// Light Strips.
const BOARDS: &[(u64, &str)] = &[
    (53, "Elgato Key Light"),
    (54, "Eve Light Strip"),
    (57, "Elgato Light Strip Prototype"),
    (70, "Elgato Light Strip"),
    (200, "Elgato Key Light Air"),
    (201, "Elgato Ring Light"),
    (202, "Elgato Key Light Mini"),
    (205, "Elgato Key Light MK.2"),
    (206, "Elgato Light Strip Pro"),
    (210, "Elgato Key Light Neo"),
    (214, "Elgato Key Light Air MK.2"),
];

/// What a light makes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shows {
    /// White from warm to cold (Key Lights, the Ring Light): brightness and
    /// colour temperature.
    White,
    /// Colours (Light Strips): brightness, hue and saturation.
    Colour,
}

impl Shows {
    /// From a light's product name or board: Light Strips take colours.
    pub fn of(product: &str, board: Option<u64>) -> Self {
        if matches!(board, Some(54 | 57 | 70 | 206)) || product.to_ascii_lowercase().contains("strip") {
            Shows::Colour
        } else {
            Shows::White
        }
    }
}

/// What `/elgato/accessory-info` says.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Info {
    /// "Elgato Key Light".
    pub product: String,
    /// `hardwareBoardType`.
    pub board: Option<u64>,
    pub serial: String,
    /// The name the user gave it in Control Center (often empty).
    pub name: String,
    pub firmware: String,
    pub build: Option<u64>,
    /// Its MAC address, when it gives it.
    pub mac: String,
}

impl Info {
    /// Its product name, or its board's when it gives none.
    pub fn product_name(&self) -> String {
        if !self.product.is_empty() {
            return self.product.clone();
        }
        self.board
            .and_then(|b| BOARDS.iter().find(|(id, _)| *id == b))
            .map_or_else(|| "Elgato light".to_string(), |(_, name)| (*name).to_string())
    }

    /// Its firmware as Elgato writes it: "1.0.3 (218)".
    fn firmware_label(&self) -> Option<String> {
        match (self.firmware.as_str(), self.build) {
            ("", _) => None,
            (v, Some(build)) => Some(format!("{v} ({build})")),
            (v, None) => Some(v.to_string()),
        }
    }
}

/// Reads `/elgato/accessory-info`; `None` when it isn't an Elgato light's (no
/// product and no serial number, or `features` without `lights`).
pub fn parse_info(v: &Value) -> Option<Info> {
    let text = |k: &str| {
        v.get(k)
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string()
    };
    if let Some(features) = v.get("features").and_then(Value::as_array)
        && !features.iter().any(|f| f.as_str() == Some("lights"))
    {
        return None;
    }
    let info = Info {
        product: text("productName"),
        board: v.get("hardwareBoardType").and_then(Value::as_u64),
        serial: text("serialNumber"),
        name: text("displayName"),
        firmware: text("firmwareVersion"),
        build: v.get("firmwareBuildNumber").and_then(Value::as_u64),
        mac: text("macAddress"),
    };
    (!info.product.is_empty() || !info.serial.is_empty()).then_some(info)
}

/// What a light shows, as `/elgato/lights` gives it for its first (and only)
/// light, or what Candela asks of it. What is left out stays as it is.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct State {
    pub on: bool,
    /// 0 to 100.
    pub brightness: Option<u8>,
    /// Mireds, [`MIRED_COLD`] to [`MIRED_WARM`].
    pub temperature: Option<u16>,
    /// Degrees, 0 to 360.
    pub hue: Option<f64>,
    /// 0 to 100.
    pub saturation: Option<f64>,
}

impl State {
    /// The body of a change, as python-elgato's `light()` sends it:
    /// `{"numberOfLights": 1, "lights": [{…}]}`, with `on` as 0 or 1 and only what
    /// is set and the light takes. A colour temperature never goes with hue and
    /// saturation.
    pub fn body(&self, shows: Shows) -> Value {
        self.body_of(shows, true)
    }

    /// [`State::body`], with `on` only when `with_on`: a change that doesn't turn the
    /// light on or off holds brightness and colour only (python-elgato sends it so when
    /// nobody names `on`), so a light turned off at its switch stays off.
    pub fn body_of(&self, shows: Shows, with_on: bool) -> Value {
        let mut light = Map::new();
        if with_on {
            light.insert("on".into(), u8::from(self.on).into());
        }
        if let Some(b) = self.brightness {
            light.insert("brightness".into(), b.into());
        }
        match (shows, self.hue, self.saturation) {
            (Shows::Colour, Some(h), Some(s)) => {
                light.insert("hue".into(), json!(h));
                light.insert("saturation".into(), json!(s));
            }
            _ => {
                if let Some(t) = self.temperature {
                    light.insert("temperature".into(), t.into());
                }
            }
        }
        json!({"numberOfLights": 1, "lights": [Value::Object(light)]})
    }
}

/// Reads `/elgato/lights`: its first light, with the values a change can give
/// back (others are left out). `None` when it holds no light.
pub fn parse_state(v: &Value) -> Option<State> {
    let light = v.get("lights")?.as_array()?.first()?;
    let on = match light.get("on")? {
        Value::Bool(on) => *on,
        n => n.as_f64()? != 0.0,
    };
    let number = |k: &str, max: f64| {
        light
            .get(k)
            .and_then(Value::as_f64)
            .filter(|n| (0.0..=max).contains(n))
    };
    Some(State {
        on,
        brightness: number("brightness", 100.0).map(|b| b.round() as u8),
        temperature: number("temperature", f64::from(MIRED_WARM))
            .map(|t| t.round() as u16)
            .filter(|t| (MIRED_COLD..=MIRED_WARM).contains(t)),
        hue: number("hue", 360.0),
        saturation: number("saturation", 100.0),
    })
}

/// What Candela asks a light to show for colour `c`. The brightness is the
/// colour's brightest channel; black turns the light off. A white light gets the
/// white nearest the colour ([`nearest_mired`]) and at least 3 %; the Light Strip
/// the colour's hue and saturation (HSV in sRGB, whole degrees and percent).
pub fn change_for(shows: Shows, c: Rgb) -> State {
    let max = c.r.max(c.g).max(c.b);
    let brightness = (f32::from(max) * 100.0 / 255.0).round() as u8;
    if brightness == 0 {
        return State::default();
    }
    match shows {
        Shows::White => State {
            on: true,
            brightness: Some(brightness.max(WHITE_MIN_BRIGHTNESS)),
            temperature: Some(nearest_mired(c)),
            ..State::default()
        },
        Shows::Colour => {
            let (hue, saturation) = hue_saturation(c);
            State {
                on: true,
                brightness: Some(brightness),
                hue: Some(hue),
                saturation: Some(saturation),
                ..State::default()
            }
        }
    }
}

/// The colour's hue in whole degrees (0 to 359) and its saturation in whole
/// percent, as HSV in sRGB has them.
fn hue_saturation(c: Rgb) -> (f64, f64) {
    let max = c.r.max(c.g).max(c.b);
    let min = c.r.min(c.g).min(c.b);
    if max == min {
        return (0.0, 0.0);
    }
    let (r, g, b) = (f64::from(c.r), f64::from(c.g), f64::from(c.b));
    let delta = f64::from(max - min);
    let hue = if max == c.r {
        60.0 * ((g - b) / delta).rem_euclid(6.0)
    } else if max == c.g {
        60.0 * ((b - r) / delta + 2.0)
    } else {
        60.0 * ((r - g) / delta + 4.0)
    };
    (hue.round() % 360.0, (delta / f64::from(max) * 100.0).round())
}

/// The colour temperature, in mireds within the lights' range, whose white is
/// nearest colour `c`: the point of the Planckian locus nearest the colour in
/// CIE 1960 (u, v), where correlated colour temperature is measured, searched one
/// mired at a time. Reds and oranges come out warm, blues cold; a colour far from
/// any white still gets the nearest one the light makes.
pub fn nearest_mired(c: Rgb) -> u16 {
    let l = Color::from_rgb8(c);
    let (r, g, b) = (f64::from(l.r), f64::from(l.g), f64::from(l.b));
    // Linear sRGB to CIE XYZ (D65).
    let x = 0.4124 * r + 0.3576 * g + 0.1805 * b;
    let y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    let z = 0.0193 * r + 0.1192 * g + 0.9505 * b;
    let d = x + 15.0 * y + 3.0 * z;
    if d <= 0.0 {
        return MIRED_COLD;
    }
    let (u, v) = (4.0 * x / d, 6.0 * y / d);
    (MIRED_COLD..=MIRED_WARM)
        .map(|mired| {
            let (pu, pv) = planck_uv(1e6 / f64::from(mired));
            (mired, (u - pu).powi(2) + (v - pv).powi(2))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map_or(MIRED_COLD, |(mired, _)| mired)
}

/// Where a black body's white at `kelvin` sits in CIE 1960 (u, v): Krystek's
/// approximation (1985), for 1000 to 15000 K.
fn planck_uv(kelvin: f64) -> (f64, f64) {
    let (t, t2) = (kelvin, kelvin * kelvin);
    let u = (0.860117757 + 1.54118254e-4 * t + 1.28641212e-7 * t2)
        / (1.0 + 8.42420235e-4 * t + 7.08145163e-7 * t2);
    let v = (0.317398726 + 4.22806245e-5 * t + 4.20481691e-8 * t2)
        / (1.0 - 2.89741816e-5 * t + 1.61456053e-7 * t2);
    (u, v)
}

/// Whether Candela may send this request to an Elgato light (`Err`: why not):
/// reading what the light is and what it shows, and changing what it shows now
/// ([`check_change`]). Everything else python-elgato can send stays out: identify
/// (`POST /elgato/identify`, it blinks), restart (`POST /elgato/restart`), its
/// name (`PUT /elgato/accessory-info`), its stored settings (`PUT
/// /elgato/lights/settings`: what it does at power-on, its fade times, the Key
/// Light Mini's battery bypass and energy saving), firmware updates
/// (`/elgato/firmware-update/…`) and Elgato's servers (the firmware catalogue);
/// so do keylight's Wi-Fi settings (`PUT /elgato/wifi-info`).
pub fn allowed(shows: Shows, method: &str, path: &str, body: Option<&Value>) -> Result<(), String> {
    match (method, path, body) {
        ("GET", INFO | LIGHTS, None) => Ok(()),
        ("PUT", LIGHTS, Some(body)) => check_change(shows, body),
        _ => Err(format!("{method} {path} isn't a request Candela sends to an Elgato light")),
    }
}

/// A change of what a light shows: for exactly one light, `on` 0 or 1,
/// `brightness` 0 to 100, and a colour temperature (143 to 344 mireds) or, on a
/// light that takes colours, hue (0 to 360) and saturation (0 to 100), never
/// both: python-elgato's checks. Nothing else.
fn check_change(shows: Shows, body: &Value) -> Result<(), String> {
    let refuse = |why: &str| Err(format!("a change {why}"));
    let Some(top) = body.as_object() else {
        return refuse("isn't a JSON object");
    };
    if top.len() != 2 || top.get("numberOfLights").and_then(Value::as_u64) != Some(1) {
        return refuse("holds more or other than numberOfLights 1 and lights");
    }
    let Some([light]) = top.get("lights").and_then(Value::as_array).map(Vec::as_slice) else {
        return refuse("isn't for exactly one light");
    };
    let Some(fields) = light.as_object().filter(|f| !f.is_empty()) else {
        return refuse("sets nothing");
    };
    for (k, v) in fields {
        let fits = match k.as_str() {
            "on" => matches!(v.as_u64(), Some(0 | 1)),
            "brightness" => v.as_u64().is_some_and(|b| b <= 100),
            "temperature" => v
                .as_u64()
                .is_some_and(|t| (u64::from(MIRED_COLD)..=u64::from(MIRED_WARM)).contains(&t)),
            "hue" if shows == Shows::Colour => v.as_f64().is_some_and(|h| (0.0..=360.0).contains(&h)),
            "saturation" if shows == Shows::Colour => {
                v.as_f64().is_some_and(|s| (0.0..=100.0).contains(&s))
            }
            _ => return Err(format!("a change can't set {k} on this light")),
        };
        if !fits {
            return Err(format!("{k} {v} is out of the light's range"));
        }
    }
    if fields.contains_key("temperature")
        && (fields.contains_key("hue") || fields.contains_key("saturation"))
    {
        return refuse("sets a colour temperature or hue and saturation, not both");
    }
    Ok(())
}

/// Why a request didn't work.
#[derive(Clone, Debug, PartialEq)]
enum Failed {
    /// Not on the allow-list ([`allowed`]): never sent.
    Refused(String),
    /// Sent, and the light didn't answer as it should.
    Http(HttpError),
}

impl std::fmt::Display for Failed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Failed::Refused(why) => write!(f, "wasn't sent a request: {why}"),
            Failed::Http(e) => write!(f, "{e}"),
        }
    }
}

/// A light's API. Every request goes through [`Api::send`], the only function
/// that talks to the light.
#[derive(Clone)]
struct Api {
    agent: ureq::Agent,
    base: String,
    shows: Shows,
}

impl Api {
    fn new(host: &str, port: u16, shows: Shows, timeout: Duration) -> Self {
        Self {
            agent: http::agent(timeout),
            base: http::base_url(host, port),
            shows,
        }
    }

    /// Sends one request if [`allowed`] lets it out, and returns the answer.
    fn send(&self, method: &str, path: &str, body: Option<&Value>) -> Result<Value, Failed> {
        if let Err(why) = allowed(self.shows, method, path, body) {
            tracing::warn!("{:?}: not sent: {why}", self.base);
            return Err(Failed::Refused(why));
        }
        http::call(&self.agent, method, &format!("{}{path}", self.base), &[], body).map_err(Failed::Http)
    }

    fn get(&self, path: &str) -> Result<Value, Failed> {
        self.send("GET", path, None)
    }

    /// Changes what the light shows, with `on` only when `with_on`. Any success counts;
    /// its answer is the light's new state, when it reads as one.
    fn put(&self, change: &State, with_on: bool) -> Result<Option<State>, Failed> {
        match self.send("PUT", LIGHTS, Some(&change.body_of(self.shows, with_on))) {
            Ok(v) => Ok(parse_state(&v)),
            Err(Failed::Http(HttpError::BadJson(_))) => Ok(None),
            Err(e) => Err(e),
        }
    }
}

/// How a [`Link`] paces its requests.
#[derive(Clone, Copy, Debug)]
struct Pace {
    /// The least time between the starts of two requests.
    gap: Duration,
    /// How often a light that is told nothing new is asked whether it is still
    /// there.
    check_every: Duration,
    /// How long the next request waits after one failed.
    retry_after: Duration,
}

impl Pace {
    const DEFAULT: Pace = Pace {
        gap: GAP,
        check_every: CHECK_EVERY,
        retry_after: RETRY_AFTER,
    };
}

/// What the device and its [`Link`] thread share.
struct Shared {
    queue: Mutex<Queue>,
    wake: Condvar,
}

#[derive(Default)]
struct Queue {
    /// The newest change asked for, sent or not: the same change isn't queued
    /// twice.
    latest: Option<State>,
    /// The change waiting to go out (only ever the newest).
    next: Option<State>,
    /// A request is under way.
    busy: bool,
    stop: bool,
    /// Requests that failed in a row, and why the last one did.
    failures: u32,
    error: Option<String>,
    /// A change was sent, or tried: the light needs giving back.
    touched: bool,
    /// Whether the light is on, as Candela last knew it (`None`: not known).
    on: Option<bool>,
    /// It went off by itself though Candela had it on: somebody turned it off at its
    /// switch or in Elgato's app, so Candela sends nothing more.
    taken: bool,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// The thread that talks to a running light, one request at a time: the newest
/// change, at most one every [`Pace::gap`], and while nothing changes a look at
/// what the light shows every [`Pace::check_every`], to tell whether it is still
/// there (the crate's [`Watch`](crate::watch::Watch) would ask from a thread of
/// its own, at the same time as a change). Frames never wait for it: they hand it
/// a change and look at whether the light still answers. A change that failed is
/// tried again after [`Pace::retry_after`]; once [`GONE_AFTER`] requests in a row
/// failed, the light counts as gone. The thread ends when the link is finished or
/// dropped.
struct Link {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl Link {
    /// `on`: whether the light is on as it was just read.
    fn start(name: &str, id: &str, api: Api, pace: Pace, on: bool) -> Result<Self, String> {
        let shared = Arc::new(Shared {
            queue: Mutex::new(Queue { on: Some(on), ..Queue::default() }),
            wake: Condvar::new(),
        });
        let (s, name) = (Arc::clone(&shared), name.to_string());
        let thread = std::thread::Builder::new()
            .name(format!("net-{id}"))
            .spawn(move || run(&api, &s, &name, pace))
            .map_err(|e| format!("cannot start the thread that sends its changes: {e}"))?;
        Ok(Self {
            shared,
            thread: Some(thread),
        })
    }

    /// Hands over the change for the newest frame: it replaces one that hasn't
    /// gone out yet, and the same change again is nothing to send.
    fn want(&self, change: State) {
        let mut q = self.shared.lock();
        if q.latest == Some(change) {
            return;
        }
        q.latest = Some(change);
        q.next = Some(change);
        drop(q);
        self.shared.wake.notify_all();
    }

    /// Somebody turned it off while Candela had it on.
    fn taken(&self) -> bool {
        self.shared.lock().taken
    }

    /// Why the light counts as gone: the last [`GONE_AFTER`] requests failed.
    fn gone(&self) -> Option<String> {
        let q = self.shared.lock();
        (q.failures >= GONE_AFTER).then(|| {
            q.error
                .clone()
                .unwrap_or_else(|| "it doesn't answer".into())
        })
    }

    /// Waits up to `within` until the change asked for last went out (or failed).
    fn flush(&self, within: Duration) {
        let q = self.shared.lock();
        let (_q, _) = self
            .shared
            .wake
            .wait_timeout_while(q, within, |q| !q.stop && (q.busy || q.next.is_some()))
            .unwrap_or_else(|e| e.into_inner());
    }

    /// Ends the thread, after the request under way. Returns whether the light
    /// counted as gone, and whether a change was sent (or tried).
    fn finish(mut self) -> (bool, bool) {
        self.shared.lock().stop = true;
        self.shared.wake.notify_all();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        let q = self.shared.lock();
        (q.failures >= GONE_AFTER, q.touched)
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        self.shared.lock().stop = true;
        self.shared.wake.notify_all();
    }
}

/// The [`Link`] thread.
fn run(api: &Api, shared: &Shared, name: &str, pace: Pace) {
    // The light was just read: no look at it before one interval.
    let mut next_at = Instant::now();
    let mut check_at = next_at + pace.check_every;
    loop {
        let change = {
            let mut q = shared.lock();
            loop {
                if q.stop {
                    return;
                }
                let now = Instant::now();
                if q.taken {
                    // Left alone: nothing more goes to it.
                    q.next = None;
                }
                if now >= next_at {
                    if let Some(change) = q.next.take() {
                        q.busy = true;
                        q.touched = true;
                        break Some(change);
                    }
                    if now >= check_at {
                        q.busy = true;
                        break None;
                    }
                }
                let until = if q.next.is_some() {
                    next_at
                } else {
                    check_at.max(next_at)
                };
                q = shared
                    .wake
                    .wait_timeout(q, until.saturating_duration_since(now))
                    .map_or_else(|e| e.into_inner().0, |(q, _)| q);
            }
        };
        let started = Instant::now();
        // `on` goes only with a change that turns the light on or off.
        let known = shared.lock().on;
        let with_on = change.is_some_and(|c| known != Some(c.on));
        let result = match &change {
            // Off, and to stay off: nothing to send.
            Some(c) if !with_on && c.brightness.is_none() => Ok(None),
            Some(c) => api.put(c, with_on),
            None => api.get(LIGHTS).map(|v| parse_state(&v)),
        };
        let mut q = shared.lock();
        q.busy = false;
        if let Ok(answer) = &result {
            let now_on = answer.as_ref().map(|a| a.on).or(change.filter(|_| with_on).map(|c| c.on));
            // Candela had it on and didn't turn it off: somebody else did.
            let wanted_off = change.is_some_and(|c| !c.on);
            if now_on == Some(false) && q.on == Some(true) && !wanted_off {
                tracing::info!("{name:?}: turned off at its switch or in Elgato's app; Candela leaves it alone");
                q.taken = true;
            }
            if now_on.is_some() {
                q.on = now_on;
            }
        }
        match result.map(drop) {
            Ok(()) => {
                q.failures = 0;
                next_at = started + pace.gap;
            }
            // Never sent (and logged): nothing to try again, nothing learnt of
            // the light.
            Err(Failed::Refused(_)) => next_at = started + pace.gap,
            Err(e) => {
                q.failures += 1;
                q.error = Some(format!("{name:?} {e}"));
                // The newest change is tried again, unless a newer one is waiting.
                if change.is_some() && q.next.is_none() {
                    q.next = q.latest;
                }
                next_at = Instant::now() + pace.retry_after.max(pace.gap);
            }
        }
        check_at = Instant::now() + pace.check_every;
        drop(q);
        shared.wake.notify_all();
    }
}

/// The settings entry for the light that answered at `host`. Its id is
/// `elgato:<serial number>` (its MAC address, or the address, when it gives none).
pub fn light_from(info: &Info, host: &str, port: u16) -> NetLight {
    let own = [&info.serial, &info.mac]
        .into_iter()
        .find(|s| !s.is_empty())
        .map_or_else(|| id_part(host), |s| id_part(s));
    NetLight {
        id: format!("elgato:{own}"),
        kind: NetKind::Elgato,
        host: host.trim().to_string(),
        port: (port != PORT).then_some(port),
        name: if info.name.is_empty() {
            info.product_name()
        } else {
            info.name.clone()
        },
        model: info.product_name(),
        firmware: info.firmware_label(),
        token: None,
        layout: Layout {
            leds: 1,
            ..Default::default()
        },
        hue: None,
    }
}

/// Asks the light at `host` what it is, and checks that it has a light to drive.
pub fn read(host: &str, port: u16) -> Result<NetLight, String> {
    let api = Api::new(host, port, Shows::White, TIMEOUT);
    let failed = |e: Failed| format!("the Elgato light at {host:?} {e}");
    let info = parse_info(&api.get(INFO).map_err(failed)?)
        .ok_or_else(|| format!("what answers at {host:?} isn't an Elgato light"))?;
    parse_state(&api.get(LIGHTS).map_err(failed)?)
        .ok_or_else(|| format!("the Elgato light at {host:?} has no light Candela can drive"))?;
    Ok(light_from(&info, host, port))
}

/// An Elgato light.
pub struct Elgato {
    light: NetLight,
    info: DeviceInfo,
    zones: Vec<ZoneInfo>,
    shows: Shows,
    pace: Pace,
    /// What it showed when Candela took it, given back when Candela lets go.
    before: Option<State>,
    /// Candela sent it a change since it took it: there is something to give back.
    touched: bool,
    link: Option<Link>,
    refind: Refind,
}

impl Elgato {
    /// Opens the light as the settings have it: nothing is sent until it starts.
    pub fn open(light: &NetLight) -> Self {
        let shows = Shows::of(&light.model, None);
        Self {
            info: DeviceInfo {
                id: light.id.clone(),
                name: if light.name.is_empty() {
                    "Elgato light".into()
                } else {
                    light.name.clone()
                },
                vendor: "Elgato".into(),
                kind: match shows {
                    Shows::White => DeviceKind::Other,
                    Shows::Colour => DeviceKind::LedStrip,
                },
                driver: "elgato".into(),
                location: match light.port {
                    Some(p) => format!("{}:{p}", light.host),
                    None => light.host.clone(),
                },
                serial: light.id.strip_prefix("elgato:").map(str::to_string),
                firmware: light.firmware.clone(),
                product: None,
            },
            zones: vec![ZoneInfo::new(
                match shows {
                    Shows::White => "Light",
                    Shows::Colour => "Strip",
                },
                1,
                ZoneLayout::Single,
            )],
            shows,
            pace: Pace::DEFAULT,
            before: None,
            touched: false,
            link: None,
            refind: Refind::new(),
            light: light.clone(),
        }
    }

    fn api(&self, timeout: Duration) -> Api {
        Api::new(&self.light.host, self.light.port(), self.shows, timeout)
    }
}

impl Device for Elgato {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }

    fn capabilities(&self) -> Capabilities {
        let caps = Capabilities::live(FPS).with_note(match self.shows {
            Shows::White => {
                "The light makes white only: Candela shows each colour as the nearest white it makes (2900 to 7000 K: reds and oranges warm, blues cold) at the colour's brightness. Black turns it off."
            }
            Shows::Colour => {
                "One colour for the whole strip: its hue, saturation and brightness. Black turns it off. Candela doesn't play or change the strip's scenes from Elgato's app, and one that was playing isn't started again when Candela lets go."
            }
        });
        caps.with_note(
            "Candela changes the light at most five times a second, one request at a time, and the light fades into each change. Experimental: not yet tried on a real light.",
        )
    }

    fn start(&mut self) -> DeviceResult<()> {
        if let Some(link) = self.link.take() {
            self.touched |= link.finish().1;
        }
        self.refind.starting(&mut self.light);
        let name = self.info.name.clone();
        let api = self.api(TIMEOUT);
        let failed = |e: Failed| match e {
            Failed::Refused(why) => DeviceError::Protocol(why),
            e => DeviceError::Io(format!("{name:?} {e}")),
        };
        let info = parse_info(&api.get(INFO).map_err(failed)?).ok_or_else(|| {
            DeviceError::Protocol(format!("what answers at {:?} isn't an Elgato light", self.light.host))
        })?;
        if light_from(&info, &self.light.host, self.light.port()).id != self.light.id {
            return Err(DeviceError::Protocol(format!(
                "another Elgato light ({}) answers at {:?} now; add this light again with its new address",
                info.product_name(),
                self.light.host
            )));
        }
        let state = parse_state(&api.get(LIGHTS).map_err(failed)?).ok_or_else(|| {
            DeviceError::Protocol(format!("{name:?} answered something unexpected"))
        })?;
        // A light that shows a hue takes colours, whatever its name says.
        self.shows = if state.hue.is_some() {
            Shows::Colour
        } else {
            Shows::of(&info.product, info.board)
        };
        if self.before.is_none() {
            self.before = Some(state);
        }
        let api = Api {
            shows: self.shows,
            ..api
        };
        let link = Link::start(&name, &self.light.id, api, self.pace, state.on).map_err(DeviceError::Io)?;
        self.link = Some(link);
        self.refind.started();
        Ok(())
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        let Some(link) = &self.link else {
            return Ok(());
        };
        if let Some(why) = link.gone() {
            tracing::info!("{why}");
            return Err(DeviceError::Disconnected);
        }
        link.want(change_for(self.shows, colors.first().copied().unwrap_or(Rgb::BLACK)));
        Ok(())
    }

    fn warning(&self) -> Option<String> {
        self.link.as_ref().is_some_and(Link::taken).then(|| crate::TAKEN.to_string())
    }

    fn resend(&self) -> Resend {
        // The light keeps what it was told, and HTTP says whether a change arrived
        // (a failed one is tried again). Telling it again would only undo what the
        // user changed on the light itself or in Elgato's app.
        Resend::NEVER
    }

    fn show_sleep(&mut self, show: &SleepShow<'_>) -> DeviceResult<()> {
        // The light keeps what it shows, so off or dimmed lasts while the PC
        // sleeps. The service may end right after: the change goes out now.
        candela_core::sleep::show_as_frames(self, show)?;
        if let Some(link) = &self.link {
            link.flush(TIMEOUT + self.pace.gap);
        }
        Ok(())
    }

    fn stop(&mut self) -> DeviceResult<()> {
        let Some(link) = self.link.take() else {
            return Ok(());
        };
        let (gone, touched) = link.finish();
        self.touched |= touched;
        if gone {
            // Given back once it answers again and Candela lets go of it then.
            return Ok(());
        }
        let before = self.before.take();
        if !std::mem::take(&mut self.touched) {
            return Ok(());
        }
        if let Some(before) = before
            && let Err(e) = self.api(GIVE_BACK_TIMEOUT).put(&before, true)
        {
            tracing::debug!("{:?}: giving back what it showed: {e}", self.info.name);
            // Given back when Candela lets go of it next, if it answers then.
            self.before = Some(before);
            self.touched = true;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::HttpFake;
    use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

    // python-elgato's test data (`tests/fixtures/`).
    const INFO_KEY_LIGHT: &str = r#"{"productName":"Elgato Key Light","hardwareBoardType":53,"hardwareRevision":1,"macAddress":"AA:BB:CC:DD:EE:FF","firmwareBuildNumber":218,"firmwareVersion":"1.0.3","serialNumber":"CN11A1A00001","displayName":"Frenck","features":["lights"],"wifi-info":{"ssid":"Frenck-IoT","frequencyMHz":2400,"rssi":-48}}"#;
    const INFO_KEY_LIGHT_AIR: &str = r#"{"productName":"Elgato Key Light Air","hardwareBoardType":200,"firmwareBuildNumber":195,"firmwareVersion":"1.0.3","serialNumber":"CW44J2A03032","displayName":"","features":["lights"]}"#;
    const INFO_KEY_LIGHT_MINI: &str = r#"{"productName":"Elgato Key Light Mini","hardwareBoardType":202,"hardwareRevision":0.1,"macAddress":"11:22:33:44:55:66","firmwareBuildNumber":229,"firmwareVersion":"1.0.4","serialNumber":"GW24L1A02987","displayName":"Elgato Key Light Mini","features":["lights"],"wifi-info":{"ssid":"Frenck-IoT","frequencyMHz":2400,"rssi":-41}}"#;
    const INFO_LIGHT_STRIP: &str = r#"{"productName":"Elgato Light Strip","hardwareBoardType":70,"firmwareBuildNumber":211,"firmwareVersion":"1.0.4","serialNumber":"EW52J1A00082","features":["lights"]}"#;
    const STATE_TEMPERATURE: &str =
        r#"{"numberOfLights":1,"lights":[{"on":1,"brightness":21,"temperature":297}]}"#;
    const STATE_COLOR: &str =
        r#"{"numberOfLights":1,"lights":[{"on":1,"hue":358.0,"saturation":6.0,"brightness":50}]}"#;

    fn v(text: &str) -> Value {
        serde_json::from_str(text).unwrap()
    }

    #[test]
    fn information_from_python_elgato_becomes_a_light() {
        let info = parse_info(&v(INFO_KEY_LIGHT)).unwrap();
        assert_eq!(info.board, Some(53));
        let light = light_from(&info, "192.168.1.60", PORT);
        assert_eq!(light.id, "elgato:cn11a1a00001");
        assert_eq!(light.kind, NetKind::Elgato);
        assert_eq!(light.name, "Frenck");
        assert_eq!(light.model, "Elgato Key Light");
        assert_eq!(light.firmware.as_deref(), Some("1.0.3 (218)"));
        assert_eq!((light.port, light.layout.leds), (None, 1));
        assert!(light.check().is_ok());
        assert_eq!(Shows::of(&info.product, info.board), Shows::White);
        // No name of its own: its product's.
        let air = light_from(&parse_info(&v(INFO_KEY_LIGHT_AIR)).unwrap(), "10.0.0.7", 8123);
        assert_eq!((air.name.as_str(), air.port), ("Elgato Key Light Air", Some(8123)));
        let mini = parse_info(&v(INFO_KEY_LIGHT_MINI)).unwrap();
        assert_eq!(light_from(&mini, "10.0.0.8", PORT).id, "elgato:gw24l1a02987");
        assert_eq!(Shows::of(&mini.product, mini.board), Shows::White);
        let strip = parse_info(&v(INFO_LIGHT_STRIP)).unwrap();
        assert_eq!(light_from(&strip, "10.0.0.9", PORT).name, "Elgato Light Strip");
        assert_eq!(Shows::of(&strip.product, strip.board), Shows::Colour);
        // A board without a product name is named after the board.
        let bare = parse_info(&json!({"serialNumber": "X1", "hardwareBoardType": 201})).unwrap();
        assert_eq!(bare.product_name(), "Elgato Ring Light");
        assert_eq!(Shows::of("", Some(206)), Shows::Colour);
        assert_eq!(light_from(&bare, "10.0.0.2", PORT).firmware, None);
        // Other devices aren't Elgato lights.
        assert_eq!(parse_info(&json!({"hello": 1})), None);
        assert_eq!(
            parse_info(&json!({"productName": "Something", "features": ["mic"]})),
            None
        );
        // Neither serial nor MAC address: the address is its id.
        let anon = parse_info(&json!({"productName": "Elgato Key Light"})).unwrap();
        assert_eq!(light_from(&anon, "key-light.local", PORT).id, "elgato:key-light_local");
    }

    #[test]
    fn state_from_python_elgato_is_read() {
        assert_eq!(
            parse_state(&v(STATE_TEMPERATURE)),
            Some(State {
                on: true,
                brightness: Some(21),
                temperature: Some(297),
                ..State::default()
            })
        );
        assert_eq!(
            parse_state(&v(STATE_COLOR)),
            Some(State {
                on: true,
                brightness: Some(50),
                hue: Some(358.0),
                saturation: Some(6.0),
                ..State::default()
            })
        );
        // What a change couldn't give back is left out.
        let odd = parse_state(&json!({"lights": [{"on": false, "brightness": 150, "temperature": 0, "hue": -3}]}));
        assert_eq!(odd, Some(State::default()));
        assert_eq!(parse_state(&json!({"numberOfLights": 0, "lights": []})), None);
        assert_eq!(parse_state(&json!({"lights": [{"brightness": 3}]})), None);
    }

    #[test]
    fn changes_are_the_body_python_elgato_sends() {
        let before = parse_state(&v(STATE_TEMPERATURE)).unwrap();
        assert_eq!(before.body(Shows::White), v(STATE_TEMPERATURE));
        let strip = parse_state(&v(STATE_COLOR)).unwrap();
        assert_eq!(
            strip.body(Shows::Colour),
            json!({"numberOfLights": 1, "lights": [{"on": 1, "brightness": 50, "hue": 358.0, "saturation": 6.0}]})
        );
        // A white light never gets hue and saturation; off leaves the rest as it is.
        assert_eq!(
            strip.body(Shows::White),
            json!({"numberOfLights": 1, "lights": [{"on": 1, "brightness": 50}]})
        );
        assert_eq!(
            State::default().body(Shows::Colour),
            json!({"numberOfLights": 1, "lights": [{"on": 0}]})
        );
        // A strip showing a white gets its colour temperature back.
        let warm = State {
            temperature: Some(250),
            ..before
        };
        assert_eq!(warm.body(Shows::Colour)["lights"][0]["temperature"], 250);
    }

    #[test]
    fn a_white_light_shows_the_nearest_white_at_the_colours_brightness() {
        let white = |c: Rgb| change_for(Shows::White, c);
        let w = white(Rgb::WHITE);
        assert_eq!((w.on, w.brightness), (true, Some(100)));
        // sRGB's white is 6500 K, about 154 mireds.
        assert!((153..=155).contains(&w.temperature.unwrap()), "{w:?}");
        // A warm white of about 3000 K (333 mireds).
        let warm = white(Rgb::new(255, 180, 107)).temperature.unwrap();
        assert!((320..=344).contains(&warm), "{warm}");
        assert_eq!(white(Rgb::new(255, 0, 0)).temperature, Some(MIRED_WARM));
        assert_eq!(white(Rgb::new(255, 120, 0)).temperature, Some(MIRED_WARM));
        assert_eq!(white(Rgb::new(0, 0, 255)).temperature, Some(MIRED_COLD));
        assert_eq!(white(Rgb::new(0, 120, 255)).temperature, Some(MIRED_COLD));
        // Brightness is the brightest channel; the colour temperature doesn't
        // change with it.
        let grey = white(Rgb::new(128, 128, 128));
        assert_eq!(grey.brightness, Some(50));
        assert_eq!(grey.temperature, w.temperature);
        assert_eq!(white(Rgb::new(4, 4, 4)).brightness, Some(WHITE_MIN_BRIGHTNESS));
        assert_eq!(white(Rgb::BLACK), State::default());
        assert_eq!(white(Rgb::new(1, 0, 1)), State::default());
    }

    #[test]
    fn the_light_strip_gets_hue_saturation_and_brightness() {
        let colour = |c: Rgb| {
            let s = change_for(Shows::Colour, c);
            (s.hue.unwrap(), s.saturation.unwrap(), s.brightness.unwrap())
        };
        assert_eq!(colour(Rgb::new(255, 0, 0)), (0.0, 100.0, 100));
        assert_eq!(colour(Rgb::new(0, 255, 0)), (120.0, 100.0, 100));
        assert_eq!(colour(Rgb::new(0, 0, 255)), (240.0, 100.0, 100));
        assert_eq!(colour(Rgb::new(255, 128, 0)), (30.0, 100.0, 100));
        assert_eq!(colour(Rgb::new(128, 128, 128)), (0.0, 0.0, 50));
        assert_eq!(colour(Rgb::new(255, 0, 2)), (0.0, 100.0, 100));
        assert_eq!(change_for(Shows::Colour, Rgb::BLACK), State::default());
        // Every colour's change passes the allow-list, on either kind of light.
        for r in (0..=255).step_by(15) {
            for g in (0..=255).step_by(15) {
                for b in (0..=255).step_by(15) {
                    for shows in [Shows::White, Shows::Colour] {
                        let body = change_for(shows, Rgb::new(r, g, b)).body(shows);
                        assert_eq!(allowed(shows, "PUT", LIGHTS, Some(&body)), Ok(()), "{body}");
                    }
                }
            }
        }
    }

    #[test]
    fn only_the_allow_list_goes_out() {
        let ok = json!({"numberOfLights": 1, "lights": [{"on": 1, "brightness": 50, "temperature": 200}]});
        assert_eq!(allowed(Shows::White, "PUT", LIGHTS, Some(&ok)), Ok(()));
        assert_eq!(allowed(Shows::White, "GET", INFO, None), Ok(()));
        assert_eq!(allowed(Shows::Colour, "GET", LIGHTS, None), Ok(()));
        // What python-elgato (and keylight) can send besides.
        let settings = json!({"powerOnBehavior": 2, "powerOnBrightness": 50, "powerOnTemperature": 230, "switchOnDurationMs": 100, "switchOffDurationMs": 300, "colorChangeDurationMs": 100});
        let refused: Vec<(&str, &str, Option<Value>)> = vec![
            ("POST", "/elgato/identify", None),
            ("POST", "/elgato/restart", None),
            ("PUT", INFO, Some(json!({"displayName": "OMG PUPPIES"}))),
            ("PUT", "/elgato/lights/settings", Some(settings)),
            ("PUT", "/elgato/lights/settings", Some(json!({"battery": {"bypass": 1}}))),
            ("PUT", "/elgato/lights/settings", Some(json!({"battery": {"energySaving": {"enable": 1, "minimumBatteryLevel": 15, "disableWifi": 1, "adjustBrightness": {"enable": 1, "brightness": 10}}}}))),
            ("GET", "/elgato/lights/settings", None),
            ("GET", "/elgato/battery-info", None),
            ("PUT", "/elgato/firmware-update/prepare", Some(json!({"size": 4096}))),
            ("PUT", "/elgato/firmware-update/data?offset=0", None),
            ("POST", "/elgato/firmware-update/execute", None),
            ("PUT", "/elgato/wifi-info", None),
            ("POST", LIGHTS, Some(ok.clone())),
            ("DELETE", LIGHTS, None),
            ("GET", LIGHTS, Some(ok.clone())),
            ("PUT", LIGHTS, None),
            ("PUT", "/elgato/lights/", Some(ok.clone())),
            ("GET", "/elgato/accessory-info?x=1", None),
        ];
        for (method, path, body) in &refused {
            assert!(
                allowed(Shows::Colour, method, path, body.as_ref()).is_err(),
                "{method} {path} {body:?}"
            );
        }
        // Changes with more, or other, than a change of what the light shows.
        let bad = [
            json!({"numberOfLights": 2, "lights": [{"on": 1}]}),
            json!({"numberOfLights": 1, "lights": [{"on": 1}, {"on": 1}]}),
            json!({"numberOfLights": 1, "lights": [{"on": 1}], "powerOnBehavior": 1}),
            json!({"numberOfLights": 1, "lights": [{"on": 1, "powerOnBehavior": 1}]}),
            json!({"numberOfLights": 1, "lights": [{"on": 1, "switchOnDurationMs": 0}]}),
            json!({"numberOfLights": 1, "lights": [{}]}),
            json!({"numberOfLights": 1, "lights": [{"on": true}]}),
            json!({"numberOfLights": 1, "lights": [{"on": 2}]}),
            json!({"numberOfLights": 1, "lights": [{"brightness": 101}]}),
            json!({"numberOfLights": 1, "lights": [{"brightness": -1}]}),
            json!({"numberOfLights": 1, "lights": [{"temperature": 142}]}),
            json!({"numberOfLights": 1, "lights": [{"temperature": 345}]}),
            json!({"numberOfLights": 1, "lights": [{"hue": 360.1}]}),
            json!({"numberOfLights": 1, "lights": [{"saturation": -1.0}]}),
            json!({"numberOfLights": 1, "lights": [{"hue": 10.0, "temperature": 200}]}),
            json!({"numberOfLights": 1, "lights": [{"saturation": 10.0, "temperature": 200}]}),
            json!({"lights": [{"on": 1}]}),
            json!([{"on": 1}]),
        ];
        for body in &bad {
            assert!(allowed(Shows::Colour, "PUT", LIGHTS, Some(body)).is_err(), "{body}");
        }
        // Hue and saturation only go to a light that takes colours.
        let hue = json!({"numberOfLights": 1, "lights": [{"on": 1, "hue": 120.0, "saturation": 50.0}]});
        assert_eq!(allowed(Shows::Colour, "PUT", LIGHTS, Some(&hue)), Ok(()));
        assert!(allowed(Shows::White, "PUT", LIGHTS, Some(&hue)).is_err());
    }

    #[test]
    fn a_request_off_the_list_never_reaches_the_light() {
        let fake = HttpFake::start(|_| (200, "{}".into()));
        let api = Api::new("127.0.0.1", fake.port(), Shows::White, TIMEOUT);
        let r = api.send("POST", "/elgato/identify", None);
        assert!(matches!(r, Err(Failed::Refused(_))), "{r:?}");
        let hue = State {
            on: true,
            hue: Some(10.0),
            saturation: Some(10.0),
            ..State::default()
        };
        // The body leaves the hue out for a white light: what goes is allowed.
        api.put(&hue, true).unwrap();
        assert_eq!(fake.requests().len(), 1);
        assert_eq!(v(&fake.requests()[0].body), json!({"numberOfLights": 1, "lights": [{"on": 1}]}));
        let forged = json!({"numberOfLights": 1, "lights": [{"on": 1, "hue": 10.0}]});
        assert!(api.send("PUT", LIGHTS, Some(&forged)).is_err());
        assert_eq!(fake.requests().len(), 1);
    }

    /// A fake Elgato light on 127.0.0.1: its information (one of python-elgato's
    /// answers) and its state, which a change updates as the light would, with
    /// switches to make it vanish or answer slowly, and a count of the requests
    /// it answers at the same time.
    struct FakeLight {
        http: HttpFake,
        state: Arc<Mutex<Value>>,
        up: Arc<AtomicBool>,
        delay_ms: Arc<AtomicU64>,
        most_at_once: Arc<AtomicUsize>,
        puts: Arc<Mutex<Vec<Instant>>>,
    }

    fn fake_light(info: &'static str, state: &str) -> FakeLight {
        let state = Arc::new(Mutex::new(v(state)["lights"][0].clone()));
        let up = Arc::new(AtomicBool::new(true));
        let delay_ms = Arc::new(AtomicU64::new(0));
        let at_once = Arc::new(AtomicUsize::new(0));
        let most_at_once = Arc::new(AtomicUsize::new(0));
        let puts = Arc::new(Mutex::new(Vec::new()));
        let (s, u, d, now, most, p) = (
            Arc::clone(&state),
            Arc::clone(&up),
            Arc::clone(&delay_ms),
            Arc::clone(&at_once),
            Arc::clone(&most_at_once),
            Arc::clone(&puts),
        );
        let http = HttpFake::start(move |req| {
            most.fetch_max(now.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(d.load(Ordering::SeqCst)));
            let answer = if !u.load(Ordering::SeqCst) {
                (503, String::new())
            } else {
                match (req.method.as_str(), req.path.as_str()) {
                    ("GET", INFO) => (200, info.to_string()),
                    ("GET", LIGHTS) => {
                        let light = s.lock().unwrap().clone();
                        (200, json!({"numberOfLights": 1, "lights": [light]}).to_string())
                    }
                    ("PUT", LIGHTS) => {
                        p.lock().unwrap().push(Instant::now());
                        let change = v(&req.body)["lights"][0].clone();
                        let mut light = s.lock().unwrap();
                        for (k, val) in change.as_object().unwrap() {
                            light[k] = val.clone();
                        }
                        if change.get("temperature").is_some() {
                            light.as_object_mut().unwrap().retain(|k, _| k != "hue" && k != "saturation");
                        } else if change.get("hue").is_some() {
                            light.as_object_mut().unwrap().remove("temperature");
                        }
                        (200, json!({"numberOfLights": 1, "lights": [light.clone()]}).to_string())
                    }
                    _ => (404, String::new()),
                }
            };
            now.fetch_sub(1, Ordering::SeqCst);
            answer
        });
        FakeLight {
            http,
            state,
            up,
            delay_ms,
            most_at_once,
            puts,
        }
    }

    impl FakeLight {
        fn shows(&self) -> Value {
            self.state.lock().unwrap().clone()
        }

        /// Every request so far is one the allow-list lets out.
        fn assert_only_allowed(&self, shows: Shows) {
            for r in self.http.requests() {
                let body = (!r.body.is_empty()).then(|| v(&r.body));
                assert_eq!(allowed(shows, &r.method, &r.path, body.as_ref()), Ok(()), "{r:?}");
            }
        }
    }

    fn device(fake: &FakeLight, info: &str) -> Elgato {
        let light = light_from(&parse_info(&v(info)).unwrap(), "127.0.0.1", fake.http.port());
        let mut dev = Elgato::open(&light);
        dev.pace.check_every = Duration::from_millis(40);
        dev
    }

    /// Waits until the fake light shows what `done` looks for.
    fn wait_for(fake: &FakeLight, done: impl Fn(&Value) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(30);
        while !done(&fake.shows()) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(done(&fake.shows()), "{}", fake.shows());
    }

    #[test]
    fn reading_a_light_over_http() {
        let fake = fake_light(INFO_KEY_LIGHT, STATE_TEMPERATURE);
        let light = read("127.0.0.1", fake.http.port()).unwrap();
        assert_eq!(light.id, "elgato:cn11a1a00001");
        assert_eq!(light.port, Some(fake.http.port()));
        let other = HttpFake::start(|_| (200, r#"{"hello": 1}"#.into()));
        assert!(
            read("127.0.0.1", other.port())
                .unwrap_err()
                .contains("isn't an Elgato light")
        );
        let gone = read("127.0.0.1", crate::fake::closed_port()).unwrap_err();
        assert!(gone.contains("doesn't answer"), "{gone}");
        fake.assert_only_allowed(Shows::White);
        assert!(fake.puts.lock().unwrap().is_empty());
    }

    #[test]
    fn a_key_light_shows_whites_and_gets_its_state_back() {
        let fake = fake_light(INFO_KEY_LIGHT, STATE_TEMPERATURE);
        let mut dev = device(&fake, INFO_KEY_LIGHT);
        assert_eq!(dev.info().kind, DeviceKind::Other);
        assert_eq!(dev.total_leds(), 1);
        assert_eq!(dev.resend(), Resend::NEVER);
        dev.start().unwrap();
        dev.write_frame(&[Rgb::WHITE]).unwrap();
        wait_for(&fake, |s| s["brightness"] == 100);
        assert_eq!(fake.shows()["on"], 1);
        assert!((153..=155).contains(&fake.shows()["temperature"].as_u64().unwrap()));
        dev.write_frame(&[Rgb::new(128, 30, 0)]).unwrap();
        wait_for(&fake, |s| s["brightness"] == 50 && s["temperature"] == 344);
        dev.write_frame(&[Rgb::BLACK]).unwrap();
        wait_for(&fake, |s| s["on"] == 0);
        // Off keeps the brightness and colour temperature it had.
        assert_eq!(fake.shows()["brightness"], 50);
        dev.stop().unwrap();
        assert_eq!(fake.shows(), v(STATE_TEMPERATURE)["lights"][0]);
        fake.assert_only_allowed(Shows::White);
        assert!(fake.http.count("PUT", LIGHTS) >= 4);
        // Stopped, it sends nothing more.
        let n = fake.http.requests().len();
        dev.write_frame(&[Rgb::WHITE]).unwrap();
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(fake.http.requests().len(), n);
    }

    #[test]
    fn the_light_strip_shows_colours_and_gets_its_own_back() {
        let fake = fake_light(INFO_LIGHT_STRIP, STATE_COLOR);
        let mut dev = device(&fake, INFO_LIGHT_STRIP);
        assert_eq!(dev.info().kind, DeviceKind::LedStrip);
        dev.start().unwrap();
        dev.write_frame(&[Rgb::new(0, 0, 255)]).unwrap();
        wait_for(&fake, |s| s["hue"] == 240.0);
        assert_eq!(fake.shows()["saturation"], 100.0);
        assert_eq!(fake.shows()["brightness"], 100);
        dev.stop().unwrap();
        assert_eq!(fake.shows(), v(STATE_COLOR)["lights"][0]);
        fake.assert_only_allowed(Shows::Colour);
        assert!(
            dev.capabilities()
                .notes
                .iter()
                .any(|n| n.contains("whole strip"))
        );
    }

    #[test]
    fn a_light_strip_showing_white_gets_colours_and_its_white_back() {
        let fake = fake_light(INFO_LIGHT_STRIP, STATE_TEMPERATURE);
        let mut dev = device(&fake, INFO_LIGHT_STRIP);
        dev.start().unwrap();
        dev.write_frame(&[Rgb::new(255, 0, 0)]).unwrap();
        wait_for(&fake, |s| s["hue"] == 0.0 && s.get("temperature").is_none());
        dev.stop().unwrap();
        assert_eq!(fake.shows(), v(STATE_TEMPERATURE)["lights"][0]);
        fake.assert_only_allowed(Shows::Colour);
    }

    #[test]
    fn nothing_changed_is_nothing_to_give_back() {
        let fake = fake_light(INFO_KEY_LIGHT, STATE_TEMPERATURE);
        let mut dev = device(&fake, INFO_KEY_LIGHT);
        dev.start().unwrap();
        std::thread::sleep(Duration::from_millis(120));
        dev.stop().unwrap();
        assert_eq!(fake.http.count("PUT", LIGHTS), 0);
        // The looks at the light while nothing changed are reads.
        assert!(fake.http.count("GET", LIGHTS) >= 2);
    }

    #[test]
    fn a_give_back_that_failed_is_tried_again_at_the_next_stop() {
        let fake = fake_light(INFO_KEY_LIGHT, STATE_TEMPERATURE);
        let mut dev = device(&fake, INFO_KEY_LIGHT);
        dev.start().unwrap();
        dev.write_frame(&[Rgb::WHITE]).unwrap();
        wait_for(&fake, |s| s["brightness"] == 100);
        fake.up.store(false, Ordering::SeqCst);
        dev.stop().unwrap();
        assert_eq!(fake.shows()["brightness"], 100);
        // Started again and stopped without a frame: what it showed before
        // Candela first took it comes back.
        fake.up.store(true, Ordering::SeqCst);
        dev.start().unwrap();
        dev.stop().unwrap();
        assert_eq!(fake.shows(), v(STATE_TEMPERATURE)["lights"][0]);
        fake.assert_only_allowed(Shows::White);
    }

    /// Changes that don't turn it on or off leave `on` out, so a light turned off at
    /// its switch stays off; Candela then leaves it alone, as with WiZ.
    #[test]
    fn a_light_turned_off_by_hand_stays_off() {
        let fake = fake_light(INFO_KEY_LIGHT, STATE_TEMPERATURE);
        let mut dev = device(&fake, INFO_KEY_LIGHT);
        dev.start().unwrap();
        dev.write_frame(&[Rgb::WHITE]).unwrap();
        wait_for(&fake, |s| s["brightness"] == 100);
        let bodies = || fake.http.requests().into_iter().filter(|r| r.method == "PUT").map(|r| v(&r.body)).collect::<Vec<_>>();
        assert!(bodies().iter().all(|b| b["lights"][0].get("on").is_none()), "it was on already: {:?}", bodies());
        // Turned off at its switch.
        fake.state.lock().unwrap()["on"] = json!(0);
        dev.write_frame(&[Rgb::new(128, 30, 0)]).unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        while dev.warning().is_none() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(dev.warning().as_deref(), Some(crate::TAKEN));
        assert_eq!(fake.shows()["on"], 0, "still off");
        let n = fake.http.count("PUT", LIGHTS);
        dev.write_frame(&[Rgb::WHITE]).unwrap();
        std::thread::sleep(GAP * 2);
        assert_eq!(fake.http.count("PUT", LIGHTS), n, "left alone");
        assert_eq!(fake.shows()["on"], 0);
        // Black turns it off with `on`, and a colour on again.
        dev.stop().unwrap();
        let fake = fake_light(INFO_KEY_LIGHT, STATE_TEMPERATURE);
        let mut dev = device(&fake, INFO_KEY_LIGHT);
        dev.start().unwrap();
        dev.write_frame(&[Rgb::BLACK]).unwrap();
        wait_for(&fake, |s| s["on"] == 0);
        dev.write_frame(&[Rgb::WHITE]).unwrap();
        wait_for(&fake, |s| s["on"] == 1 && s["brightness"] == 100);
        assert_eq!(dev.warning(), None);
        dev.stop().unwrap();
        fake.assert_only_allowed(Shows::White);
    }

    #[test]
    fn changes_are_paced_and_the_newest_wins() {
        let fake = fake_light(INFO_LIGHT_STRIP, STATE_COLOR);
        let mut dev = device(&fake, INFO_LIGHT_STRIP);
        dev.pace.check_every = Duration::from_secs(60);
        dev.start().unwrap();
        let started = Instant::now();
        for i in 0..40u8 {
            dev.write_frame(&[Rgb::new(255, i * 6, 0)]).unwrap();
            std::thread::sleep(Duration::from_millis(20));
        }
        // The same colour again is nothing new to send.
        let last = Rgb::new(10, 200, 30);
        for _ in 0..5 {
            dev.write_frame(&[last]).unwrap();
        }
        let elapsed = started.elapsed();
        let want = change_for(Shows::Colour, last);
        wait_for(&fake, |s| s["hue"] == want.hue.unwrap() && s["brightness"] == want.brightness.unwrap());
        let puts = fake.puts.lock().unwrap().clone();
        let most = elapsed.as_millis() as usize / GAP.as_millis() as usize + 2;
        assert!(puts.len() <= most, "{} changes in {elapsed:?}", puts.len());
        assert!(puts.len() >= 3, "{}", puts.len());
        // Frames came every 20 ms; the changes went out no closer than the gap (less
        // what a busy PC may shift them on their way to the fake; `most` holds the pace
        // over all of them).
        for pair in puts.windows(2) {
            assert!(pair[1] - pair[0] >= GAP / 3, "{:?}", pair[1] - pair[0]);
        }
        std::thread::sleep(GAP + Duration::from_millis(100));
        assert_eq!(fake.puts.lock().unwrap().len(), puts.len());
        dev.stop().unwrap();
    }

    #[test]
    fn one_request_at_a_time_and_frames_never_wait() {
        let fake = fake_light(INFO_KEY_LIGHT, STATE_TEMPERATURE);
        let mut dev = device(&fake, INFO_KEY_LIGHT);
        dev.pace.check_every = Duration::from_millis(10);
        dev.pace.gap = Duration::from_millis(5);
        dev.start().unwrap();
        // The light takes 100 ms for each answer; frames come every 7 ms, with
        // pauses in which it is looked at.
        fake.delay_ms.store(100, Ordering::SeqCst);
        for n in 0..30u8 {
            let t = Instant::now();
            dev.write_frame(&[Rgb::new(n * 8, 255, 255 - n * 8)]).unwrap();
            assert!(t.elapsed() < Duration::from_millis(50), "{:?}", t.elapsed());
            let pause = if n % 6 == 5 { 250 } else { 7 };
            std::thread::sleep(Duration::from_millis(pause));
        }
        dev.stop().unwrap();
        assert!(fake.http.count("PUT", LIGHTS) >= 4);
        assert!(fake.http.count("GET", LIGHTS) >= 2);
        assert_eq!(fake.most_at_once.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_change_that_failed_goes_out_again() {
        let fake = fake_light(INFO_KEY_LIGHT, STATE_TEMPERATURE);
        let mut dev = device(&fake, INFO_KEY_LIGHT);
        dev.pace.retry_after = Duration::from_millis(50);
        dev.start().unwrap();
        fake.up.store(false, Ordering::SeqCst);
        dev.write_frame(&[Rgb::new(255, 0, 0)]).unwrap();
        let failures = |dev: &Elgato| dev.link.as_ref().map_or(0, |l| l.shared.lock().failures);
        let deadline = Instant::now() + Duration::from_secs(30);
        while failures(&dev) == 0 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(failures(&dev) >= 1);
        assert_eq!(fake.shows()["brightness"], 21);
        fake.up.store(true, Ordering::SeqCst);
        wait_for(&fake, |s| s["brightness"] == 100 && s["temperature"] == 344);
        assert!(dev.write_frame(&[Rgb::new(255, 0, 0)]).is_ok());
        dev.stop().unwrap();
        assert_eq!(fake.shows(), v(STATE_TEMPERATURE)["lights"][0]);
    }

    #[test]
    fn a_light_that_disappears_is_gone_and_comes_back() {
        let fake = fake_light(INFO_KEY_LIGHT_MINI, STATE_TEMPERATURE);
        let mut dev = device(&fake, INFO_KEY_LIGHT_MINI);
        dev.pace.retry_after = Duration::from_millis(50);
        dev.start().unwrap();
        dev.write_frame(&[Rgb::WHITE]).unwrap();
        wait_for(&fake, |s| s["brightness"] == 100);
        fake.up.store(false, Ordering::SeqCst);
        let deadline = Instant::now() + Duration::from_secs(30);
        let gone = loop {
            let t = Instant::now();
            let r = dev.write_frame(&[Rgb::new(9, 9, 9)]);
            assert!(t.elapsed() < Duration::from_millis(50));
            if r.is_err() || Instant::now() > deadline {
                break r;
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        assert!(matches!(gone, Err(DeviceError::Disconnected)), "{gone:?}");
        dev.stop().unwrap();
        // While it is gone it doesn't start; once it answers again, it does, and
        // what it showed before Candela first took it comes back at the end.
        assert!(dev.start().is_err());
        fake.up.store(true, Ordering::SeqCst);
        dev.start().unwrap();
        dev.write_frame(&[Rgb::new(0, 0, 255)]).unwrap();
        wait_for(&fake, |s| s["temperature"] == 143);
        dev.stop().unwrap();
        assert_eq!(fake.shows(), v(STATE_TEMPERATURE)["lights"][0]);
        fake.assert_only_allowed(Shows::White);
    }

    #[test]
    fn another_light_at_the_address_isnt_driven() {
        let fake = fake_light(INFO_KEY_LIGHT_AIR, STATE_TEMPERATURE);
        let mut dev = device(&fake, INFO_KEY_LIGHT);
        let e = dev.start().unwrap_err();
        assert!(e.to_string().contains("another Elgato light"), "{e}");
        assert!(fake.puts.lock().unwrap().is_empty());
    }

    #[test]
    fn the_sleep_goes_out_before_the_pc_sleeps() {
        let fake = fake_light(INFO_KEY_LIGHT, STATE_TEMPERATURE);
        let mut dev = device(&fake, INFO_KEY_LIGHT);
        dev.start().unwrap();
        dev.write_frame(&[Rgb::WHITE]).unwrap();
        assert!(dev.sleep_lighting().off_and_dim);
        dev.show_sleep(&SleepShow::Off).unwrap();
        assert_eq!(fake.shows()["on"], 0);
        dev.show_sleep(&SleepShow::Dim {
            level: 0.5,
            last: &[Rgb::WHITE],
        })
        .unwrap();
        assert_eq!(fake.shows()["brightness"], 50);
        dev.stop().unwrap();
    }
}
