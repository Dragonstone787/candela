//! The lights on the network the user added (`network_lights` in the settings;
//! the lights themselves are `candela_net`'s): adding one by its address or from
//! a search, pairing, reading it again, removing it, and choosing a Hue bridge's
//! entertainment area and lights. Every change reaches into the network or the
//! settings, so it is for this PC only, and a light's pairing token (a Hue
//! bridge's keys) never leaves the service. Nothing here runs unless the user
//! asks: a search listens only while it lasts.

use crate::state::{AppState, lock};
use crate::web::{ApiError, ApiJson, ApiResult, Peer, St, blocking, from_this_pc};
use axum::extract::{Path, State};
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use candela_net::{NetKind, NetLight};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;

pub fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/api/netlights", get(list).post(add))
        .route("/api/netlights/pair", post(pair))
        .route("/api/netlights/search", post(search))
        .route("/api/netlights/{id}", delete(remove))
        .route("/api/netlights/{id}/read", post(read_again))
        .route("/api/netlights/{id}/hue/choices", post(hue_choices))
        .route("/api/netlights/{id}/hue", put(hue_choose))
}

/// A light as the API shows it: no token, only whether it has one.
fn view(l: &NetLight) -> Value {
    json!({
        "id": l.id,
        "kind": l.kind,
        "kind_name": l.kind.name(),
        "host": l.host,
        "port": l.port,
        "name": l.name,
        "model": l.model,
        "firmware": l.firmware,
        "paired": l.token.is_some(),
        "leds": l.layout.leds,
        "matrix": l.layout.matrix,
        "panels": l.layout.panels.len(),
        "experimental": l.kind.experimental(),
        "hue": l.hue.as_ref().map(hue_view),
    })
}

/// A Hue bridge's setup as the API shows it: what the user chose, never the keys.
fn hue_view(h: &candela_net::hue::HueSetup) -> Value {
    json!({
        "bridge_id": h.bridge_id,
        "trust": match h.trust {
            candela_net::hue::Trust::Signify => "signify",
            candela_net::hue::Trust::Pinned(_) => "pinned",
        },
        "diyhue": h.diyhue,
        "area": h.area.as_ref().map(|a| json!({
            "id": a.id,
            "name": a.name,
            "channels": a.channels.iter().map(|c| &c.name).collect::<Vec<_>>(),
        })),
        "lights": h.lights.iter().map(|l| json!({"id": l.id, "name": l.name})).collect::<Vec<_>>(),
    })
}

/// What the website needs to know about each kind.
fn kinds() -> Value {
    NetKind::ALL
        .iter()
        .map(|k| {
            json!({
                "id": k,
                "name": k.name(),
                "pairs": k.pairs(),
                "port": k.default_port(),
                "experimental": k.experimental(),
            })
        })
        .collect()
}

/// `GET /api/netlights`: the lights added, and the kinds Candela drives.
async fn list(State(s): St) -> Json<Value> {
    let lights: Vec<Value> = lock(&s.config).network_lights.iter().map(view).collect();
    Json(json!({ "lights": lights, "kinds": kinds() }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Address {
    kind: NetKind,
    host: String,
    #[serde(default)]
    port: Option<u16>,
}

impl Address {
    fn checked(self) -> Result<Self, ApiError> {
        candela_net::check_host(&self.host).map_err(ApiError::bad)?;
        Ok(Self {
            host: self.host.trim().to_string(),
            ..self
        })
    }
}

/// Saves `light` (in the place of the entry with its id, keeping that entry's
/// token and Hue setup if the new one has none) and opens the devices again.
/// Returns the notes of that search.
async fn save(s: &Arc<AppState>, mut light: NetLight) -> Result<Vec<String>, ApiError> {
    {
        let mut cfg = lock(&s.config);
        let list = &mut cfg.network_lights;
        match list.iter_mut().find(|l| l.id == light.id) {
            Some(old) => {
                if light.token.is_none() {
                    light.token.clone_from(&old.token);
                }
                if light.hue.is_none() {
                    light.hue.clone_from(&old.hue);
                }
                *old = light;
            }
            None => list.push(light),
        }
    }
    let st = Arc::clone(s);
    blocking(move || {
        st.save_config();
        st.rescan()
    })
    .await
}

/// `POST /api/netlights` `{kind, host, port?}`: reads the light at that address
/// and adds it (or updates it, when it is added already). This PC only.
async fn add(State(s): St, peer: Option<Peer>, ApiJson(a): ApiJson<Address>) -> ApiResult {
    from_this_pc(peer)?;
    let a = a.checked()?;
    let known = lock(&s.config)
        .network_lights
        .iter()
        .find(|l| l.kind == a.kind && l.host.eq_ignore_ascii_case(&a.host))
        .cloned();
    let light = blocking(move || {
        // A Hue bridge is read with everything pairing gave, at the address typed.
        if let Some(known) = known.as_ref().filter(|l| l.hue.is_some()) {
            return candela_net::reread(&NetLight {
                port: a.port,
                ..known.clone()
            });
        }
        let token = known.and_then(|l| l.token);
        if a.kind.pairs() && token.is_none() {
            return Err(format!(
                "pair the {} first: Candela needs a token from it",
                a.kind.name()
            ));
        }
        candela_net::read(a.kind, &a.host, a.port, token.as_deref())
    })
    .await?
    .map_err(ApiError::upstream)?;
    let view = view(&light);
    let notes = save(&s, light).await?;
    Ok(Json(json!({ "light": view, "notes": notes })))
}

/// `POST /api/netlights/pair` `{kind, host, port?}`: asks the light for a token
/// (the user holds its button, or presses a Hue bridge's link button, first),
/// reads it and adds it. A bridge paired again keeps the area and lights chosen.
/// This PC only.
async fn pair(State(s): St, peer: Option<Peer>, ApiJson(a): ApiJson<Address>) -> ApiResult {
    from_this_pc(peer)?;
    let a = a.checked()?;
    let mut light = blocking(move || candela_net::pair(a.kind, &a.host, a.port))
        .await?
        .map_err(ApiError::upstream)?;
    if let Some(was) = lock(&s.config)
        .network_lights
        .iter()
        .find(|l| l.id == light.id)
        .and_then(|l| l.hue.as_ref())
        && let Some(new) = light.hue.as_mut()
    {
        new.area.clone_from(&was.area);
        new.lights.clone_from(&was.lights);
    }
    let view = view(&light);
    let notes = save(&s, light).await?;
    Ok(Json(json!({ "light": view, "notes": notes })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SearchBody {
    /// How long to listen, 1 to 10 seconds (default 4).
    #[serde(default)]
    seconds: Option<f32>,
}

/// `POST /api/netlights/search` `{seconds?}`: looks for lights on the network
/// (mDNS for WLED, Nanoleaf, Hue bridges and Elgato, the own searches of Govee, LIFX,
/// Twinkly, Yeelight and WiZ)
/// and lists them, each marked when it is added already. Only when the user starts it. This PC
/// only.
async fn search(State(s): St, peer: Option<Peer>, ApiJson(body): ApiJson<SearchBody>) -> ApiResult {
    from_this_pc(peer)?;
    let secs = body.seconds.unwrap_or(4.0);
    if !secs.is_finite() {
        return Err(ApiError::bad("seconds must be a number"));
    }
    let wait = Duration::from_secs_f32(secs.clamp(1.0, 10.0));
    let result = blocking(move || candela_net::discover(wait)).await?;
    let saved = lock(&s.config).network_lights.clone();
    let found: Vec<Value> = result
        .found
        .iter()
        .map(|f| {
            let added = saved.iter().any(|l| {
                f.id.as_deref() == Some(l.id.as_str()) || (l.kind == f.kind && l.host == f.host)
            });
            let mut v = serde_json::to_value(f).unwrap_or(Value::Null);
            v["added"] = added.into();
            v["kind_name"] = f.kind.name().into();
            v
        })
        .collect();
    Ok(Json(json!({ "found": found, "notes": result.notes })))
}

/// `DELETE /api/netlights/{id}`: forgets the light (its token too) and lets go of
/// it. Its place on the layout stays, for when it is added again. This PC only.
async fn remove(State(s): St, peer: Option<Peer>, Path(id): Path<String>) -> ApiResult {
    from_this_pc(peer)?;
    {
        let mut cfg = lock(&s.config);
        let before = cfg.network_lights.len();
        cfg.network_lights.retain(|l| l.id != id);
        if cfg.network_lights.len() == before {
            return Err(ApiError::not_found(format!("no network light {id}")));
        }
    }
    let st = Arc::clone(&s);
    let notes = blocking(move || {
        st.save_config();
        st.rescan()
    })
    .await?;
    Ok(Json(json!({ "ok": true, "notes": notes })))
}

/// The saved light with id `id`.
fn find_saved(s: &AppState, id: &str) -> Result<NetLight, ApiError> {
    lock(&s.config)
        .network_lights
        .iter()
        .find(|l| l.id == id)
        .cloned()
        .ok_or_else(|| ApiError::not_found(format!("no network light {id}")))
}

/// `POST /api/netlights/{id}/read`: reads the light again at its saved address
/// (its LEDs, panels, name and firmware; a Hue bridge's chosen area and lights as
/// the bridge has them now) and opens it with what it says. This PC only.
async fn read_again(State(s): St, peer: Option<Peer>, Path(id): Path<String>) -> ApiResult {
    from_this_pc(peer)?;
    let saved = find_saved(&s, &id)?;
    let fresh = blocking(move || {
        let mut fresh = candela_net::reread(&saved)?;
        if fresh.id != saved.id {
            return Err(format!(
                "another light ({:?}) answers at {:?} now: add it as a new light, and remove this one if it is gone",
                fresh.name, saved.host
            ));
        }
        fresh.port = saved.port;
        Ok(fresh)
    })
    .await?
    .map_err(ApiError::upstream)?;
    let view = view(&fresh);
    let notes = save(&s, fresh).await?;
    Ok(Json(json!({ "light": view, "notes": notes })))
}

/// The saved Hue bridge with id `id`.
fn saved_bridge(s: &AppState, id: &str) -> Result<NetLight, ApiError> {
    let light = find_saved(s, id)?;
    if light.kind != NetKind::Hue {
        return Err(ApiError::bad(format!("{id} isn't a Philips Hue bridge")));
    }
    Ok(light)
}

/// `POST /api/netlights/{id}/hue/choices`: reads the bridge's entertainment areas
/// and lights to choose from (only reads the bridge), with what is chosen now.
/// This PC only.
async fn hue_choices(State(s): St, peer: Option<Peer>, Path(id): Path<String>) -> ApiResult {
    from_this_pc(peer)?;
    let light = saved_bridge(&s, &id)?;
    let chosen = light.hue.as_ref().map(hue_view);
    let choices = blocking(move || candela_net::hue::choices(&light))
        .await?
        .map_err(ApiError::upstream)?;
    Ok(Json(json!({
        "areas": choices.areas,
        "lights": choices.lights,
        "chosen": chosen,
    })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HueChoice {
    /// The entertainment area to stream to, or none.
    #[serde(default)]
    area: Option<String>,
    /// Lights outside it to colour, one at a time.
    #[serde(default)]
    lights: Vec<String>,
}

/// `PUT /api/netlights/{id}/hue` `{area?, lights?}`: the entertainment area to
/// stream to and the lights outside it to colour, as the bridge has them now. It
/// changes nothing on the bridge. This PC only.
async fn hue_choose(
    State(s): St,
    peer: Option<Peer>,
    Path(id): Path<String>,
    ApiJson(c): ApiJson<HueChoice>,
) -> ApiResult {
    from_this_pc(peer)?;
    let light = saved_bridge(&s, &id)?;
    if c.lights.len() > candela_net::hue::MAX_LIGHTS {
        return Err(ApiError::bad(format!(
            "at most {} lights outside the area",
            candela_net::hue::MAX_LIGHTS
        )));
    }
    let chosen = blocking(move || candela_net::hue::choose(&light, c.area.as_deref(), &c.lights))
        .await?
        .map_err(ApiError::upstream)?;
    let view = view(&chosen);
    let notes = save(&s, chosen).await?;
    Ok(Json(json!({ "light": view, "notes": notes })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn views_never_show_tokens() {
        let light = NetLight {
            id: "nanoleaf:s1".into(),
            kind: NetKind::Nanoleaf,
            host: "192.0.2.5".into(),
            port: None,
            name: "Shapes".into(),
            model: "NL42".into(),
            firmware: None,
            token: Some("secret-token".into()),
            layout: Default::default(),
            hue: None,
        };
        let v = view(&light);
        assert_eq!(v["paired"], true);
        let text = v.to_string();
        assert!(!text.contains("secret"), "{text}");
        // Nor a Hue bridge's application key, client key or certificate pin.
        let bridge = NetLight {
            id: "hue:001788fffe23bfc2".into(),
            kind: NetKind::Hue,
            token: Some("secret-application-key".into()),
            hue: Some(candela_net::hue::HueSetup {
                client_key: "5EC7E75EC7E75EC7E75EC7E75EC7E75E".into(),
                bridge_id: "001788FFFE23BFC2".into(),
                trust: candela_net::hue::Trust::Pinned("ab".repeat(32)),
                diyhue: false,
                area: Some(candela_net::hue::HueArea {
                    id: "1a8d99cc-967b-44f2-9202-43f976c0fa6b".into(),
                    name: "TV area".into(),
                    channels: vec![candela_net::hue::HueChannel {
                        id: 0,
                        position: [0.0, 0.0, 0.0],
                        name: "Lamp".into(),
                    }],
                }),
                lights: Vec::new(),
            }),
            ..light
        };
        assert!(bridge.check().is_ok());
        let v = view(&bridge);
        assert_eq!(v["hue"]["area"]["name"], "TV area");
        assert_eq!(v["hue"]["trust"], "pinned");
        assert_eq!(v["experimental"], true);
        let text = v.to_string();
        for secret in ["secret", "5EC7E7", "abab"] {
            assert!(!text.contains(secret), "{text}");
        }
    }

    #[test]
    fn elgato_lights_are_a_kind_without_pairing() {
        let kinds = kinds();
        let elgato = kinds
            .as_array()
            .unwrap()
            .iter()
            .find(|k| k["id"] == "elgato")
            .unwrap();
        assert_eq!(elgato["name"], "Elgato");
        assert_eq!(elgato["pairs"], false);
        assert_eq!(elgato["port"], 9123);
    }

    #[test]
    fn lifx_lights_are_an_experimental_kind_without_pairing() {
        let kinds = kinds();
        let lifx = kinds.as_array().unwrap().iter().find(|k| k["id"] == "lifx").unwrap();
        assert_eq!(
            *lifx,
            json!({"id": "lifx", "name": "LIFX", "pairs": false, "port": 56700, "experimental": true})
        );
    }

    #[test]
    fn twinkly_lights_are_an_experimental_kind_without_pairing() {
        let kinds = kinds();
        let twinkly = kinds.as_array().unwrap().iter().find(|k| k["id"] == "twinkly").unwrap();
        assert_eq!(
            *twinkly,
            json!({"id": "twinkly", "name": "Twinkly", "pairs": false, "port": 80, "experimental": true})
        );
    }

    #[test]
    fn yeelight_lamps_are_an_experimental_kind_without_pairing() {
        let kinds = kinds();
        let yeelight = kinds.as_array().unwrap().iter().find(|k| k["id"] == "yeelight").unwrap();
        assert_eq!(
            *yeelight,
            json!({"id": "yeelight", "name": "Yeelight", "pairs": false, "port": 55443, "experimental": true})
        );
    }

    #[test]
    fn wiz_lamps_are_an_experimental_kind_without_pairing() {
        let kinds = kinds();
        let wiz = kinds.as_array().unwrap().iter().find(|k| k["id"] == "wiz").unwrap();
        assert_eq!(
            *wiz,
            json!({"id": "wiz", "name": "WiZ", "pairs": false, "port": 38899, "experimental": true})
        );
    }
}
