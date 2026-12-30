//! The listener the website is served from: the TCP listener, with a cap on what
//! other computers can hold open.
//!
//! The service may listen on the network (`bind`). Each connection costs memory
//! and a socket, also one that never sends a request, so other computers get at
//! most [`REMOTE_CONNECTIONS`] at a time between them and [`PER_ADDRESS`] each. One
//! whose first request isn't all there [`FIRST_BYTE`] after connecting is closed,
//! and so is one that stays quiet both ways for [`QUIET`] after it (a live socket
//! hears a heartbeat every few seconds, a phone that left the network says
//! nothing). Connections from this PC are never counted or timed: the website, the
//! tray app and `candela open` keep working whatever the network does.
//!
//! There can be a second listener, on this PC's Tailscale address
//! (`tailscale.rs`). Both share one [`Places`], so the cap is for all other
//! computers together, whichever way they come. The second one has a [`Gate`]:
//! closing it ends its connections too, live sockets included.

use std::net::{IpAddr, SocketAddr};
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, watch};

/// How many connections other computers may have open at once, all together. A
/// browser opens about six and one live socket per page.
pub(crate) const REMOTE_CONNECTIONS: usize = 64;
/// How many of them one address may hold: one computer can't take them all.
pub(crate) const PER_ADDRESS: usize = 16;
/// How long another computer's new connection may take to send its first
/// request's head.
pub(crate) const FIRST_BYTE: Duration = Duration::from_secs(20);
/// How long another computer's connection may then stay quiet, both ways.
pub(crate) const QUIET: Duration = Duration::from_secs(5 * 60);

/// The places for other computers' connections, shared by every listener, and
/// how many each address holds.
#[derive(Clone)]
pub(crate) struct Places(Arc<Semaphore>, Arc<std::sync::Mutex<std::collections::HashMap<IpAddr, usize>>>, usize);

impl Places {
    pub(crate) fn new(count: usize) -> Self {
        Self::per_address(count, PER_ADDRESS)
    }

    fn per_address(count: usize, each: usize) -> Self {
        Self(Arc::new(Semaphore::new(count)), Arc::default(), each)
    }

    /// A place for a connection from `ip`, if there is one.
    fn take(&self, ip: IpAddr) -> Option<Place> {
        let ip = counted_as(ip);
        let mut held = self.1.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        // Counted only once a place is had, so refused addresses leave nothing behind.
        if held.get(&ip).is_some_and(|n| *n >= self.2) {
            return None;
        }
        let permit = Arc::clone(&self.0).try_acquire_owned().ok()?;
        *held.entry(ip).or_default() += 1;
        Some(Place { _permit: permit, ip, held: Arc::clone(&self.1) })
    }
}

/// The address a connection counts under: with IPv6 a computer has a whole /64 of them.
fn counted_as(ip: IpAddr) -> IpAddr {
    match ip.to_canonical() {
        IpAddr::V6(v6) => IpAddr::V6(std::net::Ipv6Addr::from_bits(v6.to_bits() & !u128::from(u64::MAX))),
        v4 => v4,
    }
}

/// Another computer's place, given back when its connection closes.
struct Place {
    _permit: OwnedSemaphorePermit,
    ip: IpAddr,
    held: Arc<std::sync::Mutex<std::collections::HashMap<IpAddr, usize>>>,
}

impl Drop for Place {
    fn drop(&mut self) {
        let mut held = self.held.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(n) = held.get_mut(&self.ip) {
            *n -= 1;
            if *n == 0 {
                held.remove(&self.ip);
            }
        }
    }
}

/// Keeps a listener's connections open; dropped, every one of them ends at once
/// (its next read or write fails), whatever it is doing.
pub(crate) struct Gate(watch::Sender<()>);

/// The other side of a [`Gate`], for each connection.
#[derive(Clone)]
struct Gated(watch::Receiver<()>);

impl Gate {
    pub(crate) fn new() -> Self {
        Self(watch::channel(()).0)
    }

    /// Resolves once the gate is closed.
    pub(crate) fn closed(&self) -> impl Future<Output = ()> + Send + 'static {
        Gated(self.0.subscribe()).closed()
    }
}

impl Gated {
    async fn closed(mut self) {
        while self.0.changed().await.is_ok() {}
    }
}

pub(crate) struct Capped {
    inner: TcpListener,
    places: Places,
    first_byte: Duration,
    quiet: Duration,
    gate: Option<Gated>,
    /// Tests: the address every peer seems to come from.
    #[cfg(test)]
    pretend_peer: Option<std::net::IpAddr>,
}

impl Capped {
    pub(crate) fn new(inner: TcpListener, places: Places) -> Self {
        Self { inner, places, first_byte: FIRST_BYTE, quiet: QUIET, gate: None, #[cfg(test)] pretend_peer: None }
    }

    /// The same, its connections ending when `gate` closes.
    pub(crate) fn gated(inner: TcpListener, places: Places, gate: &Gate) -> Self {
        Self { gate: Some(Gated(gate.0.subscribe())), ..Self::new(inner, places) }
    }

    #[cfg(test)]
    pub(crate) fn pretending(self, pretend_peer: Option<std::net::IpAddr>) -> Self {
        Self { pretend_peer, ..self }
    }

    fn conn(&self, io: TcpStream, remote: Option<Remote>) -> Conn {
        // An answer's last part goes out at once. (Else it can wait until the other end says
        // it has the rest: a few milliseconds now and then, for a dashboard's pictures.)
        let _ = io.set_nodelay(true);
        let gate = self.gate.clone().map(|g| Box::pin(g.closed()) as Closed);
        Conn { io, remote, gate, shut: false }
    }
}

/// Whether a connection from `peer`, arriving at `local`, comes from this PC:
/// loopback, or the PC's own address to itself (see `ConnAddrs::as_seen`).
fn from_this_pc(peer: SocketAddr, local: Option<SocketAddr>) -> bool {
    let ip = peer.ip().to_canonical();
    ip.is_loopback() || local.is_some_and(|l| l.ip().to_canonical() == ip)
}

impl axum::serve::Listener for Capped {
    type Io = Conn;
    type Addr = SocketAddr;

    async fn accept(&mut self) -> (Conn, SocketAddr) {
        loop {
            let (io, peer) = axum::serve::Listener::accept(&mut self.inner).await;
            #[cfg(test)]
            let peer = SocketAddr::new(self.pretend_peer.unwrap_or(peer.ip()), peer.port());
            if from_this_pc(peer, io.local_addr().ok()) {
                return (self.conn(io, None), peer);
            }
            match self.places.take(peer.ip().to_canonical()) {
                Some(place) => {
                    let remote = Remote::new(place, self.first_byte, self.quiet);
                    return (self.conn(io, Some(remote)), peer);
                }
                // Full: this one is closed at once (dropped), the next is waited for.
                None => refused(peer),
            }
        }
    }

    fn local_addr(&self) -> std::io::Result<SocketAddr> {
        self.inner.local_addr()
    }
}

/// Logs a refused connection, at most once in ten seconds.
fn refused(peer: SocketAddr) {
    static LOG: super::RateLimit = super::RateLimit::new(Duration::from_secs(10));
    if let Some(skipped) = LOG.pass() {
        tracing::warn!(
            "other computers hold {REMOTE_CONNECTIONS} connections open, or {} holds {PER_ADDRESS}, so one more was refused{}",
            peer.ip(),
            super::and_more(skipped)
        );
    }
}

/// Another computer's place, and its timer: until its first request's head is
/// all there, then for as long as it may stay quiet.
struct Remote {
    _place: Place,
    timer: Pin<Box<tokio::time::Sleep>>,
    /// How much of the head's end (`\r\n\r\n`) the last bytes read were; 4 once it came.
    head_end: u8,
    quiet: Duration,
}

impl Remote {
    fn new(place: Place, first_byte: Duration, quiet: Duration) -> Self {
        Self { _place: place, timer: Box::pin(tokio::time::sleep(first_byte)), head_end: 0, quiet }
    }

    /// `bytes` came (`read`) or went: the head may be complete now, and once it is,
    /// the connection isn't quiet.
    fn traffic(&mut self, bytes: &[u8], read: bool) {
        if self.head_end < 4 && read {
            for &b in bytes {
                self.head_end = match (self.head_end, b) {
                    (0 | 2, b'\r') => self.head_end + 1,
                    (1 | 3, b'\n') => self.head_end + 1,
                    (_, b'\r') => 1,
                    _ => 0,
                };
                if self.head_end == 4 {
                    break;
                }
            }
        }
        if self.head_end == 4 && !bytes.is_empty() {
            let deadline = tokio::time::Instant::now() + self.quiet;
            self.timer.as_mut().reset(deadline);
        }
    }
}
/// Resolves when the listener's gate closes.
type Closed = Pin<Box<dyn Future<Output = ()> + Send>>;

/// One connection. Another computer's holds its place among theirs until it
/// closes, and its timer until its first bytes arrive.
pub(crate) struct Conn {
    io: TcpStream,
    remote: Option<Remote>,
    gate: Option<Closed>,
    /// The gate closed.
    shut: bool,
}

impl Conn {
    pub(crate) fn local_addr(&self) -> std::io::Result<SocketAddr> {
        self.io.local_addr()
    }

    /// Fails once the listener's gate is closed; until then the task that reads or
    /// writes is woken when it closes.
    fn gate_open(&mut self, cx: &mut Context<'_>) -> std::io::Result<()> {
        if let Some(gate) = &mut self.gate
            && gate.as_mut().poll(cx).is_ready()
        {
            self.gate = None;
            self.shut = true;
        }
        if self.shut { Err(std::io::ErrorKind::ConnectionAborted.into()) } else { Ok(()) }
    }

    /// A write that waits: another computer's ends once its timer is up, so one
    /// that stops reading an answer keeps no place either.
    fn waiting<T>(&mut self, cx: &mut Context<'_>, poll: Poll<std::io::Result<T>>) -> Poll<std::io::Result<T>> {
        if let Some(remote) = &mut self.remote
            && poll.is_pending()
            && remote.timer.as_mut().poll(cx).is_ready()
        {
            return Poll::Ready(Err(std::io::ErrorKind::TimedOut.into()));
        }
        poll
    }
}

impl AsyncRead for Conn {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        self.gate_open(cx)?;
        let before = buf.filled().len();
        let read = Pin::new(&mut self.io).poll_read(cx, buf);
        if let Some(remote) = &mut self.remote {
            match &read {
                Poll::Ready(Ok(())) => remote.traffic(&buf.filled()[before..], true),
                Poll::Pending if remote.timer.as_mut().poll(cx).is_ready() => {
                    return Poll::Ready(Err(std::io::ErrorKind::TimedOut.into()));
                }
                _ => {}
            }
        }
        read
    }
}

impl AsyncWrite for Conn {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<std::io::Result<usize>> {
        self.gate_open(cx)?;
        let written = Pin::new(&mut self.io).poll_write(cx, buf);
        if let (Poll::Ready(Ok(n)), Some(remote)) = (&written, &mut self.remote) {
            remote.traffic(&buf[..*n], false);
        }
        self.waiting(cx, written)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        self.gate_open(cx)?;
        let flushed = Pin::new(&mut self.io).poll_flush(cx);
        self.waiting(cx, flushed)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.io).poll_shutdown(cx)
    }

    fn poll_write_vectored(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bufs: &[std::io::IoSlice<'_>],
    ) -> Poll<std::io::Result<usize>> {
        self.gate_open(cx)?;
        let written = Pin::new(&mut self.io).poll_write_vectored(cx, bufs);
        if let (Poll::Ready(Ok(n)), Some(remote)) = (&written, &mut self.remote) {
            // Only whether something went counts here.
            remote.traffic(&[0u8][..usize::from(*n > 0)], false);
        }
        self.waiting(cx, written)
    }

    fn is_write_vectored(&self) -> bool {
        self.io.is_write_vectored()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::serve::Listener;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[test]
    fn this_pcs_own_connections_are_told_apart() {
        let addr = |s: &str| s.parse::<SocketAddr>().unwrap();
        assert!(from_this_pc(addr("127.0.0.1:5000"), None));
        assert!(from_this_pc(addr("[::ffff:127.0.0.1]:5000"), None));
        assert!(from_this_pc(addr("192.168.1.20:5000"), Some(addr("192.168.1.20:7733"))));
        assert!(!from_this_pc(addr("192.168.1.50:5000"), Some(addr("192.168.1.20:7733"))));
        assert!(!from_this_pc(addr("192.168.1.50:5000"), None));
    }

    /// Another computer's connection, with its place and its timers: `first` for
    /// the head, then `quiet`. And the client's end.
    async fn remote(first: Duration, quiet: Duration) -> (TcpStream, Conn) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let client = TcpStream::connect(listener.local_addr().unwrap()).await.unwrap();
        let (io, _) = listener.accept().await.unwrap();
        let place = Places::new(1).take("192.0.2.7".parse().unwrap()).unwrap();
        (client, Conn { io, remote: Some(Remote::new(place, first, quiet)), gate: None, shut: false })
    }

    /// Another computer's connection that sends nothing is closed, and so is one
    /// that sends only part of a request's head.
    #[tokio::test]
    async fn a_connection_from_elsewhere_must_finish_its_head_in_time() {
        let ms = Duration::from_millis;
        let (_client, mut conn) = remote(ms(50), ms(5000)).await;
        let mut buf = [0u8; 64];
        assert_eq!(conn.read(&mut buf).await.unwrap_err().kind(), std::io::ErrorKind::TimedOut);
        let (mut client, mut conn) = remote(ms(150), ms(5000)).await;
        client.write_all(b"GET / HTTP/1.1\r\nHost: x\r\n").await.unwrap();
        assert!(conn.read(&mut buf).await.unwrap() > 0);
        assert_eq!(conn.read(&mut buf).await.unwrap_err().kind(), std::io::ErrorKind::TimedOut, "half a head");
    }

    /// After its head a connection may stay quiet, but not for ever: a phone that
    /// left the network keeps no place. What goes either way counts as not quiet.
    #[tokio::test]
    async fn a_quiet_connection_from_elsewhere_is_closed_after_a_while() {
        let ms = Duration::from_millis;
        let (mut client, mut conn) = remote(ms(30_000), ms(1500)).await;
        let mut buf = [0u8; 64];
        client.write_all(b"GET / HTTP/1.1\r\n").await.unwrap();
        client.write_all(b"Host: x\r\n\r\n").await.unwrap();
        while conn.remote.as_ref().unwrap().head_end < 4 {
            assert!(conn.read(&mut buf).await.unwrap() > 0);
        }
        // Heartbeats keep it open, for longer than it may be quiet.
        for _ in 0..4 {
            assert!(tokio::time::timeout(ms(500), conn.read(&mut buf)).await.is_err());
            conn.write_all(b"beat").await.unwrap();
        }
        assert_eq!(conn.read(&mut buf).await.unwrap_err().kind(), std::io::ErrorKind::TimedOut);
    }

    /// One that stops reading an answer is closed after the same while.
    #[tokio::test]
    async fn a_connection_from_elsewhere_that_stops_reading_is_closed_after_a_while() {
        let ms = Duration::from_millis;
        let (mut client, mut conn) = remote(ms(5000), ms(150)).await;
        let mut buf = [0u8; 64];
        client.write_all(b"GET / HTTP/1.1\r\nHost: x\r\n\r\n").await.unwrap();
        while conn.remote.as_ref().unwrap().head_end < 4 {
            assert!(conn.read(&mut buf).await.unwrap() > 0);
        }
        let answer = vec![b'x'; 1 << 20];
        let error = loop {
            match tokio::time::timeout(ms(30_000), conn.write(&answer)).await.expect("ends in time") {
                Ok(_) => {}
                Err(e) => break e,
            }
        };
        assert_eq!(error.kind(), std::io::ErrorKind::TimedOut);
    }

    /// One address can't take every place.
    #[test]
    fn one_address_holds_a_few_places_only() {
        let places = Places::per_address(4, 2);
        let (a, b): (IpAddr, IpAddr) = ("192.0.2.7".parse().unwrap(), "192.0.2.8".parse().unwrap());
        let first = [places.take(a).unwrap(), places.take(a).unwrap()];
        assert!(places.take(a).is_none(), "its two are taken");
        let other = places.take(b);
        assert!(other.is_some(), "another address still gets in");
        drop(first);
        assert!(places.take(a).is_some(), "given back when they close");
        // With IPv6 a computer has a whole /64: its addresses count as one.
        let v6 = |text: &str| text.parse::<IpAddr>().unwrap();
        let places = Places::per_address(4, 2);
        let _first = [places.take(v6("2001:db8:0:7::1")).unwrap(), places.take(v6("2001:db8:0:7:9::2")).unwrap()];
        assert!(places.take(v6("2001:db8:0:7::3")).is_none(), "the same network");
        assert!(places.take(v6("2001:db8:0:8::1")).is_some(), "another one");
        let _mapped = [places.take(v6("::ffff:192.0.2.7")).unwrap()];
        assert_eq!(places.1.lock().unwrap().get(&a), Some(&1), "an IPv4 address in IPv6's clothes is that address");
        // While every place is taken, new addresses leave no count behind.
        let full = Places::per_address(1, 2);
        let _held = full.take(a).unwrap();
        for last in 1..=200u8 {
            assert!(full.take(IpAddr::from([198, 51, 100, last])).is_none());
        }
        assert_eq!(full.1.lock().unwrap().len(), 1);
    }

    /// This PC's connections are taken whatever the cap is.
    #[tokio::test]
    async fn connections_from_this_pc_are_not_counted() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let mut capped = Capped::new(listener, Places::new(0));
        let _a = TcpStream::connect(addr).await.unwrap();
        let _b = TcpStream::connect(addr).await.unwrap();
        for _ in 0..2 {
            let (conn, _) = tokio::time::timeout(Duration::from_secs(30), capped.accept()).await.unwrap();
            assert!(conn.io.nodelay().unwrap(), "an answer's last part doesn't wait");
            assert!(conn.remote.is_none());
        }
    }

    /// Closing the gate ends a quiet connection's read, and nothing goes out after it.
    #[tokio::test]
    async fn a_closed_gate_ends_the_connections() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let gate = Gate::new();
        let mut capped = Capped::gated(listener, Places::new(1), &gate);
        let _client = TcpStream::connect(addr).await.unwrap();
        let (mut conn, _) = capped.accept().await;
        conn.write_all(b"open").await.unwrap();
        let reading = tokio::spawn(async move {
            let e = conn.read(&mut [0u8; 8]).await.unwrap_err();
            (e.kind(), conn.write_all(b"late").await.unwrap_err().kind())
        });
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(!reading.is_finished());
        drop(gate);
        let aborted = std::io::ErrorKind::ConnectionAborted;
        assert_eq!(tokio::time::timeout(Duration::from_secs(30), reading).await.unwrap().unwrap(), (aborted, aborted));
    }

    /// Two listeners with the same places: a connection on one leaves none on the
    /// other, and its place is free again once it closes.
    #[tokio::test]
    async fn the_cap_is_for_both_listeners_together() {
        let places = Places::new(1);
        let elsewhere = Some("100.64.0.9".parse().unwrap());
        let mut both = Vec::new();
        for _ in 0..2 {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            both.push((listener.local_addr().unwrap(), Capped::new(listener, places.clone()).pretending(elsewhere)));
        }
        let (second_addr, mut second) = both.pop().unwrap();
        let (first_addr, mut first) = both.pop().unwrap();
        let _a = TcpStream::connect(first_addr).await.unwrap();
        let (held, _) = first.accept().await;
        assert!(held.remote.as_ref().is_some_and(|r| r.head_end == 0), "counted, with its timer");
        let mut b = TcpStream::connect(second_addr).await.unwrap();
        let none = tokio::time::timeout(Duration::from_millis(200), second.accept()).await;
        assert!(none.is_err(), "no place left");
        assert_eq!(b.read(&mut [0u8; 1]).await.unwrap_or(0), 0, "closed at once");
        drop(held);
        let _c = TcpStream::connect(second_addr).await.unwrap();
        let (conn, _) = tokio::time::timeout(Duration::from_secs(30), second.accept()).await.unwrap();
        assert!(conn.remote.is_some());
    }
}
