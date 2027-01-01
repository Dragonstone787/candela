//! Philips Hue bridges (and diyHue): the lights of an entertainment area live,
//! through the Entertainment API, and other lights with static colours over
//! CLIP v2.
//!
//! **Experimental**, untested with a real bridge. Ported from Hyperion.ng
//! (<https://github.com/hyperion-project/hyperion.ng>, commit 6155c37e5c):
//! `libsrc/leddevice/dev_net/LedDevicePhilipsHue.cpp` and `.h` (the bridge's
//! requests and answers, pairing, the stream's frames, start and stop, saving and
//! giving back the lights' states, colours for lights set one by one),
//! `ProviderUdpSSL.cpp` (the DTLS handshake), `ProviderRestApi.cpp` (the bridge's
//! certificates), `resources/ssl/philips_hue_ca.pem` (Signify's roots) and
//! `assets/webconfig/js/wizards/LedDevice_philipshue.js` (pairing's steps and
//! naming an area's channels), with the timing of Hyperion's Hue setup
//! documentation (hyperion-project/hyperion.docs, commit 0a3783fa49, MIT,
//! `docs/user/leddevices/network/philipshue.md`). Each file says which parts it
//! holds. Hyperion.ng's licence:
//!
//! ```text
//! MIT License
//!
//! Copyright (c) 2014-2026 Hyperion Project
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
//!
//! How it goes:
//!
//! - **Finding** a bridge: mDNS (`_hue._tcp`) when the user searches, or the
//!   address they type. No cloud discovery.
//! - **Pairing**, only when the user starts it: the user presses the bridge's link
//!   button, Candela asks for an application key and the client key (the
//!   stream's key). It first reads the bridge's `/api/config` to learn its id and
//!   which certificate it shows (see `tls.rs`); from then on it talks only to that
//!   bridge.
//! - **Choosing**: the user picks one of the entertainment areas made in the Hue
//!   app, and lights outside it to colour. Candela never makes, changes or
//!   deletes an area.
//! - **Streaming**: when the lighting starts, Candela notes every chosen light's
//!   state (on, colour, gradient, brightness), starts the area's stream and sends
//!   25 frames a second (Hyperion's rate) over DTLS, again at least every 5 s while
//!   nothing changes (the bridge ends a stream after 10 s). The other lights get a
//!   colour over CLIP v2 when theirs changes, at most ten requests a second
//!   together. When Candela lets go, it stops the stream and puts every light back
//!   as it found it.

mod clip;
mod color;
mod stream;
mod tls;

pub use color::Gamut;
pub use tls::Trust;

use crate::http::{self, HttpError};
use crate::light::{NetKind, NetLight, id_part};
use crate::refind::Refind;
use crate::watch::Watch;
use candela_core::device::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceResult, ZoneInfo,
};
use candela_core::products::{Drawing, LedSpec, ModelBuilder, PathRole, ZoneSpec, svg};
use candela_core::{Rgb, SleepShow};
use clip::{Bridge, PairError, Request};
use rustls::RootCertStore;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use stream::{Handshake, Stream};
use tls::Expect;

/// The bridge's HTTPS port.
pub const PORT: u16 = 443;
/// The most lights outside the area Candela colours on one bridge.
pub const MAX_LIGHTS: usize = 50;
/// The most channels an area has (as a frame carries them).
pub const MAX_CHANNELS: usize = stream::MAX_CHANNELS;
const TIMEOUT: Duration = Duration::from_millis(2500);
const STOP_TIMEOUT: Duration = Duration::from_millis(1000);
const CHECK_EVERY: Duration = Duration::from_secs(5);
/// Hyperion streams at its smoothing's rate, 25 frames a second.
const FPS: f32 = 25.0;
/// Hyperion writes the last frame again every 5 s: the bridge ends a stream after
/// 10 s without one.
const KEEPALIVE: Duration = Duration::from_secs(5);
/// About ten light commands a second for the whole bridge (Hyperion waits 100 ms
/// per light, and at least 100 ms between two commands to one light).
const REST_GAP: Duration = Duration::from_millis(100);
/// A light whose colour doesn't change is sent it again this often.
const REST_AGAIN: Duration = Duration::from_secs(60);
/// The note for the time the PC sleeps, with an area and lights outside it.
const NOTE_SLEEP: &str = "Only for the lights outside the entertainment area: those in it go back \
    to their own state soon after Candela stops sending.";
/// Hyperion tries three times to start or stop a stream, 500 ms apart.
const STREAM_TRIES: u32 = 3;
const STREAM_RETRY: Duration = Duration::from_millis(500);

/// What pairing gave and what the user chose, as the settings keep them (a
/// [`NetLight`]'s `hue`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HueSetup {
    /// The client key: the stream's pre-shared key, 32 hex digits. Secret: the API
    /// never shows it.
    pub client_key: String,
    /// The bridge's id, as its `/api/config` gives it.
    pub bridge_id: String,
    /// How Candela recognises the bridge's HTTPS certificate.
    pub trust: Trust,
    /// A diyHue bridge: its lights don't switch on by themselves when a stream
    /// starts.
    #[serde(default, skip_serializing_if = "is_false")]
    pub diyhue: bool,
    /// The entertainment area the user chose, as the bridge last described it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub area: Option<HueArea>,
    /// The lights outside the area the user chose to colour.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lights: Vec<HueLamp>,
}

fn is_false(b: &bool) -> bool {
    !*b
}

/// An entertainment area ("entertainment configuration").
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HueArea {
    pub id: String,
    pub name: String,
    pub channels: Vec<HueChannel>,
}

/// One of an area's channels: a light, or a segment of a gradient light.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HueChannel {
    pub id: u8,
    /// Where it is: x left to right, y back to front, z down to up, -1 to 1.
    pub position: [f32; 3],
    pub name: String,
}

/// A light outside the area, coloured over CLIP v2.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HueLamp {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub gamut: Gamut,
}

impl HueSetup {
    /// Checks what the settings (or the API) hand over.
    pub fn check(&self) -> Result<(), String> {
        clip::check_client_key(&self.client_key)?;
        if self.bridge_id.is_empty()
            || self.bridge_id.len() > 32
            || !self.bridge_id.bytes().all(|b| b.is_ascii_alphanumeric())
        {
            return Err("the bridge's id isn't valid: pair it again".into());
        }
        if let Some(a) = &self.area {
            if !clip::is_id(&a.id) {
                return Err("the entertainment area's id isn't valid".into());
            }
            if a.channels.is_empty() || a.channels.len() > MAX_CHANNELS {
                return Err(format!(
                    "an entertainment area has 1 to {MAX_CHANNELS} channels"
                ));
            }
        }
        if self.lights.len() > MAX_LIGHTS {
            return Err(format!("at most {MAX_LIGHTS} lights outside the area"));
        }
        if self.lights.iter().any(|l| !clip::is_id(&l.id)) {
            return Err("a light's id isn't valid".into());
        }
        Ok(())
    }
}

/// What the website offers to choose from.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Choices {
    pub areas: Vec<AreaChoice>,
    pub lights: Vec<LampChoice>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct AreaChoice {
    pub id: String,
    pub name: String,
    pub channels: usize,
    /// Its lights' names.
    pub lights: Vec<String>,
    /// Another app streams to it now.
    pub busy: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct LampChoice {
    pub id: String,
    pub name: String,
    /// It shows colours (white lights can't be chosen).
    pub color: bool,
    /// The areas it is in.
    pub areas: Vec<String>,
}

fn https_base(host: &str, port: u16) -> String {
    http::base_url(host, port).replacen("http://", "https://", 1)
}

/// A request's failure in words.
fn bridge_error(host: &str, e: &HttpError) -> String {
    match e {
        HttpError::Status(401 | 403, _) => {
            "the bridge no longer takes Candela's key (was Candela removed in the Hue app?): pair it again"
                .into()
        }
        e if tls::is_certificate_error(e) => format!(
            "the bridge at {host:?} shows a certificate Candela doesn't trust ({e}); if the bridge was replaced, pair it again"
        ),
        e => format!("the Hue bridge at {host:?} {e}"),
    }
}

/// What the bridge is called in its pairings (the Hue app lists it): Candela and
/// this PC's name.
fn devicetype() -> String {
    let pc = std::env::var("COMPUTERNAME")
        .ok()
        .or_else(|| std::fs::read_to_string("/etc/hostname").ok())
        .unwrap_or_default();
    let pc: String = pc
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .take(19)
        .collect();
    if pc.is_empty() {
        "candela#pc".into()
    } else {
        format!("candela#{pc}")
    }
}

/// Asks the bridge at `host` for a key while its link button is pressed, then
/// reads it. Only when the user pairs.
pub fn pair(host: &str, port: u16) -> Result<NetLight, String> {
    pair_with(host, port, tls::hue_roots())
}

fn pair_with(host: &str, port: u16, roots: Arc<RootCertStore>) -> Result<NetLight, String> {
    let base = https_base(host, port);
    // Which bridge answers, and which certificate it shows: nothing secret goes out
    // or comes back on this connection.
    let seen = Arc::new(Mutex::new(None));
    let probe = Bridge {
        agent: tls::agent(
            Expect::Learn(Arc::clone(&seen)),
            Arc::clone(&roots),
            TIMEOUT,
        )?,
        base: base.clone(),
        key: None,
    };
    let answer = probe
        .send(&Request::Config)
        .map_err(|e| bridge_error(host, &e))?;
    let config = clip::parse_config(&answer.body)
        .ok_or_else(|| format!("what answers at {host:?} isn't a Hue bridge"))?;
    if !config.v2_ready() || !config.entertainment_ready() {
        return Err(
            "the bridge's software is too old for Candela: update it in the Hue app, then pair it again"
                .into(),
        );
    }
    let seen = seen
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .ok_or("the bridge showed no certificate")?;
    let trust = seen.trust(&config.bridge_id)?;
    // From here on, only that bridge.
    let bridge = Bridge {
        agent: tls::agent(
            Expect::from_trust(&trust, &config.bridge_id)?,
            roots,
            TIMEOUT,
        )?,
        base,
        key: None,
    };
    let answer = bridge
        .send(&Request::Pair {
            devicetype: devicetype(),
        })
        .map_err(|e| bridge_error(host, &e))?;
    let (key, client_key) = clip::parse_pair(&answer.body).map_err(|e| match e {
        PairError::Button => {
            "the bridge isn't ready to pair: press the round link button on it, then choose Pair within 30 seconds"
                .to_string()
        }
        PairError::Other(why) => format!("the bridge didn't pair: {why}"),
    })?;
    Ok(NetLight {
        id: format!("hue:{}", id_part(&config.bridge_id)),
        kind: NetKind::Hue,
        host: host.trim().to_string(),
        port: (port != PORT).then_some(port),
        name: if config.name.is_empty() {
            "Hue Bridge".into()
        } else {
            config.name.clone()
        },
        model: config.model.clone(),
        firmware: (config.sw_version > 0).then(|| config.sw_version.to_string()),
        token: Some(key),
        layout: Default::default(),
        hue: Some(HueSetup {
            client_key,
            bridge_id: config.bridge_id.clone(),
            trust,
            diyhue: config.is_diyhue(),
            area: None,
            lights: Vec::new(),
        }),
    })
}

/// A paired bridge's connection, from the settings.
fn connect(
    light: &NetLight,
    roots: Arc<RootCertStore>,
    timeout: Duration,
) -> Result<(Bridge, HueSetup), String> {
    let need = "pair the Philips Hue bridge first";
    let setup = light.hue.clone().ok_or(need)?;
    setup.check()?;
    let key = clip::check_key(light.token.as_deref().ok_or(need)?)?.to_string();
    let expect = Expect::from_trust(&setup.trust, &setup.bridge_id)?;
    Ok((
        Bridge {
            agent: tls::agent(expect, roots, timeout)?,
            base: https_base(&light.host, light.port()),
            key: Some(key),
        },
        setup,
    ))
}

/// The application id (the stream's identity), which also proves the key works.
fn app_id(bridge: &Bridge) -> Result<String, HttpError> {
    let reply = bridge.send(&Request::AppId)?;
    reply
        .app_id
        .filter(|id| (1..=128).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_graphic()))
        .ok_or_else(|| HttpError::BadJson("no application id".into()))
}

/// The bridge's areas, the lights' entertainment services and the lights.
struct World {
    areas: Vec<clip::Area>,
    services: Vec<clip::Service>,
    lights: Vec<clip::LightInfo>,
}

impl World {
    fn read(bridge: &Bridge) -> Result<World, HttpError> {
        let areas = bridge.data(&Request::Areas)?;
        let services = bridge.data(&Request::Services)?;
        let lights = bridge.data(&Request::Lights)?;
        Ok(World {
            areas: areas.iter().filter_map(clip::parse_area).collect(),
            services: services.iter().filter_map(clip::parse_service).collect(),
            lights: lights.iter().filter_map(clip::parse_light).collect(),
        })
    }

    /// A channel's name: its lights' names (a light's, through its entertainment
    /// service's device), and the segment of one with several.
    fn channel_name(&self, c: &clip::AreaChannel) -> String {
        let names: Vec<String> = c
            .members
            .iter()
            .map(|(service, index)| {
                let s = self.services.iter().find(|s| &s.id == service);
                let light = s.and_then(|s| {
                    self.lights
                        .iter()
                        .find(|l| l.owner.is_some() && l.owner == s.owner)
                });
                let name = light
                    .map(|l| l.name.clone())
                    .filter(|n| !n.is_empty())
                    .unwrap_or_else(|| "Light".into());
                match s {
                    Some(s) if s.segments > 1 => format!("{name} {}", index + 1),
                    _ => name,
                }
            })
            .collect();
        if names.is_empty() {
            format!("Channel {}", c.id)
        } else {
            names.join(" + ")
        }
    }

    fn area(&self, id: &str) -> Option<HueArea> {
        let a = self.areas.iter().find(|a| a.id == id)?;
        let mut channels: Vec<HueChannel> = a
            .channels
            .iter()
            .map(|c| HueChannel {
                id: c.id,
                position: c.position,
                name: self.channel_name(c),
            })
            .collect();
        channels.sort_by_key(|c| c.id);
        channels.dedup_by_key(|c| c.id);
        Some(HueArea {
            id: a.id.clone(),
            name: if a.name.is_empty() {
                "Entertainment area".into()
            } else {
                a.name.clone()
            },
            channels,
        })
    }

    fn lamp(&self, id: &str) -> Option<HueLamp> {
        let l = self.lights.iter().find(|l| l.id == id)?;
        Some(HueLamp {
            id: l.id.clone(),
            name: if l.name.is_empty() {
                "Light".into()
            } else {
                l.name.clone()
            },
            gamut: Gamut::from_type(l.gamut.as_deref()?),
        })
    }

    fn choices(&self, app: &str) -> Choices {
        Choices {
            areas: self
                .areas
                .iter()
                .map(|a| AreaChoice {
                    id: a.id.clone(),
                    name: a.name.clone(),
                    channels: a.channels.len(),
                    lights: a
                        .lights
                        .iter()
                        .filter_map(|id| self.lights.iter().find(|l| &l.id == id))
                        .map(|l| l.name.clone())
                        .collect(),
                    busy: a.active && a.streamer.as_deref() != Some(app),
                })
                .collect(),
            lights: self
                .lights
                .iter()
                .map(|l| LampChoice {
                    id: l.id.clone(),
                    name: l.name.clone(),
                    color: l.gamut.is_some(),
                    areas: self
                        .areas
                        .iter()
                        .filter(|a| a.lights.contains(&l.id))
                        .map(|a| a.id.clone())
                        .collect(),
                })
                .collect(),
        }
    }
}

/// Reads a paired bridge again at its saved address: its name and software, and
/// the chosen area and lights as the bridge has them now (those gone are
/// dropped).
pub fn reread(saved: &NetLight) -> Result<NetLight, String> {
    reread_with(saved, tls::hue_roots())
}

fn reread_with(saved: &NetLight, roots: Arc<RootCertStore>) -> Result<NetLight, String> {
    let (bridge, mut setup) = connect(saved, roots, TIMEOUT)?;
    let host = saved.host.as_str();
    let answer = bridge
        .send(&Request::Config)
        .map_err(|e| bridge_error(host, &e))?;
    let config = clip::parse_config(&answer.body)
        .ok_or_else(|| format!("what answers at {host:?} isn't a Hue bridge"))?;
    if !config.bridge_id.eq_ignore_ascii_case(&setup.bridge_id) {
        return Err(format!(
            "another bridge ({:?}) answers at {host:?} now: add it as a new light",
            config.bridge_id
        ));
    }
    app_id(&bridge).map_err(|e| bridge_error(host, &e))?;
    let world = World::read(&bridge).map_err(|e| bridge_error(host, &e))?;
    setup.diyhue = config.is_diyhue();
    setup.area = setup.area.as_ref().and_then(|a| world.area(&a.id));
    setup.lights = setup
        .lights
        .iter()
        .filter_map(|l| world.lamp(&l.id))
        .collect();
    Ok(NetLight {
        name: if config.name.is_empty() {
            saved.name.clone()
        } else {
            config.name.clone()
        },
        model: config.model.clone(),
        firmware: (config.sw_version > 0).then(|| config.sw_version.to_string()),
        hue: Some(setup),
        ..saved.clone()
    })
}

/// The areas and lights a paired bridge has, to choose from. Reads only.
pub fn choices(saved: &NetLight) -> Result<Choices, String> {
    choices_with(saved, tls::hue_roots())
}

fn choices_with(saved: &NetLight, roots: Arc<RootCertStore>) -> Result<Choices, String> {
    let (bridge, _) = connect(saved, roots, TIMEOUT)?;
    let host = saved.host.as_str();
    let app = app_id(&bridge).map_err(|e| bridge_error(host, &e))?;
    let world = World::read(&bridge).map_err(|e| bridge_error(host, &e))?;
    Ok(world.choices(&app))
}

/// The bridge with the user's choice: an area (or none) and lights outside it to
/// colour, each described as the bridge has it now. Changes nothing on the
/// bridge.
pub fn choose(saved: &NetLight, area: Option<&str>, lights: &[String]) -> Result<NetLight, String> {
    choose_with(saved, area, lights, tls::hue_roots())
}

fn choose_with(
    saved: &NetLight,
    area: Option<&str>,
    lights: &[String],
    roots: Arc<RootCertStore>,
) -> Result<NetLight, String> {
    let (bridge, mut setup) = connect(saved, roots, TIMEOUT)?;
    let host = saved.host.as_str();
    let world = World::read(&bridge).map_err(|e| bridge_error(host, &e))?;
    setup.area = match area {
        None => None,
        Some(id) => {
            let a = world
                .area(id)
                .ok_or("the bridge has no such entertainment area (read it again)")?;
            if a.channels.is_empty() || a.channels.len() > MAX_CHANNELS {
                return Err(format!(
                    "Candela streams to areas of 1 to {MAX_CHANNELS} channels; this one has {}",
                    a.channels.len()
                ));
            }
            Some(a)
        }
    };
    let in_area: Vec<&String> = match area {
        Some(id) => world
            .areas
            .iter()
            .find(|a| a.id == id)
            .map(|a| a.lights.iter().collect())
            .unwrap_or_default(),
        None => Vec::new(),
    };
    if lights.len() > MAX_LIGHTS {
        return Err(format!("at most {MAX_LIGHTS} lights outside the area"));
    }
    let mut lamps = Vec::new();
    for id in lights {
        if in_area.contains(&id) {
            return Err(
                "a light in the entertainment area streams with it: choose only lights outside it"
                    .into(),
            );
        }
        let lamp = world
            .lamp(id)
            .ok_or("one of the lights is gone or shows no colours (read the bridge again)")?;
        if !lamps.iter().any(|l: &HueLamp| l.id == lamp.id) {
            lamps.push(lamp);
        }
    }
    setup.lights = lamps;
    setup.check()?;
    Ok(NetLight {
        hue: Some(setup),
        ..saved.clone()
    })
}

/// The area's channels as dots where the area has them (seen from the front:
/// left to right, floor to ceiling, as Hyperion lays them out), and the other
/// lights in rows below.
fn model(name: &str, setup: &HueSetup) -> (Vec<ZoneInfo>, Drawing) {
    const W: f32 = 320.0;
    const AREA_H: f32 = 200.0;
    const ROW: f32 = 40.0;
    const PER_ROW: usize = 8;
    const MARGIN: f32 = 16.0;
    let area_h = if setup.area.is_some() { AREA_H } else { 0.0 };
    let rows = setup.lights.len().div_ceil(PER_ROW);
    let h = (area_h + rows as f32 * ROW).max(ROW);
    let mut b = ModelBuilder::generic("generic.hue", name, [W, h]);
    if let Some(area) = &setup.area {
        b.path(
            PathRole::Outline,
            1,
            svg::Path::new()
                .round_rect(2.0, 2.0, W - 4.0, AREA_H - 4.0, 8.0)
                .build(),
        );
        let leds = area
            .channels
            .iter()
            .map(|c| {
                let [x, _, z] = c.position;
                let (hx, vz) = (x / 2.0 + 0.5, -z / 2.0 + 0.5);
                LedSpec::dot(
                    MARGIN + hx * (W - 2.0 * MARGIN),
                    MARGIN + vz * (AREA_H - 2.0 * MARGIN),
                    18.0,
                )
            })
            .collect();
        b.zone(
            ZoneSpec::new(&area.name, [0.0, 0.0, W, AREA_H], leds)
                .names(area.channels.iter().map(|c| c.name.clone()).collect()),
        );
    }
    if !setup.lights.is_empty() {
        let step = (W - 2.0 * MARGIN) / PER_ROW as f32;
        let leds = (0..setup.lights.len())
            .map(|i| {
                let (row, col) = (i / PER_ROW, i % PER_ROW);
                LedSpec::dot(
                    MARGIN + (col as f32 + 0.5) * step,
                    area_h + (row as f32 + 0.5) * ROW,
                    18.0,
                )
            })
            .collect();
        b.zone(
            ZoneSpec::new("Lights", [0.0, area_h, W, rows as f32 * ROW], leds)
                .names(setup.lights.iter().map(|l| l.name.clone()).collect()),
        );
    }
    let m = b.build();
    (m.zones, m.drawing)
}

/// The colour command for a light outside the area (Hyperion's
/// `buildSetStateCommand` for CLIP v2): off for black, else its colour and
/// brightness, switching it on when it may be off.
fn command(gamut: Gamut, rgb: Rgb, on: Option<bool>) -> Value {
    let xy = color::to_xy(rgb, gamut);
    if xy.bri <= 0.0 {
        return json!({"on": {"on": false}});
    }
    let round = |v: f64, places: i32| {
        let f = 10f64.powi(places);
        (v * f).round() / f
    };
    let mut body = json!({
        "color": {"xy": {"x": round(xy.x, 4), "y": round(xy.y, 4)}},
        "dimming": {"brightness": round((xy.bri * 100.0).min(100.0), 2)},
    });
    if on != Some(true) {
        body["on"] = json!({"on": true});
    }
    body
}

struct SenderState {
    wanted: Vec<Rgb>,
    /// Every light was sent `wanted`.
    done: bool,
    stop: bool,
}

/// Sends the colours of the lights outside the area on a thread of its own: one
/// light at a time, when its colour changed or `again` passed since it was last sent
/// (a lamp that lost its power comes back in a colour of its own), `gap` apart, so
/// frames never wait for the bridge.
struct Sender {
    shared: Arc<(Mutex<SenderState>, Condvar)>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Sender {
    fn start(
        name: &str,
        bridge: Bridge,
        lamps: Vec<HueLamp>,
        gap: Duration,
        again: Duration,
    ) -> Sender {
        let shared = Arc::new((
            Mutex::new(SenderState {
                wanted: Vec::new(),
                done: true,
                stop: false,
            }),
            Condvar::new(),
        ));
        let s = Arc::clone(&shared);
        let what = name.to_string();
        let thread = std::thread::Builder::new()
            .name("hue-lights".into())
            .spawn(move || {
                let (lock, wake) = &*s;
                let mut shown: Vec<Option<Rgb>> = vec![None; lamps.len()];
                let mut on: Vec<Option<bool>> = vec![None; lamps.len()];
                let mut sent: Vec<Option<Instant>> = vec![None; lamps.len()];
                let mut next = 0usize;
                loop {
                    let wanted = {
                        let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
                        loop {
                            if st.stop {
                                return;
                            }
                            let changed = st.wanted.iter().zip(&shown).any(|(w, s)| Some(*w) != *s);
                            if changed {
                                break st.wanted.clone();
                            }
                            st.done = true;
                            wake.notify_all();
                            let oldest = sent.iter().flatten().min().map(Instant::elapsed);
                            if oldest.is_some_and(|t| t >= again) {
                                break st.wanted.clone();
                            }
                            let left = again.saturating_sub(oldest.unwrap_or_default());
                            st = wake
                                .wait_timeout(st, left)
                                .unwrap_or_else(|e| e.into_inner())
                                .0;
                        }
                    };
                    let n = wanted.len().min(lamps.len());
                    let changed = (0..n)
                        .map(|k| (next + k) % n)
                        .find(|&i| Some(wanted[i]) != shown[i]);
                    let old = || {
                        (0..n)
                            .filter(|&i| sent[i].is_some_and(|t| t.elapsed() >= again))
                            .min_by_key(|&i| sent[i])
                    };
                    let Some(i) = changed.or_else(old) else {
                        continue;
                    };
                    next = (i + 1) % n.max(1);
                    let body = command(lamps[i].gamut, wanted[i], on[i]);
                    let off = body.get("on") == Some(&json!({"on": false}));
                    let req = Request::SetLight {
                        id: lamps[i].id.clone(),
                        body,
                    };
                    let answer = bridge.send(&req);
                    sent[i] = Some(Instant::now());
                    match answer {
                        Ok(_) => {
                            shown[i] = Some(wanted[i]);
                            on[i] = Some(!off);
                        }
                        Err(e) => {
                            tracing::debug!("{what:?}: light {:?}: {e}", lamps[i].name);
                            // A command the bridge refused waits for the light's next
                            // colour; one that didn't arrive (or a busy bridge) is
                            // sent again.
                            if let HttpError::Status(code, _) = e
                                && !matches!(code, 429 | 500..)
                            {
                                shown[i] = Some(wanted[i]);
                            }
                        }
                    }
                    // The bridge's pace: new colours wait for it, only stopping
                    // cuts it short.
                    let until = Instant::now() + gap;
                    let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
                    while !st.stop {
                        let Some(left) = until.checked_duration_since(Instant::now()) else {
                            break;
                        };
                        st = wake
                            .wait_timeout(st, left)
                            .unwrap_or_else(|e| e.into_inner())
                            .0;
                    }
                }
            });
        if let Err(e) = &thread {
            tracing::warn!("{name:?}: cannot start the lights' sender: {e}");
        }
        Sender {
            shared,
            thread: thread.ok(),
        }
    }

    fn set(&self, colors: &[Rgb]) {
        let (lock, wake) = &*self.shared;
        let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
        if st.wanted != colors {
            st.wanted = colors.to_vec();
            st.done = false;
            wake.notify_all();
        }
    }

    /// Waits up to `within` until every light was sent the colours asked for last.
    fn flush(&self, within: Duration) {
        let (lock, wake) = &*self.shared;
        let st = lock.lock().unwrap_or_else(|e| e.into_inner());
        let _ = wake.wait_timeout_while(st, within, |st| !st.done && !st.stop);
    }

    fn stop(mut self) {
        {
            let (lock, wake) = &*self.shared;
            lock.lock().unwrap_or_else(|e| e.into_inner()).stop = true;
            wake.notify_all();
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// A Hue bridge: its entertainment area and the lights outside it.
pub struct Hue {
    light: NetLight,
    setup: HueSetup,
    info: DeviceInfo,
    zones: Vec<ZoneInfo>,
    drawing: Drawing,
    roots: Arc<RootCertStore>,
    stream_port: u16,
    check_every: Duration,
    handshake: Handshake,
    retry: Duration,
    gap: Duration,
    again: Duration,
    stream: Option<Stream>,
    sender: Option<Sender>,
    watch: Option<Watch>,
    /// Each chosen light's state when Candela first took it over, to give back;
    /// a light leaves the list once it has it back.
    before: Vec<(String, Value)>,
    /// The application id the bridge knows Candela by (the stream's owner).
    app: Option<String>,
    started: bool,
    refind: Refind,
    /// What changed since the settings had it before (another number of channels in
    /// the area), said once by the device opened afterwards.
    changed: Option<String>,
}

impl Hue {
    /// Opens the bridge as the settings have it: nothing is sent until it starts.
    pub fn open(light: &NetLight) -> Result<Self, String> {
        let setup = light
            .hue
            .clone()
            .ok_or("Candela has no key for this bridge yet: pair it on the Devices page")?;
        setup.check()?;
        light
            .token
            .as_deref()
            .ok_or("Candela has no key for this bridge yet: pair it on the Devices page")
            .and_then(|t| {
                clip::check_key(t).map_err(|_| "the saved key isn't valid: pair the bridge again")
            })?;
        if setup.area.is_none() && setup.lights.is_empty() {
            return Err(
                "choose an entertainment area or lights for this bridge on the Devices page".into(),
            );
        }
        let name = if light.name.is_empty() {
            "Hue Bridge".to_string()
        } else {
            light.name.clone()
        };
        let (zones, drawing) = model(&format!("Philips Hue ({name})"), &setup);
        Ok(Self {
            info: DeviceInfo {
                id: light.id.clone(),
                name,
                vendor: "Philips Hue".into(),
                kind: DeviceKind::Other,
                driver: "hue".into(),
                location: light.host.clone(),
                serial: Some(setup.bridge_id.clone()),
                firmware: light.firmware.clone(),
                product: None,
            },
            zones,
            drawing,
            roots: tls::hue_roots(),
            stream_port: stream::PORT,
            check_every: CHECK_EVERY,
            handshake: Handshake::HUE,
            retry: STREAM_RETRY,
            gap: REST_GAP,
            again: REST_AGAIN,
            refind: Refind::new(),
            stream: None,
            sender: None,
            watch: None,
            before: Vec::new(),
            app: None,
            started: false,
            setup,
            changed: crate::changed::take_note(&light.id),
            light: light.clone(),
        })
    }

    fn area_len(&self) -> usize {
        self.setup.area.as_ref().map_or(0, |a| a.channels.len())
    }

    fn io(&self, e: &HttpError) -> DeviceError {
        let why = bridge_error(&self.light.host, e);
        match e {
            HttpError::Status(401 | 403, _) => DeviceError::Protocol(why),
            e if tls::is_certificate_error(e) => DeviceError::Protocol(why),
            _ => DeviceError::Io(why),
        }
    }

    /// Starts or stops the area's stream, as often as Hyperion tries.
    fn set_stream(&self, bridge: &Bridge, area: &str, start: bool) -> Result<(), HttpError> {
        let mut last = Ok(());
        for attempt in 0..STREAM_TRIES {
            if attempt > 0 {
                std::thread::sleep(self.retry);
            }
            last = bridge
                .send(&Request::Stream {
                    area: area.to_string(),
                    start,
                })
                .map(drop);
            if last.is_ok() {
                break;
            }
        }
        last
    }

    /// Puts the lights back as Candela found them, at the bridge's pace, but those
    /// in `leave` (another app's stream has them). A light keeps its note until it
    /// has its state back; once the bridge stops answering, the rest wait for the
    /// next time.
    fn give_back(&mut self, bridge: &Bridge, leave: &[String]) {
        let mut kept = Vec::new();
        let mut sent = 0;
        let mut reachable = true;
        for (id, state) in std::mem::take(&mut self.before) {
            if !reachable || leave.contains(&id) {
                kept.push((id, state));
                continue;
            }
            if state.is_null() {
                continue;
            }
            if sent > 0 {
                std::thread::sleep(self.gap);
            }
            sent += 1;
            let req = Request::SetLight {
                id: id.clone(),
                body: state.clone(),
            };
            match bridge.send(&req) {
                Ok(_) => {}
                // Refused: sending it again wouldn't help.
                Err(e @ HttpError::Status(..)) => {
                    tracing::debug!("{:?}: giving back light {id}: {e}", self.info.name);
                }
                Err(e) => {
                    tracing::debug!("{:?}: giving back light {id}: {e}", self.info.name);
                    reachable = false;
                    kept.push((id, state));
                }
            }
        }
        self.before = kept;
    }
}

impl Hue {
    /// The chosen area got other channels in the Hue app: it is read again as Read
    /// it again does, and the settings, told, open it anew with them. Read it again
    /// by hand when that can't be (the area is gone, nobody listens).
    fn area_changed(&self, area: &HueArea) -> DeviceError {
        let name = &self.info.name;
        let by_hand = || {
            DeviceError::Protocol(format!(
                "{name:?}: the entertainment area {:?} changed in the Hue app: read it again",
                area.name
            ))
        };
        let Ok(fresh) = reread_with(&self.light, Arc::clone(&self.roots)) else {
            return by_hand();
        };
        let Some(now) = fresh.hue.as_ref().and_then(|h| h.area.as_ref()).filter(|a| a.id == area.id) else {
            return by_hand();
        };
        let note = format!(
            "The area has {} channels now, {} before.",
            now.channels.len(),
            area.channels.len()
        );
        crate::changed::leave_note(&fresh.id, note);
        if !crate::changed::tell(&fresh) {
            drop(crate::changed::take_note(&fresh.id));
            return by_hand();
        }
        tracing::info!("{name:?}: the area {:?} changed; read again", area.name);
        DeviceError::Io(format!(
            "{name:?}: the entertainment area {:?} changed in the Hue app; Candela takes it over",
            area.name
        ))
    }
}

impl Device for Hue {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }

    fn capabilities(&self) -> Capabilities {
        let mut caps = Capabilities::live(FPS);
        if self.setup.area.is_some() {
            caps = caps.with_keepalive(KEEPALIVE).with_note(
                "The entertainment area streams 25 frames a second; while Candela streams to it, the Hue app and other apps can't.",
            );
        }
        if !self.setup.lights.is_empty() {
            caps = caps.with_note(
                "Lights outside the entertainment area change one at a time, at most ten a second together (the bridge's limit).",
            );
        }
        if let Some(note) = &self.changed {
            caps = caps.with_note(note.clone());
        }
        caps.with_note(
            "Experimental: Philips Hue support hasn't been tried with a real bridge yet.",
        )
    }

    fn drawing(&self) -> Option<Drawing> {
        Some(self.drawing.clone())
    }

    fn start(&mut self) -> DeviceResult<()> {
        self.refind.starting(&mut self.light);
        let name = self.info.name.clone();
        let (bridge, _) = connect(&self.light, Arc::clone(&self.roots), TIMEOUT)
            .map_err(DeviceError::Protocol)?;
        let app = app_id(&bridge).map_err(|e| self.io(&e))?;
        self.app = Some(app.clone());
        let mut area_lights: Vec<String> = Vec::new();
        if let Some(area) = self.setup.area.clone() {
            let now = bridge
                .data(&Request::Area(area.id.clone()))
                .map_err(|e| match e {
                    HttpError::Status(404, _) => DeviceError::Protocol(format!(
                        "{name:?}: the entertainment area {:?} is gone: choose another",
                        area.name
                    )),
                    e => self.io(&e),
                })?;
            let now = now.first().and_then(clip::parse_area).ok_or_else(|| {
                DeviceError::Protocol(format!("{name:?} answered something unexpected"))
            })?;
            let ids: Vec<u8> = now.channels.iter().map(|c| c.id).collect();
            if area.channels.iter().any(|c| !ids.contains(&c.id))
                || ids.len() != area.channels.len()
            {
                return Err(self.area_changed(&area));
            }
            if now.active {
                if now.streamer.as_deref() != Some(app.as_str()) {
                    return Err(DeviceError::Io(format!(
                        "{name:?}: another app streams to {:?}; Candela takes it once that app lets go",
                        area.name
                    )));
                }
                // Candela's own stream, left from before: stop it and give the
                // lights back first, as Hyperion does.
                self.set_stream(&bridge, &area.id, false)
                    .map_err(|e| self.io(&e))?;
                self.give_back(&bridge, &[]);
            }
            area_lights = now.lights;
        }
        // Each light's state, once: a light Candela didn't give back yet (the
        // bridge was gone) shows Candela's colours, not its own.
        let lights: Vec<clip::LightInfo> = bridge
            .data(&Request::Lights)
            .map_err(|e| self.io(&e))?
            .iter()
            .filter_map(clip::parse_light)
            .collect();
        let chosen = area_lights
            .iter()
            .chain(self.setup.lights.iter().map(|l| &l.id));
        for id in chosen {
            if self.before.iter().any(|(noted, _)| noted == id) {
                continue;
            }
            if let Some(l) = lights.iter().find(|l| &l.id == id) {
                self.before.push((l.id.clone(), l.saved.clone()));
            }
        }
        if let Some(area) = &self.setup.area {
            self.set_stream(&bridge, &area.id, true)
                .map_err(|e| self.io(&e))?;
            let key =
                clip::check_client_key(&self.setup.client_key).map_err(DeviceError::Protocol)?;
            let opened = crate::wled::resolve(&self.light.host, self.stream_port).and_then(|to| {
                Stream::open(
                    to,
                    &app,
                    &key,
                    &area.id,
                    area.channels.iter().map(|c| c.id).collect(),
                    self.handshake,
                )
            });
            match opened {
                Ok(s) => self.stream = Some(s),
                Err(why) => {
                    let _ = self.set_stream(&bridge, &area.id, false);
                    return Err(DeviceError::Io(format!("{name:?}: {why}")));
                }
            }
            if self.setup.diyhue {
                // diyHue doesn't switch the area's lights on when a stream starts.
                for (i, id) in area_lights.iter().enumerate() {
                    if i > 0 {
                        std::thread::sleep(self.gap);
                    }
                    let on = Request::SetLight {
                        id: id.clone(),
                        body: json!({"on": {"on": true}}),
                    };
                    let _ = bridge.send(&on);
                }
            }
        }
        if !self.setup.lights.is_empty() {
            self.sender = Some(Sender::start(
                &self.light.id,
                bridge.clone(),
                self.setup.lights.clone(),
                self.gap,
                self.again,
            ));
        }
        let check = bridge.clone();
        let area = self.setup.area.as_ref().map(|a| a.id.clone());
        let first = self.setup.lights.first().map(|l| l.id.clone());
        self.watch = Some(Watch::start(&self.light.id, self.check_every, move || {
            if let Some(area) = &area {
                let now = check
                    .data(&Request::Area(area.clone()))
                    .map_err(|e| format!("{name:?} {e}"))?;
                let ours = now
                    .first()
                    .and_then(clip::parse_area)
                    .is_some_and(|a| a.active && a.streamer.as_deref() == Some(app.as_str()));
                if ours {
                    Ok(())
                } else {
                    Err(format!(
                        "{name:?}: the entertainment area's stream ended (the Hue app or another app took it)"
                    ))
                }
            } else if let Some(first) = &first {
                check
                    .send(&Request::Light(first.clone()))
                    .map(drop)
                    .map_err(|e| format!("{name:?} {e}"))
            } else {
                Ok(())
            }
        }));
        self.started = true;
        self.refind.started();
        Ok(())
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        if let Some(why) = self.watch.as_ref().and_then(Watch::gone) {
            tracing::info!("{why}");
            return Err(DeviceError::Disconnected);
        }
        let n = self.area_len().min(colors.len());
        if let Some(s) = &mut self.stream {
            if let Err(why) = s.poll() {
                tracing::info!("{:?}: {why}", self.info.name);
                return Err(DeviceError::Disconnected);
            }
            if let Err(why) = s.send(&colors[..n]) {
                tracing::trace!("{:?}: a frame didn't go out: {why}", self.info.name);
            }
        }
        if let Some(sender) = &self.sender {
            sender.set(&colors[n..]);
        }
        Ok(())
    }

    fn keepalive(&mut self) -> DeviceResult<()> {
        if let Some(why) = self.watch.as_ref().and_then(Watch::gone) {
            tracing::info!("{why}");
            return Err(DeviceError::Disconnected);
        }
        if let Some(s) = &mut self.stream {
            if let Err(why) = s.poll() {
                tracing::info!("{:?}: {why}", self.info.name);
                return Err(DeviceError::Disconnected);
            }
            let _ = s.send_last();
        }
        Ok(())
    }

    fn sleep_lighting(&self) -> candela_core::SleepLighting {
        // The area's lights go back to their own state when the stream ends; a light
        // outside it keeps the state it was sent.
        match (&self.setup.area, self.setup.lights.is_empty()) {
            (_, true) => candela_core::SleepLighting::none(candela_core::sleep::NOTE_FALLS_BACK),
            (Some(_), false) => candela_core::SleepLighting::off_and_dim().with_note(NOTE_SLEEP),
            (None, false) => candela_core::SleepLighting::off_and_dim(),
        }
    }

    fn show_sleep(&mut self, show: &SleepShow<'_>) -> DeviceResult<()> {
        candela_core::sleep::show_as_frames(self, show)?;
        // The service may end right after: the changes go out now.
        if let Some(s) = &self.sender {
            s.flush(TIMEOUT);
        }
        Ok(())
    }

    fn stop(&mut self) -> DeviceResult<()> {
        self.watch = None;
        if let Some(s) = self.sender.take() {
            s.stop();
        }
        if let Some(s) = self.stream.take() {
            s.close();
        }
        if !std::mem::take(&mut self.started) {
            return Ok(());
        }
        let Ok((bridge, _)) = connect(&self.light, Arc::clone(&self.roots), STOP_TIMEOUT) else {
            return Ok(());
        };
        let mut leave = Vec::new();
        if let Some(area) = self.setup.area.clone() {
            // Only Candela's own stream is stopped: another app may have taken
            // the area, and then its lights are that app's.
            match bridge.data(&Request::Area(area.id.clone())) {
                Ok(now) => match now.first().and_then(clip::parse_area) {
                    Some(a) if a.active && a.streamer.is_some() && a.streamer == self.app => {
                        if let Err(e) = self.set_stream(&bridge, &area.id, false) {
                            tracing::debug!("{:?}: stopping the stream: {e}", self.info.name);
                        }
                    }
                    Some(a) if a.active => leave = a.lights,
                    _ => {}
                },
                // Gone from the bridge: nothing to stop.
                Err(HttpError::Status(..)) => {}
                // Unreachable: the lights' states wait for the next time.
                Err(e) => {
                    tracing::debug!("{:?}: {e}", self.info.name);
                    return Ok(());
                }
            }
        }
        self.give_back(&bridge, &leave);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::{HttpFake, Request as Seen};
    use std::sync::atomic::{AtomicBool, Ordering};
    use stream::tests::{DtlsFake, QUICK};
    use tls::tests::{TestCert, TestRoot, self_signed};

    const BRIDGE_ID: &str = "001788FFFE23BFC2";
    /// A diyHue bridge on a Raspberry Pi: its id comes from the Pi's address.
    const DIY_ID: &str = "B827EBFFFE123456";
    const APP_ID: &str = "8f0e3e1c-5e2a-4d36-9c41-2a7b3a1d0e55";
    const KEY: &str = "83b7780291a6ceffbe0bd049104df";
    const CLIENT_KEY: &str = "33DDC3E64D3C5F1B5C4CB2D1A4A2D4E3";
    const AREA: &str = "1a8d99cc-967b-44f2-9202-43f976c0fa6b";
    const STRIP: &str = "3f4ac4e9-d67a-4dbd-8a16-5ea7e373f281";
    const LAMP: &str = "3f4ac4e9-d67a-4dbd-8a16-5ea7e373f282";
    const DESK: &str = "3f4ac4e9-d67a-4dbd-8a16-5ea7e373f283";
    const HALL: &str = "3f4ac4e9-d67a-4dbd-8a16-5ea7e373f284";

    fn lights_json() -> Value {
        json!({"errors": [], "data": [
            {"id": STRIP, "owner": {"rid": "5d0b1a2c-0000-4000-8000-00000000000a", "rtype": "device"}, "metadata": {"name": "Gradient strip"},
             "on": {"on": true}, "dimming": {"brightness": 80.0}, "color": {"xy": {"x": 0.3, "y": 0.3}, "gamut_type": "C"},
             "gradient": {"points": [{"color": {"xy": {"x": 0.2, "y": 0.3}}}], "mode": "interpolated_palette", "pixel_count": 7}},
            {"id": LAMP, "owner": {"rid": "5d0b1a2c-0000-4000-8000-00000000000b", "rtype": "device"}, "metadata": {"name": "Lamp"},
             "on": {"on": false}, "dimming": {"brightness": 20.0}, "color": {"xy": {"x": 0.5, "y": 0.4}, "gamut_type": "C"}},
            {"id": DESK, "owner": {"rid": "5d0b1a2c-0000-4000-8000-00000000000c", "rtype": "device"}, "metadata": {"name": "Desk lamp"},
             "on": {"on": true}, "dimming": {"brightness": 100.0}, "color": {"xy": {"x": 0.45, "y": 0.41}, "gamut_type": "B"}},
            {"id": HALL, "owner": {"rid": "5d0b1a2c-0000-4000-8000-00000000000d", "rtype": "device"}, "metadata": {"name": "Hall"},
             "on": {"on": true}, "dimming": {"brightness": 50.0}}
        ]})
    }

    fn services_json() -> Value {
        json!({"errors": [], "data": [
            {"id": "0b2f4a1c-1111-4c3e-9f00-000000000001", "owner": {"rid": "5d0b1a2c-0000-4000-8000-00000000000a", "rtype": "device"},
             "segments": {"max_segments": 7, "segments": [{"start": 0, "length": 2}, {"start": 2, "length": 2}, {"start": 4, "length": 3}]}},
            {"id": "0b2f4a1c-2222-4c3e-9f00-000000000002", "owner": {"rid": "5d0b1a2c-0000-4000-8000-00000000000b", "rtype": "device"},
             "segments": {"max_segments": 1, "segments": [{"start": 0, "length": 1}]}}
        ]})
    }

    /// The area as `clip`'s tests have it (a gradient strip in three segments and
    /// a lamp), streamed to by `streamer` when it is set.
    /// `shrunk`: a light was taken out of the area in the Hue app (its last channel).
    fn area_json_of(streamer: Option<&str>, shrunk: bool) -> Value {
        let mut a = clip::tests::area_json();
        if shrunk {
            a["channels"].as_array_mut().unwrap().pop();
        }
        if let Some(s) = streamer {
            a["status"] = "active".into();
            a["active_streamer"] = json!({"rid": s, "rtype": "auth_v1"});
        }
        a
    }

    struct FakeBridge {
        http: HttpFake,
        dtls: DtlsFake,
        /// Who streams to the area.
        streamer: Arc<Mutex<Option<String>>>,
        up: Arc<AtomicBool>,
        /// The area lost a channel in the Hue app.
        shrunk: Arc<AtomicBool>,
        roots: Arc<RootCertStore>,
    }

    fn tls_config(cert: &TestCert) -> Arc<rustls::ServerConfig> {
        Arc::new(
            rustls::ServerConfig::builder_with_provider(Arc::new(tls::crypto()))
                .with_safe_default_protocol_versions()
                .unwrap()
                .with_no_client_auth()
                .with_single_cert(vec![cert.der.clone()], cert.key())
                .unwrap(),
        )
    }

    /// A bridge on 127.0.0.1 with the certificate `cert` that says it is bridge
    /// `id`: HTTPS, and its stream port with the client key.
    fn fake_bridge(
        cert: &TestCert,
        roots: Arc<RootCertStore>,
        id: &str,
        name: &str,
        button: bool,
    ) -> FakeBridge {
        let streamer: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
        let up = Arc::new(AtomicBool::new(true));
        let shrunk = Arc::new(AtomicBool::new(false));
        let (s2, up2, shrunk2) = (Arc::clone(&streamer), Arc::clone(&up), Arc::clone(&shrunk));
        let (id, name) = (id.to_string(), name.to_string());
        let http = HttpFake::start_tls(
            tls_config(cert),
            vec![("hue-application-id".into(), APP_ID.into())],
            move |req| {
                if !up2.load(Ordering::SeqCst) {
                    return (503, String::new());
                }
                let keyed = req.header("hue-application-key") == Some(KEY);
                let path = req.path.as_str();
                match (req.method.as_str(), path) {
                    ("GET", "/api/config") => (200, json!({"name": name, "bridgeid": id, "modelid": "BSB002", "swversion": "1967054020", "apiversion": "1.67.0"}).to_string()),
                    ("POST", "/api") if button => (200, json!([{"success": {"username": KEY, "clientkey": CLIENT_KEY}}]).to_string()),
                    ("POST", "/api") => (200, json!([{"error": {"type": 101, "address": "", "description": "link button not pressed"}}]).to_string()),
                    _ if !keyed => (403, json!({"errors": [{"description": "unauthorized user"}]}).to_string()),
                    ("GET", "/auth/v1") => (200, String::new()),
                    ("GET", "/clip/v2/resource/entertainment_configuration") => {
                        let a = area_json_of(s2.lock().unwrap().as_deref(), shrunk2.load(Ordering::SeqCst));
                        (200, json!({"errors": [], "data": [a]}).to_string())
                    }
                    ("GET", p) if p == format!("/clip/v2/resource/entertainment_configuration/{AREA}") => {
                        let a = area_json_of(s2.lock().unwrap().as_deref(), shrunk2.load(Ordering::SeqCst));
                        (200, json!({"errors": [], "data": [a]}).to_string())
                    }
                    ("PUT", p) if p == format!("/clip/v2/resource/entertainment_configuration/{AREA}") => {
                        let start = req.body.contains("start");
                        *s2.lock().unwrap() = start.then(|| APP_ID.to_string());
                        (200, json!({"errors": [], "data": [{"rid": AREA, "rtype": "entertainment_configuration"}]}).to_string())
                    }
                    ("GET", "/clip/v2/resource/entertainment") => (200, services_json().to_string()),
                    ("GET", "/clip/v2/resource/light") => (200, lights_json().to_string()),
                    ("GET", p) if p.starts_with("/clip/v2/resource/light/") => (200, json!({"errors": [], "data": []}).to_string()),
                    ("PUT", p) if p.starts_with("/clip/v2/resource/light/") => (200, json!({"errors": [], "data": []}).to_string()),
                    _ => (404, String::new()),
                }
            },
        );
        let psk = tls::from_hex::<16>(CLIENT_KEY).unwrap().to_vec();
        FakeBridge {
            http,
            dtls: DtlsFake::start(psk),
            streamer,
            up,
            shrunk,
            roots,
        }
    }

    fn signed_bridge(button: bool) -> FakeBridge {
        let root = TestRoot::new("Test Hue root");
        let cert = root.sign(&BRIDGE_ID.to_ascii_lowercase());
        fake_bridge(&cert, root.store(), BRIDGE_ID, "Hue Bridge", button)
    }

    fn paired(fake: &FakeBridge) -> NetLight {
        pair_with("127.0.0.1", fake.http.port(), Arc::clone(&fake.roots)).unwrap()
    }

    fn device(fake: &FakeBridge, light: &NetLight) -> Hue {
        let mut dev = Hue::open(light).unwrap();
        dev.roots = Arc::clone(&fake.roots);
        dev.stream_port = fake.dtls.addr.port();
        dev.check_every = Duration::from_millis(40);
        dev.handshake = QUICK;
        dev.retry = Duration::from_millis(10);
        dev.gap = Duration::from_millis(30);
        dev
    }

    /// Every request the fake bridge got passes the allow-list.
    fn all_allowed(log: &[Seen]) {
        for r in log {
            let body: Option<Value> =
                (!r.body.is_empty()).then(|| serde_json::from_str(&r.body).unwrap());
            assert!(
                clip::allowed(&r.method, &r.path, body.as_ref()).is_ok(),
                "{} {} {}",
                r.method,
                r.path,
                r.body
            );
        }
    }

    #[test]
    fn pairing_needs_the_button_and_then_trusts_only_that_bridge() {
        let refusing = signed_bridge(false);
        let err = pair_with(
            "127.0.0.1",
            refusing.http.port(),
            Arc::clone(&refusing.roots),
        )
        .unwrap_err();
        assert!(err.contains("link button"), "{err}");
        let fake = signed_bridge(true);
        let light = paired(&fake);
        assert_eq!(light.id, "hue:001788fffe23bfc2");
        assert_eq!(light.kind, NetKind::Hue);
        assert_eq!(light.token.as_deref(), Some(KEY));
        assert_eq!(light.port, Some(fake.http.port()));
        assert_eq!(light.model, "BSB002");
        let setup = light.hue.clone().unwrap();
        assert_eq!(setup.client_key, CLIENT_KEY);
        assert_eq!(setup.trust, Trust::Signify);
        assert!(light.check().is_ok());
        let pairing = fake.http.requests();
        assert_eq!(pairing.len(), 2);
        assert_eq!(pairing[1].method, "POST");
        let body: Value = serde_json::from_str(&pairing[1].body).unwrap();
        assert_eq!(body["generateclientkey"], true);
        assert!(body["devicetype"].as_str().unwrap().starts_with("candela#"));
        // Nothing is chosen yet, so it doesn't open.
        assert!(Hue::open(&light).err().unwrap().contains("choose"));
        // Another bridge at the same address and port, signed but for another id.
        let root = TestRoot::new("Other root");
        let other = fake_bridge(
            &root.sign("001788fffe000001"),
            root.store(),
            BRIDGE_ID,
            "Hue Bridge",
            true,
        );
        let moved = NetLight {
            port: Some(other.http.port()),
            ..light
        };
        let err = reread_with(&moved, Arc::clone(&other.roots)).unwrap_err();
        assert!(err.contains("certificate"), "{err}");
        // Not a single request reached it but the refused handshake.
        assert_eq!(other.http.count("GET", "/api/config"), 0);
        all_allowed(&fake.http.requests());
    }

    #[test]
    fn a_bridge_signify_didnt_sign_is_pinned_unless_it_is_philips() {
        let root = TestRoot::new("Test Hue root");
        let fake = fake_bridge(
            &self_signed("diyhue"),
            root.store(),
            BRIDGE_ID,
            "DiyHue Bridge",
            true,
        );
        // It says it is bridge 001788…, a Philips id: refused.
        let err = pair_with("127.0.0.1", fake.http.port(), Arc::clone(&fake.roots)).unwrap_err();
        assert!(err.contains("Signify"), "{err}");
        assert_eq!(fake.http.count("POST", "/api"), 0);
    }

    #[test]
    fn a_diyhue_bridge_is_pinned_and_its_area_switched_on() {
        let root = TestRoot::new("Test Hue root");
        let fake = fake_bridge(
            &self_signed("diyhue"),
            root.store(),
            DIY_ID,
            "DiyHue Bridge",
            true,
        );
        let light = paired(&fake);
        let setup = light.hue.clone().unwrap();
        assert!(setup.diyhue);
        assert!(matches!(setup.trust, Trust::Pinned(_)));
        let light = choose_with(
            &light,
            Some(AREA),
            &[DESK.to_string()],
            Arc::clone(&fake.roots),
        )
        .unwrap();
        let mut dev = device(&fake, &light);
        let before = fake.http.requests().len();
        dev.start().unwrap();
        // diyHue's area lights are switched on after the start; the desk lamp,
        // outside the area, isn't.
        let on: Vec<String> = fake
            .http
            .requests()
            .into_iter()
            .skip(before)
            .filter(|r| {
                r.method == "PUT"
                    && serde_json::from_str::<Value>(&r.body).ok()
                        == Some(json!({"on": {"on": true}}))
            })
            .map(|r| r.path)
            .collect();
        assert_eq!(
            on,
            [
                format!("/clip/v2/resource/light/{STRIP}"),
                format!("/clip/v2/resource/light/{LAMP}")
            ]
        );
        dev.stop().unwrap();
        // Another certificate at the bridge's address isn't the one pinned.
        let other = fake_bridge(
            &self_signed("diyhue"),
            root.store(),
            DIY_ID,
            "DiyHue Bridge",
            true,
        );
        let moved = NetLight {
            port: Some(other.http.port()),
            ..light
        };
        let err = reread_with(&moved, Arc::clone(&other.roots)).unwrap_err();
        assert!(err.contains("certificate"), "{err}");
        assert!(other.http.requests().is_empty());
        all_allowed(&fake.http.requests());
    }

    #[test]
    fn choosing_reads_the_areas_and_names_the_channels() {
        let fake = signed_bridge(true);
        let light = paired(&fake);
        let c = choices_with(&light, Arc::clone(&fake.roots)).unwrap();
        assert_eq!(c.areas.len(), 1);
        assert_eq!(c.areas[0].name, "TV area");
        assert_eq!(c.areas[0].channels, 4);
        assert_eq!(c.areas[0].lights, vec!["Gradient strip", "Lamp"]);
        assert!(!c.areas[0].busy);
        assert_eq!(c.lights.len(), 4);
        assert!(!c.lights.iter().find(|l| l.id == HALL).unwrap().color);
        assert_eq!(
            c.lights.iter().find(|l| l.id == STRIP).unwrap().areas,
            vec![AREA]
        );
        let chosen = choose_with(
            &light,
            Some(AREA),
            &[DESK.to_string()],
            Arc::clone(&fake.roots),
        )
        .unwrap();
        let setup = chosen.hue.clone().unwrap();
        let area = setup.area.clone().unwrap();
        let names: Vec<&str> = area.channels.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "Gradient strip 1",
                "Gradient strip 2",
                "Gradient strip 3",
                "Lamp"
            ]
        );
        assert_eq!(
            setup.lights,
            vec![HueLamp {
                id: DESK.into(),
                name: "Desk lamp".into(),
                gamut: Gamut::B
            }]
        );
        assert!(chosen.check().is_ok());
        // Lights in the area, white lights and unknown ones can't be chosen.
        assert!(
            choose_with(
                &light,
                Some(AREA),
                &[STRIP.to_string()],
                Arc::clone(&fake.roots)
            )
            .is_err()
        );
        assert!(choose_with(&light, None, &[HALL.to_string()], Arc::clone(&fake.roots)).is_err());
        assert!(
            choose_with(
                &light,
                Some("1a8d99cc-967b-44f2-9202-000000000000"),
                &[],
                Arc::clone(&fake.roots)
            )
            .is_err()
        );
        // Without the area, its lights are free to colour.
        assert!(choose_with(&light, None, &[STRIP.to_string()], Arc::clone(&fake.roots)).is_ok());
        // Reading again keeps the choice.
        let again = reread_with(&chosen, Arc::clone(&fake.roots)).unwrap();
        assert_eq!(again.hue, chosen.hue);
        // Choosing only reads the bridge.
        assert!(fake.http.requests().iter().all(|r| r.method != "PUT"));
        all_allowed(&fake.http.requests());
    }

    #[test]
    fn the_drawing_has_the_area_and_the_lights() {
        let setup = HueSetup {
            client_key: CLIENT_KEY.into(),
            bridge_id: BRIDGE_ID.into(),
            trust: Trust::Signify,
            diyhue: false,
            area: Some(HueArea {
                id: AREA.into(),
                name: "TV area".into(),
                channels: vec![
                    HueChannel {
                        id: 0,
                        position: [-1.0, 0.0, 1.0],
                        name: "Left".into(),
                    },
                    HueChannel {
                        id: 1,
                        position: [1.0, 0.0, -1.0],
                        name: "Right".into(),
                    },
                ],
            }),
            lights: (0..9)
                .map(|i| HueLamp {
                    id: DESK.into(),
                    name: format!("L{i}"),
                    gamut: Gamut::C,
                })
                .collect(),
        };
        let (zones, drawing) = model("Philips Hue", &setup);
        assert_eq!(zones.len(), 2);
        assert_eq!(zones[0].led_count, 2);
        assert_eq!(zones[1].led_count, 9);
        assert_eq!(zones[0].led_names[1], "Right");
        // Left and up, then right and down.
        let [a, b] = [&drawing.leds[0], &drawing.leds[1]];
        assert!(a.x < b.x && a.y < b.y);
        // Nine lights take two rows.
        assert!(drawing.size_mm[1] >= 200.0 + 2.0 * 40.0 - 0.5);
    }

    #[test]
    fn static_colours_turn_off_on_black_and_on_when_needed() {
        assert_eq!(
            command(Gamut::C, Rgb::BLACK, Some(true)),
            json!({"on": {"on": false}})
        );
        let red = command(Gamut::C, Rgb::new(255, 0, 0), None);
        assert_eq!(red["on"], json!({"on": true}));
        assert_eq!(red["dimming"]["brightness"], 100.0);
        assert!(clip::light_body_allowed(&red));
        let again = command(Gamut::C, Rgb::new(255, 0, 0), Some(true));
        assert!(again.get("on").is_none());
        assert!(clip::light_body_allowed(&again));
    }

    fn chosen(fake: &FakeBridge) -> NetLight {
        let light = paired(fake);
        choose_with(
            &light,
            Some(AREA),
            &[DESK.to_string()],
            Arc::clone(&fake.roots),
        )
        .unwrap()
    }

    #[test]
    fn streaming_starts_the_area_and_gives_everything_back() {
        let fake = signed_bridge(true);
        let light = chosen(&fake);
        let mut dev = device(&fake, &light);
        assert_eq!(dev.total_leds(), 5);
        assert!(dev.capabilities().keepalive_ms.is_some());
        let before = fake.http.requests().len();
        dev.start().unwrap();
        assert_eq!(fake.streamer.lock().unwrap().as_deref(), Some(APP_ID));
        assert_eq!(fake.dtls.identities.lock().unwrap()[0], APP_ID.as_bytes());
        let colors = [
            Rgb::new(255, 0, 0),
            Rgb::new(0, 255, 0),
            Rgb::new(0, 0, 255),
            Rgb::WHITE,
            Rgb::new(10, 20, 30),
        ];
        dev.write_frame(&colors).unwrap();
        let frames = fake.dtls.wait_frames(1);
        assert_eq!(
            frames[0],
            stream::frame(
                AREA,
                &[
                    (0, colors[0]),
                    (1, colors[1]),
                    (2, colors[2]),
                    (3, colors[3])
                ]
            )
        );
        // The desk lamp gets its colour over CLIP v2.
        let desk = format!("/clip/v2/resource/light/{DESK}");
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        while fake.http.count("PUT", &desk) == 0 && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(fake.http.count("PUT", &desk), 1);
        // The same colours again send nothing more over CLIP v2; the keepalive
        // sends the last frame again.
        dev.write_frame(&colors).unwrap();
        dev.keepalive().unwrap();
        assert!(fake.dtls.wait_frames(3).len() >= 3);
        dev.stop().unwrap();
        assert!(fake.dtls.wait_closed());
        assert_eq!(*fake.streamer.lock().unwrap(), None);
        let log: Vec<Seen> = fake.http.requests().into_iter().skip(before).collect();
        all_allowed(&log);
        let puts: Vec<(String, Value)> = log
            .iter()
            .filter(|r| r.method == "PUT")
            .map(|r| (r.path.clone(), serde_json::from_str(&r.body).unwrap()))
            .collect();
        let area = format!("/clip/v2/resource/entertainment_configuration/{AREA}");
        assert_eq!(puts[0], (area.clone(), json!({"action": "start"})));
        assert_eq!(puts[1].0, desk);
        let stop = puts
            .iter()
            .position(|p| p == &(area.clone(), json!({"action": "stop"})))
            .unwrap();
        // Then every light back as it was: the strip with its gradient, the lamp
        // off, the desk lamp.
        let back: Vec<&(String, Value)> = puts[stop + 1..].iter().collect();
        assert_eq!(back.len(), 3, "{back:?}");
        assert_eq!(back[0].1["gradient"]["points"][0]["color"]["xy"]["x"], 0.2);
        assert_eq!(
            back[1].1,
            json!({"on": {"on": false}, "color": {"xy": {"x": 0.5, "y": 0.4}}})
        );
        assert_eq!(back[2].0, desk);
        assert_eq!(back[2].1["dimming"]["brightness"], 100.0);
        // Nothing else was ever written.
        assert!(log.iter().all(|r| r.method == "GET" || r.method == "PUT"));
    }

    #[test]
    fn an_area_that_changed_in_the_hue_app_is_taken_over_with_a_note() {
        static TOLD: Mutex<Vec<NetLight>> = Mutex::new(Vec::new());
        let fake = signed_bridge(true);
        let light = chosen(&fake);
        fake.shrunk.store(true, Ordering::SeqCst);
        // Nobody listens yet (only this test listens): read it again by hand.
        let mut dev = device(&fake, &light);
        let err = dev.start().unwrap_err().to_string();
        assert!(err.contains("read it again"), "{err}");
        let told = |id: &str| TOLD.lock().unwrap().iter().filter(|l| l.id == id).cloned().collect::<Vec<_>>();
        crate::changed::when_changed(|l| TOLD.lock().unwrap().push(l.clone()));
        let err = dev.start().unwrap_err().to_string();
        assert!(err.contains("takes it over"), "{err}");
        let fresh = told(&light.id);
        assert_eq!(fresh.len(), 1);
        let area = fresh[0].hue.as_ref().unwrap().area.as_ref().unwrap();
        assert_eq!(area.id, AREA);
        assert_eq!(area.channels.len(), 3);
        assert_eq!(fresh[0].hue.as_ref().unwrap().client_key, light.hue.as_ref().unwrap().client_key);
        // Opened from what the settings keep now: it says so once, and starts.
        let mut again = device(&fake, &fresh[0]);
        let notes = again.capabilities().notes;
        assert!(notes.iter().any(|n| n == "The area has 3 channels now, 4 before."), "{notes:?}");
        assert!(!device(&fake, &fresh[0]).capabilities().notes.iter().any(|n| n.contains("channels now")));
        again.start().unwrap();
        again.stop().unwrap();
        dev.stop().unwrap();
    }

    #[test]
    fn an_area_another_app_streams_to_is_left_alone() {
        let fake = signed_bridge(true);
        let light = chosen(&fake);
        *fake.streamer.lock().unwrap() = Some("0000aaaa-bbbb-cccc-dddd-eeeeffff0000".into());
        let mut dev = device(&fake, &light);
        let before = fake.http.requests().len();
        let err = dev.start().unwrap_err().to_string();
        assert!(err.contains("another app"), "{err}");
        dev.stop().unwrap();
        let log: Vec<Seen> = fake.http.requests().into_iter().skip(before).collect();
        assert!(log.iter().all(|r| r.method == "GET"), "{log:?}");
        assert!(fake.dtls.frames.lock().unwrap().is_empty());
    }

    #[test]
    fn a_stream_someone_else_took_or_a_bridge_gone_ends_the_session() {
        let fake = signed_bridge(true);
        let light = chosen(&fake);
        let mut dev = device(&fake, &light);
        dev.start().unwrap();
        // The Hue app took the area.
        *fake.streamer.lock().unwrap() = Some("0000aaaa-bbbb-cccc-dddd-eeeeffff0000".into());
        let colors = [Rgb::BLACK; 5];
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        while dev.write_frame(&colors).is_ok() && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(matches!(
            dev.write_frame(&colors),
            Err(DeviceError::Disconnected)
        ));
        let before = fake.http.requests().len();
        dev.stop().unwrap();
        // The other app's stream isn't stopped, nor the area's lights touched: only
        // the desk lamp, outside the area, gets its state back.
        let puts: Vec<String> = fake
            .http
            .requests()
            .into_iter()
            .skip(before)
            .filter(|r| r.method == "PUT")
            .map(|r| r.path)
            .collect();
        assert_eq!(puts, [format!("/clip/v2/resource/light/{DESK}")]);
        // The bridge gone: starting fails, and comes back with it.
        *fake.streamer.lock().unwrap() = None;
        fake.up.store(false, Ordering::SeqCst);
        assert!(dev.start().is_err());
        fake.up.store(true, Ordering::SeqCst);
        dev.start().unwrap();
        dev.stop().unwrap();
        all_allowed(&fake.http.requests());
    }

    #[test]
    fn a_light_outside_the_area_gets_its_colour_again_and_keeps_one_for_the_sleep() {
        let fake = signed_bridge(true);
        let light = choose_with(
            &paired(&fake),
            None,
            &[STRIP.to_string(), DESK.to_string()],
            Arc::clone(&fake.roots),
        )
        .unwrap();
        let mut dev = device(&fake, &light);
        dev.gap = Duration::from_millis(5);
        dev.again = Duration::from_millis(300);
        dev.start().unwrap();
        let puts = |id: &str| {
            fake.http
                .count("PUT", &format!("/clip/v2/resource/light/{id}"))
        };
        dev.write_frame(&[Rgb::WHITE, Rgb::new(9, 90, 9)]).unwrap();
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!((puts(STRIP), puts(DESK)), (1, 1));
        // A still scene: each again, no more often than it should.
        std::thread::sleep(Duration::from_millis(500));
        assert!((2..=3).contains(&puts(STRIP)), "{}", puts(STRIP));
        assert!((2..=3).contains(&puts(DESK)), "{}", puts(DESK));
        // Off for the sleep has gone out when `show_sleep` returns.
        assert!(dev.sleep_lighting().off_and_dim);
        dev.show_sleep(&SleepShow::Off).unwrap();
        let log = fake.http.requests();
        for id in [STRIP, DESK] {
            let last = log
                .iter()
                .rfind(|r| r.method == "PUT" && r.path.ends_with(id))
                .unwrap();
            assert_eq!(
                serde_json::from_str::<Value>(&last.body).unwrap(),
                json!({"on": {"on": false}})
            );
        }
        dev.stop().unwrap();
        all_allowed(&fake.http.requests());
    }

    #[test]
    fn an_area_alone_offers_nothing_for_the_sleep() {
        let fake = signed_bridge(true);
        let mut light = chosen(&fake);
        assert_eq!(
            device(&fake, &light).sleep_lighting().note.as_deref(),
            Some(NOTE_SLEEP)
        );
        light.hue.as_mut().unwrap().lights.clear();
        assert!(!device(&fake, &light).sleep_lighting().any());
    }

    #[test]
    fn lights_outside_the_area_are_paced() {
        let fake = signed_bridge(true);
        let light = paired(&fake);
        let light = choose_with(
            &light,
            None,
            &[STRIP.to_string(), DESK.to_string()],
            Arc::clone(&fake.roots),
        )
        .unwrap();
        let mut dev = device(&fake, &light);
        assert!(dev.capabilities().keepalive_ms.is_none());
        dev.gap = Duration::from_millis(80);
        dev.start().unwrap();
        let started = std::time::Instant::now();
        for i in 0..20u8 {
            dev.write_frame(&[Rgb::new(i * 10, 0, 0), Rgb::new(0, i * 10, 0)])
                .unwrap();
            std::thread::sleep(Duration::from_millis(5));
        }
        std::thread::sleep(Duration::from_millis(200));
        let elapsed = started.elapsed();
        dev.stop().unwrap();
        let puts = fake
            .http
            .requests()
            .iter()
            .filter(|r| r.method == "PUT")
            .count();
        // At most one request per gap while the colours changed, then the two
        // lights given back.
        let most = (elapsed.as_millis() / 80) as usize + 1 + 2;
        assert!(puts <= most, "{puts} > {most}");
        assert!(puts >= 3);
        // No stream for lights without an area.
        assert!(fake.dtls.identities.lock().unwrap().is_empty());
        all_allowed(&fake.http.requests());
    }
}
