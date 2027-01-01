//! Nanoleaf panels (Light Panels, Canvas, Shapes, Elements, Lines, Skylight)
//! through their OpenAPI. A token comes from `POST /api/v1/new` while the user
//! holds the controller's power button; the layout (every panel's centre, turn
//! and shape) from `GET /api/v1/<token>/`. Colours stream over UDP in "External
//! Control" mode, version 2: 8 bytes per panel, at most 10 frames a second, which
//! Nanoleaf asks for. When Candela lets go it selects the effect (or colour) the
//! panels had before. Sources: `docs/research/network-lights.md`.

use crate::http::{self, HttpError};
use crate::light::{Layout, NetKind, NetLight, Panel, id_part};
use crate::refind::Refind;
use crate::watch::Watch;
use crate::wled::{resolve, send_all, sender};
use candela_core::Rgb;
use candela_core::device::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceResult, ZoneInfo,
};
use candela_core::products::{Drawing, LedSpec, ModelBuilder, PathRole, ZoneSpec, svg};
use serde_json::{Value, json};
use std::net::{SocketAddr, UdpSocket};
use std::time::Duration;

/// The OpenAPI's port.
pub const PORT: u16 = 16021;
/// Where External Control v2 frames go.
pub const STREAM_PORT: u16 = 60222;
/// The most panels Candela drives on one controller.
pub const MAX_PANELS: usize = 1024;
/// Nanoleaf: "must not stream data at a rate higher than 10Hz".
const FPS: f32 = 10.0;
/// Each frame fades in over one tenth of a second (`T` counts 100 ms), which keeps
/// 10 frames a second smooth.
const FADE: u16 = 1;
const TIMEOUT: Duration = Duration::from_millis(2000);
const CHECK_EVERY: Duration = Duration::from_secs(5);
/// Why there is nothing to choose for the time the PC sleeps.
const NOTE_SLEEP: &str = "Nanoleaf doesn't say how long the panels keep their last colours once \
    Candela stops sending, so off and dimmed aren't offered.";
/// About how many millimetres one layout unit is (a Canvas square, 100 units, is
/// 150 mm across; a Shapes hexagon side, 67 units, about 115 mm).
const MM_PER_UNIT: f32 = 1.6;

/// How a panel looks, from its shape type: the outline and its side, in layout
/// units. `None`: a part without light (controllers, connectors, Rhythm).
fn shape(t: u16) -> Option<(Outline, f32)> {
    Some(match t {
        0 => (Outline::Triangle, 150.0),
        2..=4 => (Outline::Square, 100.0),
        7 => (Outline::Hexagon, 67.0),
        8 => (Outline::Triangle, 134.0),
        9 => (Outline::Triangle, 67.0),
        14 => (Outline::Hexagon, 134.0),
        15 => (Outline::Dot, 33.5),
        17 => (Outline::Line, 154.0),
        18 => (Outline::Line, 77.0),
        29 => (Outline::Line, 50.0),
        30..=32 => (Outline::Square, 180.0),
        1 | 5 | 12 | 16 | 19 | 20 => return None,
        _ => (Outline::Dot, 40.0),
    })
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Outline {
    Triangle,
    Square,
    Hexagon,
    Line,
    Dot,
}

/// What `GET /api/v1/<token>/` says.
#[derive(Clone, Debug, PartialEq)]
pub struct Info {
    pub name: String,
    pub serial: String,
    pub model: String,
    pub firmware: String,
    /// The panels with light.
    pub panels: Vec<Panel>,
    pub rotation: f32,
    pub state: State,
}

/// The panels' state, to give back when Candela lets go.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub on: bool,
    /// "effect", "hs" or "ct".
    pub mode: String,
    pub effect: String,
    pub hue: u64,
    pub sat: u64,
    pub ct: u64,
}

pub fn parse_info(v: &Value) -> Option<Info> {
    let s = |v: &Value, k: &str| {
        v.get(k)
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string()
    };
    let value = |v: &Value, k: &str| {
        v.get(k)
            .and_then(|x| x.get("value"))
            .and_then(Value::as_u64)
            .unwrap_or(0)
    };
    let layout = v.get("panelLayout")?;
    let data = layout.get("layout")?.get("positionData")?.as_array()?;
    let panels = data
        .iter()
        .filter_map(|p| {
            let n = |k: &str| p.get(k).and_then(Value::as_f64);
            let shape_type = u16::try_from(p.get("shapeType")?.as_u64()?).ok()?;
            shape(shape_type)?;
            Some(Panel {
                id: u16::try_from(p.get("panelId")?.as_u64()?).ok()?,
                x: n("x")? as f32,
                y: n("y")? as f32,
                o: n("o").unwrap_or(0.0) as f32,
                shape: shape_type,
            })
        })
        .take(MAX_PANELS)
        .collect();
    let state = v.get("state").cloned().unwrap_or(Value::Null);
    let on = state
        .get("on")
        .and_then(|o| o.get("value"))
        .and_then(Value::as_bool)
        .unwrap_or(true);
    Some(Info {
        name: s(v, "name"),
        serial: s(v, "serialNo"),
        model: s(v, "model"),
        firmware: s(v, "firmwareVersion"),
        panels,
        rotation: layout
            .get("globalOrientation")
            .and_then(|g| g.get("value"))
            .and_then(Value::as_f64)
            .unwrap_or(0.0) as f32,
        state: State {
            on,
            mode: s(&state, "colorMode"),
            effect: v.get("effects").map(|e| s(e, "select")).unwrap_or_default(),
            hue: value(&state, "hue"),
            sat: value(&state, "sat"),
            ct: value(&state, "ct"),
        },
    })
}

/// A token as the light hands it out: letters and digits only, since it goes
/// into the API's paths.
fn check_token(token: &str) -> Result<&str, String> {
    if !token.is_empty() && token.len() <= 128 && token.bytes().all(|b| b.is_ascii_alphanumeric()) {
        Ok(token)
    } else {
        Err("the light's token isn't one Nanoleaf hands out".into())
    }
}

/// Asks the controller at `host` for a token. It only hands one out for 30
/// seconds after its power button was held for 5 to 7 seconds.
pub fn pair(host: &str, port: u16) -> Result<String, String> {
    let agent = http::agent(TIMEOUT);
    match http::call(&agent, "POST", &format!("{}/api/v1/new", http::base_url(host, port)), &[], None) {
        Ok(v) => v
            .get("auth_token")
            .and_then(Value::as_str)
            .map(str::to_string)
            .filter(|t| check_token(t).is_ok())
            .ok_or_else(|| "the light answered without a token".into()),
        Err(HttpError::Status(401 | 403, _)) => Err(
            "the light isn't ready to pair: hold its power button for 5 to 7 seconds, until its lights flash, then try again within 30 seconds"
                .into(),
        ),
        Err(e) => Err(format!("the Nanoleaf at {host:?} {e}")),
    }
}

/// Reads the light at `host` with its token.
pub fn read(host: &str, port: u16, token: &str) -> Result<NetLight, String> {
    let token = check_token(token)?;
    let agent = http::agent(TIMEOUT);
    let v = http::get_json(
        &agent,
        &format!("{}/api/v1/{token}/", http::base_url(host, port)),
    )
    .map_err(|e| match e {
        HttpError::Status(401 | 403, _) => {
            "the light no longer takes Candela's token (was it reset?): pair it again".to_string()
        }
        e => format!("the Nanoleaf at {host:?} {e}"),
    })?;
    let info = parse_info(&v)
        .ok_or_else(|| format!("what answers at {host:?} isn't a Nanoleaf controller"))?;
    if info.panels.is_empty() {
        return Err("the light has no panels Candela can light".into());
    }
    let own = if info.serial.is_empty() {
        id_part(host)
    } else {
        id_part(&info.serial)
    };
    Ok(NetLight {
        id: format!("nanoleaf:{own}"),
        kind: NetKind::Nanoleaf,
        host: host.trim().to_string(),
        port: (port != PORT).then_some(port),
        name: if info.name.is_empty() {
            "Nanoleaf".into()
        } else {
            info.name.clone()
        },
        model: info.model.clone(),
        firmware: (!info.firmware.is_empty()).then(|| info.firmware.clone()),
        token: Some(token.to_string()),
        layout: Layout {
            panels: info.panels,
            rotation: info.rotation,
            ..Default::default()
        },
        hue: None,
    })
}

/// The frame of External Control version 2: the panel count, then per panel its
/// id, R, G, B, W (unused) and the fade in tenths of a second, all big-endian.
pub fn frame_v2(panels: &[(u16, Rgb)], fade: u16) -> Vec<u8> {
    let mut f = Vec::with_capacity(2 + panels.len() * 8);
    f.extend_from_slice(&(panels.len() as u16).to_be_bytes());
    for (id, c) in panels {
        f.extend_from_slice(&id.to_be_bytes());
        f.extend_from_slice(&[c.r, c.g, c.b, 0]);
        f.extend_from_slice(&fade.to_be_bytes());
    }
    f
}

/// The frame of version 1 (old Light Panels firmware): one byte per field, one
/// frame per panel. Panels with an id above 255 can't be in it.
pub fn frame_v1(panels: &[(u16, Rgb)], fade: u8) -> Vec<u8> {
    let panels: Vec<_> = panels
        .iter()
        .filter(|(id, _)| *id <= 255)
        .take(255)
        .collect();
    let mut f = vec![panels.len() as u8];
    for (id, c) in panels {
        f.extend_from_slice(&[*id as u8, 1, c.r, c.g, c.b, 0, fade]);
    }
    f
}

/// Where the panels sit, in millimetres with y down, turned as the user turned the
/// layout in Nanoleaf's app.
struct Placed {
    centres: Vec<[f32; 2]>,
    outlines: Vec<Vec<[f32; 2]>>,
    /// How wide each panel is, for the size of its dot.
    sizes: Vec<f32>,
}

fn place(layout: &Layout) -> Placed {
    let (sin, cos) = (-layout.rotation).to_radians().sin_cos();
    let turn = |x: f32, y: f32| [x * cos - y * sin, x * sin + y * cos];
    let mut centres = Vec::new();
    let mut outlines = Vec::new();
    let mut sizes = Vec::new();
    for p in &layout.panels {
        let (outline, side) = shape(p.shape).unwrap_or((Outline::Dot, 40.0));
        let corners: Vec<[f32; 2]> = match outline {
            // Apex up at no turn; the centre is the centroid.
            Outline::Triangle => (0..3)
                .map(|i| polar(side / 3f32.sqrt(), 90.0 + 120.0 * i as f32))
                .collect(),
            Outline::Square => (0..4)
                .map(|i| polar(side / 2f32.sqrt(), 45.0 + 90.0 * i as f32))
                .collect(),
            Outline::Hexagon => (0..6).map(|i| polar(side, 60.0 * i as f32)).collect(),
            Outline::Line => vec![
                [-side / 2.0, -4.0],
                [side / 2.0, -4.0],
                [side / 2.0, 4.0],
                [-side / 2.0, 4.0],
            ],
            Outline::Dot => (0..8).map(|i| polar(side / 2.0, 45.0 * i as f32)).collect(),
        };
        let (ps, pc) = p.o.to_radians().sin_cos();
        let corners = corners
            .into_iter()
            .map(|[x, y]| {
                let [x, y] = turn(p.x + x * pc - y * ps, p.y + x * ps + y * pc);
                [x * MM_PER_UNIT, -y * MM_PER_UNIT]
            })
            .collect();
        let [cx, cy] = turn(p.x, p.y);
        centres.push([cx * MM_PER_UNIT, -cy * MM_PER_UNIT]);
        outlines.push(corners);
        sizes.push(
            match outline {
                Outline::Triangle => side / 3f32.sqrt(),
                Outline::Line => 8.0,
                Outline::Square | Outline::Hexagon | Outline::Dot => side,
            } * MM_PER_UNIT,
        );
    }
    Placed {
        centres,
        outlines,
        sizes,
    }
}

fn polar(r: f32, deg: f32) -> [f32; 2] {
    let (s, c) = deg.to_radians().sin_cos();
    [r * c, r * s]
}

/// The panels as one zone and the drawing of the layout, each panel lit by a
/// dot in its middle.
fn model(name: &str, layout: &Layout) -> (Vec<ZoneInfo>, Drawing) {
    let Placed {
        centres,
        outlines,
        sizes,
    } = place(layout);
    let all = outlines.iter().flatten().chain(centres.iter());
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for [x, y] in all {
        (x0, y0, x1, y1) = (x0.min(*x), y0.min(*y), x1.max(*x), y1.max(*y));
    }
    if centres.is_empty() {
        (x0, y0, x1, y1) = (0.0, 0.0, 100.0, 100.0);
    }
    let margin = 4.0;
    let (w, h) = ((x1 - x0) + 2.0 * margin, (y1 - y0) + 2.0 * margin);
    let shift = |[x, y]: [f32; 2]| [x - x0 + margin, y - y0 + margin];
    let mut b = ModelBuilder::generic("generic.nanoleaf", name, [w.max(20.0), h.max(20.0)]);
    let mut body = svg::Path::new();
    for o in &outlines {
        let pts: Vec<[f32; 2]> = o.iter().map(|p| shift(*p)).collect();
        body = body.polygon(&pts);
    }
    b.path(PathRole::Body, 1, body.build());
    let leds = centres
        .iter()
        .zip(&sizes)
        .map(|(c, s)| {
            let [x, y] = shift(*c);
            LedSpec::dot(x, y, (s * 0.5).clamp(6.0, 120.0))
        })
        .collect();
    b.zone(
        ZoneSpec::new("Panels", [0.0, 0.0, w, h], leds).names(
            layout
                .panels
                .iter()
                .map(|p| format!("Panel {}", p.id))
                .collect(),
        ),
    );
    let m = b.build();
    (m.zones, m.drawing)
}

/// How the stream goes.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Version {
    V1,
    V2,
}

/// Puts the panels into External Control.
fn ext_control(version: Version) -> Value {
    match version {
        Version::V2 => {
            json!({"write": {"command": "display", "animType": "extControl", "extControlVersion": "v2"}})
        }
        Version::V1 => json!({"write": {"command": "display", "animType": "extControl"}}),
    }
}

/// Where the light's OpenAPI is.
fn base(light: &NetLight, token: &str) -> String {
    format!(
        "{}/api/v1/{token}",
        http::base_url(&light.host, light.port())
    )
}

/// A Nanoleaf controller and its panels.
pub struct Nanoleaf {
    light: NetLight,
    info: DeviceInfo,
    zones: Vec<ZoneInfo>,
    drawing: Drawing,
    agent: ureq::Agent,
    base: String,
    stream_port: u16,
    check_every: Duration,
    socket: Option<UdpSocket>,
    to: Option<SocketAddr>,
    version: Version,
    before: Option<State>,
    watch: Option<Watch>,
    last: Vec<u8>,
    refind: Refind,
    /// How many panels it has, when they aren't the ones Candela last read.
    panels_now: Option<usize>,
}

impl Nanoleaf {
    /// Opens the light as the settings have it: nothing is sent until it starts.
    pub fn open(light: &NetLight) -> Result<Self, String> {
        let token = light
            .token
            .as_deref()
            .ok_or("Candela has no token for this light yet: pair it on the Devices page")
            .and_then(|t| {
                check_token(t).map_err(|_| "the saved token isn't valid: pair the light again")
            })?
            .to_string();
        if light.layout.panels.is_empty() {
            return Err("no panels saved for this light: read it again".into());
        }
        let name = if light.name.is_empty() {
            "Nanoleaf".to_string()
        } else {
            light.name.clone()
        };
        let drawing_name = if light.model.is_empty() {
            "Nanoleaf".to_string()
        } else {
            format!("Nanoleaf {}", light.model)
        };
        let (zones, drawing) = model(&drawing_name, &light.layout);
        Ok(Self {
            info: DeviceInfo {
                id: light.id.clone(),
                name,
                vendor: "Nanoleaf".into(),
                kind: DeviceKind::Other,
                driver: "nanoleaf".into(),
                location: light.host.clone(),
                serial: light.id.strip_prefix("nanoleaf:").map(str::to_string),
                firmware: light.firmware.clone(),
                product: None,
            },
            zones,
            drawing,
            agent: http::agent(TIMEOUT),
            base: base(light, &token),
            stream_port: STREAM_PORT,
            check_every: CHECK_EVERY,
            socket: None,
            to: None,
            version: Version::V2,
            before: None,
            watch: None,
            last: Vec::new(),
            refind: Refind::new(),
            panels_now: None,
            light: light.clone(),
        })
    }

    fn put(&self, path: &str, body: Value) -> Result<Value, HttpError> {
        http::call(
            &self.agent,
            "PUT",
            &format!("{}/{path}", self.base),
            &[],
            Some(&body),
        )
    }

    fn send_last(&self) {
        if let (Some(socket), Some(to)) = (&self.socket, self.to) {
            send_all(
                socket,
                to,
                std::slice::from_ref(&self.last),
                &self.info.name,
            );
        }
    }
}

impl Device for Nanoleaf {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }

    fn capabilities(&self) -> Capabilities {
        let mut caps = Capabilities::live(FPS).with_keepalive(Duration::from_secs(4));
        caps = caps.with_note(
            "Nanoleaf takes at most 10 frames a second; each fades in over a tenth of a second.",
        );
        if let Some(n) = self.panels_now {
            caps = caps.with_note(format!(
                "The light has {n} panels now, {} when Candela last read it: press Read it again (About) to place them all.",
                self.light.layout.panels.len()
            ));
        }
        if self.version == Version::V1 {
            caps = caps.with_note("This controller's firmware streams the old way: panels with an id above 255 stay as they are. Updating it in Nanoleaf's app helps.");
        }
        caps
    }

    fn drawing(&self) -> Option<Drawing> {
        Some(self.drawing.clone())
    }

    fn start(&mut self) -> DeviceResult<()> {
        // Never moved by itself: that would hand its token to whatever answers there.
        self.refind.starting(&mut self.light);
        let name = self.info.name.clone();
        let v = http::get_json(&self.agent, &format!("{}/", self.base)).map_err(|e| match e {
            HttpError::Status(401 | 403, _) => DeviceError::Protocol(format!(
                "{name:?} no longer takes Candela's token (was it reset?): pair it again"
            )),
            e => DeviceError::Io(format!("{name:?} {e}{}", self.refind.hint())),
        })?;
        let info = parse_info(&v).ok_or_else(|| {
            DeviceError::Protocol(format!("{name:?} answered something unexpected"))
        })?;
        if !info.serial.is_empty() && format!("nanoleaf:{}", id_part(&info.serial)) != self.light.id
        {
            return Err(DeviceError::Protocol(format!(
                "another Nanoleaf ({:?}) answers at {:?} now; add this light again with its new address",
                info.name, self.light.host
            )));
        }
        // Panels added or taken off since it was read: said as WLED says other LEDs.
        let ids = |panels: &[Panel]| {
            let mut ids: Vec<u16> = panels.iter().map(|p| p.id).collect();
            ids.sort_unstable();
            ids
        };
        self.panels_now = (ids(&info.panels) != ids(&self.light.layout.panels)).then_some(info.panels.len());
        if self.before.is_none() {
            self.before = Some(info.state);
        }
        let (answer, version) = match self.put("effects", ext_control(Version::V2)) {
            Ok(a) => (a, Version::V2),
            Err(HttpError::Status(400 | 404 | 422, _)) => {
                let a = self
                    .put("effects", ext_control(Version::V1))
                    .map_err(|e| DeviceError::Io(format!("{name:?} {e}")))?;
                (a, Version::V1)
            }
            Err(e) => return Err(DeviceError::Io(format!("{name:?} {e}"))),
        };
        self.version = version;
        // Light Panels say where to stream; the others take it on the stream port.
        let port = answer
            .get("streamControlPort")
            .and_then(Value::as_u64)
            .and_then(|p| u16::try_from(p).ok())
            .unwrap_or(self.stream_port);
        let to = resolve(&self.light.host, port).map_err(DeviceError::Io)?;
        self.socket = Some(sender(&to).map_err(|e| DeviceError::Io(e.to_string()))?);
        self.to = Some(to);
        self.last.clear();
        let (agent, base) = (self.agent.clone(), self.base.clone());
        // What the panels say they show while Candela streams isn't documented: the
        // first check learns it, and another answer later means that Nanoleaf's app or
        // a schedule chose something else, which ended External Control.
        let mut streaming: Option<(String, String)> = None;
        self.watch = Some(Watch::start(&self.light.id, self.check_every, move || {
            let failed = |e: HttpError| format!("{name:?} {e}");
            let v = http::get_json(&agent, &format!("{base}/")).map_err(failed)?;
            let Some(now) = parse_info(&v).map(|i| (i.state.mode, i.state.effect)) else {
                return Ok(());
            };
            if streaming.get_or_insert_with(|| now.clone()) != &now {
                tracing::info!("{name:?}: shows {:?} now; streaming to it again", now.1);
                let body = ext_control(version);
                http::call(&agent, "PUT", &format!("{base}/effects"), &[], Some(&body))
                    .map_err(failed)?;
                streaming = None;
            }
            Ok(())
        }));
        self.refind.started();
        Ok(())
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        if let Some(why) = self.watch.as_ref().and_then(Watch::gone) {
            tracing::info!("{why}");
            return Err(DeviceError::Disconnected);
        }
        let panels: Vec<(u16, Rgb)> = self
            .light
            .layout
            .panels
            .iter()
            .map(|p| p.id)
            .zip(colors.iter().copied())
            .collect();
        self.last = match self.version {
            Version::V2 => frame_v2(&panels, FADE),
            Version::V1 => frame_v1(&panels, FADE as u8),
        };
        self.send_last();
        Ok(())
    }

    fn sleep_lighting(&self) -> candela_core::SleepLighting {
        // Whether the panels keep the last frame once Candela stops sending isn't
        // documented (docs/research/network-lights.md, 3.3).
        candela_core::SleepLighting::none(NOTE_SLEEP)
    }

    fn keepalive(&mut self) -> DeviceResult<()> {
        if let Some(why) = self.watch.as_ref().and_then(Watch::gone) {
            tracing::info!("{why}");
            return Err(DeviceError::Disconnected);
        }
        if !self.last.is_empty() {
            self.send_last();
        }
        Ok(())
    }

    fn stop(&mut self) -> DeviceResult<()> {
        let gone = self.watch.take().is_some_and(|w| w.gone().is_some());
        self.socket = None;
        self.last.clear();
        if gone {
            // It waits for the light to come back.
            return Ok(());
        }
        // Given back once: the next start reads what the panels show then.
        let Some(before) = self.before.take() else {
            return Ok(());
        };
        // External Control has no "off": selecting what ran before ends it.
        self.agent = http::agent(Duration::from_millis(1000));
        let r = match before.mode.as_str() {
            "ct" if before.ct > 0 => self.put("state", json!({"ct": {"value": before.ct}})),
            "hs" => self.put(
                "state",
                json!({"hue": {"value": before.hue}, "sat": {"value": before.sat}}),
            ),
            _ if !before.effect.is_empty() && !before.effect.starts_with('*') => {
                self.put("effects", json!({"select": before.effect}))
            }
            _ => Ok(Value::Null),
        };
        if let Err(e) = &r {
            tracing::debug!("{:?}: giving back its effect: {e}", self.info.name);
        }
        if !before.on {
            let _ = self.put("state", json!({"on": {"value": false}}));
        }
        if r.is_err_and(|e| !matches!(e, HttpError::Status(..))) {
            // It didn't arrive: kept for the next time.
            self.before = Some(before);
        }
        self.agent = http::agent(TIMEOUT);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::{HttpFake, UdpFake};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};

    /// The Light Panels example of Nanoleaf's OpenAPI documentation (effects and
    /// rhythm trimmed).
    const DOCS_INFO: &str = r#"{"name":"Light Panels Name","serialNo":"S16331A0217","manufacturer":"Nanoleaf","firmwareVersion":"1.5.0","model":"NL22","state":{"on":{"value":false},"brightness":{"value":100,"max":100,"min":0},"hue":{"value":0,"max":360,"min":0},"sat":{"value":0,"max":100,"min":0},"ct":{"value":4000,"max":100,"min":0},"colorMode":"effect"},"effects":{"select":"Flames","effectsList":["Color Burst","Flames"]},"panelLayout":{"layout":{"numPanels":2,"sideLength":150,"positionData":[{"panelId":107,"x":-74,"y":43,"o":180,"shapeType":0},{"panelId":114,"x":-149,"y":0,"o":360,"shapeType":0}]},"globalOrientation":{"value":120,"max":360,"min":0}},"rhythm":{"rhythmConnected":true}}"#;

    #[test]
    fn frames_match_the_documentation() {
        // The v2 example: panel 374 {255,0,255} T=12; 651 {255,255,0} T=128; 235 {0,255,255} T=451.
        let mut f = frame_v2(&[(374, Rgb::new(255, 0, 255))], 12);
        assert_eq!(
            f,
            [0x00, 0x01, 0x01, 0x76, 0xFF, 0x00, 0xFF, 0x00, 0x00, 0x0C]
        );
        f = frame_v2(
            &[
                (374, Rgb::new(255, 0, 255)),
                (651, Rgb::new(255, 255, 0)),
                (235, Rgb::new(0, 255, 255)),
            ],
            0,
        );
        assert_eq!(&f[..2], &[0x00, 0x03]);
        assert_eq!(&f[10..16], &[0x02, 0x8B, 0xFF, 0xFF, 0x00, 0x00]);
        assert_eq!(&f[18..24], &[0x00, 0xEB, 0x00, 0xFF, 0xFF, 0x00]);
        // The v1 example's first panel: 123 1 255 0 0 0 9.
        let v1 = frame_v1(&[(123, Rgb::new(255, 0, 0)), (300, Rgb::BLACK)], 9);
        assert_eq!(v1, [1, 123, 1, 255, 0, 0, 0, 9]);
    }

    #[test]
    fn the_documented_layout_is_read() {
        let info = parse_info(&serde_json::from_str(DOCS_INFO).unwrap()).unwrap();
        assert_eq!(info.serial, "S16331A0217");
        assert_eq!(info.model, "NL22");
        assert_eq!(info.rotation, 120.0);
        assert_eq!(info.panels.len(), 2);
        assert_eq!(
            info.panels[0],
            Panel {
                id: 107,
                x: -74.0,
                y: 43.0,
                o: 180.0,
                shape: 0
            }
        );
        assert_eq!(info.state.mode, "effect");
        assert_eq!(info.state.effect, "Flames");
        assert!(!info.state.on);
        // Controllers and connectors have no light.
        let v = json!({"panelLayout": {"layout": {"positionData": [
            {"panelId": 1, "x": 0, "y": 0, "o": 0, "shapeType": 12},
            {"panelId": 2, "x": 0, "y": 0, "o": 0, "shapeType": 7},
            {"panelId": 3, "x": 0, "y": 0, "o": 0, "shapeType": 16}]}}});
        assert_eq!(
            parse_info(&v)
                .unwrap()
                .panels
                .iter()
                .map(|p| p.id)
                .collect::<Vec<_>>(),
            vec![2]
        );
    }

    #[test]
    fn the_drawing_follows_the_layout() {
        // Two Canvas squares side by side, y up as Nanoleaf has it.
        let layout = Layout {
            panels: vec![
                Panel {
                    id: 1,
                    x: 50.0,
                    y: 50.0,
                    o: 0.0,
                    shape: 2,
                },
                Panel {
                    id: 2,
                    x: 150.0,
                    y: 50.0,
                    o: 0.0,
                    shape: 2,
                },
                Panel {
                    id: 3,
                    x: 50.0,
                    y: 150.0,
                    o: 0.0,
                    shape: 2,
                },
            ],
            ..Default::default()
        };
        let (zones, drawing) = model("Nanoleaf NL29", &layout);
        assert_eq!(zones.len(), 1);
        assert_eq!(zones[0].led_count, 3);
        assert_eq!(zones[0].led_names[2], "Panel 3");
        // 200 units square, 1.6 mm each, plus the margins.
        assert!(
            (drawing.size_mm[0] - 328.0).abs() < 0.5,
            "{:?}",
            drawing.size_mm
        );
        let [a, b, c] = [&drawing.leds[0], &drawing.leds[1], &drawing.leds[2]];
        assert!(b.x > a.x && (b.y - a.y).abs() < 0.1);
        // Panel 3 is higher up, so nearer the top of the drawing.
        assert!(c.y < a.y);
        // Turned half a turn, it is the other way round.
        let turned = Layout {
            rotation: 180.0,
            ..layout
        };
        let (_, d) = model("x", &turned);
        assert!(d.leds[1].x < d.leds[0].x);
    }

    struct FakeNanoleaf {
        http: HttpFake,
        udp: UdpFake,
        up: Arc<AtomicBool>,
        /// The effect the panels say they show.
        effect: Arc<Mutex<String>>,
    }

    fn fake_nanoleaf(v2: bool) -> FakeNanoleaf {
        let udp = UdpFake::start();
        let stream_port = udp.port();
        let up = Arc::new(AtomicBool::new(true));
        let up2 = Arc::clone(&up);
        let effect = Arc::new(Mutex::new("Flames".to_string()));
        let effect2 = Arc::clone(&effect);
        let http = HttpFake::start(move |req| {
            if !up2.load(Ordering::SeqCst) {
                return (503, String::new());
            }
            match (req.method.as_str(), req.path.as_str()) {
                ("POST", "/api/v1/new") => (200, r#"{"auth_token":"ppGL6lMTx6bjC3Lri3VLWyNDEh8olxk5"}"#.into()),
                ("GET", "/api/v1/tok/") => {
                    let select = format!(r#""select":"{}""#, effect2.lock().unwrap());
                    (200, DOCS_INFO.replace(r#""select":"Flames""#, &select))
                }
                ("PUT", "/api/v1/tok/effects") if req.body.contains("extControlVersion") => {
                    if v2 { (204, String::new()) } else { (400, String::new()) }
                }
                ("PUT", "/api/v1/tok/effects") if req.body.contains("extControl") => (
                    200,
                    json!({"streamControlIpAddr": "127.0.0.1", "streamControlPort": stream_port, "streamControlProtocol": "udp"})
                        .to_string(),
                ),
                ("PUT", _) => (204, String::new()),
                _ => (401, String::new()),
            }
        });
        FakeNanoleaf {
            http,
            udp,
            up,
            effect,
        }
    }

    fn device(fake: &FakeNanoleaf) -> Nanoleaf {
        let mut light = read("127.0.0.1", fake.http.port(), "tok").unwrap();
        light.token = Some("tok".into());
        let mut dev = Nanoleaf::open(&light).unwrap();
        dev.stream_port = fake.udp.port();
        dev.check_every = Duration::from_millis(40);
        dev
    }

    #[test]
    fn pairing_needs_the_button_and_reading_keeps_the_token() {
        let fake = fake_nanoleaf(true);
        assert_eq!(
            pair("127.0.0.1", fake.http.port()).unwrap(),
            "ppGL6lMTx6bjC3Lri3VLWyNDEh8olxk5"
        );
        let refusing = HttpFake::start(|_| (403, String::new()));
        assert!(
            pair("127.0.0.1", refusing.port())
                .unwrap_err()
                .contains("power button")
        );
        let light = read("127.0.0.1", fake.http.port(), "tok").unwrap();
        assert_eq!(light.id, "nanoleaf:s16331a0217");
        assert_eq!(light.token.as_deref(), Some("tok"));
        assert_eq!(light.layout.panels.len(), 2);
        assert!(light.check().is_ok());
        assert!(read("127.0.0.1", fake.http.port(), "../x").is_err());
        assert!(
            read("127.0.0.1", fake.http.port(), "other")
                .unwrap_err()
                .contains("pair it again")
        );
        let unpaired = NetLight {
            token: None,
            ..light
        };
        assert!(Nanoleaf::open(&unpaired).is_err());
    }

    #[test]
    fn streaming_v2_and_the_effect_comes_back() {
        let fake = fake_nanoleaf(true);
        let mut dev = device(&fake);
        assert!(dev.base.ends_with("/api/v1/tok"));
        dev.start().unwrap();
        dev.write_frame(&[Rgb::new(1, 2, 3), Rgb::new(4, 5, 6)])
            .unwrap();
        let f = fake.udp.recv().unwrap();
        assert_eq!(
            f,
            frame_v2(&[(107, Rgb::new(1, 2, 3)), (114, Rgb::new(4, 5, 6))], 1)
        );
        dev.stop().unwrap();
        let puts: Vec<String> = fake
            .http
            .requests()
            .into_iter()
            .filter(|r| r.method == "PUT")
            .map(|r| r.body)
            .collect();
        assert_eq!(puts.len(), 3, "{puts:?}");
        assert_eq!(
            serde_json::from_str::<Value>(&puts[1]).unwrap(),
            json!({"select": "Flames"})
        );
        // It was off before: off again, last.
        assert_eq!(
            serde_json::from_str::<Value>(&puts[2]).unwrap(),
            json!({"on": {"value": false}})
        );
    }

    #[test]
    fn panels_added_since_it_was_read_are_said_as_wled_says_leds() {
        let fake = fake_nanoleaf(true);
        let mut light = read("127.0.0.1", fake.http.port(), "tok").unwrap();
        let mut dev = Nanoleaf::open(&light).unwrap();
        dev.stream_port = fake.udp.port();
        dev.start().unwrap();
        assert!(!dev.capabilities().notes.iter().any(|n| n.contains("panels now")));
        dev.stop().unwrap();
        // One panel was added after it was read.
        light.layout.panels.pop();
        let mut dev = Nanoleaf::open(&light).unwrap();
        dev.stream_port = fake.udp.port();
        dev.start().unwrap();
        let notes = dev.capabilities().notes;
        assert!(
            notes.iter().any(|n| n.starts_with("The light has 2 panels now, 1 when Candela last read it")),
            "{notes:?}"
        );
        dev.stop().unwrap();
    }

    #[test]
    fn old_firmware_streams_v1_where_it_says() {
        let fake = fake_nanoleaf(false);
        let mut dev = device(&fake);
        dev.stream_port = 1; // The answer names the port.
        dev.start().unwrap();
        dev.write_frame(&[Rgb::new(9, 9, 9), Rgb::new(8, 8, 8)])
            .unwrap();
        assert_eq!(
            fake.udp.recv().unwrap(),
            frame_v1(&[(107, Rgb::new(9, 9, 9)), (114, Rgb::new(8, 8, 8))], 1)
        );
        assert!(
            dev.capabilities()
                .notes
                .iter()
                .any(|n| n.contains("old way"))
        );
        dev.stop().unwrap();
    }

    fn count(fake: &FakeNanoleaf, body: &str) -> usize {
        fake.http
            .requests()
            .iter()
            .filter(|r| r.method == "PUT" && r.body.contains(body))
            .count()
    }

    fn wait_until(done: impl Fn() -> bool) {
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        while !done() && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(done());
    }

    #[test]
    fn panels_that_left_external_control_are_put_back_into_it() {
        let fake = fake_nanoleaf(true);
        let mut dev = device(&fake);
        dev.start().unwrap();
        let checks = || fake.http.count("GET", "/api/v1/tok/");
        let n = checks();
        wait_until(|| checks() >= n + 3);
        assert_eq!(count(&fake, "extControl"), 1, "nothing changed");
        // Nanoleaf's app picks an effect.
        *fake.effect.lock().unwrap() = "Forest".into();
        wait_until(|| count(&fake, "extControl") == 2);
        // What they say from then on is the stream again: no loop.
        let n = checks();
        wait_until(|| checks() >= n + 3);
        assert_eq!(count(&fake, "extControl"), 2);
        dev.stop().unwrap();
    }

    #[test]
    fn a_clean_stop_forgets_what_the_panels_showed_before() {
        let fake = fake_nanoleaf(true);
        let mut dev = device(&fake);
        dev.start().unwrap();
        dev.stop().unwrap();
        // The user picks another effect while Candela leaves them alone.
        *fake.effect.lock().unwrap() = "Forest".into();
        dev.start().unwrap();
        dev.stop().unwrap();
        assert_eq!(count(&fake, r#"{"select":"Flames"}"#), 1);
        assert_eq!(count(&fake, r#"{"select":"Forest"}"#), 1);
    }

    #[test]
    fn the_token_never_goes_to_a_light_that_was_only_found() {
        // Whatever announces itself as a Nanoleaf: nothing must connect to it.
        let other = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        other.set_nonblocking(true).unwrap();
        let port = other.local_addr().unwrap().port();
        let fake = fake_nanoleaf(true);
        let mut light = read("127.0.0.1", fake.http.port(), "tok").unwrap();
        light.token = Some("tok".into());
        light.port = Some(crate::fake::closed_port());
        let mut dev = Nanoleaf::open(&light).unwrap();
        dev.refind = Refind::with(move |kind| {
            vec![crate::Found {
                kind,
                host: "localhost".into(),
                port: Some(port),
                name: "Panels".into(),
                model: String::new(),
                id: None,
            }]
        });
        for _ in 0..5 {
            assert!(!dev.start().unwrap_err().to_string().contains("localhost"));
        }
        for _ in 0..3 {
            let e = dev.start().unwrap_err().to_string();
            assert!(e.contains("one like it answers at \"localhost\""), "{e}");
        }
        assert!(other.accept().is_err(), "nothing connected");
        assert_eq!(dev.light.host, "127.0.0.1");
    }

    #[test]
    fn a_light_that_stops_answering_is_gone_and_comes_back() {
        let fake = fake_nanoleaf(true);
        let mut dev = device(&fake);
        dev.start().unwrap();
        fake.up.store(false, Ordering::SeqCst);
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        let colors = [Rgb::BLACK, Rgb::WHITE];
        while dev.write_frame(&colors).is_ok() && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(matches!(
            dev.write_frame(&colors),
            Err(DeviceError::Disconnected)
        ));
        dev.stop().unwrap();
        assert!(dev.start().is_err());
        fake.up.store(true, Ordering::SeqCst);
        dev.start().unwrap();
        dev.stop().unwrap();
    }
}
