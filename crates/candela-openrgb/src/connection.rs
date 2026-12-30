//! One TCP connection to an OpenRGB SDK server.
//!
//! Requests are matched to replies by packet id (and device id where the reply
//! carries one). Anything else that arrives meanwhile is "unsolicited": device-list
//! changes, the server's name, protocol 6 acknowledgements, log or detection
//! notices. Those are noted or dropped, never mistaken for the reply.
//!
//! Every blocking read has a deadline. Writes have the same timeout; a failed
//! write may have left half a packet on the wire, so it ends the connection.

use crate::description::{ControllerDescription, Mode};
use crate::wire::{
    HEADER_LEN, Header, PutLe, Reader, WireError, ack_status, packet_id, push_packet,
};
use candela_core::DeviceError;
use std::collections::HashMap;
use std::fmt;
use std::io::{self, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

/// Highest OpenRGB SDK protocol version this client implements, and the one it
/// asks servers for.
pub const PROTOCOL_VERSION: u32 = 6;

/// How long to wait for the reply to the version request before concluding that
/// the server predates protocol versions and speaking protocol 0 to it. OpenRGB's
/// own client waits one second too.
pub(crate) const VERSION_REPLY_WAIT: Duration = Duration::from_secs(1);

/// Bytes read from the socket at a time.
const READ_CHUNK: usize = 16 * 1024;

/// More controllers than any real server has; guards allocations on bad data.
const MAX_CONTROLLERS: u32 = 4096;

/// Most socket reads one [`Connection::poll`] makes (each up to [`READ_CHUNK`]).
const MAX_POLL_READS: usize = 64;

/// What we know about the server's protocol version before a handshake.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ServerVersion {
    /// Not known yet: ask, and fall back to protocol 0 if no answer comes.
    Unknown,
    /// The server answered the version request with this version.
    Answered(u32),
    /// The server did not answer the version request: it predates versioning,
    /// so don't ask (and wait) again.
    Unversioned,
}

/// A received packet.
#[derive(Debug)]
pub(crate) struct Packet {
    pub header: Header,
    pub payload: Vec<u8>,
}

impl Packet {
    /// For an acknowledgement: the packet id it acknowledges and its status.
    fn ack(&self) -> Option<(u32, u32)> {
        if self.header.pkt_id != packet_id::ACK {
            return None;
        }
        let mut r = Reader::new(&self.payload);
        Some((r.u32("ack").ok()?, r.u32("ack").ok()?))
    }
}

/// A protocol 6 acknowledgement that reported an error.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Nack {
    pub request: u32,
    pub status: u32,
}

/// Why a connection operation failed.
#[derive(Debug)]
pub(crate) enum ConnError {
    /// Nothing arrived in time; names what we were waiting for.
    Timeout(&'static str),
    /// The server closed the connection, or it broke.
    Closed,
    /// Any other socket error.
    Io(io::Error),
    /// The server sent something this client cannot interpret.
    Protocol(String),
    /// A protocol 6 acknowledgement reported an error for one of our requests.
    Rejected(Nack),
    /// The server has no controller with this id (or index).
    NoSuchController(u32),
}

impl fmt::Display for ConnError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConnError::Timeout(what) => write!(f, "OpenRGB did not answer in time ({what})"),
            ConnError::Closed => f.write_str("OpenRGB closed the connection"),
            ConnError::Io(e) => write!(f, "connection to OpenRGB failed: {e}"),
            ConnError::Protocol(msg) => write!(f, "OpenRGB protocol error: {msg}"),
            ConnError::Rejected(n) => write!(
                f,
                "OpenRGB rejected request {}: {}",
                n.request,
                ack_status::name(n.status)
            ),
            ConnError::NoSuchController(id) => write!(f, "OpenRGB has no controller {id}"),
        }
    }
}

impl std::error::Error for ConnError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            ConnError::Io(e) => Some(e),
            _ => None,
        }
    }
}

impl From<WireError> for ConnError {
    fn from(e: WireError) -> Self {
        ConnError::Protocol(e.to_string())
    }
}

impl From<ConnError> for DeviceError {
    fn from(e: ConnError) -> Self {
        match e {
            ConnError::Timeout(_) => DeviceError::Timeout,
            ConnError::Closed | ConnError::NoSuchController(_) => DeviceError::Disconnected,
            ConnError::Io(e) if is_disconnect(&e) => DeviceError::Disconnected,
            ConnError::Io(e) => DeviceError::Io(e.to_string()),
            e @ (ConnError::Protocol(_) | ConnError::Rejected(_)) => {
                DeviceError::Protocol(e.to_string())
            }
        }
    }
}

fn is_timeout(e: &io::Error) -> bool {
    matches!(
        e.kind(),
        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
    )
}

fn is_disconnect(e: &io::Error) -> bool {
    matches!(
        e.kind(),
        io::ErrorKind::BrokenPipe
            | io::ErrorKind::ConnectionReset
            | io::ErrorKind::ConnectionAborted
            | io::ErrorKind::NotConnected
            | io::ErrorKind::UnexpectedEof
    )
}

/// Classifies a socket error.
fn classify(e: io::Error) -> ConnError {
    if is_timeout(&e) {
        ConnError::Timeout("sending")
    } else if is_disconnect(&e) {
        ConnError::Closed
    } else {
        ConnError::Io(e)
    }
}

/// A connection to an OpenRGB SDK server.
pub(crate) struct Connection {
    stream: TcpStream,
    /// Received bytes not yet parsed into packets.
    rx: Vec<u8>,
    /// Reused to assemble outgoing packets.
    tx: Vec<u8>,
    timeout: Duration,
    protocol: u32,
    /// The server announced a device-list change since the flag was last taken.
    list_changed: bool,
    /// The newest error acknowledgement for a controller request, until taken.
    nack: Option<Nack>,
    /// We assumed protocol 0 after the version request went unanswered.
    version_assumed: bool,
    /// The stream is unusable (closed, out of sync or half-written).
    broken: bool,
    server_name: Option<String>,
    /// Protocol 6: requests sent per (device id, packet id) whose acknowledgement
    /// hasn't arrived. A server acknowledges a controller's requests in order, so
    /// when waiting for the acknowledgement of the newest one, the older ones'
    /// come first and must be skipped, not taken for it.
    unacked: HashMap<(u32, u32), u32>,
}

impl Connection {
    /// Connects to `host:port`, trying each address it resolves to. `timeout`
    /// bounds the connection attempt and, later, every read and write.
    ///
    /// Name resolution itself uses the system resolver, which has its own timeout.
    pub(crate) fn open(host: &str, port: u16, timeout: Duration) -> Result<Self, ConnError> {
        let timeout = timeout.max(Duration::from_millis(1));
        let addrs = (host, port).to_socket_addrs().map_err(ConnError::Io)?;
        let mut last = None;
        for addr in addrs {
            match TcpStream::connect_timeout(&addr, timeout) {
                Ok(stream) => return Self::from_stream(stream, timeout),
                Err(e) => last = Some(e),
            }
        }
        Err(match last {
            Some(e) if is_timeout(&e) => ConnError::Timeout("connecting"),
            Some(e) => ConnError::Io(e),
            None => ConnError::Io(io::Error::new(
                io::ErrorKind::NotFound,
                format!("{host:?} has no network address"),
            )),
        })
    }

    fn from_stream(stream: TcpStream, timeout: Duration) -> Result<Self, ConnError> {
        // Frames are small and latency matters more than packet count.
        stream.set_nodelay(true).map_err(ConnError::Io)?;
        stream
            .set_read_timeout(Some(timeout))
            .map_err(ConnError::Io)?;
        stream
            .set_write_timeout(Some(timeout))
            .map_err(ConnError::Io)?;
        Ok(Self {
            stream,
            rx: Vec::new(),
            tx: Vec::new(),
            timeout,
            protocol: 0,
            list_changed: false,
            nack: None,
            version_assumed: false,
            broken: false,
            server_name: None,
            unacked: HashMap::new(),
        })
    }

    /// The negotiated protocol version.
    pub(crate) fn protocol(&self) -> u32 {
        self.protocol
    }

    /// Whether the connection can no longer be used.
    pub(crate) fn is_broken(&self) -> bool {
        self.broken
    }

    /// The name a protocol 6 server announced, if any.
    #[cfg(test)]
    pub(crate) fn server_name(&self) -> Option<&str> {
        self.server_name.as_deref()
    }

    /// Takes (and clears) the device-list-changed flag.
    pub(crate) fn take_list_changed(&mut self) -> bool {
        std::mem::take(&mut self.list_changed)
    }

    /// Takes (and clears) the newest error acknowledgement.
    pub(crate) fn take_nack(&mut self) -> Option<Nack> {
        self.nack.take()
    }

    /// Negotiates the protocol version and sends our name.
    ///
    /// The version request carries `max_protocol`; the server answers with its own
    /// version and both sides use the lower one. A server from before versioning
    /// ignores the request, so after [`VERSION_REPLY_WAIT`] (or the timeout, if
    /// shorter) without an answer we speak protocol 0, as OpenRGB's client does.
    /// `known` says what an earlier connection learned, so a server that never
    /// answers is not asked (and waited for) again.
    pub(crate) fn handshake(
        &mut self,
        client_name: &str,
        max_protocol: u32,
        known: ServerVersion,
    ) -> Result<ServerVersion, ConnError> {
        let server = if known == ServerVersion::Unversioned {
            self.protocol = 0;
            ServerVersion::Unversioned
        } else {
            self.send(
                0,
                packet_id::REQUEST_PROTOCOL_VERSION,
                &max_protocol.to_le_bytes(),
            )?;
            let wait = match known {
                ServerVersion::Unknown => VERSION_REPLY_WAIT.min(self.timeout),
                _ => self.timeout,
            };
            let deadline = Instant::now() + wait;
            match self.wait_for("protocol version", deadline, |p| {
                p.header.pkt_id == packet_id::REQUEST_PROTOCOL_VERSION
            }) {
                Ok(p) => {
                    let mut r = Reader::new(&p.payload);
                    let version = r.u32("protocol version")?;
                    r.finish("protocol version")?;
                    self.protocol = version.min(max_protocol);
                    ServerVersion::Answered(version)
                }
                Err(ConnError::Timeout(_)) if known == ServerVersion::Unknown => {
                    tracing::info!(
                        "OpenRGB did not answer the protocol version request: \
                         assuming a server from before versions (protocol 0)"
                    );
                    self.protocol = 0;
                    self.version_assumed = true;
                    ServerVersion::Unversioned
                }
                Err(e) => return Err(e),
            }
        };
        let mut name = crate::wire::c_string_bytes(client_name, 1024).to_vec();
        name.push(0);
        self.send(0, packet_id::SET_CLIENT_NAME, &name)?;
        Ok(server)
    }

    /// The server's controller ids, in its order. Before protocol 6 these are
    /// indices, which shift when controllers come and go.
    pub(crate) fn controller_ids(&mut self) -> Result<Vec<u32>, ConnError> {
        self.send(0, packet_id::REQUEST_CONTROLLER_COUNT, &[])?;
        let p = self.wait_reply("controller count", |p| {
            p.header.pkt_id == packet_id::REQUEST_CONTROLLER_COUNT
        })?;
        let mut r = Reader::new(&p.payload);
        let count = r.u32("controller count")?;
        if count > MAX_CONTROLLERS {
            return Err(ConnError::Protocol(format!(
                "implausible controller count {count}"
            )));
        }
        let ids = if self.protocol >= 6 {
            (0..count)
                .map(|_| r.u32("controller id"))
                .collect::<Result<Vec<_>, _>>()?
        } else {
            (0..count).collect()
        };
        r.finish("controller list")?;
        Ok(ids)
    }

    /// One controller's description.
    pub(crate) fn controller_data(
        &mut self,
        dev_id: u32,
    ) -> Result<ControllerDescription, ConnError> {
        let request = if self.protocol == 0 {
            Vec::new()
        } else {
            self.protocol.to_le_bytes().to_vec()
        };
        self.send(dev_id, packet_id::REQUEST_CONTROLLER_DATA, &request)?;
        // Protocol 6 acknowledges a request for an unknown controller without
        // sending data; a known one gets the data, then the acknowledgement.
        let mut older = self.older_unacked(dev_id, packet_id::REQUEST_CONTROLLER_DATA);
        let p = self.wait_reply("controller data", |p| {
            if p.header.dev_id != dev_id {
                return false;
            }
            if p.header.pkt_id == packet_id::REQUEST_CONTROLLER_DATA {
                return true;
            }
            let ours = p
                .ack()
                .is_some_and(|(id, _)| id == packet_id::REQUEST_CONTROLLER_DATA);
            if ours && older > 0 {
                older -= 1; // An earlier request's: handled as unsolicited.
                return false;
            }
            ours
        })?;
        if p.header.pkt_id == packet_id::ACK {
            self.ack_arrived(dev_id, packet_id::REQUEST_CONTROLLER_DATA);
            return Err(ConnError::NoSuchController(dev_id));
        }
        ControllerDescription::from_reply(&p.payload, self.protocol)
            .map_err(|e| ConnError::Protocol(format!("controller {dev_id}: {e}")))
    }

    /// Sends new colours for every LED of a controller: exactly `count` colours,
    /// taken from `colors` (which must yield at least that many).
    pub(crate) fn update_leds(
        &mut self,
        dev_id: u32,
        count: usize,
        colors: impl Iterator<Item = u32>,
    ) -> Result<(), ConnError> {
        let n = u16::try_from(count)
            .map_err(|_| ConnError::Protocol(format!("{count} colours do not fit a packet")))?;
        // Payload: u32 payload size, u16 colour count, u32 per colour.
        let size = 4 + 2 + 4 * u32::from(n);
        self.tx.clear();
        self.tx.extend_from_slice(
            &Header {
                dev_id,
                pkt_id: packet_id::RGBCONTROLLER_UPDATE_LEDS,
                size,
            }
            .encode(),
        );
        self.tx.put_u32(size);
        self.tx.put_u16(n);
        for c in colors.take(count) {
            self.tx.put_u32(c);
        }
        if self.tx.len() != HEADER_LEN + size as usize {
            return Err(ConnError::Protocol("too few colours for the update".into()));
        }
        self.flush_tx()?;
        self.note_sent(dev_id, packet_id::RGBCONTROLLER_UPDATE_LEDS);
        Ok(())
    }

    /// Asks OpenRGB to switch the controller to its per-LED mode (it picks "Direct",
    /// else "Custom", else "Static").
    pub(crate) fn set_custom_mode(&mut self, dev_id: u32) -> Result<(), ConnError> {
        self.send(dev_id, packet_id::RGBCONTROLLER_SET_CUSTOM_MODE, &[])
    }

    /// Activates mode `index` with the settings in `mode`. OpenRGB does not save
    /// it to the device.
    pub(crate) fn update_mode(
        &mut self,
        dev_id: u32,
        index: i32,
        mode: &Mode,
    ) -> Result<(), ConnError> {
        let mut body = Vec::new();
        body.put_i32(index);
        mode.write(self.protocol, &mut body);
        let mut payload = Vec::with_capacity(body.len() + 4);
        payload.put_u32(body.len() as u32 + 4);
        payload.extend_from_slice(&body);
        self.send(dev_id, packet_id::RGBCONTROLLER_UPDATE_MODE, &payload)
    }

    /// Changes a zone's LED count. On protocol 6 this waits for the server's
    /// acknowledgement and reports a rejection.
    pub(crate) fn resize_zone(
        &mut self,
        dev_id: u32,
        zone: i32,
        size: i32,
    ) -> Result<(), ConnError> {
        let mut payload = Vec::with_capacity(8);
        payload.put_i32(zone);
        payload.put_i32(size);
        self.send(dev_id, packet_id::RGBCONTROLLER_RESIZE_ZONE, &payload)?;
        if self.protocol >= 6 {
            let mut older = self.older_unacked(dev_id, packet_id::RGBCONTROLLER_RESIZE_ZONE);
            let p = self.wait_reply("zone resize", |p| {
                let ours = p.header.dev_id == dev_id
                    && p.ack()
                        .is_some_and(|(id, _)| id == packet_id::RGBCONTROLLER_RESIZE_ZONE);
                if ours && older > 0 {
                    older -= 1;
                    return false;
                }
                ours
            })?;
            self.ack_arrived(dev_id, packet_id::RGBCONTROLLER_RESIZE_ZONE);
            if let Some((request, status)) = p.ack()
                && status != ack_status::OK
            {
                return Err(ConnError::Rejected(Nack { request, status }));
            }
        }
        Ok(())
    }

    /// Reads whatever the server has sent, without waiting: notices are recorded,
    /// acknowledgements checked. Reports a closed connection, so a server that went
    /// away is noticed before the next write disappears into the socket buffer.
    pub(crate) fn poll(&mut self) -> Result<(), ConnError> {
        self.check_usable()?;
        self.stream.set_nonblocking(true).map_err(ConnError::Io)?;
        let mut result = Ok(());
        // Bounded, so a server that never stops sending can't keep us here.
        for _ in 0..MAX_POLL_READS {
            match self.read_chunk() {
                Ok(0) => {
                    result = Err(ConnError::Closed);
                    break;
                }
                Ok(_) => {}
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => {
                    result = Err(classify(e));
                    break;
                }
            }
            // Handle complete packets as they come so the buffer stays small.
            if let Err(e) = self.handle_buffered() {
                result = Err(e);
                break;
            }
        }
        let restored = self.stream.set_nonblocking(false);
        if let Err(e) = result {
            return Err(self.fail(e));
        }
        restored.map_err(|e| self.fail(ConnError::Io(e)))?;
        self.handle_buffered()
    }

    /// Handles every complete packet in the receive buffer as unsolicited.
    fn handle_buffered(&mut self) -> Result<(), ConnError> {
        while let Some(p) = self.take_packet()? {
            self.handle_unsolicited(p)?;
        }
        Ok(())
    }

    fn send(&mut self, dev_id: u32, pkt_id: u32, payload: &[u8]) -> Result<(), ConnError> {
        self.tx.clear();
        push_packet(&mut self.tx, dev_id, pkt_id, payload);
        self.flush_tx()?;
        self.note_sent(dev_id, pkt_id);
        Ok(())
    }

    /// Counts a request whose acknowledgement is due (protocol 6).
    fn note_sent(&mut self, dev_id: u32, pkt_id: u32) {
        if self.protocol >= 6 {
            *self.unacked.entry((dev_id, pkt_id)).or_default() += 1;
        }
    }

    /// Counts an acknowledgement in.
    fn ack_arrived(&mut self, dev_id: u32, pkt_id: u32) {
        if let Some(n) = self.unacked.get_mut(&(dev_id, pkt_id)) {
            *n -= 1;
            if *n == 0 {
                self.unacked.remove(&(dev_id, pkt_id));
            }
        }
    }

    /// For a request just sent: how many earlier identical ones are still waiting
    /// for their acknowledgement.
    fn older_unacked(&self, dev_id: u32, pkt_id: u32) -> u32 {
        self.unacked
            .get(&(dev_id, pkt_id))
            .map_or(0, |n| n.saturating_sub(1))
    }

    /// Writes the assembled packet in one go.
    fn flush_tx(&mut self) -> Result<(), ConnError> {
        self.check_usable()?;
        match self.stream.write_all(&self.tx) {
            Ok(()) => Ok(()),
            // Part of the packet may be on the wire: the stream can't be trusted.
            Err(e) => Err(self.fail(classify(e))),
        }
    }

    fn check_usable(&self) -> Result<(), ConnError> {
        if self.broken {
            Err(ConnError::Closed)
        } else {
            Ok(())
        }
    }

    /// Marks the connection unusable and passes the error on.
    fn fail(&mut self, e: ConnError) -> ConnError {
        self.broken = true;
        e
    }

    /// Waits (up to the timeout) for the first packet `want` accepts.
    fn wait_reply(
        &mut self,
        what: &'static str,
        want: impl FnMut(&Packet) -> bool,
    ) -> Result<Packet, ConnError> {
        let deadline = Instant::now() + self.timeout;
        self.wait_for(what, deadline, want)
    }

    /// Waits until `deadline` for the first packet `want` accepts; every other
    /// packet is handled as unsolicited.
    fn wait_for(
        &mut self,
        what: &'static str,
        deadline: Instant,
        mut want: impl FnMut(&Packet) -> bool,
    ) -> Result<Packet, ConnError> {
        self.check_usable()?;
        loop {
            while let Some(p) = self.take_packet()? {
                if want(&p) {
                    return Ok(p);
                }
                self.handle_unsolicited(p)?;
            }
            self.fill_until(deadline, what)?;
        }
    }

    /// Reads at least one more byte, or fails at `deadline`.
    fn fill_until(&mut self, deadline: Instant, what: &'static str) -> Result<(), ConnError> {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(ConnError::Timeout(what));
        }
        self.stream
            .set_read_timeout(Some(left))
            .map_err(ConnError::Io)?;
        match self.read_chunk() {
            Ok(0) => Err(self.fail(ConnError::Closed)),
            Ok(_) => Ok(()),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => Ok(()),
            Err(e) if is_timeout(&e) => Err(ConnError::Timeout(what)),
            Err(e) => Err(self.fail(classify(e))),
        }
    }

    /// One `read` call, appending to the receive buffer.
    fn read_chunk(&mut self) -> io::Result<usize> {
        let start = self.rx.len();
        self.rx.resize(start + READ_CHUNK, 0);
        let result = self.stream.read(&mut self.rx[start..]);
        let n = *result.as_ref().unwrap_or(&0);
        self.rx.truncate(start + n);
        result
    }

    /// The next complete packet in the receive buffer, if there is one.
    fn take_packet(&mut self) -> Result<Option<Packet>, ConnError> {
        if self.rx.len() < HEADER_LEN {
            return Ok(None);
        }
        let header = match Header::decode(&self.rx) {
            Ok(h) => h,
            // Bad magic or an absurd size: we have lost track of packet boundaries.
            Err(e) => return Err(self.fail(e.into())),
        };
        let end = HEADER_LEN + header.size as usize;
        if self.rx.len() < end {
            return Ok(None);
        }
        let payload = self.rx[HEADER_LEN..end].to_vec();
        self.rx.drain(..end);
        Ok(Some(Packet { header, payload }))
    }

    /// Deals with a packet nobody is waiting for.
    fn handle_unsolicited(&mut self, p: Packet) -> Result<(), ConnError> {
        match p.header.pkt_id {
            packet_id::DEVICE_LIST_UPDATED => {
                tracing::debug!("OpenRGB reports a device list change");
                self.list_changed = true;
            }
            packet_id::ACK => {
                let Some((request, status)) = p.ack() else {
                    return Ok(());
                };
                self.ack_arrived(p.header.dev_id, request);
                if status != ack_status::OK {
                    tracing::debug!(
                        "OpenRGB rejected request {request} for controller {}: {}",
                        p.header.dev_id,
                        ack_status::name(status)
                    );
                    if (1000..2000).contains(&request) {
                        self.nack = Some(Nack { request, status });
                    }
                }
            }
            packet_id::SET_SERVER_NAME => {
                let name = String::from_utf8_lossy(&p.payload)
                    .trim_end_matches('\0')
                    .to_string();
                tracing::debug!("OpenRGB server name: {name:?}");
                self.server_name = Some(name);
            }
            packet_id::REQUEST_PROTOCOL_VERSION if self.version_assumed => {
                // The server does speak versions; it was just slow. It now expects
                // a layout we are not using.
                return Err(self.fail(ConnError::Protocol(format!(
                    "OpenRGB answered the protocol version request after {} s; \
                     increase the timeout",
                    VERSION_REPLY_WAIT.min(self.timeout).as_secs_f32()
                ))));
            }
            other => tracing::trace!("ignoring OpenRGB packet {other}"),
        }
        Ok(())
    }
}
