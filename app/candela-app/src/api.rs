//! The service's API, as far as the tray menu and the dashboard windows need it
//! (see docs/develop/api/README.md).
//!
//! The service wants the local token from programs on this PC (`Authorization:
//! Bearer`, see `local_token_file.rs`). The app sends it only to this account's
//! own service: one whose instance file has a secret, and only right after the
//! service has proved it knows that secret for a fresh nonce (`GET
//! /api/status?nonce=…`, asked without the token, before every request that
//! carries it: [`Client::proved`]). A proof that fails sends nothing more, and the
//! service counts as gone. So another account's program, or one that took the
//! address after the service ended, never sees it. A dashboard window asks many times a
//! second, on one connection it keeps ([`Session`]): there the service proves itself
//! once, before anything else, and the token goes only to that same connection's other
//! end, which can't become another program.

use crate::config;
use crate::http::{self, Answer, Connection};
use crate::instance_file::{self, Instance};
use crate::words::{Lang, messages};
use serde_json::{Value, json};
use std::net::SocketAddr;
use std::time::Duration;

/// Requests to this machine are answered in milliseconds; this only bounds a
/// service that hangs.
const TIMEOUT: Duration = Duration::from_secs(3);

/// What `GET /api/status` says.
#[derive(Clone, Debug, PartialEq)]
pub struct Status {
    pub version: String,
    /// Master brightness, 0..=1.
    pub brightness: f32,
    pub active_profile: String,
    /// Settings → System, Start-up: open the window when the app starts with
    /// Windows (`startup.open_window`; off for services without it).
    pub open_window: bool,
    /// The alerts on now and the countdown to a shutdown, if one runs (`alerts`;
    /// none for services without alerts).
    pub alerts: Alerts,
    /// The service's notices that aren't alerts (`notices`; none from services
    /// without): a microphone's effects dropped off.
    pub notices: Vec<ServiceNotice>,
    /// What the tray shows besides Candela's icon (`tray`).
    pub tray: TrayWanted,
}

/// A notice of the service's that isn't an alert's: one notification each, which
/// opens its page of the website.
#[derive(Clone, Debug)]
pub struct ServiceNotice {
    /// Names what it tells: another id is news.
    pub id: String,
    pub title: String,
    pub text: String,
    /// The page a click opens (`#/audio/devices/…`); `None` for one the app
    /// wouldn't put in an address.
    pub page: Option<String>,
    /// Seconds since it came, when the status was read.
    pub since_s: f64,
}

/// The same notice a few seconds later is the same state.
impl PartialEq for ServiceNotice {
    fn eq(&self, other: &Self) -> bool {
        (&self.id, &self.title, &self.text, &self.page) == (&other.id, &other.title, &other.text, &other.page)
    }
}

/// `alerts` of `GET /api/status`, as far as the tray needs it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Alerts {
    /// The language their names and texts are in, the one the service speaks: the
    /// app's too. `None` when it doesn't say (to a program that isn't signed in).
    pub language: Option<Lang>,
    /// The names of the alerts on now that notify.
    pub on: Vec<String>,
    /// The alerts on now, for Windows notifications (`notices.rs`).
    pub active: Vec<ActiveAlert>,
    /// Those that ended in the last half minute, one of which may have come and
    /// gone between two looks (none for services without `ended`).
    pub ended: Vec<ActiveAlert>,
    pub countdown: Option<Countdown>,
}

/// An alert on now, or on a moment ago.
#[derive(Clone, Debug)]
pub struct ActiveAlert {
    pub id: String,
    /// How often its rule was changed while it was on: one with a higher number is
    /// news, not the same trouble again. 0 from services that don't say.
    pub edits: u32,
    pub name: String,
    /// What started it: "Pump (Galahad II LCD) stopped".
    pub text: Option<String>,
    /// Seconds since it came on, when the status was read.
    pub since_s: f64,
    /// Seconds since another fan or pump got into the same trouble, if one did
    /// while it was on.
    pub joined_s: Option<f64>,
    /// Seconds since it ended; `None` while it is on.
    pub ended_s: Option<f64>,
    /// Its rule shows it on every page (and so as a notification).
    pub notify: bool,
    /// Its rule has a sound of Candela's, which the service plays, or none: the
    /// notification is silent.
    pub silent: bool,
    /// It is about new firmware for a device: a click opens where it is installed.
    pub firmware: bool,
}

/// The same alert, still on: how long it has been doesn't count, so the state,
/// read every few seconds, only changes when something else does.
impl PartialEq for ActiveAlert {
    fn eq(&self, other: &Self) -> bool {
        (&self.id, self.edits, &self.name, &self.text, self.notify, self.ended_s.is_some())
            == (&other.id, other.edits, &other.name, &other.text, other.notify, other.ended_s.is_some())
    }
}

/// A countdown to a shutdown or sleep that an alert started; it can be cancelled.
#[derive(Clone, Debug, PartialEq)]
pub struct Countdown {
    /// The alert's name.
    pub alert: String,
    /// It ends in sleep instead of a shutdown.
    pub sleep: bool,
    /// Seconds left when the status was read.
    pub left_s: u32,
}

/// What the tray shows besides Candela's icon, as the status says (both off for
/// services without it): ask `GET /api/tray` only when one is on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TrayWanted {
    /// Temperatures in the tooltip.
    pub temps: bool,
    /// A value drawn as the icon.
    pub icon: bool,
}

/// What `GET /api/tray` says.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TrayValues {
    /// The tooltip's lines, "CPU 54 °C".
    pub lines: Vec<String>,
    /// The text drawn as the icon ("54"); `None` while there is no value.
    pub icon: Option<String>,
    /// What the icon shows, "CPU 54 °C".
    pub icon_line: Option<String>,
}

/// What `GET /api/profiles` says.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Profiles {
    /// The profile running now (an auto-profile rule may have chosen it).
    pub active: String,
    pub names: Vec<String>,
    /// An auto-profile rule (a running game) is in effect.
    pub auto: bool,
}

/// A dashboard window, as `GET /api/lcd/windows` lists it: a screen the service
/// draws a dashboard for, shown full screen on a monitor (see docs/develop/api/lcd-screens.md).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScreenWindow {
    /// The screen's id, e.g. `window:1`.
    pub id: String,
    pub name: String,
    /// The size its pictures are drawn at, in pixels.
    pub width: u32,
    pub height: u32,
}

/// What `GET /api/lcd/windows` says: the windows, and the sizes the service takes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScreenWindows {
    pub windows: Vec<ScreenWindow>,
    pub limits: WindowLimits,
}

/// The sizes a dashboard window may have.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowLimits {
    pub min_side: u32,
    pub max_side: u32,
    pub max_pixels: u32,
}

impl Default for WindowLimits {
    /// The service's (`lcd/window.rs`), for an answer without them.
    fn default() -> Self {
        Self {
            min_side: 64,
            max_side: 7680,
            max_pixels: 2560 * 1600,
        }
    }
}

/// This account's service, at one address.
#[derive(Clone, Debug)]
pub struct Client {
    addr: SocketAddr,
    /// The instance the service there must answer as (its instance file): its id,
    /// and the proof of its secret; `None` for a service older than the file, which
    /// answers with no id.
    instance: Option<Instance>,
    /// Where the local token comes from (its file; the tests' own).
    token_source: fn() -> Option<String>,
}

/// Why an answer isn't from this account's service.
const NOT_OURS: &str = "another Candela answers at this address (another Windows account's, \
                        or one that has ended since)";

impl Client {
    /// A client for a `bind` address and the instance expected there; `None` when
    /// the address can't be resolved.
    pub fn new(bind: &str, instance: Option<Instance>) -> Option<Self> {
        config::connect_addr(bind).map(|addr| Self {
            addr,
            instance,
            token_source: config::local_token,
        })
    }

    /// The local token, for this account's own service only: one whose instance
    /// file has a secret (whose proof [`Client::status`] checks). A service older
    /// than the secret needs none.
    fn token(&self) -> Option<String> {
        self.instance.as_ref().filter(|i| i.secret.is_some())?;
        (self.token_source)()
    }

    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// A request to this account's service, signed in with the local token (when
    /// there is one to send), right after the service proved it is that one
    /// ([`Client::proved`]).
    fn call(&self, method: &str, path: &str, body: Option<&Value>) -> Result<Value, String> {
        self.proved()?;
        self.call_as(method, path, body, self.token().as_deref())
    }

    /// `GET /api/status` with a fresh nonce and no token: the answer, when it is
    /// this account's service's (see [`is_instance`]). Asked before every request
    /// that may carry the token, so the token goes only to a service that has just
    /// proved it is the account's own.
    fn proved(&self) -> Result<Value, String> {
        let nonce = instance_file::nonce();
        let v = self.call_as("GET", &format!("/api/status?nonce={nonce}"), None, None)?;
        parse_status(&v).ok_or_else(|| "another program answers at this address".to_string())?;
        if !is_instance(&v, self.instance.as_ref(), &nonce) {
            return Err(NOT_OURS.to_string());
        }
        Ok(v)
    }

    fn call_as(&self, method: &str, path: &str, body: Option<&Value>, token: Option<&str>) -> Result<Value, String> {
        let body = body.map(|b| b.to_string().into_bytes());
        let r = http::request(self.addr, method, path, body.as_deref(), token, TIMEOUT)
            .map_err(|e| no_answer(self.addr, &e))?;
        let value: Value = serde_json::from_slice(&r.body).unwrap_or(Value::Null);
        if (200..300).contains(&r.status) {
            Ok(value)
        } else {
            Err(api_error(r.status, &value))
        }
    }

    /// Opens a connection to keep to this account's service, which proves first of all
    /// that it is that one ([`is_instance`]), asked without the token.
    fn session(&self) -> Result<Session, String> {
        let mut connection = Connection::open(self.addr, TIMEOUT).map_err(|e| no_answer(self.addr, &e))?;
        let nonce = instance_file::nonce();
        let answer = connection
            .get(&format!("/api/status?nonce={nonce}"), None, None)
            .map_err(|e| no_answer(self.addr, &e))?;
        let v: Value = serde_json::from_slice(&answer.body).unwrap_or(Value::Null);
        parse_status(&v).ok_or_else(|| "another program answers at this address".to_string())?;
        if !is_instance(&v, self.instance.as_ref(), &nonce) {
            return Err(NOT_OURS.to_string());
        }
        Ok(Session { connection, addr: self.addr, token: self.token() })
    }

    /// `GET /api/status`, with a fresh nonce. Fails unless the answer is this
    /// account's Candela's (see [`is_instance`]). Asked without the token first;
    /// when the service then says the app isn't signed in (`signed_in: false`, only
    /// the part that finds it), asked again with the token for the whole status.
    /// Without a token to send (none made yet, or unreadable), that part: the
    /// service runs, even if the menu can't show its state.
    pub fn status(&self) -> Result<Status, String> {
        let v = self.proved()?;
        let status = parse_status(&v).ok_or_else(|| "another program answers at this address".to_string())?;
        if v.get("signed_in").and_then(Value::as_bool) != Some(false) {
            return Ok(status);
        }
        let Some(token) = self.token() else {
            return Ok(status);
        };
        let nonce = instance_file::nonce();
        match self.call_as("GET", &format!("/api/status?nonce={nonce}"), None, Some(&token)) {
            Ok(full) if is_instance(&full, self.instance.as_ref(), &nonce) => Ok(parse_status(&full).unwrap_or(status)),
            Ok(_) => Err(NOT_OURS.to_string()),
            Err(_) => Ok(status),
        }
    }

    /// `POST /api/local/ticket`: a one-time ticket that signs a window or browser
    /// in (`/local?ticket=…`, see [`config::signed_in_url`]). Only from this
    /// account's own service, with the token.
    pub fn ticket(&self) -> Result<String, String> {
        let token = self
            .token()
            .ok_or("there is no local token to sign in with (Candela makes it when it starts)")?;
        self.proved()?;
        let v = self.call_as("POST", "/api/local/ticket", None, Some(&token))?;
        v.get("ticket")
            .and_then(Value::as_str)
            .filter(|t| !t.is_empty() && t.bytes().all(|b| b.is_ascii_hexdigit()))
            .map(str::to_string)
            .ok_or_else(|| "Candela gave no ticket".to_string())
    }

    /// `GET /api/profiles`.
    pub fn profiles(&self) -> Result<Profiles, String> {
        parse_profiles(&self.call("GET", "/api/profiles", None)?)
            .ok_or_else(|| "the profile list could not be read".to_string())
    }

    /// `GET /api/tray`: the temperatures for the tooltip and the icon.
    pub fn tray(&self) -> Result<TrayValues, String> {
        Ok(parse_tray(&self.call("GET", "/api/tray", None)?))
    }

    /// `POST /api/quick` with `lighting_on` or `lighting_off`: the service keeps the
    /// brightness the lighting comes back to, the same for the hotkeys and every page.
    pub fn set_lighting(&self, on: bool) -> Result<(), String> {
        let body = json!({ "action": if on { "lighting_on" } else { "lighting_off" } });
        self.call("POST", "/api/quick", Some(&body)).map(drop)
    }

    /// `POST /api/profiles/{name}/activate`.
    pub fn activate_profile(&self, name: &str) -> Result<(), String> {
        let path = format!("/api/profiles/{}/activate", encode_path_segment(name));
        self.call("POST", &path, None).map(drop)
    }

    /// `POST /api/alerts/cancel`: cancels the countdown to a shutdown or sleep;
    /// `true` when one ran.
    pub fn cancel_countdown(&self) -> Result<bool, String> {
        let v = self.call("POST", "/api/alerts/cancel", Some(&json!({})))?;
        Ok(v.get("cancelled").and_then(Value::as_bool).unwrap_or(false))
    }

    /// `POST /api/appearance/reset`: the website's look goes back to Candela Light
    /// and Dark, like Windows, with the themes' own accent and custom CSS off; the
    /// user's themes stay (Settings → Appearance, "If a theme makes Candela hard to
    /// use").
    pub fn reset_theme(&self) -> Result<(), String> {
        self.call("POST", "/api/appearance/reset", Some(&json!({})))
            .map(drop)
    }

    /// `POST /api/gpu/stock` ("GPU to stock"): every graphics card's clocks
    /// back to stock, the offsets first. What became of each. Only this account's
    /// service.
    pub fn gpu_stock(&self) -> Result<Vec<CardBack>, String> {
        Ok(parse_cards_back(&self.call("POST", "/api/gpu/stock", Some(&json!({})))?))
    }

    /// `POST /api/shutdown`: the service hands every device back to its own
    /// hardware effect and exits a few seconds after answering. Only this
    /// account's: never another account's service that took the address since.
    pub fn shutdown(&self) -> Result<Stopping, String> {
        self.call("POST", "/api/shutdown", Some(&json!({})))
            .map(|v| parse_stopping(&v))
    }

    /// `GET /api/lcd/windows`: the dashboard windows. Fails for a service without
    /// them.
    pub fn windows(&self) -> Result<ScreenWindows, String> {
        parse_windows(&self.call("GET", "/api/lcd/windows", None)?)
            .ok_or_else(|| "the dashboard windows could not be read".to_string())
    }

    /// `PATCH /api/lcd/windows/{id}`: draws a dashboard window's pictures at a new
    /// size.
    pub fn resize_window(&self, id: &str, width: u32, height: u32) -> Result<(), String> {
        let path = format!("/api/lcd/windows/{}", encode_path_segment(id));
        let body = json!({ "width": width, "height": height });
        self.call("PATCH", &path, Some(&body)).map(drop)
    }
}

/// A connection to this account's service that is kept, for many requests a second.
struct Session {
    connection: Connection,
    addr: SocketAddr,
    /// The local token, as its file had it when the connection was opened.
    token: Option<String>,
}

impl Session {
    fn get(&mut self, path: &str, etag: Option<&str>) -> Result<Answer, String> {
        self.connection
            .get(path, self.token.as_deref(), etag)
            .map_err(|e| no_answer(self.addr, &e))
    }
}

/// This account's service, for a thread that asks it again and again: on one
/// connection while that lasts, and wherever the service is by then on the next (a new
/// start may listen on another port, with a new id and token).
pub struct Link {
    /// The service as it is to be found now.
    find: Box<dyn FnMut() -> Option<Client> + Send>,
    session: Option<Session>,
}

impl Link {
    pub fn new(find: impl FnMut() -> Option<Client> + Send + 'static) -> Self {
        Self { find: Box::new(find), session: None }
    }

    /// `GET path`, signed in; 304 while what is there still has `etag`. (Not on a new
    /// connection: a service that started again counts its pictures from 1 again.)
    pub fn get(&mut self, path: &str, etag: Option<&str>) -> Result<Answer, String> {
        let mut kept = self.session.take().filter(|s| s.connection.usable());
        loop {
            let old = kept.is_some();
            let mut session = match kept.take() {
                Some(session) => session,
                None => (self.find)().ok_or("the service's address is unknown")?.session()?,
            };
            match session.get(path, etag.filter(|_| old)) {
                // The service, or the token, may be another since: at once with a new one.
                Err(_) | Ok(Answer { status: 401, .. }) if old => {}
                Err(e) => return Err(e),
                Ok(answer) => {
                    if answer.status != 401 {
                        self.session = Some(session);
                    }
                    return Ok(answer);
                }
            }
        }
    }
}

fn no_answer(addr: SocketAddr, e: &std::io::Error) -> String {
    format!("Candela does not answer at {}: {e}", config::authority(addr))
}

/// Whether a status answer (to a request with `nonce`) comes from the service
/// expected: the one with the instance file's id and, when the file has a secret,
/// the proof of it for that nonce (the id alone, which the service gives anyone,
/// proves nothing); without the file, only a service that has no id (one older than
/// the file; a newer one there is another account's).
pub fn is_instance(status: &Value, expected: Option<&Instance>, nonce: &str) -> bool {
    match expected {
        Some(instance) => instance.answered_by(status, nonce),
        None => status.get("instance").and_then(Value::as_str).is_none(),
    }
}

/// The message of an error answer (`{"error": "..."}`), or the status code.
fn api_error(status: u16, body: &Value) -> String {
    match body.get("error").and_then(Value::as_str) {
        Some(msg) => format!("Candela answered: {msg}"),
        None if status == 404 => "this version of the Candela service doesn't support that".into(),
        None => format!("Candela answered HTTP {status}"),
    }
}

/// Reads a status answer; `None` unless it looks like Candela's (it has `uptime_s`,
/// as the service's own check expects).
pub fn parse_status(v: &Value) -> Option<Status> {
    v.get("uptime_s")?;
    Some(Status {
        version: v.get("version")?.as_str()?.to_string(),
        brightness: v.get("brightness").and_then(Value::as_f64).unwrap_or(1.0) as f32,
        active_profile: v
            .get("active_profile")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        open_window: v
            .pointer("/startup/open_window")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        alerts: parse_alerts(v),
        notices: parse_notices(v),
        tray: TrayWanted {
            temps: v.pointer("/tray/temps").and_then(Value::as_bool).unwrap_or(false),
            icon: v.pointer("/tray/icon").and_then(Value::as_bool).unwrap_or(false),
        },
    })
}

/// `alerts` of a status answer.
fn parse_alerts(v: &Value) -> Alerts {
    let list = v.pointer("/alerts/active").and_then(Value::as_array);
    let on = list
        .map(|list| {
            list.iter()
                .filter(|a| a.get("notify").and_then(Value::as_bool) == Some(true))
                .filter_map(|a| a.get("name")?.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    let text = |a: &Value, key: &str| a.get(key).and_then(Value::as_str).map(str::to_string);
    let seconds = |a: &Value, key: &str| Some(a.get(key)?.as_f64()?.clamp(0.0, 1e9));
    let alert = |a: &Value| {
        Some(ActiveAlert {
            id: text(a, "id")?,
            edits: a.get("edits").and_then(Value::as_u64).and_then(|n| n.try_into().ok()).unwrap_or(0),
            name: text(a, "name")?,
            text: text(a, "text"),
            since_s: seconds(a, "since_s").unwrap_or(0.0),
            joined_s: seconds(a, "joined_s"),
            ended_s: seconds(a, "ended_s"),
            notify: a.get("notify").and_then(Value::as_bool) == Some(true),
            // (A service without it: Windows' own sound, as always.)
            silent: a.get("sound").and_then(Value::as_str).is_some_and(|s| s != "windows"),
            firmware: false,
        })
    };
    let alerts = |list: Option<&Vec<Value>>| -> Vec<ActiveAlert> { list.into_iter().flatten().filter_map(alert).collect() };
    let mut active = alerts(list);
    // Urgent new firmware for a device: said like an alert that came on, in Windows only.
    active.extend(alerts(v.get("firmware").and_then(Value::as_array)).into_iter().map(|a| ActiveAlert { notify: true, firmware: true, ..a }));
    let ended = alerts(v.pointer("/alerts/ended").and_then(Value::as_array));
    let countdown = v.pointer("/alerts/countdown").and_then(|c| {
        Some(Countdown {
            alert: c.get("name")?.as_str()?.to_string(),
            sleep: c.get("action").and_then(Value::as_str) == Some("suspend"),
            left_s: c.get("left_s").and_then(Value::as_f64)?.clamp(0.0, 86_400.0).round() as u32,
        })
    });
    let language = v.pointer("/alerts/language").and_then(Value::as_str).map(Lang::of);
    Alerts { language, on, active, ended, countdown }
}

/// `notices` of a status answer. A page only of the characters an address of
/// the website has (it goes into the window's address as it is).
fn parse_notices(v: &Value) -> Vec<ServiceNotice> {
    let text = |n: &Value, key: &str| n.get(key).and_then(Value::as_str).map(str::to_string);
    let page = |n: &Value| {
        text(n, "page").filter(|p| {
            p.starts_with("#/") && p.len() <= 512 && p.chars().all(|c| c.is_ascii_alphanumeric() || "#/%-_.~".contains(c))
        })
    };
    let notice = |n: &Value| {
        Some(ServiceNotice {
            id: text(n, "id")?,
            title: text(n, "title")?,
            text: text(n, "text").unwrap_or_default(),
            page: page(n),
            since_s: n.get("since_s").and_then(Value::as_f64).unwrap_or(0.0).clamp(0.0, 1e9),
        })
    };
    v.get("notices").and_then(Value::as_array).into_iter().flatten().filter_map(notice).collect()
}

/// The longest text drawn as the icon ("4.8k").
const MAX_ICON_TEXT: usize = 5;

/// Reads a tray answer; what doesn't read is left out.
pub fn parse_tray(v: &Value) -> TrayValues {
    let text = |p: &str| v.pointer(p).and_then(Value::as_str).map(str::trim).filter(|t| !t.is_empty());
    TrayValues {
        lines: v
            .get("lines")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect())
            .unwrap_or_default(),
        icon: text("/icon_value/text")
            .filter(|t| t.chars().count() <= MAX_ICON_TEXT)
            .map(str::to_string),
        icon_line: text("/icon_value/tooltip").map(str::to_string),
    }
}

/// Reads a profiles answer.
pub fn parse_profiles(v: &Value) -> Option<Profiles> {
    let names = v
        .get("profiles")?
        .as_array()?
        .iter()
        .filter_map(|n| n.as_str().map(str::to_string))
        .collect();
    Some(Profiles {
        active: v
            .get("active")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        names,
        auto: v.get("auto").is_some_and(|a| !a.is_null()),
    })
}

/// What the service says when asked to stop (`POST /api/shutdown`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stopping {
    /// A screen's memory is being written: the stop waits for it, at most this long.
    /// `None` when nothing is written, and from services older than the answer.
    pub flash_wait: Option<Duration>,
}

pub fn parse_stopping(v: &Value) -> Stopping {
    let busy = v.get("flash_busy").and_then(Value::as_bool).unwrap_or(false);
    let wait = v.get("flash_wait_s").and_then(Value::as_u64).unwrap_or(0);
    Stopping { flash_wait: busy.then(|| Duration::from_secs(wait)) }
}

/// Reads a dashboard-window list; windows that don't look right are left out.
pub fn parse_windows(v: &Value) -> Option<ScreenWindows> {
    let side = |w: &Value, key: &str| {
        w.get(key)?
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .filter(|n| *n > 0)
    };
    let windows = v
        .get("windows")?
        .as_array()?
        .iter()
        .filter_map(|w| {
            Some(ScreenWindow {
                id: w.get("id")?.as_str()?.to_string(),
                name: w.get("name")?.as_str()?.to_string(),
                width: side(w, "width")?,
                height: side(w, "height")?,
            })
        })
        .collect();
    let mut limits = WindowLimits::default();
    if let Some(l) = v.get("limits") {
        limits.min_side = side(l, "min_side").unwrap_or(limits.min_side);
        limits.max_side = side(l, "max_side").unwrap_or(limits.max_side);
        limits.max_pixels = side(l, "max_pixels").unwrap_or(limits.max_pixels);
    }
    Some(ScreenWindows { windows, limits })
}

/// Percent-encodes a profile name for a URL path, like `encodeURIComponent`
/// (names may contain `/`, `:`, `?`, spaces and anything else).
pub fn encode_path_segment(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// What became of a graphics card that "GPU to stock" put back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardBack {
    name: String,
    pub ok: bool,
    note: Option<String>,
    error: Option<String>,
}

/// The answer of `POST /api/gpu/stock`.
fn parse_cards_back(v: &Value) -> Vec<CardBack> {
    let text = |c: &Value, key: &str| c.get(key).and_then(Value::as_str).map(str::to_string);
    let cards = v.get("cards").and_then(Value::as_array);
    cards
        .into_iter()
        .flatten()
        .map(|c| CardBack {
            name: text(c, "name").unwrap_or_else(|| "GPU".into()),
            ok: c.get("ok").and_then(Value::as_bool).unwrap_or(false),
            note: text(c, "note"),
            error: text(c, "error"),
        })
        .collect()
}

impl CardBack {
    /// "RTX 3090: back to its stock clocks".
    pub fn line(&self, lang: Lang) -> String {
        let not = lang.of_text(&messages::CARD_NOT_BACK);
        let colon = lang.colon();
        let what = match (self.ok, &self.note, &self.error) {
            (_, Some(note), _) => messages::card_note(lang, note).to_string(),
            (true, None, _) => lang.of_text(&messages::CARD_BACK).to_string(),
            (false, None, Some(e)) => format!("{not}{colon} {e}"),
            (false, None, None) => not.to_string(),
        };
        format!("{}{colon} {what}", self.name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::tests::{serve, serve_once};

    /// A status answer of a service older than the instance file (no id).
    const STATUS: &[u8] =
        b"HTTP/1.1 200 OK\r\nContent-Length: 35\r\n\r\n{\"version\":\"0.1.16\",\"uptime_s\":1.0}";
    /// A status answer of the service whose instance id is `mine`.
    const MINE: &[u8] = b"HTTP/1.1 200 OK\r\nContent-Length: 53\r\n\r\n\
                          {\"version\":\"0.1.17\",\"uptime_s\":1.0,\"instance\":\"mine\"}";
    /// Another account's service, which took the address.
    const THEIRS: &[u8] = b"HTTP/1.1 200 OK\r\nContent-Length: 55\r\n\r\n\
                            {\"version\":\"0.1.17\",\"uptime_s\":1.0,\"instance\":\"theirs\"}";
    const OK: &[u8] = b"HTTP/1.1 200 OK\r\nContent-Length: 11\r\n\r\n{\"ok\":true}";
    const SECRET: &str = "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";

    /// The instance file of the service whose id is `mine`; `secret`: one written
    /// by a version with the secret.
    fn mine(secret: bool) -> Instance {
        Instance {
            id: "mine".into(),
            pid: 7,
            addr: SocketAddr::from(([127, 0, 0, 1], 7733)),
            secret: secret.then(|| SECRET.to_string()),
        }
    }

    /// A server that answers `count` status requests, one connection each, with
    /// `answer(nonce)`, the nonce each request was sent with.
    fn serve_status(count: usize, answer: impl Fn(&str) -> Value + Send + 'static) -> SocketAddr {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            for _ in 0..count {
                let (mut conn, _) = listener.accept().unwrap();
                let mut head = Vec::new();
                let mut byte = [0u8; 1];
                while !head.ends_with(b"\r\n\r\n") && conn.read(&mut byte).unwrap() == 1 {
                    head.push(byte[0]);
                }
                let head = String::from_utf8(head).unwrap();
                let nonce = head
                    .split_once("GET /api/status?nonce=")
                    .and_then(|(_, rest)| rest.split(' ').next())
                    .unwrap_or_default();
                let body = answer(nonce).to_string();
                let reply = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}", body.len());
                conn.write_all(reply.as_bytes()).unwrap();
            }
        });
        addr
    }

    #[test]
    fn only_this_accounts_service_is_trusted() {
        let nonce = instance_file::nonce();
        let proof = instance_file::proof(SECRET, &nonce);
        let (me, old) = (mine(true), mine(false));
        assert!(is_instance(&json!({ "instance": "mine", "proof": proof }), Some(&me), &nonce));
        // The id alone proves nothing: the service gives it to anyone.
        assert!(!is_instance(&json!({ "instance": "mine" }), Some(&me), &nonce));
        assert!(!is_instance(&json!({ "instance": "mine", "proof": proof }), Some(&me), "0011223344556677"));
        assert!(!is_instance(&json!({ "instance": "theirs", "proof": proof }), Some(&me), &nonce));
        assert!(!is_instance(&json!({}), Some(&me), &nonce));
        // An instance file without a secret was written by an older service: its id.
        assert!(is_instance(&json!({ "instance": "mine" }), Some(&old), &nonce));
        assert!(!is_instance(&json!({ "instance": "theirs" }), Some(&old), &nonce));
        // Without an instance file: only a service older than the file.
        assert!(is_instance(&json!({}), None, &nonce));
        assert!(!is_instance(&json!({ "instance": "theirs" }), None, &nonce));

        // The service itself, asked with a fresh nonce each time.
        let addr = serve_status(2, |nonce| {
            assert!(instance_file::valid_nonce(nonce), "{nonce:?}");
            json!({ "version": "0.1.19", "uptime_s": 1.0, "instance": "mine",
                    "proof": instance_file::proof(SECRET, nonce) })
        });
        let ours = Client::new(&addr.to_string(), Some(mine(true))).unwrap();
        assert_eq!(ours.status().unwrap().version, "0.1.19");
        assert_eq!(ours.status().unwrap().version, "0.1.19");

        // A program that took the address and repeats the id: not shown, and never
        // told to stop.
        let (addr, rx) = serve(vec![MINE, OK]);
        let client = Client::new(&addr.to_string(), Some(mine(true))).unwrap();
        assert!(client.shutdown().unwrap_err().contains("another Candela"));
        assert!(rx.recv().unwrap().starts_with("GET /api/status?nonce="));
        assert!(rx.recv_timeout(std::time::Duration::from_millis(300)).is_err(), "no shutdown sent");
        // An older service, whose instance file has no secret: its id, as before.
        let (addr, _rx) = serve(vec![MINE]);
        let older = Client::new(&addr.to_string(), Some(mine(false))).unwrap();
        assert_eq!(older.status().unwrap().version, "0.1.17");

        // Another account's service on the address: not shown, and never stopped.
        let (addr, rx) = serve(vec![THEIRS, OK]);
        let client = Client::new(&addr.to_string(), Some(mine(false))).unwrap();
        assert!(client.shutdown().unwrap_err().contains("another Candela"));
        assert!(rx.recv().unwrap().starts_with("GET /api/status?nonce="));
        assert!(rx.recv_timeout(std::time::Duration::from_millis(300)).is_err(), "no shutdown sent");
        let (addr, _rx) = serve(vec![THEIRS]);
        let legacy = Client::new(&addr.to_string(), None).unwrap();
        assert!(legacy.status().is_err());
    }

    /// A service that wants the local token: answers each request's head (its
    /// status line and headers) with `answer(head)`, and sends the heads on.
    fn serve_heads(
        count: usize,
        answer: impl Fn(&str) -> Value + Send + 'static,
    ) -> (SocketAddr, std::sync::mpsc::Receiver<String>) {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for _ in 0..count {
                let (mut conn, _) = listener.accept().unwrap();
                let mut head = Vec::new();
                let mut byte = [0u8; 1];
                while !head.ends_with(b"\r\n\r\n") && conn.read(&mut byte).unwrap() == 1 {
                    head.push(byte[0]);
                }
                let head = String::from_utf8(head).unwrap();
                let body = answer(&head).to_string();
                let reply = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}", body.len());
                conn.write_all(reply.as_bytes()).unwrap();
                let _ = tx.send(head);
            }
        });
        (addr, rx)
    }

    const TOKEN: &str = "5f0c1d2e3a4b59687786a5b4c3d2e1f05f0c1d2e3a4b59687786a5b4c3d2e1f0";

    /// The status as the service answers it: the part that finds it without the
    /// token, the whole one with it.
    fn status_for(head: &str) -> Value {
        let nonce = head
            .split_once("GET /api/status?nonce=")
            .and_then(|(_, rest)| rest.split(' ').next())
            .unwrap_or_default();
        let proof = instance_file::proof(SECRET, nonce);
        if head.contains(&format!("Authorization: Bearer {TOKEN}\r\n")) {
            json!({ "version": "0.1.20", "uptime_s": 1.0, "instance": "mine", "proof": proof,
                    "brightness": 0.5, "active_profile": "Gaming" })
        } else {
            json!({ "version": "0.1.20", "uptime_s": 1.0, "instance": "mine", "proof": proof, "signed_in": false })
        }
    }

    /// The token goes only to this account's service, once it has proved it is
    /// that one: the first status request never carries it.
    #[test]
    fn the_local_token_goes_only_to_this_accounts_service() {
        let (addr, rx) = serve_heads(2, status_for);
        let mut client = Client::new(&addr.to_string(), Some(mine(true))).unwrap();
        client.token_source = || Some(TOKEN.to_string());
        let status = client.status().unwrap();
        assert_eq!((status.brightness, status.active_profile.as_str()), (0.5, "Gaming"), "the whole status");
        let first = rx.recv().unwrap();
        assert!(first.starts_with("GET /api/status?nonce=") && !first.contains("Authorization"), "{first}");
        assert!(rx.recv().unwrap().contains(&format!("\r\nAuthorization: Bearer {TOKEN}\r\n")));

        // Without a token to send: the part that says it runs.
        let (addr, rx) = serve_heads(1, status_for);
        let mut client = Client::new(&addr.to_string(), Some(mine(true))).unwrap();
        client.token_source = || None;
        assert_eq!(client.status().unwrap().version, "0.1.20");
        assert!(!rx.recv().unwrap().contains("Authorization"));

        // A program that took the address and gives no proof never sees it.
        let (addr, rx) = serve_heads(1, |_| json!({ "version": "0.1.20", "uptime_s": 1.0, "instance": "mine", "signed_in": false }));
        let mut client = Client::new(&addr.to_string(), Some(mine(true))).unwrap();
        client.token_source = || Some(TOKEN.to_string());
        assert!(client.status().unwrap_err().contains("another Candela"));
        assert!(client.ticket().is_err());
        assert!(!rx.recv().unwrap().contains("Authorization"));
        assert!(rx.recv_timeout(std::time::Duration::from_millis(300)).is_err(), "nothing more sent");

        // An older service (no secret in its file) needs no token, and gets none.
        let (addr, rx) = serve(vec![MINE, OK]);
        let mut older = Client::new(&addr.to_string(), Some(mine(false))).unwrap();
        older.token_source = || Some(TOKEN.to_string());
        older.shutdown().unwrap();
        assert!(!rx.recv().unwrap().contains("Authorization"));
        assert!(!rx.recv().unwrap().contains("Authorization"));
    }

    /// Every request that carries the token comes right after a fresh proof, asked
    /// without it; when the proof is wrong or missing (a program took the port after
    /// the service ended), nothing more is sent.
    #[test]
    fn the_token_goes_out_only_right_after_a_fresh_proof() {
        let profiles = json!({ "active": "Calm", "profiles": ["Calm"] });
        let answer = move |head: &str| if head.starts_with("GET /api/profiles ") { profiles.clone() } else { status_for(head) };
        let (addr, rx) = serve_heads(4, answer);
        let mut client = Client::new(&addr.to_string(), Some(mine(true))).unwrap();
        client.token_source = || Some(TOKEN.to_string());
        for _ in 0..2 {
            assert_eq!(client.profiles().unwrap().active, "Calm");
            let (proof, request) = (rx.recv().unwrap(), rx.recv().unwrap());
            assert!(proof.starts_with("GET /api/status?nonce=") && !proof.contains("Authorization"), "{proof}");
            assert!(request.starts_with("GET /api/profiles ") && request.contains(&format!("Bearer {TOKEN}")), "{request}");
        }
        // A wrong proof, or none: the request isn't sent.
        for wrong in [json!({ "version": "0.1.20", "uptime_s": 1.0, "instance": "mine", "proof": "00", "signed_in": false }),
                      json!({ "version": "0.1.20", "uptime_s": 1.0, "instance": "mine", "signed_in": false })] {
            let (addr, rx) = serve_heads(2, move |_| wrong.clone());
            let mut client = Client::new(&addr.to_string(), Some(mine(true))).unwrap();
            client.token_source = || Some(TOKEN.to_string());
            assert!(client.profiles().unwrap_err().contains("another Candela"));
            assert!(client.set_lighting(false).is_err());
            for _ in 0..2 {
                let head = rx.recv().unwrap();
                assert!(head.starts_with("GET /api/status?nonce=") && !head.contains("Authorization"), "{head}");
            }
        }
    }

    /// A service whose connections are kept, up to `connections` of them one after the
    /// other, each ended after `requests` requests: what `answer(head)` says goes out,
    /// and the heads come back with their connection's number.
    fn serve_sessions(
        connections: usize,
        requests: usize,
        answer: impl Fn(&str) -> (u16, Value) + Send + 'static,
    ) -> (SocketAddr, std::sync::mpsc::Receiver<(usize, String)>) {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for n in 0..connections {
                let (mut conn, _) = listener.accept().unwrap();
                for _ in 0..requests {
                    let mut head = Vec::new();
                    let mut byte = [0u8; 1];
                    while !head.ends_with(b"\r\n\r\n") && conn.read(&mut byte).unwrap_or(0) == 1 {
                        head.push(byte[0]);
                    }
                    if !head.ends_with(b"\r\n\r\n") {
                        break;
                    }
                    let head = String::from_utf8(head).unwrap();
                    let (status, body) = answer(&head);
                    let body = body.to_string();
                    let reply = format!("HTTP/1.1 {status} x\r\nContent-Length: {}\r\n\r\n{body}", body.len());
                    conn.write_all(reply.as_bytes()).unwrap();
                    let _ = tx.send((n, head));
                }
            }
        });
        (addr, rx)
    }

    fn link_to(addr: SocketAddr, token: fn() -> Option<String>) -> Link {
        Link::new(move || {
            let mut client = Client::new(&addr.to_string(), Some(mine(true)))?;
            client.token_source = token;
            Some(client)
        })
    }

    #[test]
    fn a_kept_connection_proves_the_service_once_and_then_carries_the_token() {
        let (addr, rx) = serve_sessions(2, 3, |head| (200, status_for(head)));
        let mut link = link_to(addr, || Some(TOKEN.to_string()));
        for _ in 0..3 {
            assert_eq!(link.get("/api/lcds/window%3A1/preview", Some("\"4\"")).unwrap().status, 200);
        }
        let heads: Vec<(usize, String)> = rx.iter().take(5).collect();
        // (The service ends the first connection after three requests: the third picture
        // comes on a second one, which is proved first too.)
        assert_eq!(heads.iter().map(|(n, _)| *n).collect::<Vec<_>>(), [0, 0, 0, 1, 1]);
        for (at, (_, head)) in heads.iter().enumerate() {
            let proof = at == 0 || at == 3;
            assert_eq!(head.starts_with("GET /api/status?nonce="), proof, "{at}: {head}");
            assert_eq!(head.contains(&format!("Bearer {TOKEN}")), !proof, "{at}: {head}");
            // The first picture of each connection comes whatever the last one was.
            assert_eq!(head.contains("If-None-Match: \"4\""), at == 2, "{at}: {head}");
        }
    }

    #[test]
    fn a_kept_connection_without_the_proof_never_sees_the_token() {
        let wrong = json!({ "version": "0.1.20", "uptime_s": 1.0, "instance": "mine", "proof": "00" });
        for (status, answer) in [(200, wrong), (200, json!({ "hello": 1 })), (500, Value::Null)] {
            let (addr, rx) = serve_sessions(1, 2, move |_| (status, answer.clone()));
            let mut link = link_to(addr, || Some(TOKEN.to_string()));
            assert!(link.get("/api/lcds/window%3A1/preview", None).is_err());
            drop(link);
            let heads: Vec<_> = rx.iter().collect();
            assert_eq!(heads.len(), 1, "{heads:?}");
            assert!(!heads[0].1.contains("Authorization"));
        }
    }

    #[test]
    fn a_new_token_is_read_when_the_old_one_is_refused() {
        // The first connection takes the token at first, then no more.
        let asked = std::sync::atomic::AtomicUsize::new(0);
        let answer = move |head: &str| match asked.fetch_add(1, std::sync::atomic::Ordering::Relaxed) {
            2 => (401, json!({ "local": true })),
            _ => (200, status_for(head)),
        };
        let (addr, rx) = serve_sessions(3, 3, answer);
        let mut link = link_to(addr, || Some(TOKEN.to_string()));
        assert_eq!(link.get("/a", None).unwrap().status, 200);
        assert_eq!(link.get("/b", None).unwrap().status, 200, "asked again on a new connection");
        assert_eq!(rx.iter().take(5).map(|(n, _)| n).collect::<Vec<_>>(), [0, 0, 0, 1, 1]);
        // One refused there too is what the service says; the next request starts anew.
        let (addr, rx) = serve_sessions(3, 3, |head| match head.starts_with("GET /api/status") {
            true => (200, status_for(head)),
            false => (401, json!({ "local": true })),
        });
        let mut link = link_to(addr, || None);
        assert_eq!(link.get("/a", None).unwrap().status, 401);
        assert_eq!(link.get("/a", None).unwrap().status, 401);
        assert_eq!(rx.iter().take(4).map(|(n, _)| n).collect::<Vec<_>>(), [0, 0, 1, 1]);
        // Nobody there: an error, each time.
        let mut nobody = Link::new(|| None);
        assert!(nobody.get("/a", None).is_err());
    }

    #[test]
    fn a_ticket_is_asked_for_with_the_token() {
        let (addr, rx) = serve_heads(2, |head| {
            if head.starts_with("POST /api/local/ticket ") {
                json!({ "ticket": "00112233445566778899aabbccddeeff", "link": "/local?ticket=00112233445566778899aabbccddeeff" })
            } else {
                status_for(head)
            }
        });
        let mut client = Client::new(&addr.to_string(), Some(mine(true))).unwrap();
        client.token_source = || Some(TOKEN.to_string());
        assert_eq!(client.ticket().unwrap(), "00112233445566778899aabbccddeeff");
        let heads: Vec<String> = (0..2).map(|_| rx.recv().unwrap()).collect();
        assert!(heads[0].starts_with("GET /api/status?nonce=") && !heads[0].contains("Authorization"), "{}", heads[0]);
        assert!(heads[1].starts_with("POST /api/local/ticket HTTP/1.1\r\n"), "{}", heads[1]);
        assert!(heads[1].contains(&format!("\r\nAuthorization: Bearer {TOKEN}\r\n")));
        // No token: no ticket (the window opens unsigned, and the website says why).
        let (addr, _rx) = serve_heads(1, status_for);
        let mut client = Client::new(&addr.to_string(), Some(mine(true))).unwrap();
        client.token_source = || None;
        assert!(client.ticket().unwrap_err().contains("no local token"));
    }

    #[test]
    fn reset_theme_asks_this_accounts_service_only() {
        let (addr, rx) = serve(vec![MINE, OK]);
        let client = Client::new(&addr.to_string(), Some(mine(false))).unwrap();
        client.reset_theme().unwrap();
        assert!(rx.recv().unwrap().starts_with("GET /api/status?nonce="));
        assert!(rx.recv().unwrap().starts_with("POST /api/appearance/reset HTTP/1.1"));
        // Another account's service on the address keeps its look.
        let (addr, rx) = serve(vec![THEIRS, OK]);
        let client = Client::new(&addr.to_string(), Some(mine(false))).unwrap();
        assert!(client.reset_theme().unwrap_err().contains("another Candela"));
        assert!(rx.recv().unwrap().starts_with("GET /api/status?nonce="));
        assert!(rx.recv_timeout(std::time::Duration::from_millis(300)).is_err(), "no reset sent");
    }

    #[test]
    fn gpu_to_stock_asks_this_accounts_service_only() {
        let (addr, rx) = serve(vec![MINE, OK]);
        let client = Client::new(&addr.to_string(), Some(mine(false))).unwrap();
        client.gpu_stock().unwrap();
        assert!(rx.recv().unwrap().starts_with("GET /api/status?nonce="));
        assert!(rx.recv().unwrap().starts_with("POST /api/gpu/stock HTTP/1.1"));
        let (addr, rx) = serve(vec![THEIRS, OK]);
        let client = Client::new(&addr.to_string(), Some(mine(false))).unwrap();
        assert!(client.gpu_stock().unwrap_err().contains("another Candela"));
        assert!(rx.recv().unwrap().starts_with("GET /api/status?nonce="));
        assert!(rx.recv_timeout(std::time::Duration::from_millis(300)).is_err(), "nothing sent");
        let answer = json!({ "cards": [
            { "id": "a", "name": "RTX 5090", "ok": true },
            { "id": "b", "name": "RTX 4060", "ok": true, "note": "already at stock" },
            { "id": "c", "name": "RX 9070", "ok": false, "error": "the driver refused" },
        ] });
        let cards = parse_cards_back(&answer);
        assert_eq!(cards.iter().map(|c| c.ok).collect::<Vec<_>>(), [true, true, false]);
        let lines = |lang| cards.iter().map(|c| c.line(lang)).collect::<Vec<_>>();
        assert_eq!(
            lines(Lang::En),
            ["RTX 5090: back to its stock clocks", "RTX 4060: already at stock", "RX 9070: not back to stock: the driver refused"]
        );
        assert_eq!(lines(Lang::Fr)[2], "RX 9070\u{a0}: pas revenue à l’origine\u{a0}: the driver refused");
        assert!(parse_cards_back(&json!({ "ok": true })).is_empty());
    }

    #[test]
    fn status_answers() {
        let v = json!({ "version": "0.1.2", "uptime_s": 3.5, "brightness": 0.25,
                        "active_profile": "War Thunder", "devices": 9 });
        assert_eq!(
            parse_status(&v),
            Some(Status {
                version: "0.1.2".into(),
                brightness: 0.25,
                active_profile: "War Thunder".into(),
                open_window: false,
                alerts: Alerts::default(),
                notices: Vec::new(),
                tray: TrayWanted::default(),
            })
        );
        // A microphone's effects dropped off: its page, if it is one an address
        // takes.
        let told = json!({ "version": "0.2.0", "uptime_s": 1, "notices": [
            { "id": "micfx:removed:{5e0c}", "title": "The microphone's effects are off", "text": "Windows took them off Mic",
              "page": "#/audio/devices/%7B0.0.1.00000000%7D.%7B5e0c%7D", "since_s": 4 },
            { "id": "micfx:removed:{x}", "title": "x", "page": "#/audio'; alert(1); '", "since_s": 1 },
            { "title": "no id" }] });
        let notices = parse_status(&told).unwrap().notices;
        assert_eq!(notices.len(), 2);
        assert_eq!((notices[0].page.as_deref(), notices[0].since_s), (Some("#/audio/devices/%7B0.0.1.00000000%7D.%7B5e0c%7D"), 4.0));
        assert_eq!((notices[1].page.as_deref(), notices[1].text.as_str()), (None, ""));
        let opens = json!({ "version": "0.1.17", "uptime_s": 1, "startup": { "open_window": true, "delay_s": 0 } });
        assert!(parse_status(&opens).unwrap().open_window);
        // Alerts: those that notify, and the countdown to a shutdown.
        let alerting = json!({ "version": "0.1.18", "uptime_s": 300, "alerts": {
            "active": [{ "id": "a1", "name": "Pump stopped", "notify": true }, { "id": "a3", "name": "Quiet", "notify": false }],
            "countdown": { "id": "a1", "name": "Pump stopped", "action": "shutdown", "left_s": 44.0, "total_s": 60.0 } } });
        let alerts = parse_status(&alerting).unwrap().alerts;
        assert_eq!(alerts.on, ["Pump stopped"]);
        assert_eq!(alerts.active.len(), 2);
        assert_eq!((alerts.active[1].id.as_str(), alerts.active[1].notify), ("a3", false));
        // Silent where the rule has another sound than Windows' own, or none.
        let silent = |sound: Value| {
            let on = json!({ "version": "0.2.0", "uptime_s": 1, "alerts": { "active": [{ "id": "a1", "name": "x", "sound": sound }] } });
            parse_status(&on).unwrap().alerts.active[0].silent
        };
        assert_eq!([Value::Null, json!("windows"), json!("none"), json!("tethys")].map(silent), [false, false, true, true]);
        // What notifications need: the text, how long it has been on, and what ended a
        // moment ago.
        let stalled = json!({ "version": "0.1.19", "uptime_s": 300, "alerts": { "active": [
            { "id": "a1", "name": "A fan or pump stopped", "when": "stalled", "text": "Pump (AIO) stopped",
              "since_s": 12, "notify": true, "edits": 2, "profile": null, "power": "none" }],
            "ended": [{ "id": "a3", "name": "WireView fault", "since_s": 9, "ended_s": 6, "notify": true },
              { "id": "a4", "name": "Fan control lost", "since_s": 90, "joined_s": 30, "ended_s": 1, "notify": true }], "countdown": null } });
        let read = parse_status(&stalled).unwrap().alerts;
        assert_eq!(read.language, None, "a service that doesn't say");
        let german = json!({ "version": "0.2.0", "uptime_s": 1, "alerts": { "language": "de" } });
        assert_eq!(parse_status(&german).unwrap().alerts.language, Some(Lang::De));
        let a = &read.active[0];
        assert_eq!((a.text.as_deref(), a.since_s, a.ended_s), (Some("Pump (AIO) stopped"), 12.0, None));
        assert_eq!((a.edits, read.ended[0].edits), (2, 0));
        let over: Vec<_> = read.ended.iter().map(|a| (a.id.as_str(), a.since_s, a.joined_s, a.ended_s)).collect();
        assert_eq!(over, [("a3", 9.0, None, Some(6.0)), ("a4", 90.0, Some(30.0), Some(1.0))]);
        // The same alert a few seconds later is the same state.
        let mut later = a.clone();
        later.since_s = 22.0;
        assert_eq!(*a, later);
        later.edits = 3;
        assert_ne!(*a, later);
        assert_eq!(
            alerts.countdown,
            Some(Countdown { alert: "Pump stopped".into(), sleep: false, left_s: 44 })
        );
        let calm = json!({ "version": "0.1.18", "uptime_s": 300, "alerts": { "active": [], "countdown": null } });
        assert_eq!(parse_status(&calm).unwrap().alerts, Alerts::default());
        // Urgent new firmware for a device is said like an alert, but isn't one that is on.
        let news = json!({ "version": "0.2.0", "uptime_s": 300, "alerts": { "active": [], "countdown": null },
            "firmware": [{ "id": "firmware:example:hub_pro:1.4.0", "name": "Hub Pro", "text": "firmware 1.4.0", "since_s": 3 }] });
        let news = parse_status(&news).unwrap().alerts;
        assert!(news.on.is_empty());
        assert_eq!((news.active.len(), news.active[0].notify, news.active[0].firmware), (1, true, true));
        let tray = json!({ "version": "0.1.19", "uptime_s": 1, "tray": { "temps": true, "icon": false } });
        assert_eq!(parse_status(&tray).unwrap().tray, TrayWanted { temps: true, icon: false });
        // Another program's JSON is not Candela.
        assert_eq!(parse_status(&json!({ "version": "1.0" })), None);
        assert_eq!(parse_status(&Value::Null), None);
    }

    #[test]
    fn profile_answers() {
        let v = json!({ "active": "War Thunder", "selected": "Default",
                        "auto": { "process": "aces.exe", "profile": "War Thunder", "pause_devices": [] },
                        "profiles": ["Default", "War Thunder"] });
        assert_eq!(
            parse_profiles(&v),
            Some(Profiles {
                active: "War Thunder".into(),
                names: vec!["Default".into(), "War Thunder".into()],
                auto: true
            })
        );
        let v = json!({ "active": "Default", "selected": "Default", "auto": null, "profiles": ["Default"] });
        assert!(!parse_profiles(&v).unwrap().auto);
        assert_eq!(parse_profiles(&json!({ "active": "x" })), None);
    }

    #[test]
    fn tray_answers() {
        let v = json!({ "tooltip": true, "lines": ["CPU 54 °C", "GPU 61 °C"],
                        "icon_value": { "name": "cpu.temp", "text": "54", "tooltip": "CPU 54 °C" } });
        assert_eq!(
            parse_tray(&v),
            TrayValues {
                lines: vec!["CPU 54 °C".into(), "GPU 61 °C".into()],
                icon: Some("54".into()),
                icon_line: Some("CPU 54 °C".into()),
            }
        );
        // No value yet, a text too long for an icon, or nothing at all.
        assert_eq!(parse_tray(&json!({ "lines": [], "icon_value": { "text": null } })), TrayValues::default());
        assert_eq!(parse_tray(&json!({ "icon_value": { "text": "123456" } })).icon, None);
        assert_eq!(parse_tray(&Value::Null), TrayValues::default());
    }

    #[test]
    fn names_are_encoded_for_paths() {
        assert_eq!(encode_path_segment("Default"), "Default");
        assert_eq!(encode_path_segment("War Thunder"), "War%20Thunder");
        assert_eq!(encode_path_segment("a/b:c?d#e%f"), "a%2Fb%3Ac%3Fd%23e%25f");
        assert_eq!(encode_path_segment("Grün"), "Gr%C3%BCn");
    }

    #[test]
    fn activate_uses_the_encoded_name() {
        let (addr, rx) = serve(vec![STATUS, OK]);
        let client = Client::new(&addr.to_string(), None).unwrap();
        client.activate_profile("War Thunder").unwrap();
        assert!(rx.recv().unwrap().starts_with("GET /api/status?nonce="));
        let req = rx.recv().unwrap();
        assert!(
            req.starts_with("POST /api/profiles/War%20Thunder/activate HTTP/1.1\r\n"),
            "{req}"
        );
    }

    #[test]
    fn errors_carry_the_service_message() {
        let (addr, _rx) = serve(vec![
            STATUS,
            b"HTTP/1.1 404 Not Found\r\nContent-Length: 28\r\n\r\n{\"error\":\"no profile Ghost\"}",
        ]);
        let client = Client::new(&addr.to_string(), None).unwrap();
        assert_eq!(
            client.activate_profile("Ghost").unwrap_err(),
            "Candela answered: no profile Ghost"
        );
        assert_eq!(
            api_error(404, &Value::Null),
            "this version of the Candela service doesn't support that"
        );
        assert_eq!(api_error(500, &Value::Null), "Candela answered HTTP 500");
    }

    #[test]
    fn dashboard_window_answers() {
        let v = json!({
            "windows": [
                { "id": "window:1", "name": "Side panel", "width": 1920, "height": 480 },
                { "id": "window:2", "name": "Broken", "width": 0, "height": 480 },
                { "id": "window:3", "width": 800, "height": 480 }
            ],
            "limits": { "max_windows": 8, "min_side": 64, "max_side": 7680, "max_pixels": 4096000, "max_name": 60 }
        });
        let list = parse_windows(&v).unwrap();
        assert_eq!(
            list.windows,
            [ScreenWindow { id: "window:1".into(), name: "Side panel".into(), width: 1920, height: 480 }]
        );
        assert_eq!(list.limits, WindowLimits::default());
        let v = json!({ "windows": [], "limits": { "max_pixels": 1000000 } });
        assert_eq!(parse_windows(&v).unwrap().limits.max_pixels, 1_000_000);
        assert_eq!(parse_windows(&json!({ "error": "no" })), None);
    }

    #[test]
    fn resizing_a_window_patches_its_size() {
        let (addr, rx) = serve(vec![MINE, OK]);
        Client::new(&addr.to_string(), Some(mine(false)))
            .unwrap()
            .resize_window("window:1", 1920, 480)
            .unwrap();
        assert!(rx.recv().unwrap().starts_with("GET /api/status?nonce="));
        let req = rx.recv().unwrap();
        assert!(req.starts_with("PATCH /api/lcd/windows/window%3A1 HTTP/1.1\r\n"), "{req}");
        let body = req.split("\r\n\r\n").nth(1).unwrap_or_default();
        let sent: Value = serde_json::from_str(body).unwrap();
        assert_eq!(sent, json!({ "width": 1920, "height": 480 }), "{req}");
        // Never another account's.
        let (addr, rx) = serve(vec![THEIRS, OK]);
        let client = Client::new(&addr.to_string(), Some(mine(false))).unwrap();
        assert!(client.resize_window("window:1", 800, 480).is_err());
        let _status = rx.recv().unwrap();
        assert!(rx.recv_timeout(std::time::Duration::from_millis(300)).is_err(), "nothing changed");
    }

    #[test]
    fn lighting_and_shutdown_requests() {
        // The lighting on and off asks the service, which keeps the brightness.
        for (on, action) in [(true, "lighting_on"), (false, "lighting_off")] {
            let (addr, rx) = serve(vec![MINE, OK]);
            Client::new(&addr.to_string(), Some(mine(false))).unwrap().set_lighting(on).unwrap();
            let _status = rx.recv().unwrap();
            let req = rx.recv().unwrap();
            assert!(req.starts_with("POST /api/quick HTTP/1.1\r\n"), "{req}");
            assert!(req.ends_with(&format!("{{\"action\":\"{action}\"}}")), "{req}");
        }

        let (addr, rx) = serve(vec![MINE, OK]);
        Client::new(&addr.to_string(), Some(mine(false))).unwrap().shutdown().unwrap();
        let _status = rx.recv().unwrap();
        let req = rx.recv().unwrap();
        assert!(req.starts_with("POST /api/shutdown HTTP/1.1\r\n"), "{req}");

        let cancelled: &[u8] = b"HTTP/1.1 200 OK\r\nContent-Length: 28\r\n\r\n{\"ok\":true,\"cancelled\":true}";
        let (addr, rx) = serve(vec![MINE, cancelled]);
        let client = Client::new(&addr.to_string(), Some(mine(false))).unwrap();
        assert_eq!(client.cancel_countdown(), Ok(true));
        let _status = rx.recv().unwrap();
        let req = rx.recv().unwrap();
        assert!(req.starts_with("POST /api/alerts/cancel HTTP/1.1\r\n"), "{req}");
        // A plain request goes out once.
        let (addr, rx) = serve_once(STATUS);
        Client::new(&addr.to_string(), None).unwrap().status().unwrap();
        assert!(rx.recv().unwrap().starts_with("GET /api/status?nonce="));
    }
}
