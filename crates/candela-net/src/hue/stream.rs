//! The Entertainment stream: HueStream version 2 frames over DTLS 1.2 to the
//! bridge's port 2100, with the pre-shared key pairing gave (the client key) and
//! the application id as its identity, cipher suite TLS_PSK_WITH_AES_128_GCM_SHA256
//! only.
//!
//! Ported from Hyperion.ng (<https://github.com/hyperion-project/hyperion.ng>,
//! commit 6155c37e5c, MIT, see `mod.rs` for the licence):
//! `libsrc/leddevice/dev_net/LedDevicePhilipsHue.cpp` (`HEADER_V2`,
//! `PAYLOAD_PER_CHANNEL_V2`, `writeStreamData`, the port and the cipher suite) and
//! `ProviderUdpSSL.cpp` (`startSSLHandshake`: 5 attempts, 200 ms apart; the
//! handshake's 300 ms first retransmission and about 2 s in all per attempt;
//! `closeSSLNotify`). The DTLS itself is the `rtc-dtls` crate's, not mbedTLS.
//!
//! Hyperion turns each 8-bit colour into 16 bits by shifting it (`c << 8`, white
//! is 0xFF00); Candela scales it (`c * 257`, white is 0xFFFF), as the example
//! frame in Hyperion's comments has it.

use candela_core::Rgb;
use rtc_dtls::cipher_suite::CipherSuiteId;
use rtc_dtls::config::ConfigBuilder;
use rtc_dtls::endpoint::{Endpoint, EndpointEvent};
use std::net::{SocketAddr, UdpSocket};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Where the bridge takes the stream.
pub const PORT: u16 = 2100;
/// The most channels a frame carries ("v2 max 20 channels").
pub const MAX_CHANNELS: usize = 20;
/// An entertainment configuration's id, as text.
pub const AREA_ID_LEN: usize = 36;

/// "HueStream", version 2.0, sequence number 1, reserved, RGB, reserved.
const HEADER: [u8; 16] = [
    b'H', b'u', b'e', b'S', b't', b'r', b'e', b'a', b'm', 0x02, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00,
];

/// A frame: the header, the configuration's id, then per channel its id and red,
/// green and blue in 16 bits, big-endian.
pub fn frame(area: &str, channels: &[(u8, Rgb)]) -> Vec<u8> {
    let mut f = Vec::with_capacity(HEADER.len() + AREA_ID_LEN + channels.len() * 7);
    f.extend_from_slice(&HEADER);
    f.extend_from_slice(area.as_bytes());
    for (id, c) in channels.iter().take(MAX_CHANNELS) {
        f.push(*id);
        for v in [c.r, c.g, c.b] {
            f.extend_from_slice(&(u16::from(v) * 257).to_be_bytes());
        }
    }
    f
}

/// Whether `f` is a frame for `area` and only its `channels`: the stream's
/// allow-list, checked right before a frame goes out.
pub fn allowed(f: &[u8], area: &str, channels: &[u8]) -> Result<(), String> {
    let body = f
        .strip_prefix(&HEADER[..])
        .ok_or("not a HueStream v2 header")?;
    let rest = body
        .strip_prefix(area.as_bytes())
        .filter(|_| area.len() == AREA_ID_LEN)
        .ok_or("not the chosen area")?;
    if rest.is_empty() || rest.len() % 7 != 0 || rest.len() / 7 > MAX_CHANNELS {
        return Err("not whole channels".into());
    }
    if rest.chunks(7).any(|c| !channels.contains(&c[0])) {
        return Err("a channel the area doesn't have".into());
    }
    Ok(())
}

/// How the handshake goes.
#[derive(Clone, Copy, Debug)]
pub struct Handshake {
    pub attempts: u32,
    /// How long a flight waits before it goes again.
    pub flight: Duration,
    /// How long one attempt may take.
    pub attempt: Duration,
    /// The pause between attempts.
    pub pause: Duration,
}

impl Handshake {
    /// Hyperion's: 5 attempts, 200 ms apart; mbedTLS's 300 ms to 1 s timeouts.
    pub const HUE: Handshake = Handshake {
        attempts: 5,
        flight: Duration::from_millis(300),
        attempt: Duration::from_millis(2000),
        pause: Duration::from_millis(200),
    };
}

/// A running stream.
pub struct Stream {
    socket: UdpSocket,
    endpoint: Endpoint,
    bridge: SocketAddr,
    area: String,
    channels: Vec<u8>,
    last: Vec<u8>,
    closed: bool,
}

impl Stream {
    /// Opens the DTLS session with the bridge at `bridge` for `area`'s `channels`.
    pub fn open(
        bridge: SocketAddr,
        identity: &str,
        psk: &[u8],
        area: &str,
        channels: Vec<u8>,
        how: Handshake,
    ) -> Result<Stream, String> {
        if area.len() != AREA_ID_LEN {
            return Err("the area's id isn't one the bridge gives".into());
        }
        let provider =
            rtc_dtls::crypto_provider::default_provider().map_err(|e| format!("DTLS: {e}"))?;
        let psk = psk.to_vec();
        let config = ConfigBuilder::default()
            .with_crypto_provider(provider)
            .with_psk(Some(Arc::new(move |_hint: &[u8]| Ok(psk.clone()))))
            .with_psk_identity_hint(Some(identity.as_bytes().to_vec()))
            .with_cipher_suites(vec![CipherSuiteId::Tls_Psk_With_Aes_128_Gcm_Sha256])
            .with_flight_interval(how.flight)
            .build(true, Some(bridge))
            .map_err(|e| format!("DTLS: {e}"))?;
        let config = Arc::new(config);
        let mut last_error = String::new();
        for attempt in 0..how.attempts.max(1) {
            if attempt > 0 {
                std::thread::sleep(how.pause);
            }
            match Self::handshake(bridge, Arc::clone(&config), how.attempt) {
                Ok((socket, endpoint)) => {
                    return Ok(Stream {
                        socket,
                        endpoint,
                        bridge,
                        area: area.to_string(),
                        channels,
                        last: Vec::new(),
                        closed: false,
                    });
                }
                Err(e) => last_error = e,
            }
        }
        Err(format!(
            "the bridge's Entertainment stream didn't start ({last_error})"
        ))
    }

    fn handshake(
        bridge: SocketAddr,
        config: Arc<rtc_dtls::config::HandshakeConfig>,
        within: Duration,
    ) -> Result<(UdpSocket, Endpoint), String> {
        let local = if bridge.is_ipv4() {
            "0.0.0.0:0"
        } else {
            "[::]:0"
        };
        let socket = UdpSocket::bind(local).map_err(|e| e.to_string())?;
        socket.connect(bridge).map_err(|e| e.to_string())?;
        let local = socket.local_addr().map_err(|e| e.to_string())?;
        // The default transport is UDP.
        let mut endpoint = Endpoint::new(local, Default::default(), None);
        let started = Instant::now();
        let deadline = started + within;
        endpoint
            .connect(started, bridge, config, None)
            .map_err(|e| e.to_string())?;
        let mut buf = vec![0u8; 2048];
        loop {
            flush(&mut endpoint, &socket);
            let now = Instant::now();
            if now >= deadline {
                return Err("no answer in time".into());
            }
            let wake = endpoint
                .poll_timeout(&bridge)
                .unwrap_or(deadline)
                .min(deadline);
            let wait = wake
                .saturating_duration_since(now)
                .max(Duration::from_millis(1));
            socket
                .set_read_timeout(Some(wait))
                .map_err(|e| e.to_string())?;
            match socket.recv(&mut buf) {
                Ok(n) => {
                    let events = endpoint
                        .read(Instant::now(), bridge, None, buf[..n].into())
                        .map_err(|e| e.to_string())?;
                    if events
                        .iter()
                        .any(|e| matches!(e, EndpointEvent::HandshakeComplete))
                    {
                        flush(&mut endpoint, &socket);
                        socket.set_nonblocking(true).map_err(|e| e.to_string())?;
                        return Ok((socket, endpoint));
                    }
                    if events
                        .iter()
                        .any(|e| matches!(e, EndpointEvent::PeerClosed))
                    {
                        return Err("the bridge closed it".into());
                    }
                }
                Err(e)
                    if matches!(
                        e.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) =>
                {
                    endpoint
                        .handle_timeout(bridge, Instant::now())
                        .map_err(|e| e.to_string())?;
                }
                // The bridge's port isn't open (yet): try again until the deadline.
                Err(e) if port_closed(&e) => {
                    std::thread::sleep(Duration::from_millis(20));
                    endpoint
                        .handle_timeout(bridge, Instant::now())
                        .map_err(|e| e.to_string())?;
                }
                Err(e) => return Err(e.to_string()),
            }
        }
    }

    /// Sends one frame of the area's channels, in its channels' order.
    pub fn send(&mut self, colors: &[Rgb]) -> Result<(), String> {
        let channels: Vec<(u8, Rgb)> = self
            .channels
            .iter()
            .copied()
            .zip(colors.iter().copied())
            .collect();
        self.last = frame(&self.area, &channels);
        self.send_last()
    }

    /// Sends the last frame again (the bridge ends a stream after 10 s without one).
    pub fn send_last(&mut self) -> Result<(), String> {
        if self.last.is_empty() {
            return Ok(());
        }
        // The only write: what goes out is a frame for this area's channels.
        allowed(&self.last, &self.area, &self.channels)?;
        self.endpoint
            .write(Instant::now(), self.bridge, &self.last)
            .map_err(|e| e.to_string())?;
        flush(&mut self.endpoint, &self.socket);
        Ok(())
    }

    /// Reads what the bridge sent; `Err` once it ended the session.
    pub fn poll(&mut self) -> Result<(), String> {
        let mut buf = vec![0u8; 2048];
        loop {
            match self.socket.recv(&mut buf) {
                Ok(n) => {
                    let events = self
                        .endpoint
                        .read(Instant::now(), self.bridge, None, buf[..n].into())
                        .map_err(|e| e.to_string())?;
                    flush(&mut self.endpoint, &self.socket);
                    if events
                        .iter()
                        .any(|e| matches!(e, EndpointEvent::PeerClosed))
                    {
                        self.closed = true;
                        return Err("the bridge ended the Entertainment stream".into());
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => return Ok(()),
                Err(e) if port_closed(&e) => {
                    return Err("the bridge no longer takes the Entertainment stream".into());
                }
                Err(e) => return Err(e.to_string()),
            }
        }
    }

    /// Ends the session with a close_notify.
    pub fn close(mut self) {
        if !self.closed {
            let _ = self.endpoint.stop(Instant::now(), self.bridge);
            flush(&mut self.endpoint, &self.socket);
        }
    }
}

/// Whether a read says that an earlier datagram met a closed port: Linux calls that
/// "refused", Windows "reset".
fn port_closed(e: &std::io::Error) -> bool {
    use std::io::ErrorKind::{ConnectionRefused, ConnectionReset};
    matches!(e.kind(), ConnectionRefused | ConnectionReset)
}

/// Sends what the endpoint has to send.
fn flush(endpoint: &mut Endpoint, socket: &UdpSocket) {
    while let Some(t) = endpoint.poll_transmit() {
        if let Err(e) = socket.send(&t.message)
            && e.kind() != std::io::ErrorKind::WouldBlock
        {
            tracing::trace!("Hue stream: a datagram didn't go out: {e}");
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, Ordering};

    const AREA: &str = "1a8d99cc-967b-44f2-9202-43f976c0fa6b";

    #[test]
    fn the_frame_is_hyperions_example() {
        // The example in Hyperion's writeStreamData: channels 0 to 3 red, green,
        // blue and white, sequence number 1.
        let f = frame(
            AREA,
            &[
                (0, Rgb::new(255, 0, 0)),
                (1, Rgb::new(0, 255, 0)),
                (2, Rgb::new(0, 0, 255)),
                (3, Rgb::WHITE),
            ],
        );
        let mut want = b"HueStream".to_vec();
        want.extend_from_slice(&[0x02, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00]);
        want.extend_from_slice(AREA.as_bytes());
        want.extend_from_slice(&[0x00, 0xff, 0xff, 0x00, 0x00, 0x00, 0x00]);
        want.extend_from_slice(&[0x01, 0x00, 0x00, 0xff, 0xff, 0x00, 0x00]);
        want.extend_from_slice(&[0x02, 0x00, 0x00, 0x00, 0x00, 0xff, 0xff]);
        want.extend_from_slice(&[0x03, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff]);
        assert_eq!(f, want);
        assert_eq!(f.len(), 16 + 36 + 4 * 7);
        // In between, 0x80 is 0x8080.
        assert_eq!(
            &frame(AREA, &[(5, Rgb::new(0x80, 1, 0))])[52..],
            &[5, 0x80, 0x80, 1, 1, 0, 0]
        );
    }

    #[test]
    fn only_frames_for_the_area_pass() {
        let f = frame(AREA, &[(0, Rgb::WHITE), (1, Rgb::BLACK)]);
        assert!(allowed(&f, AREA, &[0, 1]).is_ok());
        assert!(allowed(&f, AREA, &[0]).is_err());
        assert!(allowed(&f, "2a8d99cc-967b-44f2-9202-43f976c0fa6b", &[0, 1]).is_err());
        assert!(allowed(&f[..f.len() - 1], AREA, &[0, 1]).is_err());
        assert!(allowed(&frame(AREA, &[]), AREA, &[0]).is_err());
        let mut v1 = f.clone();
        v1[9] = 0x01;
        assert!(allowed(&v1, AREA, &[0, 1]).is_err());
        let mut xy = f;
        xy[14] = 0x01;
        assert!(allowed(&xy, AREA, &[0, 1]).is_err());
        // More than 20 channels never go into one frame.
        let many: Vec<(u8, Rgb)> = (0..30).map(|i| (i, Rgb::WHITE)).collect();
        let ids: Vec<u8> = (0..30).collect();
        let f = frame(AREA, &many);
        assert_eq!(f.len(), 16 + 36 + 20 * 7);
        assert!(allowed(&f, AREA, &ids).is_ok());
    }

    /// A stand-in for the bridge's stream port on 127.0.0.1: DTLS with this
    /// pre-shared key, noting the identity the client gave and every frame.
    pub(crate) struct DtlsFake {
        pub addr: SocketAddr,
        pub identities: Arc<Mutex<Vec<Vec<u8>>>>,
        pub frames: Arc<Mutex<Vec<Vec<u8>>>>,
        pub closed: Arc<AtomicBool>,
        stop: Arc<AtomicBool>,
    }

    impl DtlsFake {
        pub(crate) fn start(psk: Vec<u8>) -> Self {
            let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
            socket
                .set_read_timeout(Some(Duration::from_millis(10)))
                .unwrap();
            let addr = socket.local_addr().unwrap();
            let identities = Arc::new(Mutex::new(Vec::new()));
            let frames = Arc::new(Mutex::new(Vec::new()));
            let closed = Arc::new(AtomicBool::new(false));
            let stop = Arc::new(AtomicBool::new(false));
            let seen = Arc::clone(&identities);
            let config = ConfigBuilder::default()
                .with_crypto_provider(rtc_dtls::crypto_provider::default_provider().unwrap())
                .with_psk(Some(Arc::new(move |identity: &[u8]| {
                    seen.lock().unwrap().push(identity.to_vec());
                    Ok(psk.clone())
                })))
                .with_cipher_suites(vec![CipherSuiteId::Tls_Psk_With_Aes_128_Gcm_Sha256])
                .build(false, None)
                .unwrap();
            let mut endpoint = Endpoint::new(addr, Default::default(), Some(Arc::new(config)));
            let (frames2, closed2, stop2) =
                (Arc::clone(&frames), Arc::clone(&closed), Arc::clone(&stop));
            std::thread::spawn(move || {
                let mut buf = vec![0u8; 2048];
                let mut peers: Vec<SocketAddr> = Vec::new();
                while !stop2.load(Ordering::SeqCst) {
                    if let Ok((n, from)) = socket.recv_from(&mut buf) {
                        if !peers.contains(&from) {
                            peers.push(from);
                        }
                        if let Ok(events) =
                            endpoint.read(Instant::now(), from, None, buf[..n].into())
                        {
                            for e in events {
                                match e {
                                    EndpointEvent::ApplicationData(d) => {
                                        frames2.lock().unwrap().push(d.to_vec())
                                    }
                                    EndpointEvent::PeerClosed => {
                                        closed2.store(true, Ordering::SeqCst)
                                    }
                                    _ => {}
                                }
                            }
                        }
                    }
                    for p in &peers {
                        let _ = endpoint.handle_timeout(*p, Instant::now());
                    }
                    while let Some(t) = endpoint.poll_transmit() {
                        let _ = socket.send_to(&t.message, t.transport.peer_addr);
                    }
                }
            });
            Self {
                addr,
                identities,
                frames,
                closed,
                stop,
            }
        }

        /// The frames so far, waiting up to a second for `n` of them.
        pub(crate) fn wait_frames(&self, n: usize) -> Vec<Vec<u8>> {
            let deadline = Instant::now() + Duration::from_secs(30);
            while self.frames.lock().unwrap().len() < n && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(5));
            }
            self.frames.lock().unwrap().clone()
        }

        pub(crate) fn wait_closed(&self) -> bool {
            let deadline = Instant::now() + Duration::from_secs(30);
            while !self.closed.load(Ordering::SeqCst) && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(5));
            }
            self.closed.load(Ordering::SeqCst)
        }
    }

    impl Drop for DtlsFake {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::SeqCst);
        }
    }

    pub(crate) const QUICK: Handshake = Handshake {
        attempts: 2,
        flight: Duration::from_millis(100),
        attempt: Duration::from_millis(1500),
        pause: Duration::from_millis(10),
    };

    #[test]
    fn a_stream_shakes_hands_with_the_key_and_sends_frames() {
        let psk = vec![0x5a; 16];
        let fake = DtlsFake::start(psk.clone());
        let mut s = Stream::open(fake.addr, "app-id-1", &psk, AREA, vec![0, 1], QUICK).unwrap();
        assert_eq!(fake.identities.lock().unwrap()[0], b"app-id-1");
        s.send(&[Rgb::new(255, 0, 0), Rgb::new(0, 0, 255)]).unwrap();
        s.send_last().unwrap();
        let frames = fake.wait_frames(2);
        assert_eq!(frames.len(), 2);
        assert_eq!(
            frames[0],
            frame(AREA, &[(0, Rgb::new(255, 0, 0)), (1, Rgb::new(0, 0, 255))])
        );
        assert_eq!(frames[0], frames[1]);
        assert!(s.poll().is_ok());
        s.close();
        assert!(fake.wait_closed());
    }

    #[test]
    fn a_closed_port_is_told_on_linux_and_windows() {
        use std::io::{Error, ErrorKind};
        assert!(port_closed(&Error::from(ErrorKind::ConnectionRefused)));
        assert!(port_closed(&Error::from(ErrorKind::ConnectionReset)));
        assert!(!port_closed(&Error::from(ErrorKind::WouldBlock)));
        #[cfg(windows)]
        assert!(port_closed(&Error::from_raw_os_error(10054)));
    }

    #[test]
    fn a_wrong_key_never_gets_a_stream() {
        let fake = DtlsFake::start(vec![0x5a; 16]);
        let wrong = Stream::open(fake.addr, "app-id-1", &[0x11; 16], AREA, vec![0], QUICK);
        assert!(wrong.is_err());
        assert!(fake.frames.lock().unwrap().is_empty());
        // Nothing listening: no stream either, within the attempts' time.
        let dead = UdpSocket::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap();
        let started = Instant::now();
        assert!(Stream::open(dead, "x", &[0; 16], AREA, vec![0], QUICK).is_err());
        assert!(started.elapsed() < Duration::from_secs(5));
        // An area id the bridge never gives.
        assert!(Stream::open(fake.addr, "x", &[0; 16], "short", vec![0], QUICK).is_err());
    }
}
