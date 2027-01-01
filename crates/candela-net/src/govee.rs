//! Govee lights with "LAN Control" switched on in the Govee Home app.
//!
//! Govee's LAN API (its "LAN API User Guide") is JSON over UDP: a search goes to
//! the multicast group 239.255.255.250 port 4001, commands to the light's port
//! 4003, and the light answers on port 4002 of the computer that asked (never to
//! the port asked from). The documented commands set one colour for the whole
//! light (`colorwc`). Colours along the light use the undocumented "razer" stream
//! that Govee's own desktop app and Razer Chroma use (DreamView): a short binary
//! frame, base64 in the JSON, with a colour per segment. Its layout and what
//! others measured are in `docs/research/network-lights.md`.

use crate::light::{Layout, NetKind, NetLight, id_part};
use crate::refind::Refind;
use crate::watch::Watch;
use crate::wled::{resolve, send_all, sender};
use base64::Engine as _;
use candela_core::device::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceOption, DeviceResult,
    OPTION_GROUP_OUTPUT, ZoneInfo, ZoneLayout,
};
use candela_core::{Rgb, SleepShow};
use serde_json::{Value, json};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

/// Where lights listen for a search.
pub const SCAN_PORT: u16 = 4001;
/// Where lights send their answers.
pub const REPLY_PORT: u16 = 4002;
/// Where lights take commands.
pub const CONTROL_PORT: u16 = 4003;
/// The multicast group of the search.
pub const GROUP: Ipv4Addr = Ipv4Addr::new(239, 255, 255, 250);
/// The most segments one stream frame carries.
pub const MAX_SEGMENTS: usize = 255;
/// How long the light is given to answer.
const ANSWER_WITHIN: Duration = Duration::from_millis(1200);
/// How often a running light is asked whether it is still there.
const CHECK_EVERY: Duration = Duration::from_secs(5);
/// The stream's frames must not start right after it is switched on, nor other
/// commands right after it is switched off (about 100 ms, measured by others).
const SETTLE: Duration = Duration::from_millis(150);
/// Frames per second unless the user picks another rate.
const DEFAULT_FPS: f64 = 20.0;

/// The search, as Govee's guide gives it.
pub fn scan_message() -> Vec<u8> {
    json!({"msg": {"cmd": "scan", "data": {"account_topic": "reserve"}}})
        .to_string()
        .into_bytes()
}

/// Asks the light for its state (on, brightness, colour).
pub fn dev_status_message() -> Vec<u8> {
    json!({"msg": {"cmd": "devStatus", "data": {}}})
        .to_string()
        .into_bytes()
}

/// Asks the light whether its stream is on (undocumented; not every light answers).
pub fn status_message() -> Vec<u8> {
    json!({"msg": {"cmd": "status", "data": {}}})
        .to_string()
        .into_bytes()
}

/// One colour for the whole light (Kelvin 0: the colour counts, not a white).
pub fn color_message(c: Rgb) -> Vec<u8> {
    json!({"msg": {"cmd": "colorwc", "data": {"color": {"r": c.r, "g": c.g, "b": c.b}, "colorTemInKelvin": 0}}})
        .to_string()
        .into_bytes()
}

/// A white of `kelvin` for the whole light.
pub fn white_message(kelvin: u32) -> Vec<u8> {
    json!({"msg": {"cmd": "colorwc", "data": {"color": {"r": 0, "g": 0, "b": 0}, "colorTemInKelvin": kelvin}}})
        .to_string()
        .into_bytes()
}

/// A stream frame: `BB`, the payload's length (big-endian), the opcode, the
/// payload, and the XOR of every byte before.
pub fn razer_frame(opcode: u8, payload: &[u8]) -> Vec<u8> {
    let len = payload.len() as u16;
    let mut f = vec![0xBB, (len >> 8) as u8, len as u8, opcode];
    f.extend_from_slice(payload);
    f.push(f.iter().fold(0, |a, b| a ^ b));
    f
}

/// Switches the stream on or off.
pub fn razer_switch(on: bool) -> Vec<u8> {
    razer_frame(0xB1, &[u8::from(on)])
}

/// The colours of the segments, first to last (at most [`MAX_SEGMENTS`]).
/// `blend`: spread them over the whole light with soft edges.
pub fn razer_colors(colors: &[Rgb], blend: bool) -> Vec<u8> {
    let colors = &colors[..colors.len().min(MAX_SEGMENTS)];
    let mut payload = Vec::with_capacity(2 + colors.len() * 3);
    payload.push(u8::from(blend));
    payload.push(colors.len() as u8);
    payload.extend(colors.iter().flat_map(|c| [c.r, c.g, c.b]));
    razer_frame(0xB0, &payload)
}

/// A stream frame wrapped as the command that carries it.
pub fn razer_message(frame: &[u8]) -> Vec<u8> {
    let pt = base64::engine::general_purpose::STANDARD.encode(frame);
    json!({"msg": {"cmd": "razer", "data": {"pt": pt}}})
        .to_string()
        .into_bytes()
}

/// What a light said in answer to a search.
#[derive(Clone, Debug, PartialEq)]
pub struct ScanInfo {
    /// Its address as it gives it (some firmware leaves it out).
    pub ip: Option<String>,
    /// Its device id ("1F:80:C5:32:32:36:72:4E").
    pub device: String,
    /// Its model ("H6056").
    pub sku: String,
    pub firmware: Option<String>,
}

/// A light's answer.
#[derive(Clone, Debug, PartialEq)]
pub enum Reply {
    Scan(ScanInfo),
    /// Its state: on, brightness 1–100, colour, and the white's Kelvin (0 when it
    /// shows a colour).
    DevStatus {
        on: bool,
        brightness: u8,
        color: Rgb,
        kelvin: u32,
    },
    /// Whether its stream is on, when the answer says.
    Status {
        streaming: Option<bool>,
    },
}

/// Reads a light's answer; `None` when it is none.
pub fn parse_reply(bytes: &[u8]) -> Option<Reply> {
    let v: Value = serde_json::from_slice(bytes).ok()?;
    let msg = v.get("msg")?;
    let data = msg.get("data")?;
    let text = |k: &str| data.get(k).and_then(Value::as_str).map(str::to_string);
    let num = |v: Option<&Value>| v.and_then(Value::as_u64).unwrap_or(0);
    match msg.get("cmd")?.as_str()? {
        "scan" => Some(Reply::Scan(ScanInfo {
            ip: text("ip").filter(|s| !s.is_empty()),
            device: text("device")?,
            sku: text("sku").unwrap_or_default(),
            firmware: text("wifiVersionSoft"),
        })),
        "devStatus" => {
            let c = data.get("color");
            let channel = |k: &str| num(c.and_then(|c| c.get(k))).min(255) as u8;
            Some(Reply::DevStatus {
                on: num(data.get("onOff")) == 1,
                brightness: num(data.get("brightness")).min(100) as u8,
                color: Rgb::new(channel("r"), channel("g"), channel("b")),
                kelvin: num(data.get("colorTemInKelvin")).min(10_000) as u32,
            })
        }
        "status" => {
            let pt =
                text("pt").and_then(|p| base64::engine::general_purpose::STANDARD.decode(p).ok());
            // `BB <len> B2 <on> …`: the stream's state.
            let streaming = pt
                .filter(|p| p.len() >= 5 && p[0] == 0xBB && p[3] == 0xB2)
                .map(|p| p[4] == 1);
            Some(Reply::Status { streaming })
        }
        _ => None,
    }
}

/// What came in on the answer port, newest last.
#[derive(Default)]
struct Heard {
    replies: Vec<(Instant, IpAddr, Reply)>,
}

/// Listens on the answer port while a Govee light runs or a search is under way,
/// for every light at once (only one listener per computer hears the answers).
pub struct Listener {
    port: u16,
    heard: Arc<Mutex<Heard>>,
    stop: Arc<AtomicBool>,
    /// The thread that holds the socket, waited for when the listener is dropped.
    thread: Mutex<Option<std::thread::JoinHandle<()>>>,
}

/// How long the listener's thread waits for an answer before it looks whether
/// to stop: a dropped listener's port is free again within this.
const LISTEN_STEP: Duration = Duration::from_millis(200);

static SHARED: Mutex<Weak<Listener>> = Mutex::new(Weak::new());

impl Listener {
    /// Listens at `bind`, on a thread of its own until dropped.
    pub fn open(bind: SocketAddr) -> std::io::Result<Arc<Listener>> {
        let socket = UdpSocket::bind(bind)?;
        socket.set_read_timeout(Some(LISTEN_STEP))?;
        let port = socket.local_addr()?.port();
        let heard = Arc::new(Mutex::new(Heard::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let (h, s) = (Arc::clone(&heard), Arc::clone(&stop));
        let thread = std::thread::Builder::new()
            .name("govee-answers".into())
            .spawn(move || {
                let mut buf = vec![0u8; 4096];
                while !s.load(Ordering::SeqCst) {
                    let Ok((n, from)) = socket.recv_from(&mut buf) else {
                        continue;
                    };
                    if let Some(reply) = parse_reply(&buf[..n]) {
                        let mut h = h.lock().unwrap_or_else(|e| e.into_inner());
                        if h.replies.len() >= 512 {
                            h.replies.drain(..256);
                        }
                        h.replies.push((Instant::now(), from.ip(), reply));
                    }
                }
            })?;
        Ok(Arc::new(Listener {
            port,
            heard,
            stop,
            thread: Mutex::new(Some(thread)),
        }))
    }

    /// The listener on Govee's answer port, shared by every light and search; it
    /// stops when the last of them lets go.
    pub fn shared() -> Result<Arc<Listener>, String> {
        let mut shared = SHARED.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(l) = shared.upgrade() {
            return Ok(l);
        }
        // The last listener may be on its way out on another thread (a light
        // stopped just now): its port is free a moment later, so a port in use is
        // tried again for a little longer than that takes.
        let bind = SocketAddr::from((Ipv4Addr::UNSPECIFIED, REPLY_PORT));
        let until = Instant::now() + LISTEN_STEP + Duration::from_millis(100);
        let opened = loop {
            match Listener::open(bind) {
                Err(e) if e.kind() == std::io::ErrorKind::AddrInUse && Instant::now() < until => {
                    std::thread::sleep(Duration::from_millis(25));
                }
                other => break other,
            }
        };
        let l = opened.map_err(|e| {
            format!(
                "Candela can't listen for Govee lights' answers on UDP port {REPLY_PORT} ({e}): another program (Govee Desktop?) may be using it"
            )
        })?;
        *shared = Arc::downgrade(&l);
        Ok(l)
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// The answers that came in after `since`, oldest first.
    pub fn since(&self, since: Instant) -> Vec<(IpAddr, Reply)> {
        let h = self.heard.lock().unwrap_or_else(|e| e.into_inner());
        h.replies
            .iter()
            .filter(|(t, _, _)| *t > since)
            .map(|(_, ip, r)| (*ip, r.clone()))
            .collect()
    }

    /// Waits up to `within` for an answer from `ip` after `since` that `wanted`
    /// takes.
    pub fn wait_for(
        &self,
        ip: IpAddr,
        since: Instant,
        within: Duration,
        wanted: impl Fn(&Reply) -> bool,
    ) -> Option<Reply> {
        let until = Instant::now() + within;
        loop {
            if let Some((_, r)) = self
                .since(since)
                .into_iter()
                .find(|(from, r)| *from == ip && wanted(r))
            {
                return Some(r);
            }
            if Instant::now() >= until {
                return None;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Drop for Listener {
    /// Stops the thread and waits for it (up to [`LISTEN_STEP`]): the port is
    /// free when this returns, so a light started right after can listen on it.
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let thread = self.thread.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(t) = thread {
            let _ = t.join();
        }
    }
}

/// The settings entry for a light that answered a search.
pub fn light_from(scan: &ScanInfo, host: &str) -> NetLight {
    let sku = scan.sku.trim();
    NetLight {
        id: format!("govee:{}", id_part(&scan.device)),
        kind: NetKind::Govee,
        host: host.to_string(),
        port: None,
        name: if sku.is_empty() {
            "Govee light".into()
        } else {
            format!("Govee {sku}")
        },
        model: sku.to_string(),
        firmware: scan.firmware.clone(),
        token: None,
        layout: Layout {
            leds: 1,
            ..Default::default()
        },
        hue: None,
    }
}

/// A light that answered a search, as the searches list it.
pub(crate) fn found(l: NetLight) -> crate::Found {
    crate::Found {
        kind: NetKind::Govee,
        host: l.host,
        port: None,
        name: l.name,
        model: l.model,
        id: Some(l.id),
    }
}

/// Asks the light at `host` what it is, with a search sent to it alone.
pub fn read(host: &str) -> Result<NetLight, String> {
    let listener = Listener::shared()?;
    read_with(&listener, host, SCAN_PORT)
}

fn read_with(listener: &Listener, host: &str, scan_port: u16) -> Result<NetLight, String> {
    let to = resolve(host, scan_port)?;
    let socket = sender(&to).map_err(|e| e.to_string())?;
    let since = Instant::now();
    for _ in 0..2 {
        let _ = socket.send_to(&scan_message(), to);
        let found = listener.wait_for(to.ip(), since, ANSWER_WITHIN / 2, |r| {
            matches!(r, Reply::Scan(_))
        });
        if let Some(Reply::Scan(scan)) = found {
            return Ok(light_from(&scan, host.trim()));
        }
    }
    Err(format!(
        "no Govee light answers at {host:?}: is LAN Control on for it in the Govee Home app (the light's settings)?"
    ))
}

/// Searches the network for Govee lights for `wait` (multicast, as the guide asks,
/// and broadcast for networks that drop multicast).
pub fn discover(wait: Duration, from: &[Ipv4Addr]) -> Result<Vec<NetLight>, String> {
    let listener = Listener::shared()?;
    let targets = [
        SocketAddr::from((GROUP, SCAN_PORT)),
        SocketAddr::from((Ipv4Addr::BROADCAST, SCAN_PORT)),
    ];
    Ok(search(&listener, &targets, wait, from))
}

fn search(listener: &Listener, targets: &[SocketAddr], wait: Duration, from: &[Ipv4Addr]) -> Vec<NetLight> {
    let since = Instant::now();
    if let Ok(socket) = crate::senders::Senders::bind(from) {
        socket.set_broadcast(true);
        socket.set_multicast_ttl_v4(1);
        for round in 0..2 {
            for t in targets {
                socket.send_to(&scan_message(), *t);
            }
            if round == 0 {
                std::thread::sleep(wait / 3);
            }
        }
    }
    std::thread::sleep(wait.saturating_sub(wait / 3));
    let mut found: Vec<NetLight> = Vec::new();
    for (ip, reply) in listener.since(since) {
        if let Reply::Scan(scan) = reply {
            let host = scan
                .ip
                .clone()
                .filter(|h| h.parse::<IpAddr>().is_ok())
                .unwrap_or_else(|| ip.to_string());
            let light = light_from(&scan, &host);
            if !found.iter().any(|f| f.id == light.id) {
                found.push(light);
            }
        }
    }
    found
}

/// The light's state before Candela took it, given back when it lets go.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Before {
    on: bool,
    color: Rgb,
    kelvin: u32,
}

/// A Govee light.
pub struct Govee {
    light: NetLight,
    info: DeviceInfo,
    zones: Vec<ZoneInfo>,
    control_port: u16,
    /// A listener to use instead of the shared one (tests).
    given: Option<Arc<Listener>>,
    listener: Option<Arc<Listener>>,
    deaf: Option<String>,
    socket: Option<UdpSocket>,
    to: Option<SocketAddr>,
    fps: f64,
    blend: bool,
    before: Option<Before>,
    off: bool,
    /// The stream is switched on.
    streaming: Arc<AtomicBool>,
    /// The light said its stream is off while it should be on (it restarted, or
    /// Govee's app took it): switch it on again.
    restart_stream: Arc<AtomicBool>,
    hold_until: Option<Instant>,
    watch: Option<Watch>,
    check_every: Duration,
    last: Vec<Rgb>,
    refind: Refind,
}

impl Govee {
    /// Opens the light as the settings have it: nothing is sent until it starts.
    pub fn open(light: &NetLight) -> Self {
        let segments = light.layout.leds.clamp(1, MAX_SEGMENTS);
        Self {
            info: DeviceInfo {
                id: light.id.clone(),
                name: if light.name.is_empty() {
                    "Govee light".into()
                } else {
                    light.name.clone()
                },
                vendor: "Govee".into(),
                kind: DeviceKind::LedStrip,
                driver: "govee".into(),
                location: light.host.clone(),
                serial: light.id.strip_prefix("govee:").map(str::to_string),
                firmware: light.firmware.clone(),
                product: None,
            },
            zones: vec![zone(segments)],
            control_port: light.port(),
            given: None,
            listener: None,
            deaf: None,
            socket: None,
            to: None,
            fps: DEFAULT_FPS,
            blend: true,
            before: None,
            off: false,
            streaming: Arc::new(AtomicBool::new(false)),
            restart_stream: Arc::new(AtomicBool::new(false)),
            hold_until: None,
            watch: None,
            check_every: CHECK_EVERY,
            last: Vec::new(),
            refind: Refind::new(),
            light: light.clone(),
        }
    }

    fn segments(&self) -> usize {
        self.zones[0].led_count
    }

    fn send(&self, msg: &[u8]) {
        if let (Some(socket), Some(to)) = (&self.socket, self.to) {
            send_all(socket, to, &[msg.to_vec()], &self.info.name);
        }
    }

    /// Switches the stream on or off, and holds frames back until it settled.
    fn switch_stream(&mut self, on: bool) {
        let msg = razer_message(&razer_switch(on));
        if on {
            // Switching on gets lost easily: three times, as Govee's own apps do.
            for i in 0..3 {
                if i > 0 {
                    std::thread::sleep(Duration::from_millis(50));
                }
                self.send(&msg);
            }
        } else {
            self.send(&msg);
        }
        self.streaming.store(on, Ordering::SeqCst);
        self.hold_until = Some(Instant::now() + SETTLE);
    }

    fn show(&mut self, colors: &[Rgb]) {
        let segments = self.segments();
        if segments > 1 && !self.streaming.load(Ordering::SeqCst) {
            self.switch_stream(true);
        } else if segments == 1 && self.streaming.load(Ordering::SeqCst) {
            self.switch_stream(false);
        }
        if self.hold_until.is_some_and(|t| Instant::now() < t) {
            return;
        }
        self.hold_until = None;
        if segments == 1 {
            if let Some(c) = colors.first() {
                self.send(&color_message(*c));
            }
        } else {
            self.send(&razer_message(&razer_colors(colors, self.blend)));
        }
    }
}

fn zone(segments: usize) -> ZoneInfo {
    ZoneInfo::new("Segments", segments, ZoneLayout::Linear).resizable(1, MAX_SEGMENTS)
}

impl Device for Govee {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }

    fn capabilities(&self) -> Capabilities {
        // The stream ends on its own after a while without frames (about a minute,
        // as others saw it): frames now and then keep it going.
        let mut caps = Capabilities::live(self.fps as f32).with_keepalive(Duration::from_secs(20));
        if self.segments() == 1 {
            caps = caps.with_note(
                "One colour for the whole light. Lights that take Govee's DreamView stream can show colours along their length: set how many segments the light has here.",
            );
        } else {
            caps = caps.with_note(
                "Colours along the light use Govee's DreamView stream, which Govee doesn't document. If the light stays dark or shows only part, try another number of segments, or switch Blend segments.",
            );
        }
        if self.off {
            caps = caps
                .with_note("The light is off: turn it on with the Govee Home app or its button.");
        }
        if let Some(why) = &self.deaf {
            caps = caps.with_note(format!(
                "{why}. Candela still sends the colours, but can't tell when the light is gone."
            ));
        }
        caps
    }

    fn set_zone_size(&mut self, zone_index: usize, led_count: usize) -> DeviceResult<()> {
        if zone_index != 0 {
            return Err(DeviceError::Unsupported("the light has one zone".into()));
        }
        self.zones[0] = zone(led_count.clamp(1, MAX_SEGMENTS));
        self.last.clear();
        Ok(())
    }

    fn options(&self) -> Vec<DeviceOption> {
        vec![
            DeviceOption::number(
                "fps",
                "Frames per second",
                "Govee gives no rate. Most lights take 20 to 40; some show fewer and drop the rest.",
                (1.0, 40.0, 1.0),
                "fps",
                self.fps,
                DEFAULT_FPS,
            )
            .in_group(OPTION_GROUP_OUTPUT),
            DeviceOption::boolean(
                "blend",
                "Blend segments",
                "With more than one segment: spread the colours over the whole light with soft edges. Some models only light up with this off.",
                self.blend,
                true,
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
        let value = option.check(value)?;
        match key {
            "fps" => self.fps = value.as_f64().unwrap_or(DEFAULT_FPS),
            _ => self.blend = value.as_bool().unwrap_or(true),
        }
        Ok(())
    }

    fn start(&mut self) -> DeviceResult<()> {
        self.refind.starting(&mut self.light);
        let to = resolve(&self.light.host, self.control_port).map_err(DeviceError::Io)?;
        let socket = sender(&to).map_err(|e| DeviceError::Io(e.to_string()))?;
        self.socket = Some(socket);
        self.to = Some(to);
        self.streaming.store(false, Ordering::SeqCst);
        self.restart_stream.store(false, Ordering::SeqCst);
        self.hold_until = None;
        self.last.clear();
        let listener = match &self.given {
            Some(l) => Ok(Arc::clone(l)),
            None => Listener::shared(),
        };
        self.listener = None;
        self.deaf = None;
        match listener {
            Ok(l) => {
                let since = Instant::now();
                self.send(&dev_status_message());
                let state = l.wait_for(to.ip(), since, ANSWER_WITHIN, |r| {
                    matches!(r, Reply::DevStatus { .. })
                });
                let Some(Reply::DevStatus {
                    on, color, kelvin, ..
                }) = state
                else {
                    self.socket = None;
                    return Err(DeviceError::Io(format!(
                        "{:?} doesn't answer: is it on, and LAN Control on for it in the Govee Home app?",
                        self.info.name
                    )));
                };
                self.off = !on;
                if self.before.is_none() {
                    self.before = Some(Before { on, color, kelvin });
                }
                self.listener = Some(l);
            }
            Err(why) => self.deaf = Some(why),
        }
        if let (Some(l), Ok(query_socket)) = (&self.listener, sender(&to)) {
            let (l, streaming, restart) = (
                Arc::clone(l),
                Arc::clone(&self.streaming),
                Arc::clone(&self.restart_stream),
            );
            let name = self.info.name.clone();
            // Some lights don't answer while they stream: only a light that answered
            // in this session and then stopped counts as gone.
            let mut answered = false;
            self.watch = Some(Watch::start(&self.light.id, self.check_every, move || {
                let since = Instant::now();
                let on = streaming.load(Ordering::SeqCst);
                let msg = if on {
                    status_message()
                } else {
                    dev_status_message()
                };
                send_all(&query_socket, to, &[msg], &name);
                match l.wait_for(to.ip(), since, ANSWER_WITHIN, |_| true) {
                    Some(reply) => {
                        answered = true;
                        if on
                            && reply
                                == (Reply::Status {
                                    streaming: Some(false),
                                })
                        {
                            restart.store(true, Ordering::SeqCst);
                        }
                        Ok(())
                    }
                    None if answered => Err(format!("{name:?} doesn't answer")),
                    None => Ok(()),
                }
            }));
        }
        self.refind.started();
        Ok(())
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        if let Some(why) = self.watch.as_ref().and_then(Watch::gone) {
            tracing::info!("{why}");
            return Err(DeviceError::Disconnected);
        }
        if self.restart_stream.swap(false, Ordering::SeqCst) {
            self.streaming.store(false, Ordering::SeqCst);
        }
        self.last = colors.to_vec();
        self.show(colors);
        Ok(())
    }

    fn sleep_lighting(&self) -> candela_core::SleepLighting {
        // The one colour of the whole light is a plain command, which the light keeps.
        if self.segments() == 1 {
            return candela_core::SleepLighting::off_and_dim();
        }
        // The light goes back to its own lighting when the stream stops, so off or
        // dimmed wouldn't last while the PC sleeps or is off.
        candela_core::SleepLighting::none(candela_core::sleep::NOTE_FALLS_BACK)
    }

    fn show_sleep(&mut self, show: &SleepShow<'_>) -> DeviceResult<()> {
        if self.segments() != 1 {
            return Err(DeviceError::Unsupported(
                "the stream ends without Candela".into(),
            ));
        }
        candela_core::sleep::show_as_frames(self, show)
    }

    fn keepalive(&mut self) -> DeviceResult<()> {
        if self.last.is_empty() {
            return Ok(());
        }
        let last = std::mem::take(&mut self.last);
        let r = self.write_frame(&last);
        self.last = last;
        r
    }

    fn stop(&mut self) -> DeviceResult<()> {
        let gone = self.watch.take().is_some_and(|w| w.gone().is_some());
        if !gone && self.socket.is_some() {
            // Given back once: the next start reads what the light shows then.
            let before = self.before.take();
            if self.streaming.load(Ordering::SeqCst) {
                // The light goes back to its own lighting (some keep the last frame).
                self.switch_stream(false);
            } else if let Some(before) = before.filter(|_| !self.last.is_empty()) {
                // The one colour was Candela's: give back the light's own.
                let msg = if before.kelvin > 0 {
                    white_message(before.kelvin)
                } else {
                    color_message(before.color)
                };
                self.send(&msg);
            }
        }
        self.socket = None;
        self.listener = None;
        self.last.clear();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A light stopped and started again at once (or a new one added right after
    /// a search) must hear its answers: the dropped listener's port is free as
    /// soon as the drop returns.
    #[test]
    fn a_dropped_listeners_port_can_be_bound_at_once() {
        let first = Listener::open(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).unwrap();
        let port = first.port();
        for _ in 0..3 {
            let l = Listener::open(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)));
            drop(l);
        }
        drop(first);
        let again = Listener::open(SocketAddr::from((Ipv4Addr::LOCALHOST, port)));
        assert!(again.is_ok(), "{:?}", again.err());
    }
    use std::sync::atomic::AtomicUsize;

    #[test]
    fn stream_frames_match_what_others_measured() {
        let b64 = |f: &[u8]| base64::engine::general_purpose::STANDARD.encode(f);
        assert_eq!(razer_switch(true), [0xBB, 0x00, 0x01, 0xB1, 0x01, 0x0A]);
        assert_eq!(b64(&razer_switch(true)), "uwABsQEK");
        assert_eq!(b64(&razer_switch(false)), "uwABsQAL");
        let three = razer_colors(
            &[
                Rgb::new(255, 0, 0),
                Rgb::new(0, 255, 0),
                Rgb::new(0, 0, 255),
            ],
            false,
        );
        assert_eq!(&three[..6], &[0xBB, 0x00, 0x0B, 0xB0, 0x00, 0x03]);
        assert_eq!(*three.last().unwrap(), 0xFC);
        assert_eq!(b64(&three), "uwALsAAD/wAAAP8AAAD//A==");
        // The length is two bytes: past 84 segments it doesn't fit in one.
        let many = razer_colors(&vec![Rgb::new(1, 2, 3); 100], true);
        assert_eq!(&many[1..3], &(2u16 + 300).to_be_bytes());
        assert_eq!(many.len(), 4 + 302 + 1);
        assert_eq!(razer_colors(&vec![Rgb::BLACK; 300], true)[5], 255);
        let msg: Value = serde_json::from_slice(&razer_message(&razer_switch(true))).unwrap();
        assert_eq!(
            msg,
            json!({"msg": {"cmd": "razer", "data": {"pt": "uwABsQEK"}}})
        );
    }

    #[test]
    fn messages_follow_the_guide() {
        let v = |m: Vec<u8>| serde_json::from_slice::<Value>(&m).unwrap();
        assert_eq!(
            v(scan_message()),
            json!({"msg": {"cmd": "scan", "data": {"account_topic": "reserve"}}})
        );
        assert_eq!(
            v(dev_status_message()),
            json!({"msg": {"cmd": "devStatus", "data": {}}})
        );
        assert_eq!(
            v(color_message(Rgb::new(0, 12, 8))),
            json!({"msg": {"cmd": "colorwc", "data": {"color": {"r": 0, "g": 12, "b": 8}, "colorTemInKelvin": 0}}})
        );
    }

    #[test]
    fn answers_from_the_guide_are_read() {
        let scan = br#"{"msg":{"cmd":"scan","data":{"ip":"192.168.1.23","device":"1F:80:C5:32:32:36:72:4E","sku":"Hxxxx","bleVersionHard":"3.01.01","bleVersionSoft":"1.03.01","wifiVersionHard":"1.00.10","wifiVersionSoft":"1.02.03"}}}"#;
        let Some(Reply::Scan(info)) = parse_reply(scan) else {
            panic!("scan")
        };
        assert_eq!(info.ip.as_deref(), Some("192.168.1.23"));
        let light = light_from(&info, "192.168.1.23");
        assert_eq!(light.id, "govee:1f80c5323236724e");
        assert_eq!(light.model, "Hxxxx");
        assert_eq!(light.firmware.as_deref(), Some("1.02.03"));
        assert!(light.check().is_ok());
        let status = br#"{"msg":{"cmd":"devStatus","data":{"onOff":1,"brightness":100,"color":{"r":255,"g":0,"b":0},"colorTemInKelvin":7200}}}"#;
        assert_eq!(
            parse_reply(status),
            Some(Reply::DevStatus {
                on: true,
                brightness: 100,
                color: Rgb::new(255, 0, 0),
                kelvin: 7200
            })
        );
        let streaming =
            br#"{"msg":{"cmd":"status","data":{"onOff":1,"brightness":75,"pt":"uwABsgEJ"}}}"#;
        assert_eq!(
            parse_reply(streaming),
            Some(Reply::Status {
                streaming: Some(true)
            })
        );
        let not = br#"{"msg":{"cmd":"status","data":{"pt":"uwABsgAI"}}}"#;
        assert_eq!(
            parse_reply(not),
            Some(Reply::Status {
                streaming: Some(false)
            })
        );
        assert_eq!(parse_reply(b"not json"), None);
        assert_eq!(parse_reply(br#"{"msg":{"cmd":"scan","data":{}}}"#), None);
    }

    /// A fake Govee light on 127.0.0.1: it answers on `reply_to`, as real ones
    /// answer on port 4002 of whoever asked, and logs the commands.
    struct FakeGovee {
        /// The colour it says it shows.
        own: Arc<Mutex<Rgb>>,
        port: u16,
        log: Arc<Mutex<Vec<Value>>>,
        silent: Arc<AtomicBool>,
        streaming: Arc<AtomicBool>,
        frames: Arc<AtomicUsize>,
    }

    fn fake_govee(reply_to: u16) -> FakeGovee {
        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
        socket
            .set_read_timeout(Some(Duration::from_millis(100)))
            .unwrap();
        let port = socket.local_addr().unwrap().port();
        let log = Arc::new(Mutex::new(Vec::new()));
        let silent = Arc::new(AtomicBool::new(false));
        let streaming = Arc::new(AtomicBool::new(false));
        let frames = Arc::new(AtomicUsize::new(0));
        let own = Arc::new(Mutex::new(Rgb::new(1, 2, 3)));
        let o = Arc::clone(&own);
        let (l, s, st, f) = (
            Arc::clone(&log),
            Arc::clone(&silent),
            Arc::clone(&streaming),
            Arc::clone(&frames),
        );
        std::thread::spawn(move || {
            let mut buf = vec![0u8; 4096];
            let started = Instant::now();
            while started.elapsed() < Duration::from_secs(30) {
                let Ok((n, _)) = socket.recv_from(&mut buf) else {
                    continue;
                };
                let Ok(v) = serde_json::from_slice::<Value>(&buf[..n]) else {
                    continue;
                };
                let cmd = v["msg"]["cmd"].as_str().unwrap_or("").to_string();
                l.lock().unwrap().push(v.clone());
                let answer = match cmd.as_str() {
                    "scan" => Some(
                        json!({"msg": {"cmd": "scan", "data": {"device": "AA:BB", "sku": "H6056", "wifiVersionSoft": "1.0"}}}),
                    ),
                    "devStatus" => Some({
                        let c = *o.lock().unwrap();
                        json!({"msg": {"cmd": "devStatus", "data": {"onOff": 1, "brightness": 50, "color": {"r": c.r, "g": c.g, "b": c.b}, "colorTemInKelvin": 0}}})
                    }),
                    "status" => {
                        let pt = if st.load(Ordering::SeqCst) {
                            "uwABsgEJ"
                        } else {
                            "uwABsgAI"
                        };
                        Some(json!({"msg": {"cmd": "status", "data": {"pt": pt}}}))
                    }
                    "razer" => {
                        let pt = base64::engine::general_purpose::STANDARD
                            .decode(v["msg"]["data"]["pt"].as_str().unwrap())
                            .unwrap();
                        match pt[3] {
                            0xB1 => st.store(pt[4] == 1, Ordering::SeqCst),
                            _ => {
                                f.fetch_add(1, Ordering::SeqCst);
                            }
                        }
                        None
                    }
                    _ => None,
                };
                if let Some(a) = answer.filter(|_| !s.load(Ordering::SeqCst)) {
                    let _ = socket.send_to(a.to_string().as_bytes(), ("127.0.0.1", reply_to));
                }
            }
        });
        FakeGovee {
            own,
            port,
            log,
            silent,
            streaming,
            frames,
        }
    }

    fn listener() -> Arc<Listener> {
        Listener::open("127.0.0.1:0".parse().unwrap()).unwrap()
    }

    fn device(fake: &FakeGovee, l: &Arc<Listener>, segments: usize) -> Govee {
        let mut light = light_from(
            &ScanInfo {
                ip: None,
                device: "AA:BB".into(),
                sku: "H6056".into(),
                firmware: None,
            },
            "127.0.0.1",
        );
        light.port = Some(fake.port);
        light.layout.leds = segments;
        let mut dev = Govee::open(&light);
        dev.given = Some(Arc::clone(l));
        dev.check_every = Duration::from_millis(60);
        dev
    }

    fn commands(fake: &FakeGovee) -> Vec<String> {
        fake.log
            .lock()
            .unwrap()
            .iter()
            .map(|v| v["msg"]["cmd"].as_str().unwrap_or("").to_string())
            .collect()
    }

    #[test]
    fn reading_and_searching_hear_the_answers_on_the_answer_port() {
        let l = listener();
        let fake = fake_govee(l.port());
        let light = read_with(&l, "127.0.0.1", fake.port).unwrap();
        assert_eq!(light.id, "govee:aabb");
        assert_eq!(light.name, "Govee H6056");
        let found = search(
            &l,
            &[SocketAddr::from(([127, 0, 0, 1], fake.port))],
            Duration::from_millis(300),
            &[],
        );
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].host, "127.0.0.1");
        fake.silent.store(true, Ordering::SeqCst);
        assert!(
            read_with(&l, "127.0.0.1", fake.port)
                .unwrap_err()
                .contains("LAN Control")
        );
    }

    #[test]
    fn one_segment_is_one_colour_and_the_light_gets_its_own_back() {
        let l = listener();
        let fake = fake_govee(l.port());
        let mut dev = device(&fake, &l, 1);
        dev.start().unwrap();
        dev.write_frame(&[Rgb::new(10, 20, 30)]).unwrap();
        dev.stop().unwrap();
        std::thread::sleep(Duration::from_millis(100));
        let log = fake.log.lock().unwrap().clone();
        let colors: Vec<&Value> = log
            .iter()
            .filter(|v| v["msg"]["cmd"] == "colorwc")
            .collect();
        assert_eq!(colors.len(), 2);
        assert_eq!(
            colors[0]["msg"]["data"]["color"],
            json!({"r": 10, "g": 20, "b": 30})
        );
        // What devStatus said before Candela took over.
        assert_eq!(
            colors[1]["msg"]["data"]["color"],
            json!({"r": 1, "g": 2, "b": 3})
        );
    }

    /// The last colour command it got.
    fn last_colour(fake: &FakeGovee) -> Value {
        let log = fake.log.lock().unwrap();
        log.iter()
            .rfind(|v| v["msg"]["cmd"] == "colorwc")
            .cloned()
            .unwrap()
    }

    #[test]
    fn a_clean_stop_forgets_what_the_light_showed_before() {
        let l = listener();
        let fake = fake_govee(l.port());
        let mut dev = device(&fake, &l, 1);
        for own in [Rgb::new(1, 2, 3), Rgb::new(200, 100, 0)] {
            // The user's colour, chosen while Candela leaves the light alone.
            *fake.own.lock().unwrap() = own;
            dev.start().unwrap();
            dev.write_frame(&[Rgb::new(10, 20, 30)]).unwrap();
            dev.stop().unwrap();
            std::thread::sleep(Duration::from_millis(100));
            let last = last_colour(&fake);
            assert_eq!(
                last["msg"]["data"]["color"],
                json!({"r": own.r, "g": own.g, "b": own.b})
            );
        }
    }

    #[test]
    fn one_colour_holds_while_the_pc_sleeps_and_a_stream_does_not() {
        let l = listener();
        let fake = fake_govee(l.port());
        let mut dev = device(&fake, &l, 1);
        dev.start().unwrap();
        assert!(dev.sleep_lighting().off_and_dim);
        dev.write_frame(&[Rgb::new(100, 50, 0)]).unwrap();
        dev.show_sleep(&SleepShow::Dim {
            level: 0.5,
            last: &[Rgb::new(100, 50, 0)],
        })
        .unwrap();
        std::thread::sleep(Duration::from_millis(100));
        let last = last_colour(&fake);
        assert_eq!(
            last["msg"]["data"]["color"],
            json!({"r": 50, "g": 25, "b": 0})
        );
        dev.set_zone_size(0, 12).unwrap();
        assert!(!dev.sleep_lighting().off_and_dim);
        assert!(dev.sleep_lighting().note.is_some());
        assert!(dev.show_sleep(&SleepShow::Off).is_err());
        dev.stop().unwrap();
    }

    #[test]
    fn segments_stream_and_the_stream_is_switched_off_at_the_end() {
        let l = listener();
        let fake = fake_govee(l.port());
        let mut dev = device(&fake, &l, 12);
        dev.start().unwrap();
        let frame = vec![Rgb::new(5, 5, 5); 12];
        dev.write_frame(&frame).unwrap();
        // The stream is switched on first; frames wait until it settled.
        std::thread::sleep(SETTLE + Duration::from_millis(20));
        dev.write_frame(&frame).unwrap();
        std::thread::sleep(Duration::from_millis(100));
        assert!(fake.streaming.load(Ordering::SeqCst));
        assert_eq!(fake.frames.load(Ordering::SeqCst), 1);
        dev.stop().unwrap();
        std::thread::sleep(Duration::from_millis(100));
        assert!(!fake.streaming.load(Ordering::SeqCst));
        assert!(!commands(&fake).contains(&"colorwc".to_string()));
    }

    #[test]
    fn a_light_whose_stream_ended_gets_it_back_and_a_silent_one_counts_as_gone() {
        let l = listener();
        let fake = fake_govee(l.port());
        let mut dev = device(&fake, &l, 4);
        dev.start().unwrap();
        let frame = vec![Rgb::new(1, 1, 1); 4];
        dev.write_frame(&frame).unwrap();
        std::thread::sleep(SETTLE + Duration::from_millis(20));
        // The light restarts: its stream is off.
        fake.streaming.store(false, Ordering::SeqCst);
        let deadline = Instant::now() + Duration::from_secs(30);
        while !fake.streaming.load(Ordering::SeqCst) && Instant::now() < deadline {
            let _ = dev.write_frame(&frame);
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(fake.streaming.load(Ordering::SeqCst));
        // It stops answering after it answered: gone, and frames never wait.
        fake.silent.store(true, Ordering::SeqCst);
        let gone = loop {
            let t = Instant::now();
            let r = dev.write_frame(&frame);
            assert!(t.elapsed() < Duration::from_millis(50));
            if r.is_err() || Instant::now() > deadline + Duration::from_secs(10) {
                break r;
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        assert!(matches!(gone, Err(DeviceError::Disconnected)));
        dev.stop().unwrap();
        assert!(dev.start().is_err());
        fake.silent.store(false, Ordering::SeqCst);
        dev.start().unwrap();
        dev.stop().unwrap();
    }

    #[test]
    fn segments_can_be_set_and_options_checked() {
        let l = listener();
        let fake = fake_govee(l.port());
        let mut dev = device(&fake, &l, 1);
        assert_eq!(dev.zones()[0].resizable, Some([1, MAX_SEGMENTS]));
        dev.set_zone_size(0, 500).unwrap();
        assert_eq!(dev.total_leds(), MAX_SEGMENTS);
        dev.set_option("fps", &json!(100)).unwrap();
        assert_eq!(dev.capabilities().output.max_fps(), Some(40.0));
        assert!(dev.set_option("blend", &json!("x")).is_err());
    }
}
