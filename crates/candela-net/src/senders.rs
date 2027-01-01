//! The sockets a search goes out on: one for each of the PC's own addresses it is
//! given, so that every network card asks (Windows otherwise picks one, often a VPN's
//! or a virtual machine's), or one the system picks when none is given.

use std::io;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
use std::time::Duration;

/// The addresses of `all` a search may go out from: this PC's own private IPv4
/// addresses (10/8, 172.16/12, 192.168/16), each once. Never loopback, a VPN's
/// shared range or a public address.
pub fn searchable(all: impl IntoIterator<Item = Ipv4Addr>) -> Vec<Ipv4Addr> {
    let mut out: Vec<Ipv4Addr> = Vec::new();
    for ip in all {
        if ip.is_private() && !out.contains(&ip) {
            out.push(ip);
        }
    }
    out
}

/// One search's sockets.
pub(crate) struct Senders {
    sockets: Vec<UdpSocket>,
    /// The socket the last answer came in on, which [`Senders::reply`] uses.
    last: std::cell::Cell<usize>,
}

impl Senders {
    /// A socket on each of `from`, or one on any address when `from` is empty.
    pub(crate) fn bind(from: &[Ipv4Addr]) -> io::Result<Self> {
        if from.is_empty() {
            return Ok(Self::of(vec![UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?]));
        }
        let mut sockets = Vec::new();
        let mut last = None;
        for ip in from {
            match on(*ip) {
                Ok(s) => sockets.push(s),
                Err(e) => {
                    tracing::debug!("no search from {ip:?}: {e}");
                    last = Some(e);
                }
            }
        }
        match (sockets.is_empty(), last) {
            (true, Some(e)) => Err(e),
            _ => Ok(Self::of(sockets)),
        }
    }

    fn of(sockets: Vec<UdpSocket>) -> Self {
        Self { sockets, last: std::cell::Cell::new(0) }
    }

    pub(crate) fn set_broadcast(&self, on: bool) {
        self.sockets.iter().for_each(|s| drop(s.set_broadcast(on)));
    }

    pub(crate) fn set_multicast_ttl_v4(&self, ttl: u32) {
        self.sockets.iter().for_each(|s| drop(s.set_multicast_ttl_v4(ttl)));
    }

    /// How long one [`Senders::recv_from`] waits at most, shared among the sockets.
    pub(crate) fn set_read_timeout(&self, wait: Duration) {
        let each = (wait / self.sockets.len().max(1) as u32).max(Duration::from_millis(1));
        self.sockets.iter().for_each(|s| drop(s.set_read_timeout(Some(each))));
    }

    /// Sends `buf` to `to` from every socket.
    pub(crate) fn send_to(&self, buf: &[u8], to: impl Into<SocketAddr> + Copy) {
        for s in &self.sockets {
            if let Err(e) = s.send_to(buf, to.into()) {
                tracing::debug!("search to {:?}: {e}", to.into());
            }
        }
    }

    /// The next answer on any of the sockets.
    pub(crate) fn recv_from(&self, buf: &mut [u8]) -> io::Result<(usize, SocketAddr)> {
        let mut last = io::Error::from(io::ErrorKind::WouldBlock);
        for (i, s) in self.sockets.iter().enumerate() {
            match s.recv_from(buf) {
                Ok(got) => {
                    self.last.set(i);
                    return Ok(got);
                }
                Err(e) => last = e,
            }
        }
        Err(last)
    }

    /// Sends `buf` to `to` from the socket the last answer came in on: a question
    /// to a light that answered goes out on its card only.
    pub(crate) fn reply(&self, buf: &[u8], to: SocketAddr) {
        if let Some(s) = self.sockets.get(self.last.get())
            && let Err(e) = s.send_to(buf, to)
        {
            tracing::debug!("search to {to:?}: {e}");
        }
    }
}

/// A socket on `ip`, whose multicast goes out on its card too.
fn on(ip: Ipv4Addr) -> io::Result<UdpSocket> {
    use socket2::{Domain, Protocol, Socket, Type};
    let s = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    s.bind(&SocketAddr::V4(SocketAddrV4::new(ip, 0)).into())?;
    let _ = s.set_multicast_if_v4(&ip);
    Ok(s.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_pcs_own_private_addresses_search() {
        let all = [
            Ipv4Addr::new(192, 168, 1, 20),
            Ipv4Addr::LOCALHOST,
            Ipv4Addr::new(100, 101, 102, 103),
            Ipv4Addr::new(172, 20, 0, 1),
            Ipv4Addr::new(8, 8, 8, 8),
            Ipv4Addr::new(169, 254, 3, 4),
            Ipv4Addr::new(10, 0, 0, 5),
            Ipv4Addr::new(192, 168, 1, 20),
        ];
        assert_eq!(
            searchable(all),
            [Ipv4Addr::new(192, 168, 1, 20), Ipv4Addr::new(172, 20, 0, 1), Ipv4Addr::new(10, 0, 0, 5)]
        );
    }

    /// Pretended addresses on loopback only: nothing goes out on the network.
    #[test]
    fn a_search_goes_out_from_each_address_and_hears_each() {
        let light = UdpSocket::bind("127.0.0.1:0").unwrap();
        light.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let (one, two) = (Ipv4Addr::new(127, 0, 0, 1), Ipv4Addr::new(127, 0, 0, 2));
        let senders = Senders::bind(&[one, two]).unwrap();
        senders.send_to(b"hello", light.local_addr().unwrap());
        let mut buf = [0u8; 16];
        let mut from = Vec::new();
        for _ in 0..2 {
            let (n, at) = light.recv_from(&mut buf).unwrap();
            assert_eq!(&buf[..n], b"hello");
            light.send_to(b"here", at).unwrap();
            from.push(at.ip());
        }
        from.sort();
        assert_eq!(from, [one, two]);
        senders.set_read_timeout(Duration::from_millis(200));
        let mut heard = 0;
        for _ in 0..10 {
            if senders.recv_from(&mut buf).is_ok() {
                heard += 1;
            }
        }
        assert_eq!(heard, 2, "both answers");
        // No address given: the system picks one, as before.
        assert_eq!(Senders::bind(&[]).unwrap().sockets.len(), 1);
    }
}
