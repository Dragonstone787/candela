//! Home Assistant over MQTT (Settings → Connections): this PC as a device with
//! a light (lighting on/off and brightness), a select for the profile and one for
//! the cooling profile, and the sensors the user chose, found by Home Assistant's
//! MQTT discovery. Off by default. Why MQTT rather than an OpenRGB SDK server:
//! `docs/research/home-assistant.md`.
//!
//! What Home Assistant may change follows permissions like a paired computer's,
//! per area: the lighting (brightness and profiles; on by default) and the cooling
//! profile (off by default, as fans are this PC's), so the link can show sensors
//! only. A small MQTT 3.1.1 client of Candela's own (`mqtt/packet.rs`) runs on a
//! thread of its own (`mqtt/bridge.rs`) only while the link is on; TLS is rustls,
//! no OpenSSL. The password is kept in the configuration file, which only this
//! Windows account can read, and the API never shows it.
//!
//! - `GET /api/mqtt` (this PC only): the settings (the password as
//!   `password_set`) and the link's state.
//! - `PUT /api/mqtt` (this PC only): any of the settings; `password` sets it, `""`
//!   or `null` removes it, absent keeps it.

use crate::state::{AppState, lock};
use crate::web::{ApiError, ApiJson, ApiResult, Peer, St, blocking, from_this_pc};
use axum::extract::State;
use axum::routing::get;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub(crate) mod bridge;
mod conn;
mod ha;
mod packet;
#[cfg(test)]
mod tests;

/// What Home Assistant may change.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Control {
    /// Lighting on/off, the brightness and the profile.
    pub lighting: bool,
    /// The cooling profile of the fans and pumps Candela runs.
    pub cooling: bool,
}

impl Default for Control {
    fn default() -> Self {
        Self {
            lighting: true,
            cooling: false,
        }
    }
}

/// The settings (`mqtt` in the configuration).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MqttConfig {
    pub enabled: bool,
    /// The broker's host name or address (Home Assistant's Mosquitto add-on: the
    /// Home Assistant machine).
    pub host: String,
    pub port: u16,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub username: String,
    /// Kept like the other secrets in the configuration file; never shown by the
    /// API.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub password: Option<String>,
    /// TLS (port 8883 as a rule).
    pub tls: bool,
    /// A PEM file with the certificate authority of a broker that has its own.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub ca_file: String,
    /// Home Assistant's discovery prefix.
    pub discovery_prefix: String,
    /// This PC's id in the topics (`candela/<id>/...`) and in Home Assistant's
    /// ids; made from the PC's name when the link is first turned on, then kept.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub node_id: String,
    /// The device's name in Home Assistant; the PC's name when empty.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    pub control: Control,
    /// The signals sent as sensors (`cpu.temp`, `sensor:<id>`, `coolant`).
    pub sensors: Vec<String>,
    /// A sensor is sent at most once in this many seconds (and only when it
    /// changed).
    pub interval_s: u32,
    /// Each sensor's name and unit as last known: one whose source is away is
    /// announced with them, so its history in Home Assistant goes on.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub known: BTreeMap<String, KnownSensor>,
}

/// A sensor's name and unit as it last had a value.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct KnownSensor {
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub part: Option<String>,
    pub unit: String,
}

impl Default for MqttConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            host: String::new(),
            port: 1883,
            username: String::new(),
            password: None,
            tls: false,
            ca_file: String::new(),
            discovery_prefix: "homeassistant".into(),
            node_id: String::new(),
            name: String::new(),
            control: Control::default(),
            sensors: DEFAULT_SENSORS.iter().map(|s| s.to_string()).collect(),
            interval_s: DEFAULT_INTERVAL_S,
            known: BTreeMap::new(),
        }
    }
}

/// The sensors a new link sends.
pub const DEFAULT_SENSORS: [&str; 5] = ["cpu.temp", "gpu.temp", crate::quick::COOLANT, "cpu.load", "gpu.load"];
const DEFAULT_INTERVAL_S: u32 = 10;
const MIN_INTERVAL_S: u32 = 2;
const MAX_INTERVAL_S: u32 = 3600;
const MAX_SENSORS: usize = 32;

/// The PC's name, as Windows (or the system) calls it.
pub fn pc_name() -> String {
    let name = std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .ok()
        .or_else(|| std::fs::read_to_string("/etc/hostname").ok())
        .map(|n| n.trim().to_string())
        .filter(|n| !n.is_empty());
    name.unwrap_or_else(|| "Candela PC".into())
}

/// An id from a name: lower-case letters, digits and `_`.
fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('_') {
            out.push('_');
        }
    }
    let out: String = out.trim_matches('_').chars().take(32).collect();
    if out.is_empty() { "pc".into() } else { out }
}

impl MqttConfig {
    /// The node id in force: the saved one, else one from the PC's name.
    pub fn node(&self) -> String {
        if self.node_id.is_empty() { slug(&pc_name()) } else { self.node_id.clone() }
    }

    /// The device's name in Home Assistant.
    pub fn device_name(&self) -> String {
        if self.name.trim().is_empty() { pc_name() } else { self.name.trim().to_string() }
    }
}

/// The link's state, for Settings.
#[derive(Clone, Debug, Serialize)]
pub struct LinkState {
    /// `off`, `connecting`, `connected` or `error`.
    pub state: &'static str,
    pub error: Option<String>,
    /// When it connected (seconds since the service started).
    pub since_s: Option<f64>,
    /// The pause before the next try, after an error.
    pub retry_s: Option<u64>,
    /// What Home Assistant sees.
    pub entities: Vec<String>,
    /// Home Assistant's last command and what came of it.
    pub last_command: Option<String>,
}

impl Default for LinkState {
    fn default() -> Self {
        Self {
            state: "off",
            error: None,
            since_s: None,
            retry_s: None,
            entities: Vec::new(),
            last_command: None,
        }
    }
}

/// The link, part of [`AppState`].
#[derive(Default)]
pub struct MqttService {
    /// Bumped by every (re)start and the stop: a thread of an older one ends.
    generation: AtomicU64,
    status: Mutex<LinkState>,
    thread: Mutex<Option<JoinHandle<()>>>,
    /// The discovery topics sent since the service started, so a link restarted
    /// with other settings removes the entities it no longer shows.
    published: Mutex<Vec<String>>,
}

/// How long a restart waits for the old connection to say goodbye, so its
/// "offline" can't come after the new one's "online".
const GOODBYE_WAIT: Duration = Duration::from_secs(2);

fn wait_for(handle: JoinHandle<()>, limit: Duration) {
    let until = Instant::now() + limit;
    while !handle.is_finished() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(20));
    }
    if handle.is_finished() {
        let _ = handle.join();
    }
}

/// Starts, restarts or stops the link to match the settings. Blocking (it waits
/// up to 2 seconds for an old connection's goodbye).
pub fn apply(state: &Arc<AppState>) {
    let cfg = lock(&state.config).mqtt.clone();
    let generation = state.mqtt.generation.fetch_add(1, Ordering::SeqCst) + 1;
    state.shutdown.ring();
    if let Some(old) = lock(&state.mqtt.thread).take() {
        wait_for(old, GOODBYE_WAIT);
    }
    if !cfg.enabled || cfg.host.trim().is_empty() {
        *lock(&state.mqtt.status) = LinkState::default();
        return;
    }
    *lock(&state.mqtt.status) = LinkState {
        state: "connecting",
        ..LinkState::default()
    };
    let st = Arc::clone(state);
    let started = std::thread::Builder::new()
        .name("home-assistant".into())
        .spawn(move || bridge::run(&st, generation, &cfg));
    match started {
        Ok(h) => *lock(&state.mqtt.thread) = Some(h),
        Err(e) => {
            let mut s = lock(&state.mqtt.status);
            s.state = "error";
            s.error = Some(format!("cannot start the link: {e}"));
        }
    }
}

impl MqttService {
    /// Says goodbye to the broker and ends the thread (the service is stopping).
    pub fn shutdown(&self) {
        self.generation.fetch_add(1, Ordering::SeqCst);
        if let Some(h) = lock(&self.thread).take() {
            wait_for(h, GOODBYE_WAIT);
        }
    }
}

/// The settings and state as the API shows them.
fn view(state: &AppState) -> Value {
    let cfg = lock(&state.config).mqtt.clone();
    let status = lock(&state.mqtt.status).clone();
    json!({
        "enabled": cfg.enabled,
        "host": cfg.host,
        "port": cfg.port,
        "username": cfg.username,
        "password_set": cfg.password.as_deref().is_some_and(|p| !p.is_empty()),
        "tls": cfg.tls,
        "ca_file": cfg.ca_file,
        "discovery_prefix": cfg.discovery_prefix,
        "node_id": cfg.node(),
        "name": cfg.name,
        "default_name": pc_name(),
        "control": cfg.control,
        "sensors": cfg.sensors,
        "default_sensors": DEFAULT_SENSORS,
        "interval_s": cfg.interval_s,
        "status": status,
    })
}

pub fn routes() -> Router<Arc<AppState>> {
    Router::new().route("/api/mqtt", get(get_mqtt).put(put_mqtt))
}

/// `GET /api/mqtt`. From this PC only: it names the broker and its user.
async fn get_mqtt(State(s): St, peer: Option<Peer>) -> ApiResult {
    from_this_pc(peer)?;
    Ok(Json(view(&s)))
}

fn text<'a>(v: &'a Value, field: &str, max: usize) -> Result<&'a str, ApiError> {
    let t = v
        .as_str()
        .ok_or_else(|| ApiError::bad(format!("{field}: text")))?;
    if t.chars().count() > max {
        return Err(ApiError::bad(format!("{field}: at most {max} characters")));
    }
    Ok(t)
}

fn flag(v: &Value, field: &str) -> Result<bool, ApiError> {
    v.as_bool()
        .ok_or_else(|| ApiError::bad(format!("{field}: true or false")))
}

/// Applies a change to the settings; nothing changes when a part is wrong.
fn patched(current: &MqttConfig, body: &Map<String, Value>) -> Result<MqttConfig, ApiError> {
    let mut c = current.clone();
    for (key, v) in body {
        match key.as_str() {
            "enabled" => c.enabled = flag(v, key)?,
            "host" => {
                let host = text(v, key, 253)?.trim();
                if host.chars().any(|ch| ch.is_whitespace() || "/?#@".contains(ch)) {
                    return Err(ApiError::bad("host: the broker's name or address only, like 192.168.1.10"));
                }
                c.host = host.to_string();
            }
            "port" => {
                c.port = v
                    .as_u64()
                    .and_then(|p| u16::try_from(p).ok())
                    .filter(|p| *p > 0)
                    .ok_or_else(|| ApiError::bad("port: 1 to 65535"))?;
            }
            "username" => c.username = text(v, key, 256)?.to_string(),
            "password" => {
                c.password = match v {
                    Value::Null => None,
                    _ => Some(text(v, key, 1024)?.to_string()).filter(|p| !p.is_empty()),
                };
            }
            "tls" => c.tls = flag(v, key)?,
            "ca_file" => c.ca_file = text(v, key, 1024)?.trim().to_string(),
            "discovery_prefix" => {
                let p = text(v, key, 128)?.trim().trim_matches('/');
                if p.is_empty() || p.chars().any(|ch| "+#".contains(ch) || ch.is_whitespace()) {
                    return Err(ApiError::bad("discovery_prefix: a topic like homeassistant, without + or #"));
                }
                c.discovery_prefix = p.to_string();
            }
            "node_id" => {
                let id = text(v, key, 64)?.trim();
                if id.is_empty() || !id.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-') {
                    return Err(ApiError::bad("node_id: letters, digits, _ and - only"));
                }
                c.node_id = id.to_string();
            }
            "name" => c.name = text(v, key, 64)?.trim().to_string(),
            "control" => {
                let Value::Object(m) = v else {
                    return Err(ApiError::bad("control: {\"lighting\": bool, \"cooling\": bool}"));
                };
                for (k, on) in m {
                    match k.as_str() {
                        "lighting" => c.control.lighting = flag(on, "control.lighting")?,
                        "cooling" => c.control.cooling = flag(on, "control.cooling")?,
                        _ => return Err(ApiError::bad(format!("control: unknown area {k:?}"))),
                    }
                }
            }
            "sensors" => {
                let Value::Array(items) = v else {
                    return Err(ApiError::bad("sensors: a list of signal names"));
                };
                if items.len() > MAX_SENSORS {
                    return Err(ApiError::bad(format!("sensors: at most {MAX_SENSORS}")));
                }
                let mut list: Vec<String> = Vec::new();
                for item in items {
                    let name = text(item, "sensors", 128)?.trim();
                    if name.is_empty() {
                        return Err(ApiError::bad("sensors: names can't be empty"));
                    }
                    if !list.iter().any(|n| n == name) {
                        list.push(name.to_string());
                    }
                }
                c.sensors = list;
            }
            "interval_s" => {
                c.interval_s = v
                    .as_u64()
                    .and_then(|n| u32::try_from(n).ok())
                    .filter(|n| (MIN_INTERVAL_S..=MAX_INTERVAL_S).contains(n))
                    .ok_or_else(|| ApiError::bad(format!("interval_s: {MIN_INTERVAL_S} to {MAX_INTERVAL_S} seconds")))?;
            }
            _ => return Err(ApiError::bad(format!("unknown setting {key:?}"))),
        }
    }
    if c.enabled && c.host.is_empty() {
        return Err(ApiError::bad("host: the broker's address comes first"));
    }
    // The topics stay put once the link has been on, whatever the PC is called later.
    if c.enabled && c.node_id.is_empty() {
        c.node_id = c.node();
    }
    Ok(c)
}

/// `PUT /api/mqtt`: changes the settings and (re)starts or stops the link. From
/// this PC only.
async fn put_mqtt(State(s): St, peer: Option<Peer>, ApiJson(body): ApiJson<Map<String, Value>>) -> ApiResult {
    from_this_pc(peer)?;
    let changed = {
        let mut cfg = lock(&s.config);
        let next = patched(&cfg.mqtt, &body)?;
        std::mem::replace(&mut cfg.mqtt, next.clone()) != next
    };
    if changed {
        s.save_config();
        let st = Arc::clone(&s);
        blocking(move || apply(&st)).await?;
    }
    Ok(Json(view(&s)))
}
