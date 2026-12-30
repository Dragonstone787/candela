//! An in-process stand-in for OpenRGB's SDK server, for tests. It listens on an
//! ephemeral port on 127.0.0.1, speaks the protocol like OpenRGB's server does
//! (version negotiation, per-version layouts, protocol 6 ids and
//! acknowledgements) and logs every packet it receives.

use crate::description::{
    ControllerDescription, Led, Mode, Zone, color_mode, mode_flag, zone_flag,
};
use crate::mapping;
use crate::wire::{HEADER_LEN, Header, PutLe, Reader, packet_id, push_packet};
use std::io::{ErrorKind, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::Duration;

/// Packet ids only the fake server sends.
pub(crate) const DETECTION_PROGRESS: u32 = 102;
pub(crate) const LOG_ENTRY: u32 = 304;
pub(crate) const SIGNAL_UPDATE: u32 = 1150;

/// One controller the fake server offers.
#[derive(Clone, Debug)]
pub(crate) struct FakeController {
    /// Its protocol 6 id (older clients address it by index).
    pub id: u32,
    pub desc: ControllerDescription,
}

/// A packet the server received.
#[derive(Clone, Debug)]
pub(crate) struct Logged {
    /// Which connection (in accept order) it came on.
    pub conn: usize,
    pub header: Header,
    /// Header and payload, exactly as received.
    pub raw: Vec<u8>,
}

impl Logged {
    pub(crate) fn payload(&self) -> &[u8] {
        &self.raw[HEADER_LEN..]
    }
}

/// The server's behaviour and data. Tests may change it at any time.
#[derive(Debug)]
pub(crate) struct State {
    /// The protocol version the server implements.
    pub max_protocol: u32,
    /// `false` makes it an OpenRGB from before protocol versions: it ignores the
    /// version request and speaks protocol 0.
    pub answers_version: bool,
    /// Read everything, answer nothing.
    pub silent: bool,
    /// Close a connection once this many LED updates have arrived in total.
    pub close_after_updates: Option<usize>,
    /// Send unrelated packets (notices, log lines, signal updates) before every reply.
    pub chatter: bool,
    /// Append bytes to protocol 6 descriptions, as a server with a newer layout would.
    pub v6_extra_bytes: bool,
    /// Send replies a few bytes at a time, so clients see packets in pieces.
    pub trickle: bool,
    pub controllers: Vec<FakeController>,
    pub log: Vec<Logged>,
    updates_seen: usize,
    connections: usize,
}

impl State {
    pub(crate) fn new(max_protocol: u32, controllers: Vec<ControllerDescription>) -> Self {
        Self {
            max_protocol,
            answers_version: true,
            silent: false,
            close_after_updates: None,
            chatter: false,
            v6_extra_bytes: false,
            trickle: false,
            // Ids deliberately unlike indices.
            controllers: controllers
                .into_iter()
                .enumerate()
                .map(|(i, desc)| FakeController {
                    id: 100 + 7 * i as u32,
                    desc,
                })
                .collect(),
            log: Vec::new(),
            updates_seen: 0,
            connections: 0,
        }
    }

    /// Packets with this id, in arrival order.
    pub(crate) fn packets(&self, pkt_id: u32) -> Vec<Logged> {
        self.log
            .iter()
            .filter(|l| l.header.pkt_id == pkt_id)
            .cloned()
            .collect()
    }

    /// The controller with this name.
    pub(crate) fn controller(&self, name: &str) -> &FakeController {
        self.controllers
            .iter()
            .find(|c| c.desc.name == name)
            .unwrap_or_else(|| panic!("no fake controller {name}"))
    }

    pub(crate) fn controller_mut(&mut self, name: &str) -> &mut FakeController {
        self.controllers
            .iter_mut()
            .find(|c| c.desc.name == name)
            .unwrap_or_else(|| panic!("no fake controller {name}"))
    }

    /// The controller a request addresses: by id on protocol 6, else by index.
    fn find(&mut self, dev_id: u32, protocol: u32) -> Option<&mut FakeController> {
        if protocol >= 6 {
            self.controllers.iter_mut().find(|c| c.id == dev_id)
        } else {
            self.controllers.get_mut(dev_id as usize)
        }
    }
}

struct Client {
    writer: Arc<Mutex<TcpStream>>,
    thread: Option<JoinHandle<()>>,
}

struct Shared {
    state: Mutex<State>,
    stop: AtomicBool,
    clients: Mutex<Vec<Client>>,
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn clients(&self) -> MutexGuard<'_, Vec<Client>> {
        self.clients.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// A running fake server. Dropping it closes every connection and joins its threads.
pub(crate) struct FakeServer {
    addr: SocketAddr,
    shared: Arc<Shared>,
    accept: Option<JoinHandle<()>>,
    /// The modes its clients keep to put back, apart from other tests' servers.
    originals: crate::Originals,
}

impl FakeServer {
    pub(crate) fn start(state: State) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind fake server");
        listener
            .set_nonblocking(true)
            .expect("non-blocking listener");
        let addr = listener.local_addr().expect("fake server address");
        let shared = Arc::new(Shared {
            state: Mutex::new(state),
            stop: AtomicBool::new(false),
            clients: Mutex::new(Vec::new()),
        });
        let s = Arc::clone(&shared);
        let accept = std::thread::spawn(move || accept_loop(listener, s));
        Self {
            addr,
            shared,
            accept: Some(accept),
            originals: crate::Originals::default(),
        }
    }

    pub(crate) fn port(&self) -> u16 {
        self.addr.port()
    }

    /// Options for a client of this server.
    pub(crate) fn options(&self, timeout: Duration) -> crate::OpenRgbOptions {
        crate::OpenRgbOptions {
            host: "127.0.0.1".into(),
            port: self.port(),
            client_name: "Candela test".into(),
            timeout,
            originals: self.originals.clone(),
        }
    }

    pub(crate) fn state(&self) -> MutexGuard<'_, State> {
        self.shared.state()
    }

    /// Sends a packet to every connected client, as the server's notices are.
    pub(crate) fn broadcast(&self, pkt_id: u32, payload: &[u8]) {
        let mut bytes = Vec::new();
        push_packet(&mut bytes, 0, pkt_id, payload);
        for c in self.shared.clients().iter() {
            let mut w = c.writer.lock().unwrap_or_else(|e| e.into_inner());
            let _ = w.write_all(&bytes);
        }
    }

    /// Announces a device-list change.
    pub(crate) fn device_list_updated(&self) {
        self.broadcast(packet_id::DEVICE_LIST_UPDATED, &[]);
    }

    /// Closes every client connection, as a server that exits does.
    pub(crate) fn drop_connections(&self) {
        for c in self.shared.clients().iter() {
            let w = c.writer.lock().unwrap_or_else(|e| e.into_inner());
            let _ = w.shutdown(Shutdown::Both);
        }
    }
}

impl Drop for FakeServer {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.accept.take() {
            let _ = t.join();
        }
        self.drop_connections();
        let threads: Vec<_> = self
            .shared
            .clients()
            .iter_mut()
            .filter_map(|c| c.thread.take())
            .collect();
        for t in threads {
            let _ = t.join();
        }
    }
}

fn accept_loop(listener: TcpListener, shared: Arc<Shared>) {
    while !shared.stop.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((stream, _)) => {
                let _ = stream.set_nonblocking(false);
                let _ = stream.set_nodelay(true);
                let Ok(writer) = stream.try_clone() else {
                    continue;
                };
                let writer = Arc::new(Mutex::new(writer));
                let index = {
                    let mut st = shared.state();
                    st.connections += 1;
                    st.connections - 1
                };
                let (s, w) = (Arc::clone(&shared), Arc::clone(&writer));
                let thread = std::thread::spawn(move || serve(s, index, stream, w));
                shared.clients().push(Client {
                    writer,
                    thread: Some(thread),
                });
            }
            Err(e) if e.kind() == ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(2));
            }
            Err(_) => std::thread::sleep(Duration::from_millis(2)),
        }
    }
}

/// Serves one client until it disconnects or the server stops.
fn serve(shared: Arc<Shared>, conn: usize, mut stream: TcpStream, writer: Arc<Mutex<TcpStream>>) {
    let mut protocol = 0u32;
    loop {
        let mut header = [0u8; HEADER_LEN];
        if stream.read_exact(&mut header).is_err() {
            return;
        }
        let Ok(h) = Header::decode(&header) else {
            return; // Out of sync: OpenRGB closes the connection too.
        };
        let mut raw = header.to_vec();
        raw.resize(HEADER_LEN + h.size as usize, 0);
        if stream.read_exact(&mut raw[HEADER_LEN..]).is_err() {
            return;
        }
        let (reply, close, trickle) = {
            let mut st = shared.state();
            st.log.push(Logged {
                conn,
                header: h,
                raw: raw.clone(),
            });
            if st.silent {
                continue;
            }
            let reply = handle(&mut st, &mut protocol, h, &raw[HEADER_LEN..]);
            let close = h.pkt_id == packet_id::RGBCONTROLLER_UPDATE_LEDS
                && st.close_after_updates.is_some_and(|n| st.updates_seen >= n);
            (reply, close, st.trickle)
        };
        let mut w = writer.lock().unwrap_or_else(|e| e.into_inner());
        let chunk = if trickle { 5 } else { reply.len().max(1) };
        for piece in reply.chunks(chunk) {
            if w.write_all(piece).is_err() {
                return;
            }
            if trickle {
                std::thread::sleep(Duration::from_micros(300));
            }
        }
        if close {
            let _ = w.shutdown(Shutdown::Both);
            return;
        }
    }
}

/// Answers one request like OpenRGB's server; returns the bytes to send.
fn handle(st: &mut State, protocol: &mut u32, h: Header, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    if st.chatter {
        let mut progress = Vec::new();
        progress.put_u32(50);
        progress.put_str16("Detecting");
        push_packet(&mut out, 0, DETECTION_PROGRESS, &progress);
        push_packet(&mut out, 0, packet_id::SET_SERVER_NAME, b"Chatty\0");
        push_packet(&mut out, 3, LOG_ENTRY, &[1, 2, 3]);
        push_packet(&mut out, h.dev_id, SIGNAL_UPDATE, &[9; 12]);
    }
    let mut status = 0u32;
    match h.pkt_id {
        packet_id::REQUEST_PROTOCOL_VERSION => {
            if !st.answers_version {
                return out; // Unknown to an old server: no reply, no acknowledgement.
            }
            let requested = Reader::new(payload).u32("version").unwrap_or(0);
            *protocol = requested.min(st.max_protocol);
            push_packet(
                &mut out,
                0,
                packet_id::REQUEST_PROTOCOL_VERSION,
                &st.max_protocol.to_le_bytes(),
            );
            if *protocol >= 6 {
                push_packet(&mut out, 0, packet_id::SET_SERVER_NAME, b"Fake OpenRGB\0");
            }
        }
        packet_id::REQUEST_CONTROLLER_COUNT => {
            let mut p = Vec::new();
            p.put_u32(st.controllers.len() as u32);
            if *protocol >= 6 {
                for c in &st.controllers {
                    p.put_u32(c.id);
                }
            }
            push_packet(&mut out, 0, packet_id::REQUEST_CONTROLLER_COUNT, &p);
        }
        packet_id::REQUEST_CONTROLLER_DATA => {
            // Before protocol 6 the request says which layout to use.
            let version = if *protocol >= 6 {
                *protocol
            } else {
                Reader::new(payload).u32("version").unwrap_or(0)
            };
            let extra = st.v6_extra_bytes && version >= 6;
            if let Some(c) = st.find(h.dev_id, *protocol) {
                let mut p = c.desc.reply_payload(version);
                if extra {
                    p.extend_from_slice(&[0xAA; 4]);
                    let n = p.len() as u32;
                    p[..4].copy_from_slice(&n.to_le_bytes());
                }
                push_packet(&mut out, h.dev_id, packet_id::REQUEST_CONTROLLER_DATA, &p);
            }
            // An unknown controller gets no data (protocol 6: just the ack).
        }
        packet_id::SET_CLIENT_NAME => {}
        packet_id::RGBCONTROLLER_RESIZE_ZONE => {
            let mut r = Reader::new(payload);
            let (zone, size) = (r.i32("zone"), r.i32("size"));
            let found = st.find(h.dev_id, *protocol);
            status = match (found, zone, size) {
                (None, ..) => 4,
                (Some(c), Ok(zone), Ok(size)) if payload.len() == 8 => resize(c, zone, size),
                _ => 5,
            };
        }
        // OpenRGB hands these to a per-controller thread; for an unknown id there
        // is none, and the request is dropped with an "OK" acknowledgement.
        packet_id::RGBCONTROLLER_UPDATE_LEDS => {
            st.updates_seen += 1;
            if let Some(c) = st.find(h.dev_id, *protocol) {
                status = set_colors(c, payload);
            }
        }
        packet_id::RGBCONTROLLER_SET_CUSTOM_MODE => {
            status = match st.find(h.dev_id, *protocol) {
                Some(c) => {
                    if let Some(i) = mapping::custom_mode_index(&c.desc.modes) {
                        c.desc.active_mode = i as i32;
                    }
                    0
                }
                None => 4,
            };
        }
        packet_id::RGBCONTROLLER_UPDATE_MODE | packet_id::RGBCONTROLLER_SAVE_MODE => {
            let p = *protocol;
            if let Some(c) = st.find(h.dev_id, p) {
                status = update_mode(c, payload, p);
            }
        }
        _ => status = 2,
    }
    if *protocol >= 6 {
        let mut ack = Vec::new();
        ack.put_u32(h.pkt_id);
        ack.put_u32(status);
        push_packet(&mut out, h.dev_id, packet_id::ACK, &ack);
    }
    out
}

/// Rebuilds the colour buffer after a zone size change, keeping existing colours.
fn resize(c: &mut FakeController, zone: i32, size: i32) -> u32 {
    let Some(z) = usize::try_from(zone)
        .ok()
        .and_then(|z| c.desc.zones.get_mut(z))
    else {
        return 5;
    };
    let resizable = z.flags & (zone_flag::RESIZABLE | zone_flag::RESIZE_EFFECTS_ONLY) != 0;
    if !resizable || size < z.leds_min as i32 || size > z.leds_max as i32 {
        return 0; // OpenRGB ignores what it can't do and still says OK.
    }
    z.leds_count = size as u32;
    let total: usize = c.desc.zones.iter().map(Zone::color_count).sum();
    c.desc.colors.resize(total, 0);
    c.desc.leds = (0..total)
        .map(|i| Led {
            name: format!("LED {}", i + 1),
            value: i as u32,
        })
        .collect();
    0
}

fn set_colors(c: &mut FakeController, payload: &[u8]) -> u32 {
    let mut r = Reader::new(payload);
    let (Ok(size), Ok(n)) = (r.u32("size"), r.u16("count")) else {
        return 5;
    };
    if size as usize != payload.len() || n as usize > c.desc.colors.len() {
        return 5;
    }
    for i in 0..n as usize {
        match r.u32("colour") {
            Ok(v) => c.desc.colors[i] = v,
            Err(_) => return 5,
        }
    }
    0
}

fn update_mode(c: &mut FakeController, payload: &[u8], protocol: u32) -> u32 {
    let mut r = Reader::new(payload);
    let (Ok(size), Ok(index)) = (r.u32("size"), r.i32("mode index")) else {
        return 5;
    };
    let Ok(mode) = Mode::read(&mut r, protocol) else {
        return 5;
    };
    let Some(target) = usize::try_from(index)
        .ok()
        .and_then(|i| c.desc.modes.get_mut(i))
    else {
        return 5;
    };
    if size as usize != payload.len() || r.remaining() != 0 || target.name != mode.name {
        return 5;
    }
    target.color_mode = mode.color_mode;
    target.colors = mode.colors;
    target.speed = mode.speed;
    target.brightness = mode.brightness;
    target.direction = mode.direction;
    c.desc.active_mode = index;
    0
}

/// Ready-made controllers resembling real hardware.
pub(crate) mod hardware {
    use super::*;
    use crate::description::{MatrixMap, NO_LED, zone_type};

    fn mode(name: &str, value: i32, flags: u32, color: u32) -> Mode {
        Mode {
            name: name.into(),
            value,
            flags,
            color_mode: color,
            ..Mode::default()
        }
    }

    fn direct() -> Mode {
        mode(
            "Direct",
            0xffff,
            mode_flag::HAS_PER_LED_COLOR,
            color_mode::PER_LED,
        )
    }

    fn rainbow() -> Mode {
        Mode {
            speed_min: 1,
            speed_max: 5,
            speed: 3,
            direction: 0,
            ..mode("Rainbow", 5, 0b11, color_mode::NONE) // speed, left/right
        }
    }

    fn leds(n: usize, prefix: &str) -> Vec<Led> {
        (0..n)
            .map(|i| Led {
                name: format!("{prefix} {}", i + 1),
                value: i as u32,
            })
            .collect()
    }

    fn colors(n: usize, seed: u32) -> Vec<u32> {
        (0..n as u32)
            .map(|i| (seed + i * 0x010305) & 0xff_ffff)
            .collect()
    }

    fn linear(name: &str, n: u32) -> Zone {
        Zone {
            name: name.into(),
            zone_type: zone_type::LINEAR,
            leds_min: n,
            leds_max: n,
            leds_count: n,
            active_mode: -1,
            ..Zone::default()
        }
    }

    /// An ENE GPU controller on the GPU's I²C bus, running Rainbow.
    pub(crate) fn gpu() -> ControllerDescription {
        ControllerDescription {
            device_type: 2,
            name: "ASUS ROG Astral RTX 5090".into(),
            vendor: "ASUS".into(),
            description: "ENE SMBus Device".into(),
            version: "AUMA0-E6K5-0106".into(),
            serial: String::new(),
            location: "I2C: NVIDIA i2c adapter 1 at 1:00.0, address 0x67".into(),
            active_mode: 3,
            modes: vec![
                direct(),
                mode("Off", 0, 0, color_mode::NONE),
                mode(
                    "Static",
                    1,
                    mode_flag::HAS_PER_LED_COLOR,
                    color_mode::PER_LED,
                ),
                rainbow(),
            ],
            zones: vec![linear("GPU", 6)],
            leds: leds(6, "GPU LED"),
            colors: colors(6, 0x112233),
            ..ControllerDescription::default()
        }
    }

    /// A DDR5 stick on the SMBus, showing one static colour (mode-specific).
    pub(crate) fn ram(address: u8) -> ControllerDescription {
        ControllerDescription {
            device_type: 1,
            name: "Corsair Dominator Titanium".into(),
            vendor: "Corsair".into(),
            description: "Corsair DRAM RGB Device".into(),
            version: "4.11".into(),
            serial: String::new(),
            location: format!("I2C: SMBus I801 adapter at efa0, address 0x{address:02X}"),
            active_mode: 1,
            modes: vec![
                direct(),
                Mode {
                    colors_min: 1,
                    colors_max: 1,
                    colors: vec![0x0000ff],
                    ..mode(
                        "Static",
                        1,
                        mode_flag::HAS_MODE_SPECIFIC_COLOR,
                        color_mode::MODE_SPECIFIC,
                    )
                },
                rainbow(),
            ],
            zones: vec![linear("DRAM", 4)],
            leds: leds(4, "DRAM LED"),
            colors: colors(4, 0x445566),
            ..ControllerDescription::default()
        }
    }

    /// A USB keyboard with a key matrix (with a gap) and a logo, in a wave effect.
    pub(crate) fn keyboard() -> ControllerDescription {
        ControllerDescription {
            device_type: 5,
            name: "Razer Huntsman".into(),
            vendor: "Razer".into(),
            description: "Razer Keyboard".into(),
            version: "v1.05".into(),
            serial: "PM2238H12345678".into(),
            location: "HID: /dev/hidraw5".into(),
            active_mode: 1,
            modes: vec![direct(), mode("Spectrum Cycle", 3, 1, color_mode::NONE)],
            zones: vec![
                Zone {
                    zone_type: zone_type::MATRIX,
                    matrix: Some(MatrixMap {
                        height: 2,
                        width: 3,
                        map: vec![0, 1, 2, 3, NO_LED, 4],
                    }),
                    ..linear("Keyboard", 5)
                },
                Zone {
                    zone_type: zone_type::SINGLE,
                    ..linear("Logo", 1)
                },
            ],
            leds: ["Key: Esc", "Key: F1", "Key: F2", "Key: A", "Key: S", "Logo"]
                .iter()
                .map(|n| Led {
                    name: n.to_string(),
                    value: 0,
                })
                .collect(),
            colors: colors(6, 0x010101),
            ..ControllerDescription::default()
        }
    }

    /// An addressable-header controller: a resizable strip channel and an
    /// effects-only channel, showing a per-LED Static mode.
    pub(crate) fn argb_hub() -> ControllerDescription {
        ControllerDescription {
            device_type: 4,
            name: "ARGB Hub".into(),
            vendor: "Generic".into(),
            description: "Addressable controller".into(),
            version: "2".into(),
            serial: "HUB-1".into(),
            location: "HID: /dev/hidraw6".into(),
            active_mode: 1,
            modes: vec![
                direct(),
                mode(
                    "Static",
                    1,
                    mode_flag::HAS_PER_LED_COLOR,
                    color_mode::PER_LED,
                ),
            ],
            zones: vec![
                Zone {
                    leds_min: 0,
                    leds_max: 120,
                    flags: zone_flag::RESIZABLE,
                    ..linear("Channel 1", 3)
                },
                Zone {
                    leds_min: 0,
                    leds_max: 60,
                    flags: zone_flag::RESIZE_EFFECTS_ONLY,
                    ..linear("Channel 2", 30)
                },
            ],
            leds: leds(4, "LED"),
            colors: colors(4, 0x0a0b0c),
            ..ControllerDescription::default()
        }
    }

    /// A mouse mat with hardware effects only.
    pub(crate) fn mousemat() -> ControllerDescription {
        ControllerDescription {
            device_type: 7,
            name: "Glow Mat".into(),
            vendor: "Generic".into(),
            location: "HID: /dev/hidraw9".into(),
            active_mode: 0,
            modes: vec![
                Mode {
                    colors_min: 1,
                    colors_max: 1,
                    colors: vec![0xff00ff],
                    ..mode(
                        "Static",
                        1,
                        mode_flag::HAS_MODE_SPECIFIC_COLOR,
                        color_mode::MODE_SPECIFIC,
                    )
                },
                rainbow(),
            ],
            zones: vec![linear("Edge", 2)],
            leds: leds(2, "Edge"),
            colors: colors(2, 0x202020),
            ..ControllerDescription::default()
        }
    }
}
