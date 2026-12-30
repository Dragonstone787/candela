//! What Candela asks of a Hue bridge over HTTPS, and what it reads from the
//! answers. Every request is one of [`Request`]'s, and [`Bridge::send`] checks
//! it against [`allowed`] right before it goes out: reading the bridge, pairing
//! (only while the user pairs), the application id, starting and stopping the
//! chosen entertainment area's stream, and a colour (or the state Candela found)
//! for a light. Nothing that changes the bridge's setup can go out: no rooms,
//! zones, scenes, effects or entertainment configurations, no deleting, no
//! firmware.
//!
//! Ported from Hyperion.ng (<https://github.com/hyperion-project/hyperion.ng>,
//! commit 6155c37e5c, MIT, see `mod.rs` for the licence):
//! `libsrc/leddevice/dev_net/LedDevicePhilipsHue.cpp` (the paths and bodies of
//! `retrieveBridgeDetails`, `addAuthorization`, `retrieveApplicationId`,
//! `retrieveLightDetails`, `retrieveGroupDetails`,
//! `retrieveEntertainmentSrvDetails`, `setGroupState`, `setLightState`,
//! `buildSetStateCommand` and `saveOriginalState`; `handleV1ApiError` and
//! `handleV2ApiError`; `isApiEntertainmentReady`, `isAPIv2Ready`, `setBridgeDetails`,
//! `getStreamGroupState` and `isStreamOwner`) and
//! `assets/webconfig/js/wizards/LedDevice_philipshue.js` (how an area's channels
//! name their lights).

use crate::http::{self, HttpError};
use serde_json::{Map, Value, json};

/// The lowest software that serves CLIP v2 (`DEV_FIRMWAREVERSION_APIV2`).
pub const SW_V2: u64 = 1_948_086_000;

/// Everything Candela ever sends to a bridge.
#[derive(Clone, Debug, PartialEq)]
pub enum Request {
    /// `GET /api/config`: the bridge's name, id, model and software. Needs no key.
    Config,
    /// `POST /api` `{"devicetype", "generateclientkey": true}`: pairing, while the
    /// user pressed the link button.
    Pair { devicetype: String },
    /// `GET /auth/v1`: the application id (the stream's identity), in a header.
    AppId,
    /// `GET /clip/v2/resource/entertainment_configuration`: the areas.
    Areas,
    /// `GET /clip/v2/resource/entertainment_configuration/{id}`: one area.
    Area(String),
    /// `GET /clip/v2/resource/entertainment`: the lights' entertainment services
    /// (their segments).
    Services,
    /// `GET /clip/v2/resource/light`: the lights and their states.
    Lights,
    /// `GET /clip/v2/resource/light/{id}`: one light.
    Light(String),
    /// `PUT /clip/v2/resource/entertainment_configuration/{id}`
    /// `{"action": "start"}` or `"stop"`.
    Stream { area: String, start: bool },
    /// `PUT /clip/v2/resource/light/{id}` with a [light body](light_body_allowed).
    SetLight { id: String, body: Value },
}

const RESOURCE: &str = "/clip/v2/resource";

impl Request {
    /// Its method, path and body.
    pub fn parts(&self) -> (&'static str, String, Option<Value>) {
        match self {
            Request::Config => ("GET", "/api/config".into(), None),
            Request::Pair { devicetype } => (
                "POST",
                "/api".into(),
                Some(json!({"devicetype": devicetype, "generateclientkey": true})),
            ),
            Request::AppId => ("GET", "/auth/v1".into(), None),
            Request::Areas => (
                "GET",
                format!("{RESOURCE}/entertainment_configuration"),
                None,
            ),
            Request::Area(id) => (
                "GET",
                format!("{RESOURCE}/entertainment_configuration/{id}"),
                None,
            ),
            Request::Services => ("GET", format!("{RESOURCE}/entertainment"), None),
            Request::Lights => ("GET", format!("{RESOURCE}/light"), None),
            Request::Light(id) => ("GET", format!("{RESOURCE}/light/{id}"), None),
            Request::Stream { area, start } => (
                "PUT",
                format!("{RESOURCE}/entertainment_configuration/{area}"),
                Some(json!({"action": if *start { "start" } else { "stop" }})),
            ),
            Request::SetLight { id, body } => {
                ("PUT", format!("{RESOURCE}/light/{id}"), Some(body.clone()))
            }
        }
    }
}

/// A resource id as CLIP v2 gives them: a UUID.
pub fn is_id(id: &str) -> bool {
    id.len() == 36
        && id.char_indices().all(|(i, c)| match i {
            8 | 13 | 18 | 23 => c == '-',
            _ => c.is_ascii_hexdigit(),
        })
}

/// Whether a request may go to the bridge: one of [`Request`]'s paths, with ids
/// that are UUIDs, and for writes exactly the bodies Candela sends. Checked right
/// before every request; independent of how [`Request`] builds them.
pub fn allowed(method: &str, path: &str, body: Option<&Value>) -> Result<(), String> {
    let resource = path.strip_prefix(RESOURCE);
    let one = |kind: &str| {
        resource
            .and_then(|r| r.strip_prefix('/'))
            .and_then(|r| r.strip_prefix(kind))
            .and_then(|r| r.strip_prefix('/'))
            .filter(|id| is_id(id))
    };
    let ok = match (method, path, body) {
        ("GET", "/api/config" | "/auth/v1", None) => true,
        ("POST", "/api", Some(b)) => pair_body_allowed(b),
        ("GET", _, None) => {
            matches!(
                resource,
                Some("/entertainment_configuration" | "/entertainment" | "/light")
            ) || one("entertainment_configuration").is_some()
                || one("light").is_some()
        }
        ("PUT", _, Some(b)) if one("entertainment_configuration").is_some() => {
            matches!(b.as_object(), Some(o) if o.len() == 1
                && matches!(o.get("action").and_then(Value::as_str), Some("start" | "stop")))
        }
        ("PUT", _, Some(b)) if one("light").is_some() => light_body_allowed(b),
        _ => false,
    };
    if ok {
        Ok(())
    } else {
        Err(format!(
            "{method} {path} isn't something Candela sends a Hue bridge"
        ))
    }
}

fn pair_body_allowed(b: &Value) -> bool {
    let Some(o) = b.as_object() else {
        return false;
    };
    o.len() == 2
        && o.get("generateclientkey") == Some(&Value::Bool(true))
        && o.get("devicetype")
            .and_then(Value::as_str)
            .is_some_and(|d| (1..=40).contains(&d.len()) && d.bytes().all(|c| c.is_ascii_graphic()))
}

/// A number in `range`.
fn number_in(v: &Value, range: std::ops::RangeInclusive<f64>) -> bool {
    v.as_f64().is_some_and(|n| range.contains(&n))
}

/// `{"xy": {"x", "y"}}`, both 0 to 1.
fn xy_allowed(v: &Value) -> bool {
    let Some(c) = v.as_object().filter(|c| c.len() == 1) else {
        return false;
    };
    let Some(xy) = c.get("xy").and_then(Value::as_object) else {
        return false;
    };
    xy.len() == 2
        && xy.get("x").is_some_and(|x| number_in(x, 0.0..=1.0))
        && xy.get("y").is_some_and(|y| number_in(y, 0.0..=1.0))
}

/// What Candela puts on a light: on or off, a colour (`color.xy`), a brightness
/// (`dimming.brightness`, 0 to 100) and, giving back a gradient light's state, its
/// gradient's points and mode as the bridge gave them. Nothing else.
pub fn light_body_allowed(b: &Value) -> bool {
    let Some(o) = b.as_object().filter(|o| !o.is_empty()) else {
        return false;
    };
    o.iter().all(|(k, v)| match k.as_str() {
        "on" => matches!(v.as_object(), Some(on) if on.len() == 1 && on.get("on").is_some_and(Value::is_boolean)),
        "color" => xy_allowed(v),
        "dimming" => {
            matches!(v.as_object(), Some(d) if d.len() == 1 && d.get("brightness").is_some_and(|b| number_in(b, 0.0..=100.0)))
        }
        "gradient" => {
            let Some(g) = v.as_object() else {
                return false;
            };
            let points_ok = g
                .get("points")
                .and_then(Value::as_array)
                .is_some_and(|p| {
                    p.len() <= 5
                        && p.iter().all(|point| {
                            matches!(point.as_object(), Some(po) if po.len() == 1
                                && po.get("color").is_some_and(xy_allowed))
                        })
                });
            let mode_ok = g.get("mode").is_none_or(|m| {
                m.as_str().is_some_and(|m| {
                    (1..=40).contains(&m.len())
                        && m.bytes().all(|c| c.is_ascii_lowercase() || c == b'_')
                })
            });
            points_ok && mode_ok && g.keys().all(|k| k == "points" || k == "mode")
        }
        _ => false,
    })
}

/// A bridge as Candela talks to it: an agent that knows its certificate, its
/// address and the application key.
#[derive(Clone)]
pub struct Bridge {
    pub agent: ureq::Agent,
    /// `https://host:port`.
    pub base: String,
    pub key: Option<String>,
}

/// What a request answered.
pub struct Reply {
    pub body: Value,
    /// The `hue-application-id` header, for [`Request::AppId`].
    pub app_id: Option<String>,
}

impl Bridge {
    /// Sends `req`: the only way anything reaches the bridge.
    pub fn send(&self, req: &Request) -> Result<Reply, HttpError> {
        let (method, path, body) = req.parts();
        if let Err(why) = allowed(method, &path, body.as_ref()) {
            // Never expected: every Request passes.
            tracing::error!("Hue: {why}");
            return Err(HttpError::Status(0, why));
        }
        let mut headers = Vec::new();
        if let (Some(key), false) = (
            &self.key,
            matches!(req, Request::Config | Request::Pair { .. }),
        ) {
            headers.push(("hue-application-key", key.as_str()));
        }
        let want = matches!(req, Request::AppId).then_some("hue-application-id");
        let url = format!("{}{path}", self.base);
        let (body, app_id) =
            http::call_for(&self.agent, method, &url, &headers, body.as_ref(), want)?;
        if let Some(why) = v2_error(&body) {
            return Err(HttpError::Status(200, why));
        }
        Ok(Reply { body, app_id })
    }

    /// `GET` a CLIP v2 list: its `data`.
    pub fn data(&self, req: &Request) -> Result<Vec<Value>, HttpError> {
        let reply = self.send(req)?;
        match reply.body.get("data").and_then(Value::as_array) {
            Some(d) => Ok(d.clone()),
            None => Err(HttpError::BadJson("no data".into())),
        }
    }
}

/// The errors in a CLIP v2 answer, but those that only warn ("may not have
/// effect").
pub fn v2_error(body: &Value) -> Option<String> {
    let errors: Vec<&str> = body
        .get("errors")?
        .as_array()?
        .iter()
        .filter_map(|e| e.get("description").and_then(Value::as_str))
        .filter(|d| !d.contains("may not have effect"))
        .collect();
    (!errors.is_empty()).then(|| errors.join(", "))
}

/// What `/api/config` tells.
#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    pub name: String,
    /// Upper case, as the bridge gives it.
    pub bridge_id: String,
    pub model: String,
    pub sw_version: u64,
    pub api_version: String,
}

impl Config {
    /// The Entertainment API came with API version 1.22.
    pub fn entertainment_ready(&self) -> bool {
        let mut parts = self
            .api_version
            .split('.')
            .map(|p| p.parse::<u32>().unwrap_or(0));
        let (major, minor) = (parts.next().unwrap_or(0), parts.next().unwrap_or(0));
        major > 1 || (major == 1 && minor >= 22)
    }

    pub fn v2_ready(&self) -> bool {
        self.sw_version >= SW_V2
    }

    /// diyHue doesn't switch its lights on when a stream starts.
    pub fn is_diyhue(&self) -> bool {
        self.name.to_ascii_lowercase().starts_with("diyhue")
    }
}

pub fn parse_config(v: &Value) -> Option<Config> {
    let s = |k: &str| {
        v.get(k)
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string()
    };
    let bridge_id = s("bridgeid").to_ascii_uppercase();
    if bridge_id.is_empty()
        || bridge_id.len() > 32
        || !bridge_id.bytes().all(|b| b.is_ascii_alphanumeric())
    {
        return None;
    }
    Some(Config {
        name: s("name"),
        bridge_id,
        model: s("modelid"),
        sw_version: s("swversion").parse().unwrap_or(0),
        api_version: s("apiversion"),
    })
}

/// Why pairing didn't give a key.
#[derive(Clone, Debug, PartialEq)]
pub enum PairError {
    /// "link button not pressed" (101).
    Button,
    Other(String),
}

/// The application key and the client key (the stream's key, 32 hex digits)
/// from `POST /api`'s answer.
pub fn parse_pair(v: &Value) -> Result<(String, String), PairError> {
    let first = v
        .as_array()
        .and_then(|a| a.first())
        .ok_or_else(|| PairError::Other("the bridge answered something unexpected".into()))?;
    if let Some(e) = first.get("error") {
        return Err(match e.get("type").and_then(Value::as_u64) {
            Some(101) => PairError::Button,
            _ => PairError::Other(
                e.get("description")
                    .and_then(Value::as_str)
                    .unwrap_or("an error")
                    .to_string(),
            ),
        });
    }
    let ok = first.get("success");
    let field = |k: &str| {
        ok.and_then(|o| o.get(k))
            .and_then(Value::as_str)
            .map(str::to_string)
    };
    let username = field("username")
        .filter(|u| check_key(u).is_ok())
        .ok_or_else(|| PairError::Other("the bridge gave no application key".into()))?;
    let clientkey = field("clientkey")
        .filter(|k| check_client_key(k).is_ok())
        .ok_or_else(|| {
            PairError::Other(
                "the bridge gave no client key: its software is too old for the Entertainment API"
                    .into(),
            )
        })?;
    Ok((username, clientkey))
}

/// An application key as bridges hand them out: letters, digits and `-`.
pub fn check_key(key: &str) -> Result<&str, String> {
    if (1..=128).contains(&key.len()) && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    {
        Ok(key)
    } else {
        Err("the saved application key isn't one a Hue bridge hands out: pair it again".into())
    }
}

/// A client key: 16 bytes in hex.
pub fn check_client_key(key: &str) -> Result<[u8; 16], String> {
    super::tls::from_hex::<16>(key)
        .ok_or_else(|| "the saved client key isn't valid: pair the bridge again".to_string())
}

/// A channel of an entertainment area.
#[derive(Clone, Debug, PartialEq)]
pub struct AreaChannel {
    pub id: u8,
    /// Where it is: x left to right, y back to front, z down to up, each -1 to 1.
    pub position: [f32; 3],
    /// Its lights' entertainment services and their segments.
    pub members: Vec<(String, u32)>,
}

/// An entertainment configuration ("entertainment area" in the Hue app).
#[derive(Clone, Debug, PartialEq)]
pub struct Area {
    pub id: String,
    pub name: String,
    /// "active" while some app streams to it.
    pub active: bool,
    /// Which application streams to it.
    pub streamer: Option<String>,
    pub channels: Vec<AreaChannel>,
    /// Its lights' ids.
    pub lights: Vec<String>,
}

fn name_of(v: &Value) -> String {
    v.get("metadata")
        .and_then(|m| m.get("name"))
        .or_else(|| v.get("name"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string()
}

fn rid(v: Option<&Value>) -> Option<String> {
    v?.get("rid")?
        .as_str()
        .filter(|r| is_id(r))
        .map(str::to_string)
}

pub fn parse_area(v: &Value) -> Option<Area> {
    let id = v.get("id")?.as_str().filter(|i| is_id(i))?.to_string();
    let channels = v
        .get("channels")
        .and_then(Value::as_array)
        .map(|cs| {
            cs.iter()
                .filter_map(|c| {
                    let id = u8::try_from(c.get("channel_id")?.as_u64()?).ok()?;
                    let p = c.get("position");
                    let at = |k: &str| {
                        p.and_then(|p| p.get(k))
                            .and_then(Value::as_f64)
                            .unwrap_or(0.0)
                            .clamp(-1.0, 1.0) as f32
                    };
                    let members = c
                        .get("members")
                        .and_then(Value::as_array)
                        .map(|ms| {
                            ms.iter()
                                .filter_map(|m| {
                                    let service = rid(m.get("service"))?;
                                    let index = m.get("index").and_then(Value::as_u64).unwrap_or(0);
                                    Some((service, u32::try_from(index).unwrap_or(0)))
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    Some(AreaChannel {
                        id,
                        position: [at("x"), at("y"), at("z")],
                        members,
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let lights = v
        .get("light_services")
        .and_then(Value::as_array)
        .map(|ls| ls.iter().filter_map(|l| rid(Some(l))).collect())
        .unwrap_or_default();
    Some(Area {
        id,
        name: name_of(v),
        active: v.get("status").and_then(Value::as_str) == Some("active"),
        streamer: rid(v.get("active_streamer")),
        channels,
        lights,
    })
}

/// A light's entertainment service: which device it belongs to and its segments.
#[derive(Clone, Debug, PartialEq)]
pub struct Service {
    pub id: String,
    pub owner: Option<String>,
    pub segments: u32,
}

pub fn parse_service(v: &Value) -> Option<Service> {
    let segments = v.get("segments");
    let listed = segments
        .and_then(|s| s.get("segments"))
        .and_then(Value::as_array)
        .map_or(0, Vec::len);
    let max = segments
        .and_then(|s| s.get("max_segments"))
        .and_then(Value::as_u64)
        .unwrap_or(1);
    Some(Service {
        id: v.get("id")?.as_str().filter(|i| is_id(i))?.to_string(),
        owner: rid(v.get("owner")),
        segments: u32::try_from(listed.max(1).min(usize::try_from(max.max(1)).unwrap_or(1)))
            .unwrap_or(1),
    })
}

/// A light, as `GET /clip/v2/resource/light` lists it.
#[derive(Clone, Debug, PartialEq)]
pub struct LightInfo {
    pub id: String,
    pub owner: Option<String>,
    pub name: String,
    /// `color.gamut_type`; `None`: no colour (a white light).
    pub gamut: Option<String>,
    /// What to put back when Candela lets go.
    pub saved: Value,
}

pub fn parse_light(v: &Value) -> Option<LightInfo> {
    Some(LightInfo {
        id: v.get("id")?.as_str().filter(|i| is_id(i))?.to_string(),
        owner: rid(v.get("owner")),
        name: name_of(v),
        gamut: v.get("color").map(|c| {
            c.get("gamut_type")
                .and_then(Value::as_str)
                .unwrap_or("other")
                .to_string()
        }),
        saved: saved_state(v),
    })
}

/// The state to give a light back: on or off, its colour and its gradient
/// (Hyperion's `saveOriginalState`), and, for a light that was on, its
/// brightness, which Candela changes for the lights outside the area. A light
/// that was off gets only what Hyperion gives back: a brightness may not be taken
/// for a light that is off, and the whole command with it. Only what
/// [`light_body_allowed`] takes.
pub fn saved_state(v: &Value) -> Value {
    let mut out = Map::new();
    let on = v
        .get("on")
        .and_then(|o| o.get("on"))
        .and_then(Value::as_bool);
    if let Some(on) = on {
        out.insert("on".into(), json!({"on": on}));
    }
    let xy = |c: Option<&Value>| {
        let xy = c?.get("xy")?;
        let (x, y) = (xy.get("x")?.as_f64()?, xy.get("y")?.as_f64()?);
        ((0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y))
            .then(|| json!({"xy": {"x": x, "y": y}}))
    };
    if let Some(c) = xy(v.get("color")) {
        out.insert("color".into(), c);
    }
    if on == Some(true)
        && let Some(b) = v
            .get("dimming")
            .and_then(|d| d.get("brightness"))
            .and_then(Value::as_f64)
            .filter(|b| (0.0..=100.0).contains(b))
    {
        out.insert("dimming".into(), json!({"brightness": b}));
    }
    if let Some(g) = v.get("gradient") {
        let points: Option<Vec<Value>> = g.get("points").and_then(Value::as_array).map(|ps| {
            ps.iter()
                .take(5)
                .filter_map(|p| xy(p.get("color")))
                .map(|c| json!({"color": c}))
                .collect()
        });
        if let Some(points) = points.filter(|p| !p.is_empty()) {
            let mut gradient = Map::new();
            gradient.insert("points".into(), Value::Array(points));
            if let Some(mode) = g.get("mode").and_then(Value::as_str) {
                gradient.insert("mode".into(), mode.into());
            }
            out.insert("gradient".into(), Value::Object(gradient));
        }
    }
    let out = Value::Object(out);
    if light_body_allowed(&out) {
        out
    } else {
        Value::Null
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use proptest::prelude::*;

    const AREA: &str = "1a8d99cc-967b-44f2-9202-43f976c0fa6b";
    const LIGHT: &str = "3f4ac4e9-d67a-4dbd-8a16-5ea7e373f281";

    #[test]
    fn every_request_candela_builds_is_allowed() {
        let all = [
            Request::Config,
            Request::Pair {
                devicetype: "candela#desk-pc".into(),
            },
            Request::AppId,
            Request::Areas,
            Request::Area(AREA.into()),
            Request::Services,
            Request::Lights,
            Request::Light(LIGHT.into()),
            Request::Stream {
                area: AREA.into(),
                start: true,
            },
            Request::Stream {
                area: AREA.into(),
                start: false,
            },
            Request::SetLight {
                id: LIGHT.into(),
                body: json!({"on": {"on": true}, "color": {"xy": {"x": 0.3, "y": 0.3}}, "dimming": {"brightness": 50.0}}),
            },
            Request::SetLight {
                id: LIGHT.into(),
                body: json!({"on": {"on": false}}),
            },
        ];
        for r in &all {
            let (m, p, b) = r.parts();
            assert!(allowed(m, &p, b.as_ref()).is_ok(), "{r:?}");
        }
    }

    #[test]
    fn nothing_else_is() {
        let refused: &[(&str, String, Option<Value>)] = &[
            // Changing the bridge's setup, scenes, effects, other resources.
            (
                "DELETE",
                format!("{RESOURCE}/entertainment_configuration/{AREA}"),
                None,
            ),
            (
                "POST",
                format!("{RESOURCE}/entertainment_configuration"),
                Some(json!({"name": "x"})),
            ),
            (
                "PUT",
                format!("{RESOURCE}/entertainment_configuration/{AREA}"),
                Some(json!({"action": "start", "metadata": {"name": "x"}})),
            ),
            (
                "PUT",
                format!("{RESOURCE}/entertainment_configuration/{AREA}"),
                Some(json!({"action": "identify"})),
            ),
            (
                "PUT",
                format!("{RESOURCE}/grouped_light/{AREA}"),
                Some(json!({"on": {"on": false}})),
            ),
            (
                "PUT",
                format!("{RESOURCE}/scene/{AREA}"),
                Some(json!({"recall": {"action": "active"}})),
            ),
            (
                "PUT",
                format!("{RESOURCE}/light/{LIGHT}"),
                Some(json!({"alert": {"action": "breathe"}})),
            ),
            (
                "PUT",
                format!("{RESOURCE}/light/{LIGHT}"),
                Some(json!({"effects": {"effect": "candle"}})),
            ),
            (
                "PUT",
                format!("{RESOURCE}/light/{LIGHT}"),
                Some(json!({"dynamics": {"duration": 1}})),
            ),
            (
                "PUT",
                format!("{RESOURCE}/light/{LIGHT}"),
                Some(json!({"identify": {"action": "identify"}})),
            ),
            (
                "PUT",
                format!("{RESOURCE}/light/{LIGHT}"),
                Some(json!({"on": {"on": true, "x": 1}})),
            ),
            (
                "PUT",
                format!("{RESOURCE}/light/{LIGHT}"),
                Some(json!({"dimming": {"brightness": 150}})),
            ),
            (
                "PUT",
                format!("{RESOURCE}/light/{LIGHT}"),
                Some(json!({"color": {"xy": {"x": 2, "y": 0}}})),
            ),
            (
                "PUT",
                format!("{RESOURCE}/light/{LIGHT}"),
                Some(json!({"gradient": {"points": [], "pixel_count": 7}})),
            ),
            ("PUT", format!("{RESOURCE}/light/{LIGHT}"), Some(json!({}))),
            (
                "PUT",
                format!("{RESOURCE}/light/../config"),
                Some(json!({"on": {"on": true}})),
            ),
            (
                "PUT",
                format!("{RESOURCE}/device/{LIGHT}"),
                Some(json!({"identify": {"action": "identify"}})),
            ),
            (
                "PUT",
                "/api/config".into(),
                Some(json!({"linkbutton": true})),
            ),
            ("PUT", format!("{RESOURCE}/bridge/{LIGHT}"), Some(json!({}))),
            ("GET", format!("{RESOURCE}/scene"), None),
            ("GET", format!("{RESOURCE}/light/{LIGHT}?x"), None),
            ("GET", "/api/config".into(), Some(json!({}))),
            ("POST", "/api".into(), Some(json!({"devicetype": "x"}))),
            (
                "POST",
                "/api".into(),
                Some(json!({"devicetype": "x", "generateclientkey": true, "more": 1})),
            ),
            (
                "POST",
                "/api".into(),
                Some(json!({"devicetype": "a b", "generateclientkey": true})),
            ),
            ("DELETE", "/api/x/config/whitelist/y".into(), None),
        ];
        for (m, p, b) in refused {
            assert!(allowed(m, p, b.as_ref()).is_err(), "{m} {p} {b:?}");
        }
    }

    #[test]
    fn the_bridges_config_is_read() {
        let v = json!({"name": "Philips hue", "datastoreversion": "163", "swversion": "1967054020", "apiversion": "1.67.0", "mac": "00:17:88:23:bf:c2", "bridgeid": "001788FFFE23BFC2", "factorynew": false, "replacesbridgeid": null, "modelid": "BSB002", "starterkitid": ""});
        let c = parse_config(&v).unwrap();
        assert_eq!(c.bridge_id, "001788FFFE23BFC2");
        assert_eq!(c.model, "BSB002");
        assert!(c.entertainment_ready() && c.v2_ready() && !c.is_diyhue());
        let old = parse_config(&json!({"bridgeid": "001788fffe23bfc2", "swversion": "1941132080", "apiversion": "1.21.0"})).unwrap();
        assert_eq!(old.bridge_id, "001788FFFE23BFC2");
        assert!(!old.entertainment_ready() && !old.v2_ready());
        assert!(parse_config(&json!({"name": "x"})).is_none());
        assert!(parse_config(&json!({"bridgeid": "../../x"})).is_none());
        assert!(
            parse_config(&json!({"name": "DiyHue Bridge", "bridgeid": "AABBCC"}))
                .unwrap()
                .is_diyhue()
        );
    }

    #[test]
    fn pairing_answers_are_read() {
        let ok = json!([{"success": {"username": "83b7780291a6ceffbe0bd049104df", "clientkey": "33DDC3E64D3C5F1B5C4CB2D1A4A2D4E3"}}]);
        assert_eq!(
            parse_pair(&ok),
            Ok((
                "83b7780291a6ceffbe0bd049104df".into(),
                "33DDC3E64D3C5F1B5C4CB2D1A4A2D4E3".into()
            ))
        );
        let button = json!([{"error": {"type": 101, "address": "", "description": "link button not pressed"}}]);
        assert_eq!(parse_pair(&button), Err(PairError::Button));
        let no_client_key = json!([{"success": {"username": "abc"}}]);
        assert!(matches!(
            parse_pair(&no_client_key),
            Err(PairError::Other(_))
        ));
        assert!(matches!(parse_pair(&json!({})), Err(PairError::Other(_))));
        assert!(check_client_key("33DDC3E64D3C5F1B5C4CB2D1A4A2D4E3").is_ok());
        assert!(check_client_key("33DD").is_err());
        assert!(check_key("a/b").is_err());
    }

    /// An entertainment configuration as CLIP v2 lists it: a gradient strip in
    /// three segments and a lamp.
    pub(crate) fn area_json() -> Value {
        json!({
            "id": AREA,
            "type": "entertainment_configuration",
            "metadata": {"name": "TV area"},
            "name": "TV area",
            "configuration_type": "screen",
            "status": "inactive",
            "stream_proxy": {"mode": "auto", "node": {"rid": "0b2f4a1c-1111-4c3e-9f00-000000000001", "rtype": "entertainment"}},
            "channels": [
                {"channel_id": 0, "position": {"x": -0.5, "y": 0.8, "z": 0.0}, "members": [{"service": {"rid": "0b2f4a1c-1111-4c3e-9f00-000000000001", "rtype": "entertainment"}, "index": 0}]},
                {"channel_id": 1, "position": {"x": 0.0, "y": 0.8, "z": 0.2}, "members": [{"service": {"rid": "0b2f4a1c-1111-4c3e-9f00-000000000001", "rtype": "entertainment"}, "index": 1}]},
                {"channel_id": 2, "position": {"x": 0.5, "y": 0.8, "z": 0.0}, "members": [{"service": {"rid": "0b2f4a1c-1111-4c3e-9f00-000000000001", "rtype": "entertainment"}, "index": 2}]},
                {"channel_id": 3, "position": {"x": 1.0, "y": -1.0, "z": -0.6}, "members": [{"service": {"rid": "0b2f4a1c-2222-4c3e-9f00-000000000002", "rtype": "entertainment"}, "index": 0}]}
            ],
            "locations": {"service_locations": []},
            "light_services": [
                {"rid": "3f4ac4e9-d67a-4dbd-8a16-5ea7e373f281", "rtype": "light"},
                {"rid": "3f4ac4e9-d67a-4dbd-8a16-5ea7e373f282", "rtype": "light"}
            ]
        })
    }

    #[test]
    fn an_area_and_its_channels_are_read() {
        let a = parse_area(&area_json()).unwrap();
        assert_eq!(a.name, "TV area");
        assert!(!a.active);
        assert_eq!(a.channels.len(), 4);
        assert_eq!(a.channels[1].id, 1);
        assert_eq!(a.channels[1].position, [0.0, 0.8, 0.2]);
        assert_eq!(
            a.channels[2].members,
            vec![("0b2f4a1c-1111-4c3e-9f00-000000000001".to_string(), 2)]
        );
        assert_eq!(a.lights.len(), 2);
        let mut busy = area_json();
        busy["status"] = "active".into();
        busy["active_streamer"] =
            json!({"rid": "9c3a7d2e-aaaa-bbbb-cccc-000000000009", "rtype": "auth_v1"});
        let b = parse_area(&busy).unwrap();
        assert!(b.active);
        assert_eq!(
            b.streamer.as_deref(),
            Some("9c3a7d2e-aaaa-bbbb-cccc-000000000009")
        );
        assert!(parse_area(&json!({"id": "nope"})).is_none());
    }

    #[test]
    fn services_count_their_segments() {
        let strip = json!({"id": "0b2f4a1c-1111-4c3e-9f00-000000000001", "owner": {"rid": "5d0b1a2c-0000-4000-8000-00000000000a", "rtype": "device"}, "renderer": true, "segments": {"configurable": false, "max_segments": 7, "segments": [{"start": 0, "length": 2}, {"start": 2, "length": 2}, {"start": 4, "length": 3}]}});
        let s = parse_service(&strip).unwrap();
        assert_eq!(s.segments, 3);
        assert_eq!(
            s.owner.as_deref(),
            Some("5d0b1a2c-0000-4000-8000-00000000000a")
        );
        let lamp = json!({"id": "0b2f4a1c-2222-4c3e-9f00-000000000002"});
        assert_eq!(parse_service(&lamp).unwrap().segments, 1);
    }

    #[test]
    fn a_lights_state_is_kept_as_only_what_may_go_back() {
        let v = json!({
            "id": LIGHT,
            "owner": {"rid": "5d0b1a2c-0000-4000-8000-00000000000a", "rtype": "device"},
            "metadata": {"name": "Gradient strip", "archetype": "hue_lightstrip"},
            "on": {"on": true},
            "dimming": {"brightness": 64.5, "min_dim_level": 0.2},
            "color": {"xy": {"x": 0.4573, "y": 0.41}, "gamut": {"red": {"x": 0.6915, "y": 0.3083}}, "gamut_type": "C"},
            "gradient": {"points": [{"color": {"xy": {"x": 0.2, "y": 0.3}}}, {"color": {"xy": {"x": 0.5, "y": 0.4}}}], "mode": "interpolated_palette", "points_capable": 5, "mode_values": ["interpolated_palette"], "pixel_count": 7},
            "effects": {"effect": "no_effect"}
        });
        let l = parse_light(&v).unwrap();
        assert_eq!(l.name, "Gradient strip");
        assert_eq!(l.gamut.as_deref(), Some("C"));
        assert_eq!(
            l.saved,
            json!({"on": {"on": true}, "dimming": {"brightness": 64.5}, "color": {"xy": {"x": 0.4573, "y": 0.41}},
                   "gradient": {"points": [{"color": {"xy": {"x": 0.2, "y": 0.3}}}, {"color": {"xy": {"x": 0.5, "y": 0.4}}}], "mode": "interpolated_palette"}})
        );
        assert!(light_body_allowed(&l.saved));
        // A white light: no gamut, no colour to give back.
        let white =
            parse_light(&json!({"id": LIGHT, "on": {"on": false}, "metadata": {"name": "Hall"}}))
                .unwrap();
        assert_eq!(white.gamut, None);
        assert_eq!(white.saved, json!({"on": {"on": false}}));
        // A light that was off gets no brightness back, only what Hyperion keeps.
        let off = parse_light(
            &json!({"id": LIGHT, "on": {"on": false}, "dimming": {"brightness": 20.0},
                                      "color": {"xy": {"x": 0.5, "y": 0.4}, "gamut_type": "C"}}),
        )
        .unwrap();
        assert_eq!(
            off.saved,
            json!({"on": {"on": false}, "color": {"xy": {"x": 0.5, "y": 0.4}}})
        );
    }

    #[test]
    fn v2_errors_but_warnings() {
        assert_eq!(v2_error(&json!({"errors": [], "data": []})), None);
        assert_eq!(
            v2_error(
                &json!({"errors": [{"description": "device (light) has communication issues, command (.on.on) may not have effect"}]})
            ),
            None
        );
        assert_eq!(
            v2_error(&json!({"errors": [{"description": "Invalid action"}]})).as_deref(),
            Some("Invalid action")
        );
    }

    proptest! {
        #[test]
        fn random_bodies_and_paths_are_refused(
            method in prop::sample::select(vec!["GET", "PUT", "POST", "DELETE", "PATCH"]),
            path in "(/clip/v2/resource/)?[a-z_/.]{0,40}",
            key in "[a-z_]{1,12}",
            n in any::<i64>(),
        ) {
            // Whatever the path, a body with a key Candela never sends doesn't go.
            let known = ["on", "color", "dimming", "gradient", "action", "devicetype", "generateclientkey"];
            prop_assume!(!known.contains(&key.as_str()));
            let body = json!({ key: n });
            prop_assert!(allowed(method, &path, Some(&body)).is_err());
        }

        #[test]
        fn ids_are_uuids_only(id in "[0-9a-f-]{30,40}|.{0,40}") {
            let ok = is_id(&id);
            let path = format!("{RESOURCE}/light/{id}");
            prop_assert_eq!(allowed("GET", &path, None).is_ok(), ok);
            if ok {
                prop_assert!(id.len() == 36 && !id.contains('/'));
            }
        }

        #[test]
        fn saved_states_always_pass(on: bool, x in -1.0f64..2.0, y in -1.0f64..2.0, b in -10.0f64..120.0) {
            let v = json!({"id": LIGHT, "on": {"on": on}, "color": {"xy": {"x": x, "y": y}}, "dimming": {"brightness": b}});
            let s = parse_light(&v).unwrap().saved;
            prop_assert!(light_body_allowed(&s));
        }
    }
}
